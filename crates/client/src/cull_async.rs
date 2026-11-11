//! CULL-ASYNC: the occlusion proofs of the Cheap Culling option (`be_cheap_culling`, `occlusion.rs`) run on a worker thread.
//!
//! The main thread only *looks verdicts up*: the key is the 1-block eye cell, the window epoch, the object (a block entity's position, a mob's box) and the
//! versions of the sections the proof read (CULL-FARM's kept verdicts, unchanged). It never proves and never waits. An object with no verdict ready is drawn
//! as it would be if it could not be proven hidden (the proof is sufficient only: a hidden object that is drawn fails the depth test in every fragment), so a
//! verdict that comes a frame late costs a frame of drawing and nothing is ever hidden late: the frames are the same ones.
//!
//! The worker owns a *mirror* of what the proofs read: the section [`FaceMasks`] (shared, immutable `Arc`s), the version of each section and the window.
//! The renderer sends the changes as they happen (`WorldRenderer::replace` and friends), in the order they happen, so a proof the worker makes is a
//! function of the box, the budget, the eye cell and a state the renderer had; it records the sections it read with the versions it saw, and the main thread
//! accepts it only while those are still the versions (and the window epoch is the same). A verdict made against a mirror that is behind is therefore
//! never wrong: it is dropped, and asked again.
//!
//! The per-frame budget of exact proofs of moving mobs lives on the worker ([`EXACT_PER_FRAME`] per batch), so no answer depends on the order of the
//! questions: every verdict is a pure function of its key.
//!
//! The worker also *prefetches*: with a new eye cell (or a new direction of travel) the frame's objects are proven for the cells the eye is heading into,
//! so strafing finds its verdicts ready when it crosses a cell edge.
//!
//! `MC_CULL_ASYNC=0` switches it off (the proofs are made on the main thread as before); `MC_CULL_ASYNC=wait` is the gates' mode: an object without a
//! verdict waits for the worker's answer, so a picture is made with every verdict (`MC_BE_MEMO_CHECK=1` then proves each of them again here and compares).

use crate::occlusion::{quantize_out, EntKey, FaceMasks, Kept, Query, Source, BE_BUDGET, ENT_BUDGET, EXACT_PER_FRAME, QUANT_BUDGET, QUANT_STEP};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::Mutex;
use std::sync::Arc;

/// The hasher of the verdict tables (the keys are a few machine words of box bits: SipHash costs more than the lookup is worth on the frame's thread).
#[derive(Default, Clone, Copy)]
struct Fx(u64);

impl Fx {
    #[inline]
    fn add(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x517C_C1B7_2722_0A95);
    }
}

impl Hasher for Fx {
    #[inline]
    fn finish(&self) -> u64 {
        // (hashbrown takes its bucket from the low bits and its control byte from the top ones: both mixed)
        let mut h = self.0;
        h ^= h >> 33;
        h = h.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
        h ^= h >> 33;
        h
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let (chunks, rest) = bytes.as_chunks::<8>();
        for c in chunks {
            self.add(u64::from_le_bytes(*c));
        }
        for &b in rest {
            self.add(b as u64);
        }
    }

    #[inline]
    fn write_u64(&mut self, v: u64) {
        self.add(v);
    }

    #[inline]
    fn write_i32(&mut self, v: i32) {
        self.add(v as u32 as u64);
    }

    #[inline]
    fn write_usize(&mut self, v: usize) {
        self.add(v as u64);
    }
}

type HashMap<K, V> = std::collections::HashMap<K, V, BuildHasherDefault<Fx>>;
type HashSet<K> = std::collections::HashSet<K, BuildHasherDefault<Fx>>;

/// Proofs the worker has made since the start (the benches read it; the main thread's own are `Query::proofs`).
pub static ASYNC_PROOFS: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Off,
    On,
    Wait,
}

fn mode() -> Mode {
    static M: std::sync::OnceLock<Mode> = std::sync::OnceLock::new();
    *M.get_or_init(|| match std::env::var("MC_CULL_ASYNC").map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Ok("0" | "off" | "false" | "no") => Mode::Off,
        Ok("wait") => Mode::Wait,
        _ => Mode::On,
    })
}

