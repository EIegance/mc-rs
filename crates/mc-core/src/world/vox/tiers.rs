//! VOX village tiers (alpha 2, package E4, `vox_village_life`): Hamlet / Village / Town / City, the title to nearby players.
//! The thresholds and the hysteresis are pure (`vox_ext::events::{tier_raw, tier_next}`); this is the dawn slot that applies them.

use super::*;
use crate::vox_ext::events as ev;

impl World {
    /// The village dawn slot (E4; runs when `vox_village_life` is on): recomputes `tier` from adults, `professions`, `happiness`, the Ledger and the patrols (down only after
    /// `tier.down-dawns` dawns below), and queues a Title for players within 64 blocks on a tier-up (`VoxWorld.rt.titles`, drained by the server).
    pub(in crate::world) fn vox_tiers_dawn(&mut self, cfg: &std::sync::Arc<VoxConfig>, vi: usize, day: i64) {
        let Some(vox) = self.vox.as_mut() else { return };
        let Some(rec) = vox.villages.get_mut(vi) else { return };
        let input = ev::TierInput { adults: rec.adults, professions: rec.professions, happiness: rec.happiness, ledger: rec.ledger.is_some(), patrols: rec.patrols.len() as i32 };
        let (tier, low) = ev::tier_next(rec.tier, rec.tier_low, ev::tier_raw(input, cfg), cfg);
        let up = tier > rec.tier;
        // (A4-2) the chronicle: the village is now a tier (up or down)
        if tier != rec.tier && cfg.events_chronicle {
            crate::vox_ext::chronicle::push(&mut rec.chronicle, crate::vox_ext::chronicle::Row { day: day as i32, kind: crate::vox_ext::chronicle::kind::TIER, arg: tier, arg2: 0 });
        }
        (rec.tier, rec.tier_low) = (tier, low);
        if up {
            let title = (0u8, tier, rec.name.clone(), rec.center);
            vox.rt.titles.push(title);
        }
    }
}
