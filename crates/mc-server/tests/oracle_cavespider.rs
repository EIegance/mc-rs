//! Differential test (D172): a cave spider spawner (oracle/golden/worldcavespider.golden, ScenarioCavespider): the spawner's
//! delay, up to three cave spiders within its range in the dark, the cap on the nearby ones, the world event 2004, the
//! cave spiders' bites with their poison on hard difficulty, and the player's kills.

mod common;
mod mob_run;
use mob_run::Opts;

#[test]
fn cavespider_matches_oracle() {
    mob_run::run("worldcavespider.golden", Opts { ticks: 500, limit: Some(499), ..Default::default() });
}