/// The proofs of the Cheap Culling option are made on the worker thread (`MC_CULL_ASYNC`, default on).
pub fn enabled() -> bool {
    mode() != Mode::Off
}

/// `MC_CULL_ASYNC=wait`: a question without an answer waits for the worker (the gates' mode).
pub(crate) fn wait_mode_on() -> bool {
    mode() == Mode::Wait
}

/// An eye cell (`occlusion::EYE_CELL` blocks), by index.
type EyeCell = [i64; 3];
/// The columns `(x0, x1, z0, z1)` (inclusive) the render window holds.
pub type Rect = (i32, i32, i32, i32);
type SecKey = (i32, i32, i32);

/// What an object asks of the worker.
#[derive(Clone, Copy)]
pub(crate) enum Job {
    /// The block entity at `pos` with the box `b`: the proof of `BE_BUDGET`.
    Be { pos: SecKey, b: [f64; 6] },
    /// The exact box of a mob (or a frame): the proof of `ENT_BUDGET`.
    Ent { b: [f64; 6] },
    /// A mover: its coarse box (`QUANT_BUDGET`), and when that is not hidden its exact box (within the worker's budget).
    Mover { b: [f64; 6] },
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum ResKey {
    Be(SecKey),
    Ent(EntKey),
}

impl Job {
    /// The verdict this job is for (a mover: the coarse box's).
    fn key(&self) -> ResKey {
        match *self {
            Job::Be { pos, .. } => ResKey::Be(pos),
            Job::Ent { b } => ResKey::Ent((b.map(f64::to_bits), ENT_BUDGET)),
            Job::Mover { b } => ResKey::Ent((quantize_out(b, QUANT_STEP).map(f64::to_bits), QUANT_BUDGET)),
        }
    }
}

/// The two kinds of question (a frame's block entities and its mobs have their own "send everything" state).
#[derive(Clone, Copy)]
pub(crate) enum Class {
    Be = 0,
    Ent = 1,
}

struct Req {
    job: Job,
    /// The main thread has no verdict for this job at the eye cell it asks from (else the job only feeds the prefetch).
    need: bool,
}

struct Batch {
    cell: EyeCell,
    /// The direction the eye moves in (per axis -1, 0, 1).
    dir: [i8; 3],
    jobs: Vec<Req>,
    /// `MC_CULL_ASYNC=wait`: the main thread waits for the worker to report this batch done.
    ticket: Option<u64>,
}

enum ToWorker {
    /// The faces of a section (None: it has none that count) and its version.
    Section(SecKey, Option<Arc<FaceMasks>>, u64),
    Clear,
    Window(u64, Option<Rect>),
    Batch(Batch),
}

/// What the main thread tells the worker: a list the worker takes whole. Not a channel: a channel's `send` wakes a parked receiver (a futex call on the frame's
/// thread, up to a millisecond on a busy machine), and the main thread must not wait for anything. The worker polls it (see [`worker`]).
struct Inbox {
    q: Mutex<Vec<ToWorker>>,
    closed: AtomicBool,
}

/// The main thread's end of the [`Inbox`]; dropping it tells the worker to end.
struct Mailbox(Arc<Inbox>);

impl Mailbox {
    fn send(&self, msg: ToWorker) {
        self.0.q.lock().unwrap_or_else(|e| e.into_inner()).push(msg);
    }
}

impl Drop for Mailbox {
    fn drop(&mut self) {
        self.0.closed.store(true, Ordering::Release);
    }
}

struct Res {
    cell: EyeCell,
    /// The window epoch of the mirror the proof was made against.
    win: u64,
    key: ResKey,
    kept: Kept,
}

struct FromWorker {
    results: Vec<Res>,
    /// The ticket of a `wait` batch that is finished (0: none).
    done: u64,
}

// ---------------------------------------------------------------------------------------------------------------------
// the main thread's side

/// The time the main thread spent in each part of this module since the last [`take_main_ns`] (the farm bench's `#cull_ns_*`; only while `MC_FRAME_LOG` is on).
static MAIN_NS: [AtomicU64; 5] = [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)];

