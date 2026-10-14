//! Differential test (D197): thorns on a mob victim and from arrows (oracle/golden/worldthornsmob.golden, ScenarioThornsmob).
//! The player strikes three zombies in thorns gear (the helmet one point from breaking, unbreaking III, a thorns sword in the
//! hand), shoots a pig in a thorns chestplate with a bow, and a skeleton's arrows hit him in thorns armour: each blow or arrow
//! that hurts rolls `ThornsEnchantment.applyDamageWildcard` (the blow's attacker's Random, the arrow's own), hurts the attacker
//! or the shooter, and wears the first piece with thorns. The packets of both connections and every entity's state match the
//! original's.

mod common;
mod stage;

use mc_core::entity::Entity;

#[test]
fn thornsmob_matches_oracle() {
    let mut hurt = 0;
    let mut last = 20.0f32;
    stage::run_stage("worldthornsmob.golden", 420, "thornsmob", |run, _t| {
        let eid = run.eid;
        if let Some(Entity::Player(p)) = run.server.world.entity_map.get(&eid) {
            if p.living.health < last {
                hurt += 1;
            }
            last = p.living.health;
        }
    });
    assert!(hurt >= 3, "the player was hurt {hurt} times");
}
