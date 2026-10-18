//! Differential test (B4): a player eating a golden apple changes dimension
//! (`b4qeat`: ScenarioB4qeat). Every packet, the player's state, the entities and Randoms of all three worlds match the
//! original's (oracle/golden/worldb4qeat.golden).

mod common;
use common::dims::run_dims;

#[test]
fn b4qeat_matches_oracle() {
    let seen = run_dims("worldb4qeat.golden", 260, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("b4qeat: {seen:?}");
    assert!(seen.hops >= 2, "the player changed dimension {} times", seen.hops);
    assert!(seen.kicked_at.is_none());
    eprintln!("b4qeat: {} packets in 260 ticks identical", seen.packets);
}
