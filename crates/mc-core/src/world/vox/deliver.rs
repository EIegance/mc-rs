//! VOX deliveries (alpha 5, A5-3; ALPHA5 1.3). A5-0 holds the contract only: the `PHASE_DELIVER` goal tick, empty. A carrier holds the stack it takes in `VoxVillager::carry`
//! and where it takes it in `VoxVillager::to` (both saved, so a reload loses nothing); the walk is the show, the store (`stores.rs`) is the truth.

use super::super::ai::Navigation;
use super::*;

impl World {
    /// The goal tick of `PHASE_DELIVER` (A5-3 fills it; nothing picks the phase yet).
    #[allow(clippy::too_many_arguments)]
    pub(in crate::world) fn vox_deliver_tick(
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
