//! A thrown snowball hitting a boat (`ProjectileEntity.tick` selects it: `hasCollision` is true for a boat that is not
//! removed; `SnowballEntity.onCollision` calls `takeDamage(DamageSource.thrown(this, thrower), 0)`, which for a
//! `BoatEntity` swings it, sets the damage timer to 10 and adds 0 damage). Before the port knew boats on this path the
//! projectile reached `unreachable!("an entity without collision")` after the boat had been taken out of the entity map,
//! so the boat vanished from the world.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::{Entity, ThrownEntity, ThrownKind};
use mc_core::server;

#[test]
fn snowball_hitting_a_boat_leaves_it_in_the_world() {
    let started = server::start_with(42, WorldGeneratorType::Default, true);
    let mut world = started.world;
    for x in -2..=2 {
        for z in -2..=2 {
            world.set_block_with_metadata(x, 199, z, 1, 0, 3);
        }
    }
    let boat = world.new_boat(0.5, 200.0, 0.5);
    let boat_id = world.add_entity_id(boat).expect("the boat is added");
    // a dispensed snowball (no thrower) coming down onto the boat
    let mut t = ThrownEntity::new(ThrownKind::Snowball, 0.5, 202.0, 0.5, world.entity_randoms);
    t.base.velocity_y = -0.4;
    let snow_id = world.add_entity_id(Entity::Thrown(t)).expect("the snowball is added");
    let mut hit_at = None;
    for tick in 0..20 {
        world.tick_entities();
        if world.entity_map.get(&snow_id).is_none_or(|e| e.base().removed) {
            hit_at = Some(tick);
            break;
        }
    }
    assert!(hit_at.is_some(), "the snowball meets the boat and is removed");
    let Some(Entity::Boat(b)) = world.entity_map.get(&boat_id) else { panic!("the boat is still in the world") };
    assert!(!b.base.removed, "a boat hit by a snowball is not removed");
    assert_eq!(b.damage, 0.0, "a snowball adds 0 damage to a boat");
}
