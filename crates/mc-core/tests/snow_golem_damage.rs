//! The extension `snow-golem-damage` (SNOWGOLEM-DMG): a snowball a snow golem threw does the setting's damage to the mob it hits (1 is
//! half a heart; 0 is vanilla). A player's snowball does none, and a blaze takes at least the vanilla 3.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::{Entity, MobKind, ThrownEntity, ThrownKind};
use mc_core::server;

/// The damage a zombie takes from one snowball that falls onto it, thrown by another zombie (`by_snow_golem` as given).
fn zombie_damage(setting: i32, by_snow_golem: bool) -> f32 {
    let started = server::start_with(42, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.snow_golem_damage = setting;
    for x in -3..=3 {
        for z in -3..=3 {
            world.set_block_with_metadata(x, 199, z, 1, 0, 3);
        }
    }
    let zombie = world.new_animal(MobKind::Zombie, 0.5, 200.0, 0.5);
    let zombie_id = world.add_entity_id(Entity::PathMob(Box::new(zombie))).expect("the zombie is added");
    let thrower = world.new_animal(MobKind::Zombie, 8.5, 200.0, 8.5);
    let thrower_id = world.add_entity_id(Entity::PathMob(Box::new(thrower))).expect("the thrower is added");
    // (above the zombie's box: a throw that starts inside it does not clip it)
    let mut t = ThrownEntity::new(ThrownKind::Snowball, 0.5, 203.0, 0.5, world.entity_randoms);
    t.base.velocity_y = -0.4;
    t.thrower = Some(thrower_id);
    t.by_snow_golem = by_snow_golem;
    let snow_id = world.add_entity_id(Entity::Thrown(t)).expect("the snowball is added");
    for _ in 0..20 {
        world.tick_entities();
        if world.entity_map.get(&snow_id).is_none_or(|e| e.base().removed) {
            break;
        }
    }
    let Some(Entity::PathMob(z)) = world.entity_map.get(&zombie_id) else { panic!("the zombie is still in the world") };
    20.0 - z.living.health
}

/// A zombie's own armour (`LivingBase.armor`, 2) takes its share of any projectile's damage: (25 - 2) / 25 of the amount.
const ZOMBIE_SHARE: f32 = 23.0 / 25.0;

#[test]
fn a_snow_golems_snowball_hurts_a_zombie_by_the_setting() {
    let (vanilla, half_heart, five) = (zombie_damage(0, true), zombie_damage(1, true), zombie_damage(5, true));
    assert_eq!(vanilla, 0.0, "0 is vanilla");
    assert!((half_heart - ZOMBIE_SHARE).abs() < 1e-4, "the default 1 after the zombie's armour: {half_heart}");
    assert!((five - 5.0 * ZOMBIE_SHARE).abs() < 1e-4, "5 after the zombie's armour: {five}");
}

#[test]
fn a_players_snowball_does_no_setting_damage() {
    assert_eq!(zombie_damage(5, false), 0.0);
}
