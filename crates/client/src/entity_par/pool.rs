//! The worker threads of the entity pool and the frame's list of jobs (see the parent module).

use std::cell::{Cell, RefCell, UnsafeCell};
use std::collections::VecDeque;
use std::panic::AssertUnwindSafe;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use mc_core::chunk::Chunk;
use mc_core::entity::{Entity, EntityBase};
use mc_core::pos_hash::ChunkMap;
use render_vk::emu::thread::{SideAbort, SideRec};
use render_vk::emu::Emu;

use super::{Ec, FrameSetup, SideCtx, MARK_BIND, MARK_FLIGHT, MARK_ITEM, MARK_MOB_ITEM, REDONE, REPLAYED, SUBMITTED};
use crate::block_renderer::BlockView;
use crate::entity_render::View;
use crate::Ctx;

/// A job waits in the queue.
const QUEUED: u8 = 0;
/// A worker is drawing it.
const RUNNING: u8 = 1;
/// The recording is whole.
const DONE: u8 = 2;
/// The worker could not finish it.
const FAILED: u8 = 3;
/// The frame's thread took it back before a worker started it (and draws the entity itself).
const TAKEN: u8 = 4;

/// Frames with fewer entities for the workers than this (in the frame before) use none: a hand-off costs more than a handful of entities.
const MIN_JOBS: u32 = 6;

/// One entity: the input the frame's thread gave, and the recording a worker made.
struct Job {
    state: AtomicU8,
    e: Cell<*const Entity>,
    light: Cell<i32>,
    rec: UnsafeCell<SideRec>,
    sc: UnsafeCell<SideCtx>,
}

// SAFETY: the cells are written by the frame's thread before the job is queued and read by the worker that pops it (the queue's mutex orders
// the two); `rec` and `sc` belong to the worker while the state is RUNNING and to the frame's thread otherwise (the state's release / acquire).
unsafe impl Send for Job {}
unsafe impl Sync for Job {}

impl Job {
    fn new() -> Job {
        Job { state: AtomicU8::new(QUEUED), e: Cell::new(std::ptr::null()), light: Cell::new(0), rec: UnsafeCell::new(SideRec::default()), sc: UnsafeCell::new(SideCtx::default()) }
    }
}

/// What a worker reads of the frame (copied out of the lock for every job).
#[derive(Clone, Copy)]
struct FrameIn {
    chunks: *const ChunkMap<Chunk>,
    has_sky: bool,
    dark: i32,
    bounds: mc_core::worldgen_ext::WorldBounds,
    table: [f32; 16],
    cam: (f64, f64, f64),
    partial: f32,
    yaw: f32,
    pitch: f32,
    fancy: bool,
    display_gui: bool,
    camera: (f64, f64, f64),
    target: Option<u64>,
    perspective: i32,
    tess_offset: (f64, f64, f64),
}

// SAFETY: the chunk map is read by the workers while the frame's thread is inside `render_entities` (the `Frame` lives that long) and nobody writes it.
unsafe impl Send for FrameIn {}

/// Slots of the ring the frame's thread hands jobs to the workers through (a frame has a few hundred jobs).
const RING: usize = 8192;

struct Shared {
    /// The jobs handed over, by number: the frame's thread writes slot `n % RING` and then moves `tail` to `n + 1`; a worker claims `head` (compare and
    /// swap) and reads the slot of the number it claimed. No lock on this path: with a few hundred jobs a frame, a mutex that the workers and the frame's
    /// thread all take costs more than a job.
    slots: Box<[AtomicPtr<Job>]>,
    head: AtomicUsize,
    tail: AtomicUsize,
    /// Workers asleep (they spin for a while after a job, then sleep until a frame starts).
    sleepers: AtomicU32,
    sleep: Mutex<()>,
    wake: Condvar,
    frame: Mutex<Option<FrameIn>>,
    // (boxed: the ring holds pointers to the jobs, which must not move)
    #[allow(clippy::vec_box)]
    free: Mutex<Vec<Box<Job>>>,
    /// Real panics of a worker (not the stops of [`SideAbort`]); after three the pool is off.
    panics: AtomicU32,
    off: AtomicBool,
}

