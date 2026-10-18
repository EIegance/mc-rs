//! Differential test (B4): every kind of entity through a nether portal, Nether to overworld
//! (`b4zoo`: ScenarioB4zoo). Every packet, the player's state, the entities and Randoms of all three worlds match the
//! original's (oracle/golden/worldb4zoo.golden).

mod common;
use common::dims::run_dims;

#[test]
fn b4zoo_matches_oracle() {
    let seen = run_dims("worldb4zoo.golden", 400, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("b4zoo: {seen:?}");
    assert!(seen.hops >= 1, "the player changed dimension {} times", seen.hops);
    eprintln!("b4zoo: {} packets in 400 ticks identical", seen.packets);
}
