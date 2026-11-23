//! A small worker pool for LOD building (voxelizing, mipping, encoding, store I/O). The frame thread and the game tick only
//! [`submit`](JobPool::submit) (a lock around a heap push, never an I/O call or a wait) and [`poll`](JobPool::poll) results; all the work
//! runs on the pool's own threads. Jobs are run lowest priority value first (nearest to the camera first), ties in submission order, and
//! the queued jobs can be dropped at once when the camera moves away ([`cancel_queued`](JobPool::cancel_queued), Studio's epochs).

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};
use std::hash::BuildHasher;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

type Work<R> = Box<dyn FnOnce() -> R + Send + 'static>;

struct Job<R> {
    prio: u64,
    seq: u64,
    /// The caller's name for the job ([`JobPool::submit_tagged`]; 0 for plain submits): what [`JobPool::reprioritize`] asks about.
    tag: u64,
    work: Work<R>,
}
impl<R> PartialEq for Job<R> {
    fn eq(&self, o: &Self) -> bool {
        self.prio == o.prio && self.seq == o.seq
    }
}
impl<R> Eq for Job<R> {}
impl<R> PartialOrd for Job<R> {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl<R> Ord for Job<R> {
    // BinaryHeap pops the greatest: reverse so the smallest (prio, seq) comes first
    fn cmp(&self, o: &Self) -> Ordering {
        (o.prio, o.seq).cmp(&(self.prio, self.seq))
    }
}

struct State<R> {
    heap: BinaryHeap<Job<R>>,
    seq: u64,
    shutdown: bool,
    running: usize,
    /// Workers `0..limit` take jobs; the others wait (V2-2: fewer workers while the player is underground).
    limit: usize,
    /// LOD memory audit M9: while set no worker takes a job (the results are not being collected fast enough; running jobs finish).
    paused: bool,
}

struct Shared<R> {
    state: Mutex<State<R>>,
    cv: Condvar,
}

pub struct JobPool<R: Send + 'static> {
    shared: Arc<Shared<R>>,
    rx: Mutex<Receiver<R>>,
    threads: Vec<JoinHandle<()>>,
}

