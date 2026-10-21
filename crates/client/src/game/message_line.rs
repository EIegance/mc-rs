//! The port's diagnostics (Q23).
//!
//! "Not ported: ..." where a vanilla path is not ported yet, a panic caught on a path, the container screen a server opened that
//! this client cannot show: these go to stderr alone (`Game::report`), never to the chat nor to the overlay above the hotbar. The
//! red line above the hotbar that once carried them, and the vanilla messages it also carried (the death message and the
//! screenshot's answer, which vanilla sends to the chat; the mount hint, which is the overlay message), are gone (P7-4).

/// The stderr line of a port diagnostic (`[client] ...`, as the client's other lines).
pub fn diagnostic_line(text: &str) -> String {
    format!("[client] {text}")
}

/// Writes a port diagnostic to stderr: nothing on screen, nothing in the chat.
pub fn diagnostic(text: &str) {
    eprintln!("{}", diagnostic_line(text));
    crate::flight::event("warn", format_args!("{text}"));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Q23: a port diagnostic is written as a stderr line with the client's prefix (`Game::report`; the call sites are the only way in).
    #[test]
    fn a_port_diagnostic_is_a_stderr_line() {
        assert_eq!(diagnostic_line("Not ported: the container screen 3 (Chest) of a server"), "[client] Not ported: the container screen 3 (Chest) of a server");
    }
}
