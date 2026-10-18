//! Differential test (S3): the player's tools and blocks in the NETHER (oracle/golden/worldnetheract.golden, ScenarioNetheract):
//! water buckets evaporate (a fizz and smoke, no water), lava buckets, an empty bucket on a lava source, flint and steel and fire
//! charges on netherrack, ice placed and mined (no water in the Nether), saplings and bone meal, redstone dust and torches on
//! netherrack, and a field of ice that melts to nothing under random ticks. Every packet the player is sent, his state, the
//! entities and the Nether's blocks match the original's.

mod common;
use common::nether::run_nether;

#[test]
fn netheract_matches_oracle() {
    let (total, in_nether) = run_nether("worldnetheract.golden", 360, &["built", "found"], &mut |_run, _t| {});
    eprintln!("netheract: {total} packets in 360 ticks identical ({in_nether} ticks in the Nether)");
}
