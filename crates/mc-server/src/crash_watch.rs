//! DEEP-BEACON-2 / DEEP-TNT-FREEZE: the ways a crash can leave no report, and what covers them.
//!
//! `install_panic_hook` + a `catch_unwind` at the top of a thread write `crash-reports/crash-DATE-client.txt` for a panic that unwinds to
//! the top. Not covered by that: a **stack overflow** or other fatal exception (the process dies in the system's handler, no panic), a panic that
//! **aborts** (a panic in a destructor, in a callback of the graphics driver) and a **hang** of the integrated server (no panic at all). This
//! module adds
//!
//! * the **breadcrumb**: every panic (rate limited) overwrites `crash-reports/last-panic-<who>.txt` with its message, thread, place and backtrace,
//!   so a process that aborts right after has left its last words;
//! * the **session marker** `crash-reports/.session-<who>-<pid>`, made at the start and removed at a clean end (and by the paths that write their
//!   own report); the next start that finds the marker of a process that is gone writes `crash-DATE-<who>-aborted.txt` from the breadcrumb, with
//!   the newest flight record named. Interactive runs only (the caller decides);
//! * on Windows a **fatal exception filter** (stack overflow, access violation): writes `crash-DATE-<who>-fatal.txt` with the code and the
//!   address from inside the dying process, on the little stack it has left, before the system ends it;
//! * the integrated server's **watchdog**: [`spawn_watchdog`] writes `crash-DATE-server-hang.txt` (the phase the server was in, from
//!   `mc_core::hang_note`, and where) when no tick ended for a minute and a half, and ends the game with it as a crash of the server thread
//!   (the client then writes its own report, as for a panic), instead of a window that never answers.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The game folder and the name of the program ("client", "server") the breadcrumb and the fatal filter write for.
static TARGET: Mutex<Option<(PathBuf, String)>> = Mutex::new(None);

fn now_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Says where the breadcrumbs and the reports of the filter go.
pub fn set_target(dir: &Path, who: &str) {
    if let Ok(mut t) = TARGET.lock() {
        *t = Some((dir.to_path_buf(), who.to_string()));
    }
}

fn target() -> Option<(PathBuf, String)> {
    TARGET.lock().ok().and_then(|t| t.clone())
}

/// `crash-reports/last-panic-<who>.txt`.
pub fn breadcrumb_path(dir: &Path, who: &str) -> PathBuf {
    dir.join("crash-reports").join(format!("last-panic-{who}.txt"))
}

/// The panic hook's part: the breadcrumb. At most 8 writes in any 10 seconds (a loop of caught panics does not fill the disk).
pub fn note_panic(record: &crate::crash::PanicRecord) {
    static WINDOW: Mutex<(i64, u32)> = Mutex::new((0, 0));
    let Some((dir, who)) = target() else { return };
    let now = now_secs();
    if let Ok(mut w) = WINDOW.lock() {
        if now - w.0 >= 10 {
            *w = (now, 0);
        }
        w.1 += 1;
        if w.1 > 8 {
            return;
        }
    }
    let thread = std::thread::current();
    let text = format!(
        "Time: {} (UTC)\nThread: {}\npanic: {}\n\tat {}\n\n{}\n",
        crate::crash::file_stamp(now),
        thread.name().unwrap_or("(unnamed)"),
        record.message,
        record.location,
        record.backtrace
    );
    let path = breadcrumb_path(&dir, &who);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, text);
}

// ---------------------------------------------------------------------------------------------------------------------------------------
// the session marker

fn marker_path(dir: &Path, who: &str, pid: u32) -> PathBuf {
    dir.join("crash-reports").join(format!(".session-{who}-{pid}"))
}

/// Whether the process `pid` is running.
fn process_alive(pid: u32) -> bool {
    #[cfg(windows)]
    {
        extern "system" {
            fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut core::ffi::c_void;
            fn CloseHandle(h: *mut core::ffi::c_void) -> i32;
        }
        // SAFETY: plain system calls with a process id and the handle they return
        unsafe {
            // PROCESS_QUERY_LIMITED_INFORMATION
            let h = OpenProcess(0x1000, 0, pid);
            if h.is_null() {
                return false;
            }
            CloseHandle(h);
            true
        }
    }
    #[cfg(not(windows))]
    {
        Path::new(&format!("/proc/{pid}")).exists()
    }
}

