//! A dead player's menus close when its body is removed (death tick 20), not at the respawn (parity-read-player 5): the cursor stack and
//! the crafting grid fall as items there (`oracle_deadmenu` is the differential test of the packets).

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::Entity;
use mc_core::item::ItemStack;
use mc_server::Server;

/// How many marked cobblestones lie around (the stacks merge: the sum is what counts).
fn items(server: &Server) -> i32 {
    server.world.entity_map.values().filter_map(|e| match e {
        Entity::Item(i) if i.stack.id == 4 && i.stack.metadata == 77 => Some(i.stack.size),
        _ => None,
    }).sum()
}

/// The client's move packet of a tick (the player's tick runs from it: the dead body's too).
fn stand(server: &mut Server, idx: usize) {
    let t = server.net().ticks + 1;
    server.queue_incoming(idx, t, vec![10, 1]);
    server.tick();
}

#[test]
fn the_cursor_and_the_grid_fall_when_the_body_goes() {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 16);
    let idx = server.login("alice");
    for _ in 0..3 {
        server.tick();
    }
    let eid = server.net().players[idx].eid;
    // the client answers the login teleport with its position (its move packets count only after that)
    let (x, y, z, yaw, pitch) = match server.world.entity_map.get(&eid) {
        Some(Entity::Player(p)) => (p.base.x, p.base.y, p.base.z, p.base.yaw, p.living.pitch),
        _ => panic!("the player"),
    };
    let mut pk = vec![13u8];
    for v in [x, y, y + 1.62, z] {
        pk.extend_from_slice(&v.to_be_bytes());
    }
    pk.extend_from_slice(&yaw.to_be_bytes());
    pk.extend_from_slice(&pitch.to_be_bytes());
    pk.push(1);
    let t = server.net().ticks + 1;
    server.queue_incoming(idx, t, pk);
    server.tick();
    if let Some(Entity::Player(p)) = server.world.entity_map.get_mut(&eid) {
        p.inventory.cursor = Some(ItemStack::new(4, 3, 77));
        p.menu.grid[1] = Some(ItemStack::new(4, 1, 77));
        p.menu.grid[2] = Some(ItemStack::new(4, 1, 77));
    } else {
        panic!("the player");
    }
    // a chest two blocks away, opened (the window stays the player's `menu`)
    let (cx, cy, cz) = (x.floor() as i32, y.floor() as i32, z.floor() as i32 + 2);
    let t = server.net().ticks + 1;
    server.world_edit_at(t, |w| {
        w.set_block_with_metadata(cx, cy, cz, 54, 2, 2);
    });
    let mut pk = vec![15u8];
    pk.extend_from_slice(&cx.to_be_bytes());
    pk.push(cy as u8);
    pk.extend_from_slice(&cz.to_be_bytes());
    pk.push(1);
    pk.extend_from_slice(&(-1i16).to_be_bytes());
    pk.extend_from_slice(&[0, 0, 0]);
    let t = server.net().ticks + 1;
    server.queue_incoming(idx, t, pk);
    server.tick();
    if let Some(Entity::Player(p)) = server.world.entity_map.get(&eid) {
        assert!(p.open_menu.is_some(), "the chest is open");
    }
    let before = items(&server);
    assert!(server.damage_player_at(idx, 4, mc_core::world::mining::PlayerDamage::OutOfWorld, 100.0));
    for _ in 0..15 {
        stand(&mut server, idx);
    }
    assert_eq!(items(&server), before, "the body is still there: nothing dropped yet");
    for _ in 0..15 {
        stand(&mut server, idx);
    }
    assert_eq!(items(&server), before + 5, "the cursor stack and the two grid items fell");
    let Some(Entity::Player(p)) = server.world.entity_map.get(&eid) else { panic!("the body stays in the map") };
    assert!(p.inventory.cursor.is_none() && p.menu.grid[1].is_none() && p.menu.grid[2].is_none());
}
