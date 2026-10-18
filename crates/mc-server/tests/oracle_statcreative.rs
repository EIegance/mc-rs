//! Differential test (A1, the statistics and achievements the server sends: packet 200): `statcreative` (ScenarioStatcreative,
//! oracle/golden/worldstatcreative.golden). The events of `statkill` for a creative player: a bow without arrows kills a skeleton
//! 57 blocks away ("snipeSkeleton"), a sword that does not wear kills a zombie and a cow ("overkill", used item), a block dug at
//! once (no mined statistic), the pickup achievements, a log crafted into planks in the player's grid (the crafted statistic).
//! Both connections, every entity's state and the player's save data match the original's.

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

#[test]
fn statcreative_matches_oracle() {
    let before = Box::new(|run: &mut common::Run, t: i32| {
        // the game mode of the first player (`gamemode i:tick i:mode`)
        for r in run.records.iter().filter(|r| r.op == "gamemode" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            run.server.set_game_mode_at(run.idx, t, r.v(1).i());
        }
    });
    let hooks = d164::Hooks { before, after: Box::new(|_, _| {}) };
    d164::run_scenario("worldstatcreative.golden", 150, "statcreative", hooks);
}
