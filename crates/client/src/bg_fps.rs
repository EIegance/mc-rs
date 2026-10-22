//! The background frame cap (a Dynamic FPS equivalent; **not vanilla**, off by default; PERF.md section 10.4,
//! SANDBOX.md). `MC_BG_FPS=N` (or `--bg-fps N`, N in 1..=60; 0 or unset: off) caps the frame rate at N while the window
//! is unfocused, and renders no frames at all while it is minimized. The game tick is untouched: the timer still runs
//! 20 ticks a second (vanilla `Timer`, at most 10 a frame), so a hidden client keeps ticking, sending and receiving.
//!
//! What it changes: how often a frame is drawn, nothing inside a frame. A frame that is drawn draws exactly what it
//! would have drawn (same state, same partial tick for its wall time). The screenshot oracle (`--screenshot`,
//! `--scene`) never uses it, so those runs render exactly as before, whatever the environment says. A scripted run's
//! `shot:` step always draws its frame.
//!
//! Idea from Dynamic FPS (juliand665/Dynamic-FPS, MIT): it slows the render loop for unfocused / hidden windows while
//! the game keeps running. No code is taken from it.

use std::time::{Duration, Instant};

/// What the next frame should do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pace {
    /// Vanilla: draw, then `Display.sync` as the options say.
    Full,
    /// Draw, then wait so that frames start at most `fps` times a second.
    Cap(u32),
    /// Do not draw: run the ticks that are due, then sleep until the next one.
    Hidden,
}

#[derive(Debug, Default)]
pub struct BgFps {
    /// N from `MC_BG_FPS` / `--bg-fps`, or none (off).
    cap: Option<u32>,
    /// When the last hidden wake-up happened (the hidden loop wakes at the tick rate).
    last_hidden: Option<Instant>,
    /// A screenshot or scene run: always renders every frame, whatever the options say.
    pinned: bool,
}

/// Parses `MC_BG_FPS` / `--bg-fps`: 0, empty or garbage turn it off; other values are clamped to 1..=60.
pub fn parse_cap(s: Option<&str>) -> Option<u32> {
    let n: u32 = s?.trim().parse().ok()?;
    (n > 0).then_some(n.min(60))
}

impl BgFps {
    /// From the command line (`--bg-fps`, first) or the environment (`MC_BG_FPS`). `oracle`: a screenshot or scene
    /// run, which always renders every frame. (The game's start resolves them in `ext_options`; this is the tests'.)
    #[cfg(test)]
    pub fn new(arg: Option<&str>, env: Option<&str>, oracle: bool) -> Self {
        Self::from_cap(parse_cap(arg).or_else(|| if arg.is_some() { None } else { parse_cap(env) }), oracle)
    }

    /// From the cap the options resolved (`ext_options`; 0 is off). `oracle`: a screenshot or scene run, which always renders every frame.
    pub fn from_cap(cap: Option<u32>, oracle: bool) -> Self {
        let cap = if oracle { None } else { cap.filter(|n| *n > 0).map(|n| n.min(60)) };
        if let Some(n) = cap {
            eprintln!("[client] background frame cap: {n} fps unfocused, no frames minimized (not vanilla; MC_BG_FPS)");
        }
        Self { cap, last_hidden: None, pinned: oracle }
    }

    /// EXT-UI: the cap as the in-game Extensions screen set it (0 / none: off). A screenshot or scene run keeps rendering every frame.
    pub fn set_cap(&mut self, cap: Option<u32>) {
        if !self.pinned {
            self.cap = cap.filter(|n| *n > 0).map(|n| n.min(60));
            self.last_hidden = None;
        }
    }

    pub fn enabled(&self) -> bool {
        self.cap.is_some()
    }

    /// The pace for a window that is `focused` and `minimized` (as the window reports them now).
    pub fn pace(&self, focused: bool, minimized: bool) -> Pace {
        match self.cap {
            None => Pace::Full,
            Some(_) if minimized => Pace::Hidden,
            Some(_) if focused => Pace::Full,
            Some(n) => Pace::Cap(n),
        }
    }

    /// The frame rate to sync to: the vanilla target (`None`: unlimited), lowered to the cap when capped.
    pub fn target_fps(pace: Pace, vanilla: Option<u32>) -> Option<u32> {
        match (pace, vanilla) {
            (Pace::Cap(n), Some(v)) => Some(v.min(n)),
            (Pace::Cap(n), None) => Some(n),
            (_, v) => v,
        }
    }

    /// Hidden: sleeps until a tick's time (50 ms) has passed since the last hidden wake-up, so the loop runs the
    /// timer at about the tick rate without drawing.
    pub fn wait_hidden(&mut self) {
        let tick = Duration::from_millis(50);
        let now = Instant::now();
        let next = match self.last_hidden {
            Some(last) if last + tick > now => last + tick,
            _ => now,
        };
        if next > now {
            std::thread::sleep(next - now);
        }
        self.last_hidden = Some(next);
    }

    /// A drawn frame ends the hidden spell.
    pub fn drew(&mut self) {
        self.last_hidden = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_unless_set() {
        assert_eq!(parse_cap(None), None);
        assert_eq!(parse_cap(Some("0")), None);
        assert_eq!(parse_cap(Some("x")), None);
        assert_eq!(parse_cap(Some(" 15 ")), Some(15));
        assert_eq!(parse_cap(Some("500")), Some(60));
        let off = BgFps::new(None, None, false);
        assert!(!off.enabled());
        assert_eq!(off.pace(false, true), Pace::Full);
    }

    #[test]
    fn the_oracle_always_renders() {
        let b = BgFps::new(Some("15"), Some("15"), true);
        assert!(!b.enabled());
        assert_eq!(b.pace(false, false), Pace::Full);
        assert_eq!(b.pace(false, true), Pace::Full);
    }

    #[test]
    fn the_argument_wins_over_the_environment() {
        assert_eq!(BgFps::new(Some("20"), Some("15"), false).cap, Some(20));
        assert_eq!(BgFps::new(Some("0"), Some("15"), false).cap, None);
        assert_eq!(BgFps::new(None, Some("15"), false).cap, Some(15));
    }

    #[test]
    fn the_cap_can_be_set_while_the_game_runs_except_in_an_oracle_run() {
        let mut b = BgFps::new(None, None, false);
        b.set_cap(Some(20));
        assert_eq!(b.pace(false, false), Pace::Cap(20));
        b.set_cap(Some(500));
        assert_eq!(b.pace(false, false), Pace::Cap(60));
        b.set_cap(Some(0));
        assert!(!b.enabled());
        let mut o = BgFps::new(None, None, true);
        o.set_cap(Some(20));
        assert!(!o.enabled());
    }

    #[test]
    fn paces() {
        let b = BgFps::new(None, Some("15"), false);
        assert_eq!(b.pace(true, false), Pace::Full);
        assert_eq!(b.pace(false, false), Pace::Cap(15));
        assert_eq!(b.pace(true, true), Pace::Hidden);
        assert_eq!(b.pace(false, true), Pace::Hidden);
        assert_eq!(BgFps::target_fps(Pace::Cap(15), None), Some(15));
        assert_eq!(BgFps::target_fps(Pace::Cap(15), Some(35)), Some(15));
        assert_eq!(BgFps::target_fps(Pace::Cap(60), Some(35)), Some(35));
        assert_eq!(BgFps::target_fps(Pace::Full, None), None);
        assert_eq!(BgFps::target_fps(Pace::Full, Some(120)), Some(120));
    }
}
