//! The Ctrl sprint (**not vanilla**, off by default). `--ctrl-sprint` or `MC_CTRL_SPRINT=1` turns it on: holding Left Ctrl while
//! moving forward starts the sprint, as later Minecraft versions do. Vanilla 1.6.4 sprints by the double tap of forward only,
//! and that stays on too.
//!
//! The sprint start is the body's own (`WalkClient::tick`, the same `setSprinting(true)` as the double tap, with the same
//! conditions) and it goes out as packet 19 action 4 with the movement, so the server sees nothing new. The launcher's
//! checkbox sets the variable and the flag.

use std::sync::atomic::{AtomicBool, Ordering};

/// LWJGL 2's `Keyboard.KEY_LCONTROL`.
pub const LCONTROL: i32 = 29;

static ON: AtomicBool = AtomicBool::new(false);

/// Whether the switch is on: the command line flag (`--ctrl-sprint`) or the environment (`MC_CTRL_SPRINT=1`).
/// The flag wins over the environment; any other environment value (`0`, empty, garbage) leaves it off.
pub fn parse(flag: bool, env: Option<&str>) -> bool {
    flag || env.is_some_and(|v| v.trim() == "1")
}

/// Sets the switch for the whole run (read by the game's tick).
pub fn set(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

/// Whether the switch is on.
pub fn enabled() -> bool {
    ON.load(Ordering::Relaxed)
}

/// The sprint key this tick: the switch is on and Left Ctrl is held. The walk body does the rest (its conditions, the start).
pub fn sprint_key(on: bool, ctrl_held: bool) -> bool {
    on && ctrl_held
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_unless_asked_for() {
        assert!(!parse(false, None));
        assert!(!parse(false, Some("0")));
        assert!(!parse(false, Some("")));
        assert!(!parse(false, Some("yes")));
    }

    #[test]
    fn the_flag_and_the_environment_turn_it_on() {
        assert!(parse(true, None));
        assert!(parse(true, Some("0")), "the flag wins over an environment that says off");
        assert!(parse(false, Some("1")));
        assert!(parse(false, Some(" 1 ")));
    }

    /// Left Ctrl is the sprint key only while the switch is on; the other keys never are.
    #[test]
    fn ctrl_sprints_only_when_the_switch_is_on() {
        assert!(sprint_key(true, true));
        assert!(!sprint_key(true, false));
        assert!(!sprint_key(false, true), "vanilla: Ctrl does nothing");
        assert!(!sprint_key(false, false));
        assert_eq!(LCONTROL, 29);
    }
}
