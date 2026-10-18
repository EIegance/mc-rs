//! Differential test (W1): the raw fluid block items (what /give 8, 9, 10, 11 hands out) placed in the NETHER
//! (oracle/golden/worldnetherwater.golden, ScenarioNetherwater): `BlockItem` has no dimension check, so the water appears and
//! flows with the ordinary rules (only the bucket evaporates it); lava beside it makes obsidian and cobblestone; fluid placed into
//! the other fluid's source blocks; fluid against and on top of a column. Every packet the player is sent, his state, the entities
//! and the Nether's blocks match the original's.

mod common;
use common::nether::run_nether;

#[test]
fn netherwater_matches_oracle() {
    let (total, in_nether) = run_nether("worldnetherwater.golden", 720, &["built", "found"], &mut |_run, _t| {});
    eprintln!("netherwater: {total} packets in 720 ticks identical ({in_nether} ticks in the Nether)");
}
