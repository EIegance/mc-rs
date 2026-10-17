//! Differential tests (B2): seeded random redstone contraptions (dust, torches, repeaters, comparators, lamps, levers, buttons, plates, note
//! blocks, pistons, chests with stacks, hoppers, trapdoors, fence gates, redstone blocks toggled at random, items dropped over them); the blocks of
//! the area (`cdelta`), the packets of both players and every entity's state match the original's (oracle/golden/worldredfuzz*.golden,
//! ScenarioRedfuzz*).

#[allow(dead_code)]
mod common;
#[path = "common/cells.rs"]
mod cells;
mod stage;

fn fuzz(name: &str, ticks: usize) {
    let mut cells: Option<cells::Cells> = None;
    stage::run_stage(&format!("world{name}.golden"), ticks, name, |run, t| {
        let c = cells.get_or_insert_with(|| cells::Cells::new(run));
        c.check(run, t, ticks as i32);
    });
    let c = cells.expect("cells");
    eprintln!("{name}: {} cell changes in {} ticks", c.changes, c.changed_ticks);
    assert!(c.changes > 300, "the contraption did something");
}

#[test]
fn redfuzz_matches_oracle() {
    fuzz("redfuzz", 500);
}

#[test]
fn redfuzz2_matches_oracle() {
    fuzz("redfuzz2", 500);
}

#[test]
fn redfuzz3_matches_oracle() {
    fuzz("redfuzz3", 600);
}

#[test]
fn redfuzz4_matches_oracle() {
    fuzz("redfuzz4", 500);
}
