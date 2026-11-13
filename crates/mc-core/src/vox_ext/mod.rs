//! VOX, the Balanced Villager Overhaul (an extension, not vanilla; the master switch `villager-overhaul`, default on). Design and build plan:
//! `docs/extensions/villagers/PLAN.md`. Pure data and rules here (the config, the types; the rules of WP-A follow); `world/vox/` applies them to
//! a world. With the extension off `World.vox` is `None` and nothing in here is reached.

pub mod books;
pub mod config;
pub mod happiness;
pub mod levels;
pub mod needs;
pub mod prof;
pub mod trades;
pub mod ledger;
pub mod types;
pub mod view;

pub use config::{VoxConfig, VoxParts};
pub use types::{Mourning, Kingdom, KingdomId, Need, NeedReport, NeedState, Prof, VoxOffer, VoxVillage, VoxVillager};

use std::sync::Arc;

/// One point of interest the index lists: a bed head, a bell or a workstation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Poi {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub id: u16,
}

/// The POI index (plan section 3): per-chunk lists, built lazily on the first query, kept up to date by the block-change hook, never saved.
#[derive(Clone, Debug, Default)]
pub struct PoiIndex {
    pub chunks: std::collections::HashMap<(i32, i32), Vec<Poi>>,
}

/// The world's VOX runtime (`World.vox`): the parameters and the villages' VOX records. `None` on the world is vanilla.
#[derive(Clone, Debug)]
pub struct VoxWorld {
    pub cfg: Arc<VoxConfig>,
    pub villages: Vec<VoxVillage>,
    pub kingdoms: Vec<Kingdom>,
    /// The POI index (runtime).
    pub poi: PoiIndex,
    /// The last `Vox` of each villager the AI ran (by network id), so a death can hand it to the zombie villager it becomes (runtime).
    pub snap: std::collections::HashMap<i32, Arc<VoxVillager>>,
    /// The `Vox` of a villager that just died (network id, state, village record index): the zombie that replaces it takes it.
    pub dead: Option<(i32, Arc<VoxVillager>)>,
    /// The world day last seen, and the day a time jump over a night was seen on (sleeping through the night counts as slept).
    pub last_day_time: i64,
    pub skipped_night_day: i64,
    /// The next village-level pass (world time), and the day of the last daily pass.
    pub next_pass: i64,
    pub last_pass_day: i64,
    /// Monsters killed by a mob since its last tick (by entity id): a guard's morale reads and clears its entry.
    pub kills: std::collections::HashMap<u64, i32>,
    /// The chest found near a bell (by bell position): (day looked, chest).
    pub chests: std::collections::HashMap<[i32; 3], (i64, Option<[i32; 3]>)>,
}

impl VoxWorld {
    pub fn new(cfg: Arc<VoxConfig>) -> Self {
        VoxWorld {
            cfg,
            villages: Vec::new(),
            kingdoms: Vec::new(),
            poi: PoiIndex::default(),
            snap: Default::default(),
            dead: None,
            last_day_time: 0,
            skipped_night_day: -1,
            next_pass: 0,
            last_pass_day: -1,
            kills: Default::default(),
            chests: Default::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_profession_table_matches_the_plan() {
        for p in Prof::ALL {
            assert_eq!(Prof::from_id(p.id()), Some(p));
        }
        // ids 0..=15 are the plan's table in order; 16 is kept for the alpha-2 bandit; the Consul is 17
        for i in 0..16u8 {
            assert_eq!(Prof::ALL[i as usize].id(), i);
        }
        assert_eq!((Prof::from_id(16), Prof::from_id(17), Prof::from_id(18)), (None, Some(Prof::Consul), None));
        assert_eq!(Prof::Consul.workstation(), Some(218));
        assert_eq!(Prof::Librarian.workstation(), Some(116));
        assert_eq!((Prof::Butcher.workstation(), Prof::Mason.workstation()), (Some(209), Some(200)));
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
