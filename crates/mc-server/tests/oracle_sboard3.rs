//! Differential test (D22x): arrows and teams (oracle/golden/worldsboard3.golden, ScenarioSboard3) - the shooter's team decides
//! whether its arrows hit its own members (an arrow flies through them with friendly fire off), the arrows kill the victim
//! ("death.attack.arrow" with display names, playerKillCount / totalKillCount of the shooter, deathCount of the victim).

mod common;
mod stage;

#[test]
fn sboard3_matches_oracle() {
    stage::run_stage("worldsboard3.golden", 230, "sboard3", |run, t| stage::check_scoreboard(run, t));
}
