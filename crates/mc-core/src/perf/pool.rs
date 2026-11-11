//! A keyed worker pool for pure work (PERF.md round 2, the performance layer).
//!
//! Jobs are keyed (a chunk position). The tick thread submits jobs ahead of need and later `take`s a key at the
//! moment the faithful core needs the value: a finished result is handed over, a job still running is waited for,
//! a job still queued is withdrawn (`None`: the caller computes it inline). Because every job is a pure function of
//! its input, the value is the same whichever way it was made, so nothing the game observes depends on the number of
//! workers, their timing or which jobs were predicted. The workers never touch game state: each owns its own state
//! (e.g. a generator built from the seed), made in the thread by `make_state`.
//!
//! Stress testing: `jitter` makes every worker sleep a random 0-2 ms before and after each job (a worker-local
//! xorshift, never a game `Random`).

use crate::pos_hash::{PosMap as HashMap, PosSet as HashSet};
use std::collections::VecDeque;
use std::hash::Hash;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

struct State<K, I, O> {
    queue: VecDeque<(K, I)>,
    queued: HashSet<K>,
    running: HashSet<K>,
    /// Results with their submission order (for eviction).
    results: HashMap<K, O>,
    order: VecDeque<K>,
    /// Keys whose result is no longer wanted while their job runs.
    discarded: HashSet<K>,
    shutdown: bool,
}

struct Shared<K, I, O> {
    state: Mutex<State<K, I, O>>,
    work: Condvar,
    done: Condvar,
}

/// Counters for reports (how much the layer did).
#[derive(Default, Debug, Clone, Copy)]
pub struct PoolStats {
    pub submitted: u64,
    pub taken_ready: u64,
    pub taken_waited: u64,
    pub withdrawn: u64,
    pub missed: u64,
    pub evicted: u64,
}

pub struct Pool<K, I, O> {
    shared: Arc<Shared<K, I, O>>,
    threads: Vec<JoinHandle<()>>,
    /// At most this many results and queued jobs are kept (memory bound); `submit` refuses beyond it.
    cap: usize,
    pub stats: PoolStats,
}

