//! `emu_thread` (EP2): the emulator's work on a worker thread. The GL thread (the game's main thread) no longer runs a command: it writes the
//! command - a closure over copies of its arguments - into a block of a queue, and the worker runs the blocks in order on [`Inner`] under the
//! lock the main thread used before. The worker sees the very same command stream in the very same order, so the picture is the same bytes:
//! only *which thread* does the work changes (decision `docs/decisions/pending/ep-entity-path.md`, "emu_thread").
//!
//! What stays synchronous (a **sync point**: the GL thread hands over the block it is writing, waits until the worker has run every block,
//! then runs the command itself under the lock): every command whose result the caller reads (`glGet*`, `glIsEnabled`, `glGen*`, the handle
//! of a registered mesh), every command that reads the caller's memory after it returns or whose length depends on GL state (client vertex
//! arrays at `glDrawArrays`, `glTexImage2D` / `glTexSubImage2D` pixels, `glReadPixels`), the native passes (they record into the frame's
//! command buffers from the GL thread) and the frame's begin, end and shutdown (the renderer submits right after).
//!
//! Commands from a thread other than the first one that queued (GL itself has one current thread) run synchronously after what was handed
//! over; nothing in the client does that.
//!
//! The queue: blocks of 8-byte words, each entry `[thunk][closure]` or `[thunk][payload length, closure][payload]` (the thunk knows the
//! closure's size and gives the entry's length: a colour is 3 words, every word written is a cache line the worker reads); a full block goes to the worker
//! through a mutex-guarded deque (one lock per block, not per command); emptied blocks come back through a free list. The worker spins a
//! little before it sleeps on a condition variable; the GL thread, waiting at a sync point or for the frame before, spins a little too, then
//! parks until the worker has run a block (EMU-RT2: a wait no longer burns its CPU time).

use std::cell::{Cell, UnsafeCell};
use std::collections::VecDeque;
use std::mem::MaybeUninit;
use std::panic::AssertUnwindSafe;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use super::Inner;

/// Words (8 bytes) in a block: 2 KiB words = 16 KiB, a few hundred commands. Smaller blocks start the worker sooner; each costs one lock.
const BLOCK_WORDS: usize = 2048;

/// The words of a block (`MC_EMU_THREAD_BLOCK`, a bench knob; default [`BLOCK_WORDS`]).
fn block_words() -> usize {
    static W: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *W.get_or_init(|| std::env::var("MC_EMU_THREAD_BLOCK").ok().and_then(|v| v.trim().parse().ok()).filter(|w| *w >= 64).unwrap_or(BLOCK_WORDS))
}

/// How long the worker spins for the next block before it sleeps (`MC_EMU_THREAD_SPIN_US`, a bench knob; default 50 us).
fn worker_spin() -> Duration {
    static S: std::sync::OnceLock<Duration> = std::sync::OnceLock::new();
    *S.get_or_init(|| Duration::from_micros(std::env::var("MC_EMU_THREAD_SPIN_US").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(50)))
}
/// How long the GL thread spins at a wait before it parks (`MC_EMU_WAIT_SPIN_US`, a bench knob; default 30 us).
fn wait_spin() -> Duration {
    static S: std::sync::OnceLock<Duration> = std::sync::OnceLock::new();
    *S.get_or_init(|| Duration::from_micros(std::env::var("MC_EMU_WAIT_SPIN_US").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(30)))
}

/// Runs the entry whose closure is at the pointer and gives the entry's length in words (with the thunk's).
type Thunk = unsafe fn(*mut u8, &mut Inner) -> usize;

struct Block {
    words: Box<[MaybeUninit<u64>]>,
    used: usize,
    /// When it was handed to the worker (the frame log's pick-up latency).
    handed: Option<Instant>,
}

impl Block {
    fn new(words: usize) -> Block {
        Block { words: vec![MaybeUninit::uninit(); words.max(block_words())].into_boxed_slice(), used: 0, handed: None }
    }

    fn free(&self) -> usize {
        self.words.len() - self.used
    }

    /// Runs and consumes every entry; gives their number (the flight recorder's `rt_calls`).
    ///
    /// # Safety
    /// The block holds entries written by [`Recorder::push`] only, none run yet.
    unsafe fn run(&mut self, inner: &mut Inner) -> u64 {
        let used = std::mem::replace(&mut self.used, 0);
        let base = self.words.as_mut_ptr() as *mut u8;
        let mut at = 0;
        let mut entries = 0u64;
        while at < used {
            // SAFETY: `at` is the start of an entry (the caller's contract): its thunk, then what the thunk reads
            unsafe {
                let p = base.add(at * 8);
                let thunk: Thunk = std::ptr::read(p as *const Thunk);
                at += thunk(p.add(8), inner);
            }
            entries += 1;
        }
        entries
    }
}

const fn len_words_of_bytes(n: usize) -> usize {
    n.div_ceil(8)
}

/// Runs the closure at `p`.
///
/// # Safety
/// `p` holds an `F` written by [`Threaded::push`].
unsafe fn thunk<F: FnOnce(&mut Inner)>(p: *mut u8, inner: &mut Inner) -> usize {
    // SAFETY: the caller's contract; the entry is run once (the block's `used` was reset before)
    unsafe { std::ptr::read(p as *const F)(inner) };
    1 + len_words_of_bytes(std::mem::size_of::<F>())
}

/// A closure with a payload: the payload's length, then the closure; the payload follows at the next word.
struct WithPayload<F> {
    len: usize,
    f: F,
}

/// Runs the closure at `p` with the payload that follows it.
///
/// # Safety
/// `p` holds a `WithPayload<F>` written by [`Threaded::push_with`] and its payload.
unsafe fn thunk_with<F: FnOnce(&mut Inner, &[u8])>(p: *mut u8, inner: &mut Inner) -> usize {
    let words = len_words_of_bytes(std::mem::size_of::<WithPayload<F>>());
    // SAFETY: the caller's contract; the entry is run once
    unsafe {
        let w = std::ptr::read(p as *const WithPayload<F>);
        (w.f)(inner, std::slice::from_raw_parts(p.add(words * 8), w.len));
        1 + words + len_words_of_bytes(w.len)
    }
}

