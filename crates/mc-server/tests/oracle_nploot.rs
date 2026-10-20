//! Differential test (NP2b, oracle/golden/worldnploot.golden, ScenarioNploot): zombies and skeletons that pick up loot. Armour of every
//! tier, swords, a pumpkin, a stick and a bow dropped at their feet; the better piece replaces the held one (the old stack dropped on a
//! roll), a skeleton that takes a weapon switches between the bow's ranged attack goal and the melee one (`updateAttackType`), also while
//! its attack goal runs. The packets of the player and every entity's state match the original's.

mod common;
mod stage;

use mc_core::entity::{Entity, MobKind};

#[test]
fn nploot_matches_oracle() {
    let mut switched = false;
    let mut last: Vec<(u64, bool)> = Vec::new();
    stage::run_stage("worldnploot.golden", 300, "nploot", |run, t| {
        let mut now = Vec::new();
        for (id, e) in run.server.world.entity_map.iter() {
            if let Entity::PathMob(m) = e {
                if m.kind == MobKind::Skeleton && !m.base.removed {
                    let bow = m.living.equipment[0].as_ref().is_some_and(|s| s.id == 261);
                    if last.iter().any(|(i, b)| i == id && *b != bow) {
                        switched = true;
                    }
                    now.push((*id, bow));
                }
            }
        }
        last = now;
        if t == 300 {
            assert!(switched, "a skeleton changed its weapon");
            eprintln!("nploot: 300 ticks identical, a skeleton switched weapon");
        }
    });
}
