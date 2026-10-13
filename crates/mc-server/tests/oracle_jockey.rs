//! Differential test (D172): a spider jockey (oracle/golden/worldjockey.golden, ScenarioJockey): the 1 in 100 roll of
//! `SpiderEntity.initialize` pinned, the skeleton that rides the spider, the ride (`rideTick`, the attach packets), the
//! spider's death and the skeleton on its own.

mod common;
mod mob_run;
use mob_run::Opts;

#[test]
fn jockey_matches_oracle() {
    mob_run::run("worldjockey.golden", Opts { ticks: 400, limit: Some(399), time_of_day: Some(16000), ..Default::default() });
}