/// What the worker and the GL thread share.
struct Shared {
    queue: Mutex<VecDeque<Block>>,
    wake: Condvar,
    sleeping: AtomicBool,
    stop: AtomicBool,
    /// Blocks handed over / run (the GL thread waits for `done == submitted`).
    submitted: AtomicU64,
    done: AtomicU64,
    free: Mutex<Vec<Block>>,
    /// The first panic of a command on the worker: raised again on the GL thread at its next sync point.
    panic: Mutex<Option<Box<dyn std::any::Any + Send>>>,
    /// The worker's busy time (ns), the GL thread's waits at sync points (ns) and their number, since the last [`Threaded::take_stats`].
    busy_ns: AtomicU64,
    wait_ns: AtomicU64,
    /// The longest wait of the frame so far (ns) and where it was asked for (the frame log).
    worst_ns: AtomicU64,
    worst_line: AtomicU32,
    worst_file: Mutex<&'static str>,
    /// The longest time of the frame between a block being handed over and the worker taking it (ns), and the longest wait for the emulator's lock.
    pickup_ns: AtomicU64,
    lock_ns: AtomicU64,
    /// The longest the worker slept on its condition variable in the frame (ns), the wake-up included.
    sleep_ns: AtomicU64,
    /// Parked waits of the frame thread that ended by their 2 ms timeout instead of a wake-up.
    park_timeouts: AtomicU64,
    syncs: AtomicU64,
    /// The GL thread is parked in [`Threaded::wait_until`]: the worker wakes it after each block it ran.
    parked: AtomicBool,
    park: Mutex<()>,
    unpark: Condvar,
}

/// The GL thread's side: the block being written.
struct Recorder {
    block: Option<Block>,
    /// C10 (`hud_cache`): the entries written since [`Threaded::cap_begin`], copied as they are queued.
    cap: Option<Capture>,
}

/// The entries of a stretch of the command stream, as the queue holds them (see [`StreamRec`]).
struct Capture {
    words: Vec<MaybeUninit<u64>>,
    lens: Vec<u32>,
    /// False once something in the stretch cannot be replayed (a sync point, an upload, a closure that owns memory ...).
    clean: bool,
}

/// C10: a recorded stretch of the command stream: the queue entries (a thunk word, the closure's words, a payload) of the commands made
/// between [`Emu::stream_begin`] and [`Emu::stream_end`], to be queued again byte for byte by [`Emu::stream_replay`]. Only stretches whose
/// closures own nothing (no drop glue) and that held no sync point are kept, so queueing the same entry twice is queueing the same command
/// twice: the worker runs it from its own copy of the words.
pub struct StreamRec {
    words: Vec<MaybeUninit<u64>>,
    lens: Vec<u32>,
}

impl StreamRec {
    /// The entries in it.
    pub fn entries(&self) -> usize {
        self.lens.len()
    }

    /// The bytes it holds.
    pub fn bytes(&self) -> usize {
        self.words.len() * 8
    }

    /// The first entry whose words differ from the other's, or None when they are the same stream (the check mode of `hud_cache`). The
    /// words of a closure can hold padding, which no copy preserves; the comparison is over the entries' lengths and the words as written,
    /// padding included, so a difference may be padding (the caller reports the entry).
    pub fn describe(&self, other: &StreamRec, entry: usize) -> String {
        let (mut a, mut b) = (0usize, 0usize);
        for (la, lb) in self.lens.iter().zip(&other.lens).take(entry) {
            a += *la as usize;
            b += *lb as usize;
        }
        let n = self.lens.get(entry).copied().unwrap_or(0) as usize;
        let n2 = other.lens.get(entry).copied().unwrap_or(0) as usize;
        let show = |r: &StreamRec, at: usize, n: usize| -> String {
            // SAFETY: words the queue wrote; a debugging print
            let w = unsafe { std::slice::from_raw_parts(r.words.as_ptr().add(at) as *const u64, n.min(r.words.len() - at)) };
            w.iter().map(|x| format!("{x:016x}")).collect::<Vec<_>>().join(" ")
        };
        format!("stored [{}] / now [{}]", show(self, a, n), show(other, b, n2))
    }

    pub fn first_difference(&self, other: &StreamRec) -> Option<usize> {
        let (mut a, mut b) = (0usize, 0usize);
        for (k, (la, lb)) in self.lens.iter().zip(&other.lens).enumerate() {
            if la != lb {
                return Some(k);
            }
            let n = *la as usize;
            // SAFETY: both are words the queue wrote (a check mode: a padding word may differ and is reported)
            let (wa, wb) = unsafe {
                (
                    std::slice::from_raw_parts(self.words.as_ptr().add(a) as *const u64, n),
                    std::slice::from_raw_parts(other.words.as_ptr().add(b) as *const u64, n),
                )
            };
            if wa != wb {
                return Some(k);
            }
            a += n;
            b += n;
        }
        (self.lens.len() != other.lens.len()).then_some(self.lens.len().min(other.lens.len()))
    }
}

thread_local! {
    /// A per-thread marker: its address tells the threads apart (cheaper than `thread::current().id()`).
    static MARK: Cell<u8> = const { Cell::new(0) };
}

