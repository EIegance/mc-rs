//! Differential test (D208 mutant kills): the script of `oracle_cmds3` (selectors, tab completion, gamerule, white list, bans, kick)
//! without its one thrown stack that differs by an ulp on Linux, plus the radius argument of a positional selector, the tab
//! completion of `/xp`, the white list after a reload, every game rule's default, every potion effect's name, the fall
//! distance `/gamemode` resets, the time packet with `doDaylightCycle` off at time 0, a burning primed TNT in the rain and a
//! lightning bolt with `doFireTick` off (oracle/golden/worldcmds5.golden, ScenarioCmds5).

mod common;
mod stage;

#[test]
fn cmds5_matches_oracle() {
    // the lists live in files (the original's `white-list.txt` is written by an add and read by a reload)
    let dir = std::env::temp_dir().join(format!("mc-cmds5-files-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a files directory");
    let files = dir.clone();
    stage::run_stage("worldcmds5.golden", 380, "cmds5", move |run, t| {
        if t == 1 {
            run.server.net().files_dir = Some(files.clone());
            // (`/whitelist list` counts the saved players: a kicked player leaves its file)
            run.server.net().player_dir = Some(files.join("players"));
        }
        stage::compare_pstate(run, t);
    });
    let _ = std::fs::remove_dir_all(&dir);
}
