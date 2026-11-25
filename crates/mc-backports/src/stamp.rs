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

/// Reads a file that may not exist: `Ok(None)` is only "not found"; any other error is retried (a scanner or a backup tool holds a file for a moment) and returned.
fn read_existing(path: &Path) -> io::Result<Option<Vec<u8>>> {
    let mut attempt = 1;
    loop {
        match std::fs::read(path) {
            Ok(b) => return Ok(Some(b)),
            Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) => return Ok(None),
            Err(e) if attempt >= 4 => return Err(e),
            Err(_) => {
                attempt += 1;
                std::thread::sleep(std::time::Duration::from_millis(150));
            }
        }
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
    ///
    /// Errors: `InvalidData` for a file that does not parse, `Unsupported` for a newer format, anything else for a file that exists but cannot be read
    /// (a sharing violation of a scanner is retried a few times first).
    pub fn load(world: &Path) -> io::Result<Option<Stamp>> {
        let Some(bytes) = read_existing(&path(world))? else { return Ok(None) };
        let stamp: Stamp = serde_json::from_slice(&bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("backports.json: {e}")))?;
        if stamp.format > FORMAT {
            return Err(io::Error::new(io::ErrorKind::Unsupported, format!("backports.json has format {}, this build reads up to {FORMAT}", stamp.format)));
        }
        Ok(Some(stamp))
    }

    /// SAVE-LOAD-FIX S10: what a world open needs from the stamp: the ids of the backport blocks the loader must keep (even with their switch off), and
    /// whether the world has mounts. A stamp that is bad or unreadable cannot say what the world holds, so every backport block is kept and the mounts
    /// stay (nothing is erased by a loader that was not told); the next save writes the stamp again from what the world really holds.
    /// The `Option` is the problem to report.
    pub fn open_view(world: &Path) -> (Vec<u16>, bool, Option<String>) {
        match Stamp::load(world) {
            Ok(Some(s)) => (s.blocks.values().copied().collect(), s.mounts, None),
            Ok(None) => (Vec::new(), false, None),
            Err(e) => (ids::BLOCKS.iter().map(|b| b.id).collect(), true, Some(format!("{e}"))),
        }
    }

    /// The stamp to change at a save: the stored one, a new one when there is none, and, for a file that does not parse, a new one too (the bad bytes are
    /// kept as `backports.json.corrupt` first: it is the file that never repaired itself). A file that cannot be read, or of a newer format, is an error:
    /// it is never replaced.
    fn load_for_update(world: &Path) -> io::Result<Stamp> {
        match Stamp::load(world) {
            Ok(s) => Ok(s.unwrap_or_default()),
            Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                let p = path(world);
                let bad = p.with_extension("json.corrupt");
                if !bad.exists() {
                    if let Ok(bytes) = std::fs::read(&p) {
                        if !bytes.is_empty() {
                            std::fs::write(&bad, bytes)?;
                        }
                    }
                }
                Ok(Stamp::default())
            }
            Err(e) => Err(e),
        }
    }

    /// Writes the stamp (a temporary file that is synced, then a rename: a power cut leaves the old file or the new one whole).
    pub fn save(&self, world: &Path) -> io::Result<()> {
        use std::io::Write;
        let p = path(world);
        std::fs::create_dir_all(p.parent().expect("a file in mcrs"))?;
        let tmp = p.with_extension("json.tmp");
        let mut text = serde_json::to_string_pretty(self).expect("a stamp is plain data");
        text.push('\n');
        let written = (|| {
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(text.as_bytes())?;
            f.sync_all()?;
            drop(f);
            std::fs::rename(&tmp, &p)
        })();
        if written.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        written
    }

    /// Makes the stamp of `world` name these blocks and enchantments, writing the file only when that changes it. True when it wrote.
    pub fn record(world: &Path, blocks: &[&str], enchantments: &[&str]) -> io::Result<bool> {
        let mut stamp = Stamp::load_for_update(world)?;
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
        let mut stamp = Stamp::load_for_update(world)?;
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

    /// SAVE-LOAD-FIX S10: a bad stamp keeps every backport block on load, is kept as `.corrupt` and written again by the next record; an unreadable or newer one
    /// is never replaced.
    #[test]
    fn a_bad_stamp_loses_nothing_and_repairs_itself() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(path(d.path()).parent().unwrap()).unwrap();
        // a good stamp: its ids only
        std::fs::write(path(d.path()), "{\"format\":1,\"blocks\":{\"observer\":203}}").unwrap();
        assert_eq!(Stamp::open_view(d.path()), (vec![203], false, None));
        // a zero-filled one (a power cut): every backport block is kept, the mounts too, and the problem is reported
        std::fs::write(path(d.path()), vec![0u8; 64]).unwrap();
        let (ids, mounts, problem) = Stamp::open_view(d.path());
        assert!(ids.contains(&200) && ids.len() == ids::BLOCKS.len() && mounts && problem.is_some());
        // the next record repairs it, and the bad bytes are kept
        assert!(Stamp::record(d.path(), &["stonecutter"], &[]).unwrap());
        assert_eq!(Stamp::load(d.path()).unwrap().unwrap().blocks.get("stonecutter"), Some(&200));
        assert_eq!(std::fs::read(path(d.path()).with_extension("json.corrupt")).unwrap(), vec![0u8; 64]);
        // a newer stamp is not replaced, and keeps everything on load as well
        let newer = "{\"format\":2,\"blocks\":{\"stonecutter\":200}}";
        std::fs::write(path(d.path()), newer).unwrap();
        assert!(Stamp::open_view(d.path()).2.is_some());
        assert!(Stamp::record(d.path(), &["observer"], &[]).is_err());
        assert!(Stamp::record_mounts(d.path()).is_err());
        assert_eq!(std::fs::read_to_string(path(d.path())).unwrap(), newer);
        // one that cannot be read (a folder in its place) is not replaced either
        let e = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(path(e.path())).unwrap();
        assert!(Stamp::open_view(e.path()).2.is_some());
        assert!(Stamp::record(e.path(), &["observer"], &[]).is_err());
        assert!(path(e.path()).is_dir());
    }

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
