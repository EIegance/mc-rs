//! Differential test (S5, G13): Respiration I - III on a helmet or boots, Water Breathing and Aqua Affinity (oracle/golden/worldrespiration.golden,
//! ScenarioRespiration): a player in a room of still water whose air is set to 3 at the start of each phase: the air each tick (the watcher),
//! the drowning damage and the bubbles' Random draws, a block of dirt dug under water with and without Aqua Affinity; a second player
//! drowns without any.

mod common;
mod mob_run;
use mob_run::Opts;

#[test]
fn respiration_matches_oracle() {
    mob_run::run("worldrespiration.golden", Opts { ticks: 914, ..Default::default() });
}
