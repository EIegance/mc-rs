//! Differential tests (B2): seeded random fires - a 15 x 6 x 9 block of flammables, fuel, TNT, lava, water, sand and cactus lit,
//! flooded and edited at random, with rain from 150 and a lightning bolt at 300, a pig, sheep and items in it; the blocks of the
//! area (`cdelta`), the packets of both players and every entity's state match the original's (oracle/golden/worldfirefuzz*.golden,
//! ScenarioFirefuzz*).

#[allow(dead_code)]
mod common;
#[path = "common/cells.rs"]
mod cells;
mod stage;

/// `warm_from`: the tick after which the original's `Vec3dPool` is warm (an explosion's player velocity keeps a -0.0; see
/// `World::vec3_pool_warm`: an open divergence, the port does not count the pool).
fn fuzz(name: &str, ticks: usize, warm_from: i32) {
    let mut cells: Option<cells::Cells> = None;
    stage::run_stage(&format!("world{name}.golden"), ticks, name, |run, t| {
        let c = cells.get_or_insert_with(|| cells::Cells::new(run));
        c.check(run, t, ticks as i32);
        if t == warm_from {
            run.server.world.vec3_pool_warm = true;
        }
    });
    let c = cells.expect("cells");
    eprintln!("{name}: {} cell changes in {} ticks", c.changes, c.changed_ticks);
    assert!(c.changes > 500, "the fire did something");
}

#[test]
fn firefuzz_matches_oracle() {
    fuzz("firefuzz", 600, 430);
}

#[test]
fn firefuzz2_matches_oracle() {
    fuzz("firefuzz2", 600, 135);
}
