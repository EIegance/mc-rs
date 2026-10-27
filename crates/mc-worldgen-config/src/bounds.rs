//! A world's vertical bounds (WG-D2, `docs/extensions/worldgen/PLAN.md` section 3).
//!
//! `min_y` / `max_y` are block coordinates, both multiples of 16, `max_y` exclusive: vanilla is `0..256`. The core band (`0..256`) is always
//! inside, so a world can only add a **deep band** below it (up to 8 sections, `min_y >= -128`) and a **high band** above it (up to 16
//! sections, `max_y <= 512`). The default target is `-128..512`.
//!
//! Stored as `<world>/worldgen/bounds.txt` (two `key=value` lines). A world without the file has the vanilla bounds. Widening is one way:
//! [`WorldBounds::upgrade`] never narrows (a band that held blocks would be cut off).

use std::path::{Path, PathBuf};

use crate::store::{StoreError, FOLDER};

/// Sections below the core band a world can have at most.
pub const MAX_DEEP_SECTIONS: i32 = 8;
/// Sections above the core band a world can have at most.
pub const MAX_HIGH_SECTIONS: i32 = 16;

/// The file in the worldgen folder.
pub const BOUNDS_FILE: &str = "bounds.txt";

/// `min_y..max_y` (exclusive top), both multiples of 16.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WorldBounds {
    pub min_y: i32,
    pub max_y: i32,
}

impl WorldBounds {
    /// Vanilla: `0..256`.
    pub const VANILLA: WorldBounds = WorldBounds { min_y: 0, max_y: 256 };
    /// The planned target: `-128..512` (a second bedrock floor at -128, a 256-block high band).
    pub const TALL: WorldBounds = WorldBounds { min_y: -128, max_y: 512 };

    /// Checks the rules in the module comment.
    pub fn new(min_y: i32, max_y: i32) -> Result<Self, String> {
        let b = WorldBounds { min_y, max_y };
        b.validate().map(|()| b)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.min_y % 16 != 0 || self.max_y % 16 != 0 {
            return Err(format!("world bounds {}..{}: both must be multiples of 16", self.min_y, self.max_y));
        }
        if self.min_y > 0 || self.max_y < 256 {
            return Err(format!("world bounds {}..{}: must contain 0..256 (the core band)", self.min_y, self.max_y));
        }
        if self.min_y < -16 * MAX_DEEP_SECTIONS {
            return Err(format!("world bounds {}..{}: the bottom can be -{} at most", self.min_y, self.max_y, 16 * MAX_DEEP_SECTIONS));
        }
        if self.max_y > 256 + 16 * MAX_HIGH_SECTIONS {
            return Err(format!("world bounds {}..{}: the top can be {} at most", self.min_y, self.max_y, 256 + 16 * MAX_HIGH_SECTIONS));
        }
        Ok(())
    }

    #[inline]
    pub fn is_vanilla(&self) -> bool {
        self.min_y == 0 && self.max_y == 256
    }

    /// `min_y <= y < max_y`.
    #[inline]
    pub fn contains_y(&self, y: i32) -> bool {
        y >= self.min_y && y < self.max_y
    }

    /// The signed section index of the lowest section (`min_y >> 4`).
    #[inline]
    pub fn min_section(&self) -> i32 {
        self.min_y >> 4
    }

    /// One past the highest section index (`max_y >> 4`).
    #[inline]
    pub fn max_section(&self) -> i32 {
        self.max_y >> 4
    }

    /// Sections of the whole column.
    pub fn section_count(&self) -> i32 {
        self.max_section() - self.min_section()
    }

    /// Sections of the deep band (below y 0).
    pub fn deep_sections(&self) -> i32 {
        -self.min_section()
    }

    /// Sections of the high band (from y 256).
    pub fn high_sections(&self) -> i32 {
        self.max_section() - 16
    }

    pub fn has_bands(&self) -> bool {
        !self.is_vanilla()
    }

    /// `<world>/worldgen/bounds.txt`.
    pub fn path(world_dir: &Path) -> PathBuf {
        world_dir.join(FOLDER).join(BOUNDS_FILE)
    }

