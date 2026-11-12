//! Regressions of the panics `packet_fuzz` found (crash hunt): each test is the minimal state a player (or an operator's command) can make.
//!
//! - A piston block whose metadata names a direction past the six (`/setblock ~ ~ ~ piston 14`, an extension command; vanilla has no way to
//!   make one but NBT editing and throws an ArrayIndexOutOfBounds in `PistonBaseBlock.push` / the retract branch): the block event it
//!   schedules ended the server's tick. Such a piston does nothing.
//! - A hopper with a facing past the six (`/setblock ~ ~ ~ hopper 6`): the same ArrayIndexOutOfBounds in vanilla's `pushItem`; it pushes nowhere.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::Entity;
use mc_server::Server;

fn server_with_player() -> (Server, usize, (i32, i32, i32)) {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 16);
    server.net().arbitrary_attr_hashes = true;
    let idx = server.login("alice");
    for _ in 0..10 {
        server.tick();
    }
    let eid = server.net().players[idx].eid;
    let pos = match server.world.entity_map.get(&eid) {
        Some(Entity::Player(p)) => (p.base.x.floor() as i32, p.base.y.floor() as i32, p.base.z.floor() as i32),
        _ => panic!("the player"),
    };
    (server, idx, pos)
}

#[test]
fn a_piston_with_a_direction_past_six_does_nothing() {
    let (mut server, _idx, (px, py, pz)) = server_with_player();
    // (a redstone block beside each: powered, the piston asks for an extension; the unpowered ones ask for a retraction)
    let mut x = px + 3;
    for id in [29, 33] {
        for meta in [6, 7, 14, 15] {
            server.world.set_block_with_metadata(x, py, pz, id, meta, 3);
            server.world.set_block_with_metadata(x, py + 1, pz, 152, 0, 3);
            x += 2;
        }
    }
    for _ in 0..10 {
        server.tick();
    }
    // (an unpowered one that is told it extended: the retraction branch)
    server.world.set_block_with_metadata(px - 3, py, pz, 29, 14, 3);
    for _ in 0..10 {
        server.tick();
    }
}

#[test]
fn a_hopper_with_a_facing_past_six_pushes_nowhere() {
    let (mut server, _idx, (px, py, pz)) = server_with_player();
    for (i, meta) in [6, 7, 14, 15].into_iter().enumerate() {
        server.world.set_block_with_metadata(px + 3 + 2 * i as i32, py, pz, 154, meta, 3);
    }
    for _ in 0..30 {
        server.tick();
    }
}
