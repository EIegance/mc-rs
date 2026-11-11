//! VOX, the Balanced Villager Overhaul (an extension, not vanilla; the master switch `villager-overhaul`, default on). Design and build plan:
//! `docs/extensions/villagers/PLAN.md`. Pure data and rules here (the config, the types; the rules of WP-A follow); `world/vox/` applies them to
//! a world. With the extension off `World.vox` is `None` and nothing in here is reached.

pub mod config;
pub mod types;

pub use config::{VoxConfig, VoxParts};
pub use types::{Need, NeedReport, NeedState, Prof, VoxOffer, VoxVillage, VoxVillager};

use std::sync::Arc;

/// The world's VOX runtime (`World.vox`): the parameters and the villages' VOX records. `None` on the world is vanilla.
#[derive(Clone, Debug)]
pub struct VoxWorld {
    pub cfg: Arc<VoxConfig>,
    pub villages: Vec<VoxVillage>,
}

impl VoxWorld {
    pub fn new(cfg: Arc<VoxConfig>) -> Self {
        VoxWorld { cfg, villages: Vec::new() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_profession_table_matches_the_plan() {
        for (i, p) in Prof::ALL.iter().enumerate() {
            assert_eq!(p.id() as usize, i);
            assert_eq!(Prof::from_id(i as u8), Some(*p));
        }
        assert_eq!(Prof::from_id(16), None);
        assert_eq!(Prof::Librarian.workstation(), Some(213));
        assert_eq!(Prof::Guard.workstation(), Some(217));
        assert_eq!(Prof::for_workstation(208), Some(Prof::Armorer));
        assert_eq!(Prof::for_workstation(1), None);
        assert_eq!((Prof::Mason.family(), Prof::Nitwit.family(), Prof::Cleric.family()), (3, 5, 2));
        // every job site is the workstation of exactly one profession
        let mut seen = std::collections::BTreeSet::new();
        for p in Prof::ALL {
            if let Some(b) = p.workstation() {
                assert!(seen.insert(b), "{p:?}");
            }
        }
    }

    #[test]
    fn a_fresh_villager_is_an_unemployed_novice() {
        let v = VoxVillager::fresh(1);
        assert_eq!((v.prof, v.level, v.family, v.version), (Prof::Unemployed, 1, 1, 1));
        assert!(v.offers.is_empty() && v.job.is_none());
    }
}