/// What tells this thread from the others: the thread environment block's own address on Windows x64 (one load), else a thread-local's address.
#[inline(always)]
fn thread_mark() -> usize {
    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        let teb: usize;
        // SAFETY: `gs:[0x30]` is the TEB's self pointer (`NT_TIB.Self`) on every Windows x64 thread
        unsafe { std::arch::asm!("mov {}, gs:[0x30]", out(reg) teb, options(nostack, readonly, preserves_flags, pure)) };
        teb
    }
    #[cfg(not(all(windows, target_arch = "x86_64")))]
    {
        MARK.with(|m| m as *const Cell<u8> as usize)
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------------
// GP-3 C8: commands recorded by a thread that is not the emulator's GL thread

/// The commands a worker thread of the client's entity pool made while it recorded (see [`super::Emu::side_begin`]): the entries the queue
/// would have held (a thunk word, the closure, a payload), in order, and the places where the frame's thread has to do something of its own
/// (a texture bind that may load the texture, the flight recorder) before the entries that follow. The frame's thread queues them with
/// [`super::Emu::side_replay`], which is the same as if it had made the calls itself: the worker thread that runs the queue sees the same
/// commands in the same order.
///
/// A closure that owns memory is moved by the replay (once); a recording that is dropped or cleared without its replay leaks what its closures
/// own (the entries are bytes, no drop glue runs).
#[derive(Default)]
pub struct SideRec {
    words: Vec<MaybeUninit<u64>>,
    lens: Vec<u32>,
    /// `(entries made before it, what)` of the places the frame's thread acts at.
    marks: Vec<(u32, u32)>,
    /// Where a sync point stopped the recording (the first one), when one did.
    aborted: Option<(&'static str, u32)>,
}

impl SideRec {
    /// Forgets everything (the allocations stay).
    pub fn clear(&mut self) {
        self.words.clear();
        self.lens.clear();
        self.marks.clear();
        self.aborted = None;
    }

    /// Entries recorded.
    pub fn entries(&self) -> usize {
        self.lens.len()
    }

    /// The places the frame's thread acts at: `(entries before it, the id the recorder gave)`.
    pub fn marks(&self) -> &[(u32, u32)] {
        &self.marks
    }

    /// Where a sync point ended the recording.
    pub fn aborted(&self) -> Option<(&'static str, u32)> {
        self.aborted
    }

    /// The bytes it holds.
    pub fn bytes(&self) -> usize {
        self.words.len() * 8
    }

    fn reserve(&mut self, words: usize) -> *mut u8 {
        let at = self.words.len();
        // (zeroed, so the padding of a closure is the same in two recordings of the same commands: `Capture`'s rule)
        self.words.resize(at + words, MaybeUninit::new(0));
        self.lens.push(words as u32);
        // SAFETY: `at` is within the vector now
        unsafe { (self.words.as_mut_ptr() as *mut u8).add(at * 8) }
    }

    fn push<F: FnOnce(&mut Inner) + Send + 'static>(&mut self, f: F) {
        const { assert!(std::mem::align_of::<F>() <= 8, "a queued command's closure must be 8-aligned at most") };
        let words = 1 + len_words_of_bytes(std::mem::size_of::<F>());
        let p = self.reserve(words);
        // SAFETY: `reserve` gave room for the entry
        unsafe {
            std::ptr::write(p as *mut Thunk, thunk::<F> as Thunk);
            std::ptr::write(p.add(8) as *mut F, f);
        }
    }

    fn push_with<F: FnOnce(&mut Inner, &[u8]) + Send + 'static>(&mut self, payload: &[u8], f: F) {
        const { assert!(std::mem::align_of::<F>() <= 8, "a queued command's closure must be 8-aligned at most") };
        let words = len_words_of_bytes(std::mem::size_of::<WithPayload<F>>());
        let total = 1 + words + len_words_of_bytes(payload.len());
        let p = self.reserve(total);
        // SAFETY: `reserve` gave room for the entry
        unsafe {
            std::ptr::write(p as *mut Thunk, thunk_with::<F> as Thunk);
            std::ptr::write(p.add(8) as *mut WithPayload<F>, WithPayload { len: payload.len(), f });
            std::ptr::copy_nonoverlapping(payload.as_ptr(), p.add(8 + words * 8), payload.len());
        }
    }

    /// The first word and the number of words of the entries `from..to`.
    fn span(&self, from: usize, to: usize) -> (usize, usize) {
        let skip: usize = self.lens[..from].iter().map(|l| *l as usize).sum();
        let n: usize = self.lens[from..to].iter().map(|l| *l as usize).sum();
        (skip, n)
    }

    /// The entries `from..to` as words (a test's view: two recordings of the same commands are the same words).
    pub fn words(&self, from: usize, to: usize) -> Vec<u64> {
        let (skip, n) = self.span(from, to);
        // SAFETY: the words were written by `push` / `push_with`, which zero them first
        self.words[skip..skip + n].iter().map(|w| unsafe { w.assume_init() }).collect()
    }
}

/// What a worker thread's recording stopped for ([`side_abort`]); the payload of the unwind.
pub struct SideAbort;

thread_local! {
    /// The recording this thread makes (null: none). Only the thread that set it reads it.
    static SIDE: Cell<*mut SideRec> = const { Cell::new(std::ptr::null_mut()) };
}

/// Whether this thread records its commands (a worker thread of the entity pool inside [`super::Emu::side_begin`] .. `side_end`).
#[inline]
pub(super) fn side_active() -> bool {
    SIDE.with(|s| !s.get().is_null())
}

/// This thread's recording.
#[inline]
fn side() -> Option<&'static mut SideRec> {
    let p = SIDE.with(|s| s.get());
    // SAFETY: a non-null pointer is the recording `side_begin` was given, which outlives the recording and is touched by this thread only
    unsafe { p.as_mut() }
}

/// Whether this thread's recording was stopped by a sync point.
pub(super) fn side_aborted() -> bool {
    side().is_some_and(|r| r.aborted.is_some())
}

pub(super) fn side_set(rec: Option<&mut SideRec>) {
    SIDE.with(|s| s.set(rec.map_or(std::ptr::null_mut(), |r| r as *mut SideRec)));
}

/// A command that needs the emulator's state (a read, an upload, a mesh made) was asked for by a thread that only records: nothing that
/// thread has recorded can be right, so the recording stops by an unwind with [`SideAbort`] for the caller to catch.
#[cold]
pub fn side_abort(at: &'static std::panic::Location<'static>) -> ! {
    if let Some(r) = side() {
        r.aborted.get_or_insert((at.file(), at.line()));
    }
    std::panic::resume_unwind(Box::new(SideAbort))
}

/// Queues `f` into this thread's recording, when it has one (the command of a thread that is not the emulator's GL thread).
#[inline]
pub(super) fn side_push<F: FnOnce(&mut Inner) + Send + 'static>(f: F) {
    if let Some(r) = side() {
        r.push(f);
    }
}

/// [`side_push`] of a command with a payload.
#[inline]
pub(super) fn side_push_with<F: FnOnce(&mut Inner, &[u8]) + Send + 'static>(payload: &[u8], f: F) {
    if let Some(r) = side() {
        r.push_with(payload, f);
    }
}

/// Notes a place of the recording where the frame's thread acts.
pub(super) fn side_mark(what: u32) {
    if let Some(r) = side() {
        let n = r.lens.len() as u32;
        r.marks.push((n, what));
    }
}

/// The per-frame figures of the frame log (`#emu_worker_us`, `#emu_wait_us`, `#emu_syncs`, `emu_worker_cpu`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ThreadStats {
    pub worker_ns: u64,
    pub wait_ns: u64,
    pub syncs: u64,
    /// The CPU cycles the worker thread spent, its spins included (`QueryThreadCycleTime`; 0 off Windows).
    pub worker_cycles: u64,
    /// The longest single wait of the frame (ns) and the place that asked for it.
    pub worst_ns: u64,
    pub worst_at: (&'static str, u32),
    /// The longest a handed-over block waited for the worker to take it, and the longest the worker waited for the emulator's lock (ns).
    pub pickup_ns: u64,
    pub lock_ns: u64,
    pub sleep_ns: u64,
    pub park_timeouts: u64,
}

