//! Per-biome cave and ravine amounts (Studio audit C, `BiomeDecorator::cave_amount` / `ravine_amount`).
//!
//! An amount `a` is a multiple of the world's caves (or ravines) in the columns of a biome. The vanilla carver runs in passes: pass 0 is
//! the vanilla one (the same starts, the same draws), passes 1, 2 ... are extra starts seeded from a world seed of their own, so they never
//! shift a draw of pass 0. A start of pass `p` gets a bar `p + u`, `u` in `[0, 1)` from a hash of its seed (no `Random` draw), and its cells
//! are kept in a column only where the column's amount is above the bar: amount 1 keeps all of pass 0 and nothing of the others (vanilla),
//! 0 keeps nothing, 0.5 keeps the pass-0 starts whose `u` is under 0.5, 2.5 keeps passes 0 and 1 and half of pass 2. The mask changes only
//! which cells are written: the water test, the room's early stop and every draw are those of the unmasked carver, so a column of amount 1
//! next to one of another amount has the vanilla cells.
//!
//! With no biome setting an amount the generator takes the vanilla path (`CarveAmounts::of` is `None`); so does a chunk whose columns all
//! have amount 1.
#![deny(clippy::disallowed_methods)] // worldgen: no platform libm, use mc_jvm::det_math

use crate::gen_config::GenConfig;

/// Which vanilla carver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CarveKind {
    Caves,
    Ravines,
}

impl CarveKind {
    /// The salt of the start hash and of the extra passes' seeds (caves and ravines share the vanilla start seeds, so their extra passes
    /// and their bars must differ).
    fn salt(self) -> u64 {
        match self {
            CarveKind::Caves => 0xCA7E_5A17_0000_0001,
            CarveKind::Ravines => 0xCA7E_5A17_0000_0002,
        }
    }
}

/// The amount of every biome id (0..=255; 1 = the world's), for caves and for ravines.
#[derive(Clone, Debug, PartialEq)]
pub struct CarveAmounts {
    caves: Box<[f32; 256]>,
    ravines: Box<[f32; 256]>,
}

/// The amounts of one chunk's 256 columns (index `x | z << 4`) for one carver, and how many passes they need.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ColumnAmounts {
    pub(crate) cols: Box<[f32; 256]>,
    pub(crate) passes: i32,
}

impl CarveAmounts {
    /// The table of a config, `None` when no biome sets an amount (the vanilla path). A biome id is looked up as `GenConfig::decorator`
    /// does (a vanilla row first, then a custom biome's own decorator, then the plains' row).
    pub fn of(cfg: &GenConfig) -> Option<Self> {
        let set = |d: &crate::gen_config::BiomeDecorator| d.cave_amount.is_some() || d.ravine_amount.is_some();
        if !cfg.decorators.iter().any(set) && !cfg.band_biomes.iter().any(|b| set(&b.decorator)) {
            return None;
        }
        let has_plains = cfg.decorators.iter().any(|d| d.biome == 1);
        let mut caves = Box::new([1.0f32; 256]);
        let mut ravines = Box::new([1.0f32; 256]);
        for id in 0..256usize {
            // (`decorator` panics only without a plains row, which a valid config always has; such a config keeps the world's amounts)
            let in_table = cfg.decorators.iter().any(|d| d.biome == id as i32) || cfg.band_biomes.iter().any(|b| b.id == id as i32);
            if !in_table && !has_plains {
                continue;
            }
            let d = cfg.decorator(id as i32);
            caves[id] = d.cave_amount.unwrap_or(1.0) as f32;
            ravines[id] = d.ravine_amount.unwrap_or(1.0) as f32;
        }
        Some(Self { caves, ravines })
    }

    /// The amounts of the columns of a chunk (`biomes`, index `x | z << 4`) for `kind`; `None` when every column has amount 1 (vanilla).
    pub(crate) fn columns(&self, kind: CarveKind, biomes: &[i32]) -> Option<ColumnAmounts> {
        let table = match kind {
            CarveKind::Caves => &self.caves,
            CarveKind::Ravines => &self.ravines,
        };
        let mut cols = Box::new([1.0f32; 256]);
        let mut max = 0.0f32;
        let mut all_one = true;
        for (i, c) in cols.iter_mut().enumerate() {
            let a = biomes.get(i).map_or(1.0, |&b| table[(b & 255) as usize]);
            *c = a;
            all_one &= a == 1.0;
            if a > max {
                max = a;
            }
        }
        if all_one {
            return None;
        }
        Some(ColumnAmounts { cols, passes: passes_for(max) })
    }

