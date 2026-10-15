//! Differential test (D230): a TNT minecart running into a buffer at full speed goes off by itself (horizontal collision), another
//! runs off a raised line of rails and goes off on landing from a fall of five blocks (oracle/golden/worldcarttnt3.golden,
//! ScenarioCarttnt3). The packets of both connections and every entity's state match the original's.

#[allow(dead_code)]
mod common;
mod stage;

#[test]
fn carttnt3_matches_oracle() {
    stage::run_stage("worldcarttnt3.golden", 120, "carttnt3", |_run, _t| {});
}
