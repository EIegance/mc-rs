//! Differential test (D208): the vanilla commands through the chat packet and the console queue
//! (oracle/golden/worldcmds.golden, ScenarioCmds). A player without operator rights is refused, the console makes it an operator,
//! and it runs help, usage and number errors, time, gamemode, tell, me, say, seed, list, difficulty, weather, toggledownfall,
//! op, deop and kill, next to the console's own lines. The second player (joined at 40) is refused until the console makes it an
//! operator too; the other operators get `chat.type.admin`. Every packet of both connections and every entity's state match the
//! original's.

mod common;
mod stage;

#[test]
fn cmds_matches_oracle() {
    stage::run_stage("worldcmds.golden", 100, "cmds", |_run, _t| {});
}
