//! VOX village tiers (alpha 2, package E4, `vox_village_life`): Hamlet / Village / Town / City, the title to nearby players.
//! E0 holds the hook signature; the body is empty until E4 (`docs/extensions/villagers/ALPHA2.md` E4).

use super::*;

impl World {
    /// The village dawn slot (E4; runs when `vox_village_life` is on): recomputes `tier` from adults, `professions`, `happiness`, the Ledger and the patrols (down only after
    /// `tier.down-dawns` dawns below), and queues a Title for players within 64 blocks on a tier-up (`VoxWorld.rt.titles`, drained by the server).
    pub(in crate::world) fn vox_tiers_dawn(&mut self, _cfg: &std::sync::Arc<VoxConfig>, _vi: usize, _day: i64) {}
}