impl Shared {
    /// Hands the job over (false: the ring is full, the frame's thread draws the entity itself).
    fn submit(&self, p: *const Job) -> bool {
        let t = self.tail.load(Ordering::Relaxed);
        if t.wrapping_sub(self.head.load(Ordering::Relaxed)) >= RING / 2 {
            return false;
        }
        self.slots[t % RING].store(p as *mut Job, Ordering::Relaxed);
        self.tail.store(t.wrapping_add(1), Ordering::SeqCst);
        true
    }

    /// Wakes the workers that sleep (one wake-up for all of them).
    fn wake_all(&self) {
        if self.sleepers.load(Ordering::SeqCst) > 0 {
            let _g = self.sleep.lock().unwrap_or_else(|e| e.into_inner());
            self.wake.notify_all();
        }
    }

    fn try_claim(&self) -> Option<*const Job> {
        let h = self.head.load(Ordering::Acquire);
        if h == self.tail.load(Ordering::SeqCst) {
            return None;
        }
        if self.head.compare_exchange(h, h.wrapping_add(1), Ordering::AcqRel, Ordering::Relaxed).is_err() {
            return None;
        }
        Some(self.slots[h % RING].load(Ordering::Acquire))
    }

    /// The next job: spins a little for one, then sleeps until a frame wakes the workers.
    fn next(&self) -> *const Job {
        let mut t0 = Instant::now();
        loop {
            if let Some(p) = self.try_claim() {
                return p;
            }
            if self.head.load(Ordering::Relaxed) != self.tail.load(Ordering::Relaxed) {
                // (another worker claimed it first)
                std::hint::spin_loop();
                continue;
            }
            if t0.elapsed() < Duration::from_micros(80) {
                std::hint::spin_loop();
                continue;
            }
            let g = self.sleep.lock().unwrap_or_else(|e| e.into_inner());
            self.sleepers.fetch_add(1, Ordering::SeqCst);
            // (a job handed over after the last look: the frame's thread saw no sleeper)
            if self.head.load(Ordering::SeqCst) == self.tail.load(Ordering::SeqCst) {
                drop(self.wake.wait(g).unwrap_or_else(|e| e.into_inner()));
            }
            self.sleepers.fetch_sub(1, Ordering::SeqCst);
            t0 = Instant::now();
        }
    }
}

/// The workers (made at the first frame that wants them); None when this machine has too few cores.
fn shared() -> Option<&'static Arc<Shared>> {
    static POOL: OnceLock<Option<Arc<Shared>>> = OnceLock::new();
    POOL.get_or_init(|| {
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        // (two workers: the PC's benches had 1.x ms of entities 39 % cheaper on the frame's thread with two, 36 % with four - the more cores the workers take the more the
        // frame's own threads feel their hyper-threading siblings. A machine with fewer than 8 logical cores keeps the frame's thread and the emulator's worker to themselves.)
        let n = std::env::var("MC_ENTITY_PAR_THREADS").ok().and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(if cores >= 8 { 2 } else { 0 });
        if n == 0 {
            return None;
        }
        let shared = Arc::new(Shared {
            slots: (0..RING).map(|_| AtomicPtr::new(std::ptr::null_mut())).collect(),
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
            sleepers: AtomicU32::new(0),
            sleep: Mutex::new(()),
            wake: Condvar::new(),
            frame: Mutex::new(None),
            free: Mutex::new(Vec::new()),
            panics: AtomicU32::new(0),
            off: AtomicBool::new(false),
        });
        for i in 0..n {
            let s = Arc::clone(&shared);
            let spawned = std::thread::Builder::new().name(format!("entity-par-{i}")).spawn(move || worker(&s));
            if spawned.is_err() {
                return None;
            }
        }
        eprintln!("[entity_parallel] {n} worker threads for the entities' commands");
        Some(shared)
    })
    .as_ref()
}

