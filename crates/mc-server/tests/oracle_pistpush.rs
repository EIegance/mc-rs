//! Differential test (P14): pistons that push 12 blocks (and break a rail behind them) and cannot push 13, and sticky pistons whose
//! stone block carries an item, a boat, a pig and a minecart past cactus, fire and lava; the blocks of the area (`cdelta`), the packets
//! and every entity's state (health, fire, damage) match the original's (oracle/golden/worldpistpush.golden, ScenarioPistpush).

#[allow(dead_code)]
mod common;
#[path = "common/cells.rs"]
mod cells;
mod stage;

#[test]
fn pistpush_matches_oracle() {
    let mut cells: Option<cells::Cells> = None;
    stage::run_stage("worldpistpush.golden", 200, "pistpush", |run, t| {
        let c = cells.get_or_insert_with(|| cells::Cells::new(run));
        c.check(run, t, 200);
    });
    let c = cells.expect("cells");
    assert!(c.changes > 100, "the pistons moved something");
}
