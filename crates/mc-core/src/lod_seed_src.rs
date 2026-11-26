//! SEEDGEN-LOD slice S1/S4 (`docs/extensions/lod/SEEDGEN-LOD-PLAN.md` sections 2.5 to 2.7; **not vanilla**, an extension): the seed source. Worker threads
//! make the column nodes the view asks for from the world's seed ([`crate::lod_seed::Sampler`]) and put them in the LOD cache through the ingest's
//! [`SeedSink`], so the cache, the draw side and `node_landed` are the ones a server-fed cache uses. The frame thread only calls [`SeedSource::want`]
//! (a lock around a queue swap), [`SeedSource::set_paused`] and reads [`SeedSource::stats`]; it never generates.
//!
//! **CPU budget:** at most `threads` workers run, each at below-normal priority, one node at a time, nearest-first in the order the view lists them. The
//! view lists its wanted nodes again every few ticks; a node that is no longer listed is dropped from the queue (the player moved on), a node being made
//! finishes (a few milliseconds). Nothing is made while paused (a join or a dimension change: the real chunks come first).

use crate::lod_ingest::{Coverage, SeedSink};
use crate::lod_seed::{Sampler, SeedInfo};
use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// `(level, x, z)` of a column node.
pub type Node = (u8, i32, i32);

/// Most worker threads the Auto setting uses.
pub const AUTO_MAX_THREADS: usize = 6;
/// Most worker threads a manual setting allows.
pub const MAX_THREADS: usize = 16;

/// The number of workers for the setting `lod_seed_threads` (0 = Auto: logical cores / 4, at least 1, at most 6; else 1..=16) on a machine with `logical` cores.
pub fn thread_count(setting: u32, logical: usize) -> usize {
    if setting == 0 {
        (logical / 4).clamp(1, AUTO_MAX_THREADS)
    } else {
        (setting as usize).clamp(1, MAX_THREADS)
    }
}

