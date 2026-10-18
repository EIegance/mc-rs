//! Differential test (S5, G13): Bane of Arthropods 0 - 5 (and Smite V) on a wooden sword against a spider, a cave spider, a silverfish and a zombie
//! (oracle/golden/worldbane.golden, ScenarioBane): the damage (the mob's health), the deaths and what they drop. 1.6.4 adds no slowness.

mod common;
mod mob_run;
use mob_run::Opts;

#[test]
fn bane_matches_oracle() {
    mob_run::run("worldbane.golden", Opts { ticks: 670, ..Default::default() });
}
