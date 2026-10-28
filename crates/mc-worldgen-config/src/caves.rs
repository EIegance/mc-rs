//! The cave builder and the deep layer's stone mix (WG-F6, `docs/extensions/worldgen/PLAN.md` section 6, "cave builder" and "deep layer editor").
//!
//! * [`ExtraCarver`]: carvers that come in addition to vanilla's caves and ravines (`CarverConfig::extra`, off while the list is empty): large
//!   **caverns** (ellipsoid rooms with noisy walls), **noise caves** (the tunnels where two 3D noise fields are both near zero, "spaghetti") and
//!   vertical **shafts**. Each has a frequency, a size, a height range, a fill (air, or water / lava below a level) and a biome list.
//! * [`Fill`]: what carved cells below the fill level become. `CarverConfig::liquid` is the same choice for the vanilla caves and ravines
//!   (lava, as in 1.6.4).
//! * [`StoneMix`]: soft blotches of another block (gravel, dirt, obsidian ... any block the generator can place) in the stone of the deep band.
//! * Presets ([`CAVE_PRESETS`], [`apply_cave_preset`]): a whole carver config you can apply and then tweak, for the surface carvers and for the
//!   deep ones.
//!
//! Heights of the extra carvers count rows of the block array of the carvers they belong to: for the surface carvers that is the world's y; for
//! the deep ones (`deep.carvers`) it is `y + 128`, like every other height of the deep carvers.

use crate::types::{CarverConfig, CaveConfig, RavineConfig};
use serde::{Deserialize, Serialize};

/// The kind of an extra carver.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtraKind {
    /// Large rooms: an ellipsoid with a flatter floor and a noisy wall. `frequency` = rooms per chunk (a start chunk draws them), `size` = the mean
    /// radius in blocks.
    #[default]
    Caverns,
    /// Tunnels where two 3D noise fields are both near zero. `frequency` = tunnels per 48 blocks (2 = twice as many, closer together), `size` = the
    /// tunnel radius in blocks.
    NoiseCaves,
    /// Vertical, slightly leaning shafts. `frequency` = shafts per chunk, `size` = the radius in blocks.
    Shafts,
}

impl ExtraKind {
    pub const ALL: [ExtraKind; 3] = [ExtraKind::Caverns, ExtraKind::NoiseCaves, ExtraKind::Shafts];

    pub fn title(self) -> &'static str {
        match self {
            ExtraKind::Caverns => "Large caverns",
            ExtraKind::NoiseCaves => "Noise caves",
            ExtraKind::Shafts => "Vertical shafts",
        }
    }

    /// The range `frequency` may have (the validator and the Studio's control agree on it).
    pub fn frequency_range(self) -> (f64, f64) {
        match self {
            ExtraKind::Caverns => (0.0, 8.0),
            ExtraKind::NoiseCaves => (0.25, 4.0),
            ExtraKind::Shafts => (0.0, 4.0),
        }
    }

    /// The range `size` may have.
    pub fn size_range(self) -> (f64, f64) {
        match self {
            ExtraKind::Caverns => (3.0, 40.0),
            ExtraKind::NoiseCaves => (0.5, 8.0),
            ExtraKind::Shafts => (1.0, 10.0),
        }
    }

    /// The name in the config file.
    pub fn name(self) -> &'static str {
        match self {
            ExtraKind::Caverns => "caverns",
            ExtraKind::NoiseCaves => "noise_caves",
            ExtraKind::Shafts => "shafts",
        }
    }
}

/// What a carved cell below the fill level becomes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fill {
    /// Nothing: air (an extra carver's default).
    #[default]
    Air,
    Water,
    /// Flowing lava (the vanilla caves' default, see [`Fill::lava`]).
    Lava,
}

impl Fill {
    /// The default of `CarverConfig::liquid` (vanilla's carvers fill with lava).
    pub fn lava() -> Fill {
        Fill::Lava
    }
    pub fn is_lava(&self) -> bool {
        *self == Fill::Lava
    }
}

/// One extra carver (`CarverConfig::extra`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtraCarver {
    pub kind: ExtraKind,
    pub enabled: bool,
    /// How many: see [`ExtraKind`].
    pub frequency: f64,
    /// How big: see [`ExtraKind`].
    pub size: f64,
    /// The lowest and highest row it carves (the centre of a cavern, the bottom and top of a shaft, the range of a noise cave).
    pub min_y: i32,
    pub max_y: i32,
    /// Cells carved below `fill_level` become this (air above it).
    #[serde(default)]
    pub fill: Fill,
    #[serde(default)]
    pub fill_level: i32,
    /// Carve only in columns of these biomes (empty = everywhere). The deep carvers ignore the list: the deep band has no column biome.
    #[serde(default)]
    pub biomes: Vec<i32>,
}

