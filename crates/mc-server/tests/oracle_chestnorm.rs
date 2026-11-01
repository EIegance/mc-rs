//! Differential test: the control of `oracle_chesttrap`, the same script over normal chests (oracle/golden/worldchestnorm.golden,
//! ScenarioChestnorm).

mod common;
mod stage;

#[test]
fn chestnorm_matches_oracle() {
    stage::run_stage("worldchestnorm.golden", 100, "chestnorm", |_run, _t| {});
}
