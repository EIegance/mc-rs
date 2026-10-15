//! A player who quits (or is kicked) while dead, after the body left the world (`tickPostDeath`, 20 ticks after the death), must not
//! leave a viewer without a connection in the trackers: the tick used to panic in `player_by_network_id` ("a connected player")
//! the next time a tracked entity sent a packet to its viewers (found by the mc_bot soak, D219).

use mc_core::biome_layer::WorldGeneratorType;
use mc_server::Server;

#[test]
fn a_player_who_quits_dead_does_not_break_the_trackers() {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 16);
    let alice = server.login("alice");
    let _bob = server.login("bob");
    for _ in 0..10 {
        server.tick();
    }
    let t = server.net().ticks + 1;
    assert!(server.damage_player_at(alice, t, mc_core::world::mining::PlayerDamage::OutOfWorld, 100.0));
    // the body leaves the world 20 ticks after the death; the client has not asked for the respawn
    for _ in 0..30 {
        server.tick();
    }
    let t = server.net().ticks + 1;
    server.lost_connection(alice, t);
    // bob's entity sends its periodic position packet to its viewers (every 60 ticks)
    for _ in 0..130 {
        server.tick();
    }
    assert_eq!(server.net().players.len(), 1);
}
