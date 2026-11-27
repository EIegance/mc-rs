//! SAVE-AUDIT 2: the ways the client ends the process without the normal quit (a Vulkan error: device lost / TDR; a panic of the main thread)
//! save the single-player world first. The integrated server's pipe is registered while a world is open; `exit_saving` asks the server to
//! stop (it saves the players and the worlds, as at "Save and Quit to Title") and waits for it, best effort: at most [`SAVE_WAIT`].

use mc_server::integrated::MemoryPipe;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Mutex;
use std::time::Duration;

/// How long an abnormal exit waits for the world to be written (the exit never hangs).
pub const SAVE_WAIT: Duration = Duration::from_secs(20);

static ACTIVE: Mutex<Option<MemoryPipe>> = Mutex::new(None);

fn slot() -> std::sync::MutexGuard<'static, Option<MemoryPipe>> {
    ACTIVE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Where the player is (RENDER-FIX-BD): what a relaunch after a lost graphics device opens again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// A single-player world: its folder.
    World(PathBuf),
    /// A multiplayer server: `host:port` as it was typed.
    Server(String),
}

static TARGET: Mutex<Option<Target>> = Mutex::new(None);

fn target_slot() -> std::sync::MutexGuard<'static, Option<Target>> {
    TARGET.lock().unwrap_or_else(|e| e.into_inner())
}

/// A world's server started: remember its pipe and its folder.
pub fn register(pipe: &MemoryPipe, world_dir: &std::path::Path) {
    *slot() = Some(pipe.clone());
    *target_slot() = Some(Target::World(world_dir.to_path_buf()));
}

/// A connection to a server was started (it is what a relaunch joins again).
pub fn register_server(address: &str) {
    *target_slot() = Some(Target::Server(address.to_string()));
}

/// The server was stopped the normal way.
pub fn clear() {
    *slot() = None;
    *target_slot() = None;
}

/// The player left the world or the server (to the title screen): a relaunch opens nothing.
pub fn clear_target() {
    *target_slot() = None;
}

/// The target now.
pub fn target() -> Option<Target> {
    target_slot().clone()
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

// ---- RENDER-FIX-BD (F1): a lost graphics device relaunches the game -------------------------------------------------------------------------

/// The variable that carries the count of lost devices to the relaunched process: `<count>;<unix seconds of the first loss>`.
pub const LOST_ENV: &str = "MC_VK_LOST";
/// This many losses within [`LOST_WINDOW_SECS`] start the game on OpenGL.
pub const LOST_LIMIT: u32 = 3;
/// The window of [`LOST_LIMIT`], seconds.
pub const LOST_WINDOW_SECS: u64 = 600;

/// What the relaunched process tells the player once a world is open: 0 = nothing, 1 = the driver was reset, 2 = reset again and again: OpenGL.
static NOTE: AtomicU8 = AtomicU8::new(0);

/// `(count, first loss)` of a [`LOST_ENV`] value.
pub fn parse_lost(v: &str) -> Option<(u32, u64)> {
    let (n, t) = v.split_once(';')?;
    Some((n.trim().parse().ok()?, t.trim().parse().ok()?))
}

/// The counters after one more loss at `now` (unix seconds), given the ones this process was started with: the window restarts when the first
/// loss is older than [`LOST_WINDOW_SECS`].
pub fn next_lost(prev: Option<(u32, u64)>, now: u64) -> (u32, u64) {
    match prev {
        Some((n, first)) if now.saturating_sub(first) <= LOST_WINDOW_SECS => (n.saturating_add(1), first),
        _ => (1, now),
    }
}

/// Whether a process started after the losses `(n, first)` runs on OpenGL: [`LOST_LIMIT`] of them within the window.
pub fn should_fall_back(n: u32, first: u64, now: u64) -> bool {
    n >= LOST_LIMIT && now.saturating_sub(first) <= LOST_WINDOW_SECS
}

/// The arguments of the relaunched client: the old ones without the target they named (`--integrated DIR`, `--connect ADDRESS`, `--open NAME`, the
/// failed-update note), plus the target the player is at (a bare `--integrated`, the default mode, stays when there is none).
pub fn relaunch_args(args: &[String], target: Option<&Target>) -> Vec<String> {
    let mut out = Vec::with_capacity(args.len() + 2);
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        let value = args.get(i + 1).filter(|v| !v.starts_with("--"));
        match a {
            "--connect" | "--open" => i += 1 + usize::from(value.is_some()),
            x if x == mc_update::swap::UPDATE_FAILED_ARG => i += 1 + usize::from(value.is_some()),
            "--integrated" if value.is_some() || target.is_some_and(|t| matches!(t, Target::World(_))) => i += 1 + usize::from(value.is_some()),
            _ => {
                out.push(args[i].clone());
                i += 1;
            }
        }
    }
    match target {
        Some(Target::World(dir)) => out.extend(["--integrated".to_string(), dir.to_string_lossy().into_owned()]),
        Some(Target::Server(address)) => out.extend(["--connect".to_string(), address.clone()]),
        None => {}
    }
    out
}

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// At start (before the options are read): the losses the earlier process reported. Past the limit the renderer is OpenGL for this run
/// (`MC_GFX_RENDERER=gl`), and the chat says what happened once a world is open ([`take_note`]).
pub fn note_start() {
    let Some((n, first)) = std::env::var(LOST_ENV).ok().and_then(|v| parse_lost(&v)) else { return };
    if should_fall_back(n, first, unix_now()) {
        eprintln!("[client] the graphics device was lost {n} times within {} minutes: starting on OpenGL", LOST_WINDOW_SECS / 60);
        std::env::set_var("MC_GFX_RENDERER", "gl");
        NOTE.store(2, Ordering::Relaxed);
    } else {
        eprintln!("[client] restarted after a lost graphics device (loss {n})");
        NOTE.store(1, Ordering::Relaxed);
    }
}

