//! VOX world runtime, WP-C1 (`docs/extensions/villagers/PLAN.md` section 4): the POI index and claims, the dawn evaluation of needs, levels and the bi-daily
//! cycle, the schedule goal (work, gather, meal, sleep), the farmer's harvest, food sharing and the bell chest, 1.14 breeding, moving house, pens,
//! mourning, the zombie villager that keeps and gets back its record, the `Vox` NBT and `mcrs_villages.dat`. Pure rules: `rules.rs`.
//!
//! Every entry starts with `self.vox` (the master switch): `None` is the 1.6.4 code, no extra Random draw. Guards (WP-C2) are not here.

pub mod eval;
pub mod food;
pub mod nbt;
pub mod poi;
pub mod rules;
pub mod scan;
pub mod schedule;
pub mod village_data;
#[cfg(test)]
mod tests;

pub(super) use super::mobs::AnimalCtx;
pub(super) use super::*;
pub(super) use crate::entity::{Aabb, Entity, EntityBase, LivingBase, MobKind};
pub(super) use crate::item::ItemStack;
pub(super) use crate::math_helper::floor_d;
pub(super) use crate::vox_ext::{Need, NeedReport, NeedState, Prof, VoxConfig, VoxVillage, VoxVillager};
pub(super) use super::entities::section_class;
