//! Differential test (S4): `spawn-npcs` (oracle/golden/worldnonpc.golden with `false`, worldnonpc1.golden with the default, ScenarioNonpc).
//! `ServerWorld.tickEntity` removes a villager the first time it ticks when the server does not spawn NPCs; villager spawn eggs
//! make three, a pig egg one animal. Every packet of both connections and every entity's state match the original's.

mod common;
mod stage;

#[test]
fn nonpc_matches_oracle() {
    stage::run_stage_with("worldnonpc.golden", 120, "nonpc", |run| run.server.world.spawn_npcs = false, |_run, _t| {});
}

#[test]
fn npcs_spawn_by_default_matches_oracle() {
    stage::run_stage("worldnonpc1.golden", 120, "nonpc1", |_run, _t| {});
}
