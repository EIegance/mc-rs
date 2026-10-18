//! Differential test (B4b): mobs that ride other entities through a chunk save / load (the `Riding` compound: the rider is saved with its
//! vehicle, which is not saved alone; the chunk read makes the rider, then the vehicles down the chain, mounted) and a minecart with a rider
//! through a nether portal (`b4ride`: ScenarioB4ride). Every packet, the player's state, the entities and Randoms of all three worlds match
//! the original's (oracle/golden/worldb4ride.golden).

mod common;
use common::dims::run_dims;

#[test]
fn b4ride_matches_oracle() {
    let seen = run_dims("worldb4ride.golden", 160, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("b4ride: {seen:?}");
    assert!(seen.hops >= 1, "the player changed dimension {} times", seen.hops);
    eprintln!("b4ride: {} packets in 160 ticks identical", seen.packets);
}
