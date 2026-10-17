//! The uncapped frame rate for perf testing (**not vanilla**, off by default). `--uncapped-fps` or `MC_UNCAPPED_FPS=1`
//! turns vsync off (`SwapInterval::DontWait`, whatever the `enableVsync` option says) and skips the vanilla
//! `Display.sync` (the `fpsLimit` target, and the title screen's 35), so a frame starts as soon as the last one ends.
//!
//! What it changes: only the pacing of frames. The game tick is untouched (the timer is clock-driven), frame contents
//! are unchanged, and the options file keeps its `enableVsync` / `fpsLimit` values (they return when the switch is off).
//! The background cap (`MC_BG_FPS`) still applies while the window is unfocused: an explicit cap wins over this switch.

/// Whether the uncapped mode is on: the command line flag (`--uncapped-fps`) or the environment (`MC_UNCAPPED_FPS=1`).
/// The flag wins over the environment; any other environment value (`0`, empty, garbage) leaves it off.
pub fn parse(flag: bool, env: Option<&str>) -> bool {
    flag || env.is_some_and(|v| v.trim() == "1")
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
    fn the_flag_turns_it_on() {
        assert!(parse(true, None));
        // the flag wins over an environment that says off (the launcher always sets the variable)
        assert!(parse(true, Some("0")));
    }

    #[test]
    fn the_environment_turns_it_on() {
        assert!(parse(false, Some("1")));
        assert!(parse(false, Some(" 1 ")));
    }
}
