//! VOX farming like 1.14 (alpha 5, A5-5; ALPHA5 1.4). A5-0 holds the contract only: the runtime type, the dawn hook and the `PHASE_FARM` goal tick, all empty. Today's farmer
//! work stays in `schedule.rs` (`vox_farm_tick`) until A5-5 moves it here.

use super::super::ai::Navigation;
use super::*;

/// The farmland a farmer remembers from the dawn scan (runtime only; `VoxRuntime.fields`, by villager entity id).
#[derive(Clone, Debug, Default)]
pub struct Fields {
    /// Up to `farm.max-cells` farmland cells.
    pub cells: Vec<[i32; 3]>,
    /// The next cell to check (`farm.cells-per-check` at a time).
    pub cursor: usize,
}

impl World {
    /// The dawn slot of the field lists (A5-5 fills it; runs only with `vox-village-work`).
    pub(in crate::world) fn vox_fields_dawn(&mut self, _cfg: &std::sync::Arc<VoxConfig>, _village: usize, _day: i64) {}

    /// The goal tick of `PHASE_FARM` (A5-5 fills it; nothing picks the phase yet).
    #[allow(clippy::too_many_arguments)]
    pub(in crate::world) fn vox_farm_goal_tick(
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
