//! Differential test (D208 mutant kills): `/defaultgamemode` on a server with `force-gamemode=true` puts every player in the new game
//! mode and resets its fall distance (oracle/golden/worldcmds6.golden, ScenarioCmds6).

mod common;
mod stage;

#[test]
fn cmds6_matches_oracle() {
    stage::run_stage("worldcmds6.golden", 70, "cmds6", |run, t| {
        if t == 1 {
            run.server.net().force_game_mode = true;
        }
        stage::compare_pstate(run, t);
    });
}
