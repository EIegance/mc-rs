//! Differential test (D163): natural spawning in the End. The player stands, invulnerable, on the obsidian platform with
//! `spawn-monsters` on: the natural spawner of the End (TheEndBiome: endermen only, 10, groups of 4; the dragon counts towards
//! the monster limit) fills the island. Every packet, the player's state, and the entities and Randoms of both worlds match the
//! original's (oracle/golden/worldendspawn.golden, ScenarioEndspawn).

mod common;
use common::end::run_end_world;
use mc_core::entity::{Entity, MobKind};

#[test]
fn endspawn_matches_oracle() {
    let mut endermen = 0;
    let total = run_end_world(
        "worldendspawn.golden",
        true,
        300,
        &mut |_run, _t| {},
        &mut |run, _t| {
            let n = run
                .server
                .with_end(|w| w.entity_map.values().filter(|e| matches!(e, Entity::PathMob(m) if m.kind == MobKind::Enderman && !m.base.removed)).count());
            if n > endermen {
                endermen = n;
            }
        },
    );
    assert!(endermen > 0, "no enderman spawned");
    eprintln!("endspawn: {total} packets in 300 ticks identical ({endermen} endermen)");
}
