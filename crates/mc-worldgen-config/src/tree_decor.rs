//! Decorations of a custom tree (World Studio, slice TREES-T1): vines, cocoa pods, mushrooms, a snow cap, fallen leaves and logs, and a different
//! block at the foot. They apply to **every** base (the free-form shape too) and are added after the tree grew, from a `JavaRandom` of their own
//! (seeded from the state of the decorator's random, which draws nothing), so with decorations on the tree and everything drawn after it stay vanilla.
//!
//! The generator is `mc-core/src/tree_decor.rs`. Every decoration is a group that is absent (off) or present; each number inside has a documented
//! default that never changes (the Studio writes every number when it switches a decoration on). Unknown keys are refused. Only 1.6.4 blocks
//! and the backport blocks are used (the base block is checked against the generator's block list).

use serde::{Deserialize, Serialize};

use crate::custom_trees::BlockState;

/// Vines on the trunk and hanging from the leaves.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VineDecor {
    /// The chance that a free side of an upright log gets a vine (0 to 1; 0.3).
    #[serde(default = "d_vine_trunk")]
    pub trunk: f64,
    /// The chance that a free side of a leaf starts a hanging vine (0 to 1; 0.15).
    #[serde(default = "d_vine_leaves")]
    pub leaves: f64,
    /// The longest hanging vine, in blocks (1 to 10; 4).
    #[serde(default = "d_vine_length")]
    pub length: i32,
}

fn d_vine_trunk() -> f64 {
    0.3
}
fn d_vine_leaves() -> f64 {
    0.15
}
fn d_vine_length() -> i32 {
    4
}

impl Default for VineDecor {
    fn default() -> Self {
        Self { trunk: d_vine_trunk(), leaves: d_vine_leaves(), length: d_vine_length() }
    }
}

/// Cocoa pods on jungle logs (log 17 with metadata 3 or the jungle species).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CocoaDecor {
    /// The chance that a free side of an upright jungle log gets a pod (0 to 1; 0.2). At most 6 pods per tree.
    #[serde(default = "d_cocoa_chance")]
    pub chance: f64,
}

fn d_cocoa_chance() -> f64 {
    0.2
}

impl Default for CocoaDecor {
    fn default() -> Self {
        Self { chance: d_cocoa_chance() }
    }
}

/// Which mushroom.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MushroomKind {
    Brown,
    Red,
    /// A coin toss per mushroom.
    Both,
}

impl MushroomKind {
    pub const ALL: [MushroomKind; 3] = [MushroomKind::Brown, MushroomKind::Red, MushroomKind::Both];

    pub fn id(self) -> &'static str {
        match self {
            MushroomKind::Brown => "brown",
            MushroomKind::Red => "red",
            MushroomKind::Both => "both",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            MushroomKind::Brown => "Brown",
            MushroomKind::Red => "Red",
            MushroomKind::Both => "Brown and red",
        }
    }
}

/// Where the mushrooms grow.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MushroomSpot {
    /// Small mushrooms on the ground within 2 blocks of the trunk.
    Base,
    /// Shelf-like mushroom blocks against the lower trunk.
    Trunk,
    Both,
}

impl MushroomSpot {
    pub const ALL: [MushroomSpot; 3] = [MushroomSpot::Base, MushroomSpot::Trunk, MushroomSpot::Both];

    pub fn id(self) -> &'static str {
        match self {
            MushroomSpot::Base => "base",
            MushroomSpot::Trunk => "trunk",
            MushroomSpot::Both => "both",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            MushroomSpot::Base => "At the base",
            MushroomSpot::Trunk => "On the trunk",
            MushroomSpot::Both => "Base and trunk",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MushroomDecor {
    /// The chance per candidate spot (0 to 1; 0.3). At most 6 on the ground and 4 on the trunk.
    #[serde(default = "d_mush_chance")]
    pub chance: f64,
    #[serde(default = "d_mush_kind")]
    pub kind: MushroomKind,
    #[serde(default = "d_mush_at")]
    pub at: MushroomSpot,
}

fn d_mush_chance() -> f64 {
    0.3
}
fn d_mush_kind() -> MushroomKind {
    MushroomKind::Both
}
fn d_mush_at() -> MushroomSpot {
    MushroomSpot::Base
}

impl Default for MushroomDecor {
    fn default() -> Self {
        Self { chance: d_mush_chance(), kind: d_mush_kind(), at: d_mush_at() }
    }
}

/// When the snow cap grows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnowMode {
    /// Only where the biome is cold enough for snow to fall (temperature 0.15 or less).
    Cold,
    Always,
}

impl SnowMode {
    pub const ALL: [SnowMode; 2] = [SnowMode::Cold, SnowMode::Always];

