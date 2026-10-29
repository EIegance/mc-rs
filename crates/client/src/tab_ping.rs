//! TAB-PING (**not vanilla**, Rust-only; the row `tab_ping_number`, on by default, Quality of Life, live): the player list shows each
//! player's ping in ms beside the connection bars. Vanilla draws the bars only; off (`settings_store::tab_ping_number`) draws the bars only too.

/// The text drawn for a player's ping (the server's value in the player list packet): grey, in ms. None for a ping below 0: the
/// bars show the cross for it, and there is no number to show.
pub fn label(ping: i32) -> Option<String> {
    if ping < 0 {
        None
    } else {
        Some(format!("\u{a7}7{ping}ms"))
    }
}

#[cfg(test)]
mod tests {
    use super::label;

    #[test]
    fn the_ping_is_a_grey_number_of_ms() {
        assert_eq!(label(0).as_deref(), Some("\u{a7}70ms"));
        assert_eq!(label(149).as_deref(), Some("\u{a7}7149ms"));
        assert_eq!(label(1000).as_deref(), Some("\u{a7}71000ms"));
    }

    #[test]
    fn no_number_without_a_ping() {
        assert_eq!(label(-1), None, "the bars show the cross for a ping below 0");
    }
}
