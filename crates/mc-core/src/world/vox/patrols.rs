//! VOX patrol groups (alpha 2, package E1, `vox_patrols`): the dusk forming and ranking, the muster, the sectors and the coverage, the spawn refusal.
//! E0 holds the hook signatures; the bodies are empty until E1 (`docs/extensions/villagers/ALPHA2.md` E1). Pure rules go in `vox_ext/ranks.rs`.

use super::super::ai::Navigation;
use super::*;

impl World {
    /// The village dawn slot (E1; runs when `vox_patrols` is on): overtake swaps, `rank_changed`, the merit/form roll-over, clearing tonight's coverage
    /// (`VoxWorld.rt.covered_chunks`).
    pub(in crate::world) fn vox_patrols_dawn(&mut self, _cfg: &std::sync::Arc<VoxConfig>, _vi: usize, _day: i64) {}

    /// Called once per village when the time of day passes `patrol.muster-start` (12000): the patrols form up. Only with `vox_patrols`.
    pub(in crate::world) fn vox_patrols_muster(&mut self, _cfg: &std::sync::Arc<VoxConfig>, _vi: usize) {}

    /// Called once per village when the time of day passes `guard.patrol-start` (13000): sectors are assigned, `coverage` set, the band's chunks flagged. Only with `vox_patrols`.
    pub(in crate::world) fn vox_patrols_dusk(&mut self, _cfg: &std::sync::Arc<VoxConfig>, _vi: usize) {}

    /// The spawner asks before a hostile spawn attempt at a position: true refuses it (hash of the position and the world time, never the world `Random`).
    /// Must stay a cheap `false` when nothing is flagged (`rt.covered_chunks` empty).
    pub(in crate::world) fn vox_patrols_spawn_refused(&self, _x: i32, _y: i32, _z: i32) -> bool {
        false
    }

    /// The goal tick of `PHASE_MUSTER` (walk to the bell, line up behind the Centurion; `spot` and `timer` are the goal's scratch fields).
    #[allow(clippy::too_many_arguments)]
    pub(in crate::world) fn vox_muster_tick(
        &mut self,
        _cfg: &VoxConfig,
        _e: &EntityBase,
        _l: &mut LivingBase,
        _nav: &mut Navigation,
        _ax: &mut AnimalCtx,
        _target: (i32, i32, i32),
        _spot: &mut Option<(i32, i32, i32)>,
        _timer: &mut i32,
    ) {
    }
}
