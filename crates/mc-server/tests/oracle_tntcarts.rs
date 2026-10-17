//! Differential tests (B3): TNT minecarts by the dozen - 20, 50 and 100 in a walled pit, jittered, in two layers or on activator rails,
//! set off by a primed TNT, a fire block or powered rails - with items, pigs, sheep, zombies and creepers about and two players (one in
//! Blast Protection armour); the blocks of the area (`cdelta`), the packets of both players (the explosion packets 60 with the
//! players' knockback), every entity's state and NBT hash and the players' save data match the original's
//! (oracle/golden/worldtntcarts*.golden, ScenarioTntcarts*).

#[allow(dead_code)]
mod common;
#[path = "common/cells.rs"]
mod cells;
#[path = "common/vpool.rs"]
mod vpool;
mod stage;

fn carts(name: &str, ticks: usize, min_changes: usize) {
    let mut cells: Option<cells::Cells> = None;
    let mut pool = vpool::Pool::default();
    stage::run_stage(&format!("world{name}.golden"), ticks, name, |run, t| {
        let c = cells.get_or_insert_with(|| cells::Cells::new(run));
        c.check(run, t, ticks as i32);
        pool.check(run, t);
    });
    pool.report(name, true);
    let c = cells.expect("cells");
    eprintln!("{name}: {} cell changes in {} ticks", c.changes, c.changed_ticks);
    assert!(c.changes > min_changes, "the blasts did something");
}

#[test]
fn tntcarts20_matches_oracle() {
    // (650 ticks: the pool is trimmed at ticks 301 and 602, the second time by 2000 of its 99461)
    carts("tntcarts20", 650, 100);
}

#[test]
fn tntcarts50_matches_oracle() {
    carts("tntcarts50", 300, 100);
}

#[test]
fn tntcarts100_matches_oracle() {
    carts("tntcarts100", 300, 100);
}

#[test]
fn tntcarts100b_matches_oracle() {
    carts("tntcarts100b", 300, 100);
}

#[test]
fn tntcarts100r_matches_oracle() {
    carts("tntcarts100r", 300, 100);
}
