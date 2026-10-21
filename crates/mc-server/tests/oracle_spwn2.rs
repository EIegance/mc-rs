//! Differential test (SPWN2; oracle/golden/worldspwn2.golden, ScenarioSpwn2): spawners naming a golem, a wither and the TNT, hopper and
//! spawner minecarts, in two rooms out of the player's reach. West, no entry: the mobs are initialized and added, the carts constructed
//! and never added; east, an empty SpawnData: each entity is read back from the entry and added. Every tick's packets and every
//! entity's state match the original's. Each kind was in the world during the run (silent spawners would pass otherwise). Bats are not
//! in this test: a bat's spawn is not yet byte-identical (the port panics on a bat spawner).

#[allow(dead_code)]
mod common;
mod stage;

use mc_core::entity::Entity;
use std::collections::BTreeSet;

#[test]
fn spwn2_matches_oracle() {
    let mut kinds: BTreeSet<String> = BTreeSet::new();
    stage::run_stage("worldspwn2.golden", 300, "spwn2", |run, _t| {
        for e in run.server.world.entity_map.values() {
            match e {
                Entity::PathMob(m) if !m.base.removed => {
                    kinds.insert(format!("{:?}", m.kind));
                }
                Entity::Minecart(m) if !m.base.removed => {
                    kinds.insert(format!("cart{}", m.variant));
                }
                _ => {}
            }
        }
    });
    for want in ["IronGolem", "Wither", "cart3", "cart4", "cart5"] {
        assert!(kinds.contains(want), "no {want} was ever in the world: the spawner did not spawn ({kinds:?})");
    }
}