/// The start of an interactive run: markers of earlier runs whose process is gone (they ended without a clean end) each get a report
/// `crash-DATE-<who>-aborted.txt`, made from the breadcrumb if it is newer than the marker; then this run's marker is made. Returns the
/// reports written.
pub fn begin_session(dir: &Path, who: &str) -> Vec<PathBuf> {
    let reports = dir.join("crash-reports");
    let mut written = Vec::new();
    let prefix = format!(".session-{who}-");
    if let Ok(entries) = std::fs::read_dir(&reports) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let Some(pid) = name.strip_prefix(&prefix).and_then(|p| p.parse::<u32>().ok()) else { continue };
            if pid == std::process::id() || process_alive(pid) {
                continue;
            }
            let marker_time = e.metadata().and_then(|m| m.modified()).ok();
            let started = std::fs::read_to_string(e.path()).unwrap_or_default();
            let crumb = breadcrumb_path(dir, who);
            let crumb_new = match (std::fs::metadata(&crumb).and_then(|m| m.modified()).ok(), marker_time) {
                (Some(c), Some(m)) => c >= m,
                _ => false,
            };
            let secs = now_secs();
            let mut text = String::new();
            text.push_str("---- Minecraft Crash Report ----\n// The Rust port of 1.6.4 stopped\n\n");
            text.push_str(&format!("Time: {} (UTC)\n", crate::crash::file_stamp(secs).replace('_', " ").replace('.', ":")));
            text.push_str(&format!("Description: the {who} of the earlier run (process {pid}, {}) ended without a clean exit; no crash report could be written\n\n", started.trim()));
            text.push_str("Causes that leave nothing behind: a stack overflow, an abort after a panic in a destructor or a driver callback, a graphics driver\n");
            text.push_str("crash, the process killed. If a panic came just before, its last words follow.\n\n");
            if crumb_new {
                text.push_str("-- The last panic of that run --\n");
                text.push_str(&std::fs::read_to_string(&crumb).unwrap_or_default());
            } else {
                text.push_str("-- No panic was recorded after that run began --\n");
            }
            if let Some(flight) = newest_flight_record(dir) {
                text.push_str(&format!("\n-- The newest flight record: {} --\n", flight.display()));
            }
            let path = reports.join(format!("crash-{}-{who}-aborted.txt", crate::crash::file_stamp(secs)));
            if std::fs::write(&path, text).is_ok() {
                written.push(path);
            }
            let _ = std::fs::remove_file(e.path());
        }
    }
    let _ = std::fs::create_dir_all(&reports);
    let _ = std::fs::write(marker_path(dir, who, std::process::id()), format!("started {} UTC", crate::crash::file_stamp(now_secs())));
    written
}

/// A clean end (or a path that wrote its own report): this run's marker goes.
pub fn end_session(dir: &Path, who: &str) {
    let _ = std::fs::remove_file(marker_path(dir, who, std::process::id()));
}

/// The newest file of `flight/` or `flight-records/` or the like in the game folder whose name starts with "flight" (the recorder's own folder
/// is the client's business; this only names what is there).
fn newest_flight_record(dir: &Path) -> Option<PathBuf> {
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    for sub in ["flight", "flight-records", "crash-reports", "."] {
        let Ok(entries) = std::fs::read_dir(dir.join(sub)) else { continue };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if !name.starts_with("flight") {
                continue;
            }
            if let Ok(t) = e.metadata().and_then(|m| m.modified()) {
                if best.as_ref().is_none_or(|(b, _)| t > *b) {
                    best = Some((t, e.path()));
                }
            }
        }
    }
    best.map(|b| b.1)
}

// ---------------------------------------------------------------------------------------------------------------------------------------
// the fatal exception filter (Windows)

