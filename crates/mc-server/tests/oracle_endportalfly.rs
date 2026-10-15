//! Differential test (D233): a creative player flies over end portal blocks at heights 5 .. 0 above the plate; the End is
//! entered only when the player's box overlaps a portal block's cell (none of these passes does: the server would panic on
//! `the End is not enabled`) (oracle/golden/worldendportalfly.golden,
//! ScenarioEndportalfly).

mod common;
mod stage;

#[test]
fn endportalfly_matches_oracle() {
    stage::run_stage("worldendportalfly.golden", 140, "endportalfly", |_run, _t| {});
}
