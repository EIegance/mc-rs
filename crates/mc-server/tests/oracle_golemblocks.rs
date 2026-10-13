//! Differential tests (D166, mutation gaps of D157's golems.rs): iron golems built from blocks where the build is not
//! complete on one side (ScenarioGolemhalf: no golem, and a complete T as the control), and where sand stands on the
//! blocks the build removes (ScenarioGolemsand: the sand falls when the build updates the neighbours). Packets and
//! entity state identical to the original's every tick (oracle/golden/worldgolemhalf.golden, worldgolemsand.golden).

mod common;
mod golem_run;
use golem_run::Opts;

/// A half T along z is no golem; the complete T beside it is (ScenarioGolemhalf).
#[test]
fn golemhalf_matches_oracle() {
    golem_run::run("worldgolemhalf.golden", Opts { ticks: 60, ..Default::default() });
}

/// Sand on the removed blocks of an iron golem's build falls (ScenarioGolemsand).
#[test]
fn golemsand_matches_oracle() {
    golem_run::run("worldgolemsand.golden", Opts { ticks: 80, ..Default::default() });
}
