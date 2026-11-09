//! ART-MANAGE M1: the per-player part of the art store (`docs/extensions/custom-art/MANAGE-PLAN.md` section 5): `<world>/custom_art/players.json`, per player name
//! (case-insensitive, stored in lower case) an override of the server's limits per kind, an upload ban (`uploads_off`) and a free note. A player with no entry has the
//! server defaults (`ca-max-paintings` ...). Written to a temporary file and renamed; a file that does not parse is an error and is never overwritten.

use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// A limit on one kind of art: `None` is unlimited.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KindLimit {
    pub count: Option<u32>,
    pub bytes: Option<u64>,
}

impl KindLimit {
    pub const UNLIMITED: KindLimit = KindLimit { count: None, bytes: None };
}

/// What the operator set for one player. `None` for a kind = the server default.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlayerEntry {
    pub paintings: Option<KindLimit>,
    pub discs: Option<KindLimit>,
    pub uploads_off: bool,
    pub note: String,
}

impl PlayerEntry {
    fn is_default(&self) -> bool {
        self.paintings.is_none() && self.discs.is_none() && !self.uploads_off && self.note.is_empty()
    }
}

fn limit_to_json(l: &KindLimit) -> Value {
    json!({ "count": l.count, "mb": l.bytes.map(|b| b >> 20) })
}

fn limit_from_json(v: &Value) -> Option<KindLimit> {
    let field = |k: &str| -> Option<Option<u64>> {
        match v.get(k) {
            None | Some(Value::Null) => Some(None),
            Some(n) => n.as_u64().map(Some),
        }
    };
    Some(KindLimit { count: field("count")?.map(|c| c.min(u32::MAX as u64) as u32), bytes: field("mb")?.map(|m| m.saturating_mul(1 << 20)) })
}

/// The table of one world.
pub struct PlayerTable {
    path: Option<PathBuf>,
    map: BTreeMap<String, PlayerEntry>,
}

impl PlayerTable {
    pub fn in_memory() -> PlayerTable {
        PlayerTable { path: None, map: BTreeMap::new() }
    }

    /// Reads `path` (a missing file is an empty table).
    pub fn open(path: impl Into<PathBuf>) -> std::io::Result<PlayerTable> {
        let mut t = PlayerTable { path: Some(path.into()), map: BTreeMap::new() };
        t.reload()?;
        Ok(t)
    }

    /// Re-reads the file (`art reload`, after the Server Manager edited it). On an error the table is unchanged.
    pub fn reload(&mut self) -> std::io::Result<()> {
        let Some(path) = &self.path else { return Ok(()) };
        let bad = |what: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, format!("custom_art/players.json: {what}"));
        let mut map = BTreeMap::new();
        match std::fs::read(path) {
            Ok(bytes) => {
                let v: Value = serde_json::from_slice(&bytes).map_err(|e| bad(&e.to_string()))?;
                for (name, e) in v.get("players").and_then(Value::as_object).ok_or_else(|| bad("no players object"))? {
                    let kind = |k: &str| -> std::io::Result<Option<KindLimit>> {
                        match e.get(k) {
                            None | Some(Value::Null) => Ok(None),
                            Some(l) => limit_from_json(l).map(Some).ok_or_else(|| bad("a limit is malformed")),
                        }
                    };
                    let entry = PlayerEntry {
                        paintings: kind("paintings")?,
                        discs: kind("discs")?,
                        uploads_off: e.get("uploads_off").and_then(Value::as_bool).unwrap_or(false),
                        note: e.get("note").and_then(Value::as_str).unwrap_or("").to_string(),
                    };
                    if !entry.is_default() {
                        map.insert(name.to_ascii_lowercase(), entry);
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        self.map = map;
        Ok(())
    }

    pub fn get(&self, name: &str) -> Option<&PlayerEntry> {
        self.map.get(&name.to_ascii_lowercase())
    }

    pub fn uploads_off(&self, name: &str) -> bool {
        self.get(name).is_some_and(|e| e.uploads_off)
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.map.keys().map(String::as_str)
    }

    /// Changes one player's entry with `f` (an entry that ends up as the default is dropped) and saves.
    pub fn edit(&mut self, name: &str, f: impl FnOnce(&mut PlayerEntry)) -> std::io::Result<()> {
        let key = name.to_ascii_lowercase();
        let mut e = self.map.get(&key).cloned().unwrap_or_default();
        f(&mut e);
        let before = self.map.clone();
        if e.is_default() {
            self.map.remove(&key);
        } else {
            self.map.insert(key, e);
        }
        let r = self.save();
        if r.is_err() {
            self.map = before;
        }
        r
    }

    fn save(&self) -> std::io::Result<()> {
        let Some(path) = &self.path else { return Ok(()) };
        let players: serde_json::Map<String, Value> = self
            .map
            .iter()
            .map(|(n, e)| {
                let mut v = json!({ "uploads_off": e.uploads_off, "note": e.note });
                if let Some(l) = &e.paintings {
                    v["paintings"] = limit_to_json(l);
                }
                if let Some(l) = &e.discs {
                    v["discs"] = limit_to_json(l);
                }
                (n.clone(), v)
            })
            .collect();
        let v = json!({ "version": 1, "players": players });
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&v).expect("the table serialises"))?;
        std::fs::rename(&tmp, path)
    }
}