fn worker(shared: &Shared) {
    // (the worker's tag is its own: the frame's thread's, in the span the entities are drawn in, is the emulator profile's)
    render_gl::emu_tag::set_local(true, render_gl::emu_tag::Tag::Entities);
    loop {
        let p = shared.next();
        // SAFETY: the frame keeps the job alive until it is finished
        let job = unsafe { &*p };
        if job.state.compare_exchange(QUEUED, RUNNING, Ordering::AcqRel, Ordering::Acquire).is_err() {
            // (the frame's thread took it)
            continue;
        }
        let frame = *shared.frame.lock().unwrap_or_else(|e| e.into_inner());
        let ok = match (frame, crate::vk_entity_sink::threaded_emu()) {
            (Some(f), Some(emu)) => run(shared, job, &f, &emu),
            _ => false,
        };
        job.state.store(if ok { DONE } else { FAILED }, Ordering::Release);
    }
}

/// A world read a worker must never make (an entity of the kinds that go to the workers does not make it): the recording stops.
#[cold]
#[track_caller]
fn no_world() -> ! {
    super::side_abort()
}

fn no_light_at(_: i32, _: i32, _: i32) -> i32 {
    no_world()
}

fn no_block_meta(_: i32, _: i32, _: i32) -> (i32, i32) {
    no_world()
}

fn no_vehicle(_: u64) -> Option<(f32, f32)> {
    no_world()
}

fn no_crystal(_: u64) -> Option<(f64, f64, f64, i32)> {
    no_world()
}

fn no_holder(_: u64) -> Option<crate::entity_render::LeashHolder> {
    no_world()
}

fn no_map<'a>(_: i32) -> Option<&'a mc_core::world::MapData> {
    no_world()
}

fn no_falling(_: i32, _: i32, _: i32, _: i32, _: i32) {
    no_world()
}

fn no_thrower(_: u64) -> Option<crate::entity_render::BobberThrower> {
    no_world()
}

fn no_hooked(_: u64) -> Option<(f64, f64, f64)> {
    no_world()
}

/// Draws the job's entity into its recording: false when the recording is not whole.
fn run(shared: &Shared, job: &Job, f: &FrameIn, emu: &Emu) -> bool {
    // SAFETY: the job is RUNNING: its recording and context are this worker's
    let (rec, sc) = unsafe { (&mut *job.rec.get(), &mut *job.sc.get()) };
    sc.strs.clear();
    sc.vals.clear();
    sc.items.clear();
    sc.tess.offset(f.tess_offset.0, f.tess_offset.1, f.tess_offset.2);
    // SAFETY: see `FrameIn`; the entity lives as long as the frame
    let (e, chunks) = unsafe { (&*job.e.get(), &*f.chunks) };
    let light = job.light.get();
    let cells = crate::block_renderer::ChunkMapView::new(chunks, f.has_sky);
    let chunk_at = |cx: i32, cz: i32| chunks.get(&(cx, cz));
    let (bounds, dark, has_sky, table) = (f.bounds, f.dark, f.has_sky, f.table);
    let light_of = move |_: &EntityBase| light;
    let block = |x: i32, y: i32, z: i32| cells.get_block(x, y, z);
    let raw = move |x: i32, y: i32, z: i32| super::raw_brightness_in(chunk_at, bounds, dark, has_sky, x, y, z);
    let shadow_brightness = move |x: i32, y: i32, z: i32| table[raw(x, y, z).clamp(0, 15) as usize];
    // `Entity.getBrightness`: the dimension's brightness table at the entity's cell
    let entity_brightness = move |b: &EntityBase| {
        let (x, y, z) = crate::entity_render::light_cell(b);
        if chunk_at(x >> 4, z >> 4).is_none() {
            return 0.0;
        }
        table[raw(x, y, z).clamp(0, 15) as usize]
    };
    let view = View {
        cam: f.cam,
        partial: f.partial,
        yaw: f.yaw,
        pitch: f.pitch,
        fancy: f.fancy,
        light: &light_of,
        light_at: &no_light_at,
        shadow_block: &block,
        raw_brightness: &raw,
        shadow_brightness: &shadow_brightness,
        atlas: None,
        atlas_id: 0,
        display_gui: f.display_gui,
        camera: f.camera,
        target: f.target,
        vehicle: &no_vehicle,
        block: &no_block_meta,
        brightness: &entity_brightness,
        crystal: &no_crystal,
        holder: &no_holder,
        map: &no_map,
        falling: &no_falling,
        perspective: f.perspective,
        thrower: &no_thrower,
        hooked: &no_hooked,
    };
    if !emu.side_begin(rec) {
        return false;
    }
    let r = std::panic::catch_unwind(AssertUnwindSafe(|| crate::entity_render::render_entity_ec(&mut Ec::Side(sc), e, &view, None)));
    emu.side_end();
    match r {
        Ok(()) => true,
        Err(p) => {
            // (it stopped inside a region maybe)
            crate::vk_entity_sink::reset_regions();
            if std::env::var_os("MC_ENTITY_PAR_DEBUG").is_some() {
                static SHOWN: AtomicU32 = AtomicU32::new(0);
                if SHOWN.fetch_add(1, Ordering::Relaxed) < 60 {
                    eprintln!("[entity_parallel] stopped at {:?} for {}", rec.aborted(), crate::occlusion::describe(e));
                }
            }
            if !p.is::<SideAbort>() && shared.panics.fetch_add(1, Ordering::Relaxed) + 1 >= 3 {
                eprintln!("[entity_parallel] a worker's renderer panicked three times: the entities are drawn by the frame's thread from now on");
                shared.off.store(true, Ordering::Relaxed);
            }
            false
        }
    }
}

