//! Differential test (NP10): an ender pearl lands in the Nether after its thrower died there and respawned in the overworld, with a
//! second player keeping the Nether loaded (`np10pearl`: ScenarioNp10pearl). The handler's player - the respawned one, in the
//! overworld - is moved to the pearl's coordinates; every packet of both connections and every entity of all three worlds match the
//! original's (oracle/golden/worldnp10pearl.golden).

mod common;
use common::dims::run_dims;

#[test]
fn np10pearl_matches_oracle() {
    let seen = run_dims("worldnp10pearl.golden", 160, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("np10pearl: {seen:?}");
    assert!(seen.hops >= 1, "the player changed dimension {} times", seen.hops);
    eprintln!("np10pearl: {} packets in 160 ticks identical", seen.packets);
}