/// The names of [`take_main_ns`]'s parts.
pub const PARTS: [&str; 5] = ["#cull_ns_begin", "#cull_ns_get", "#cull_ns_ask", "#cull_ns_note", "#cull_ns_end"];

/// Nanoseconds the main thread has spent in each part of the verdict tables since the last call.
pub fn take_main_ns() -> [u64; 5] {
    [0, 1, 2, 3, 4].map(|i| MAIN_NS[i].swap(0, Ordering::Relaxed))
}

struct Timed(usize, Option<std::time::Instant>);

impl Timed {
    #[inline]
    fn new(part: usize) -> Self {
        Self(part, crate::frame_log::enabled().then(std::time::Instant::now))
    }
}

impl Drop for Timed {
    fn drop(&mut self) {
        if let Some(t) = self.1 {
            MAIN_NS[self.0].fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
        }
    }
}

/// The most eye cells whose verdicts are kept (the cell of the frame, the ones ahead and the ones just left).
const MAX_CELLS: usize = 8;
/// Frames' worth of ticks (a query is a tick) a question is not asked again while its answer is on the way.
const PENDING_TICKS: u64 = 12;
/// The entries a cell's table may hold before the ones not used lately are dropped.
const ENT_CAP: usize = 4096;
const BE_CAP: usize = 1 << 16;

struct Entry {
    kept: Kept,
    used: u64,
}

struct CellTable {
    cell: EyeCell,
    used: u64,
    be: HashMap<SecKey, Entry>,
    ent: HashMap<EntKey, Entry>,
    /// When each question was asked (not asked again while it is on its way).
    asked: HashMap<ResKey, u64>,
}

impl CellTable {
    fn new(cell: EyeCell, tick: u64) -> Self {
        Self { cell, used: tick, be: HashMap::default(), ent: HashMap::default(), asked: HashMap::default() }
    }
}

type Sig = (EyeCell, [i8; 3]);

struct State {
    tx: Option<Mailbox>,
    rx: Option<Receiver<FromWorker>>,
    /// The window epoch the tables are for.
    win: u64,
    cells: Vec<CellTable>,
    /// The cell of the frame.
    cell: EyeCell,
    tick: u64,
    eye_prev: Option<[f64; 3]>,
    still: u32,
    dir: [i8; 3],
    /// What the worker was last told of the window.
    sent_win: Option<(u64, Option<Rect>)>,
    /// What the worker was last sent in full (the objects that have a verdict too) for each class.
    sent_sig: [Option<Sig>; 2],
    /// This frame sends the whole list for the class (the cell or the direction is not the one sent last).
    full: [bool; 2],
    used: [bool; 2],
    jobs: Vec<Req>,
    seen: HashSet<ResKey>,
    ticket: u64,
}

/// The worker of one renderer, and the verdicts it has made. Lives in the `WorldRenderer`; inactive (no thread) until a frame asks for it.
pub struct Handle {
    st: RefCell<State>,
    active: Cell<bool>,
    dead: Cell<bool>,
}

impl Default for Handle {
    fn default() -> Self {
        Self::new()
    }
}

impl Handle {
    pub fn new() -> Self {
        Self {
            st: RefCell::new(State {
                tx: None,
                rx: None,
                win: 0,
                cells: Vec::new(),
                cell: [0; 3],
                tick: 0,
                eye_prev: None,
                still: 0,
                dir: [0; 3],
                sent_win: None,
                sent_sig: [None; 2],
                full: [false; 2],
                used: [false; 2],
                jobs: Vec::new(),
                seen: HashSet::default(),
                ticket: 0,
            }),
            active: Cell::new(false),
            dead: Cell::new(false),
        }
    }

    /// The worker runs (the renderer sends it what it changes).
    pub fn is_active(&self) -> bool {
        self.active.get()
    }

    /// The worker is gone (it panicked): the proofs stay on the main thread.
    pub fn is_dead(&self) -> bool {
        self.dead.get()
    }

