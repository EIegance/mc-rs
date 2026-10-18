//! Differential test (B4): dying mobs from the Nether into the End (an end portal block in the Nether), with a player in each dimension
//! (`b4mp2dying`: ScenarioB4mp2dying). Every packet, the player's state, the entities and Randoms of all three worlds match the
//! original's (oracle/golden/worldb4mp2dying.golden).

mod common;
use common::dims::run_dims;

#[test]
fn b4mp2dying_matches_oracle() {
    let seen = run_dims("worldb4mp2dying.golden", 90, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("b4mp2dying: {seen:?}");
    assert!(seen.hops >= 1, "the player changed dimension {} times", seen.hops);
    eprintln!("b4mp2dying: {} packets in 90 ticks identical", seen.packets);
}