/// The CPU cycles `thread` has spent (Windows; 0 elsewhere).
fn thread_cycles(thread: &std::thread::JoinHandle<()>) -> u64 {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        #[link(name = "kernel32")]
        extern "system" {
            fn QueryThreadCycleTime(h: *mut std::ffi::c_void, cycles: *mut u64) -> i32;
        }
        let mut c = 0u64;
        // SAFETY: the handle is the live thread's (the join handle owns it); `c` is the one u64 written
        unsafe { QueryThreadCycleTime(thread.as_raw_handle(), &mut c) };
        c
    }
    #[cfg(not(windows))]
    {
        let _ = thread;
        0
    }
}

/// `MC_EMU_SYNC_TRACE=1`: how often each place asked for a sync point, and (count, total ns, longest ns) of the waits at each place.
#[derive(Default)]
struct Trace {
    syncs: std::collections::HashMap<(&'static str, u32), u64>,
    waits: std::collections::HashMap<(&'static str, u32), (u64, u64, u64)>,
}

/// The queue and the worker of a threaded emulator.
pub(super) struct Threaded {
    shared: Arc<Shared>,
    rec: UnsafeCell<Recorder>,
    /// [`thread_mark`] of the thread that queues (the first that did); 0 before.
    owner: AtomicUsize,
    worker: Option<std::thread::JoinHandle<()>>,
    /// The worker's CPU cycles at the last [`Threaded::take_stats`].
    worker_cycles: AtomicU64,
    /// `MC_EMU_SYNC_TRACE=1`: the sync points by the place that asked for them (printed at shutdown).
    trace: Option<Mutex<Trace>>,
}

// SAFETY: `rec` is only touched by the owner thread (`owner`, checked before every use).
unsafe impl Sync for Threaded {}

impl Threaded {
    pub(super) fn start(inner: Arc<Mutex<Inner>>) -> Threaded {
        let shared = Arc::new(Shared {
            queue: Mutex::new(VecDeque::new()),
            wake: Condvar::new(),
            sleeping: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            submitted: AtomicU64::new(0),
            done: AtomicU64::new(0),
            free: Mutex::new(Vec::new()),
            panic: Mutex::new(None),
            busy_ns: AtomicU64::new(0),
            wait_ns: AtomicU64::new(0),
            worst_ns: AtomicU64::new(0),
            worst_line: AtomicU32::new(0),
            worst_file: Mutex::new(""),
            pickup_ns: AtomicU64::new(0),
            lock_ns: AtomicU64::new(0),
            sleep_ns: AtomicU64::new(0),
            park_timeouts: AtomicU64::new(0),
            syncs: AtomicU64::new(0),
            parked: AtomicBool::new(false),
            park: Mutex::new(()),
            unpark: Condvar::new(),
        });
        let s = Arc::clone(&shared);
        let worker = std::thread::Builder::new().name("emu-worker".into()).spawn(move || worker(&s, &inner)).expect("the emulator's worker thread");
        let trace = std::env::var("MC_EMU_SYNC_TRACE").is_ok_and(|v| v.trim() == "1").then(Default::default);
        Threaded { shared, rec: UnsafeCell::new(Recorder { block: None, cap: None }), owner: AtomicUsize::new(0), worker: Some(worker), worker_cycles: AtomicU64::new(0), trace }
    }

    /// Whether some thread has queued already (so that no other thread can become the queue's by asking).
    pub(super) fn owner_known(&self) -> bool {
        self.owner.load(Ordering::Relaxed) != 0
    }

    /// Whether this thread is the one that queues (the first to ask becomes it).
    #[inline]
    pub(super) fn is_owner(&self) -> bool {
        let me = thread_mark();
        match self.owner.load(Ordering::Relaxed) {
            0 => self.owner.compare_exchange(0, me, Ordering::Relaxed, Ordering::Relaxed).map_or_else(|o| o == me, |_| true),
            o => o == me,
        }
    }

    /// Queues `f`. Only on the owner thread ([`Threaded::is_owner`]).
    #[inline]
    pub(super) fn push<F: FnOnce(&mut Inner) + Send + 'static>(&self, f: F) {
        const { assert!(std::mem::align_of::<F>() <= 8, "a queued command's closure must be 8-aligned at most") };
        debug_assert!(self.is_owner(), "a command queued from a thread that is not the emulator's GL thread");
        let words = 1 + len_words_of_bytes(std::mem::size_of::<F>());
        let p = self.reserve(words);
        self.zero_for_capture(p, words);
        // SAFETY: `reserve` gave room for the entry
        unsafe {
            std::ptr::write(p as *mut Thunk, thunk::<F> as Thunk);
            std::ptr::write(p.add(8) as *mut F, f);
        }
        self.capture(p, words, std::mem::needs_drop::<F>());
    }

    /// Queues `f` with `payload` copied after it. Only on the owner thread.
    #[inline]
    pub(super) fn push_with<F: FnOnce(&mut Inner, &[u8]) + Send + 'static>(&self, payload: &[u8], f: F) {
        const { assert!(std::mem::align_of::<F>() <= 8, "a queued command's closure must be 8-aligned at most") };
        debug_assert!(self.is_owner(), "a command queued from a thread that is not the emulator's GL thread");
        let words = len_words_of_bytes(std::mem::size_of::<WithPayload<F>>());
        let total = 1 + words + len_words_of_bytes(payload.len());
        let p = self.reserve(total);
        self.zero_for_capture(p, total);
        // SAFETY: `reserve` gave room for the entry
        unsafe {
            std::ptr::write(p as *mut Thunk, thunk_with::<F> as Thunk);
            std::ptr::write(p.add(8) as *mut WithPayload<F>, WithPayload { len: payload.len(), f });
            std::ptr::copy_nonoverlapping(payload.as_ptr(), p.add(8 + words * 8), payload.len());
        }
        self.capture(p, total, std::mem::needs_drop::<F>());
    }

    /// C10: while a capture is open the entry's room is zeroed before it is written, so the padding of a closure (which the compiler leaves
    /// alone when it builds the closure in place) is the same in two recordings of the same commands.
    #[inline(always)]
    fn zero_for_capture(&self, p: *mut u8, words: usize) {
        // SAFETY: only the owner thread gets here
        if unsafe { &*self.rec.get() }.cap.is_some() {
            // SAFETY: `reserve` gave `words` words at `p`
            unsafe { std::ptr::write_bytes(p, 0, words * 8) };
        }
    }

