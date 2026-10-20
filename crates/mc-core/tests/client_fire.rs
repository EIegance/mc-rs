//! `Entity.baseTick` on a client of a server (`World.isMultiplayer`), P8-7: the burning timer is 0 there and the synced flag 0 (set by
//! the server's packet 40) is not written by the client's own tick, so `isOnFire()` of the client's own body is the server's word.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::server;

fn client_player() -> (mc_core::world::World, mc_core::entity::PlayerEntity) {
    let started = server::start_with(42, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.is_multiplayer = true;
    let spawn = world.spawn_point;
    let p = world.new_server_player("alice", spawn, 0, 1);
    (world, p)
}

#[test]
fn a_clients_flag_from_the_server_survives_its_tick_and_its_timer_is_zero() {
    let (mut world, mut p) = client_player();
    p.base.fire_flag = true;
    p.base.on_fire_timer = 100;
    for _ in 0..3 {
        world.player_tick_player(&mut p);
    }
    assert!(p.base.fire_flag, "the client's tick leaves the synced flag alone");
    assert!(p.base.on_fire_timer <= 0, "a client's timer is 0 (`Entity.move` then sets -safeOnFireTime: {})", p.base.on_fire_timer);
    assert_eq!(p.living.health, p.living.max_health, "and no fire damage is taken here");
}

#[test]
fn a_server_players_flag_follows_its_timer() {
    let started = server::start_with(42, WorldGeneratorType::Default, true);
    let mut world = started.world;
    let spawn = world.spawn_point;
    let mut p = world.new_server_player("alice", spawn, 0, 1);
    p.base.on_fire_timer = 100;
    world.player_tick_player(&mut p);
    assert!(p.base.fire_flag && p.base.on_fire_timer == 99);
}

#[test]
fn a_client_in_lava_takes_no_damage_of_its_own_but_has_the_timer_after_the_tick() {
    // `takeLavaDamage`: `takeDamage` is false on a client (`LivingEntity.damage`); `setOnFireFor(15)` still sets the timer, which
    // `isOnFire()` reads at the draw until the next tick's `baseTick` puts it to 0
    let (mut world, mut p) = client_player();
    p.spawn_protection_ticks = 0;
    let (x, y, z) = (p.base.x.floor() as i32, p.base.y.floor() as i32, p.base.z.floor() as i32);
    for dy in 0..2 {
        world.set_block_with_metadata(x, y + dy, z, 11, 0, 2);
    }
    world.player_tick_player(&mut p);
    assert_eq!(p.living.health, p.living.max_health, "no damage on a client");
    assert!(p.base.on_fire_timer > 0, "set on fire for 15 seconds: {}", p.base.on_fire_timer);
}
