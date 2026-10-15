//! Differential test (D22x): tame wolves and teams (oracle/golden/worldsboard4.golden, ScenarioSboard4) - the wolves of an
//! owner do not take the side of a wolf hit by a player of the owner's team (`RevengeGoal`: `!isInSameTeam`, a tamed pet has its
//! owner's team), they do once that player has left the team; a wolf takes its owner's side in a fight between players
//! (`WolfEntity.shouldAttack`: `PlayerEntity.canAttack`).

mod common;
mod stage;

#[test]
fn sboard4_matches_oracle() {
    stage::run_stage("worldsboard4.golden", 330, "sboard4", |run, t| stage::check_scoreboard(run, t));
}
