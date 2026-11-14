//! Differential test (parity): firework recipes with a dye whose damage is outside 0..15 (oracle/golden/worldfwdyef.golden,
//! ScenarioFwdyef: the faded-star case, see oracle_fwdye). `DyeItem.COLORS[damage]` is an ArrayIndexOutOfBoundsException inside `FireworksRecipe.matches`, thrown while
//! a creative client's slot packet sets the crafting grid: the sender is kicked ("Internal server error"), the server goes on.
//! Legal stars, faded stars and rockets, dye 16 beside leather armour (the armour recipe clamps the index) work. The
//! packets of both connections and every entity's state match the original's.

mod common;
mod stage;

#[test]
fn fwdyef_matches_oracle() {
    stage::run_stage("worldfwdyef.golden", 90, "fwdyef", |_run, _t| {});
}
