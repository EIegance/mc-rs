//! Per-biome mob modifiers (WG-G2, `docs/extensions/worldgen/PLAN.md` section 13): a biome (band or column) can carry a `mobs` block. A mob that
//! spawns into the biome gets attribute modifiers (fixed UUIDs, multiplied after everything else, so they stack with Dynamic Mob Difficulty), and
//! with some chance it is an elite and gets the elite numbers instead. The block is optional: a biome without it spawns vanilla mobs.

use serde::{Deserialize, Serialize};

/// The multipliers of one kind of mob (the biome's normal mobs, or its elites). 1.0 = unchanged.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields, default)]
pub struct MobScale {
    /// Times the mob's maximum health.
    #[serde(with = "crate::decimal::num")]
    pub health: f64,
    /// Times its melee attack damage (mobs without a melee attack ignore it).
    #[serde(with = "crate::decimal::num")]
    pub damage: f64,
    /// Times its movement speed.
    #[serde(with = "crate::decimal::num")]
    pub speed: f64,
    /// Times its follow range (how far it notices and hunts a target).
    #[serde(with = "crate::decimal::num")]
    pub follow_range: f64,
    /// Added knockback resistance, 0 (none added) to 1 (immune). Most mobs have 0, so this one is an amount, not a multiplier.
    #[serde(with = "crate::decimal::num")]
    pub knockback_resistance: f64,
}

impl Default for MobScale {
    fn default() -> Self {
        Self { health: 1.0, damage: 1.0, speed: 1.0, follow_range: 1.0, knockback_resistance: 0.0 }
    }
}

impl MobScale {
    /// Whether the numbers change nothing.
    pub fn is_identity(&self) -> bool {
        *self == Self::default()
    }
}

/// The `mobs` block of a biome. The first five numbers are [`MobScale`]'s (written flat: `mobs { health, damage, ... , elite { ... } }`).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields, default)]
pub struct BiomeMobs {
    #[serde(with = "crate::decimal::num")]
    pub health: f64,
    #[serde(with = "crate::decimal::num")]
    pub damage: f64,
    #[serde(with = "crate::decimal::num")]
    pub speed: f64,
    #[serde(with = "crate::decimal::num")]
    pub follow_range: f64,
    #[serde(with = "crate::decimal::num")]
    pub knockback_resistance: f64,
    /// Scales the biome's monster spawn attempts: 1 = as the world has them, 0.5 = half of the attempts go through, 2 = every attempt is made twice.
    #[serde(with = "crate::decimal::num")]
    pub spawn_weight: f64,
    /// The chance (0 to 1) that a mob spawned into the biome is an elite.
    #[serde(with = "crate::decimal::num")]
    pub elite_chance: f64,
    /// The numbers an elite has instead of the biome's own.
    pub elite: MobScale,
}

impl Default for BiomeMobs {
    fn default() -> Self {
        Self { health: 1.0, damage: 1.0, speed: 1.0, follow_range: 1.0, knockback_resistance: 0.0, spawn_weight: 1.0, elite_chance: 0.0, elite: MobScale::default() }
    }
}

impl BiomeMobs {
    /// The biome's normal-mob multipliers.
    pub fn scale(&self) -> MobScale {
        MobScale { health: self.health, damage: self.damage, speed: self.speed, follow_range: self.follow_range, knockback_resistance: self.knockback_resistance }
    }

    /// The Deep's numbers (WG-G2): stronger mobs, and one in ten is an elite.
    pub fn the_deep() -> Self {
        Self {
            health: 1.5,
            damage: 1.3,
            speed: 1.1,
            follow_range: 1.5,
            knockback_resistance: 0.0,
            spawn_weight: 1.0,
            elite_chance: 0.1,
            elite: MobScale { health: 2.5, damage: 1.8, speed: 1.2, follow_range: 1.5, knockback_resistance: 0.0 },
        }
    }

    /// Whether the block changes nothing (every multiplier 1, no elites, spawn weight 1).
    pub fn is_identity(&self) -> bool {
        self.scale().is_identity() && self.spawn_weight == 1.0 && self.elite_chance == 0.0
    }
}

/// The ranges the validator and the Studio use, as `(low, high)`.
pub const HEALTH_RANGE: (f64, f64) = (0.1, 20.0);
pub const DAMAGE_RANGE: (f64, f64) = (0.0, 20.0);
pub const SPEED_RANGE: (f64, f64) = (0.1, 4.0);
pub const FOLLOW_RANGE: (f64, f64) = (0.1, 10.0);
pub const SPAWN_WEIGHT_RANGE: (f64, f64) = (0.0, 8.0);