impl ExtraCarver {
    /// A new carver of this kind with its usual numbers; `deep` gives the numbers of a deep carver (rows from y -128).
    pub fn new(kind: ExtraKind, deep: bool) -> Self {
        let (min_y, max_y, fill_level) = if deep { (6, 100, 24) } else { (8, 60, 12) };
        let (frequency, size) = match kind {
            ExtraKind::Caverns => (0.06, if deep { 20.0 } else { 14.0 }),
            ExtraKind::NoiseCaves => (1.0, 3.0),
            ExtraKind::Shafts => (0.04, 3.5),
        };
        let (min_y, max_y) = match (kind, deep) {
            (ExtraKind::Shafts, false) => (6, 100),
            (ExtraKind::NoiseCaves, false) => (6, 70),
            (ExtraKind::NoiseCaves, true) => (6, 110),
            _ => (min_y, max_y),
        };
        Self { kind, enabled: true, frequency, size, min_y, max_y, fill: if deep { Fill::Lava } else { Fill::Air }, fill_level, biomes: Vec::new() }
    }

    /// How many chunks around the chunk a start of this carver can lie (0 for the noise caves, which have no starts).
    pub fn reach_chunks(&self) -> i32 {
        match self.kind {
            ExtraKind::Caverns => ((self.size * 1.3 * 1.3 + 2.0) / 16.0).ceil() as i32,
            ExtraKind::Shafts => ((self.size * 1.4 + 0.12 * 72.0 + 2.0) / 16.0).ceil() as i32,
            ExtraKind::NoiseCaves => 0,
        }
    }
}

/// A blotch of another block in the stone of the deep band: where a smooth 3D noise is high, the stone is `block` instead.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoneMix {
    pub block: i32,
    /// About this share of the stone in the height range becomes `block` (0 to 1).
    pub fraction: f64,
    /// The width of a blotch in blocks (8 or more).
    pub scale: f64,
    /// World y values (`-128..=-1`); the blotches lie in `min_y ..= max_y`.
    pub min_y: i32,
    pub max_y: i32,
}

impl StoneMix {
    pub fn new(block: i32, fraction: f64, scale: f64, min_y: i32, max_y: i32) -> Self {
        Self { block, fraction, scale, min_y, max_y }
    }
}

/// A named carver config: how a cave world is built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CavePreset {
    pub id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
}

pub const CAVE_PRESETS: [CavePreset; 8] = [
    CavePreset { id: "vanilla", title: "Vanilla", description: "The 1.6.4 caves and ravines, nothing added." },
    CavePreset { id: "sparse", title: "Sparse", description: "A third of the caves and half the ravines: mostly solid ground." },
    CavePreset { id: "swiss-cheese", title: "Swiss cheese", description: "Many round holes of 3 to 8 blocks everywhere, vanilla caves a bit rarer." },
    CavePreset { id: "big-caverns", title: "Big caverns", description: "Huge halls of 14 to 26 blocks with lava lakes at the bottom, fewer tunnels." },
    CavePreset { id: "long-tunnels", title: "Long tunnels", description: "Long, winding noise tunnels and wider ravines; the vanilla caves stay." },
    CavePreset { id: "flooded", title: "Flooded", description: "Caves and ravines are full of water below a level instead of lava, with flooded halls." },
    CavePreset { id: "shafts", title: "Vertical shafts", description: "Vanilla caves plus deep vertical shafts that join the levels." },
    CavePreset { id: "solid", title: "Solid", description: "No caves and no ravines." },
];

