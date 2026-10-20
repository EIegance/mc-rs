//! Differential test (COV3c; oracle/golden/worldcov3crsp.golden, ScenarioCov3crsp): ten deaths and respawns of one player with a spawn point
//! (a bed it slept in, the bed gone, forced `/spawnpoint`s on a free cell, a solid cell, water, a covered cell, an enclosed bed and an open
//! bed): `PlayerManager.respawn` / `PlayerEntity.loadSpawnPoint`. Every packet, the player's save data and the entities match the original's.

mod common;
mod stage;

#[test]
fn cov3crsp_matches_oracle() {
    stage::run_stage("worldcov3crsp.golden", 640, "cov3crsp", |_, _| {});
}
