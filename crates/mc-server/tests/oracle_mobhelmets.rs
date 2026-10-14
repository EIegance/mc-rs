//! Differential test (D194): zombies and skeletons in the daylight, with and without helmets
//! (oracle/golden/worldmobhelmets.golden, ScenarioMobhelmets). A helmet stops the burning and takes `nextInt(2)` damage per
//! roll (breaking with the break sound and particles' draws); fire protection on any worn piece shortens the burn. The packets
//! of both connections and every entity's state match the original's.

mod common;
mod stage;

#[test]
fn mobhelmets_matches_oracle() {
    stage::run_stage("worldmobhelmets.golden", 340, "mobhelmets", |_run, _t| {});
}