/// [`thread_count`] with the `MC_LOD_SEED_THREADS` override (`env`, its text; 1..=16): the low-power test sessions of the PC gate cap the workers with it
/// (`tools/scripts/pc_gate.py`); unset or garbage: the setting decides, as before.
pub fn thread_count_env(setting: u32, logical: usize, env: Option<&str>) -> usize {
    match env.and_then(|v| v.trim().parse::<usize>().ok()) {
        Some(n) => n.clamp(1, MAX_THREADS),
        None => thread_count(setting, logical),
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the source did (the debug line, the measurements).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SeedStats {
    /// Nodes made and put.
    pub made: u64,
    /// Nodes the cache already had (answered without generating).
    pub skipped: u64,
    /// Wall nanoseconds the workers spent in the sampler.
    pub gen_ns: u64,
    /// Nodes waiting, and being made now.
    pub queued: usize,
    pub running: usize,
    /// Most workers that ran at the same moment since the start (never above the thread count).
    pub peak_running: usize,
    pub threads: usize,
    /// Nodes made and the sampler's wall nanoseconds, by level (ms per chunk column of a level: `ns / nodes / (2 << level)^2`).
    pub by_level: [(u64, u64); 8],
}

struct Queue {
    /// The nodes to make, most important first; the flag: made as the quick statistical near land (see [`SeedSource::want_modes`]).
    list: VecDeque<(Node, bool)>,
    in_flight: HashSet<Node>,
}

struct Shared {
    sink: SeedSink,
    info: SeedInfo,
    stamp: u32,
    /// V2-7: the near levels from the world's population (the setting `lod_seed_populate` and `MC_LOD_SEED_POPULATE`); off: the statistical near land.
    populate: bool,
    lineage: u32,
    q: Mutex<Queue>,
    cv: Condvar,
    stop: AtomicBool,
    paused: AtomicBool,
    pause_until: Mutex<Option<Instant>>,
    running: AtomicUsize,
    peak: AtomicUsize,
    made: AtomicU64,
    skipped: AtomicU64,
    gen_ns: AtomicU64,
    level_nodes: [AtomicU64; 8],
    level_ns: [AtomicU64; 8],
    threads: usize,
    /// Workers `0..limit` make nodes; the others wait (V2-2: fewer while the player is underground, the game comes first).
    limit: AtomicUsize,
}

pub struct SeedSource {
    shared: Arc<Shared>,
    workers: Vec<JoinHandle<()>>,
}

impl SeedSource {
    /// Starts `threads` workers; `None` when the sampler cannot make this world (see [`SeedInfo::supported`]). Seed sections of another world are
    /// purged on a worker first; those of an older sampler stay (and are drawn) until the workers replace them.
    pub fn start(info: SeedInfo, sink: SeedSink, threads: usize, pause: Duration) -> Option<SeedSource> {
        Self::start_with(info, sink, threads, pause, true)
    }

    /// [`SeedSource::start`] with the setting `lod_seed_populate` (V2-7: off = the near levels are the statistical land, under their own stamp).
    pub fn start_with(info: SeedInfo, sink: SeedSink, threads: usize, pause: Duration, populate: bool) -> Option<SeedSource> {
        if !info.supported() {
            return None;
        }
        let stamp = info.stamp();
        let lineage = info.lineage();
        let threads = threads.clamp(1, MAX_THREADS);
        let shared = Arc::new(Shared {
            sink,
            info,
            stamp,
            populate: populate && crate::lod_seed::populate_env(),
            lineage,
            q: Mutex::new(Queue { list: VecDeque::new(), in_flight: HashSet::new() }),
            cv: Condvar::new(),
            stop: AtomicBool::new(false),
            paused: AtomicBool::new(false),
            pause_until: Mutex::new((!pause.is_zero()).then(|| Instant::now() + pause)),
            running: AtomicUsize::new(0),
            peak: AtomicUsize::new(0),
            made: AtomicU64::new(0),
            skipped: AtomicU64::new(0),
            gen_ns: AtomicU64::new(0),
            level_nodes: Default::default(),
            level_ns: Default::default(),
            threads,
            limit: AtomicUsize::new(threads),
        });
        let workers = (0..threads)
            .map(|i| {
                let sh = shared.clone();
                // (V2-7: the populated near land runs the server's population, which recurses: a server thread's stack size, reserved, not committed)
                std::thread::Builder::new().name(format!("lod-seed-{i}")).stack_size(256 << 20).spawn(move || worker(sh, i)).expect("spawn lod-seed worker")
            })
            .collect();
        Some(SeedSource { shared, workers })
    }

    pub fn stamp(&self) -> u32 {
        self.shared.stamp
    }

    /// V2-7: whether the near levels are the populated land.
    pub fn populates(&self) -> bool {
        self.shared.populate
    }

    pub fn threads(&self) -> usize {
        self.shared.threads
    }

    /// The nodes the view wants now, most important first: they replace the queue (a node that is not listed is dropped, the player has moved on); a node
    /// being made is not queued again. Returns at once.
    pub fn want(&self, nodes: &[Node]) {
        let items: Vec<(Node, bool)> = nodes.iter().map(|&n| (n, false)).collect();
        self.want_modes(&items);
    }

    /// [`SeedSource::want`] with a mode per node (LOD-ORDER, user 2026-11-25 "quick land, then details"): `true` makes a level-0 or level-1 node of a populating
    /// source as the quick statistical near land (the `lod_seed_populate` off making, its own stamp; skipped when the populated version is cached), `false` as
    /// the source's own making (populated). Levels 2 and up have one making: the flag does nothing there, and a source that does not populate always makes
    /// the quick land.
    pub fn want_modes(&self, nodes: &[(Node, bool)]) {
        let mut q = lock(&self.shared.q);
        let busy = std::mem::take(&mut q.in_flight);
        q.list = nodes.iter().copied().filter(|(n, _)| !busy.contains(n)).collect();
        q.in_flight = busy;
        let any = !q.list.is_empty();
        drop(q);
        if any {
            self.shared.cv.notify_all();
        }
    }

    /// Whether the node is waiting or being made.
    pub fn is_known(&self, n: Node) -> bool {
        let q = lock(&self.shared.q);
        q.in_flight.contains(&n) || q.list.iter().any(|(m, _)| *m == n)
    }

    /// Nothing is made while paused (the queue is kept).
    pub fn set_paused(&self, paused: bool) {
        self.shared.paused.store(paused, Ordering::Relaxed);
        if !paused {
            self.shared.cv.notify_all();
        }
    }

    /// Only the first `n` workers (1 to the thread count) make nodes from now on; a node being made finishes.
    pub fn set_limit(&self, n: usize) {
        self.shared.limit.store(n.clamp(1, self.shared.threads), Ordering::Relaxed);
        self.shared.cv.notify_all();
    }

    /// The current worker limit.
    pub fn limit(&self) -> usize {
        self.shared.limit.load(Ordering::Relaxed)
    }

    /// Nothing is made for this long from now.
    pub fn pause_for(&self, d: Duration) {
        *lock(&self.shared.pause_until) = Some(Instant::now() + d);
    }

    pub fn stats(&self) -> SeedStats {
        let s = &self.shared;
        let q = lock(&s.q);
        SeedStats {
            made: s.made.load(Ordering::Relaxed),
            skipped: s.skipped.load(Ordering::Relaxed),
            gen_ns: s.gen_ns.load(Ordering::Relaxed),
            queued: q.list.len(),
            running: s.running.load(Ordering::Relaxed),
            peak_running: s.peak.load(Ordering::Relaxed),
            threads: s.threads,
            by_level: std::array::from_fn(|l| (s.level_nodes[l].load(Ordering::Relaxed), s.level_ns[l].load(Ordering::Relaxed))),
        }
    }

    /// Nothing queued and nothing running.
    pub fn idle(&self) -> bool {
        let q = lock(&self.shared.q);
        q.list.is_empty() && q.in_flight.is_empty()
    }
}

impl Drop for SeedSource {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        lock(&self.shared.q).list.clear();
        self.shared.cv.notify_all();
        for w in self.workers.drain(..) {
            let _ = w.join();
        }
    }
}

/// The workers run below normal priority: they must never take a core from the frame thread. (Windows `SetThreadPriority`; elsewhere `nice`.)
fn lower_priority() {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentThread() -> *mut std::ffi::c_void;
            fn SetThreadPriority(h: *mut std::ffi::c_void, priority: i32) -> i32;
        }
        // SAFETY: `GetCurrentThread` returns a pseudo handle that is always valid for the calling thread; `SetThreadPriority` only reads its arguments.
        // THREAD_PRIORITY_BELOW_NORMAL
        unsafe { SetThreadPriority(GetCurrentThread(), -1) };
    }
    #[cfg(unix)]
    {
        extern "C" {
            fn nice(inc: i32) -> i32;
        }
        // SAFETY: `nice` takes an int and only changes the calling thread's niceness on Linux.
        unsafe { nice(5) };
    }
}

