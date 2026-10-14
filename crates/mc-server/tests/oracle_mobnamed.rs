//! Differential test (D197): a named stack in a mob's hand in a death message (oracle/golden/worldmobnamed.golden,
//! ScenarioMobnamed; worldmobnamed2.golden, ScenarioMobnamed2). A skeleton holding a bow named "Sniper" shoots the player to
//! death: `ProjectileDamageSource.getDeathMessage` has the variant `death.attack.arrow.item`. A zombie holding a sword named
//! "Cleaver" kills him: `death.attack.mob.item` does not exist, so the message is the plain `death.attack.mob`. The packets of
//! both connections and every entity's state match the original's.

mod common;
mod stage;

use mc_core::entity::Entity;

fn run(golden: &str, name: &str) {
    let mut died = false;
    stage::run_stage(golden, 220, name, |run, _t| {
        let eid = run.eid;
        if let Some(Entity::Player(p)) = run.server.world.entity_map.get(&eid) {
            died |= p.living.health <= 0.0;
        }
    });
    assert!(died, "the player died");
}

#[test]
fn mobnamed_matches_oracle() {
    run("worldmobnamed.golden", "mobnamed");
}

#[test]
fn mobnamed2_matches_oracle() {
    run("worldmobnamed2.golden", "mobnamed2");
}
