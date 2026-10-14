//! Differential test (D196): a named zombie kills a player in thorns armour (oracle/golden/worldnamedkill.golden,
//! ScenarioNamedkill). The zombie from a spawn egg named "Bob" walks up to the player and hits him; each hit rolls the thorns
//! of his armour (`ThornsEnchantment.applyDamageWildcard`: the zombie's damage, sound and knockback, the chestplate's
//! wear); when the player dies the message is "death.attack.mob" with the zombie's custom name. The packets of both
//! connections and every entity's state match the original's.

mod common;
mod stage;

use mc_core::entity::Entity;

#[test]
fn namedkill_matches_oracle() {
    let mut thorns_hurt = false;
    let mut last_health = 20.0f32;
    let mut died = false;
    stage::run_stage("worldnamedkill.golden", 200, "namedkill", |run, _t| {
        let eid = run.eid;
        if let Some(Entity::Player(p)) = run.server.world.entity_map.get(&eid) {
            died |= p.living.health <= 0.0;
            last_health = p.living.health;
        }
        for e in run.server.world.entity_map.values() {
            if let Entity::PathMob(m) = e {
                thorns_hurt |= m.living.health < m.living.max_health;
            }
        }
    });
    assert!(died, "the player died (health {last_health})");
    assert!(thorns_hurt, "the thorns hurt the zombie");
}
