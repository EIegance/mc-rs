//! CLIENT-PERF-6 A: `join(a, b)`, the frame thread's two-way fork / join: `a` runs on one persistent worker thread, `b` here, and the call returns when
//! both are done (rayon's `join`, without rayon). The worker sleeps between calls (no spinning: a weak CPU's other threads need the core).
//!
//! The closures borrow the caller's data; `join` does not return, not even by a panic of `b`, before the worker has finished `a` (the guard waits), which
//! is what makes the borrow sound. A panic of `a` is raised again on the calling thread after `b` has finished.

use std::any::Any;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::mpsc::{channel, sync_channel, Receiver, Sender, SyncSender};
use std::sync::{Mutex, OnceLock};

type Job = Box<dyn FnOnce() + Send + 'static>;

fn worker() -> &'static Mutex<Sender<Job>> {
    static W: OnceLock<Mutex<Sender<Job>>> = OnceLock::new();
    W.get_or_init(|| {
        let (tx, rx) = channel::<Job>();
        let spawned = std::thread::Builder::new().name("cull-join".into()).spawn(move || {
            while let Ok(job) = rx.recv() {
                job();
            }
        });
        if let Err(e) = spawned {
            eprintln!("[client] the fork / join worker could not start ({e}); the halves run one after the other");
        }
        Mutex::new(tx)
    })
}

/// Waits for the worker's result when dropped without having taken it (the unwinding of `b`).
struct Guard<R> {
    rx: Receiver<Result<R, Box<dyn Any + Send>>>,
    taken: bool,
}

impl<R> Guard<R> {
    fn wait(mut self) -> Result<R, Box<dyn Any + Send>> {
        self.taken = true;
        self.rx.recv().unwrap_or_else(|_| Err(Box::new("the fork / join worker is gone")))
    }
}

impl<R> Drop for Guard<R> {
    fn drop(&mut self) {
        if !self.taken {
            let _ = self.rx.recv();
        }
    }
}

/// Runs `a` on the worker and `b` on this thread; returns both results.
pub fn join<RA: Send, RB>(a: impl FnOnce() -> RA + Send, b: impl FnOnce() -> RB) -> (RA, RB) {
    let (done, rx): (SyncSender<Result<RA, Box<dyn Any + Send>>>, _) = sync_channel(1);
    let job: Box<dyn FnOnce() + Send + '_> = Box::new(move || {
        let r = catch_unwind(AssertUnwindSafe(a));
        let _ = done.send(r);
    });
    // SAFETY: the job borrows from the caller's frame. `join` returns (or unwinds) only after `guard` has received the job's result, which the job sends as its last
    // act, so the job (and what it borrows) is finished with before any borrowed data can go. If the worker is gone the job is dropped at once, unrun, and the
    // guard's `recv` fails: the same.
    let job: Job = unsafe { std::mem::transmute::<Box<dyn FnOnce() + Send + '_>, Job>(job) };
    let guard = Guard { rx, taken: false };
    // (no worker thread: the half runs here, on the job the failed send hands back)
    let back = worker().lock().unwrap_or_else(std::sync::PoisonError::into_inner).send(job).err();
    if let Some(back) = back {
        (back.0)();
    }
    let rb = b();
    let ra = guard.wait();
    match ra {
        Ok(ra) => (ra, rb),
        Err(p) => resume_unwind(p),
    }
}

#[cfg(test)]
mod tests {
    use super::join;

    #[test]
    fn both_halves_run_and_borrow_the_callers_data() {
        let data: Vec<u64> = (0..10_000).collect();
        let (lo, hi) = data.split_at(5_000);
        for _ in 0..50 {
            let (a, b) = join(|| lo.iter().sum::<u64>(), || hi.iter().sum::<u64>());
            assert_eq!(a + b, data.iter().sum::<u64>());
        }
    }

    #[test]
    fn a_panic_of_the_worker_half_comes_back_after_the_other_half_finished() {
        let mut ran = false;
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            join(|| -> u32 { panic!("half a") }, || ran = true)
        }));
        assert!(r.is_err());
        assert!(ran);
        // the worker lives on
        assert_eq!(join(|| 1, || 2), (1, 2));
    }

    #[test]
    fn a_panic_of_this_half_waits_for_the_worker_before_unwinding() {
        let flag = std::sync::atomic::AtomicBool::new(false);
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            join(
                || {
                    std::thread::sleep(std::time::Duration::from_millis(30));
                    flag.store(true, std::sync::atomic::Ordering::SeqCst);
                },
                || -> u32 { panic!("half b") },
            )
        }));
        assert!(r.is_err());
        assert!(flag.load(std::sync::atomic::Ordering::SeqCst), "the worker's half was finished before the unwind passed `join`");
    }
}
