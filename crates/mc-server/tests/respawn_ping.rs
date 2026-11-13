//! `PlayerManager.respawn` makes a new `ServerPlayerEntity`, whose `ping` starts at 0 (parity-read-player 4): the tab list bars of a
//! player who just respawned start again (the keep-alive answers average into the new value, `(ping * 3 + delay) / 4`). The ping is the
//! wall-time round trip of the keep-alive, so only the reset can be tested here, not the climb.

use mc_core::biome_layer::WorldGeneratorType;
use mc_server::Server;

#[test]
fn a_respawned_player_starts_at_ping_zero() {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 16);
    let idx = server.login("alice");
    server.tick();
    server.net().players[idx].ping = 123;
    assert!(server.damage_player_at(idx, 2, mc_core::world::mining::PlayerDamage::OutOfWorld, 100.0));
    for _ in 0..5 {
        server.tick();
    }
    assert_eq!(server.net().players[idx].ping, 123, "dead: still the old player");
    let t = server.net().ticks + 1;
    server.queue_incoming(idx, t, vec![205, 1]);
    server.tick();
    assert_ne!(server.net().players[idx].eid, 0, "respawned");
    assert_eq!(server.net().players[idx].ping, 0, "a new ServerPlayerEntity");
}