impl<R: Send + 'static> JobPool<R> {
    /// `threads` workers (at least 1), named `<name>-<n>`.
    pub fn new(name: &str, threads: usize) -> Self {
        let n = threads.max(1);
        let shared = Arc::new(Shared { state: Mutex::new(State { heap: BinaryHeap::new(), seq: 0, shutdown: false, running: 0, limit: n, paused: false }), cv: Condvar::new() });
        let (tx, rx) = channel::<R>();
        let threads = (0..n)
            .map(|i| {
                let (sh, tx) = (shared.clone(), tx.clone());
                std::thread::Builder::new().name(format!("{name}-{i}")).spawn(move || worker(sh, tx, i)).expect("spawn lod worker")
            })
            .collect();
        JobPool { shared, rx: Mutex::new(rx), threads }
    }

    /// Queues a job; returns immediately. Lower `prio` runs first.
    pub fn submit(&self, prio: u64, work: impl FnOnce() -> R + Send + 'static) {
        self.submit_tagged(prio, 0, work);
    }

    /// [`submit`](JobPool::submit) with a tag the caller can later [`reprioritize`](JobPool::reprioritize) by.
    pub fn submit_tagged(&self, prio: u64, tag: u64, work: impl FnOnce() -> R + Send + 'static) {
        let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        let seq = st.seq;
        st.seq += 1;
        st.heap.push(Job { prio, seq, tag, work: Box::new(work) });
        drop(st);
        self.shared.cv.notify_one();
    }

    /// Lets only the first `n` workers (at least 1) take jobs from now on; a running job finishes. `set_limit(usize::MAX)` gives all workers back.
    pub fn set_limit(&self, n: usize) {
        self.shared.state.lock().unwrap_or_else(|e| e.into_inner()).limit = n.max(1);
        self.shared.cv.notify_all();
    }

    /// LOD memory audit M9: back-pressure from the result side. While `paused` the workers take no new job (a running job finishes and its result is
    /// delivered), so the results waiting for the caller stay bounded by the caller's own limit plus the running jobs. `false` lets them go on.
    pub fn set_paused(&self, paused: bool) {
        self.shared.state.lock().unwrap_or_else(|e| e.into_inner()).paused = paused;
        if !paused {
            self.shared.cv.notify_all();
        }
    }

    /// The number of worker threads.
    pub fn threads(&self) -> usize {
        self.threads.len()
    }

    /// Drops every job that has not started; returns how many. Running jobs finish.
    pub fn cancel_queued(&self) -> usize {
        let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        let n = st.heap.len();
        st.heap.clear();
        n
    }

    /// Puts the queued jobs in order again without dropping them: `f(tag)` gives a job's new priority, or `None` to drop it (a job that has started is not
    /// touched; submission order breaks ties as before). Returns `(kept, dropped)`.
    pub fn reprioritize(&self, mut f: impl FnMut(u64) -> Option<u64>) -> (usize, usize) {
        let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        let jobs = std::mem::take(&mut st.heap).into_vec();
        let total = jobs.len();
        let mut kept: Vec<Job<R>> = Vec::with_capacity(total);
        for mut j in jobs {
            if let Some(p) = f(j.tag) {
                j.prio = p;
                kept.push(j);
            }
        }
        let n = kept.len();
        st.heap = BinaryHeap::from(kept);
        (n, total - n)
    }

    /// The tags of the queued jobs (a copy taken under the lock, nothing else is done there): the caller works out the new priorities outside the lock
    /// and hands them to [`apply_priorities`](JobPool::apply_priorities) (LOD memory audit M10; [`reprioritize`](JobPool::reprioritize) ran its closure,
    /// the priority function of the whole queue, with the lock held and the workers waiting).
    pub fn queued_tags(&self) -> Vec<u64> {
        let st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        st.heap.iter().map(|j| j.tag).collect()
    }

    /// Applies priorities worked out from [`queued_tags`](JobPool::queued_tags): a queued job whose tag maps to `Some(p)` gets priority `p`, to `None` is
    /// dropped, and a job that is not in `new` (submitted after the snapshot) keeps its own. Only map lookups run under the lock. Returns `(kept, dropped)`.
    pub fn apply_priorities<S: BuildHasher>(&self, new: &HashMap<u64, Option<u64>, S>) -> (usize, usize) {
        let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        let jobs = std::mem::take(&mut st.heap).into_vec();
        let total = jobs.len();
        let mut kept: Vec<Job<R>> = Vec::with_capacity(total);
        for mut j in jobs {
            match new.get(&j.tag) {
                Some(Some(p)) => {
                    j.prio = *p;
                    kept.push(j);
                }
                Some(None) => {}
                None => kept.push(j),
            }
        }
        let n = kept.len();
        st.heap = BinaryHeap::from(kept);
        (n, total - n)
    }

    /// Jobs queued or running.
    pub fn pending(&self) -> usize {
        let st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        st.heap.len() + st.running
    }

    /// One finished result, without waiting.
    pub fn poll(&self) -> Option<R> {
        self.rx.lock().unwrap_or_else(|e| e.into_inner()).try_recv().ok()
    }

    /// Up to `max` finished results, without waiting.
    pub fn poll_many(&self, max: usize) -> Vec<R> {
        let rx = self.rx.lock().unwrap_or_else(|e| e.into_inner());
        std::iter::from_fn(|| rx.try_recv().ok()).take(max).collect()
    }
}

fn worker<R: Send + 'static>(sh: Arc<Shared<R>>, tx: Sender<R>, idx: usize) {
    loop {
        let job = {
            let mut st = sh.state.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if st.shutdown {
                    return;
                }
                if idx < st.limit && !st.paused {
                    if let Some(j) = st.heap.pop() {
                        st.running += 1;
                        break j;
                    }
                }
                st = sh.cv.wait(st).unwrap_or_else(|e| e.into_inner());
            }
        };
        // THREADS-AUDIT 5: a panicking job must not kill the worker (a single-thread pool would stop for good, silently) nor leave `running`
        // raised (`busy()` / `pending()` never reaching 0 holds the world exit for its full wait): the job is lost, the worker goes on
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job.work));
        sh.state.lock().unwrap_or_else(|e| e.into_inner()).running -= 1;
        match r {
            Ok(r) => {
                if tx.send(r).is_err() {
                    return;
                }
            }
            Err(payload) => {
                let what = payload.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| payload.downcast_ref::<String>().cloned()).unwrap_or_default();
                eprintln!("[lod] a pool job panicked and was dropped: {what}");
            }
        }
    }
}

