//! Differential test (parity-read-player 6): a kick wakes a sleeper. `ServerPlayNetworkHandler.disconnect` runs
//! `ServerPlayerEntity.onDisconnect`: `wakeUp(true, false, false)` (the animation 3, the bed free, the teleport) before the 255 packet
//! (oracle/golden/worldkicksleep.golden, ScenarioKicksleep). Every packet matches the original's.

mod common;
mod stage;

#[test]
fn kicksleep_matches_oracle() {
    stage::run_stage("worldkicksleep.golden", 40, "kicksleep", |_run, _t| {});
}
