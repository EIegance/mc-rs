//! SAVE-FIX F4: save failures reach the player. `mc_core::save_health` knows what could not be written (a full disk, a read-only folder, a second game
//! that took the world); while a single-player world is open the game shows a red chat line when it starts failing and again once a minute, and
//! Save and Quit that ends with a failing save says so on a screen instead of going to the title as if all was well.

use mc_core::save_health::{self, Health};
use std::time::{Duration, Instant};

/// How often the chat line repeats while something keeps failing.
pub const REPEAT: Duration = Duration::from_secs(60);

/// The text of a failure, for the chat line and the screen: the last two parts of a path and the reason.
pub fn text(h: &Health) -> String {
    let parts: Vec<&str> = h.what.rsplit(['/', '\\']).take(2).collect();
    let short = if parts.len() == 2 { format!("{}/{}", parts[1], parts[0]) } else { h.what.clone() };
    format!("The world could not be saved ({short}: {}). Changes since the last good save may be lost.", h.err)
}

/// Decides when the chat line is shown.
#[derive(Default)]
pub struct SaveWarning {
    last: Option<Instant>,
}

impl SaveWarning {
    /// The line to show now, if a save is failing and the last line is older than [`REPEAT`] (or there was none). A world that saves again resets
    /// it, so the next failure is shown at once.
    pub fn poll(&mut self, now: Instant) -> Option<String> {
        self.poll_with(now, save_health::snapshot())
    }

    /// [`SaveWarning::poll`] with the health given (tests).
    pub fn poll_with(&mut self, now: Instant, health: Option<Health>) -> Option<String> {
        let Some(h) = health else {
            self.last = None;
            return None;
        };
        if self.last.is_some_and(|l| now.saturating_duration_since(l) < REPEAT) {
            return None;
        }
        self.last = Some(now);
        Some(text(&h))
    }
}

/// What Save and Quit tells the player when the final save left something failing: `None` when all was written.
pub fn quit_message() -> Option<String> {
    save_health::snapshot().map(|h| text(&h))
}

/// [`quit_message`] for the quit itself: the world is closed, so its failures are forgotten after they are reported (the next world starts clean).
pub fn take_quit_message() -> Option<String> {
    let m = quit_message();
    save_health::clear();
    m
}

/// The chat line due now (the game's frame loop asks every frame; the clock and the state are this module's).
pub fn next_chat_line() -> Option<String> {
    thread_local! {
        static STATE: std::cell::RefCell<SaveWarning> = std::cell::RefCell::new(SaveWarning::default());
    }
    STATE.with(|s| s.borrow_mut().poll(Instant::now()))
}

/// A message cut into lines of at most `width` characters (the message screen draws one line per entry), at spaces.
pub fn wrap(message: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    for word in message.split_whitespace() {
        if !cur.is_empty() && cur.chars().count() + 1 + word.chars().count() > width {
            lines.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(word);
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::SystemTime;

    fn health(err: &str) -> Health {
        Health { what: "W:\\saves\\World\\region\\r.0.0.mca".into(), err: err.into(), since: SystemTime::now() }
    }

    #[test]
    fn a_failing_save_gives_one_chat_line_a_minute() {
        let mut w = SaveWarning::default();
        let t0 = Instant::now();
        assert_eq!(w.poll_with(t0, None), None, "healthy: nothing");
        let first = w.poll_with(t0, Some(health("No space left on device"))).expect("shown at once");
        assert!(first.contains("region/r.0.0.mca") && first.contains("No space left"), "{first}");
        assert_eq!(w.poll_with(t0 + Duration::from_secs(30), Some(health("x"))), None, "not twice within a minute");
        assert!(w.poll_with(t0 + Duration::from_secs(61), Some(health("x"))).is_some(), "again after a minute");
        // saving works again, then fails again: shown at once
        assert_eq!(w.poll_with(t0 + Duration::from_secs(70), None), None);
        assert!(w.poll_with(t0 + Duration::from_secs(71), Some(health("y"))).is_some());
    }

    #[test]
    fn save_and_quit_reports_an_open_failure_once_and_forgets_it() {
        save_health::failed("sw-test-file", "disk full");
        let m = take_quit_message().expect("something is failing");
        assert!(m.contains("could not be saved") && m.contains("disk full"));
        assert_eq!(take_quit_message(), None, "reported once; the next world starts clean");
    }

    #[test]
    fn a_long_message_is_wrapped_at_spaces() {
        let lines = wrap("The world could not be saved (region/r.0.0.mca: No space left on device). Changes since the last good save may be lost.", 40);
        assert!(lines.len() >= 3 && lines.iter().all(|l| l.chars().count() <= 40), "{lines:?}");
        assert_eq!(lines.join(" "), "The world could not be saved (region/r.0.0.mca: No space left on device). Changes since the last good save may be lost.");
    }
}
