//! Differential tests (parity read audit): boats against lily pads. Vanilla's `LilyPadBlock.addCollisions` leaves boats out of the
//! collision list (`BoatEntity.tick` breaks the pad). Empty boats with a velocity along three still-water channels with pads in their
//! way (`boatlily`, `boatlily2`) and a boat a player drives forward into two pads (`boatlily3`): the blocks of the area, the packets
//! and every entity's state match the original's (oracle/golden/worldboatlily*.golden, ScenarioBoatlily*).

#[allow(dead_code)]
mod common;
#[path = "common/cells.rs"]
mod cells;
mod stage;

fn lily(name: &str, ticks: usize, pstate: bool) {
    let mut cells: Option<cells::Cells> = None;
    stage::run_stage(&format!("world{name}.golden"), ticks, name, |run, t| {
        let c = cells.get_or_insert_with(|| cells::Cells::new(run));
        c.check(run, t, ticks as i32);
        if pstate {
            stage::compare_pstate(run, t);
        }
    });
}

#[test]
fn boatlily_matches_oracle() {
    lily("boatlily", 60, false);
}

#[test]
fn boatlily2_matches_oracle() {
    lily("boatlily2", 60, false);
}

#[test]
fn boatlily3_matches_oracle() {
    lily("boatlily3", 70, true);
}
