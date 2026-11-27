//! SAVE-FIX A: what the save paths report to the player. Process-wide (the integrated server shares the process with the client; the
//! dedicated server reads it for its ops chat line). A failed write is [`failed`] under a name of what could not be saved (a file path),
//! the next good write of the same thing is [`ok`]; [`snapshot`] is the oldest thing still failing. [`progress`] tells a registered
//! callback how far a blocking save is (the dedicated server prints it, so a watcher sees the save is alive).

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::SystemTime;

/// One thing that could not be saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Health {
    /// What failed (a file path, usually).
    pub what: String,
    /// Why (the error text).
    pub err: String,
    /// When it first failed (a later failure of the same thing keeps this and updates `err`).
    pub since: SystemTime,
}

type ProgressFn = Arc<dyn Fn(usize, usize) + Send + Sync>;

struct State {
    failures: Vec<Health>,
    progress: Option<ProgressFn>,
}

static STATE: Mutex<State> = Mutex::new(State { failures: Vec::new(), progress: None });

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// `what` could not be saved.
pub fn failed(what: &str, err: &str) {
    let mut s = state();
    match s.failures.iter_mut().find(|h| h.what == what) {
        Some(h) => h.err = err.to_string(),
        None => s.failures.push(Health { what: what.to_string(), err: err.to_string(), since: SystemTime::now() }),
    }
}

/// `what` was saved (clears an earlier failure of it).
pub fn ok(what: &str) {
    let mut s = state();
    if !s.failures.is_empty() {
        s.failures.retain(|h| h.what != what);
    }
}

/// The oldest failure that is still open.
pub fn snapshot() -> Option<Health> {
    state().failures.first().cloned()
}

/// Every open failure, oldest first.
pub fn all() -> Vec<Health> {
    state().failures.clone()
}

/// Forgets every open failure (a world was closed or opened: the failures were its own).
pub fn clear() {
    state().failures.clear();
}

/// Registers (or removes) the callback `progress` calls.
pub fn set_progress_callback(f: Option<Box<dyn Fn(usize, usize) + Send + Sync>>) {
    state().progress = f.map(Arc::from);
}

/// A blocking save has written `done` of `total` region files.
pub fn progress(done: usize, total: usize) {
    let cb = state().progress.clone();
    if let Some(cb) = cb {
        cb(done, total);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_stays_until_the_same_thing_is_saved_again() {
        failed("sh-test-a", "disk full");
        failed("sh-test-b", "locked");
        failed("sh-test-a", "still full");
        let a = all().into_iter().find(|h| h.what == "sh-test-a").unwrap();
        assert_eq!(a.err, "still full");
        assert_eq!(all().iter().filter(|h| h.what == "sh-test-a").count(), 1);
        ok("sh-test-a");
        assert!(all().iter().all(|h| h.what != "sh-test-a"));
        assert!(all().iter().any(|h| h.what == "sh-test-b"));
        ok("sh-test-b");
        ok("sh-test-never-failed");
    }
}