/// The carver config of a preset: `base` is the config being edited (vanilla's or the deep default); the preset changes the caves, ravines,
/// liquid and extra carvers and keeps the reach and the heights of the base. `None` for an unknown id.
pub fn apply_cave_preset(base: &CarverConfig, id: &str, deep: bool) -> Option<CarverConfig> {
    let reference = if deep { crate::types::DeepConfig::default().carvers } else { CarverConfig::default() };
    let mut k = CarverConfig { extra: Vec::new(), liquid: Fill::Lava, ..reference.clone() };
    // (the preset starts from the reference numbers, so applying it twice, or after tweaks, gives the same result; the base only supplies the reach)
    k.range = base.range;
    let cave = |k: &CarverConfig| k.caves;
    let ravine = |k: &CarverConfig| k.ravines;
    let r_deep = |a: f64, b: f64| if deep { b } else { a };
    match id {
        "vanilla" => {}
        "sparse" => {
            k.caves = CaveConfig { rarity: cave(&k).rarity * 3.0, ..cave(&k) };
            k.ravines = RavineConfig { rarity: ravine(&k).rarity * 2.0, ..ravine(&k) };
        }
        "swiss-cheese" => {
            k.caves = CaveConfig { rarity: cave(&k).rarity * 1.6, ..cave(&k) };
            let mut c = ExtraCarver::new(ExtraKind::Caverns, deep);
            c.frequency = r_deep(2.0, 2.5);
            c.size = 5.0;
            c.min_y = if deep { 6 } else { 10 };
            c.max_y = if deep { 110 } else { 70 };
            k.extra.push(c);
        }
        "big-caverns" => {
            k.caves = CaveConfig { rarity: cave(&k).rarity * 1.5, ..cave(&k) };
            let mut c = ExtraCarver::new(ExtraKind::Caverns, deep);
            c.frequency = r_deep(0.12, 0.14);
            c.size = r_deep(20.0, 24.0);
            c.fill = Fill::Lava;
            c.fill_level = r_deep(14.0, 26.0) as i32;
            k.extra.push(c);
        }
        "long-tunnels" => {
            k.ravines = RavineConfig { rarity: ravine(&k).rarity * 0.6, ..ravine(&k) };
            let mut c = ExtraCarver::new(ExtraKind::NoiseCaves, deep);
            c.frequency = 1.4;
            c.size = 2.6;
            k.extra.push(c);
        }
        "flooded" => {
            k.liquid = Fill::Water;
            k.lava_level = r_deep(46.0, 60.0) as i32;
            let mut c = ExtraCarver::new(ExtraKind::Caverns, deep);
            c.fill = Fill::Water;
            c.fill_level = k.lava_level;
            c.frequency = 0.1;
            k.extra.push(c);
        }
        "shafts" => {
            let mut c = ExtraCarver::new(ExtraKind::Shafts, deep);
            c.frequency = 0.08;
            k.extra.push(c);
        }
        "solid" => {
            k.caves.enabled = false;
            k.ravines.enabled = false;
        }
        _ => return None,
    }
    Some(k)
}

/// The ids of the presets, vanilla first.
pub fn cave_preset_ids() -> impl Iterator<Item = &'static str> {
    CAVE_PRESETS.iter().map(|p| p.id)
}

/// Which preset a carver config is (exactly), if any: the Studio shows its name in the dropdown.
pub fn matching_cave_preset(k: &CarverConfig, deep: bool) -> Option<&'static str> {
    cave_preset_ids().find(|id| apply_cave_preset(k, id, deep).is_some_and(|p| &p == k))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_vanilla_preset_is_the_default_and_every_preset_resolves() {
        let d = CarverConfig::default();
        assert_eq!(apply_cave_preset(&d, "vanilla", false).unwrap(), d);
        let dd = crate::types::DeepConfig::default().carvers;
        assert_eq!(apply_cave_preset(&dd, "vanilla", true).unwrap(), dd);
        for p in CAVE_PRESETS {
            assert!(apply_cave_preset(&d, p.id, false).is_some(), "{}", p.id);
            assert!(apply_cave_preset(&dd, p.id, true).is_some(), "{}", p.id);
        }
        assert!(apply_cave_preset(&d, "nope", false).is_none());
    }

    #[test]
    fn presets_are_recognised_and_apply_is_idempotent() {
        let d = CarverConfig::default();
        for p in CAVE_PRESETS {
            let k = apply_cave_preset(&d, p.id, false).unwrap();
            assert_eq!(matching_cave_preset(&k, false), Some(p.id));
            assert_eq!(apply_cave_preset(&k, p.id, false).unwrap(), k);
        }
        let mut k = apply_cave_preset(&d, "big-caverns", false).unwrap();
        k.extra[0].size += 1.0;
        assert_eq!(matching_cave_preset(&k, false), None);
    }

    #[test]
    fn reach_covers_the_shapes() {
        assert_eq!(ExtraCarver::new(ExtraKind::NoiseCaves, false).reach_chunks(), 0);
        assert!(ExtraCarver::new(ExtraKind::Caverns, false).reach_chunks() >= 2);
        let mut big = ExtraCarver::new(ExtraKind::Caverns, false);
        big.size = 40.0;
        assert!(big.reach_chunks() as f64 * 16.0 >= 40.0 * 1.3 * 1.3);
    }
}
