//! Differential test (Q1): a tamed wolf fights mobs (zombie, skeleton, cave spider; a creeper never), and cave spiders poison
//! mobs (oracle/golden/worldwolfmobs.golden, ScenarioWolfmobs).

mod common;
mod mob_run;
use mob_run::Opts;

#[test]
fn wolfmobs_matches_oracle() {
    mob_run::run("worldwolfmobs.golden", Opts { ticks: 520, ..Default::default() });
}