/// Windows: a fatal exception (stack overflow, access violation, illegal instruction ...) writes `crash-DATE-<who>-fatal.txt` from inside the
/// dying process, then the system ends it as before. A stack overflow leaves a few kilobytes of stack: the report is short and written first.
#[cfg(windows)]
pub fn install_fatal_filter(dir: &Path, who: &str) {
    set_target(dir, who);
    #[repr(C)]
    #[allow(dead_code)]
    struct ExceptionRecord {
        code: u32,
        flags: u32,
        record: *mut ExceptionRecord,
        address: *mut core::ffi::c_void,
    }
    #[repr(C)]
    #[allow(dead_code)]
    struct ExceptionPointers {
        record: *mut ExceptionRecord,
        context: *mut core::ffi::c_void,
    }
    extern "system" {
        fn SetUnhandledExceptionFilter(f: Option<unsafe extern "system" fn(*const ExceptionPointers) -> i32>) -> *mut core::ffi::c_void;
    }
    unsafe extern "system" fn filter(p: *const ExceptionPointers) -> i32 {
        static ONCE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if ONCE.swap(true, Ordering::SeqCst) {
            return 0;
        }
        // SAFETY: the system passes a valid pointer to the exception it is dispatching
        let (code, address) = unsafe {
            let r = (*p).record;
            if r.is_null() {
                (0, 0)
            } else {
                ((*r).code, (*r).address as usize)
            }
        };
        let what = match code {
            0xC000_00FD => "stack overflow",
            0xC000_0005 => "access violation",
            0xC000_001D => "illegal instruction",
            0xC000_0094 | 0xC000_0095 => "integer division by zero or overflow",
            0xC000_0409 => "fail fast (an abort)",
            _ => "fatal exception",
        };
        if let Some((dir, who)) = target() {
            let secs = now_secs();
            let thread = std::thread::current();
            let record = crate::crash::PanicRecord {
                message: format!("{what}: exception {code:#010x} at address {address:#x} in thread {}", thread.name().unwrap_or("(unnamed)")),
                location: "(a fatal exception: no panic, so no backtrace; the address is inside the executable, and `last-panic-*.txt` has the last panic before it)".into(),
                backtrace: String::new(),
            };
            let text = crate::crash::crash_report_text(secs, &format!("Fatal exception in the {who}"), &record, -1);
            let path = dir.join("crash-reports").join(format!("crash-{}-{who}-fatal.txt", crate::crash::file_stamp(secs)));
            let _ = std::fs::create_dir_all(dir.join("crash-reports"));
            let _ = std::fs::write(&path, text);
            // (the marker is not needed: the report is the evidence)
            let _ = std::fs::remove_file(marker_path(&dir, &who, std::process::id()));
        }
        0 // EXCEPTION_CONTINUE_SEARCH: the system ends the process as it did
    }
    // SAFETY: registers a function of the right signature; the previous filter (none) is dropped
    unsafe {
        SetUnhandledExceptionFilter(Some(filter));
    }
}

/// Other systems: the session marker and the breadcrumb are all there is.
#[cfg(not(windows))]
pub fn install_fatal_filter(dir: &Path, who: &str) {
    set_target(dir, who);
}

// ---------------------------------------------------------------------------------------------------------------------------------------
// the integrated server's watchdog

static BEAT: AtomicU64 = AtomicU64::new(0);

fn clock_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

/// The server thread's run loop calls this every pass.
pub fn beat() {
    BEAT.store(clock_ms(), Ordering::Relaxed);
}

/// DEEP-BEACON-HANG: the program's way to read the call stacks of its threads (a thread cannot be asked for its stack from another one without the
/// platform's debug calls, which only the program that owns them sets up): the client sets it, and the text goes into the hang report.
static STACKS: OnceLock<fn() -> String> = OnceLock::new();

/// Sets the function whose text (the stacks of the process's threads) the hang report holds. Once.
pub fn set_stacks_hook(f: fn() -> String) {
    let _ = STACKS.set(f);
}

/// What the watchdog writes (and what the client shows) for a server that did not end a tick for `stalled` seconds.
pub fn hang_message(stalled: u64) -> String {
    let (note, at) = mc_core::hang_note::get();
    format!(
        "the server has not finished a tick for {stalled} s; it was last in {} (at {}, {}, {})",
        note.name(),
        at[0],
        at[1],
        at[2]
    )
}

/// The hang report `crash-DATE-server-hang.txt` in `dir` (its path).
pub fn write_hang_report(dir: &Path, stalled: u64) -> std::io::Result<PathBuf> {
    write_hang_report_with(dir, hang_message(stalled))
}

/// [`write_hang_report`] with the message of the caller (the stopping server says it never finished saving).
pub fn write_hang_report_with(dir: &Path, message: String) -> std::io::Result<PathBuf> {
    let secs = now_secs();
    let record = crate::crash::PanicRecord {
        message,
        location: "(the server thread never ended its tick: no panic; the stacks of the threads follow when the program can read them)".into(),
        backtrace: STACKS.get().map(|f| std::panic::catch_unwind(f).unwrap_or_default()).unwrap_or_default(),
    };
    let reports = dir.join("crash-reports");
    std::fs::create_dir_all(&reports)?;
    let path = reports.join(format!("crash-{}-server-hang.txt", crate::crash::file_stamp(secs)));
    std::fs::write(&path, crate::crash::crash_report_text(secs, "The integrated server stopped responding", &record, -1))?;
    Ok(path)
}

