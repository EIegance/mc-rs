//! Differential test (D208 mutant kills): the night skip of a lone sleeper when the time of day is set to 23999 in the tick the
//! sleep timer reaches 100 (oracle/golden/worldbeds2.golden, ScenarioBeds2).

mod common;
mod stage;

#[test]
fn beds2_matches_oracle() {
    stage::run_stage("worldbeds2.golden", 200, "beds2", |run, t| stage::compare_pstate(run, t));
}
