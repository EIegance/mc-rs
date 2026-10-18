//! Differential test (S3): the player's tools, blocks and items in the END (oracle/golden/worldendact.golden, ScenarioEndact):
//! water and lava buckets, ice, flint and steel on obsidian / bedrock / end stone, a fire charge, saplings and bone meal, a
//! daylight sensor (no sky), a boat, thrown items, a fishing rod, eyes of ender and maps, a cake, a cauldron, a dispenser's
//! buckets, spawn eggs and breeding, redstone, ender pearls and lit TNT. Every packet the player is sent, his state, the
//! entities and the End's blocks match the original's.

mod common;
use common::end::run_end;

#[test]
fn endact_matches_oracle() {
    let total = run_end("worldendact.golden", 360, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("endact: {total} packets in 360 ticks identical");
}
