//! VOX world runtime, WP-C1 (`docs/extensions/villagers/PLAN.md` section 4): the POI index and claims, the dawn evaluation of needs, levels and the bi-daily
//! cycle, the schedule goal (work, gather, meal, sleep), the farmer's harvest, food sharing and the bell chest, 1.14 breeding, moving house, pens,
//! mourning, the zombie villager that keeps and gets back its record, the `Vox` NBT and `mcrs_villages.dat`. Pure rules: `rules.rs`.
//!
//! Every entry starts with `self.vox` (the master switch): `None` is the 1.6.4 code, no extra Random draw. Guards (WP-C2) are not here.

// (`VoxVillager` holds item stacks, whose NBT tags use `Cell`s; the world is single-threaded, so the shared record is an `Arc` for its cheap clone)
#![allow(clippy::arc_with_non_send_sync)]

pub mod adopt;
pub mod attend; // VOX places P4
pub mod barracks;
pub mod beats;
pub mod bell;
pub mod clerics;
pub mod clothing;
pub mod combat; // VOX-COMBAT
pub mod board; // VOX-FIGHT-RB23
pub mod day;
pub mod detour;
pub mod archers;
pub mod deliver;
pub mod duty;
pub mod errand;
pub mod eval;
pub mod events;
pub mod farm;
pub mod fisher;
pub mod fletcher;
pub mod food;
pub mod gates;
pub mod gear;
pub mod guards;
pub mod hostile;
/// K1/K2 (children): aging, the child's meal, the birth's bed room, the trade at grow-up.
pub mod kids;
/// K3 (children): the play.
pub mod kids_play;
pub mod larder;
pub mod menace; // VOX-GUARD-DEFEND-2
pub mod minions; // VOX-CLERIC-SUMMON
pub mod vantage; // VOX-GUARD-TACTICS
pub mod moments;
pub mod moving;
pub mod nbt;
pub mod patrols;
pub mod pens;
pub mod places;
pub mod places_slots; // VOX places P5
pub mod plaza;
pub mod poi;
pub mod rules;
pub mod scaffold;
pub mod scan;
pub mod schedule;
pub mod shifts;
pub mod show;
pub mod sleep;
pub mod stand;
pub mod stores;
pub mod tactics; // VOX-TACTICS hook
pub mod threat;
pub mod tiers;
pub mod village_data;
pub mod walk;
pub mod warden; // VOX-DOOR-WARDEN
pub mod rally; // VOX-RALLY
#[cfg(test)]
mod a5_audit_tests;
#[cfg(test)]
mod audit1115_tests;
#[cfg(test)]
mod balance_report;
#[cfg(test)]
mod soak_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod walk_tests;
#[cfg(test)]
mod bed_pose_tests;
#[cfg(test)]
mod scaffold_tests;
#[cfg(test)]
mod beats_tests;
#[cfg(test)]
mod free_time_tests;
#[cfg(test)]
mod daily_life_tests;
#[cfg(test)]
mod moments_tests;
#[cfg(test)]
mod duty_tests;
#[cfg(test)]
mod chain_tests;
#[cfg(test)]
mod fletcher_tests;
#[cfg(test)]
mod guard_fix_tests;
#[cfg(test)]
mod shift_tests;
#[cfg(test)]
mod combat_tests;
#[cfg(test)]
mod defend_tests;
#[cfg(test)]
mod fight_bench_tests;
#[cfg(test)]
mod menace_tests;
#[cfg(test)]
mod warden_tests; // VOX-DOOR-WARDEN, VOX-RALLY
#[cfg(test)]
mod vantage_tests;
#[cfg(test)]
mod fight3_tests;
#[cfg(test)]
mod fight_rb1_tests;
#[cfg(test)]
mod fight_polish_tests;
#[cfg(test)]
mod fuse_trade_tests;
#[cfg(test)]
mod menace_scene_tests;
#[cfg(test)]
mod fisher_tests;
#[cfg(test)]
mod doors_tests;
#[cfg(test)]
mod balcony_tests;
#[cfg(test)]
mod intent_tests;
#[cfg(test)]
mod p2_tests;
#[cfg(test)]
mod h2_tests;
#[cfg(test)]
mod kids_tests;
#[cfg(test)]
mod stand_tests;
#[cfg(test)]
mod minions_tests;

/// What the per-villager dawn slots (moving, pens, clothing, the guard's morale and gear) read: filled by `vox_dawn_eval` (alpha 2 contract).
pub(in crate::world) struct DawnV<'a> {
    pub cfg: &'a std::sync::Arc<VoxConfig>,
    /// The entity id.
    pub id: u64,
    /// The villager's cell.
    pub at: (i32, i32, i32),
    /// The index of its VOX village record, if it has one.
    pub village: Option<usize>,
    /// The day number of this dawn.
    pub day: i64,
    /// The needs report of this dawn (the new one).
    pub report: &'a [NeedReport],
    /// Its profession and job site, when it has both and is not a nitwit.
    pub role: Option<(Prof, [i32; 3])>,
    /// The night does not cost a guard morale (it was slept through, or nothing spawns).
    pub free_night: bool,
}

/// A shared `Vox` record.
pub fn share(v: VoxVillager) -> std::sync::Arc<VoxVillager> {
    std::sync::Arc::new(v)
}

pub(super) use super::mobs::AnimalCtx;
pub(super) use super::*;
pub(super) use crate::entity::{Aabb, Entity, EntityBase, LivingBase, MobKind};
pub(super) use crate::item::ItemStack;
pub(super) use crate::math_helper::floor_d;
pub(super) use crate::vox_ext::{Need, NeedReport, NeedState, Prof, VoxConfig, VoxVillage, VoxVillager};
pub(super) use super::entities::section_class;
