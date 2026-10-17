//! Differential tests (B2): seeded random fires - a 15 x 6 x 9 block of flammables, fuel, TNT, lava, water, sand and cactus lit,
//! flooded and edited at random, with rain from 150 and a lightning bolt at 300, a pig, sheep and items in it; the blocks of the
//! area (`cdelta`), the packets of both players and every entity's state match the original's (oracle/golden/worldfirefuzz*.golden,
//! ScenarioFirefuzz*). B3: the port also counts the vectors the original takes from its `Vec3dPool` each tick (`vpool`), which decides
//! whether an explosion packet's player velocity keeps a -0.0.

#[allow(dead_code)]
mod common;
#[path = "common/cells.rs"]
mod cells;
#[path = "common/vpool.rs"]
mod vpool;
mod stage;

fn fuzz(name: &str, ticks: usize) {
    let mut cells: Option<cells::Cells> = None;
    let mut pool = vpool::Pool::default();
    stage::run_stage(&format!("world{name}.golden"), ticks, name, |run, t| {
        let c = cells.get_or_insert_with(|| cells::Cells::new(run));
        c.check(run, t, ticks as i32);
        pool.check(run, t);
    });
    let c = cells.expect("cells");
    eprintln!("{name}: {} cell changes in {} ticks", c.changes, c.changed_ticks);
    assert!(c.changes > 500, "the fire did something");
    pool.report(name, false);
}

#[test]
fn firefuzz_matches_oracle() {
    fuzz("firefuzz", 600);
}

#[test]
fn firefuzz2_matches_oracle() {
    fuzz("firefuzz2", 600);
}
