//! Differential test (D22x): the criteria and the teams in play (oracle/golden/worldsboard2.golden, ScenarioSboard2) - a
//! kill, Absorption and damage under the `health` criterion, `/kill` and the respawn under `deathCount`, a player killed by a
//! player under `playerKillCount` and `totalKillCount`, friendly fire refused and allowed by the victim's team, a
//! player of another team hit, a team's prefix and suffix in chat, join, leave and death messages, and `scoreboard.dat`.

mod common;
mod stage;

#[test]
fn sboard2_matches_oracle() {
    stage::run_stage("worldsboard2.golden", 300, "sboard2", |run, t| stage::check_scoreboard(run, t));
}