impl<K, I, O> Pool<K, I, O>
where
    K: Hash + Eq + Copy + Send + 'static,
    I: Send + 'static,
    O: Send + 'static,
{
    /// `workers` threads (at least 1), each with its own state from `make_state`, running `work`.
    pub fn new<S, M, W>(name: &str, workers: usize, cap: usize, jitter: Option<u64>, make_state: M, work: W) -> Self
    where
        M: Fn() -> S + Send + Sync + 'static,
        W: Fn(&mut S, K, I) -> O + Send + Sync + 'static,
    {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                queue: VecDeque::new(),
                queued: HashSet::default(),
                running: HashSet::default(),
                results: HashMap::default(),
                order: VecDeque::new(),
                discarded: HashSet::default(),
                shutdown: false,
            }),
            work: Condvar::new(),
            done: Condvar::new(),
        });
        let make_state = Arc::new(make_state);
        let work = Arc::new(work);
        let threads = (0..workers.max(1))
            .map(|i| {
                let shared = shared.clone();
                let make_state = make_state.clone();
                let work = work.clone();
                std::thread::Builder::new()
                    .name(format!("{name}-{i}"))
                    // generation recurses deeply in places (as mc_serve's main thread)
                    .stack_size(64 << 20)
                    .spawn(move || {
                        let mut st = make_state();
                        let mut rng = jitter.map(|s| (s ^ (i as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15)) | 1);
                        loop {
                            let job = {
                                let mut g = shared.state.lock().unwrap();
                                loop {
                                    if g.shutdown {
                                        return;
                                    }
                                    if let Some((k, inp)) = g.queue.pop_front() {
                                        g.queued.remove(&k);
                                        g.running.insert(k);
                                        break (k, inp);
                                    }
                                    g = shared.work.wait(g).unwrap();
                                }
                            };
                            jitter_sleep(&mut rng);
                            // a job that panics (a path the port does not have) gives no result: the tick thread
                            // computes it inline and panics there, at the moment the core would
                            let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&mut st, job.0, job.1)));
                            if out.is_err() {
                                st = make_state();
                            }
                            jitter_sleep(&mut rng);
                            let mut g = shared.state.lock().unwrap();
                            g.running.remove(&job.0);
                            if !g.discarded.remove(&job.0) {
                                if let Ok(out) = out {
                                    g.results.insert(job.0, out);
                                    g.order.push_back(job.0);
                                }
                            }
                            drop(g);
                            shared.done.notify_all();
                        }
                    })
                    .expect("a worker thread")
            })
            .collect();
        Self { shared, threads, cap, stats: PoolStats::default() }
    }

    /// Queues a job unless the key is already queued, running or done, or the pool is full. True if queued.
    pub fn submit(&mut self, k: K, input: I) -> bool {
        let mut g = self.shared.state.lock().unwrap();
        if g.results.contains_key(&k) || g.running.contains(&k) || g.queued.contains(&k) {
            return false;
        }
        if g.queue.len() + g.results.len() >= self.cap {
            return false;
        }
        g.discarded.remove(&k);
        g.queue.push_back((k, input));
        g.queued.insert(k);
        drop(g);
        self.stats.submitted += 1;
        self.shared.work.notify_one();
        true
    }

    /// [`Pool::submit`] at the head of the queue: the next free worker runs it before the jobs queued earlier (a value
    /// needed now rather than a guess). True if queued.
    pub fn submit_front(&mut self, k: K, input: I) -> bool {
        let mut g = self.shared.state.lock().unwrap();
        if g.results.contains_key(&k) || g.running.contains(&k) || g.queued.contains(&k) {
            return false;
        }
        if g.queue.len() + g.results.len() >= self.cap {
            return false;
        }
        g.discarded.remove(&k);
        g.queue.push_front((k, input));
        g.queued.insert(k);
        drop(g);
        self.stats.submitted += 1;
        self.shared.work.notify_one();
        true
    }

    /// [`Pool::submit`] for many keys under one lock, in order, until the pool is full. Returns how many were queued.
    pub fn submit_many(&mut self, jobs: impl IntoIterator<Item = (K, I)>) -> usize {
        let mut g = self.shared.state.lock().unwrap();
        let mut n = 0;
        for (k, input) in jobs {
            if g.results.contains_key(&k) || g.running.contains(&k) || g.queued.contains(&k) {
                continue;
            }
            if g.queue.len() + g.results.len() >= self.cap {
                break;
            }
            g.discarded.remove(&k);
            g.queue.push_back((k, input));
            g.queued.insert(k);
            n += 1;
        }
        drop(g);
        self.stats.submitted += n as u64;
        if n > 0 {
            self.shared.work.notify_all();
        }
        n
    }

    /// Whether the key is queued, running or done.
    pub fn knows(&self, k: &K) -> bool {
        let g = self.shared.state.lock().unwrap();
        g.results.contains_key(k) || g.running.contains(k) || g.queued.contains(k)
    }

    /// The value for `k`: a result, or the running job's result (waited for); `None` if the key was never submitted
    /// or still queued (withdrawn: the caller computes it).
    pub fn take(&mut self, k: &K) -> Option<O> {
        self.take_or_withdraw(k).ok()
    }

    /// [`Pool::take`] that hands back the input of a job withdrawn from the queue (`Err(Some(input))`); `Err(None)`:
    /// the key is unknown (or its job panicked).
    pub fn take_or_withdraw(&mut self, k: &K) -> Result<O, Option<I>> {
        let mut g = self.shared.state.lock().unwrap();
        if let Some(o) = g.results.remove(k) {
            self.stats.taken_ready += 1;
            return Ok(o);
        }
        if g.queued.remove(k) {
            let i = g.queue.iter().position(|(q, _)| q == k).expect("a queued key is in the queue");
            let (_, input) = g.queue.remove(i).unwrap();
            self.stats.withdrawn += 1;
            return Err(Some(input));
        }
        if g.running.contains(k) {
            g.discarded.remove(k);
            loop {
                g = self.shared.done.wait(g).unwrap();
                if let Some(o) = g.results.remove(k) {
                    self.stats.taken_waited += 1;
                    return Ok(o);
                }
                if !g.running.contains(k) {
                    break;
                }
            }
        }
        self.stats.missed += 1;
        Err(None)
    }

    /// Whether the key's result is ready (taking it does not wait).
    pub fn is_done(&self, k: &K) -> bool {
        self.shared.state.lock().unwrap().results.contains_key(k)
    }

    /// Forgets the key (its result, queued job, or the result of its running job).
    pub fn discard(&mut self, k: &K) {
        let mut g = self.shared.state.lock().unwrap();
        g.results.remove(k);
        if g.queued.remove(k) {
            let i = g.queue.iter().position(|(q, _)| q == k).expect("a queued key is in the queue");
            g.queue.remove(i);
        }
        if g.running.contains(k) {
            g.discarded.insert(*k);
        }
    }

    /// Drops the oldest results until at most `keep` are left (results nobody took: a prediction that did not come
    /// true). Returns how many were dropped.
    pub fn evict_to(&mut self, keep: usize) -> usize {
        let mut g = self.shared.state.lock().unwrap();
        let mut n = 0;
        while g.results.len() > keep {
            let Some(k) = g.order.pop_front() else { break };
            if g.results.remove(&k).is_some() {
                n += 1;
            }
        }
        // the order list keeps keys already taken; trim it when it grows
        if g.order.len() > 4 * self.cap.max(16) {
            let st = &mut *g;
            st.order.retain(|k| st.results.contains_key(k));
        }
        self.stats.evicted += n as u64;
        n
    }

    /// Jobs queued + running, results held.
    pub fn sizes(&self) -> (usize, usize, usize) {
        let g = self.shared.state.lock().unwrap();
        (g.queue.len(), g.running.len(), g.results.len())
    }
}

