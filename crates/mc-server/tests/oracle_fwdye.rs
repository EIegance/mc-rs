//! Differential test (parity): firework recipes with a dye whose damage is outside 0..15 (oracle/golden/worldfwdye.golden; the star case,
//! ScenarioFwdye; oracle_fwdyef is the faded-star case). `DyeItem.COLORS[damage]` is an ArrayIndexOutOfBoundsException inside `FireworksRecipe.matches`, thrown while
//! a creative client's slot packet sets the crafting grid: the sender is kicked ("Internal server error"), the server goes on.
//! Legal stars, faded stars and rockets, dye 16 beside leather armour (the armour recipe clamps the index) work. The
//! packets of both connections and every entity's state match the original's.

mod common;
mod stage;

#[test]
fn fwdye_matches_oracle() {
    stage::run_stage("worldfwdye.golden", 90, "fwdye", |_run, _t| {});
}
