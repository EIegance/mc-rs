//! SAVE-FIX F4: save failures reach people. `mc_core::save_health` knows what could not be written (a full disk, a read-only folder, a lost
//! session lock); a dedicated server tells its operators in chat once a minute while something is failing (the log has the lines already).

use mc_core::save_health::Health;

/// How often (server ticks) the operators are told: once a minute.
pub const NOTICE_EVERY_TICKS: i32 = 1200;

/// The chat line for a failure. `what` is usually a path: only its last two parts are shown.
pub fn trouble_text(h: &Health) -> String {
    let parts: Vec<&str> = h.what.rsplit(['/', '\\']).take(2).collect();
    let short = if parts.len() == 2 { format!("{}/{}", parts[1], parts[0]) } else { h.what.clone() };
    format!("Warning: the world could not be saved ({short}: {}). Changes since the last good save may be lost.", h.err)
}

impl crate::Net {
    /// Tells every operator (and the console log) that a save is failing, if one is. Called once a minute by the dedicated server's host.
    pub fn tell_ops_save_trouble(&mut self) {
        let Some(h) = mc_core::save_health::snapshot() else { return };
        let text = trouble_text(&h);
        let names: Vec<(usize, String)> = self.players.iter().enumerate().map(|(i, p)| (i, p.name.clone())).collect();
        let tx = crate::commands::text::Tx::lit(text.clone()).red();
        for (i, name) in names {
            if self.is_op(&name) {
                self.player_message(i, &tx);
            }
        }
        crate::slog!("{text}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_names_the_file_and_the_reason() {
        let h = Health { what: "W:\\worlds\\My World\\region\\r.0.0.mca".into(), err: "No space left on device".into(), since: std::time::SystemTime::now() };
        let t = trouble_text(&h);
        assert!(t.contains("region/r.0.0.mca") && t.contains("No space left on device"), "{t}");
        let h = Health { what: "saving the maps".into(), err: "boom".into(), since: std::time::SystemTime::now() };
        assert!(trouble_text(&h).contains("saving the maps"));
    }
}
