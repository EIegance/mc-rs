//! Differential test (B3): how far a blast pushes - a primed TNT at 1 to 9 blocks from two players, a pig, a sheep and an item, with
//! nothing between, a slab, a fence, glass; then TNT minecarts set alight (still and moving) - the explosion packets (60) with the
//! players' knockback, the mobs' and items' velocities and the players' saved Motion match the original's
//! (oracle/golden/worldblastknock.golden, ScenarioBlastknock).

#[allow(dead_code)]
mod common;
#[path = "common/cells.rs"]
mod cells;
#[path = "common/vpool.rs"]
mod vpool;
mod stage;

#[test]
fn blastknock_matches_oracle() {
    let mut cells: Option<cells::Cells> = None;
    let mut pool = vpool::Pool::default();
    stage::run_stage("worldblastknock.golden", 800, "blastknock", |run, t| {
        let c = cells.get_or_insert_with(|| cells::Cells::new(run));
        c.check(run, t, 800);
        pool.check(run, t);
    });
    pool.report("blastknock", false);
    let c = cells.expect("cells");
    eprintln!("blastknock: {} cell changes in {} ticks", c.changes, c.changed_ticks);
    assert!(c.changes > 100, "the blasts did something");
}
