//! The line above the hotbar and the port's diagnostics (Q23).
//!
//! The line holds vanilla's own messages only (the death message, the mount hint, the screenshot's answer): `Game::say`. The port's
//! diagnostics - "Not ported: ..." where a vanilla path is not ported yet, a panic caught on a path, the container screen a server
//! opened that this client cannot show - used to go there in red as well; now they go to stderr alone (`Game::report`), never to the
//! line or the chat list.

/// How long a line stays on screen, in ticks (`GuiIngame.setOverlayMessage`'s 160 of the port's message line).
pub const SHOW_TICKS: i32 = 160;

/// The message line: one line at a time, each for `SHOW_TICKS` ticks.
#[derive(Default)]
pub struct MessageLine {
    line: Option<(String, i32)>,
}

impl MessageLine {
    /// Shows a vanilla message in place of the one before it.
    pub fn show(&mut self, text: String) {
        self.line = Some((text, SHOW_TICKS));
    }

    /// One tick: the line's time runs down and the line goes when it reaches 0.
    pub fn tick(&mut self) {
        if let Some((_, t)) = self.line.as_mut() {
            *t -= 1;
        }
        if self.line.as_ref().is_some_and(|m| m.1 <= 0) {
            self.line = None;
        }
    }

    /// The text on the line now, if any.
    pub fn text(&self) -> Option<&str> {
        self.line.as_ref().map(|(t, _)| t.as_str())
    }
}

/// The stderr line of a port diagnostic (`[client] ...`, as the client's other lines).
pub fn diagnostic_line(text: &str) -> String {
    format!("[client] {text}")
}

/// Writes a port diagnostic to stderr: nothing on screen, nothing in the chat.
pub fn diagnostic(text: &str) {
    eprintln!("{}", diagnostic_line(text));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vanilla_line_shows_for_160_ticks_and_is_replaced_by_the_next() {
        let mut m = MessageLine::default();
        assert_eq!(m.text(), None);
        m.show("Poked by a creeper".into());
        // (the literal 160: the test must not follow the constant it checks)
        for _ in 0..159 {
            m.tick();
        }
        assert_eq!(m.text(), Some("Poked by a creeper"), "still there on the 159th tick");
        m.tick();
        assert_eq!(m.text(), None, "gone at 160");
        assert_eq!(SHOW_TICKS, 160);
        m.show("first".into());
        m.show("second".into());
        assert_eq!(m.text(), Some("second"));
    }

    /// Q23: a port diagnostic is written as a stderr line with the client's prefix (`Game::report`; the call sites are the only way in).
    #[test]
    fn a_port_diagnostic_is_a_stderr_line() {
        assert_eq!(diagnostic_line("Not ported: the container screen 3 (Chest) of a server"), "[client] Not ported: the container screen 3 (Chest) of a server");
    }
}
