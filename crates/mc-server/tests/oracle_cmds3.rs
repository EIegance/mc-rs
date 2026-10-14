//! Differential test (D208): the target selectors (@p, @a, @r with their arguments, counts, negative counts), selectors in say / me /
//! tell / give / xp / gamemode / tp / clear / effect / playsound / testfor, gamerule, defaultgamemode, tab completion (packet 203),
//! the white list, the ban lists, save-off / save-on, setidletimeout and kick (oracle/golden/worldcmds3.golden, ScenarioCmds3).

mod common;
mod stage;

#[test]
fn cmds3_matches_oracle() {
    stage::run_stage("worldcmds3.golden", 155, "cmds3", |_run, _t| {});
}
