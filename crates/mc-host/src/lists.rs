//! The player lists of a server folder: operators, white list, banned players, banned addresses.
//!
//! While the server runs it owns the files (it rewrites them when a command changes a list), so the editor then sends the
//! vanilla commands (`op`, `whitelist add`, `ban` ...) and re-reads the file afterwards. While it is stopped the files are edited
//! directly; a ban needs the server's own entry format (date, source, expiry, reason), so bans are only added through the command.

use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ListKind {
    Ops,
    Whitelist,
    BannedPlayers,
    BannedIps,
}

impl ListKind {
    pub const ALL: [ListKind; 4] = [ListKind::Ops, ListKind::Whitelist, ListKind::BannedPlayers, ListKind::BannedIps];

    pub fn file(self) -> &'static str {
        match self {
            ListKind::Ops => "ops.txt",
            ListKind::Whitelist => "white-list.txt",
            ListKind::BannedPlayers => "banned-players.txt",
            ListKind::BannedIps => "banned-ips.txt",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            ListKind::Ops => "Operators",
            ListKind::Whitelist => "White list",
            ListKind::BannedPlayers => "Banned players",
            ListKind::BannedIps => "Banned IP addresses",
        }
    }

    pub fn is_ban(self) -> bool {
        matches!(self, ListKind::BannedPlayers | ListKind::BannedIps)
    }

    /// The console command that adds `name`.
    pub fn add_command(self, name: &str) -> String {
        match self {
            ListKind::Ops => format!("op {name}"),
            ListKind::Whitelist => format!("whitelist add {name}"),
            ListKind::BannedPlayers => format!("ban {name}"),
            ListKind::BannedIps => format!("ban-ip {name}"),
        }
    }

    /// The console command that removes the entry `name`.
    pub fn remove_command(self, name: &str) -> String {
        match self {
            ListKind::Ops => format!("deop {name}"),
            ListKind::Whitelist => format!("whitelist remove {name}"),
            ListKind::BannedPlayers => format!("pardon {name}"),
            ListKind::BannedIps => format!("pardon-ip {name}"),
        }
    }
}

/// One entry of a list file: the whole line, and the name (a ban line is `name|date|source|expiry|reason`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub line: String,
    pub name: String,
}

/// The entries of a list file (comments and empty lines left out). A missing file is an empty list.
pub fn read(path: &Path) -> Vec<Entry> {
    let Ok(bytes) = std::fs::read(path) else { return Vec::new() };
    String::from_utf8_lossy(&bytes)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| Entry { line: l.to_string(), name: l.split('|').next().unwrap_or(l).trim().to_string() })
        .collect()
}

/// Removes the entry named `name` from a file (every other line, comments too, stays). True when something was removed.
pub fn remove_from_file(path: &Path, name: &str) -> std::io::Result<bool> {
    let text = String::from_utf8_lossy(&std::fs::read(path)?).to_string();
    let mut removed = false;
    let kept: Vec<&str> = text
        .lines()
        .filter(|l| {
            let t = l.trim();
            let hit = !t.is_empty() && !t.starts_with('#') && t.split('|').next().unwrap_or(t).trim().eq_ignore_ascii_case(name);
            removed |= hit;
            !hit
        })
        .collect();
    if removed {
        let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let mut out = kept.join(nl);
        out.push_str(nl);
        std::fs::write(path, out)?;
    }
    Ok(removed)
}

/// Adds a name to an operators / white list file (one name per line, as the server writes them: lower case).
pub fn add_to_file(path: &Path, name: &str) -> std::io::Result<bool> {
    let name = name.trim().to_lowercase();
    if name.is_empty() || read(path).iter().any(|e| e.name.eq_ignore_ascii_case(&name)) {
        return Ok(false);
    }
    let mut text = std::fs::read_to_string(path).unwrap_or_default();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&name);
    text.push('\n');
    std::fs::write(path, text)?;
    Ok(true)
}

/// A player or address name the commands can take: no spaces or control characters.
pub fn valid_entry(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| !c.is_whitespace() && !c.is_control() && c != '|')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_are_read_and_edited_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let ops = dir.path().join("ops.txt");
        assert!(read(&ops).is_empty());
        assert!(add_to_file(&ops, "Alice").unwrap());
        assert!(!add_to_file(&ops, "alice").unwrap(), "no duplicates");
        assert!(add_to_file(&ops, "Bob").unwrap());
        assert_eq!(read(&ops).iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["alice", "bob"]);
        assert!(remove_from_file(&ops, "ALICE").unwrap());
        assert!(!remove_from_file(&ops, "alice").unwrap());
        assert_eq!(std::fs::read_to_string(&ops).unwrap(), "bob\n");

        let bans = dir.path().join("banned-players.txt");
        std::fs::write(&bans, "# Updated x\n# victim name | ban date\n\nGriefer|Oct 1, 2026|(Unknown)|Forever|Banned by an operator.\nother|d|s|Forever|r\n").unwrap();
        let e = read(&bans);
        assert_eq!(e.len(), 2);
        assert_eq!(e[0].name, "Griefer");
        assert!(remove_from_file(&bans, "griefer").unwrap());
        let left = std::fs::read_to_string(&bans).unwrap();
        assert!(left.starts_with("# Updated x\n# victim name | ban date\n\nother|"), "{left:?}");
        assert_eq!(ListKind::BannedPlayers.remove_command("x"), "pardon x");
        assert_eq!(ListKind::Whitelist.add_command("x"), "whitelist add x");
        assert!(valid_entry("Steve_1") && !valid_entry("a b") && !valid_entry(""));
    }
}
