//! Differential test (P14): pistons next to rails of every type, with minecarts and quasi-connectivity, switched by redstone blocks
//! on lane-specific periods (1-tick pulses included); the blocks of the area (`cdelta`), the packets and every entity's state match
//! the original's (oracle/golden/worldpistrail.golden, ScenarioPistrail).

#[allow(dead_code)]
mod common;
#[path = "common/cells.rs"]
mod cells;
mod stage;

#[test]
fn pistrail_matches_oracle() {
    let mut cells: Option<cells::Cells> = None;
    stage::run_stage("worldpistrail.golden", 240, "pistrail", |run, t| {
        let c = cells.get_or_insert_with(|| cells::Cells::new(run));
        c.check(run, t, 240);
    });
    let c = cells.expect("cells");
    eprintln!("pistrail: {} cell changes in {} ticks", c.changes, c.changed_ticks);
    assert!(c.changes > 100, "the pistons moved something");
}
