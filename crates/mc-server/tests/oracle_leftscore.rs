//! Differential test (T2, N2): the second player shoots arrows at the first player and a chicken and loses its connection while
//! they fly; the kill credit of the player that left (statistics, `totalKillCount` / `playerKillCount`, the death message with team
//! prefixes, the shooter's team deciding about friendly fire) matches the original's (oracle/golden/worldleftscore.golden,
//! ScenarioLeftscore).

mod common;
mod stage;

#[test]
fn leftscore_matches_oracle() {
    stage::run_stage("worldleftscore.golden", 160, "leftscore", stage::check_scoreboard);
}
