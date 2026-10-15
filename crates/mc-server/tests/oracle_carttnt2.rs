//! Differential test (D22x): a stationary TNT minecart broken by a sword hit (a TNT block and a minecart item drop, no
//! explosion), a moving one hit by the sword while it speeds up (it drops the TNT block and goes off with a power that grows
//! with its speed, hurting the player) (oracle/golden/worldcarttnt2.golden, ScenarioCarttnt2). The packets of both connections
//! and every entity's state match the original's.

#[allow(dead_code)]
mod common;
mod stage;

#[test]
fn carttnt2_matches_oracle() {
    stage::run_stage("worldcarttnt2.golden", 90, "carttnt2", |_run, _t| {});
}