impl<R: Send + 'static> Drop for JobPool<R> {
    fn drop(&mut self) {
        {
            let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
            st.shutdown = true;
            st.heap.clear();
        }
        self.shared.cv.notify_all();
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::sync_channel;
    use std::time::{Duration, Instant};

    fn wait_for<R: Send + 'static>(p: &JobPool<R>, n: usize) -> Vec<R> {
        let mut got = Vec::new();
        let t0 = Instant::now();
        while got.len() < n {
            if let Some(r) = p.poll() {
                got.push(r);
            } else {
                assert!(t0.elapsed() < Duration::from_secs(20), "timed out waiting for {n} results, got {}", got.len());
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        got
    }

    #[test]
    fn a_limit_keeps_the_other_workers_idle_and_lifting_it_gives_them_back() {
        let p: JobPool<String> = JobPool::new("lod-limit", 3);
        assert_eq!(p.threads(), 3);
        p.set_limit(1);
        for i in 0..6 {
            p.submit(i, || std::thread::current().name().unwrap_or("?").to_string());
        }
        let got = wait_for(&p, 6);
        assert!(got.iter().all(|n| n == "lod-limit-0"), "{got:?}");
        p.set_limit(usize::MAX);
        let barrier = Arc::new(std::sync::Barrier::new(3));
        for i in 0..3 {
            let b = barrier.clone();
            p.submit(i, move || {
                b.wait();
                std::thread::current().name().unwrap_or("?").to_string()
            });
        }
        // (the three jobs wait for each other: they only finish when three workers run them at once)
        let mut got = wait_for(&p, 3);
        got.sort();
        assert_eq!(got, ["lod-limit-0", "lod-limit-1", "lod-limit-2"]);
    }

    #[test]
    fn a_paused_pool_takes_no_new_job_and_goes_on_when_released() {
        let p: JobPool<u32> = JobPool::new("lod-pause", 2);
        p.set_paused(true);
        for i in 0..4u32 {
            p.submit(u64::from(i), move || i);
        }
        std::thread::sleep(Duration::from_millis(50));
        assert!(p.poll().is_none(), "nothing runs while paused");
        assert_eq!(p.pending(), 4);
        p.set_paused(false);
        let mut got = wait_for(&p, 4);
        got.sort();
        assert_eq!(got, [0, 1, 2, 3]);
    }

    #[test]
    fn priorities_worked_out_outside_the_lock_reorder_drop_and_spare_newer_jobs() {
        let p: JobPool<u64> = JobPool::new("lod-prio", 1);
        p.set_paused(true); // (nothing starts while the queue is put in order)
        for tag in 1..=4u64 {
            p.submit_tagged(tag, tag, move || tag);
        }
        let mut tags = p.queued_tags();
        tags.sort();
        assert_eq!(tags, [1, 2, 3, 4]);
        // a job submitted after the snapshot is not in the map: it keeps its priority
        p.submit_tagged(2, 5, || 5);
        let mut new: HashMap<u64, Option<u64>> = HashMap::new();
        new.insert(1, Some(40)); // last
        new.insert(2, None); // dropped
        new.insert(3, Some(10));
        new.insert(4, Some(30));
        assert_eq!(p.apply_priorities(&new), (4, 1));
        p.set_paused(false);
        // 5 (kept 2), 3 (10), 4 (30), 1 (40)
        let got = wait_for(&p, 4);
        assert_eq!(got, [5, 3, 4, 1]);
        assert!(p.queued_tags().is_empty());
    }

    #[test]
    fn jobs_run_on_worker_threads_not_the_caller() {
        let p: JobPool<(std::thread::ThreadId, String)> = JobPool::new("lod-test", 2);
        let me = std::thread::current().id();
        p.submit(0, || (std::thread::current().id(), std::thread::current().name().unwrap_or("").to_string()));
        let (id, name) = wait_for(&p, 1).pop().unwrap();
        assert_ne!(id, me);
        assert!(name.starts_with("lod-test-"), "{name}");
    }

    #[test]
    fn submit_and_poll_never_block_on_a_busy_pool() {
        // one worker stuck in a job that waits for the test; submitting more and polling must still return at once
        let p: JobPool<u32> = JobPool::new("lod-test", 1);
        let (release_tx, release_rx) = sync_channel::<()>(0);
        let (started_tx, started_rx) = sync_channel::<()>(1);
        p.submit(0, move || {
            started_tx.send(()).unwrap();
            release_rx.recv().unwrap();
            1
        });
        started_rx.recv_timeout(Duration::from_secs(20)).unwrap();
        let t0 = Instant::now();
        for i in 0..1000 {
            p.submit(10 + i, move || 2);
        }
        assert!(p.poll().is_none());
        assert_eq!(p.pending(), 1001);
        assert!(t0.elapsed() < Duration::from_millis(500), "frame-thread calls took {:?}", t0.elapsed());
        assert_eq!(p.cancel_queued(), 1000);
        release_tx.send(()).unwrap();
        assert_eq!(wait_for(&p, 1), vec![1]);
        assert!(p.poll().is_none(), "the cancelled jobs never ran");
    }

    #[test]
    fn reprioritize_reorders_and_drops_without_losing_the_others() {
        let p: JobPool<u64> = JobPool::new("lod-test", 1);
        let (release_tx, release_rx) = sync_channel::<()>(0);
        let (started_tx, started_rx) = sync_channel::<()>(1);
        p.submit(0, move || {
            started_tx.send(()).unwrap();
            release_rx.recv().unwrap();
            0
        });
        started_rx.recv_timeout(Duration::from_secs(20)).unwrap();
        for tag in 1..=5u64 {
            p.submit_tagged(tag * 10, tag, move || tag);
        }
        // reverse the order, drop tag 3
        assert_eq!(p.reprioritize(|t| (t != 3).then_some(100 - t)), (4, 1));
        release_tx.send(()).unwrap();
        assert_eq!(wait_for(&p, 5), vec![0, 5, 4, 2, 1]);
        assert!(p.poll().is_none());
    }

    #[test]
    fn nearest_first_then_submission_order() {
        let p: JobPool<u64> = JobPool::new("lod-test", 1);
        let (release_tx, release_rx) = sync_channel::<()>(0);
        let (started_tx, started_rx) = sync_channel::<()>(1);
        p.submit(0, move || {
            started_tx.send(()).unwrap();
            release_rx.recv().unwrap();
            0
        });
        started_rx.recv_timeout(Duration::from_secs(20)).unwrap();
        // queued while the worker is busy, so the order is decided by the heap alone
        for (prio, tag) in [(50u64, 1u64), (10, 2), (50, 3), (10, 4), (30, 5)] {
            p.submit(prio, move || tag);
        }
        release_tx.send(()).unwrap();
        let got = wait_for(&p, 6);
        assert_eq!(got, vec![0, 2, 4, 5, 1, 3]);
    }

    #[test]
    fn a_panicking_job_is_dropped_and_the_worker_and_the_counts_survive() {
        let p: JobPool<u8> = JobPool::new("lod-panic-test", 1);
        p.submit(0, || panic!("a bad job"));
        p.submit(1, || 7);
        // the one worker ran both: the second result arrives, and nothing stays counted as running
        assert_eq!(wait_for(&p, 1), vec![7]);
        let t0 = Instant::now();
        while p.pending() != 0 {
            assert!(t0.elapsed() < Duration::from_secs(20), "pending stuck at {}", p.pending());
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn drop_joins_the_workers() {
        let p: JobPool<u8> = JobPool::new("lod-test", 3);
        for i in 0..20 {
            p.submit(i, || 1);
        }
        drop(p); // must return (running jobs finish, queued ones are dropped)
    }
}
