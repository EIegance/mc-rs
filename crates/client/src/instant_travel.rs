//! Instant dimension travel (**not vanilla**, ON by default; P7-1, a user's request). Vanilla's `handlePlayerRespawn` opens
//! `DownloadingTerrainScreen` for another dimension (a dirt background and "Downloading terrain" until the first position packet,
//! and in single-player the screen pauses the game). With the switch on the client shows no screen on any dimension change (the Nether,
//! the End, the exit of the End): the new world is the one drawn at once (sky and fog of the dimension, then its chunks as they arrive),
//! the open screens close as `openScreen` would have closed them, the player's body waits for the first position packet where the
//! screen would have held it (nothing falls through the empty chunks), and the game is not paused.
//!
//! `--vanilla-dimension-screen` or `MC_INSTANT_TRAVEL=0` turns it off (vanilla's screen); the launcher's checkbox sets both. The login's
//! own "Downloading terrain" screen is not a dimension change and stays.

use std::sync::atomic::{AtomicBool, Ordering};

static ON: AtomicBool = AtomicBool::new(true);

/// Whether the switch is on: it is, unless the flag (`--vanilla-dimension-screen`) or the environment (`MC_INSTANT_TRAVEL=0`) says
/// vanilla. The flag wins; any other environment value (`1`, empty, garbage) leaves it on.
pub fn parse(vanilla_flag: bool, env: Option<&str>) -> bool {
    !vanilla_flag && env.is_none_or(|v| v.trim() != "0")
}

/// Sets the switch for the whole run.
pub fn set(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

/// Whether the switch is on.
pub fn enabled() -> bool {
    ON.load(Ordering::Relaxed)
}

/// Whether a dimension change opens the downloading screen (`handlePlayerRespawn`'s `openScreen(new DownloadingTerrainScreen)`).
pub fn shows_screen(instant: bool) -> bool {
    !instant
}

/// Whether the body's tick waits for the first position packet of a dimension change that showed no screen: the screen's tick would
/// have been the only one to run (`tick_remote_network`).
pub fn holds_body(instant: bool, travelling: bool, started: bool) -> bool {
    instant && travelling && !started
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn on_unless_vanilla_is_asked_for() {
        assert!(parse(false, None));
        assert!(parse(false, Some("1")));
        assert!(parse(false, Some("")));
        assert!(parse(false, Some("yes")));
        assert!(!parse(false, Some("0")));
        assert!(!parse(false, Some(" 0 ")));
        assert!(!parse(true, None));
        assert!(!parse(true, Some("1")), "the flag wins over an environment that says on");
    }

    /// A dimension change shows the downloading screen only with the switch off (vanilla).
    #[test]
    fn a_dimension_change_shows_the_screen_only_in_vanilla_mode() {
        assert!(!shows_screen(true));
        assert!(shows_screen(false));
    }

    /// The body waits for the arrival only on an instant trip that has not had its position packet yet.
    #[test]
    fn the_body_waits_for_the_first_position_only_on_an_instant_trip() {
        assert!(holds_body(true, true, false));
        assert!(!holds_body(true, true, true), "the position came");
        assert!(!holds_body(true, false, false), "a login's screen holds it, not this");
        assert!(!holds_body(false, true, false), "vanilla's screen holds it");
    }
}
