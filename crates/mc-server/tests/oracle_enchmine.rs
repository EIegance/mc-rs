//! Differential test (D187): a survival player mines with enchanted tools (silk touch, fortune, efficiency, unbreaking):
//! ores, glass, ice, plants, crops, leaves and more (oracle/golden/worldenchmine.golden, ScenarioEnchmine). The packets of
//! both connections and every entity's state match the original's.

mod common;
mod stage;

#[test]
fn enchmine_matches_oracle() {
    stage::run_stage("worldenchmine.golden", 1100, "enchmine", |_run, _t| {});
}
