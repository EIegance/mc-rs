//! Differential test (COV4): spawner minecarts (`SpawnerMinecartEntity`) of three mob types within reach of a creative player, one
//! on a rail moving east (its spawns move with it), and a spawner block whose SpawnData is a chest minecart
//! (oracle/golden/worldspawncart.golden, ScenarioSpawncart). Every tick's packets and every entity's state match the original's;
//! the chunks saved at 200 and 400 match byte for byte. Each spawner kind produced entities during the run (the test would pass
//! with silent spawners otherwise).

#[allow(dead_code)]
mod common;
#[path = "common/cartsave.rs"]
mod cartsave;
mod stage;

use mc_core::entity::Entity;
use std::collections::BTreeSet;

#[test]
fn spawncart_matches_oracle() {
    let records = mc_golden::load("worldspawncart.golden");
    let saved: Vec<_> = records.iter().filter(|r| r.op == "cartchunk").cloned().collect();
    assert!(!saved.is_empty());
    let mut compared = 0;
    let mut kinds: BTreeSet<String> = BTreeSet::new();
    stage::run_stage("worldspawncart.golden", 400, "spawncart", |run, t| {
        cartsave::check(&saved, &run.server.world, t, &mut compared);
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
    assert_eq!(compared, saved.len());
    for want in ["Zombie", "Skeleton", "Pig", "cart1", "cart4"] {
        assert!(kinds.contains(want), "no {want} was ever in the world: the spawner did not spawn ({kinds:?})");
    }
}