    /// Starts the worker with an empty mirror. The caller sends the state with [`Handle::section`] and [`Handle::window`] now.
    pub fn activate(&self) {
        if self.active.get() || self.dead.get() {
            return;
        }
        let inbox = Arc::new(Inbox { q: Mutex::new(Vec::new()), closed: AtomicBool::new(false) });
        let (wtx, rx) = channel();
        let winbox = inbox.clone();
        let spawned = std::thread::Builder::new().name("cull-async".into()).spawn(move || worker(winbox, wtx));
        if spawned.is_err() {
            self.dead.set(true);
            return;
        }
        let mut st = self.st.borrow_mut();
        st.tx = Some(Mailbox(inbox));
        st.rx = Some(rx);
        st.cells.clear();
        st.sent_win = None;
        st.sent_sig = [None; 2];
        st.jobs.clear();
        st.seen.clear();
        self.active.set(true);
    }

    /// Stops the worker (it ends when its channel closes) and forgets its verdicts.
    pub fn deactivate(&self) {
        if !self.active.replace(false) {
            return;
        }
        let mut st = self.st.borrow_mut();
        st.tx = None;
        st.rx = None;
        st.cells.clear();
        st.jobs.clear();
        st.seen.clear();
    }

    fn send(&self, st: &mut State, msg: ToWorker) {
        if let Some(tx) = st.tx.as_ref() {
            tx.send(msg);
        }
    }

    /// The worker's end of the results is gone (it panicked): no more proofs off the main thread, they are made here again.
    fn worker_gone(&self, st: &mut State) {
        st.tx = None;
        st.rx = None;
        st.cells.clear();
        self.active.set(false);
        self.dead.set(true);
    }

    /// The renderer's faces of a section (what `Source::masks` answers for it, apart from the window) and its version changed.
    pub fn section(&self, key: SecKey, masks: Option<Arc<FaceMasks>>, ver: u64) {
        if self.active.get() {
            self.send(&mut self.st.borrow_mut(), ToWorker::Section(key, masks, ver));
        }
    }

    /// The renderer dropped every section (another world).
    pub fn clear(&self) {
        if self.active.get() {
            self.send(&mut self.st.borrow_mut(), ToWorker::Clear);
        }
    }

    /// The window (its epoch and the columns it holds, None while it is not placed), sent when it is not what the worker was told last.
    pub fn window(&self, win: u64, rect: Option<Rect>) {
        if !self.active.get() {
            return;
        }
        let mut st = self.st.borrow_mut();
        if st.sent_win != Some((win, rect)) {
            st.sent_win = Some((win, rect));
            self.send(&mut st, ToWorker::Window(win, rect));
        }
    }

    /// (tests) How many verdicts of block entities and mobs are ready for the cell.
    #[cfg(test)]
    pub(crate) fn ready_in(&self, cell: EyeCell) -> usize {
        let mut st = self.st.borrow_mut();
        let _ = drain(&mut st);
        st.cells.iter().find(|t| t.cell == cell).map_or(0, |t| t.be.len() + t.ent.len())
    }

    pub(crate) fn wait_mode(&self) -> bool {
        wait_mode_on()
    }

