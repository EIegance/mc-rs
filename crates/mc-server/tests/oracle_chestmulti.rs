//! Differential test (D196): a chest with chests on several sides (oracle/golden/worldchestmulti.golden, ScenarioChestmulti).
//! `ChestBlock.getInventory` nests `DoubleInventory`s (west, east, north, south in turn): the centre chest of a cross of five
//! opens as a 135-slot window in the order north, west, centre, east, south, named by the first custom name of them; a stack
//! is moved and shift-clicked out; the west chest opens as a double chest with the centre one. The packets of both
//! connections and every entity's state match the original's.

mod common;
mod stage;

#[test]
fn chestmulti_matches_oracle() {
    stage::run_stage("worldchestmulti.golden", 80, "chestmulti", |_run, _t| {});
}
