//! Differential test (B3): the vectors a tick takes from the original's `Vec3dPool`, mob kind by mob kind - zombies, creepers,
//! skeletons, spiders, sheep, cows, chickens, wolves, pigs, an iron golem and villagers, three at a time, far away from the players and
//! then close by (the AI that sees and goes for them) - counted tick by tick (oracle/golden/worldpoolmobs.golden, ScenarioPoolmobs).

#[allow(dead_code)]
mod common;
#[path = "common/vpool.rs"]
mod vpool;
mod stage;

#[test]
fn poolmobs_matches_oracle() {
    let mut pool = vpool::Pool::default();
    stage::run_stage("worldpoolmobs.golden", 950, "poolmobs", |run, t| pool.check(run, t));
    pool.report("poolmobs", false);
}

/// One monster at a time: a zombie out of range, behind a wall, in the open; creepers, skeletons, a spider; a zombie with a villager.
#[test]
fn poolmobs2_matches_oracle() {
    let mut pool = vpool::Pool::default();
    stage::run_stage("worldpoolmobs2.golden", 440, "poolmobs2", |run, t| pool.check(run, t));
    pool.report("poolmobs2", false);
}

/// Sheep that follow the first player (wheat in hand): a path to the player every tick.
#[test]
fn poolmobs3_matches_oracle() {
    let mut pool = vpool::Pool::default();
    stage::run_stage("worldpoolmobs3.golden", 260, "poolmobs3", |run, t| pool.check(run, t));
    pool.report("poolmobs3", false);
}