/// `MC_ENTITY_PAR_WAIT=1`, the picture gate's: a job is always made by a worker (never taken back, the guard against slow workers is off), so that every
/// path of the renderer is compared.
fn wait_mode() -> bool {
    static WAIT: OnceLock<bool> = OnceLock::new();
    *WAIT.get_or_init(|| std::env::var("MC_ENTITY_PAR_WAIT").is_ok_and(|v| v.trim() == "1"))
}

/// What the frame's thread does with the workers in one `render_entities`.
pub struct Frame {
    shared: Arc<Shared>,
    emu: Arc<Emu>,
    st: RefCell<St>,
    /// Nanoseconds the frame's thread spent waiting for a worker that had a job (the guard against workers that do not get a core).
    waited: Cell<u64>,
}

struct St {
    /// The jobs of the entities not queued yet, in the order they are drawn.
    pending: VecDeque<Box<Job>>,
    #[allow(clippy::vec_box)]
    spare: Vec<Box<Job>>,
    /// Whether this frame hands entities to the workers (the frame before had enough of them).
    active: bool,
    eligible: u32,
    target: Option<u64>,
    submitted: u32,
    replayed: u32,
    redone: u32,
}

/// Frames in a row in which the frame's thread waited long for the workers, and frames left in which they are not used: a machine whose cores are busy with
/// other work (the workers are descheduled with a job in their hands) is faster without them.
static STRIKES: AtomicU32 = AtomicU32::new(0);
static COOLDOWN: AtomicU32 = AtomicU32::new(0);
/// A frame that waited this long (ns) for its workers is a strike; this many in a row switch them off for [`COOLDOWN_FRAMES`].
const WAIT_LIMIT_NS: u64 = 150_000;
const STRIKE_LIMIT: u32 = 3;
const COOLDOWN_FRAMES: u32 = 240;

/// The number of entities of the last frame the workers could draw.
static PREV_ELIGIBLE: AtomicU32 = AtomicU32::new(0);

