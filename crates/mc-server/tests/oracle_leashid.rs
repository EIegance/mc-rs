//! Differential test (COV3b): a leash whose holder is found by UUID (oracle/golden/worldleashid.golden, ScenarioLeashid): a pig with a
//! fixed UUID, a cow saved as leashed to that UUID (the holder is looked up within 10 blocks, the leash pulls the cow), a sheep leashed to a
//! UUID nobody has (the leash is dropped); the packets and every entity's state match the original's.

#[allow(dead_code)]
mod common;
mod stage;

#[test]
fn leashid_matches_oracle() {
    stage::run_stage("worldleashid.golden", 90, "leashid", |_, _| {});
}
