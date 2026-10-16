//! Differential tests (P14): the reach of a powered rail's power (lines of twelve, slopes, a T junction, a detector rail with a lamp and
//! a piston at its support) and random walks of rails of every kind with breaking, replacing, power and minecarts; the blocks of the area
//! (`cdelta`), the packets and every entity's state match the original's (oracle/golden/worldrailpower.golden, worldrailwalk*.golden,
//! ScenarioRailpower, ScenarioRailwalk*).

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
    let c = cells.expect("cells");
    eprintln!("{name}: {} cell changes in {} ticks", c.changes, c.changed_ticks);
    assert!(c.changes > 100, "the rails changed");
}

#[test]
fn railpower_matches_oracle() {
    run("railpower", 200);
}

#[test]
fn railwalk_matches_oracle() {
    run("railwalk", 300);
}

#[test]
fn railwalk2_matches_oracle() {
    run("railwalk2", 300);
}

#[test]
fn railwalk3_matches_oracle() {
    run("railwalk3", 600);
}
