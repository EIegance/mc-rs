//! VOX AI-2 (night doors for errands). The vanilla `RestrictOpenDoor` goal keeps a villager that stands indoors at night from opening doors; for a VOX
//! villager that has somewhere to be (its schedule goal runs: the walk to its bed, a guard's patrol, a late delivery) that shut the villager in. While the
//! errand lasts the goal neither starts nor continues (its stop gives the doors back); a villager without an errand keeps the vanilla rule, and with the
//! overhaul off nothing here runs.

use super::*;

impl World {
    /// Whether the villager is on an errand: the overhaul is on and its schedule goal runs (`VillagerState::vox_errand`, set by the goal's start and stop).
    pub(in crate::world) fn vox_errand_active(&self, ax: &AnimalCtx) -> bool {
        self.vox.is_some() && ax.vil.vox_errand
    }
}
