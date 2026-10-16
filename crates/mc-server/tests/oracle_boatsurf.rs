//! Differential tests (P16): pairs of empty boats put on one-block platforms of every kind of block (solid, partial, liquid, block
//! entity, small), pushing each other off; the blocks of the area (`cdelta`), the packets and every entity's state match the
//! original's (oracle/golden/worldboatsurf*.golden, ScenarioBoatsurf*).

#[allow(dead_code)]
mod common;
#[path = "common/cells.rs"]
mod cells;
mod stage;

fn surf(name: &str, ticks: usize) {
    let mut cells: Option<cells::Cells> = None;
    stage::run_stage(&format!("world{name}.golden"), ticks, name, |run, t| {
        let c = cells.get_or_insert_with(|| cells::Cells::new(run));
        c.check(run, t, ticks as i32);
    });
}

#[test]
fn boatsurf_matches_oracle() {
    surf("boatsurf", 200);
}

#[test]
fn boatsurf2_matches_oracle() {
    surf("boatsurf2", 200);
}

#[test]
fn boatsurf3_matches_oracle() {
    surf("boatsurf3", 200);
}