    /// A query of the frame for the eye cell `cell` and window epoch `win` starts: the answers that came are taken in. False when there is no worker.
    pub(crate) fn begin(&self, cell: EyeCell, win: u64, eye: [f64; 3]) -> bool {
        let _t = Timed::new(0);
        if !self.active.get() {
            return false;
        }
        let mut st = self.st.borrow_mut();
        st.tick += 1;
        if st.win != win {
            st.cells.clear();
            st.win = win;
        }
        st.cell = cell;
        if drain(&mut st) {
            self.worker_gone(&mut st);
            return false;
        }
        // the direction of travel (a bobbing eye is not a moving one: a threshold per axis)
        match st.eye_prev {
            Some(p) if p == eye => {
                st.still += 1;
                if st.still >= 4 {
                    st.dir = [0; 3];
                }
            }
            Some(p) => {
                st.still = 0;
                let t = [0.01, 0.04, 0.01];
                st.dir = [0, 1, 2].map(|a| if eye[a] - p[a] > t[a] { 1 } else if eye[a] - p[a] < -t[a] { -1 } else { 0 });
            }
            None => {}
        }
        st.eye_prev = Some(eye);
        let tick = st.tick;
        let i = table_index(&mut st.cells, cell, tick);
        let t = &mut st.cells[i];
        if t.ent.len() > ENT_CAP {
            t.ent.retain(|_, e| e.used + 16 >= tick);
        }
        if t.be.len() > BE_CAP {
            t.be.clear();
        }
        if t.asked.len() > 2 * ENT_CAP {
            t.asked.retain(|_, &mut a| a + PENDING_TICKS >= tick);
        }
        let sig = (cell, st.dir);
        let wait = wait_mode_on();
        st.full = [0, 1].map(|c| !wait && st.sent_sig[c] != Some(sig));
        st.used = [false; 2];
        st.jobs.clear();
        st.seen.clear();
        true
    }

    /// The verdict of the block entity at `pos` for the frame's cell, if one is ready and `valid` says it still stands.
    pub(crate) fn be_get(&self, pos: SecKey, valid: &dyn Fn(&mut Kept) -> bool) -> Option<bool> {
        let _t = Timed::new(1);
        let mut st = self.st.borrow_mut();
        let (cell, tick) = (st.cell, st.tick);
        let t = st.cells.iter_mut().find(|t| t.cell == cell)?;
        let e = t.be.get_mut(&pos)?;
        if valid(&mut e.kept) {
            e.used = tick;
            return Some(e.kept.hidden);
        }
        t.be.remove(&pos);
        t.asked.remove(&ResKey::Be(pos));
        None
    }

    /// The verdict of the mob box `key` for the frame's cell, if one is ready and `valid` says it still stands.
    pub(crate) fn ent_get(&self, key: EntKey, valid: &dyn Fn(&mut Kept) -> bool) -> Option<bool> {
        let _t = Timed::new(1);
        let mut st = self.st.borrow_mut();
        let (cell, tick) = (st.cell, st.tick);
        let t = st.cells.iter_mut().find(|t| t.cell == cell)?;
        let e = t.ent.get_mut(&key)?;
        if valid(&mut e.kept) {
            e.used = tick;
            return Some(e.kept.hidden);
        }
        t.ent.remove(&key);
        t.asked.remove(&ResKey::Ent(key));
        None
    }

    /// The frame has no verdict for `job`: the worker is asked (once while the answer is on its way).
    pub(crate) fn ask(&self, class: Class, job: Job) {
        let _t = Timed::new(2);
        let mut st = self.st.borrow_mut();
        if st.tx.is_none() {
            return;
        }
        let key = job.key();
        if !st.seen.insert(key) {
            return;
        }
        if !wait_mode_on() {
            let (cell, tick) = (st.cell, st.tick);
            if let Some(t) = st.cells.iter_mut().find(|t| t.cell == cell) {
                if t.asked.get(&key).is_some_and(|&a| a + PENDING_TICKS >= tick) {
                    return;
                }
                t.asked.insert(key, tick);
            }
        }
        st.used[class as usize] = true;
        st.jobs.push(Req { job, need: true });
    }

    /// The frame has a verdict for `job`: when the whole list is being sent (a new cell or direction) the worker learns of it for its prefetch.
    pub(crate) fn note(&self, class: Class, job: Job) {
        let _t = Timed::new(3);
        let mut st = self.st.borrow_mut();
        if !st.full[class as usize] || st.tx.is_none() {
            return;
        }
        if st.seen.insert(job.key()) {
            st.used[class as usize] = true;
            st.jobs.push(Req { job, need: false });
        }
    }

