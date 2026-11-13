//! Differential test (parity-read-player 5): a dead player's menus close when its body is removed (death tick 20), not at the respawn:
//! the cursor stack and the crafting grid fall as items and the open chest's viewer count goes down; the client's close-window packet
//! then closes the chest again (viewer count -1, the vanilla lid glitch) (oracle/golden/worlddeadmenu.golden, ScenarioDeadmenu).
//! Every packet and every entity's state match the original's (the probe's `pstate` of the respawn tick is the dead body's).

mod common;
mod stage;

#[test]
fn deadmenu_matches_oracle() {
    stage::run_stage("worlddeadmenu.golden", 100, "deadmenu", |_run, _t| {});
}