    /// C10: copies the entry just written at `p` (`words` words) into the capture, if one is open; an entry whose closure owns memory spoils it.
    #[inline(always)]
    fn capture(&self, p: *mut u8, words: usize, owns: bool) {
        // SAFETY: only the owner thread gets here
        let rec = unsafe { &mut *self.rec.get() };
        if let Some(c) = rec.cap.as_mut() {
            Self::capture_slow(c, p, words, owns);
        }
    }

    #[cold]
    fn capture_slow(c: &mut Capture, p: *mut u8, words: usize, owns: bool) {
        if owns {
            c.clean = false;
            return;
        }
        // SAFETY: `p` holds the `words` words of the entry just written
        let src = unsafe { std::slice::from_raw_parts(p as *const MaybeUninit<u64>, words) };
        c.words.extend_from_slice(src);
        c.lens.push(words as u32);
    }

    /// C10: opens a capture of the entries queued from now on (the owner thread; false when another is open or this is not the queue's thread).
    pub(super) fn cap_begin(&self) -> bool {
        if !self.is_owner() {
            return false;
        }
        // SAFETY: only the owner thread gets here
        let rec = unsafe { &mut *self.rec.get() };
        if rec.cap.is_some() {
            return false;
        }
        rec.cap = Some(Capture { words: Vec::new(), lens: Vec::new(), clean: true });
        true
    }

    /// C10: spoils the open capture (a sync point, an upload, anything that cannot be queued twice). A no-op elsewhere.
    #[inline]
    pub(super) fn cap_taint(&self) {
        if self.is_owner() {
            // SAFETY: only the owner thread gets here
            if let Some(c) = unsafe { &mut *self.rec.get() }.cap.as_mut() {
                c.clean = false;
            }
        }
    }

    /// C10: closes the capture; None when it was spoiled (or none was open).
    pub(super) fn cap_end(&self) -> Option<StreamRec> {
        if !self.is_owner() {
            return None;
        }
        // SAFETY: only the owner thread gets here
        let c = unsafe { &mut *self.rec.get() }.cap.take()?;
        c.clean.then_some(StreamRec { words: c.words, lens: c.lens })
    }

    /// C10: queues the entries of `r` again, in order (the owner thread).
    pub(super) fn replay(&self, r: &StreamRec) -> bool {
        if !self.is_owner() {
            return false;
        }
        let mut at = 0usize;
        for n in &r.lens {
            let n = *n as usize;
            let p = self.reserve(n);
            // SAFETY: `reserve` gave room for `n` words; the source is the entry the queue wrote (run from this copy, once each time)
            unsafe { std::ptr::copy_nonoverlapping(r.words.as_ptr().add(at) as *const u8, p, n * 8) };
            at += n;
        }
        true
    }

    /// GP-3 C8: queues the entries `from..to` of a worker's recording (the owner thread), in order: moved, not copied (a closure that owns memory
    /// is run once, from here on). False (nothing queued) when this is not the queue's thread.
    pub(super) fn replay_side(&self, r: &SideRec, from: usize, to: usize) -> bool {
        if !self.is_owner() {
            return false;
        }
        let (mut at, _) = r.span(from, from);
        for n in &r.lens[from..to] {
            let n = *n as usize;
            let p = self.reserve(n);
            // SAFETY: `reserve` gave room for `n` words; the source is the entry `SideRec::push` wrote
            unsafe { std::ptr::copy_nonoverlapping(r.words.as_ptr().add(at) as *const u8, p, n * 8) };
            at += n;
        }
        true
    }

    /// Room for an entry of `words` words in the block being written (handing a full one over): where to write it.
    #[inline]
    fn reserve(&self, words: usize) -> *mut u8 {
        // SAFETY: only the owner thread gets here
        let rec = unsafe { &mut *self.rec.get() };
        let b = match &mut rec.block {
            Some(b) if b.free() >= words => b,
            _ => self.next_block(rec, words),
        };
        let at = b.used;
        b.used += words;
        // SAFETY: `at + words` is within the block
        unsafe { (b.words.as_mut_ptr() as *mut u8).add(at * 8) }
    }

