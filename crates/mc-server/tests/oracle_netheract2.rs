//! Differential test (S3): items and mobs in the NETHER (oracle/golden/worldnetheract2.golden, ScenarioNetheract2): a boat on lava,
//! snowballs, eggs, splash potions, a dispenser's water bucket (it evaporates), a fishing rod over lava, eyes of ender and maps, a
//! cake, a cauldron filled with water, spawn eggs and breeding, ender pearls, lit TNT. Every packet the player is sent, his state,
//! the entities and the Nether's blocks match the original's.

mod common;
use common::nether::run_nether;

#[test]
fn netheract2_matches_oracle() {
    let (total, in_nether) = run_nether("worldnetheract2.golden", 450, &["built", "found"], &mut |_run, _t| {});
    eprintln!("netheract2: {total} packets in 450 ticks identical ({in_nether} ticks in the Nether)");
}