    /// The bounds of a world folder: vanilla when it has no file. A damaged file is an error (the caller refuses the world: loading it
    /// with other bounds would cut off or invent chunk data).
    pub fn load(world_dir: &Path) -> Result<Self, StoreError> {
        let path = Self::path(world_dir);
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::VANILLA),
            Err(e) => return Err(StoreError(format!("{}: {e}", path.display()))),
        };
        Self::parse(&text).map_err(|e| StoreError(format!("{}: {e}", path.display())))
    }

    /// The text of the file.
    pub fn to_text(&self) -> String {
        format!("min_y={}\nmax_y={}\n", self.min_y, self.max_y)
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let (mut min_y, mut max_y) = (None, None);
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let (k, v) = line.split_once('=').ok_or_else(|| format!("\"{line}\" is not key=value"))?;
            let n: i32 = v.trim().parse().map_err(|_| format!("{}: \"{}\" is not a number", k.trim(), v.trim()))?;
            match k.trim() {
                "min_y" => min_y = Some(n),
                "max_y" => max_y = Some(n),
                other => return Err(format!("unknown key \"{other}\"")),
            }
        }
        Self::new(min_y.ok_or("min_y is missing")?, max_y.ok_or("max_y is missing")?)
    }

    /// Write the file (the worldgen folder is created when missing). Atomic through a temporary file.
    pub fn save(&self, world_dir: &Path) -> Result<(), StoreError> {
        self.validate().map_err(StoreError)?;
        let path = Self::path(world_dir);
        let dir = path.parent().expect("a file in the world folder");
        std::fs::create_dir_all(dir).map_err(|e| StoreError(format!("{}: {e}", dir.display())))?;
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, self.to_text()).map_err(|e| StoreError(format!("{}: {e}", tmp.display())))?;
        std::fs::rename(&tmp, &path).map_err(|e| StoreError(format!("{}: {e}", path.display())))
    }

    /// The one-way upgrade (PLAN question 5): the world's bounds become `new`, which must contain the current ones. Chunks are not rewritten
    /// (a v1 chunk loads unchanged and becomes v2 only when a band is touched). `level.dat` is copied to `level.dat.before-bounds` first
    /// when it exists. Returns the old bounds.
    pub fn upgrade(world_dir: &Path, new: WorldBounds) -> Result<WorldBounds, StoreError> {
        new.validate().map_err(StoreError)?;
        let old = Self::load(world_dir)?;
        if new.min_y > old.min_y || new.max_y < old.max_y {
            return Err(StoreError(format!(
                "world bounds {}..{} -> {}..{}: widening only (the bands that exist would be cut off)",
                old.min_y, old.max_y, new.min_y, new.max_y
            )));
        }
        if new == old {
            return Ok(old);
        }
        let level = world_dir.join("level.dat");
        if level.is_file() {
            let backup = world_dir.join("level.dat.before-bounds");
            if !backup.exists() {
                std::fs::copy(&level, &backup).map_err(|e| StoreError(format!("{}: {e}", backup.display())))?;
            }
        }
        new.save(world_dir)?;
        Ok(old)
    }
}

impl Default for WorldBounds {
    fn default() -> Self {
        Self::VANILLA
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vanilla_and_tall() {
        assert!(WorldBounds::VANILLA.is_vanilla());
        assert!(!WorldBounds::TALL.is_vanilla());
        assert_eq!((WorldBounds::TALL.min_section(), WorldBounds::TALL.max_section()), (-8, 32));
        assert_eq!((WorldBounds::TALL.deep_sections(), WorldBounds::TALL.high_sections(), WorldBounds::TALL.section_count()), (8, 16, 40));
        assert_eq!((WorldBounds::VANILLA.deep_sections(), WorldBounds::VANILLA.high_sections()), (0, 0));
        for (y, inside) in [(-129, false), (-128, true), (-1, true), (0, true), (255, true), (256, true), (511, true), (512, false)] {
            assert_eq!(WorldBounds::TALL.contains_y(y), inside, "y {y}");
        }
    }

    #[test]
    fn rules() {
        assert!(WorldBounds::new(0, 256).is_ok());
        assert!(WorldBounds::new(-16, 320).is_ok());
        assert!(WorldBounds::new(-8, 256).is_err(), "multiple of 16");
        assert!(WorldBounds::new(16, 256).is_err(), "must contain the core band");
        assert!(WorldBounds::new(0, 240).is_err(), "must contain the core band");
        assert!(WorldBounds::new(-144, 256).is_err(), "8 deep sections at most");
        assert!(WorldBounds::new(0, 528).is_err(), "16 high sections at most");
    }

    #[test]
    fn file_round_trip_upgrade_and_refusals() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(WorldBounds::load(dir.path()).unwrap(), WorldBounds::VANILLA, "no file = vanilla");
        std::fs::write(dir.path().join("level.dat"), b"x").unwrap();
        let old = WorldBounds::upgrade(dir.path(), WorldBounds::new(-64, 384).unwrap()).unwrap();
        assert_eq!(old, WorldBounds::VANILLA);
        assert_eq!(WorldBounds::load(dir.path()).unwrap(), WorldBounds { min_y: -64, max_y: 384 });
        assert!(dir.path().join("level.dat.before-bounds").is_file());
        assert!(WorldBounds::upgrade(dir.path(), WorldBounds::new(-32, 512).unwrap()).is_err(), "narrowing the bottom");
        assert!(WorldBounds::upgrade(dir.path(), WorldBounds::new(-128, 256).unwrap()).is_err(), "narrowing the top");
        assert!(WorldBounds::upgrade(dir.path(), WorldBounds::TALL).is_ok());
        assert_eq!(WorldBounds::load(dir.path()).unwrap(), WorldBounds::TALL);
        std::fs::write(WorldBounds::path(dir.path()), "min_y=-7\nmax_y=256\n").unwrap();
        assert!(WorldBounds::load(dir.path()).is_err(), "a damaged file is an error, not vanilla");
    }
}
