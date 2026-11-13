//! Differential test (parity read audit): `Entity.move` runs the fall damage before the block collisions. A TNT minecart falling onto a
//! wooden pressure plate explodes before it touches the plate; a pig on a boat is hurt by the fall before the boat presses the plate:
//! the blocks of the area (`cdelta`), the packets and every entity's state match the original's (oracle/golden/worldfallorder.golden,
//! ScenarioFallorder).

#[allow(dead_code)]
mod common;
#[path = "common/cells.rs"]
mod cells;
mod stage;

#[test]
fn fallorder_matches_oracle() {
    let mut cells: Option<cells::Cells> = None;
    stage::run_stage("worldfallorder.golden", 100, "fallorder", |run, t| {
        let c = cells.get_or_insert_with(|| cells::Cells::new(run));
        c.check(run, t, 100);
        stage::compare_pstate(run, t);
    });
}
