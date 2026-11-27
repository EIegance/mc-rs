//! SRV-SAVE-THREAD: the autosave's small files (player files, `level.dat`, villages, scoreboard, maps, structure data ...) are written by
//! one writer thread instead of the tick thread. Each file is `mc_core::atomic_io::write_atomic` (write, `sync_all`, rename, folder sync:
//! two fsyncs), about 13 files every 900 ticks, which stalled the tick for 50-250 ms on slow storage.
//!
//! The tick thread still builds every byte buffer (NBT + gzip) in the same order; only the file I/O moves. The bytes of a file are exactly
//! the ones the synchronous path writes. Only code inside [`asynchronous`] (the autosave) queues; everywhere else ([`write`] called outside
//! the scope: `save-all`, `stop`, a logout, tests) writes at once, after waiting for the queue to be empty, so that an older queued write of a
//! file never lands on top of a newer one. The queue is FIFO and one thread works it, so the order of the writes of a file is the order of
//! the saves; a queued write of a file that has not started yet is replaced by a newer one of the same file (the newest bytes win).
//!
//! [`drain`] waits until everything queued is on disk (`save-all`, `stop`, before a world folder is read, backed up or deleted);
//! [`drain_pending`] is the cheap form for readers of the files (a login reads `players/NAME.dat`). A write error is logged as `<label>: <error>`
//! when it happens, as the synchronous path does.

use std::cell::Cell;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};

/// One file to replace.
pub struct Job {
    pub path: PathBuf,
    /// `level.dat`: the previous content of `path` is copied here (atomically) before `path` is replaced.
    pub backup: Option<PathBuf>,
    pub bytes: Vec<u8>,
    /// The log line's start on a failure: `<label>: <error>`.
    pub label: String,
}

/// Replaces the file (and its backup copy, if any). The same function runs on the tick thread (synchronous path) and on the writer thread.
pub fn perform(job: &Job) -> std::io::Result<()> {
    if let Some(old) = &job.backup {
        if let Ok(previous) = std::fs::read(&job.path) {
            let _ = mc_core::atomic_io::write_atomic(old, &previous);
        }
    }
    mc_core::atomic_io::write_atomic(&job.path, &job.bytes)
}

/// True when the file was written (a failure is logged).
fn run(job: &Job) -> bool {
    // (SAVE-FIX F4: what could not be written is reported to `mc_core::save_health`, which the chat warning and the ops notice read)
    let what = job.path.display().to_string();
    match perform(job) {
        Ok(()) => {
            mc_core::save_health::ok(&what);
            true
        }
        Err(e) => {
            crate::slog!("{}: {e}", job.label);
            mc_core::save_health::failed(&what, &e.to_string());
            false
        }
    }
}

fn same_file(a: &Job, b: &Job) -> bool {
    a.path == b.path && a.backup == b.backup
}

#[derive(Default)]
struct State {
    jobs: VecDeque<Job>,
    /// SAVE-FIX-D F9: writes that failed (a full disk, a locked file): tried again at the next submit and at every `drain` (`save-all`, `stop`),
    /// unless a newer write of the same file came first. At most one per file.
    failed: Vec<Job>,
    busy: bool,
    closed: bool,
}

struct Shared {
    state: Mutex<State>,
    work: Condvar,
    idle: Condvar,
}

fn lock(m: &Mutex<State>) -> MutexGuard<'_, State> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A FIFO queue of file writes worked by one thread.
pub struct Writer {
    shared: Arc<Shared>,
    /// False when the thread could not be started: jobs are then written by the caller.
    alive: bool,
}

impl Default for Writer {
    fn default() -> Self {
        Self::new()
    }
}

impl Writer {
    pub fn new() -> Writer {
        let shared = Arc::new(Shared { state: Mutex::new(State::default()), work: Condvar::new(), idle: Condvar::new() });
        let worker = shared.clone();
        let alive = std::thread::Builder::new().name("Save Writer".into()).spawn(move || Self::work(&worker)).is_ok();
        Writer { shared, alive }
    }

