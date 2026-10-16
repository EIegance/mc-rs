//! Differential tests (P14-P16): the long soaks - a seeded random contraption of pistons, rails, water, cactus, fire and lava with
//! random redstone toggles, two repeater-ring clocks driving pistons, and a wave of mobs, items, boats and minecarts every 300 ticks,
//! for 1800 and 1200 ticks; the blocks of the area (`cdelta`), the packets of both players and every entity's state match the original's
//! (oracle/golden/worldedgesoak*.golden, ScenarioEdgesoak*). Mutants of the piston, rail and boat code are meant to die here.

#[allow(dead_code)]
mod common;
#[path = "common/cells.rs"]
mod cells;
mod stage;

fn soak(name: &str, ticks: usize) {
    let mut cells: Option<cells::Cells> = None;
    stage::run_stage(&format!("world{name}.golden"), ticks, name, |run, t| {
        let c = cells.get_or_insert_with(|| cells::Cells::new(run));
        c.check(run, t, ticks as i32);
    });
    let c = cells.expect("cells");
    eprintln!("{name}: {} cell changes in {} ticks", c.changes, c.changed_ticks);
    assert!(c.changes > 1000, "the contraption kept moving");
}

#[test]
fn edgesoak_matches_oracle() {
    soak("edgesoak", 1800);
}

#[test]
fn edgesoak2_matches_oracle() {
    soak("edgesoak2", 1200);
}
