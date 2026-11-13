//! VOX cleric magic (alpha 2, package E2): day defence splashes and the night support of a patrol (`vox_cleric_magic`, `docs/extensions/villagers/ALPHA2.md` E2).
//! E0 holds the hook signatures; the bodies are empty until E2.

use super::super::ai::Navigation;
use super::*;

impl World {
    /// Every tick of a cleric villager while `vox_cleric_magic` is on (called from `vox_villager_tick`): the day splashes (slowness / weakness / regeneration)
    /// and, at night, the support splashes of its patrol. Cooldowns live in `VoxWorld.rt.cleric_cd`.
    pub(in crate::world) fn vox_cleric_tick(&mut self, _cfg: &std::sync::Arc<VoxConfig>, _e: &EntityBase, _l: &mut LivingBase, _ax: &mut AnimalCtx) {}

    /// The schedule override of a night cleric (called from `vox_override_pick`; needs `vox_patrols` and `vox_cleric_magic`): `Some((PHASE_SUPPORT, anchor))` when
    /// it walks with a patrol tonight (the anchor must stay stable while it does: the goal restarts when the target changes; follow the leader in the tick).
    pub(in crate::world) fn vox_cleric_support_pick(&mut self, _cfg: &VoxConfig, _v: &VoxVillager, _ax: &AnimalCtx, _tod: i32) -> Option<(u8, (i32, i32, i32))> {
        None
    }

    /// The goal tick of `PHASE_SUPPORT` (`spot` and `timer` are the goal's two scratch fields).
    #[allow(clippy::too_many_arguments)]
    pub(in crate::world) fn vox_cleric_support_tick(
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
