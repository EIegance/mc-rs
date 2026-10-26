//! Dynamic Mob Difficulty (an extension, not vanilla; default off): docs/extensions/dynamic-mob-difficulty-design.md.
//! Pure functions and plain data, no world access and no I/O in `config` / `curve`; core stays bug-for-bug 1.6.4 and nothing
//! here is reached with the extension off (`World.dmd` is `None`).
//! DMD-1: the configuration (`config`), the curves and unlock levels (`curve`) and the world runtime (`state`).
//! DMD-2: the bonuses are attached to mobs as attribute modifiers with the fixed UUIDs below (`world/dmd.rs`).

pub mod aim;
pub mod config;
pub mod curve;
pub mod state;

pub use config::{ConfigError, DmdConfig, KeyDoc, Parsed, KEYS, MOBS};
pub use curve::{bonus, Curve, Unlocks};
pub use state::{DmdMobState, DmdWorld, LeapState, MAX_ROUTE};

/// The three modifier UUIDs (design 2.2) as `(most, least)` significant bits.
pub const SPEED_UUID: (i64, i64) = (0xa5d8_86f6_914a_446e_u64 as i64, 0xa56c_82a3_feb9_d70c_u64 as i64);
pub const DAMAGE_UUID: (i64, i64) = (0x3643_8da1_fbc6_49af_u64 as i64, 0x805b_9a28_9ca3_6936_u64 as i64);
pub const FOLLOW_UUID: (i64, i64) = (0x6fc2_1252_8ea0_4a81_u64 as i64, 0xa21c_b932_5e9d_0d13_u64 as i64);
pub const SPEED_NAME: &str = "DMD speed bonus";
pub const DAMAGE_NAME: &str = "DMD damage bonus";
pub const FOLLOW_NAME: &str = "DMD detection bonus";

/// The index into [`MOBS`] of a kind the system can scale (a skeleton of type 1 is the wither skeleton), `None` for every other mob.
pub fn mob_index(kind: crate::entity::MobKind, skeleton_type: i32) -> Option<u8> {
    use crate::entity::MobKind as K;
    Some(match kind {
        K::Zombie => 0,
        K::Skeleton if skeleton_type == 1 => 2,
        K::Skeleton => 1,
        K::Creeper => 3,
        K::Witch => 4,
        K::Spider => 5,
        K::CaveSpider => 6,
        K::Silverfish => 7,
        K::ZombiePigman => 8,
        K::Blaze => 9,
        K::Enderman => 10,
        _ => return None,
    })
}

/// Does the kind at `index` in [`MOBS`] melee with its attack-damage attribute (the damage modifier applies)?
pub fn melee_scaled(index: u8) -> bool {
    !matches!(index, 1 | 3 | 4)
}

/// Does the kind at `index` in [`MOBS`] use the new goal-selector AI (the follow-range modifier applies)?
pub fn new_ai(index: u8) -> bool {
    index <= 4
}
