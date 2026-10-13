//! Differential test (D168): zombies on hard difficulty break a wooden door of a room the player is shut in (ScenarioZombiedoor).
//! Both players' packets, every entity's state and the village collection identical to the original's every tick: the
//! knock (world event 1010), the break (the door removed, 1012 and 2001) and the walk in.

mod common;
mod golem_run;
use golem_run::Opts;

/// Zombies at night on hard difficulty break a wooden door (ScenarioZombiedoor).
#[test]
fn zombiedoor_matches_oracle() {
    golem_run::run("worldzombiedoor.golden", Opts { ticks: 400, time_of_day: Some(12600), ..Default::default() });
}
