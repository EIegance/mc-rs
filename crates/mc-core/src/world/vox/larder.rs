//! VOX bell chest (alpha 2, package E3, `vox_village_life`): the chest or barrel near the bell, deposits at the end of work, eating at the meal.
//! E0 holds the hook signatures; the bodies are empty until E3 (`docs/extensions/villagers/ALPHA2.md` E3). The alpha-1 chest search lives in `food.rs`.

use super::super::ai::Navigation;
use super::*;

impl World {
    /// The village dawn slot (E3; runs when `vox_village_life` is on): finds up to `chest.max` bell chests (a 17x7x17 scan in the sliced dawn job) and stores
    /// them in `bell_chests`, counts `bell_food` / `bell_food_kinds`.
    pub(in crate::world) fn vox_larder_dawn(&mut self, _cfg: &std::sync::Arc<VoxConfig>, _vi: usize, _day: i64) {}

    /// The schedule override for walking to the bell chest (deposit at 9000, eat at the meal); `Some((PHASE_CHEST, chest))`.
    pub(in crate::world) fn vox_chest_pick(&mut self, _cfg: &VoxConfig, _v: &VoxVillager, _ax: &AnimalCtx, _tod: i32) -> Option<(u8, (i32, i32, i32))> {
        None
    }

    /// The goal tick of `PHASE_CHEST` (`spot` and `timer` are the goal's scratch fields).
    #[allow(clippy::too_many_arguments)]
    pub(in crate::world) fn vox_chest_tick(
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