/// How long a server that was asked to stop may take to end its thread (the shutdown save of a big world) before the watchdog calls it hung
/// (`MC_STOP_SECONDS` changes it). The client's wait for the thread ends with it.
/// Ten minutes: the shutdown save does not beat, and a slow disk with a big world is slow, not hung (integration review 2026-11-11).
pub const STOP_LIMIT_SECS: u64 = 600;

/// The stop limit in use: `MC_STOP_SECONDS` (at least 1), else [`STOP_LIMIT_SECS`].
pub fn stop_limit() -> Duration {
    Duration::from_secs(std::env::var("MC_STOP_SECONDS").ok().and_then(|s| s.parse::<u64>().ok()).filter(|&s| s > 0).unwrap_or(STOP_LIMIT_SECS))
}

/// The age the watchdog judges and the limit it compares with, in ms: the beat's age with the run `limit`, or, once the server was asked to
/// stop (`stop_since`, the clock reading when the watchdog first saw it), the time since the later of the two with `stop_limit` (the shutdown
/// does not beat; THREADS-AUDIT 1: a muted watchdog left Save and Quit waiting for a hung server for ever).
fn judge(now: u64, last: u64, stop_since: Option<u64>, limit_ms: u64, stop_limit_ms: u64) -> (u64, u64) {
    match stop_since {
        Some(since) => (now.saturating_sub(last.max(since)), stop_limit_ms),
        None => (now.saturating_sub(last), limit_ms),
    }
}

