//! Differential test (D208): Health Boost, Absorption and Saturation through `/effect`, and the game rules doing what they say -
//! doDaylightCycle (the time stops, the time packets are negated), doTileDrops, doMobLoot, keepInventory (across `/kill` and the
//! respawn), doFireTick and naturalRegeneration (oracle/golden/worldcmds4.golden, ScenarioCmds4).

mod common;
mod stage;

#[test]
fn cmds4_matches_oracle() {
    stage::run_stage("worldcmds4.golden", 320, "cmds4", |_run, _t| {});
}
