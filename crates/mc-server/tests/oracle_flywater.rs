//! Differential test (parity read audit): flowing water does not push a flying player
//! (`PlayerEntity.hasLiquidCollision` = `!abilities.flying`), and pushes it again when the flag is withdrawn: the player's state
//! (velocity included) after every tick and all packets match the original's (oracle/golden/worldflywater.golden, ScenarioFlywater).

#[allow(dead_code)]
mod common;
#[path = "common/cells.rs"]
mod cells;
mod stage;

#[test]
fn flywater_matches_oracle() {
    let mut cells: Option<cells::Cells> = None;
    stage::run_stage("worldflywater.golden", 50, "flywater", |run, t| {
        let c = cells.get_or_insert_with(|| cells::Cells::new(run));
        c.check(run, t, 50);
        stage::compare_pstate(run, t);
    });
}
