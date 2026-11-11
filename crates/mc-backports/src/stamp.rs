//! The world stamp `<world>/mcrs/backports.json`: the first time a world stores a backport id, it writes which ids it uses, by name
//! (`{"format":1,"blocks":{"stonecutter":200,...},"enchantments":{"lure":62}}`). A later renumbering (the mod system's allocator) can remap
//! from it, and the vanilla export's strip routine knows what to replace.

use crate::ids;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

/// The format number written; a newer one is refused.
pub const FORMAT: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp {
    pub format: u32,
    #[serde(default)]
    pub blocks: BTreeMap<String, u16>,
    #[serde(default)]
    pub enchantments: BTreeMap<String, u8>,
    /// A floor or ceiling button, or a lever or button on a post, was placed (`bp_floor_buttons`, `bp_post_mounts`): they have no block id of their own, so
    /// the world remembers them here and keeps them standing and working with the switches off.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mounts: bool,
}

/// What differs between a stamp and this build's id table.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Check {
    /// `(name, id in the world, id in this build)`
    pub renumbered: Vec<(String, u32, u32)>,
    /// Names this build does not know.
    pub unknown: Vec<String>,
}

impl Check {
    pub fn is_clean(&self) -> bool {
        self.renumbered.is_empty() && self.unknown.is_empty()
    }
}

/// Where a world's stamp is.
pub fn path(world: &Path) -> PathBuf {
    world.join("mcrs").join("backports.json")
}

impl Default for Stamp {
    fn default() -> Stamp {
        Stamp { format: FORMAT, blocks: BTreeMap::new(), enchantments: BTreeMap::new(), mounts: false }
    }
}

impl Stamp {
    /// Notes that the world uses the block `key` (a [`ids::BlockDef::key`]). True when the stamp changed; false for a known one or an unknown name.
    pub fn use_block(&mut self, key: &str) -> bool {
        match ids::block_by_key(key) {
            Some(b) => self.blocks.insert(key.to_string(), b.id) != Some(b.id),
            None => false,
        }
    }

    /// Notes that the world uses the enchantment `key` (`luck_of_the_sea`, `lure`).
    pub fn use_enchantment(&mut self, key: &str) -> bool {
        match ids::ENCHANTMENTS.iter().find(|(k, _)| *k == key) {
            Some((_, id)) => self.enchantments.insert(key.to_string(), *id) != Some(*id),
            None => false,
        }
    }

