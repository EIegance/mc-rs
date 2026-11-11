//! The extension `announce-achievements` (EXT-ACH; not vanilla, off by default): when a player earns an achievement for the first time,
//! every player gets a chat line `<player> has just earned the achievement [<name>]` (modern Minecraft's wording; the name in green).
//!
//! Vanilla 1.6.4 has no such line: `ServerPlayerEntity.incrementStat` only sends the `StatPacket`, and the client keeps the record
//! (`PlayerStats`, `hasAchievement`) and shows the toast. The server has no record, so this extension keeps one per player: the ids
//! of the achievements the player has earned on this server, in `<players>/<name>.achievements` (one id per line, written when one is
//! added). A repeat earn is not announced. Off (the default) nothing here runs: no record, no file, no chat line.
//!
//! The line is text siblings, not a translation: the 1.6.4 lang has no key for the wording, so the names come from `achievement.<name>`
//! (in the lang file of 1.6.4) and the rest is literal text. The 1.6.4 reader (`crates/client/src/net_client/text.rs`) reads `text` as an
//! array of strings and objects, and an object's `color` applies to its children; it does not read hover events, so there is no hover.
//! The line is sent as a system message (like the death messages): a player who hides all chat but commands still sees it.
//! openInventory is not announced: it is a local statistic (`Achievement.local`), never sent to the server.

use crate::chat::gson_escape;
use crate::Net;
use mc_core::stats::{achievement_of, is_achievement};
use mc_core::world::World;
use mc_net::packets_gen::ChatMessage;
use mc_net::JString;
use std::collections::BTreeSet;
use std::path::Path;

/// The chat line of an achievement earned by `player` (`display` is the player's display name). `key` is the achievement's
/// translation key (`achievement.<name>`); the name is shown in green inside brackets.
pub fn announcement_json(display: &str, key: &str) -> String {
    format!(
        "{{\"text\":[\"{} has just earned the achievement \",{{\"color\":\"green\",\"text\":[\"[\",{{\"translate\":\"{}\"}},\"]\"]}}]}}",
        gson_escape(display),
        gson_escape(key)
    )
}

/// The record file of a player: `<players>/<name>.achievements`.
fn record_path(player_dir: &Path, name: &str) -> std::path::PathBuf {
    let name = if crate::path_safe(name) { name.to_string() } else { name.replace(|c: char| matches!(c, '/' | '\\' | ':') || c.is_control(), "_") };
    player_dir.join(format!("{name}.achievements"))
}

/// The ids in a record file; a line that is not a number is skipped.
fn read_record(path: &Path) -> BTreeSet<i32> {
    match std::fs::read_to_string(path) {
        Ok(text) => text.lines().filter_map(|l| l.trim().parse::<i32>().ok()).collect(),
        Err(_) => BTreeSet::new(),
    }
}

/// Writes the record through `.tmp` (as the player files are written).
fn write_record(path: &Path, ids: &BTreeSet<i32>) {
    let mut text = String::new();
    for id in ids {
        text.push_str(&format!("{id}\n"));
    }
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = path.with_extension("achievements.tmp");
    if std::fs::write(&tmp, text).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

impl Net {
    /// Called for each achievement statistic sent to the player at `idx` (the `StatPacket` is already sent). The first time a player
    /// earns an achievement on this server, every player gets its chat line; a repeat, or any other statistic, does nothing.
    pub(crate) fn announce_achievement(&mut self, world: &World, idx: usize, stat: i32) {
        if !self.announce_achievements || !is_achievement(stat) {
            return;
        }
        let name = self.players[idx].name.clone();
        if !self.achievement_records.contains_key(&name) {
            let ids = self.player_dir.as_ref().map(|d| read_record(&record_path(d, &name))).unwrap_or_default();
            self.achievement_records.insert(name.clone(), ids);
        }
        let ids = self.achievement_records.get_mut(&name).expect("the record was just loaded");
        if !ids.insert(stat) {
            return;
        }
        let snapshot = ids.clone();
        if let Some(dir) = self.player_dir.clone() {
            write_record(&record_path(&dir, &name), &snapshot);
        }
        let a = achievement_of(stat).expect("an achievement statistic");
        let json = announcement_json(&world.player_display_name(&name), &a.key());
        let tick = self.ticks;
        self.broadcast_chat(tick, &ChatMessage { message: JString::from(json.as_str()), system: true });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_is_text_siblings_with_the_green_bracketed_name() {
        assert_eq!(
            announcement_json("Steve", "achievement.mineWood"),
            r#"{"text":["Steve has just earned the achievement ",{"color":"green","text":["[",{"translate":"achievement.mineWood"},"]"]}]}"#
        );
    }

    #[test]
    fn the_record_round_trips_and_a_junk_line_is_skipped() {
        let dir = std::env::temp_dir().join(format!("ach-record-{}", std::process::id()));
        let path = record_path(&dir, "alice");
        let ids: BTreeSet<i32> = [5242881, 5242906].into_iter().collect();
        write_record(&path, &ids);
        assert_eq!(read_record(&path), ids);
        std::fs::write(&path, "5242881\nnot a number\n\n").unwrap();
        assert_eq!(read_record(&path), [5242881].into_iter().collect());
        assert!(read_record(&dir.join("nobody.achievements")).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
