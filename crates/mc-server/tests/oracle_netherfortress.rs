//! Differential test (D158): natural spawning in the Nether next to a fortress (world seed 49). The player stands in a glass box
//! 30 ticks after the arrival and mob spawning is switched on: the spawner's entries inside the fortress (blazes, zombie pigmen,
//! skeletons - four in five wither skeletons - and magma cubes) and outside it (ghasts, pigmen, magma cubes), `canSpawn`,
//! `initialize` and the mobs' first ticks match the original's, as does every packet the player is sent (the spawner's chunk map
//! uses the original's identity hashes: `nspawnorder`) (oracle/golden/worldnetherfortress.golden, ScenarioNetherfortress).

mod common;
use common::nether::run_nether_world;
use mc_core::entity::{Entity, MobKind};

#[test]
fn netherfortress_matches_oracle() {
    let mut kinds = std::collections::BTreeMap::<String, std::collections::HashSet<i32>>::new();
    let (total, in_nether) = run_nether_world("worldnetherfortress.golden", 49, true, 440, &["built", "found"], &mut |run, _t| {
        run.server.with_nether(|w| {
            for e in w.entity_map.values() {
                if let Entity::PathMob(m) = e {
                    let name = match (m.kind, m.skeleton_type) {
                        (MobKind::Skeleton, 1) => "WitherSkeleton".to_string(),
                        (k, _) => format!("{k:?}"),
                    };
                    kinds.entry(name).or_default().insert(m.base.network_id);
                }
            }
        });
    });
    let summary: Vec<String> = kinds.iter().map(|(k, v)| format!("{k} {}", v.len())).collect();
    eprintln!("netherfortress: {total} packets in 440 ticks identical ({in_nether} ticks in the Nether; spawned: {})", summary.join(", "));
    assert!(!kinds.is_empty(), "something spawned");
}
