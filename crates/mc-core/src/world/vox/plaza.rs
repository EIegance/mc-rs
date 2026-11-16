//! VOX meeting area (alpha 5, A5-4; ALPHA5 1.1). A5-0 holds the contract only: the runtime type, the dawn hook and the `PHASE_PLAZA` goal tick, all empty. The area is the
//! open walkable ground within `plaza.radius` of the heart block (`vox_ext::work::in_plaza_range`), flooded at the village's dawn slot and never saved.

use super::super::ai::Navigation;
use super::*;

/// The meeting area of one village (runtime only; `VoxRuntime.plazas`, by village id).
#[derive(Clone, Debug, Default)]
pub struct Plaza {
    /// The day it was flooded (-1: never).
    pub day: i64,
    /// The standing spots (at most `plaza.max-spots`), picked by distance to the heart block, then x, then z.
    pub spots: Vec<[i32; 3]>,
    /// The two spots on the edge nearest the food roles' stations (hand-outs).
    pub stalls: Vec<[i32; 3]>,
}

impl World {
    /// The village dawn slot of the meeting area (A5-4 fills it; runs only with `vox-village-work`).
    pub(in crate::world) fn vox_plaza_dawn(&mut self, _cfg: &std::sync::Arc<VoxConfig>, _village: usize, _day: i64) {}

    /// The goal tick of `PHASE_PLAZA` (A5-4 fills it; nothing picks the phase yet).
    #[allow(clippy::too_many_arguments)]
    pub(in crate::world) fn vox_plaza_tick(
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