impl Frame {
    /// The frame's use of the workers, or None (the switch is off, the emulator does not queue for a worker, the entity code is not the native
    /// one, an audit is on, the tesselator carries an offset ...): every entity is drawn by the frame's thread.
    pub fn new(setup: FrameSetup) -> Option<Frame> {
        if !super::enabled() || !crate::entity_sink::native() {
            return None;
        }
        if crate::occlusion_audit::enabled() || crate::occlusion_audit::leak::enabled() || crate::entity_model::is_dry() {
            return None;
        }
        let emu = crate::vk_entity_sink::threaded_emu()?;
        let shared = shared()?;
        if shared.off.load(Ordering::Relaxed) {
            return None;
        }
        let table = crate::sky::brightness_table(setup.dimension);
        *shared.frame.lock().unwrap_or_else(|e| e.into_inner()) = Some(FrameIn {
            chunks: setup.chunks,
            has_sky: setup.has_sky,
            dark: setup.dark,
            bounds: setup.bounds,
            table,
            cam: setup.cam,
            partial: setup.partial,
            yaw: setup.yaw,
            pitch: setup.pitch,
            fancy: setup.fancy,
            display_gui: setup.display_gui,
            camera: setup.camera,
            target: setup.target,
            perspective: setup.perspective,
            tess_offset: setup.tess_offset,
        });
        // (workers that went to sleep since the last frame wake now, one wake-up for all of them, before the first job)
        shared.wake_all();
        let min = std::env::var("MC_ENTITY_PAR_MIN").ok().and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or(MIN_JOBS);
        let cooling = COOLDOWN.load(Ordering::Relaxed) > 0;
        if cooling {
            COOLDOWN.fetch_sub(1, Ordering::Relaxed);
        }
        let active = !cooling && PREV_ELIGIBLE.load(Ordering::Relaxed) >= min;
        let spare = if active { std::mem::take(&mut *shared.free.lock().unwrap_or_else(|e| e.into_inner())) } else { Vec::new() };
        Some(Frame { shared: Arc::clone(shared), emu, st: RefCell::new(St { pending: VecDeque::new(), spare, active, eligible: 0, target: setup.target, submitted: 0, replayed: 0, redone: 0 }), waited: Cell::new(0) })
    }

    /// Hands the entity to a worker, if one may draw it (true: it is drawn here, in this order: when its recording is queued, which is soon after a worker
    /// has made it). `light` is the entity's light level as the frame's thread reads it. The recordings of the entities offered before that are whole by
    /// now are queued here too, so that the emulator's worker has commands to run while the frame's thread goes on with the next entity's verdict.
    pub fn offer(&self, ctx: &mut Ctx, view: &View, e: &Entity, light: i32) -> bool {
        {
            let mut st = self.st.borrow_mut();
            if !super::eligible(e, st.target) {
                return false;
            }
            st.eligible += 1;
            if !st.active {
                return false;
            }
            let job = st.spare.pop().unwrap_or_else(|| Box::new(Job::new()));
            job.e.set(e as *const Entity);
            job.light.set(light);
            job.state.store(QUEUED, Ordering::Relaxed);
            let p = &*job as *const Job;
            if !self.shared.submit(p) {
                st.spare.push(job);
                return false;
            }
            st.pending.push_back(job);
            st.submitted += 1;
            // (a worker that fell asleep while the frame's thread was busy elsewhere: a wake-up every so many jobs)
            if st.submitted.is_multiple_of(32) {
                self.shared.wake_all();
            }
        }
        self.drain(ctx, view, false);
        true
    }

    /// Draws what the workers were given, in the order it was given: each recording queued, or the entity drawn here when the worker could not
    /// make it. Before anything else the frame's thread draws.
    pub fn flush(&self, ctx: &mut Ctx, view: &View) {
        self.drain(ctx, view, true);
    }

    /// Settles the jobs at the front of the list: those whose worker has finished, or all of them (waiting for the workers).
    fn drain(&self, ctx: &mut Ctx, view: &View, all: bool) {
        loop {
            let job = {
                let mut st = self.st.borrow_mut();
                match st.pending.front() {
                    Some(j) if all || matches!(j.state.load(Ordering::Acquire), DONE | FAILED) => st.pending.pop_front().expect("the job at the front"),
                    _ => return,
                }
            };
            // SAFETY: the job's entity lives as long as the frame
            let e = unsafe { &*job.e.get() };
            let ok = self.wait(&job);
            if ok {
                self.replay(&job, e, ctx, view);
            } else {
                crate::entity_render::render_entity(ctx, e, view);
            }
            let mut st = self.st.borrow_mut();
            if ok {
                st.replayed += 1;
            } else {
                st.redone += 1;
            }
            st.spare.push(job);
        }
    }

