//! Differential test (T2, N2): a chest minecart that the second player breaks while the first player's menu of it is open
//! (oracle/golden/worldcartgone.golden, ScenarioCartgone): the menu is closed by the server at the player's next tick, the clicks of the old window
//! find no window; the packets of both connections and every entity's state match the original's.

#[allow(dead_code)]
mod common;
mod stage;

#[test]
fn cartgone_matches_oracle() {
    stage::run_stage("worldcartgone.golden", 200, "cartgone", |_run, _t| {});
}