    /// A short text of the amounts (the Studio's cache keys): empty while every biome has amount 1.
    pub fn key(&self) -> String {
        let mut out = String::new();
        for id in 0..256 {
            let (c, r) = (self.caves[id], self.ravines[id]);
            if c != 1.0 || r != 1.0 {
                out.push_str(&format!("{id}:{}:{};", c.to_bits(), r.to_bits()));
            }
        }
        out
    }
}

/// The cache key of a config's per-biome carve amounts (empty while none is set), for previews that keep carved chunks.
pub fn carve_amounts_key(cfg: &GenConfig) -> String {
    CarveAmounts::of(cfg).map(|a| a.key()).unwrap_or_default()
}

/// The passes an amount of `max` needs: the smallest whole number at or above it (0 for 0).
pub(crate) fn passes_for(max: f32) -> i32 {
    let mut n = 0;
    while (n as f32) < max {
        n += 1;
    }
    n
}

/// The world seed of pass `pass` of `kind` (pass 0 is the world's own seed: the vanilla starts).
pub(crate) fn pass_seed(world_seed: i64, kind: CarveKind, pass: i32) -> i64 {
    if pass == 0 {
        return world_seed;
    }
    (world_seed as u64 ^ mix(kind.salt().wrapping_add((pass as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)))) as i64
}

/// The bar of a start of pass `pass` whose `Random` was seeded with `start_seed`: `pass + u`, `u` in `[0, 1)` (a hash, never a draw).
pub(crate) fn start_bar(start_seed: i64, kind: CarveKind, pass: i32) -> f32 {
    let h = mix(start_seed as u64 ^ kind.salt());
    // 24 bits: exact in an f32, strictly below 1
    let u = (h >> 40) as f32 / (1u64 << 24) as f32;
    pass as f32 + u
}

/// SplitMix64's finaliser.
fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vanilla_config_has_no_table_and_unset_biomes_have_the_world_amount() {
        let mut cfg = GenConfig::default();
        assert!(CarveAmounts::of(&cfg).is_none());
        assert_eq!(carve_amounts_key(&cfg), "");
        cfg.decorators.iter_mut().find(|d| d.biome == 4).unwrap().cave_amount = Some(0.0);
        cfg.decorators.iter_mut().find(|d| d.biome == 3).unwrap().ravine_amount = Some(2.5);
        let t = CarveAmounts::of(&cfg).unwrap();
        assert_eq!((t.caves[4], t.ravines[4]), (0.0, 1.0));
        assert_eq!((t.caves[3], t.ravines[3]), (1.0, 2.5));
        assert_eq!((t.caves[1], t.ravines[1]), (1.0, 1.0), "unset = the world's");
        assert!(!carve_amounts_key(&cfg).is_empty());
        // the columns of a chunk: all plains is the vanilla path, a forest column is masked
        assert!(t.columns(CarveKind::Caves, &[1; 256]).is_none());
        let mut ids = [1i32; 256];
        ids[17] = 4;
        let c = t.columns(CarveKind::Caves, &ids).unwrap();
        assert_eq!((c.cols[17], c.cols[0], c.passes), (0.0, 1.0, 1));
        let r = t.columns(CarveKind::Ravines, &[3; 256]).unwrap();
        assert_eq!(r.passes, 3);
        // an id with no row of its own reads the plains' row (as `GenConfig::decorator`)
        cfg.decorators.iter_mut().find(|d| d.biome == 1).unwrap().cave_amount = Some(0.5);
        let t = CarveAmounts::of(&cfg).unwrap();
        assert_eq!((t.caves[1], t.caves[200]), (0.5, 0.5));
    }

    #[test]
    fn passes_bars_and_seeds() {
        assert_eq!((passes_for(0.0), passes_for(0.5), passes_for(1.0), passes_for(1.01), passes_for(4.0)), (0, 1, 1, 2, 4));
        assert_eq!(pass_seed(123, CarveKind::Caves, 0), 123, "pass 0 is the vanilla seed");
        assert_ne!(pass_seed(123, CarveKind::Caves, 1), pass_seed(123, CarveKind::Ravines, 1));
        assert_ne!(pass_seed(123, CarveKind::Caves, 1), pass_seed(123, CarveKind::Caves, 2));
        let mut below_half = 0;
        for s in 0..10_000i64 {
            let b = start_bar(s.wrapping_mul(0x5_DEEC_E66D), CarveKind::Caves, 0);
            assert!((0.0..1.0).contains(&b));
            assert!(1.0 > b, "amount 1 keeps every pass-0 start");
            assert!(0.0 <= b, "amount 0 keeps none");
            below_half += (b < 0.5) as i32;
            let b2 = start_bar(s, CarveKind::Ravines, 2);
            assert!((2.0..3.0).contains(&b2));
        }
        assert!((4_500..5_500).contains(&below_half), "about half the starts are under 0.5: {below_half}");
    }
}
