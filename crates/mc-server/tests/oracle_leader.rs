//! Differential test (D172): leader zombies and zombie reinforcements on hard difficulty (oracle/golden/worldleader.golden,
//! ScenarioLeader): the "Leader zombie bonus" modifiers (the max health's UUID is pinned by the probe), hits that call
//! reinforcements, and the new zombies walking up.

mod common;
mod mob_run;
use mob_run::Opts;

#[test]
fn leader_matches_oracle() {
    mob_run::run("worldleader.golden", Opts { ticks: 420, limit: Some(419), time_of_day: Some(16000), ..Default::default() });
}
