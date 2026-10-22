//! A boat of a multiplayer client that the client drives (`empty` false: the local player rides it; an empty one only eases to
//! the server's packets and never moves through `Entity.move`) and that drifts into a nether portal block (`Entity.move` -> `doBlockCollisions` ->
//! `PortalBlock.onEntityCollision` -> `onPortalCollision`). Before this the client's boat tick called `move_entity`, whose guard
//! panicked on any nether portal touch. On a client the call sets `inPortal` (or renews a running cooldown) and, `isMultiplayer`,
//! leaves `facing` alone; the client's `baseTick` has no portal step, so nothing else follows.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::BoatEntity;
use mc_core::server;

fn client_world_with_portal() -> mc_core::world::World {
    let started = server::start_with(42, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.is_multiplayer = true;
    for x in -3..=3 {
        for z in -3..=3 {
            world.set_block_with_metadata(x, 199, z, 1, 0, 3);
        }
    }
    // a lone portal block (no neighbour update: flags 2) in the boat's way
    world.set_block_with_metadata(1, 200, 0, 90, 2, 2);
    world
}

#[test]
fn client_boat_touching_a_portal_sets_in_portal_and_keeps_its_facing() {
    let mut world = client_world_with_portal();
    let mut b = BoatEntity::new(0.0, 200.0, 0.5, world.entity_randoms);
    b.empty = false;
    b.base.velocity_x = 0.3;
    let facing = b.base.facing;
    for _ in 0..12 {
        world.boat_client_tick(&mut b, None);
        if b.base.in_portal {
            break;
        }
    }
    assert!(b.base.in_portal, "the boat moved into the portal block: x = {}", b.base.x);
    assert_eq!(b.base.facing, facing, "isMultiplayer: `facing` is not set");
}

#[test]
fn client_boat_in_a_portal_cooldown_renews_it() {
    let mut world = client_world_with_portal();
    let mut b = BoatEntity::new(0.0, 200.0, 0.5, world.entity_randoms);
    b.empty = false;
    b.base.velocity_x = 0.3;
    b.base.portal_cooldown = 5;
    for _ in 0..12 {
        world.boat_client_tick(&mut b, None);
    }
    assert!(!b.base.in_portal, "a cooldown running: inPortal is not set");
    assert_eq!(b.base.portal_cooldown, 900, "the cooldown is renewed to getPortalCooldown()");
}

#[test]
fn client_boat_with_a_rider_in_a_portal_is_left_alone() {
    // PortalBlock.onEntityCollision: `entity.rider == null` fails; the move itself must not trip over the touch
    let mut world = client_world_with_portal();
    let mut b = BoatEntity::new(0.0, 200.0, 0.5, world.entity_randoms);
    b.empty = false;
    b.base.rider = Some(7);
    b.base.velocity_x = 0.3;
    for _ in 0..12 {
        world.boat_client_tick(&mut b, Some((0.0, 0.0)));
    }
    assert!(b.base.x > 0.2, "the boat moved into the portal block: x = {}", b.base.x);
    assert!(!b.base.in_portal);
    assert_eq!(b.base.portal_cooldown, 0);
}
