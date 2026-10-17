//! Differential test (Q1): the owner hits a mob of each kind in turn and the tamed wolf bites it
//! (oracle/golden/worldwolfkinds.golden, ScenarioWolfkinds).

mod common;
mod mob_run;
use mob_run::Opts;

#[test]
fn wolfkinds_matches_oracle() {
    mob_run::run("worldwolfkinds.golden", Opts { ticks: 660, ..Default::default() });
}
