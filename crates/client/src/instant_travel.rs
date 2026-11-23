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

/// What an arrival does to the screens and the mouse (DS3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Arrival {
    /// Close every open screen.
    pub clear: bool,
    /// Capture the mouse: nothing is open afterwards and the window is active (vanilla's `setIngameFocus` only grabs when `Display.isActive()`).
    pub grab: bool,
    /// Open the game menu instead: nothing is open, the window is not active and `pauseOnLostFocus` is on.
    pub pause: bool,
}

/// The screens after an arrival. `clear_all` is what vanilla does (the downloading screen replaces, the first position packet closes, every screen);
/// an instant trip passes false except for the death screen, so a chat or an inventory opened during the wait stays, typed text included.
pub fn arrival(clear_all: bool, stack_len: usize, focused: bool, pause_on_lost_focus: bool) -> Arrival {
    let left = if clear_all { 0 } else { stack_len };
    Arrival { clear: clear_all, grab: left == 0 && focused, pause: left == 0 && !focused && pause_on_lost_focus }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// DS3: an unfocused window is not grabbed (the pause menu stays or opens), and a screen opened during an instant trip survives it.
    #[test]
    fn an_arrival_grabs_only_an_active_window_and_keeps_the_screens_of_an_instant_trip() {
        // an instant trip in the open, focused: nothing to close, grab
        assert_eq!(arrival(false, 0, true, true), Arrival { clear: false, grab: true, pause: false });
        // unfocused with the pause option: no grab, the game menu opens
        assert_eq!(arrival(false, 0, false, true), Arrival { clear: false, grab: false, pause: true });
        assert_eq!(arrival(false, 0, false, false), Arrival { clear: false, grab: false, pause: false });
        // the pause menu (or a chat, an inventory) that is open stays, and nothing grabs under it
        assert_eq!(arrival(false, 1, false, true), Arrival { clear: false, grab: false, pause: false });
        assert_eq!(arrival(false, 1, true, true), Arrival { clear: false, grab: false, pause: false });
        // vanilla / the death screen: everything closes, then as in the open
        assert_eq!(arrival(true, 2, true, true), Arrival { clear: true, grab: true, pause: false });
        assert_eq!(arrival(true, 2, false, true), Arrival { clear: true, grab: false, pause: true });
    }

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