impl<K, I, O> Drop for Pool<K, I, O> {
    fn drop(&mut self) {
        // (THREADS-AUDIT 11: a poisoned lock must still wake the workers, or the joins below wait for ever)
        {
            let mut g = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
            g.shutdown = true;
            g.queue.clear();
            g.queued.clear();
        }
        self.shared.work.notify_all();
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

fn jitter_sleep(rng: &mut Option<u64>) {
    if let Some(s) = rng.as_mut() {
        *s ^= *s << 13;
        *s ^= *s >> 7;
        *s ^= *s << 17;
        let us = *s % 2000;
        if us >= 200 {
            std::thread::sleep(std::time::Duration::from_micros(us));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_are_taken_waited_for_or_withdrawn() {
        let mut p: Pool<i32, i32, i32> = Pool::new("t", 3, 1000, Some(7), || 0u32, |n, k, i| {
            *n += 1;
            k * 1000 + i
        });
        for k in 0..200 {
            assert!(p.submit(k, k + 1));
        }
        assert!(!p.submit(5, 0), "known keys are not queued twice");
        // let the (jittered) workers finish some
        while p.sizes().2 < 20 {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let mut got = 0;
        for k in 0..200 {
            if let Some(v) = p.take(&k) {
                assert_eq!(v, k * 1000 + k + 1);
                got += 1;
            }
        }
        assert!(got > 0);
        assert_eq!(p.take(&1000), None);
        let s = p.stats;
        assert_eq!(s.taken_ready + s.taken_waited + s.withdrawn, 200);
    }

    #[test]
    fn dropping_a_pool_with_a_poisoned_lock_still_returns() {
        let p: Pool<i32, (), i32> = Pool::new("t", 2, 10, None, || (), |_, k, _| k);
        let shared = p.shared.clone();
        let _ = std::thread::spawn(move || {
            let _g = shared.state.lock().unwrap();
            panic!("poison the lock");
        })
        .join();
        assert!(p.shared.state.is_poisoned());
        // (the workers die on the poisoned lock; the drop must neither panic nor wait for them)
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            drop(p);
            let _ = tx.send(());
        });
        assert!(rx.recv_timeout(std::time::Duration::from_secs(20)).is_ok(), "the drop hung");
    }

    #[test]
    fn discard_and_evict() {
        let mut p: Pool<i32, (), i32> = Pool::new("t", 1, 10, None, || (), |_, k, _| k);
        for k in 0..10 {
            p.submit(k, ());
        }
        assert!(!p.submit(10, ()), "full");
        p.discard(&3);
        while p.sizes().0 + p.sizes().1 > 0 {
            std::thread::yield_now();
        }
        assert_eq!(p.take(&3), None);
        p.evict_to(4);
        assert_eq!(p.sizes().2, 4);
        assert_eq!(p.take(&9), Some(9));
    }

    #[test]
    fn a_job_submitted_at_the_front_runs_before_the_queue() {
        // one worker held on a gate: the queue is what it runs next, in order
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let order = Arc::new(Mutex::new(Vec::new()));
        let (g2, o2) = (gate.clone(), order.clone());
        let mut p: Pool<i32, (), i32> = Pool::new("t", 1, 10, None, || (), move |_, k, _| {
            let (m, c) = &*g2;
            let mut open = m.lock().unwrap();
            while !*open {
                open = c.wait(open).unwrap();
            }
            o2.lock().unwrap().push(k);
            k
        });
        assert!(p.submit(0, ()));
        while p.sizes().1 == 0 {
            std::thread::yield_now();
        }
        for k in 1..4 {
            assert!(p.submit(k, ()));
        }
        assert!(p.submit_front(9, ()));
        assert!(!p.submit_front(2, ()), "a known key is not queued twice");
        *gate.0.lock().unwrap() = true;
        gate.1.notify_all();
        while p.sizes().2 < 5 {
            std::thread::yield_now();
        }
        assert_eq!(*order.lock().unwrap(), vec![0, 9, 1, 2, 3]);
        let mut full: Pool<i32, (), i32> = Pool::new("t", 1, 1, None, || (), |_, k, _| k);
        full.submit(1, ());
        while full.sizes().2 == 0 {
            std::thread::yield_now();
        }
        assert!(!full.submit_front(2, ()), "a full pool refuses");
    }
}
