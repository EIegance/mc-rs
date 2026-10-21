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
//! The queue: blocks of 8-byte words, each entry `[thunk][entry words][payload bytes][closure][payload]`; a full block goes to the worker
//! through a mutex-guarded deque (one lock per block, not per command); emptied blocks come back through a free list. The worker spins a
//! little before it sleeps on a condition variable; the GL thread spins while it waits at a sync point (that time is still its CPU time).

use std::cell::{Cell, UnsafeCell};
use std::collections::VecDeque;
use std::mem::MaybeUninit;
use std::panic::AssertUnwindSafe;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use super::Inner;

/// Words (8 bytes) in a block: 2 KiB words = 16 KiB, a few hundred commands. Smaller blocks start the worker sooner; each costs one lock.
const BLOCK_WORDS: usize = 2048;
/// Header words of an entry: the thunk, the entry's length in words, the payload's length in bytes.
const HEADER_WORDS: usize = 3;

type Thunk = unsafe fn(*mut u8, usize, &mut Inner);

struct Block {
    words: Box<[MaybeUninit<u64>]>,
    used: usize,
}

impl Block {
    fn new(words: usize) -> Block {
        Block { words: vec![MaybeUninit::uninit(); words.max(BLOCK_WORDS)].into_boxed_slice(), used: 0 }
    }

    fn free(&self) -> usize {
        self.words.len() - self.used
    }

    /// Runs and consumes every entry.
    ///
    /// # Safety
    /// The block holds entries written by [`Recorder::push`] only, none run yet.
    unsafe fn run(&mut self, inner: &mut Inner) {
        let used = std::mem::replace(&mut self.used, 0);
        let base = self.words.as_mut_ptr() as *mut u8;
        let mut at = 0;
        while at < used {
            // SAFETY: `at` is the start of an entry (the caller's contract), whose header is three words
            unsafe {
                let p = base.add(at * 8);
                let thunk: Thunk = std::ptr::read(p as *const Thunk);
                let len = std::ptr::read(p.add(8) as *const usize);
                let payload_len = std::ptr::read(p.add(16) as *const usize);
                // (the payload follows the closure, whose size only the thunk knows: the thunk finds it)
                thunk(p.add(HEADER_WORDS * 8), payload_len, inner);
                at += len;
            }
        }
    }
}

const fn len_words_of_bytes(n: usize) -> usize {
    n.div_ceil(8)
}

/// Runs the closure at `p` (and gives it the payload that follows it).
///
/// # Safety
/// `p` holds an `F` written by [`Recorder::push`], followed by `payload_len` payload bytes at the next word.
unsafe fn thunk<F: FnOnce(&mut Inner, &[u8])>(p: *mut u8, payload_len: usize, inner: &mut Inner) {
    // SAFETY: the caller's contract; the entry is run once (the block's `used` was reset before)
    unsafe {
        let f = std::ptr::read(p as *const F);
        let payload = std::slice::from_raw_parts(p.add(len_words_of_bytes(std::mem::size_of::<F>()) * 8), payload_len);
        f(inner, payload);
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
    syncs: AtomicU64,
}

/// The GL thread's side: the block being written.
struct Recorder {
    block: Option<Block>,
}

thread_local! {
    /// A per-thread marker: its address tells the threads apart (cheaper than `thread::current().id()`).
    static MARK: Cell<u8> = const { Cell::new(0) };
}

fn thread_mark() -> usize {
    MARK.with(|m| m as *const Cell<u8> as usize)
}

/// The per-frame figures of the frame log (`#emu_worker_us`, `#emu_wait_us`, `#emu_syncs`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ThreadStats {
    pub worker_ns: u64,
    pub wait_ns: u64,
    pub syncs: u64,
}

