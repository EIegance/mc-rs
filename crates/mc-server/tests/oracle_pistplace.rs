//! Differential tests (P15): blocks put against and broken beside pistons on fast clocks (2 to 6 ticks), by a creative player standing
//! still (server side only: the client's prediction is where vanilla's ghost blocks live, and the port keeps its own behaviour there,
//! docs/decisions/pending/accepted-glitch-deviations.md); the blocks of the area (`cdelta`), the packets and every entity's state match
//! the original's (oracle/golden/worldpistplace*.golden, ScenarioPistplace*).

#[allow(dead_code)]
mod common;
#[path = "common/cells.rs"]
mod cells;
mod stage;

fn place(name: &str, ticks: usize) {
    let mut cells: Option<cells::Cells> = None;
    stage::run_stage(&format!("world{name}.golden"), ticks, name, |run, t| {
        let c = cells.get_or_insert_with(|| cells::Cells::new(run));
        c.check(run, t, ticks as i32);
    });
    let c = cells.expect("cells");
    eprintln!("{name}: {} cell changes in {} ticks", c.changes, c.changed_ticks);
    assert!(c.changes > 100, "blocks moved or were placed");
}

#[test]
fn pistplace_matches_oracle() {
    place("pistplace", 260);
}

#[test]
fn pistplace2_matches_oracle() {
    place("pistplace2", 260);
}

#[test]
fn pistplace3_matches_oracle() {
    place("pistplace3", 700);
}