    fn work(shared: &Shared) {
        loop {
            let job = {
                let mut st = lock(&shared.state);
                loop {
                    if let Some(j) = st.jobs.pop_front() {
                        st.busy = true;
                        break Some(j);
                    }
                    if st.closed {
                        break None;
                    }
                    st = shared.work.wait(st).unwrap_or_else(|e| e.into_inner());
                }
            };
            let Some(job) = job else { return };
            // (a panic must not leave `busy` set: `drain` would wait for ever)
            let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&job))).unwrap_or(true);
            let mut st = lock(&shared.state);
            st.busy = false;
            if !ok && !st.jobs.iter().any(|q| same_file(q, &job)) {
                st.failed.retain(|f| !same_file(f, &job));
                st.failed.push(job);
            }
            if st.jobs.is_empty() {
                shared.idle.notify_all();
            }
        }
    }

    /// Queues `job`; a queued job of the same file (and backup) that has not started is replaced by this newer one.
    pub fn submit(&self, job: Job) {
        if !self.alive {
            run(&job);
            return;
        }
        let mut st = lock(&self.shared.state);
        // (the newer write of a file replaces its failed one)
        st.failed.retain(|f| !same_file(f, &job));
        Self::requeue_failed(&mut st);
        if let Some(queued) = st.jobs.iter_mut().find(|q| same_file(q, &job)) {
            *queued = job;
        } else {
            st.jobs.push_back(job);
        }
        drop(st);
        self.shared.work.notify_one();
    }

    /// Puts the failed writes back in the queue (once: a write that fails again lands in `failed` again and waits for the next call).
    fn requeue_failed(st: &mut State) {
        for f in std::mem::take(&mut st.failed) {
            if !st.jobs.iter().any(|q| same_file(q, &f)) {
                st.jobs.push_back(f);
            }
        }
    }

    /// Forgets the failed write of `path` (a synchronous write of it succeeded).
    fn forget(&self, path: &Path) {
        lock(&self.shared.state).failed.retain(|f| f.path != path);
    }

    /// How many writes failed and still wait for another try.
    pub fn failed_count(&self) -> usize {
        lock(&self.shared.state).failed.len()
    }

    /// True while something is queued or being written.
    pub fn pending(&self) -> bool {
        let st = lock(&self.shared.state);
        !st.jobs.is_empty() || st.busy
    }

    /// Waits until everything queued so far is on disk.
    pub fn drain(&self) {
        let mut st = lock(&self.shared.state);
        if !st.failed.is_empty() {
            Self::requeue_failed(&mut st);
            self.shared.work.notify_one();
        }
        while !st.jobs.is_empty() || st.busy {
            st = self.shared.idle.wait(st).unwrap_or_else(|e| e.into_inner());
        }
    }
}

impl Drop for Writer {
    /// The thread finishes what is queued and ends.
    fn drop(&mut self) {
        lock(&self.shared.state).closed = true;
        self.shared.work.notify_all();
    }
}

static GLOBAL: OnceLock<Writer> = OnceLock::new();

thread_local! {
    static ASYNC_DEPTH: Cell<u32> = const { Cell::new(0) };
}

struct ScopeGuard;

impl Drop for ScopeGuard {
    fn drop(&mut self) {
        ASYNC_DEPTH.with(|d| d.set(d.get().saturating_sub(1)));
    }
}

/// Runs `f` with this thread's [`write`] calls queued for the writer thread (the autosave).
pub fn asynchronous<R>(f: impl FnOnce() -> R) -> R {
    ASYNC_DEPTH.with(|d| d.set(d.get() + 1));
    let _guard = ScopeGuard;
    f()
}

fn dispatch(job: Job) -> bool {
    if ASYNC_DEPTH.with(|d| d.get()) > 0 {
        GLOBAL.get_or_init(Writer::new).submit(job);
        return true;
    }
    // (an older queued write of this file must not land after this one)
    drain();
    let written = run(&job);
    if written {
        if let Some(w) = GLOBAL.get() {
            w.forget(&job.path);
        }
    }
    written
}

/// Replaces `path` with `bytes`, atomically. Inside [`asynchronous`] the write is queued and true means "queued"; outside it is done at once
/// and true means "written". A failure is logged as `<label>: <error>`.
pub fn write(path: &Path, bytes: Vec<u8>, label: &str) -> bool {
    dispatch(Job { path: path.to_path_buf(), backup: None, bytes, label: label.to_string() })
}

/// [`write`] for `level.dat`: the file it replaces is first copied to `backup` (`level.dat_old`).
pub fn write_with_backup(path: &Path, backup: &Path, bytes: Vec<u8>, label: &str) -> bool {
    dispatch(Job { path: path.to_path_buf(), backup: Some(backup.to_path_buf()), bytes, label: label.to_string() })
}

/// [`write`] after the session lock check (`mc_core::session_lock::guard_file`, on the calling thread); a refused lock is logged, nothing is written.
pub fn write_guarded(path: &Path, bytes: Vec<u8>, label: &str) -> bool {
    if let Err(e) = mc_core::session_lock::guard_file(path) {
        crate::slog!("{label}: {e}");
        return false;
    }
    write(path, bytes, label)
}

/// Waits until every queued write is on disk (nothing to wait for when the autosave never queued one).
pub fn drain() {
    if let Some(w) = GLOBAL.get() {
        w.drain();
    }
}