    #[cold]
    fn next_block<'a>(&self, rec: &'a mut Recorder, words: usize) -> &'a mut Block {
        if let Some(full) = rec.block.take() {
            self.submit(full);
        }
        rec.block.insert(self.fresh(words))
    }

    fn fresh(&self, words: usize) -> Block {
        if words <= block_words() {
            if let Some(b) = self.shared.free.lock().unwrap_or_else(|e| e.into_inner()).pop() {
                return b;
            }
        }
        Block::new(words)
    }

    fn submit(&self, mut b: Block) {
        let s = &*self.shared;
        b.handed = Some(Instant::now());
        s.submitted.fetch_add(1, Ordering::Relaxed);
        s.queue.lock().unwrap_or_else(|e| e.into_inner()).push_back(b);
        if s.sleeping.load(Ordering::Relaxed) {
            s.wake.notify_one();
        }
    }

    /// Whether a capture ([`Threaded::cap_begin`]) is open on this thread: nothing may be queued that the recorded stretch should not hold.
    pub(super) fn capturing(&self) -> bool {
        // SAFETY: only the owner thread asks
        self.is_owner() && unsafe { &*self.rec.get() }.cap.is_some()
    }

    /// Hands over the block being written (the owner thread; a no-op elsewhere) without waiting: the worker starts on it.
    pub(super) fn flush(&self) {
        if self.is_owner() {
            // SAFETY: only the owner thread gets here
            let rec = unsafe { &mut *self.rec.get() };
            if let Some(b) = rec.block.take_if(|b| b.used > 0) {
                self.submit(b);
            }
        }
    }

    /// Waits until `ready` holds or the worker has run every block handed over (a command that panicked never makes `ready` hold), the time
    /// counted as a wait at a sync point. Raises a panic of the worker's again.
    #[track_caller]
    pub(super) fn wait_for(&self, ready: impl Fn() -> bool) {
        self.cap_taint();
        let s = &*self.shared;
        let want = s.submitted.load(Ordering::Relaxed);
        self.wait_until(std::panic::Location::caller(), || ready() || s.done.load(Ordering::Acquire) >= want);
        if let Some(p) = s.panic.lock().unwrap_or_else(|e| e.into_inner()).take() {
            std::panic::resume_unwind(p);
        }
    }

    /// Waits until `ready` holds (it must become true once the worker has run the blocks handed over), the time counted as a wait: a spin of
    /// [`wait_spin`], then parked until the worker has run another block (with a timeout, a guard only).
    fn wait_until(&self, at: &'static std::panic::Location<'static>, ready: impl Fn() -> bool) {
        if ready() {
            return;
        }
        let s = &*self.shared;
        let t0 = Instant::now();
        let spin = wait_spin();
        let mut spins = 0u32;
        loop {
            if ready() {
                break;
            }
            spins += 1;
            if !spins.is_multiple_of(64) || t0.elapsed() < spin {
                std::hint::spin_loop();
                continue;
            }
            let g = s.park.lock().unwrap_or_else(|e| e.into_inner());
            s.parked.store(true, Ordering::SeqCst);
            // (the worker counts a block done, then looks at `parked`: one of the two sees the other's write)
            std::sync::atomic::fence(Ordering::SeqCst);
            if !ready() {
                let timed_out = s.unpark.wait_timeout(g, Duration::from_millis(2)).map(|(_, t)| t.timed_out()).unwrap_or(false);
                if timed_out {
                    s.park_timeouts.fetch_add(1, Ordering::Relaxed);
                }
            }
            s.parked.store(false, Ordering::Relaxed);
        }
        let ns = t0.elapsed().as_nanos() as u64;
        s.wait_ns.fetch_add(ns, Ordering::Relaxed);
        // (the longest wait of the frame and the place that asked for it: the frame log's `#emu_wait_max_us` / `#emu_wait_line`)
        if ns > s.worst_ns.load(Ordering::Relaxed) {
            s.worst_ns.store(ns, Ordering::Relaxed);
            s.worst_line.store(at.line(), Ordering::Relaxed);
            *s.worst_file.lock().unwrap_or_else(|e| e.into_inner()) = at.file();
        }
        if let Some(t) = &self.trace {
            let mut t = t.lock().unwrap_or_else(|e| e.into_inner());
            let e = t.waits.entry((at.file(), at.line())).or_insert((0, 0, 0));
            e.0 += 1;
            e.1 += ns;
            e.2 = e.2.max(ns);
        }
    }

    /// Hands over the block being written (the owner thread; a no-op elsewhere) and waits until the worker has run every block handed over.
    /// Raises a panic of the worker's again.
    pub(super) fn drain(&self, at: &'static std::panic::Location<'static>) {
        self.cap_taint();
        let s = &*self.shared;
        if let Some(t) = &self.trace {
            *t.lock().unwrap_or_else(|e| e.into_inner()).syncs.entry((at.file(), at.line())).or_insert(0) += 1;
        }
        self.flush();
        let want = s.submitted.load(Ordering::Relaxed);
        s.syncs.fetch_add(1, Ordering::Relaxed);
        self.wait_until(at, || s.done.load(Ordering::Acquire) >= want);
        if let Some(p) = s.panic.lock().unwrap_or_else(|e| e.into_inner()).take() {
            std::panic::resume_unwind(p);
        }
    }

    /// Prints the sync points by place (`MC_EMU_SYNC_TRACE=1`).
    pub(super) fn report(&self) {
        let Some(t) = &self.trace else { return };
        let t = t.lock().unwrap_or_else(|e| e.into_inner());
        let mut v: Vec<_> = t.syncs.iter().collect();
        v.sort_by(|a, b| b.1.cmp(a.1));
        eprintln!("[render-vk] emu_thread sync points by place (whole run):");
        for ((f, l), n) in v.iter().take(30) {
            eprintln!("[render-vk]   {n:9}  {f}:{l}");
        }
        let mut w: Vec<_> = t.waits.iter().collect();
        w.sort_by_key(|a| std::cmp::Reverse(a.1 .1));
        eprintln!("[render-vk] emu_thread waits by place (whole run; waits, total ms, longest ms):");
        for ((f, l), (n, tot, max)) in w.iter().take(30) {
            eprintln!("[render-vk]   {n:9} {:9.1} {:8.1}  {f}:{l}", *tot as f64 / 1e6, *max as f64 / 1e6);
        }
    }

    pub(super) fn take_stats(&self) -> ThreadStats {
        let s = &*self.shared;
        let cycles = self.worker.as_ref().map_or(0, thread_cycles);
        let worker_cycles = cycles.saturating_sub(self.worker_cycles.swap(cycles, Ordering::Relaxed));
        let worst_ns = s.worst_ns.swap(0, Ordering::Relaxed);
        let worst_at = (*s.worst_file.lock().unwrap_or_else(|e| e.into_inner()), s.worst_line.load(Ordering::Relaxed));
        ThreadStats { worker_ns: s.busy_ns.swap(0, Ordering::Relaxed), wait_ns: s.wait_ns.swap(0, Ordering::Relaxed), syncs: s.syncs.swap(0, Ordering::Relaxed), worker_cycles, worst_ns, worst_at, pickup_ns: s.pickup_ns.swap(0, Ordering::Relaxed), lock_ns: s.lock_ns.swap(0, Ordering::Relaxed), sleep_ns: s.sleep_ns.swap(0, Ordering::Relaxed), park_timeouts: s.park_timeouts.swap(0, Ordering::Relaxed) }
    }
}

