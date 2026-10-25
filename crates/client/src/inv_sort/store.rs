//! The client's half of `rust-sorting.txt` (EXT-SORT-6; design 13): reading and writing the file that `mc_core::inv_sort::store` parses, and the
//! scope (the world or server the game is in) that decides which layout of a player applies.
//!
//! The text format, the players and their layouts are `mc_core::inv_sort::SortingFile`'s; this file only does the IO. A write is atomic (a
//! temporary file in the same folder, then a rename), and a file written by a newer format is never written back.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use mc_core::inv_sort::store::Problem;
use mc_core::inv_sort::SortingFile;

/// The file in the game folder.
pub const FILE_NAME: &str = "rust-sorting.txt";

/// `<game dir>/rust-sorting.txt`.
pub fn path(game_dir: &Path) -> PathBuf {
    game_dir.join(FILE_NAME)
}

/// What a read found.
#[derive(Clone, Debug)]
pub struct Loaded {
    pub file: SortingFile,
    /// Lines the format could not read (kept in the file as comments).
    pub problems: Vec<Problem>,
    /// The file is from a newer format: it is read as far as it goes and must not be written.
    pub newer: bool,
}

/// Reads `path`. A missing or unreadable file is an empty one (the first Done creates it).
pub fn load(path: &Path) -> Loaded {
    match std::fs::read_to_string(path) {
        Ok(text) => {
            let p = SortingFile::parse(&text);
            Loaded { file: p.file, problems: p.problems, newer: p.newer }
        }
        Err(e) => {
            if e.kind() != io::ErrorKind::NotFound {
                eprintln!("[client] sorting: cannot read {}: {e}", path.display());
            }
            Loaded { file: SortingFile::default(), problems: Vec::new(), newer: false }
        }
    }
}

/// Writes `file` to `path` atomically.
pub fn save(path: &Path, file: &SortingFile) -> io::Result<()> {
    if !file.can_write() {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "rust-sorting.txt is from a newer version of the game"));
    }
    let tmp = path.with_extension("txt.tmp");
    std::fs::write(&tmp, file.to_text())?;
    match std::fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// Writes one player's entry into the file as it is on disk now (other players, unknown lines and later formats stay as they are): the editor's
/// Done. `entry` replaces the player's own.
pub fn save_player(path: &Path, entry: &mc_core::inv_sort::store::PlayerEntry) -> io::Result<()> {
    let mut now = load(path);
    if now.newer {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "rust-sorting.txt is from a newer version of the game"));
    }
    match now.file.players.iter_mut().find(|p| p.name == entry.name) {
        Some(p) => *p = entry.clone(),
        None => now.file.players.push(entry.clone()),
    }
    save(path, &now.file)
}

/// The slots the Deposit bind never empties (`kept[i]`: 0..9 the hotbar, 9..36 the main inventory): the slots of the layout that applies to `player`
/// here that are marked Kept, and the Locked ones (no sorting action moves a Locked slot). Read from the file at the key press; no layout, or no
/// file, keeps nothing.
pub fn kept_slots(game_dir: &Path, player: &str) -> Vec<bool> {
    match active_layout(game_dir, player) {
        Some(l) => l.slots.iter().map(|s| s.kept || s.state == mc_core::inv_sort::SlotState::Locked).collect(),
        None => vec![false; mc_core::inv_sort::rules::SLOTS],
    }
}

/// The layout of `player` that applies in the world or server the game is in (`PlayerEntry::active`, design 5.4): `None` when the file does not name
/// the player (nothing was ever edited) or cannot be read. Read at each press of the sort key: the file is small and the editor may have just written it.
pub fn active_layout(game_dir: &Path, player: &str) -> Option<mc_core::inv_sort::Layout> {
    let loaded = load(&path(game_dir));
    let entry = loaded.file.player(player)?;
    Some(entry.active(scope().as_deref().unwrap_or("")).1)
}

static SCOPE: Mutex<Option<String>> = Mutex::new(None);

/// The game entered a world or a server (`world_scope` / `server_scope` of `mc_core::stats_store`); `None`: it left.
pub fn set_scope(scope: Option<&str>) {
    *SCOPE.lock().unwrap_or_else(|e| e.into_inner()) = scope.map(str::to_string);
}

/// The scope of the world or server the game is in now, `None` in the menus.
pub fn scope() -> Option<String> {
    SCOPE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_core::inv_sort::{preset, Layout};

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mc-sort-store-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_missing_file_is_an_empty_one_and_a_written_one_reads_back() {
        let d = dir("roundtrip");
        let p = path(&d);
        let l = load(&p);
        assert!(l.file.players.is_empty() && l.problems.is_empty() && !l.newer);
        let mut f = SortingFile::default();
        f.player_mut("Steve").set_layout("Miner", preset("Miner").unwrap());
        f.player_mut("Steve").select("world-New_World", "Miner");
        save(&p, &f).unwrap();
        assert!(!d.join("rust-sorting.txt.tmp").exists(), "the temporary file is renamed away");
        let back = load(&p);
        assert!(back.problems.is_empty());
        assert_eq!(back.file, f);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn saving_a_player_keeps_the_other_players_and_the_unknown_lines() {
        let d = dir("player");
        let p = path(&d);
        std::fs::write(&p, "# Rust inventory sorting (format 1). x\n# a comment\nplayer Alex\n  current \"Fighter\"\n  chest world-a 0 1 2 3 = 0:4:0\nplayer Steve\n  layout \"Old\"\n").unwrap();
        let mut entry = load(&p).file.player("Steve").cloned().unwrap();
        entry.set_layout("Miner", Layout::empty());
        save_player(&p, &entry).unwrap();
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.contains("# a comment") && text.contains("player Alex") && text.contains("chest world-a 0 1 2 3 = 0:4:0"), "{text}");
        let back = load(&p);
        assert!(back.problems.is_empty());
        assert!(back.file.player("Steve").unwrap().layout("Miner").is_some() && back.file.player("Steve").unwrap().layout("Old").is_some());
        assert_eq!(back.file.player("Alex").unwrap().current.as_deref(), Some("Fighter"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_file_of_a_newer_format_is_never_written() {
        let d = dir("newer");
        let p = path(&d);
        let text = "# Rust inventory sorting (format 9). later\nplayer Steve\n";
        std::fs::write(&p, text).unwrap();
        let l = load(&p);
        assert!(l.newer);
        assert!(save(&p, &l.file).is_err());
        let mut entry = mc_core::inv_sort::store::PlayerEntry::new("Steve");
        entry.set_layout("A", Layout::empty());
        assert!(save_player(&p, &entry).is_err());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), text, "the newer file is untouched");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_scope_is_set_on_entering_and_cleared_on_leaving() {
        set_scope(Some("world-a"));
        assert_eq!(scope().as_deref(), Some("world-a"));
        set_scope(None);
        assert_eq!(scope(), None);
    }
}
