//! Differential test (Q1): the player's sword has Fire Aspect II (oracle/golden/worldfireaspect.golden, ScenarioFireaspect):
//! a mob that is hit burns for 8 seconds, a blow that does not land puts out the second of fire it started (fire-immune mobs).

mod common;
mod mob_run;
use mob_run::Opts;

#[test]
fn fireaspect_matches_oracle() {
    mob_run::run("worldfireaspect.golden", Opts { ticks: 370, ..Default::default() });
}
