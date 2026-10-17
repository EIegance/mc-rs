//! Differential test (B3): a client that moves. The first player sends its position every tick, as a client does that is pushed by blasts: the
//! probe plays that client (the velocity of every blast packet added, the own entity velocity replacing it, the flight by the vanilla
//! formulas) and TNT goes off 2 to 6 blocks from where it is, from a different side each time, and a TNT minecart beside it; the server's
//! handling of what it sends (the checks of `handlePlayerMove`, the fall damage from its flags, the blasts at the places it flew to), the
//! packets of both players and every entity's state match the original's (oracle/golden/worldblastfly.golden, ScenarioBlastfly).

#[allow(dead_code)]
mod common;
#[path = "common/cells.rs"]
mod cells;
#[path = "common/vpool.rs"]
mod vpool;
mod stage;

#[test]
fn blastfly_matches_oracle() {
    let mut cells: Option<cells::Cells> = None;
    let mut pool = vpool::Pool::default();
    stage::run_stage("worldblastfly.golden", 330, "blastfly", |run, t| {
        let c = cells.get_or_insert_with(|| cells::Cells::new(run));
        c.check(run, t, 330);
        pool.check(run, t);
    });
    pool.report("blastfly", true);
}
