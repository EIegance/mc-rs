//! The portal step of `Entity.baseTick` (play-test 2: "a player changing dimension outside the server's tick is not ported"):
//! - on the server a step the caller did not hoist leaves the change to the caller after the tick (`portal_change_pending`);
//! - on a client of a server (`World.isMultiplayer`) the whole portal block of `baseTick` is skipped: nothing counts, nothing changes.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::server;

#[test]
fn a_step_that_was_not_hoisted_is_left_to_the_caller() {
    let started = server::start_with(42, WorldGeneratorType::Default, true);
    let mut world = started.world;
    let spawn = world.spawn_point;
    let mut p = world.new_server_player("alice", spawn, 0, 1);
    // creative: no waiting (`getMaxNetherPortalTime` 0)
    p.abilities.invulnerable = true;
    p.base.in_portal = true;
    world.player_tick_player(&mut p);
    assert!(world.portal_change_pending, "the base tick found changeDimension due");
    assert!(!p.base.in_portal, "the flag is spent");
    assert!(p.base.portal_cooldown > 0 || p.base.portal_time == 0, "the cooldown of the portal step is set");
}

#[test]
fn a_client_world_has_no_portal_step() {
    let started = server::start_with(42, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.is_multiplayer = true;
    let spawn = world.spawn_point;
    let mut p = world.new_server_player("alice", spawn, 0, 1);
    p.abilities.invulnerable = true;
    p.base.in_portal = true;
    p.base.portal_time = 70;
    world.player_tick_player(&mut p);
    assert!(!world.portal_change_pending);
    assert_eq!(p.base.portal_time, 70, "nothing counted");
}