    pub fn id(self) -> &'static str {
        match self {
            SnowMode::Cold => "cold",
            SnowMode::Always => "always",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SnowMode::Cold => "In cold biomes",
            SnowMode::Always => "Always",
        }
    }
}

/// A snow layer on the top leaves.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnowDecor {
    #[serde(default = "d_snow_mode")]
    pub mode: SnowMode,
    /// The chance per top leaf (0 to 1; 1).
    #[serde(default = "d_snow_chance")]
    pub chance: f64,
}

fn d_snow_mode() -> SnowMode {
    SnowMode::Cold
}
fn d_snow_chance() -> f64 {
    1.0
}

impl Default for SnowDecor {
    fn default() -> Self {
        Self { mode: d_snow_mode(), chance: d_snow_chance() }
    }
}

/// Leaf blocks lying on the ground around the tree (they carry the no-decay bit).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FallenLeaves {
    /// The chance per ground cell (0 to 1; 0.4).
    #[serde(default = "d_leaves_chance")]
    pub chance: f64,
    /// How far from the trunk, in blocks (1 to 6; 3).
    #[serde(default = "d_leaves_radius")]
    pub radius: i32,
}

fn d_leaves_chance() -> f64 {
    0.4
}
fn d_leaves_radius() -> i32 {
    3
}

impl Default for FallenLeaves {
    fn default() -> Self {
        Self { chance: d_leaves_chance(), radius: d_leaves_radius() }
    }
}

/// Logs of the tree's own block lying on the ground (2 or 3 long).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FallenLogs {
    /// How many logs may fall (1 to 4; 1).
    #[serde(default = "d_logs_count")]
    pub count: i32,
    /// The chance that each of them does (0 to 1; 0.7).
    #[serde(default = "d_logs_chance")]
    pub chance: f64,
}

fn d_logs_count() -> i32 {
    1
}
fn d_logs_chance() -> f64 {
    0.7
}

impl Default for FallenLogs {
    fn default() -> Self {
        Self { count: d_logs_count(), chance: d_logs_chance() }
    }
}

/// Mossy cobblestone, or another block, in the ground at the foot of the trunk.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BaseBlock {
    /// The block (mossy cobblestone, 48).
    #[serde(default = "d_base_block")]
    pub block: BlockState,
    /// How far it spreads from the trunk, in blocks (0 to 3; 1): the ground under the trunk always changes.
    #[serde(default = "d_base_radius")]
    pub radius: i32,
    /// The chance per ground cell of the ring around the trunk (0 to 1; 0.6).
    #[serde(default = "d_base_chance")]
    pub chance: f64,
}

fn d_base_block() -> BlockState {
    BlockState { id: 48, meta: 0 }
}
fn d_base_radius() -> i32 {
    1
}
fn d_base_chance() -> f64 {
    0.6
}

impl Default for BaseBlock {
    fn default() -> Self {
        Self { block: d_base_block(), radius: d_base_radius(), chance: d_base_chance() }
    }
}

/// The decorations of one custom tree. Absent group = off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TreeDecor {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vines: Option<VineDecor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cocoa: Option<CocoaDecor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mushrooms: Option<MushroomDecor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snow: Option<SnowDecor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallen_leaves: Option<FallenLeaves>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallen_logs: Option<FallenLogs>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_block: Option<BaseBlock>,
}

impl TreeDecor {
    /// True when at least one decoration is on.
    pub fn any(&self) -> bool {
        self.vines.is_some()
            || self.cocoa.is_some()
            || self.mushrooms.is_some()
            || self.snow.is_some()
            || self.fallen_leaves.is_some()
            || self.fallen_logs.is_some()
            || self.base_block.is_some()
    }

