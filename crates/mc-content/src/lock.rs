//! `<world>/content/lock.json` (ST-3): which packs a world uses, in order, and the numeric ids this world gave their content.
//!
//! Ids are allocated per world and per kind (`entity`, `structure`, `loot`), counting up from 1, and **never reused**: the map keeps an id after
//! its pack is removed, so a pack that comes back (or is replaced by an update) gets the same ids and saved data stays meaningful.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The `format` of the lock file this code writes and reads.
pub const LOCK_FORMAT: u32 = 1;

/// One pack of the world, in order (the order of the file names in `content/packs/`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackRecord {
    /// The file name in `content/packs/` (`10-villages-plus.mcsp`).
    pub file: String,
    /// The pack's id (`villages_plus`): the namespace of its content.
    pub id: String,
    pub name: String,
    pub version: String,
    /// SHA-256 of the file.
    pub sha256: String,
    pub enabled: bool,
    /// The pack changed something a client draws; it shows after a restart / rejoin (PLAN section 1).
    #[serde(default)]
    pub pending_restart: bool,
    /// Why the file did not read at the last open (the record of its last good read stays, so the world still knows the pack); `None` when it reads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unreadable: Option<String>,
}

/// The ids of one kind.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KindIds {
    /// The next id to hand out (starts at 1; 0 means "none").
    pub next: u32,
    /// `pack_id:name` -> id.
    pub ids: BTreeMap<String, u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lock {
    pub format: u32,
    pub packs: Vec<PackRecord>,
    /// By kind.
    pub ids: BTreeMap<String, KindIds>,
    /// SHA-256 of the pack whose world gen part the world's `worldgen/` folder last took over (so a start applies it once, and does not undo a
    /// config the person published by hand afterwards).
    #[serde(default)]
    pub applied_worldgen: Option<String>,
}

impl Default for Lock {
    fn default() -> Self {
        Lock { format: LOCK_FORMAT, packs: Vec::new(), ids: BTreeMap::new(), applied_worldgen: None }
    }
}

impl Lock {
    /// Parse a lock file. A newer `format` is refused (an older game must not rewrite what it does not understand).
    pub fn parse(text: &str) -> Result<Lock, String> {
        let lock: Lock = serde_json::from_str(text).map_err(|e| format!("lock.json: {e}"))?;
        if lock.format > LOCK_FORMAT {
            return Err(format!("lock.json is format {}, newer than this game's {LOCK_FORMAT}", lock.format));
        }
        if lock.format < 1 {
            return Err("lock.json: \"format\" must be 1 or more".into());
        }
        Ok(lock)
    }

    /// The file text: stable (packs in order, ids sorted).
    pub fn to_text(&self) -> String {
        let mut text = serde_json::to_string_pretty(self).expect("plain data");
        text.push('\n');
        text
    }

    /// The id of `kind` / `key` (`pack_id:name`), allocating it when the world has none yet.
    pub fn id_for(&mut self, kind: &str, key: &str) -> u32 {
        let k = self.ids.entry(kind.to_string()).or_default();
        if let Some(&id) = k.ids.get(key) {
            return id;
        }
        let id = k.next.max(1);
        k.next = id + 1;
        k.ids.insert(key.to_string(), id);
        id
    }

    /// The id of `kind` / `key` if the world gave one.
    pub fn id_of(&self, kind: &str, key: &str) -> Option<u32> {
        self.ids.get(kind)?.ids.get(key).copied()
    }

    pub fn record(&self, file: &str) -> Option<&PackRecord> {
        self.packs.iter().find(|p| p.file == file)
    }
}
