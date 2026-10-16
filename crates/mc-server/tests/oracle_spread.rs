//! Differential test: `/spreadplayers` (oracle/golden/worldspread.golden, ScenarioSpread): the errors, one player, selectors, teams
//! (one pile per team), a player named several times, a pond the piles start over in, a spread the range cannot hold and a failure (ten
//! piles do not fit). The command's own `new Random()` is pinned to the seeds the probe recorded (`spreadseed`). Every packet (the chat
//! messages, the teleports, the chunks that follow) and the entities match the original's, and so does the first player's state.

mod common;
mod stage;

#[test]
fn spread_matches_oracle() {
    stage::run_stage("worldspread.golden", 112, "spread", |run, t| {
        if t == 1 {
            let seeds: Vec<i64> = run.records.iter().filter(|r| r.op == "spreadseed").map(|r| r.v(1).l()).collect();
            assert!(seeds.len() >= 17, "the probe's seeds");
            run.server.net().spread_seeds.extend(seeds);
        }
        stage::compare_pstate(run, t);
    });
}
