//! Differential tests (D157): iron golems, zombie villagers and the village siege, in the villages the probe builds beside
//! the player (D150's `ScenarioVillage` and its variants, oracle/golden/world<name>.golden): both players' packets, every
//! entity's state, the village collection and the siege's fields identical to the original's every tick.

mod common;
mod golem_run;
use golem_run::Opts;

fn run(file: &str) {
    golem_run::run(file, Opts { ticks: 880, ..Default::default() });
}

/// A scenario that starts at dusk (`ScenarioVillagenight`'s time of day).
fn run_dusk(file: &str) {
    golem_run::run(file, Opts { ticks: 880, time_of_day: Some(12600), ..Default::default() });
}

/// The siege (ScenarioSiege): twenty villagers in a village of 28 doors, night falls, the roll is pinned: the siege
/// draws every tick of the rest of the night and spawns nothing.
#[test]
fn siege_matches_oracle() {
    run("worldsiege.golden");
}

/// An iron golem spawns in a village (ScenarioGolemspawn).
#[test]
fn golemspawn_matches_oracle() {
    run("worldgolemspawn.golden");
}

/// An iron golem offers a rose to the villagers; the children follow it (ScenarioGolemlook).
#[test]
fn golemlook_matches_oracle() {
    run("worldgolemlook.golden");
}

/// An iron golem defends a village against zombies (ScenarioGolemfight).
#[test]
fn golemfight_matches_oracle() {
    run_dusk("worldgolemfight.golden");
}

/// A player hits a villager of a village with an iron golem (ScenarioGolemhit).
#[test]
fn golemhit_matches_oracle() {
    run("worldgolemhit.golden");
}

/// Zombies kill villagers and make zombie villagers of them (ScenarioZombievil).
#[test]
fn zombievil_matches_oracle() {
    run_dusk("worldzombievil.golden");
}

/// Zombie villagers: weakness, curing, converting back (ScenarioZombiecure).
#[test]
fn zombiecure_matches_oracle() {
    run_dusk("worldzombiecure.golden");
}

/// Golems built from blocks (ScenarioGolembuild).
#[test]
fn golembuild_matches_oracle() {
    run("worldgolembuild.golden");
}

/// A player ruins his reputation and kills an iron golem (ScenarioGolemkill).
#[test]
fn golemkill_matches_oracle() {
    run("worldgolemkill.golden");
}

/// A snow golem in the rain (ScenarioGolemrain).
#[test]
fn golemrain_matches_oracle() {
    run("worldgolemrain.golden");
}

/// The saved entities of ScenarioGolemnbt (its last tick is the probe's, not compared).
#[test]
fn golemnbt_matches_oracle() {
    golem_run::run("worldgolemnbt.golden", Opts { ticks: 100, limit: Some(99), time_of_day: Some(12600), ..Default::default() });
}

/// Zombies the golem and the village fight leave the world (ScenarioLeftgolemfight).
#[test]
fn leftgolemfight_matches_oracle() {
    run_dusk("worldleftgolemfight.golden");
}

/// The golem the children follow leaves the world (ScenarioLeftgolemlook).
#[test]
fn leftgolemlook_matches_oracle() {
    run("worldleftgolemlook.golden");
}
