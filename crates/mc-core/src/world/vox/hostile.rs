//! VOX hostile villages (alpha 2, package E5, `vox_hostile`): bandits, the vault, conquest.
//! E0 holds the hook signatures; the bodies are empty until E5 (`docs/extensions/villagers/ALPHA2.md` E5). Pure rules go in `vox_ext/hostile.rs`.

use super::*;
use crate::entity::{GoalSelector, TargetSelector};

impl World {
    /// The village dawn slot (E5; runs when `vox_hostile` is on): conquest check for villages whose bandit guards are all dead (unloaded ones count), the pending surrenders.
    pub(in crate::world) fn vox_hostile_dawn(&mut self, _cfg: &std::sync::Arc<VoxConfig>, _vi: usize, _day: i64) {}

    /// A player right-clicked a villager (hook of `player_interact_entity`, only with the overhaul on): true when a bandit takes the click (no trade, angry particles;
    /// weakness + golden apple turns it passive) and the vanilla trade must not open.
    pub(in crate::world) fn vox_hostile_on_interact(&mut self, _p: &mut crate::entity::PlayerEntity, _target: u64, _held: Option<i32>) -> bool {
        false
    }

    /// Gives a bandit its melee attack and its player target goal (hook next to `vox_ensure_guard`, `vox_hostile` on).
    pub(in crate::world) fn vox_ensure_bandit(&self, _g: &mut GoalSelector, _ts: &mut TargetSelector, _ax: &AnimalCtx) {}
}