impl Drop for Threaded {
    fn drop(&mut self) {
        // (what is still queued runs; then the worker ends)
        self.drain(std::panic::Location::caller());
        let s = &*self.shared;
        {
            let _q = s.queue.lock().unwrap_or_else(|e| e.into_inner());
            s.stop.store(true, Ordering::Relaxed);
        }
        s.wake.notify_one();
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}

/// The worker: takes the blocks in order and runs them under the emulator's lock.
/// Called on the worker thread when it starts (the client's profiler samples it with `MC_PROFILE`; set once, before the first frame).
pub static WORKER_START: std::sync::OnceLock<fn()> = std::sync::OnceLock::new();

/// Called on the worker thread when it starts, before it takes a block: the client raises the render thread's scheduling priority with it
/// (`main_priority.rs`). The worker ends every frame: while it waits for a core the frame thread waits for it.
pub static WORKER_BOOST: std::sync::OnceLock<fn()> = std::sync::OnceLock::new();

fn worker(s: &Shared, inner: &Mutex<Inner>) {
    if let Some(f) = WORKER_BOOST.get() {
        f();
    }
    if let Some(f) = WORKER_START.get() {
        f();
    }
    let mut taken = 0u64;
    loop {
        // a short spin first: within a frame the next block comes soon
        let t0 = Instant::now();
        let spin = worker_spin();
        while s.submitted.load(Ordering::Relaxed) == taken && t0.elapsed() < spin {
            std::hint::spin_loop();
        }
        let mut block = {
            let mut q = s.queue.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if let Some(b) = q.pop_front() {
                    break b;
                }
                if s.stop.load(Ordering::Relaxed) {
                    return;
                }
                s.sleeping.store(true, Ordering::Relaxed);
                let slept = Instant::now();
                q = s.wake.wait(q).unwrap_or_else(|e| e.into_inner());
                s.sleeping.store(false, Ordering::Relaxed);
                s.sleep_ns.fetch_max(slept.elapsed().as_nanos() as u64, Ordering::Relaxed);
            }
        };
        taken += 1;
        let t1 = Instant::now();
        if let Some(h) = block.handed.take() {
            s.pickup_ns.fetch_max(t1.saturating_duration_since(h).as_nanos() as u64, Ordering::Relaxed);
        }
        {
            let mut g = inner.lock().unwrap_or_else(|e| e.into_inner());
            s.lock_ns.fetch_max(t1.elapsed().as_nanos() as u64, Ordering::Relaxed);
            // (P-0: the time since the loop's start, the spin and the sleep included, is idle; the block's is charged to the subsystem the marks name)
            let timed = g.rt.block_start(t0);
            // SAFETY: the block was filled by `Threaded::push` and not run yet
            let r = std::panic::catch_unwind(AssertUnwindSafe(|| unsafe { block.run(&mut g) }));
            match r {
                Ok(entries) => {
                    if timed {
                        g.rt.block_end(entries);
                    }
                }
                Err(p) => {
                    if timed {
                        g.rt.block_end(0);
                    }
                    // (the rest of the block is dropped unrun; the GL thread raises the panic at its next sync point)
                    block.used = 0;
                    let mut slot = s.panic.lock().unwrap_or_else(|e| e.into_inner());
                    if slot.is_none() {
                        *slot = Some(p);
                    }
                }
            }
        }
        s.busy_ns.fetch_add(t1.elapsed().as_nanos() as u64, Ordering::Relaxed);
        if block.words.len() == block_words() {
            s.free.lock().unwrap_or_else(|e| e.into_inner()).push(block);
        }
        s.done.fetch_add(1, Ordering::SeqCst);
        std::sync::atomic::fence(Ordering::SeqCst);
        if s.parked.load(Ordering::SeqCst) {
            // (taking the lock waits until the GL thread is in its wait)
            drop(s.park.lock().unwrap_or_else(|e| e.into_inner()));
            s.unpark.notify_one();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::super::Emu;

    /// The commands run in the order they were queued, across many blocks, with their payloads (one larger than a block), and a sync point
    /// sees all of them.
    #[test]
    fn queued_commands_run_in_order_with_their_payloads() {
        let e = Emu::detached_with(true);
        let seen = Arc::new(Mutex::new(Vec::new()));
        for k in 0..20_000u64 {
            let s = Arc::clone(&seen);
            if k % 1000 == 7 {
                let big: Vec<u8> = (0..(super::block_words() * 8 + 13)).map(|i| (i * 7 + k as usize) as u8).collect();
                e.post_with(|| 0, &big, move |_, p| {
                    assert_eq!(p.len(), super::block_words() * 8 + 13);
                    assert!(p.iter().enumerate().all(|(i, b)| *b == (i * 7 + k as usize) as u8));
                    s.lock().unwrap().push(k);
                });
            } else if k % 3 == 0 {
                let small = k.to_le_bytes();
                e.post_with(|| 0, &small[..(k % 8) as usize], move |_, p| {
                    assert_eq!(p, &k.to_le_bytes()[..(k % 8) as usize]);
                    s.lock().unwrap().push(k);
                });
            } else {
                e.post(|| 0, move |_| s.lock().unwrap().push(k));
            }
        }
        let epoch = e.run_pure(|| 0, |i| i.epoch);
        assert_eq!(*seen.lock().unwrap(), (0..20_000).collect::<Vec<_>>());
        // (`post` moves the epoch on, `post_with` leaves it)
        assert_eq!(epoch, (0..20_000u64).filter(|k| k % 1000 != 7 && k % 3 != 0).count() as u64);
    }

    /// LIVE-GFX: the worker can be started and stopped between commands (`Emu::set_thread`); the commands run in order across the changes, and
    /// asking for the mode it is in changes nothing.
    #[test]
    fn the_worker_can_be_started_and_stopped_between_commands() {
        if std::env::var_os("MC_EMU_THREAD").is_some() {
            return;
        }
        let e = Emu::detached_with(false);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let post = |k: u64| {
            let s = Arc::clone(&seen);
            e.post(|| 0, move |_| s.lock().unwrap().push(k));
        };
        post(0);
        post(1);
        assert!(!e.threaded() && !e.set_thread(false), "already off");
        assert!(e.set_thread(true) && e.threaded());
        assert!(!e.set_thread(true), "already on");
        for k in 2..5000 {
            post(k);
        }
        assert!(e.set_thread(false) && !e.threaded());
        // (turning it off ran what was queued)
        assert_eq!(seen.lock().unwrap().len(), 5000);
        for k in 5000..5010 {
            post(k);
        }
        assert!(e.set_thread(true) && e.threaded());
        post(5010);
        e.run_pure(|| 0, |_| ());
        assert_eq!(*seen.lock().unwrap(), (0..=5010).collect::<Vec<_>>());
    }

    /// The same GL commands leave the same state, threaded or not.
    #[cfg(feature = "gl-stub")]
    #[test]
    fn the_state_is_the_same_threaded_or_not() {
        use render_gl::gl::{self, GlApi};
        let run = |threaded: bool| {
            let e = Emu::detached_with(threaded);
            unsafe {
                e.MatrixMode(gl::MODELVIEW);
                e.LoadIdentity();
                for k in 0..500 {
                    e.PushMatrix();
                    e.Translatef(k as f32 * 0.25, 1.5, -2.0);
                    e.Rotatef(k as f32, 0.0, 1.0, 0.0);
                    e.Scalef(0.9, 0.9, 0.9);
                    e.Color4f(0.5, k as f32 / 500.0, 0.25, 1.0);
                    e.Enable(gl::BLEND);
                    e.BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
                    if k % 2 == 0 {
                        e.PopMatrix();
                    }
                }
                let m: [f32; 16] = std::array::from_fn(|i| i as f32 * 0.5);
                e.MultMatrixf(m.as_ptr());
            }
            let mut mv = [0.0f32; 16];
            let mut color = [0.0f32; 4];
            unsafe {
                e.GetFloatv(gl::MODELVIEW_MATRIX, mv.as_mut_ptr());
                e.GetFloatv(gl::CURRENT_COLOR, color.as_mut_ptr());
            }
            let blend = unsafe { e.IsEnabled(gl::BLEND) };
            let epoch = e.run_pure(|| 0, |i| i.epoch);
            (mv.map(f32::to_bits), color.map(f32::to_bits), blend, epoch)
        };
        assert_eq!(run(true), run(false));
    }

    /// The worker's matrix regions give what the GL thread's would: the same modelview after, and the emulator's own matrices when the
    /// region is not taken (another matrix mode).
    #[test]
    fn a_region_on_the_worker_leaves_what_the_gl_threads_would() {
        use crate::entities::mstack::RegionOp as Op;
        use crate::emu::glenum as g;
        let ops = [Op::Begin, Op::Translate(1.0, 2.0, 3.0), Op::Push, Op::Rotate(30.0, 0.0, 1.0, 0.0), Op::Scale(0.5, 0.5, 0.5), Op::Pop, Op::Rotate(-12.5, 1.0, 0.0, 0.0), Op::End];
        let threaded = |mode: u32| {
            let e = Emu::detached_with(true);
            e.run(|| 0, |i| i.c_matrix_mode(mode));
            for op in ops {
                e.region(op, 0);
            }
            e.run_pure(|| 0, |i| (*i.st.modelview.top(), *i.st.projection.top(), i.regions.taken.is_empty(), i.regions.m.is_active()))
        };
        // taken: the GL thread's stack (`PartMatrices`) from the emulator's modelview, written back
        let mut m = crate::entities::mstack::PartMatrices::new();
        m.enter(crate::emu::matrix::Mat4::IDENTITY);
        m.translate(1.0, 2.0, 3.0);
        m.push();
        m.rotate(30.0, 0.0, 1.0, 0.0);
        m.scale(0.5, 0.5, 0.5);
        m.pop();
        m.rotate(-12.5, 1.0, 0.0, 0.0);
        let want = m.leave().expect("changed");
        let (mv, _, empty, active) = threaded(g::MODELVIEW);
        assert_eq!((mv.0.map(f32::to_bits), empty, active), (want.0.map(f32::to_bits), true, false));
        // not taken: the projection matrix gets the GL commands
        let e = Emu::detached();
        e.run(|| 0, |i| {
            i.c_matrix_mode(g::PROJECTION);
            i.c_translate(1.0, 2.0, 3.0);
            i.c_push_matrix();
            i.c_rotate(30.0, 0.0, 1.0, 0.0);
            i.c_scale(0.5, 0.5, 0.5);
            i.c_pop_matrix();
            i.c_rotate(-12.5, 1.0, 0.0, 0.0);
        });
        let want = e.run_pure(|| 0, |i| *i.st.projection.top());
        let (mv, proj, empty, active) = threaded(g::PROJECTION);
        assert_eq!((mv, proj.0.map(f32::to_bits), empty, active), (crate::emu::matrix::Mat4::IDENTITY, want.0.map(f32::to_bits), true, false));
    }

    /// C10: a recorded stretch of the stream queued again runs the same commands in the same order (the epoch counts them), also with a
    /// payload and across blocks; a stretch with a sync point, a closure that owns memory, or no worker is not kept.
    #[test]
    fn a_recorded_stretch_replays_and_a_spoiled_one_is_not_kept() {
        let e = Emu::detached_with(true);
        let run = |e: &Emu, n: u64| {
            for k in 0..n {
                if k % 5 == 0 {
                    let small = k.to_le_bytes();
                    e.post_with(|| 0, &small[..(k % 8) as usize], move |i, p| i.epoch += 100 + p.len() as u64);
                } else {
                    e.post(|| 0, move |i| i.epoch += k);
                }
            }
        };
        assert!(e.stream_begin());
        assert!(!e.stream_begin(), "one recording at a time");
        run(&e, 3000);
        let rec = e.stream_end().expect("a clean stretch");
        assert_eq!(rec.entries(), 3000);
        let after_one = e.run_pure(|| 0, |i| i.epoch);
        assert!(e.stream_replay(&rec));
        assert!(e.stream_replay(&rec));
        let after_three = e.run_pure(|| 0, |i| i.epoch);
        assert_eq!(after_three - after_one, 2 * after_one, "each replay does what the recorded commands did");
        // (the same stream recorded again is the same stream)
        assert!(e.stream_begin());
        run(&e, 3000);
        let again = e.stream_end().expect("clean");
        assert_eq!(rec.first_difference(&again), None);
        assert!(e.stream_begin());
        run(&e, 2999);
        let shorter = e.stream_end().expect("clean");
        assert!(rec.first_difference(&shorter).is_some());
        // a sync point spoils it
        assert!(e.stream_begin());
        run(&e, 10);
        e.run_pure(|| 0, |i| i.epoch);
        assert!(e.stream_end().is_none());
        // so does a closure that owns memory
        assert!(e.stream_begin());
        let owned = Arc::new(Mutex::new(0u64));
        let o = Arc::clone(&owned);
        e.post(|| 0, move |_| *o.lock().unwrap() += 1);
        assert!(e.stream_end().is_none());
        // and an explicit taint (an upload)
        assert!(e.stream_begin());
        e.post(|| 0, |_| ());
        e.stream_taint();
        assert!(e.stream_end().is_none());
        // no recording open: nothing to end, taint is a no-op
        assert!(e.stream_end().is_none());
        e.stream_taint();
        // no worker: nothing is recorded or replayed
        let plain = Emu::detached_with(false);
        if !plain.threaded() {
            assert!(!plain.stream_begin());
            assert!(plain.stream_end().is_none());
            assert!(!plain.stream_replay(&rec));
        }
    }

    /// A panic of a command on the worker comes back at the GL thread's next sync point.
    #[test]
    fn a_panic_on_the_worker_is_raised_at_the_next_sync_point() {
        let e = Emu::detached_with(true);
        e.post(|| 0, |_| panic!("the queued command fails"));
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| e.run_pure(|| 0, |i| i.epoch)));
        let msg = r.expect_err("the panic comes back");
        assert_eq!(msg.downcast_ref::<&str>(), Some(&"the queued command fails"));
        // (the queue goes on)
        e.post(|| 0, |_| ());
        assert_eq!(e.run_pure(|| 0, |i| i.epoch), 2);
    }
}

#[cfg(test)]
#[path = "side_tests.rs"]
mod side_tests;
