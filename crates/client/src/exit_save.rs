//! SAVE-AUDIT 2: the ways the client ends the process without the normal quit (a Vulkan error: device lost / TDR; a panic of the main thread)
//! save the single-player world first. The integrated server's pipe is registered while a world is open; `exit_saving` asks the server to
//! stop (it saves the players and the worlds, as at "Save and Quit to Title") and waits for it, best effort: at most [`SAVE_WAIT`].

use mc_server::integrated::MemoryPipe;
use std::sync::Mutex;
use std::time::Duration;

/// How long an abnormal exit waits for the world to be written (the exit never hangs).
pub const SAVE_WAIT: Duration = Duration::from_secs(20);

static ACTIVE: Mutex<Option<MemoryPipe>> = Mutex::new(None);

fn slot() -> std::sync::MutexGuard<'static, Option<MemoryPipe>> {
    ACTIVE.lock().unwrap_or_else(|e| e.into_inner())
}

/// A world's server started: remember its pipe.
pub fn register(pipe: &MemoryPipe) {
    *slot() = Some(pipe.clone());
}

/// The server was stopped the normal way.
pub fn clear() {
    *slot() = None;
}

/// Stops and saves the open single-player world (nothing open: nothing to do). True when there was nothing to save or it is saved.
pub fn save_open_world(timeout: Duration) -> bool {
    // (taken, so that a second abnormal exit, e.g. the panic of a panic, does not wait again)
    let pipe = slot().take();
    match pipe {
        None => true,
        Some(p) => {
            eprintln!("[client] leaving abnormally: saving the single-player world");
            let ok = p.stop_and_wait(timeout);
            if !ok {
                eprintln!("[client] the world was not saved within {} s", timeout.as_secs());
            }
            ok
        }
    }
}

/// `process::exit(code)` after [`save_open_world`].
#[cfg_attr(not(feature = "vulkan"), allow(dead_code))] // (its callers are the Vulkan backend's)
pub fn exit_saving(code: i32) -> ! {
    // (a panic in the save must not stop the exit)
    let _ = std::panic::catch_unwind(|| save_open_world(SAVE_WAIT));
    std::process::exit(code)
}

/// SAVE-LOAD-FIX S8: Ctrl+C in the client's console, closing that console window, and a Windows log-off / shutdown end the program without the normal
/// quit: everything since the last autosave was lost. The handlers (`mc_server::shutdown_signal`, the dedicated server's) only set a flag; this thread
/// sees it, saves the open single-player world ([`save_open_world`]), tells the handler it may return and ends the program. A second signal ends the
/// process at once (the handler's rule). Call once, for a run started for a human.
pub fn watch_stop_signals() {
    mc_server::shutdown_signal::install();
    let spawned = std::thread::Builder::new().name("stop-signal".into()).spawn(|| {
        let ended = on_stop_signal(
            mc_server::shutdown_signal::requested,
            || std::thread::sleep(Duration::from_millis(25)),
            SAVE_WAIT,
            mc_server::shutdown_signal::mark_done,
        );
        if ended {
            std::process::exit(0);
        }
    });
    if let Err(e) = spawned {
        eprintln!("[client] the stop-signal thread could not start: {e}");
    }
}

/// The body of the watcher thread, with the flag, the pause and the final step injected: waits for `requested`, saves the open world (at most
/// `timeout`), calls `done`. True once it has run.
fn on_stop_signal(requested: impl Fn() -> bool, mut pause: impl FnMut(), timeout: Duration, done: impl FnOnce()) -> bool {
    while !requested() {
        pause();
    }
    eprintln!("[client] stop signal received: saving the world and ending");
    // (a panic in the save must not keep the handler waiting)
    let _ = std::panic::catch_unwind(|| save_open_world(timeout));
    done();
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tests share the process-wide pipe slot: one at a time.
    static SLOT_TESTS: Mutex<()> = Mutex::new(());

    /// SAVE-LOAD-FIX S8: a stop signal stops the registered integrated server (which saves the world) and then lets the handler go.
    #[test]
    fn a_stop_signal_saves_the_open_world_and_releases_the_handler() {
        let _one = SLOT_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let pipe = MemoryPipe::new();
        register(&pipe);
        let flag = std::sync::atomic::AtomicBool::new(false);
        let polls = std::cell::Cell::new(0);
        let released = std::cell::Cell::new(false);
        let ended = on_stop_signal(
            || flag.load(std::sync::atomic::Ordering::SeqCst),
            || {
                polls.set(polls.get() + 1);
                if polls.get() == 3 {
                    assert!(!pipe.stop_requested(), "nothing happens before the signal");
                    flag.store(true, std::sync::atomic::Ordering::SeqCst);
                }
            },
            Duration::from_millis(60),
            || released.set(true),
        );
        assert!(ended && released.get(), "the handler is released after the save");
        assert!(pipe.stop_requested(), "the integrated server was asked to stop (it saves the world on the way out)");
        clear();
    }

    #[test]
    fn nothing_open_means_nothing_to_wait_for() {
        let _one = SLOT_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        clear();
        let t = std::time::Instant::now();
        assert!(save_open_world(Duration::from_secs(5)));
        assert!(t.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn a_server_that_does_not_answer_is_given_up_after_the_timeout() {
        let _one = SLOT_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        register(&MemoryPipe::new());
        assert!(!save_open_world(Duration::from_millis(60)));
        // (the slot was taken: the next exit does not wait again)
        assert!(save_open_world(Duration::from_secs(5)));
    }
}