    /// Whether the job's recording is whole: waits for the worker that has it; a job no worker has started is taken back (false).
    fn wait(&self, job: &Job) -> bool {
        if !wait_mode()
            && job.state.compare_exchange(QUEUED, TAKEN, Ordering::AcqRel, Ordering::Acquire).is_ok()
        {
            return false;
        }
        let mut n = 0u32;
        let mut since = None;
        loop {
            match job.state.load(Ordering::Acquire) {
                DONE | FAILED | TAKEN => {
                    if let Some(t) = since {
                        self.waited.set(self.waited.get() + Instant::elapsed(&t).as_nanos() as u64);
                    }
                    return job.state.load(Ordering::Acquire) == DONE;
                }
                state => {
                    since.get_or_insert_with(Instant::now);
                    n += 1;
                    if n.is_multiple_of(2000) && state == QUEUED {
                        // (every worker went to sleep before this job came: a wake-up)
                        self.shared.wake_all();
                    }
                    if n < 4000 {
                        std::hint::spin_loop();
                    } else {
                        std::thread::yield_now();
                    }
                }
            }
        }
    }

    /// Queues the job's recording as the frame's thread would have made the calls, and does at its marks what the worker asked for.
    fn replay(&self, job: &Job, e: &Entity, ctx: &mut Ctx, view: &View) {
        // SAFETY: the job is DONE: the frame's thread owns it again
        let (rec, sc) = unsafe { (&*job.rec.get(), &*job.sc.get()) };
        let mut from = 0usize;
        for &(at, what) in rec.marks() {
            let at = at as usize;
            self.emu.side_replay(rec, from, at);
            from = at;
            let idx = (what >> 8) as usize;
            match what & 0xFF {
                MARK_BIND => ctx.bind(&sc.strs[idx]),
                MARK_FLIGHT => crate::entity_render::flight_entity_draw(e, view, sc.vals[idx], crate::entity_render::position(e, view.partial)),
                MARK_MOB_ITEM => crate::equipment_render::mob_item_in_hand(ctx, &sc.items[idx]),
                MARK_ITEM => crate::equipment_render::item_in_hand(ctx, &sc.items[idx], 0, None),
                k => unreachable!("a recording's mark of kind {k}"),
            }
        }
        self.emu.side_replay(rec, from, rec.entries());
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        let st = self.st.get_mut();
        // (jobs the frame did not flush - an early return: no worker may still read an entity when this returns)
        for job in std::mem::take(&mut st.pending) {
            if !job.state.compare_exchange(QUEUED, TAKEN, Ordering::AcqRel, Ordering::Acquire).is_ok() {
                while job.state.load(Ordering::Acquire) == RUNNING {
                    std::hint::spin_loop();
                }
            }
            st.spare.push(job);
        }
        PREV_ELIGIBLE.store(st.eligible, Ordering::Relaxed);
        if st.submitted > 0 && !wait_mode() {
            if self.waited.get() > WAIT_LIMIT_NS {
                if STRIKES.fetch_add(1, Ordering::Relaxed) + 1 >= STRIKE_LIMIT {
                    STRIKES.store(0, Ordering::Relaxed);
                    COOLDOWN.store(COOLDOWN_FRAMES, Ordering::Relaxed);
                }
            } else {
                STRIKES.store(0, Ordering::Relaxed);
            }
        }
        crate::frame_log::count("#par_wait_us", self.waited.get() / 1000);
        SUBMITTED.fetch_add(u64::from(st.submitted), Ordering::Relaxed);
        REPLAYED.fetch_add(u64::from(st.replayed), Ordering::Relaxed);
        REDONE.fetch_add(u64::from(st.redone), Ordering::Relaxed);
        crate::frame_log::count("#par_jobs", u64::from(st.submitted));
        crate::frame_log::count("#par_used", u64::from(st.replayed));
        crate::frame_log::count("#par_redone", u64::from(st.redone));
        // (never freed: a job that was taken back may still have an entry in the queue, which a worker pops and finds taken)
        self.shared.free.lock().unwrap_or_else(|e| e.into_inner()).append(&mut st.spare);
    }
}
