//! Differential test (D197): the protection enchantments (oracle/golden/worldprotect.golden, ScenarioProtect). Every damage a
//! living entity takes above 0 draws from the static `EnchantmentHelper.RANDOM` (`modifyProtection`: the sum of the worn pieces'
//! protection, fire protection, feather falling, blast protection and projectile protection, capped at 25, as `(sum + 1) >> 1`
//! plus `nextInt((sum >> 1) + 1)`, at most 20 counting). A zombie's blows, lava and the burning (fire protection also shortens
//! it), a blast (a nether star spared by it), two falls, a pig and a zombie in blast-protection gear beside a second blast, and
//! a skeleton's arrows hurt a player in enchanted armour; the packets of both connections and every entity's state match the
//! original's.

mod common;
mod stage;

use mc_core::entity::Entity;

#[test]
fn protect_matches_oracle() {
    let mut hurt = 0;
    let mut last = 20.0f32;
    let mut died = false;
    let mut star_after_blast = false;
    stage::run_stage("worldprotect.golden", 420, "protect", |run, t| {
        if t == 190 {
            // the blast of 180 spared the nether star (`ItemEntity.takeDamage`: an explosive source does nothing to it)
            star_after_blast = run.server.world.entity_map.values().any(|e| matches!(e, Entity::Item(i) if i.stack.id == 399 && !i.base.removed));
        }
        let eid = run.eid;
        if let Some(Entity::Player(p)) = run.server.world.entity_map.get(&eid) {
            if p.living.health < last {
                hurt += 1;
            }
            last = p.living.health;
            died |= p.living.health <= 0.0;
        }
    });
    assert!(hurt >= 10, "the player was hurt {hurt} times");
    assert!(!died, "the player survived");
    assert!(star_after_blast, "the nether star survived the blast");
}

#[test]
fn protect2_matches_oracle() {
    stage::run_stage("worldprotect2.golden", 420, "protect2", |_run, _t| {});
}