/// The queue and the worker of a threaded emulator.
pub(super) struct Threaded {
    shared: Arc<Shared>,
    rec: UnsafeCell<Recorder>,
    /// [`thread_mark`] of the thread that queues (the first that did); 0 before.
    owner: AtomicUsize,
    worker: Option<std::thread::JoinHandle<()>>,
    /// `MC_EMU_SYNC_TRACE=1`: the sync points by the place that asked for them (printed at shutdown).
    trace: Option<Mutex<std::collections::HashMap<(&'static str, u32), u64>>>,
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
            syncs: AtomicU64::new(0),
        });
        let s = Arc::clone(&shared);
        let worker = std::thread::Builder::new().name("emu-worker".into()).spawn(move || worker(&s, &inner)).expect("the emulator's worker thread");
        let trace = std::env::var("MC_EMU_SYNC_TRACE").is_ok_and(|v| v.trim() == "1").then(Default::default);
        Threaded { shared, rec: UnsafeCell::new(Recorder { block: None }), owner: AtomicUsize::new(0), worker: Some(worker), trace }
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

    /// Queues `f` with `payload` copied after it. Only on the owner thread ([`Threaded::is_owner`]).
    #[inline]
    pub(super) fn push<F: FnOnce(&mut Inner, &[u8]) + Send + 'static>(&self, payload: &[u8], f: F) {
        const { assert!(std::mem::align_of::<F>() <= 8, "a queued command's closure must be 8-aligned at most") };
        assert!(self.is_owner(), "a command queued from a thread that is not the emulator's GL thread");
        let closure_words = len_words_of_bytes(std::mem::size_of::<F>());
        let words = HEADER_WORDS + closure_words + len_words_of_bytes(payload.len());
        // SAFETY: only the owner thread gets here
        let rec = unsafe { &mut *self.rec.get() };
        if rec.block.as_ref().is_none_or(|b| b.free() < words) {
            if let Some(full) = rec.block.take() {
                self.submit(full);
            }
            rec.block = Some(self.fresh(words));
        }
        let b = rec.block.as_mut().expect("a block");
        // SAFETY: the block has `words` free words from `used`; the entry is written whole before `used` covers it
        unsafe {
            let p = (b.words.as_mut_ptr() as *mut u8).add(b.used * 8);
            std::ptr::write(p as *mut Thunk, thunk::<F> as Thunk);
            std::ptr::write(p.add(8) as *mut usize, words);
            std::ptr::write(p.add(16) as *mut usize, payload.len());
            let c = p.add(HEADER_WORDS * 8);
            std::ptr::write(c as *mut F, f);
            std::ptr::copy_nonoverlapping(payload.as_ptr(), c.add(closure_words * 8), payload.len());
        }
        b.used += words;
    }

    fn fresh(&self, words: usize) -> Block {
        if words <= BLOCK_WORDS {
            if let Some(b) = self.shared.free.lock().unwrap_or_else(|e| e.into_inner()).pop() {
                return b;
            }
        }
        Block::new(words)
    }

    fn submit(&self, b: Block) {
        let s = &*self.shared;
        s.submitted.fetch_add(1, Ordering::Relaxed);
        s.queue.lock().unwrap_or_else(|e| e.into_inner()).push_back(b);
        if s.sleeping.load(Ordering::Relaxed) {
            s.wake.notify_one();
        }
    }

    /// Hands over the block being written (the owner thread; a no-op elsewhere) and waits until the worker has run every block handed over.
    /// Raises a panic of the worker's again.
    pub(super) fn drain(&self, at: &'static std::panic::Location<'static>) {
        let s = &*self.shared;
        if let Some(t) = &self.trace {
            *t.lock().unwrap_or_else(|e| e.into_inner()).entry((at.file(), at.line())).or_insert(0) += 1;
        }
        if self.is_owner() {
            // SAFETY: only the owner thread gets here
            let rec = unsafe { &mut *self.rec.get() };
            if let Some(b) = rec.block.take_if(|b| b.used > 0) {
                self.submit(b);
            }
        }
        let want = s.submitted.load(Ordering::Relaxed);
        s.syncs.fetch_add(1, Ordering::Relaxed);
        if s.done.load(Ordering::Acquire) < want {
            let t0 = Instant::now();
            let mut spins = 0u32;
            while s.done.load(Ordering::Acquire) < want {
                if spins < 20_000 {
                    std::hint::spin_loop();
                    spins += 1;
                } else {
                    std::thread::yield_now();
                }
            }
            s.wait_ns.fetch_add(t0.elapsed().as_nanos() as u64, Ordering::Relaxed);
        }
        if let Some(p) = s.panic.lock().unwrap_or_else(|e| e.into_inner()).take() {
            std::panic::resume_unwind(p);
        }
    }

    /// Prints the sync points by place (`MC_EMU_SYNC_TRACE=1`).
    pub(super) fn report(&self) {
        let Some(t) = &self.trace else { return };
        let t = t.lock().unwrap_or_else(|e| e.into_inner());
        let mut v: Vec<_> = t.iter().collect();
        v.sort_by(|a, b| b.1.cmp(a.1));
        eprintln!("[render-vk] emu_thread sync points by place (whole run):");
        for ((f, l), n) in v.iter().take(30) {
            eprintln!("[render-vk]   {n:9}  {f}:{l}");
        }
    }

    pub(super) fn take_stats(&self) -> ThreadStats {
        let s = &*self.shared;
        ThreadStats { worker_ns: s.busy_ns.swap(0, Ordering::Relaxed), wait_ns: s.wait_ns.swap(0, Ordering::Relaxed), syncs: s.syncs.swap(0, Ordering::Relaxed) }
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
fn worker(s: &Shared, inner: &Mutex<Inner>) {
    let mut taken = 0u64;
    loop {
        // a short spin first: within a frame the next block comes soon
        let t0 = Instant::now();
        while s.submitted.load(Ordering::Relaxed) == taken && t0.elapsed() < Duration::from_micros(50) {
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
                q = s.wake.wait(q).unwrap_or_else(|e| e.into_inner());
                s.sleeping.store(false, Ordering::Relaxed);
            }
        };
        taken += 1;
        let t1 = Instant::now();
        {
            let mut g = inner.lock().unwrap_or_else(|e| e.into_inner());
            // SAFETY: the block was filled by `Threaded::push` and not run yet
            let r = std::panic::catch_unwind(AssertUnwindSafe(|| unsafe { block.run(&mut g) }));
            if let Err(p) = r {
                // (the rest of the block is dropped unrun; the GL thread raises the panic at its next sync point)
                block.used = 0;
                let mut slot = s.panic.lock().unwrap_or_else(|e| e.into_inner());
                if slot.is_none() {
                    *slot = Some(p);
                }
            }
        }
        s.busy_ns.fetch_add(t1.elapsed().as_nanos() as u64, Ordering::Relaxed);
        if block.words.len() == BLOCK_WORDS {
            s.free.lock().unwrap_or_else(|e| e.into_inner()).push(block);
        }
        s.done.fetch_add(1, Ordering::Release);
    }
}
