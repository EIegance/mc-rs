//! Differential test (NP9): what is left of the tick of a fishing bobber that crossed an end portal block, run in the destination - a cactus and
//! a nether portal block in the rest of the block collisions (`np9bobber`: ScenarioNp9bobber). Every packet, the player's state, the entities
//! and Randoms of all three worlds match the original's (oracle/golden/worldnp9bobber.golden).

mod common;
use common::dims::run_dims;

#[test]
fn np9_bobber_end_portal_tails_match_oracle() {
    let seen = run_dims("worldnp9bobber.golden", 50, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("np9bobber: {seen:?}");
    eprintln!("np9bobber: {} packets in 50 ticks identical", seen.packets);
}