/// A level-1 node was made from its four level-0 children (the full chunks, the dearest part of the near rings): the ones the view still waits for are taken out
/// of the queue and put now, as the worker would put them (the same coverage rule), instead of making each chunk a second time. A child that is not queued
/// (not wanted, or being made by another worker) is left alone: nothing is stored that the view did not ask for.
fn put_children(sh: &Shared, kids: Vec<(i32, i32, std::collections::BTreeMap<i32, mc_lod::Section>)>, quick: bool) {
    put_listed(sh, 0, kids, quick);
}

/// The nodes of `level` made along with the asked one (a level-1 node's children; V2-7: the other nodes of a populated region) that the queue lists: taken out of
/// the queue and put; the others are dropped (the region cache answers them cheaply while it keeps them).
fn put_listed(sh: &Shared, level: u8, kids: Vec<(i32, i32, std::collections::BTreeMap<i32, mc_lod::Section>)>, quick: bool) {
    if kids.is_empty() {
        return;
    }
    let queued: Vec<bool> = {
        let mut q = lock(&sh.q);
        kids.iter()
            .map(|&(kx, kz, _)| match q.list.iter().position(|n| *n == ((level, kx, kz), quick)) {
                Some(p) => {
                    q.list.remove(p);
                    true
                }
                None => false,
            })
            .collect()
    };
    for ((kx, kz, sections), queued) in kids.into_iter().zip(queued) {
        if !queued {
            continue;
        }
        let stamp = sh.level_stamp_for(level, quick);
        match sh.sink.coverage(level, kx, kz, stamp) {
            Coverage::Full => {
                sh.sink.put_node(level, kx, kz, stamp, std::collections::BTreeMap::new(), false);
                sh.skipped.fetch_add(1, Ordering::Relaxed);
            }
            c => {
                sh.sink.put_node(level, kx, kz, stamp, sections, c == Coverage::Missing);
                sh.made.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}

impl Shared {
    /// The stamp of the sections of `level` made as the quick near land (`quick`) or as the source's own making ([`crate::lod_seed::level_stamp`]).
    fn level_stamp_for(&self, level: u8, quick: bool) -> u32 {
        crate::lod_seed::level_stamp(self.stamp, level, self.populate && !quick)
    }
}

fn worker(sh: Arc<Shared>, idx: usize) {
    let purge = idx == 0;
    lower_priority();
    // (the sampler holds a generator that is not `Send`: it is made here, on the worker)
    let Some(mut sampler) = Sampler::new(&sh.info) else { return };
    if !sh.populate {
        sampler.near_statistics();
    }
    if purge {
        sh.sink.purge_stale(sh.stamp, sh.lineage);
    }
    loop {
        let node = {
            let mut q = lock(&sh.q);
            loop {
                if sh.stop.load(Ordering::Acquire) {
                    return;
                }
                let pause_left = lock(&sh.pause_until).and_then(|t| t.checked_duration_since(Instant::now()));
                if !sh.paused.load(Ordering::Relaxed) && pause_left.is_none() && idx < sh.limit.load(Ordering::Relaxed) {
                    if let Some((n, quick)) = q.list.pop_front() {
                        q.in_flight.insert(n);
                        break (n, quick);
                    }
                }
                let wait = pause_left.unwrap_or(Duration::from_millis(250)).min(Duration::from_millis(250));
                q = sh.cv.wait_timeout(q, wait).unwrap_or_else(|e| e.into_inner()).0;
            }
        };
        let now = sh.running.fetch_add(1, Ordering::AcqRel) + 1;
        sh.peak.fetch_max(now, Ordering::AcqRel);
        let (node, quick) = node;
        let (level, x, z) = node;
        // (a source that does not populate makes the quick land whatever the mode)
        let quick = quick && sh.populate && level <= 1;
        if sh.populate && level <= 1 {
            sampler.set_near_quick(quick);
        }
        // (the quick land never replaces the populated version a cache holds: it counts as made, under the populated stamp, so the answer removes nothing)
        let populated_stamp = sh.level_stamp_for(level, false);
        let (stamp, cover) = if quick && sh.sink.coverage(level, x, z, populated_stamp) == Coverage::Full {
            (populated_stamp, Coverage::Full)
        } else {
            let stamp = sh.level_stamp_for(level, quick);
            (stamp, sh.sink.coverage(level, x, z, stamp))
        };
        match cover {
            Coverage::Full => {
                sh.sink.put_node(level, x, z, stamp, std::collections::BTreeMap::new(), false);
                sh.skipped.fetch_add(1, Ordering::Relaxed);
            }
            c => {
                let t0 = Instant::now();
                // (a panic in the sampler loses that node, not the worker: the node leaves the in-flight set and the counters stay true)
                let Ok((sections, kids)) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sampler.node_with_children(level, x, z))) else {
                    eprintln!("[lod-seed] the sampler panicked on node L{level} ({x}, {z}): skipped");
                    sh.running.fetch_sub(1, Ordering::AcqRel);
                    lock(&sh.q).in_flight.remove(&node);
                    continue;
                };
                let ns = t0.elapsed().as_nanos() as u64;
                sh.gen_ns.fetch_add(ns, Ordering::Relaxed);
                sh.level_nodes[level as usize & 7].fetch_add(1, Ordering::Relaxed);
                sh.level_ns[level as usize & 7].fetch_add(ns, Ordering::Relaxed);
                sh.sink.put_node(level, x, z, stamp, sections, c == Coverage::Missing);
                sh.made.fetch_add(1, Ordering::Relaxed);
                put_children(&sh, kids, quick);
                // (V2-7: a populated region is made whole; its other listed nodes go in now)
                for (lv, nodes) in sampler.take_extras() {
                    put_listed(&sh, lv, nodes, false);
                }
            }
        }
        sh.running.fetch_sub(1, Ordering::AcqRel);
        lock(&sh.q).in_flight.remove(&node);
    }
}

#[cfg(test)]
mod tests;
