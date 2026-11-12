//! Differential test (parity read of the commands, row 10): `/tp` to a y of +-1e300, +-1e10, +-2^31 and to the +-3.0E7 corners: no crash, no kick,
//! the same packets as the original (oracle/golden/worldtpextreme.golden, ScenarioTpextreme).

mod common;
mod stage;

#[test]
fn tpextreme_matches_oracle() {
    stage::run_stage("worldtpextreme.golden", 380, "tpextreme", |run, t| {
        stage::compare_pstate(run, t);
    });
}
