//! Differential test (B4): portals at the edge of the world (x 31999000 in the overworld, x 4100000 in the Nether: the destination clamps at 29999872)
//! (`b4edge`: ScenarioB4edge). Every packet, the player's state, the entities and Randoms of all three worlds match the
//! original's (oracle/golden/worldb4edge.golden).

mod common;
use common::dims::run_dims;

#[test]
fn b4edge_matches_oracle() {
    let seen = run_dims("worldb4edge.golden", 160, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("b4edge: {seen:?}");
    assert!(seen.hops >= 3, "the player changed dimension {} times", seen.hops);
    eprintln!("b4edge: {} packets in 160 ticks identical", seen.packets);
}