    /// Reads the world's stamp: `None` when it has none (a world that never stored a backport id).
    pub fn load(world: &Path) -> io::Result<Option<Stamp>> {
        let bytes = match std::fs::read(path(world)) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let stamp: Stamp = serde_json::from_slice(&bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("backports.json: {e}")))?;
        if stamp.format > FORMAT {
            return Err(io::Error::new(io::ErrorKind::InvalidData, format!("backports.json has format {}, this build reads up to {FORMAT}", stamp.format)));
        }
        Ok(Some(stamp))
    }

    /// Writes the stamp (a temporary file, then a rename).
    pub fn save(&self, world: &Path) -> io::Result<()> {
        let p = path(world);
        std::fs::create_dir_all(p.parent().expect("a file in mcrs"))?;
        let tmp = p.with_extension("json.tmp");
        let mut text = serde_json::to_string_pretty(self).expect("a stamp is plain data");
        text.push('\n');
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, &p)
    }

    /// Makes the stamp of `world` name these blocks and enchantments, writing the file only when that changes it. True when it wrote.
    pub fn record(world: &Path, blocks: &[&str], enchantments: &[&str]) -> io::Result<bool> {
        let mut stamp = Stamp::load(world)?.unwrap_or_default();
        let mut changed = false;
        for b in blocks {
            changed |= stamp.use_block(b);
        }
        for e in enchantments {
            changed |= stamp.use_enchantment(e);
        }
        if changed {
            stamp.save(world)?;
        }
        Ok(changed)
    }

    /// Notes in the world's stamp that it has a floor / ceiling button or a lever on a post, writing the file only when that changes it.
    pub fn record_mounts(world: &Path) -> io::Result<bool> {
        let mut stamp = Stamp::load(world)?.unwrap_or_default();
        if stamp.mounts {
            return Ok(false);
        }
        stamp.mounts = true;
        stamp.save(world)?;
        Ok(true)
    }

    /// Compares the stamp with this build's ids.
    pub fn check(&self) -> Check {
        let mut c = Check::default();
        for (name, id) in &self.blocks {
            match ids::block_by_key(name) {
                Some(b) if b.id == *id => {}
                Some(b) => c.renumbered.push((name.clone(), u32::from(*id), u32::from(b.id))),
                None => c.unknown.push(name.clone()),
            }
        }
        for (name, id) in &self.enchantments {
            match ids::ENCHANTMENTS.iter().find(|(k, _)| k == name) {
                Some((_, now)) if now == id => {}
                Some((_, now)) => c.renumbered.push((name.clone(), u32::from(*id), u32::from(*now))),
                None => c.unknown.push(name.clone()),
            }
        }
        c
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_world_without_a_stamp_has_none_and_recording_nothing_writes_nothing() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(Stamp::load(d.path()).unwrap(), None);
        assert!(!Stamp::record(d.path(), &[], &[]).unwrap());
        assert!(!path(d.path()).exists());
        // a name this build does not know is not recorded either
        assert!(!Stamp::record(d.path(), &["nope"], &["nope"]).unwrap());
        assert!(!path(d.path()).exists());
    }

    #[test]
    fn the_mounts_flag_is_written_once_and_an_old_stamp_reads_as_false() {
        let d = tempfile::tempdir().unwrap();
        assert!(Stamp::record_mounts(d.path()).unwrap());
        assert!(!Stamp::record_mounts(d.path()).unwrap(), "nothing changed: not rewritten");
        assert!(Stamp::load(d.path()).unwrap().unwrap().mounts);
        // a stamp without the field (every one written before) is false, and a false one does not write the field
        let old = d.path().join("old");
        std::fs::create_dir_all(path(&old).parent().unwrap()).unwrap();
        std::fs::write(path(&old), "{\"format\":1,\"blocks\":{\"observer\":203}}").unwrap();
        assert!(!Stamp::load(&old).unwrap().unwrap().mounts);
        Stamp::record(&old, &["stonecutter"], &[]).unwrap();
        assert!(!std::fs::read_to_string(path(&old)).unwrap().contains("mounts"));
    }

    #[test]
    fn recording_writes_the_ids_by_name_once() {
        let d = tempfile::tempdir().unwrap();
        assert!(Stamp::record(d.path(), &["stonecutter", "observer"], &["lure"]).unwrap());
        let text = std::fs::read_to_string(path(d.path())).unwrap();
        assert!(text.contains("\"format\": 1") && text.contains("\"stonecutter\": 200") && text.contains("\"observer\": 203") && text.contains("\"lure\": 62"), "{text}");
        let s = Stamp::load(d.path()).unwrap().unwrap();
        assert_eq!(s.blocks.len(), 2);
        assert!(s.check().is_clean());
        // the same again changes nothing and does not rewrite
        let before = std::fs::metadata(path(d.path())).unwrap().modified().unwrap();
        assert!(!Stamp::record(d.path(), &["stonecutter"], &[]).unwrap());
        assert_eq!(std::fs::metadata(path(d.path())).unwrap().modified().unwrap(), before);
        // a new block adds to it
        assert!(Stamp::record(d.path(), &["wither_rose"], &[]).unwrap());
        assert_eq!(Stamp::load(d.path()).unwrap().unwrap().blocks.len(), 3);
        assert!(!path(d.path()).with_extension("json.tmp").exists());
    }

    #[test]
    fn a_renumbered_or_removed_id_is_reported_and_a_newer_format_or_garbage_is_refused() {
        let s = Stamp { format: 1, blocks: [("stonecutter".to_string(), 150), ("gone".to_string(), 9)].into(), enchantments: [("lure".to_string(), 99)].into(), mounts: false };
        let c = s.check();
        assert_eq!(c.renumbered, [("stonecutter".to_string(), 150, 200), ("lure".to_string(), 99, 62)]);
        assert_eq!(c.unknown, ["gone"]);
        assert!(!c.is_clean());
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(path(d.path()).parent().unwrap()).unwrap();
        std::fs::write(path(d.path()), "{\"format\":2}").unwrap();
        assert!(Stamp::load(d.path()).is_err());
        std::fs::write(path(d.path()), "not json").unwrap();
        assert!(Stamp::load(d.path()).is_err());
        // a stamp with only the format is fine (the maps default to empty)
        std::fs::write(path(d.path()), "{\"format\":1}").unwrap();
        assert_eq!(Stamp::load(d.path()).unwrap(), Some(Stamp::default()));
    }
}
