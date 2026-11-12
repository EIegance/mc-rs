//! SAVE-AUDIT 1: Ctrl+C, SIGTERM / SIGHUP and the Windows console close / logoff / shutdown events stop the dedicated server like `/stop`
//! (vanilla saves from a shutdown hook, `MinecraftServer.java:571`). The handler only sets a flag; the tick loop of `mc_serve` sees it and
//! runs the normal stop (players, worlds, `level.dat`, session lock). A second Ctrl+C / SIGTERM while the save runs ends the process at once.
//! No dependency: `signal` (libc) / `SetConsoleCtrlHandler` (kernel32) are already linked by std.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

static REQUESTED: AtomicBool = AtomicBool::new(false);
static SIGNALS: AtomicU32 = AtomicU32::new(0);
#[cfg_attr(not(windows), allow(dead_code))]
static DONE: AtomicBool = AtomicBool::new(false);

/// A stop signal arrived (the tick loop polls this).
pub fn requested() -> bool {
    REQUESTED.load(Ordering::SeqCst)
}

/// The save finished: a Windows close handler that waits for it may return (the process ends right after).
pub fn mark_done() {
    DONE.store(true, Ordering::SeqCst);
}

/// What a signal does, apart from the OS glue: set the flag; `true` when it is the second one (the caller exits at once).
fn note_signal() -> bool {
    REQUESTED.store(true, Ordering::SeqCst);
    SIGNALS.fetch_add(1, Ordering::SeqCst) >= 1
}

#[cfg(unix)]
mod os {
    use super::*;
    extern "C" {
        fn signal(signum: i32, handler: usize) -> usize;
        fn _exit(code: i32) -> !;
    }
    extern "C" fn on_signal(_sig: i32) {
        if note_signal() {
            // SAFETY: `_exit` is async-signal-safe
            unsafe { _exit(130) }
        }
    }
    pub fn install() {
        // SIGHUP 1, SIGINT 2, SIGTERM 15
        for sig in [1, 2, 15] {
            // SAFETY: the handler only touches atomics
            unsafe {
                signal(sig, on_signal as extern "C" fn(i32) as usize);
            }
        }
    }
}

#[cfg(windows)]
mod os {
    use super::*;
    type Handler = unsafe extern "system" fn(u32) -> i32;
    extern "system" {
        fn SetConsoleCtrlHandler(handler: Option<Handler>, add: i32) -> i32;
    }
    unsafe extern "system" fn on_event(event: u32) -> i32 {
        // CTRL_C 0, CTRL_BREAK 1, CTRL_CLOSE 2, CTRL_LOGOFF 5, CTRL_SHUTDOWN 6
        if event > 6 {
            return 0;
        }
        if note_signal() {
            std::process::exit(130);
        }
        if matches!(event, 2 | 5 | 6) {
            // the OS ends the process when this returns (after ~5 s at a close): hold it until the save is done
            let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while !DONE.load(Ordering::SeqCst) && std::time::Instant::now() < end {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
        1
    }
    pub fn install() {
        // SAFETY: a plain handler registration
        unsafe {
            SetConsoleCtrlHandler(Some(on_event), 1);
        }
    }
}

#[cfg(not(any(unix, windows)))]
mod os {
    pub fn install() {}
}

/// Registers the handlers (call once, at the start of the server).
pub fn install() {
    os::install();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One test owns the globals (the tests of a crate share one process).
    #[test]
    fn a_stop_signal_sets_the_flag_and_the_second_one_is_reported() {
        assert!(!requested());
        #[cfg(unix)]
        {
            extern "C" {
                fn raise(sig: i32) -> i32;
            }
            install();
            // SAFETY: raises SIGTERM in this process; our handler is installed and only sets the flag (the first signal)
            unsafe { raise(15) };
            assert!(requested(), "SIGTERM reached the handler");
            assert_eq!(SIGNALS.load(Ordering::SeqCst), 1);
        }
        #[cfg(not(unix))]
        assert!(!note_signal(), "the first signal asks for the clean stop");
        assert!(requested());
        assert!(note_signal(), "the second one ends the process at once");
    }
}
