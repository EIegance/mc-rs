//! Differential test (container audit, `menuodd`: ScenarioMenuodd): clicks on the player's own window that the other menu scenarios leave
//! out - number keys onto the armour slots (`slot.inventory == playerInventory`: the allowed piece goes into the slot, a wrong one to a
//! free slot with the worn piece in the hotbar), the grid and the result, clicks vanilla ignores without throwing (a slot below 0, a button
//! other than 0 / 1, a number key outside 0..8, modes 7+, the middle click in survival), drag stages out of order and an invalid drag mode,
//! double clicks, shift clicks on the armour slots and the grid. A second player (joined at 40) watches. Both connections and every
//! entity's state match the original's (oracle/golden/worldmenuodd.golden).

mod common;
mod stage;

#[test]
fn menuodd_matches_oracle() {
    stage::run_stage("worldmenuodd.golden", 200, "menuodd", |_run, _t| {});
}
