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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_open_means_nothing_to_wait_for() {
        clear();
        let t = std::time::Instant::now();
        assert!(save_open_world(Duration::from_secs(5)));
        assert!(t.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn a_server_that_does_not_answer_is_given_up_after_the_timeout() {
        register(&MemoryPipe::new());
        assert!(!save_open_world(Duration::from_millis(60)));
        // (the slot was taken: the next exit does not wait again)
        assert!(save_open_world(Duration::from_secs(5)));
    }
}
