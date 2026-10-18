//! Differential test (B4): the player that left the End by a nether portal block (`b4limbo`: ScenarioB4limbo) is in the Nether's chunk
//! map but in none of its entity lists. It walks, swings, places and digs, drops an item, chats, jumps and clicks while a zombie
//! pigman, a cow and an item stand next to it. Every packet, the player's state, the entities and Randoms of all three worlds match the
//! original's (oracle/golden/worldb4limbo.golden).

mod common;
use common::dims::run_dims;

#[test]
fn b4limbo_matches_oracle() {
    let seen = run_dims("worldb4limbo.golden", 300, &mut |_run, _t| {}, &mut |_run, _t| {});
    assert_eq!(seen.hops, 2, "the player changed dimension {} times", seen.hops);
    eprintln!("b4limbo: {} packets in 300 ticks identical", seen.packets);
}
