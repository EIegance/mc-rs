//! Differential test (B4): OPEN: a crowd of entities from the Nether on the End platform (the tenth arrival's pushes differ)
//! (`b4mp2crowd`: ScenarioB4mp2crowd). Every packet, the player's state, the entities and Randoms of all three worlds match the
//! original's (oracle/golden/worldb4mp2crowd.golden).

mod common;
use common::dims::run_dims;

#[test]
#[ignore = "OPEN (B4): from the tenth arrival on the End platform the entities' pushes differ (tick 66-71); see docs/decisions/pending/b4-portal-soak.md"]
fn b4mp2crowd_matches_oracle() {
    let seen = run_dims("worldb4mp2crowd.golden", 160, &mut |_run, _t| {}, &mut |_run, _t| {});
    eprintln!("b4mp2crowd: {seen:?}");
    assert!(seen.hops >= 1, "the player changed dimension {} times", seen.hops);
    eprintln!("b4mp2crowd: {} packets in 160 ticks identical", seen.packets);
}
