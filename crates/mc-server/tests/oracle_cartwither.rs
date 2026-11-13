//! Differential test (parity read audit): a wither pushed by a moving empty minecart does not board it (`WitherEntity.startRiding`
//! only clears its vehicle); a cow does: every entity's state, the packets and the blocks of the area match the original's
//! (oracle/golden/worldcartwither.golden, ScenarioCartwither).

#[allow(dead_code)]
mod common;
#[path = "common/cells.rs"]
mod cells;
mod stage;

#[test]
fn cartwither_matches_oracle() {
    let mut cells: Option<cells::Cells> = None;
    stage::run_stage("worldcartwither.golden", 40, "cartwither", |run, t| {
        let c = cells.get_or_insert_with(|| cells::Cells::new(run));
        c.check(run, t, 40);
        stage::compare_pstate(run, t);
    });
}