/// For a reader of the saved files: waits only when something is queued.
pub fn drain_pending() {
    drain();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let d = std::env::temp_dir().join(format!("mcrs-savewriter-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn job(path: &Path, bytes: &[u8]) -> Job {
        Job { path: path.to_path_buf(), backup: None, bytes: bytes.to_vec(), label: "test".into() }
    }

    #[test]
    fn the_writer_leaves_the_same_bytes_as_the_synchronous_path() {
        let d = temp("same");
        let sync = d.join("sync.dat");
        let queued = d.join("queued.dat");
        let data: Vec<u8> = (0..5000u32).map(|i| (i * 7 % 251) as u8).collect();
        mc_core::atomic_io::write_atomic(&sync, &data).unwrap();
        let w = Writer::new();
        w.submit(job(&queued, &data));
        w.drain();
        assert_eq!(std::fs::read(&sync).unwrap(), std::fs::read(&queued).unwrap());
        assert!(!mc_core::atomic_io::tmp_path(&queued).exists(), "no temporary file is left");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_level_dat_job_keeps_the_previous_file_as_its_backup() {
        let d = temp("backup");
        let dat = d.join("level.dat");
        let old = d.join("level.dat_old");
        std::fs::write(&dat, b"first").unwrap();
        let w = Writer::new();
        w.submit(Job { path: dat.clone(), backup: Some(old.clone()), bytes: b"second".to_vec(), label: "test".into() });
        w.drain();
        assert_eq!(std::fs::read(&dat).unwrap(), b"second");
        assert_eq!(std::fs::read(&old).unwrap(), b"first");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn drain_waits_for_every_queued_file() {
        let d = temp("drain");
        let w = Writer::new();
        for i in 0..40 {
            w.submit(job(&d.join(format!("f{i}.dat")), format!("file {i}").as_bytes()));
        }
        w.drain();
        assert!(!w.pending());
        for i in 0..40 {
            assert_eq!(std::fs::read(d.join(format!("f{i}.dat"))).unwrap(), format!("file {i}").as_bytes());
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn dropping_the_writer_finishes_the_queue() {
        let d = temp("drop");
        let f = d.join("a.dat");
        {
            let w = Writer::new();
            w.submit(job(&f, b"queued"));
            // (the thread ends after the queue is empty; the drain stands for the shutdown's wait)
            w.drain();
        }
        assert_eq!(std::fs::read(&f).unwrap(), b"queued");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_later_save_of_a_file_is_never_overwritten_by_an_older_queued_one() {
        let d = temp("order");
        let f = d.join("a.dat");
        let w = Writer::new();
        for i in 0..200u32 {
            w.submit(job(&f, format!("version {i}").as_bytes()));
        }
        w.drain();
        assert_eq!(std::fs::read(&f).unwrap(), b"version 199");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_global_scope_queues_and_a_synchronous_write_after_it_wins() {
        let d = temp("global");
        let f = d.join("player.dat");
        let g = d.join("other.dat");
        // the autosave queues an older state of the file ...
        asynchronous(|| {
            assert!(write(&f, b"autosave".to_vec(), "test"));
            assert!(write(&g, b"autosave other".to_vec(), "test"));
        });
        // ... and a logout's write right after it (outside the scope) is the one that stays
        assert!(write(&f, b"logout".to_vec(), "test"));
        assert_eq!(std::fs::read(&f).unwrap(), b"logout");
        drain();
        assert_eq!(std::fs::read(&f).unwrap(), b"logout", "the older queued write did not land after it");
        assert_eq!(std::fs::read(&g).unwrap(), b"autosave other");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_failed_write_is_tried_again_at_the_next_drain() {
        let d = temp("retry");
        let target = d.join("map_0.dat");
        std::fs::create_dir_all(target.join("inner")).unwrap();
        let w = Writer::new();
        w.submit(job(&target, b"state"));
        w.drain();
        assert_eq!(w.failed_count(), 1, "the failed write is kept");
        w.drain();
        assert_eq!(w.failed_count(), 1, "still failing: kept again, and the drain ends");
        std::fs::remove_dir_all(&target).unwrap();
        w.drain();
        assert_eq!(std::fs::read(&target).unwrap(), b"state");
        assert_eq!(w.failed_count(), 0);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_newer_write_replaces_the_failed_one_and_other_files_are_retried_at_the_next_submit() {
        let d = temp("retry2");
        let (a, b) = (d.join("a.dat"), d.join("b.dat"));
        std::fs::create_dir_all(a.join("inner")).unwrap();
        std::fs::create_dir_all(b.join("inner")).unwrap();
        let w = Writer::new();
        w.submit(job(&a, b"old a"));
        w.submit(job(&b, b"old b"));
        w.drain();
        assert_eq!(w.failed_count(), 2);
        std::fs::remove_dir_all(&a).unwrap();
        std::fs::remove_dir_all(&b).unwrap();
        w.submit(job(&a, b"new a"));
        w.drain();
        assert_eq!(std::fs::read(&a).unwrap(), b"new a", "the failed old state did not land over the newer one");
        assert_eq!(std::fs::read(&b).unwrap(), b"old b", "the other file was retried by the submit");
        assert_eq!(w.failed_count(), 0);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_failing_write_is_logged_and_does_not_stop_the_queue() {
        let d = temp("fail");
        let target = d.join("dir.dat");
        std::fs::create_dir_all(target.join("inner")).unwrap();
        let ok = d.join("ok.dat");
        let w = Writer::new();
        w.submit(job(&target, b"cannot replace a folder"));
        w.submit(job(&ok, b"fine"));
        w.drain();
        assert_eq!(std::fs::read(&ok).unwrap(), b"fine");
        assert!(target.join("inner").exists(), "the folder is untouched");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn nothing_queued_means_nothing_to_wait_for() {
        // (a process that never ran an autosave: no writer exists yet)
        drain_pending();
        let w = Writer::new();
        w.drain();
        assert!(!w.pending());
    }
}
