//! VOX barracks (alpha 2, package E2): a covered room with a guard post and enough beds; billeting of guards by rank. E0 moved the alpha-1 4-beds check here
//! unchanged and added the dawn slot; E2 fills it (`docs/extensions/villagers/ALPHA2.md` E2).

use super::*;

impl World {
    /// Whether 4 or more beds stand within 10 blocks of the post (the alpha-1 barracks).
    pub(in crate::world) fn vox_barracks(&mut self, post: [i32; 3]) -> bool {
        self.vox_poi_near(post[0], post[1], post[2], 10, 6, |id| id == 26).len() >= 4
    }

    /// The village dawn slot of the barracks (E2; runs when `vox_guards` is on): scans the village's barracks (sets `barracks_beds`), billets the guards by
    /// rank, merit and age (`guard.billet`).
    pub(in crate::world) fn vox_barracks_dawn(&mut self, _cfg: &std::sync::Arc<VoxConfig>, _vi: usize, _day: i64) {}
}
