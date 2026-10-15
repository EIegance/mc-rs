//! Differential test (D208 mutant kills): `oracle_fixes`' stage with a primed TNT that destroys the minecart a pig rides (the rider is
//! put back on it first) and hurts a second cart without breaking it, a pig that stands in a cart at rest (it does not board), and
//! arrows shot into a stone and a wooden pressure plate, a detector rail and a cobweb (`Block.onEntityCollision` of the block an arrow
//! sticks in) (oracle/golden/worldfixes2.golden, ScenarioFixes2).

mod common;
mod stage;

#[test]
fn fixes2_matches_oracle() {
    stage::run_stage("worldfixes2.golden", 200, "fixes2", |_run, _t| {});
}
