//! Differential test (D196): spawn eggs with a display name (oracle/golden/worldeggnamed.golden, ScenarioEggnamed). A pig,
//! a cow (named with the empty string) and a chicken appear named on the floor, a sheep unnamed, and cows named "Water" on
//! a water block (`SpawnEggItem.useOn` / `startUsing`: `setCustomName(getHoverName())` after the mob is added: the spawn
//! packet has no name, the metadata comes after). The packets of both connections and every entity's state match the
//! original's.

mod common;
mod stage;

use mc_core::entity::Entity;

#[test]
fn eggnamed_matches_oracle() {
    let mut names = std::collections::BTreeSet::new();
    stage::run_stage("worldeggnamed.golden", 130, "eggnamed", |run, _t| {
        for e in run.server.world.entity_map.values() {
            if let Entity::PathMob(m) = e {
                names.insert(m.living.custom_name.to_string());
            }
        }
    });
    let want: std::collections::BTreeSet<String> = ["", "Porky", "Chick", "Water"].iter().map(|s| s.to_string()).collect();
    assert_eq!(names, want);
}