    /// Everything wrong with the numbers: `(field, message)` pairs, the field relative to the decorations. The base block's id is checked by the
    /// caller.
    pub fn problems(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        let mut chance = |f: &str, v: f64| {
            if !v.is_finite() || !(0.0..=1.0).contains(&v) {
                out.push((f.to_string(), format!("a chance is between 0 and 1 (got {v})")));
            }
        };
        if let Some(v) = &self.vines {
            chance("vines.trunk", v.trunk);
            chance("vines.leaves", v.leaves);
        }
        if let Some(v) = &self.cocoa {
            chance("cocoa.chance", v.chance);
        }
        if let Some(v) = &self.mushrooms {
            chance("mushrooms.chance", v.chance);
        }
        if let Some(v) = &self.snow {
            chance("snow.chance", v.chance);
        }
        if let Some(v) = &self.fallen_leaves {
            chance("fallen_leaves.chance", v.chance);
        }
        if let Some(v) = &self.fallen_logs {
            chance("fallen_logs.chance", v.chance);
        }
        if let Some(v) = &self.base_block {
            chance("base_block.chance", v.chance);
        }
        let mut int = |f: &str, v: i32, lo: i32, hi: i32| {
            if !(lo..=hi).contains(&v) {
                out.push((f.to_string(), format!("must be between {lo} and {hi} (got {v})")));
            }
        };
        if let Some(v) = &self.vines {
            int("vines.length", v.length, 1, 10);
        }
        if let Some(v) = &self.fallen_leaves {
            int("fallen_leaves.radius", v.radius, 1, 6);
        }
        if let Some(v) = &self.fallen_logs {
            int("fallen_logs.count", v.count, 1, 4);
        }
        if let Some(v) = &self.base_block {
            int("base_block.radius", v.radius, 0, 3);
            int("base_block.block.meta", v.block.meta, 0, 15);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_group_takes_the_frozen_defaults_and_unknown_keys_are_refused() {
        let d: TreeDecor = serde_json::from_str(r#"{"vines": {}, "cocoa": {}, "mushrooms": {}, "snow": {}, "fallen_leaves": {}, "fallen_logs": {}, "base_block": {}}"#).unwrap();
        assert_eq!(d.vines, Some(VineDecor { trunk: 0.3, leaves: 0.15, length: 4 }));
        assert_eq!(d.cocoa, Some(CocoaDecor { chance: 0.2 }));
        assert_eq!(d.mushrooms, Some(MushroomDecor { chance: 0.3, kind: MushroomKind::Both, at: MushroomSpot::Base }));
        assert_eq!(d.snow, Some(SnowDecor { mode: SnowMode::Cold, chance: 1.0 }));
        assert_eq!(d.fallen_leaves, Some(FallenLeaves { chance: 0.4, radius: 3 }));
        assert_eq!(d.fallen_logs, Some(FallenLogs { count: 1, chance: 0.7 }));
        assert_eq!(d.base_block, Some(BaseBlock { block: BlockState { id: 48, meta: 0 }, radius: 1, chance: 0.6 }));
        assert!(d.any() && d.problems().is_empty());
        assert!(!TreeDecor::default().any());
        assert!(serde_json::from_str::<TreeDecor>(r#"{"moss": {}}"#).is_err());
        assert!(serde_json::from_str::<TreeDecor>(r#"{"vines": {"colour": 1}}"#).is_err());
    }

    #[test]
    fn numbers_out_of_range_are_named() {
        let d = TreeDecor {
            vines: Some(VineDecor { trunk: 1.5, leaves: -0.1, length: 11 }),
            fallen_logs: Some(FallenLogs { count: 0, chance: f64::NAN }),
            base_block: Some(BaseBlock { block: BlockState { id: 48, meta: 16 }, radius: 4, chance: 0.5 }),
            ..TreeDecor::default()
        };
        let bad: Vec<String> = d.problems().into_iter().map(|p| p.0).collect();
        for f in ["vines.trunk", "vines.leaves", "vines.length", "fallen_logs.count", "fallen_logs.chance", "base_block.radius", "base_block.block.meta"] {
            assert!(bad.contains(&f.to_string()), "{f} in {bad:?}");
        }
    }
}
