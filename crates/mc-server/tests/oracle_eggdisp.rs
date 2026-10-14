//! Differential test (D196): a dispenser throws out a spawn egg with a display name (oracle/golden/worldeggdisp.golden,
//! ScenarioEggdisp). Powered twice by a redstone block, it spawns a pig in front of it each time; the mob is named after it
//! is added (`setCustomName(getHoverName())`). The packets of both connections and every entity's state match the original's.

mod common;
mod stage;

use mc_core::entity::Entity;

#[test]
fn eggdisp_matches_oracle() {
    let mut named = 0usize;
    stage::run_stage("worldeggdisp.golden", 60, "eggdisp", |run, t| {
        if t == 59 {
            named = run.server.world.entity_map.values().filter(|e| matches!(e, Entity::PathMob(m) if m.living.custom_name.to_string() == "Dispo")).count();
        }
    });
    assert_eq!(named, 2, "two named pigs");
}
