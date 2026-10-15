//! Differential test (D22x): the scoreboard - `/scoreboard` in all its forms (objectives, players, teams and their errors),
//! the packets 206 / 207 / 208 / 209 it sends and what a joining player is sent, the selector arguments `score_x`,
//! `score_x_min` and `team`, a team's prefix and suffix in names, the tab completion, `scoreboard.dat` written, read back
//! and written again, and when the saved data is marked dirty (oracle/golden/worldsboard.golden, ScenarioSboard).

mod common;
mod stage;

#[test]
fn sboard_matches_oracle() {
    stage::run_stage("worldsboard.golden", 160, "sboard", |run, t| stage::check_scoreboard(run, t));
}
