//! Differential test (M4): the air-use items (throwables, glass bottle, bucket, carrot on a stick, empty map, boat, fishing rod,
//! armour, eye of ender) used with a chest open and with a bow drawn (oracle/golden/worlditemmenu.golden, ScenarioItemmenu).
//! `ServerPlayerInteractionManager.useItem` sends the player's own menu (`setMenu(playerMenu)`, id 0) when the stack changed and
//! no item is in use, whatever menu is open; with the bow in use no menu packet goes out. The packets of both connections and
//! every entity's state match the original's, tick by tick.

mod common;
mod stage;

#[test]
fn itemmenu_matches_oracle() {
    stage::run_stage("worlditemmenu.golden", 64, "itemmenu", |_run, _t| {});
}