    /// `MC_CULL_ASYNC=wait`: the questions asked are sent now and the worker's answers waited for.
    pub(crate) fn wait(&self) {
        let mut st = self.st.borrow_mut();
        if st.tx.is_none() || st.jobs.is_empty() {
            return;
        }
        st.ticket += 1;
        let ticket = st.ticket;
        let jobs = std::mem::take(&mut st.jobs);
        let batch = Batch { cell: st.cell, dir: [0; 3], jobs, ticket: Some(ticket) };
        self.send(&mut st, ToWorker::Batch(batch));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            let Some(rx) = st.rx.as_ref() else { return };
            match rx.recv_timeout(left) {
                Ok(m) => {
                    let done = m.done;
                    import(&mut st, m);
                    if done >= ticket {
                        return;
                    }
                }
                Err(_) => return,
            }
        }
    }

    /// The frame's query is over: what it asked, and (a new cell or direction) the objects it found answered, go to the worker.
    pub(crate) fn end(&self) {
        let _t = Timed::new(4);
        let mut st = self.st.borrow_mut();
        if st.tx.is_none() {
            return;
        }
        let sig = (st.cell, st.dir);
        for c in 0..2 {
            if st.used[c] && st.full[c] {
                st.sent_sig[c] = Some(sig);
            }
        }
        st.seen.clear();
        if st.jobs.is_empty() {
            return;
        }
        let jobs = std::mem::take(&mut st.jobs);
        let batch = Batch { cell: st.cell, dir: st.dir, jobs, ticket: None };
        self.send(&mut st, ToWorker::Batch(batch));
    }
}

/// The table of `cell` (made when there is none; the least recently used one goes when there are too many).
fn table_index(cells: &mut Vec<CellTable>, cell: EyeCell, tick: u64) -> usize {
    if let Some(i) = cells.iter().position(|t| t.cell == cell) {
        cells[i].used = tick;
        return i;
    }
    if cells.len() >= MAX_CELLS {
        if let Some(i) = (0..cells.len()).min_by_key(|&i| cells[i].used) {
            cells.swap_remove(i);
        }
    }
    cells.push(CellTable::new(cell, tick));
    cells.len() - 1
}

/// Takes in what the worker has made; true when the worker is gone.
fn drain(st: &mut State) -> bool {
    loop {
        match st.rx.as_ref().map(|rx| rx.try_recv()) {
            Some(Ok(m)) => import(st, m),
            Some(Err(TryRecvError::Disconnected)) => return true,
            _ => return false,
        }
    }
}

