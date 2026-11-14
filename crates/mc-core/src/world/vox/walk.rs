//! VOX walks (alpha 3, A3-0 contract, `docs/decisions/pending/vox-alpha3-audit.md`): the one entry every VOX goal walks through. For now its body is
//! `nav_move_to`, so the behaviour is unchanged; A3-2a adds the follow-range step and the give-up.

use super::super::ai::Navigation;
use super::*;

impl World {
    /// Walks a VOX mob towards `to`. Same result as `nav_move_to` until A3-2a.
    #[allow(dead_code)] // A3-2a: the goals call it; A3-0 only adds the contract
    pub(in crate::world) fn vox_walk_to(&mut self, e: &EntityBase, l: &LivingBase, nav: &mut Navigation, to: (f64, f64, f64), speed: f64, safe_fall: i32) -> bool {
        self.nav_move_to(e, l, nav, to.0, to.1, to.2, speed, safe_fall)
    }
}
