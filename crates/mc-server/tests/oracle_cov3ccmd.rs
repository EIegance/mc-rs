//! Differential test (COV3c; oracle/golden/worldcov3ccmd.golden, ScenarioCov3ccmd): the command arms no probe had reached: `/enchant` on the
//! enchantments whose names were never asked for and its `cantCombine` refusals, `/clear` with a stack on the cursor, `/playsound` from afar
//! (`playerTooFar`, the minimum volume), the tab completion of `/whitelist add|remove`, `/deop` and `/op`, and `/ban-ip <name>` for a
//! player whose connection has no address. Every packet and the entities match the original's.

mod common;
mod stage;

#[test]
fn cov3ccmd_matches_oracle() {
    // (the saved players' names are the files in `players/`: `save-all` writes them)
    let dir = std::env::temp_dir().join(format!("mc-cov3ccmd-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the players directory");
    let players = dir.clone();
    stage::run_stage_with(
        "worldcov3ccmd.golden",
        80,
        "cov3ccmd",
        move |run| run.server.net().player_dir = Some(players),
        |run, _| {
            // `save-all`: the players are saved after the tick (the host's `save`: `PlayerManager.saveAllPlayers`, then the worlds)
            if std::mem::take(&mut run.server.net().save_requested) {
                run.server.with_net(|net, world| net.save_all_players(world));
                run.server.world.touch_saved_tags();
            }
        },
    );
    let _ = std::fs::remove_dir_all(&dir);
}
