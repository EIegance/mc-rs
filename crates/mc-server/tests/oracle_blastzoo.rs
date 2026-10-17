//! Differential test (B3): what a blast pushes and hurts - zombies in Blast Protection armour, a skeleton, a creeper, pigs, sheep, a cow,
//! a villager, an iron golem, minecarts of three kinds, a boat and items round a primed TNT east and west and two TNT minecarts, with two
//! players (one in mixed Blast Protection armour); the blocks of the area, the packets of both players (the explosion packets with the
//! players' knockback), every entity's state and NBT hash and the vector pool match the original's (oracle/golden/worldblastzoo.golden,
//! ScenarioBlastzoo).

#[allow(dead_code)]
mod common;
#[path = "common/cells.rs"]
mod cells;
#[path = "common/vpool.rs"]
mod vpool;
mod stage;

#[test]
fn blastzoo_matches_oracle() {
    let mut cells: Option<cells::Cells> = None;
    let mut pool = vpool::Pool::default();
    stage::run_stage("worldblastzoo.golden", 220, "blastzoo", |run, t| {
        let c = cells.get_or_insert_with(|| cells::Cells::new(run));
        c.check(run, t, 220);
        pool.check(run, t);
    });
    pool.report("blastzoo", true);
    let c = cells.expect("cells");
    eprintln!("blastzoo: {} cell changes in {} ticks", c.changes, c.changed_ticks);
}
