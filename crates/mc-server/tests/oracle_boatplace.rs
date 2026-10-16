//! Differential tests (P16): where the boat item puts a boat (a creative player turning and clicking every third tick over a field of
//! random blocks), and boats under water, under a glass ceiling and in the void (with an item and a minecart falling into it too);
//! the blocks of the area (`cdelta`), the packets and every entity's state match the original's (oracle/golden/worldboatplace*.golden,
//! worldboatdeep.golden, ScenarioBoatplace*, ScenarioBoatdeep).

#[allow(dead_code)]
mod common;
#[path = "common/cells.rs"]
mod cells;
mod stage;

fn run(name: &str, ticks: usize) {
    let mut cells: Option<cells::Cells> = None;
    stage::run_stage(&format!("world{name}.golden"), ticks, name, |run, t| {
        let c = cells.get_or_insert_with(|| cells::Cells::new(run));
        c.check(run, t, ticks as i32);
    });
}

#[test]
fn boatplace_matches_oracle() {
    run("boatplace", 260);
}

#[test]
fn boatplace2_matches_oracle() {
    run("boatplace2", 260);
}

#[test]
fn boatdeep_matches_oracle() {
    run("boatdeep", 200);
}
