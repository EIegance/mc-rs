//! A player who quits (or is kicked) while dead, after the body left the world (`tickPostDeath`, 20 ticks after the death, D193), must
//! not leave a viewer without a connection in the trackers: the tick used to panic in `player_by_network_id` ("a connected player")
//! the next time a tracked entity sent a packet to its viewers (found by the mc_bot soak, D222).

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::Entity;
use mc_server::Server;

#[test]
fn a_player_who_quits_dead_does_not_break_the_trackers() {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 16);
    server.net().arbitrary_attr_hashes = true;
    let alice = server.login("alice");
    let bob = server.login("bob");
    for _ in 0..10 {
        server.tick();
    }
    let t = server.net().ticks + 1;
    assert!(server.damage_player_at(alice, t, mc_core::world::mining::PlayerDamage::OutOfWorld, 100.0));
    // the state 20 ticks after the death: the body is flagged removed and has left the world's entity list (the real thing is
    // reached by the client's move packets; the soak did it for real), the client has not asked for the respawn
    let aeid = server.net().players[alice].eid;
    if let Some(Entity::Player(p)) = server.world.entity_map.get_mut(&aeid) {
        p.base.removed = true;
    }
    server.world.entity_order.retain(|&e| e != aeid);
    // a new tracked entity near: it is offered to every player of the world, the dead one too
    let beid = server.net().players[bob].eid;
    let (x, y, z) = match server.world.entity_map.get(&beid) {
        Some(Entity::Player(p)) => (p.base.x, p.base.shape.min_y, p.base.z),
        _ => panic!("the player"),
    };
    let cart = server.world.new_minecart(0, x, y, z);
    let t = server.net().ticks + 1;
    assert!(server.add_entity_at(cart, t));
    for _ in 0..3 {
        server.tick();
    }
    let t = server.net().ticks + 1;
    server.lost_connection(alice, t);
    // the cart sends its periodic position packet to its viewers (every 60 ticks)
    for _ in 0..130 {
        server.tick();
    }
    assert_eq!(server.net().players.len(), 1);
}

/// Two players who track each other leave in one tick (the soak's bots quitting together): the removal of the first tells the viewers
/// of its entity, and the second is one of them but has no connection any more.
#[test]
fn two_players_leaving_in_one_tick_do_not_break_the_trackers() {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 16);
    server.net().arbitrary_attr_hashes = true;
    let a = server.login("alice");
    let _b = server.login("bob");
    let _c = server.login("carol");
    for _ in 0..10 {
        server.tick();
    }
    let t = server.net().ticks + 1;
    // (the connection phase of one tick: both handlers see the end of their streams)
    server.lost_connection(a, t);
    server.lost_connection(0, t);
    for _ in 0..130 {
        server.tick();
    }
    assert_eq!(server.net().players.len(), 1);
}