/// Starts the watchdog thread: once the beat is `limit` old (or, after a stop was requested, `stop_limit` has passed without the thread
/// ending) it writes the hang report to `dir`, calls `on_hang(message)` once, and stops. `finished` says the server's thread has ended.
pub fn spawn_watchdog(
    dir: PathBuf,
    limit: Duration,
    stop_limit: Duration,
    finished: impl Fn() -> bool + Send + 'static,
    stopping: impl Fn() -> bool + Send + 'static,
    on_hang: impl FnOnce(String) + Send + 'static,
) {
    let _ = std::thread::Builder::new().name("Server watchdog".into()).spawn(move || {
        let limit_ms = limit.as_millis() as u64;
        let stop_limit_ms = stop_limit.as_millis() as u64;
        let mut on_hang = Some(on_hang);
        let mut stop_since: Option<u64> = None;
        loop {
            std::thread::sleep(Duration::from_millis(500));
            if finished() {
                return;
            }
            let last = BEAT.load(Ordering::Relaxed);
            let is_stopping = stopping();
            if is_stopping && stop_since.is_none() {
                stop_since = Some(clock_ms());
            }
            if last == 0 && !is_stopping {
                continue;
            }
            let (age, lim) = judge(clock_ms(), last, stop_since, limit_ms, stop_limit_ms);
            if age < lim {
                continue;
            }
            let message = if is_stopping {
                format!("the server did not finish saving and stopping within {} s; it was last in {}", age / 1000, mc_core::hang_note::get().0.name())
            } else {
                hang_message(age / 1000)
            };
            crate::slog!("Encountered an unexpected exception: {message}");
            match write_hang_report_with(&dir, message.clone()) {
                Ok(p) => crate::slog!("This crash report has been saved to: {}", p.display()),
                Err(e) => crate::slog!("We were unable to save this crash report to disk: {e}"),
            }
            if let Some(f) = on_hang.take() {
                f(message);
            }
            return;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A scratch folder (the crate has no tempfile); the system's temp dir cleans up after the run.
    struct Scratch(PathBuf);
    impl Scratch {
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn scratch() -> Scratch {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!("mcrs-cw-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        std::fs::create_dir_all(&p).unwrap();
        Scratch(p)
    }

    #[test]
    fn a_dead_sessions_marker_becomes_a_report_with_the_last_panic() {
        let tmp = scratch();
        let dir = tmp.path();
        std::fs::create_dir_all(dir.join("crash-reports")).unwrap();
        // the marker of a process that is gone, a breadcrumb newer than it
        std::fs::write(marker_path(dir, "client", 4_000_000_000), "started 2026-11-08").unwrap();
        std::thread::sleep(Duration::from_millis(20));
        set_target(dir, "client");
        note_panic(&crate::crash::PanicRecord { message: "index out of bounds: the len is 3 but the index is 7".into(), location: "x.rs:1:2".into(), backtrace: "frame 0".into() });
        let written = begin_session(dir, "client");
        assert_eq!(written.len(), 1, "{written:?}");
        let text = std::fs::read_to_string(&written[0]).unwrap();
        assert!(text.contains("ended without a clean exit") && text.contains("index out of bounds") && text.contains("x.rs:1:2"), "{text}");
        assert!(written[0].to_string_lossy().ends_with("-client-aborted.txt"));
        // this run's marker exists and a clean end removes it: the next start has nothing to report
        assert!(marker_path(dir, "client", std::process::id()).exists());
        end_session(dir, "client");
        assert!(begin_session(dir, "client").is_empty());
        end_session(dir, "client");
    }

    #[test]
    fn a_marker_of_a_running_process_is_left_alone() {
        let tmp = scratch();
        std::fs::create_dir_all(tmp.path().join("crash-reports")).unwrap();
        // (this very process, as another "run": it is alive)
        std::fs::write(marker_path(tmp.path(), "client", std::process::id()), "x").unwrap();
        assert!(begin_session(tmp.path(), "client").is_empty());
        end_session(tmp.path(), "client");
    }

    #[test]
    fn the_hang_report_names_the_phase_and_the_place() {
        let tmp = scratch();
        let before = mc_core::hang_note::set_at(mc_core::hang_note::Note::Explosion, 12, -3, 40);
        let path = write_hang_report(tmp.path(), 91).unwrap();
        mc_core::hang_note::set(before);
        let text = std::fs::read_to_string(path).unwrap();
        assert!(text.contains("stopped responding") && text.contains("an explosion") && text.contains("12, -3, 40") && text.contains("91 s"), "{text}");
    }

    #[test]
    fn a_stopping_server_is_judged_by_the_stop_limit_from_the_stop() {
        // running: the beat's age, the run limit
        assert_eq!(judge(100_000, 90_000, None, 60_000, 120_000), (10_000, 60_000));
        // stopping: the beat before the stop does not count, the time since the stop does, with the stop limit
        assert_eq!(judge(100_000, 10_000, Some(95_000), 60_000, 120_000), (5_000, 120_000));
        assert_eq!(judge(100_000, 99_000, Some(95_000), 60_000, 120_000), (1_000, 120_000));
    }

    #[test]
    fn the_watchdog_fires_for_a_server_that_never_ends_its_stop() {
        let tmp = scratch();
        let fired = std::sync::Arc::new(Mutex::new(Vec::<String>::new()));
        let f = fired.clone();
        beat();
        // (stopping from the start; the run limit is long, the stop limit short)
        spawn_watchdog(tmp.path().to_path_buf(), Duration::from_secs(600), Duration::from_millis(1200), || false, || true, move |m| f.lock().unwrap().push(m));
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(250));
            if !fired.lock().unwrap().is_empty() {
                break;
            }
        }
        let got = fired.lock().unwrap().clone();
        assert_eq!(got.len(), 1);
        assert!(got[0].contains("did not finish saving"), "{got:?}");
    }

    #[test]
    fn the_watchdog_fires_once_when_the_beat_stops_and_not_before() {
        let tmp = scratch();
        let fired = std::sync::Arc::new(Mutex::new(Vec::<String>::new()));
        let f = fired.clone();
        beat();
        spawn_watchdog(tmp.path().to_path_buf(), Duration::from_millis(1200), Duration::from_secs(60), || false, || false, move |m| f.lock().unwrap().push(m));
        // beating keeps it quiet
        for _ in 0..8 {
            std::thread::sleep(Duration::from_millis(250));
            beat();
        }
        assert!(fired.lock().unwrap().is_empty());
        // the beat stops: within a few seconds it reports once
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(250));
            if !fired.lock().unwrap().is_empty() {
                break;
            }
        }
        assert_eq!(fired.lock().unwrap().len(), 1);
        assert!(std::fs::read_dir(tmp.path().join("crash-reports")).unwrap().flatten().any(|e| e.file_name().to_string_lossy().ends_with("-server-hang.txt")));
    }
}
