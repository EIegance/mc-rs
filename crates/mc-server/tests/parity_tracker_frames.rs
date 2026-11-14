//! Parity fixes of the entity tracker (parity-read-tracking audit, 2026-11-12), every extension off.
//!
//! 1. An item frame holding a filled map offers the map to the players of ITS OWN world only (`TrackedEntity.tick`: `players` =
//!    `this.world.players`). The port used to hand it every server player, and `map_tick_holder` panicked on the id of a player of
//!    another dimension.
//! 2. `TrackedEntity.updatePlayer` sends the velocity packet before the attach, leash and equipment packets.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::{Entity, HangingEntity};
use mc_core::item::ItemStack;
use mc_server::Server;

fn started() -> Server {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.spawn_monsters = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 16);
    server.enable_nether(3, 77, 0x5DEECE6, 300);
    server.net().arbitrary_attr_hashes = true;
    server
}

fn player_pos(server: &mut Server, idx: usize) -> (i32, i32, i32) {
    let eid = server.net().players[idx].eid;
    match server.world.entity_map.get(&eid) {
        Some(Entity::Player(p)) => (p.base.x.floor() as i32, p.base.y.floor() as i32, p.base.z.floor() as i32),
        _ => panic!("the player is in the overworld"),
    }
}

#[test]
fn a_map_frame_ignores_the_players_of_other_dimensions() {
    let mut server = started();
    let alice = server.login("alice");
    let bob = server.login("bob");
    for _ in 0..3 {
        server.tick();
    }
    let (px, py, pz) = player_pos(&mut server, alice);
    // bob goes to the Nether; the frame with a map hangs next to alice in the overworld spawn chunks
    let t = server.net().ticks + 1;
    assert!(server.change_dimension_at(bob, t, -1));
    server.tick();
    assert_eq!(server.net().players[bob].dim, -1);
    let t = server.net().ticks + 1;
    server.world_edit_at(t, |w| {
        let mut frame = HangingEntity::bare(false, 1);
        (frame.block_x, frame.block_y, frame.block_z) = (px, py + 1, pz + 2);
        frame.set_direction(0);
        frame.set_display_item(&ItemStack::new(mc_core::world::maps::FILLED_MAP, 1, 0));
        assert!(w.add_entity(Entity::Hanging(frame)));
    });
    server.net().players[alice].sent.clear();
    server.net().players[bob].sent.clear();
    for _ in 0..40 {
        // (the frame's tracker ticks every 10th tick: the old code panicked on the first one)
        server.tick();
    }
    let maps = |s: &mut Server, i: usize| s.net().players[i].sent.iter().filter(|p| p.id == 131).count();
    assert!(maps(&mut server, alice) > 0, "the player of the frame's world gets the map");
    assert_eq!(maps(&mut server, bob), 0, "the player of the Nether does not");
}

#[test]
fn the_velocity_packet_comes_before_the_attach_packet() {
    let mut server = started();
    let alice = server.login("alice");
    for _ in 0..3 {
        server.tick();
    }
    let (px, py, pz) = player_pos(&mut server, alice);
    let t = server.net().ticks + 1;
    server.net().players[alice].sent.clear();
    // an item riding another item (nothing in vanilla does: the order is only observable like this); the add offers it to alice at once
    server.world_edit_at(t, |w| {
        let mk = || mc_core::entity::ItemEntity::new(px as f64 + 3.5, py as f64 + 1.0, pz as f64 + 3.5, ItemStack::new(1, 1, 0));
        let cart = w.add_entity_id(Entity::Item(mk())).expect("added");
        let mut rider = mk();
        rider.base.vehicle = Some(cart);
        let it = w.add_entity_id(Entity::Item(rider)).expect("added");
        w.entity_map.get_mut(&cart).unwrap().base_mut().rider = Some(it);
    });
    for _ in 0..3 {
        server.tick();
    }
    let ids: Vec<u8> = server.net().players[alice].sent.iter().map(|p| p.id).filter(|&i| matches!(i, 23 | 28 | 39 | 40)).collect();
    let first_attach = ids.iter().position(|&i| i == 39).expect("an attach packet");
    // (add 23, data 40, velocity 28, attach 39: the packet right before the attach is the velocity)
    assert!(first_attach > 0 && ids[first_attach - 1] == 28, "the velocity packet precedes the attach packet: {ids:?}");
}