/// The one chat line the relaunched process owes the player (taken: it is said once).
pub fn take_note() -> Option<&'static str> {
    match NOTE.swap(0, Ordering::Relaxed) {
        1 => Some("The graphics driver was reset; the game restarted."),
        2 => Some("The graphics driver was reset again and again; the game now runs on OpenGL."),
        _ => None,
    }
}

/// A lost (or hung) graphics device: saves the single-player world as [`exit_saving`] does and, with `relaunch_after_gpu_reset` on, starts the game
/// again into the same world or server. `process::exit` either way (1 when the new process did not start or the setting is off).
#[cfg_attr(not(feature = "vulkan"), allow(dead_code))] // (its caller is the Vulkan backend's)
pub fn exit_saving_lost() -> ! {
    let target = target();
    let wanted = crate::settings_store::relaunch_after_gpu_reset();
    let _ = std::panic::catch_unwind(|| save_open_world(SAVE_WAIT));
    if wanted {
        let prev = std::env::var(LOST_ENV).ok().and_then(|v| parse_lost(&v));
        let (n, first) = next_lost(prev, unix_now());
        let args: Vec<String> = std::env::args().skip(1).collect();
        let args = relaunch_args(&args, target.as_ref());
        match std::env::current_exe().and_then(|exe| std::process::Command::new(exe).args(&args).env(LOST_ENV, format!("{n};{first}")).spawn()) {
            Ok(_) => {
                eprintln!("[client] the graphics device was lost: the game was saved and started again");
                std::process::exit(0);
            }
            Err(e) => eprintln!("[client] the game could not be started again: {e}"),
        }
    }
    std::process::exit(1)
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
        register(&pipe, std::path::Path::new("w"));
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

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_relaunch_keeps_the_arguments_and_replaces_the_old_target() {
        let args = v(&["--username", "Steve", "--integrated", "saves/old", "--gameDir", "g"]);
        let t = Target::World(PathBuf::from("saves/new"));
        assert_eq!(relaunch_args(&args, Some(&t)), v(&["--username", "Steve", "--gameDir", "g", "--integrated", "saves/new"]));
        let s = Target::Server("play.example:25570".into());
        assert_eq!(relaunch_args(&v(&["--connect", "a:1", "--username", "Steve"]), Some(&s)), v(&["--username", "Steve", "--connect", "play.example:25570"]));
        // at the title screen: nothing is added, the old target is gone, a bare `--integrated` (the default mode) stays
        assert_eq!(relaunch_args(&v(&["--open", "options", "--integrated", "--username", "Steve"]), None), v(&["--integrated", "--username", "Steve"]));
        assert_eq!(relaunch_args(&v(&["--connect", "a:1", "--username", "Steve"]), None), v(&["--username", "Steve"]));
        // a bare `--integrated` is replaced by a world's own
        assert_eq!(relaunch_args(&v(&["--integrated", "--username", "S"]), Some(&t)), v(&["--username", "S", "--integrated", "saves/new"]));
    }

    #[test]
    fn three_losses_within_ten_minutes_fall_back_to_opengl_three_in_two_hours_do_not() {
        let t0 = 1_000_000;
        let one = next_lost(None, t0);
        assert_eq!(one, (1, t0));
        let two = next_lost(Some(one), t0 + 120);
        let three = next_lost(Some(two), t0 + 240);
        assert_eq!(three, (3, t0));
        assert!(!should_fall_back(two.0, two.1, t0 + 130));
        assert!(should_fall_back(three.0, three.1, t0 + 250));
        // two hours apart: the count starts again each time
        let slow = next_lost(Some(next_lost(Some(next_lost(None, t0)), t0 + 7200)), t0 + 14400);
        assert_eq!(slow, (1, t0 + 14400));
        assert!(!should_fall_back(slow.0, slow.1, t0 + 14410));
        assert_eq!(parse_lost("2;1234"), Some((2, 1234)));
        assert_eq!(parse_lost("junk"), None);
    }

    #[test]
    fn the_target_follows_the_world_and_the_connection_and_clears_on_leaving() {
        let _one = SLOT_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        register(&MemoryPipe::new(), std::path::Path::new("saves/w"));
        assert_eq!(target(), Some(Target::World(PathBuf::from("saves/w"))));
        clear();
        assert_eq!(target(), None);
        register_server("h:1");
        assert_eq!(target(), Some(Target::Server("h:1".into())));
        clear_target();
        assert_eq!(target(), None);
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
        register(&MemoryPipe::new(), std::path::Path::new("w"));
        assert!(!save_open_world(Duration::from_millis(60)));
        // (the slot was taken: the next exit does not wait again)
        assert!(save_open_world(Duration::from_secs(5)));
    }
}