/// Takes the worker's verdicts in (those made against another window are dropped). A verdict is marked "never checked" (`any` 0): the first ask checks the
/// versions of the sections it read.
fn import(st: &mut State, m: FromWorker) {
    let tick = st.tick;
    for r in m.results {
        if r.win != st.win {
            continue;
        }
        let i = table_index(&mut st.cells, r.cell, tick);
        let t = &mut st.cells[i];
        t.asked.remove(&r.key);
        let mut kept = r.kept;
        kept.any = 0;
        let e = Entry { kept, used: tick };
        match r.key {
            ResKey::Be(p) => {
                t.be.insert(p, e);
            }
            ResKey::Ent(k) => {
                t.ent.insert(k, e);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// the worker

/// What the proofs read, as the renderer had it: the faces of the sections, their versions and the window.
#[derive(Default)]
struct Mirror {
    masks: HashMap<SecKey, Arc<FaceMasks>>,
    ver: HashMap<SecKey, u64>,
    win: u64,
    rect: Option<Rect>,
    /// A number that moves with every change (`Source::mask_epoch`).
    epoch: u64,
}

impl Source for Mirror {
    fn masks(&self, sx: i32, sy: i32, sz: i32) -> Option<&FaceMasks> {
        let (x0, x1, z0, z1) = self.rect?;
        if sx < x0 || sx > x1 || sz < z0 || sz > z1 {
            return None;
        }
        self.masks.get(&(sx, sy, sz)).map(|a| &**a)
    }

    fn mask_epoch(&self) -> Option<u64> {
        Some(self.epoch)
    }

    fn window_epoch(&self) -> Option<u64> {
        Some(self.win)
    }

    fn section_version(&self, key: SecKey) -> Option<u64> {
        Some(self.ver.get(&key).copied().unwrap_or(0))
    }
}

/// Proofs per step (between two looks at the channel for newer work).
const CHUNK: usize = 16;

/// The work of the newest batch: the questions, then the prefetch for the cells ahead.
struct Work {
    cell: EyeCell,
    dir: [i8; 3],
    ticket: Option<u64>,
    need: VecDeque<Job>,
    queued: HashSet<ResKey>,
    exact_left: u32,
    pf: Vec<Job>,
    pf_seen: HashSet<ResKey>,
    pf_cells: Vec<EyeCell>,
    pf_pos: Vec<usize>,
}

/// The cells an eye in `cell` moving in `dir` enters next: one step along each axis it moves on (x and z first, at most two cells: the worker's time is better
/// spent on the cells the eye is certain to enter than on the diagonal one, which it reaches through one of these).
fn ahead(cell: EyeCell, dir: [i8; 3]) -> Vec<EyeCell> {
    [0, 2, 1]
        .into_iter()
        .filter(|&a| dir[a] != 0)
        .take(2)
        .map(|a| {
            let mut c = cell;
            c[a] += dir[a] as i64;
            c
        })
        .collect()
}

impl Work {
    fn new(b: Batch) -> Self {
        let wait = b.ticket.is_some();
        let mut w = Work {
            cell: b.cell,
            dir: b.dir,
            ticket: b.ticket,
            need: VecDeque::new(),
            queued: HashSet::default(),
            exact_left: if wait { u32::MAX } else { EXACT_PER_FRAME },
            pf: Vec::new(),
            pf_seen: HashSet::default(),
            pf_cells: if wait { Vec::new() } else { ahead(b.cell, b.dir) },
            pf_pos: Vec::new(),
        };
        w.pf_pos = vec![0; w.pf_cells.len()];
        w.add(b.jobs);
        w
    }

    fn add(&mut self, jobs: Vec<Req>) {
        for r in jobs {
            let key = r.job.key();
            if r.need && self.queued.insert(key) {
                self.need.push_back(r.job);
            }
            // (an exact box is for the frame's own cell: movers' exact boxes are not asked again, and the prefetch proves the coarse ones)
            if self.ticket.is_none() && !matches!(r.job, Job::Ent { .. }) && self.pf_seen.insert(key) {
                self.pf.push(r.job);
            }
        }
    }

    /// A batch for the same cell while this one is not done: its questions join the queue, and a new direction makes a new prefetch.
    fn merge(&mut self, b: Batch) {
        self.exact_left = EXACT_PER_FRAME;
        if b.dir != self.dir {
            self.dir = b.dir;
            self.pf_cells = ahead(b.cell, b.dir);
            self.pf_pos = vec![0; self.pf_cells.len()];
        }
        self.add(b.jobs);
    }

    /// Makes up to [`CHUNK`] proofs; false when there is nothing left to do.
    fn step(&mut self, m: &Mirror, out: &mut Vec<Res>) -> bool {
        if !self.need.is_empty() {
            let q = Query::for_cell(m, self.cell);
            for _ in 0..CHUNK {
                let Some(job) = self.need.pop_front() else { break };
                prove(&q, m, self.cell, job, true, &mut self.exact_left, out);
            }
            return true;
        }
        for i in 0..self.pf_cells.len() {
            let (cell, pos) = (self.pf_cells[i], self.pf_pos[i]);
            if pos < self.pf.len() {
                let end = (pos + CHUNK).min(self.pf.len());
                let q = Query::for_cell(m, cell);
                let mut none = 0;
                for &job in &self.pf[pos..end] {
                    prove(&q, m, cell, job, false, &mut none, out);
                }
                self.pf_pos[i] = end;
                return true;
            }
        }
        false
    }
}

/// One job's proofs, as results for `cell`. `exact`: the exact box of a mover may follow its coarse one (budget `exact_left`); an exact-only job needs it too.
fn prove(q: &Query, m: &Mirror, cell: EyeCell, job: Job, exact: bool, exact_left: &mut u32, out: &mut Vec<Res>) {
    let mut push = |key: ResKey, kept: Kept| {
        ASYNC_PROOFS.fetch_add(1, Ordering::Relaxed);
        out.push(Res { cell, win: m.win, key, kept });
    };
    match job {
        Job::Be { pos, b } => push(ResKey::Be(pos), q.prove(b, BE_BUDGET, m.epoch)),
        Job::Ent { b } => {
            if exact && *exact_left > 0 {
                *exact_left -= 1;
                push(ResKey::Ent((b.map(f64::to_bits), ENT_BUDGET)), q.prove(b, ENT_BUDGET, m.epoch));
            }
        }
        Job::Mover { b } => {
            let coarse = quantize_out(b, QUANT_STEP);
            let k = q.prove(coarse, QUANT_BUDGET, m.epoch);
            let hidden = k.hidden;
            push(ResKey::Ent((coarse.map(f64::to_bits), QUANT_BUDGET)), k);
            if !hidden && exact && *exact_left > 0 {
                *exact_left -= 1;
                push(ResKey::Ent((b.map(f64::to_bits), ENT_BUDGET)), q.prove(b, ENT_BUDGET, m.epoch));
            }
        }
    }
}

/// The worker: takes what the main thread has put in the inbox, applies it in order, then makes a chunk of proofs for the newest batch; with nothing to do it
/// naps (a millisecond, four after a while without work: the main thread never wakes it, so a verdict can be that late).
fn worker(inbox: Arc<Inbox>, tx: Sender<FromWorker>) {
    let mut m = Mirror::default();
    let mut cur: Option<Work> = None;
    let mut idle = 0u32;
    loop {
        let msgs = std::mem::take(&mut *inbox.q.lock().unwrap_or_else(|e| e.into_inner()));
        if inbox.closed.load(Ordering::Acquire) {
            return;
        }
        if !msgs.is_empty() {
            idle = 0;
        }
        for msg in msgs {
            match msg {
                ToWorker::Section(key, masks, ver) => {
                    m.epoch += 1;
                    match masks {
                        Some(a) => {
                            m.masks.insert(key, a);
                        }
                        None => {
                            m.masks.remove(&key);
                        }
                    }
                    // (version 0 is "no list": the renderer keeps no entry for it, and so does the mirror)
                    if ver == 0 {
                        m.ver.remove(&key);
                    } else {
                        m.ver.insert(key, ver);
                    }
                }
                ToWorker::Clear => {
                    m.epoch += 1;
                    m.masks.clear();
                    m.ver.clear();
                }
                ToWorker::Window(win, rect) => {
                    m.epoch += 1;
                    m.win = win;
                    m.rect = rect;
                }
                ToWorker::Batch(b) => match cur.as_mut() {
                    Some(w) if b.ticket.is_none() && w.ticket.is_none() && w.cell == b.cell => w.merge(b),
                    _ => cur = Some(Work::new(b)),
                },
            }
        }
        let Some(w) = cur.as_mut() else {
            idle = idle.saturating_add(1);
            let nap = if wait_mode_on() {
                std::time::Duration::from_micros(50)
            } else if idle < 100 {
                std::time::Duration::from_millis(1)
            } else {
                std::time::Duration::from_millis(4)
            };
            std::thread::sleep(nap);
            continue;
        };
        let mut out = Vec::new();
        let more = w.step(&m, &mut out);
        let done = if more { 0 } else { w.ticket.unwrap_or(0) };
        if (!out.is_empty() || done != 0) && tx.send(FromWorker { results: out, done }).is_err() {
            return;
        }
        if !more {
            cur = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cells_ahead_follow_the_axes_of_travel() {
        assert!(ahead([0, 0, 0], [0, 0, 0]).is_empty());
        assert_eq!(ahead([5, 2, 5], [1, 0, 0]), vec![[6, 2, 5]]);
        assert_eq!(ahead([5, 2, 5], [-1, 0, 1]), vec![[4, 2, 5], [5, 2, 6]]);
        assert_eq!(ahead([5, 2, 5], [1, 1, 1]), vec![[6, 2, 5], [5, 2, 6]]);
        assert_eq!(ahead([5, 2, 5], [0, -1, 0]), vec![[5, 1, 5]]);
    }
}
