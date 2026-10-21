//! Regressions of the panics `chaos_play` found (playtest hardening): a panic outside a packet handler ends the server.
//!
//! - A player in a boat that dies of the boat's landing (`rider_take_fall_damage`): the dying player's inventory spills as new entities, and
//!   the tracker offers them to every player of the world, this one among them - the player must still be in the entity map then.
//! - A player whose vehicle was removed in the very tick its connection ended (the rider still points at the gone vehicle until its next
//!   `Entity.tick`): saving it writes no `Riding` (`vehicle.writeNbt` is false for a removed vehicle) and the disconnect finds nothing to remove.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::Entity;
use mc_server::Server;

fn server_with_player() -> (Server, usize, u64, (f64, f64, f64)) {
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
        Some(Entity::Player(p)) => (p.base.x, p.base.y, p.base.z),
        _ => panic!("the player"),
    };
    (server, idx, eid, pos)
}

/// A boat at the player's feet, the player mounted on it.
fn mount_boat(server: &mut Server, eid: u64, pos: (f64, f64, f64), fall: f32) -> u64 {
    let mut boat = server.world.new_boat(pos.0, pos.1, pos.2);
    boat.base_mut().fall_distance = fall;
    let t = server.net().ticks + 1;
    assert!(server.add_entity_at(boat, t));
    let bid = server.world.entity_map.iter().find(|(_, e)| matches!(e, Entity::Boat(_))).map(|(id, _)| *id).expect("the boat");
    server.with_net(|_net, world| mc_server::handler::with_player(world, eid, |w, p| w.player_start_riding(p, Some(bid))));
    bid
}

#[test]
fn a_player_dying_of_a_boats_landing_does_not_panic_the_tracker() {
    let (mut server, _idx, eid, pos) = server_with_player();
    // a second player to look: the items spill in front of every viewer
    let _bob = server.login("bob");
    if let Some(Entity::Player(p)) = server.world.entity_map.get_mut(&eid) {
        p.living.health = 1.0;
        p.inventory.items[0] = Some(mc_core::item::ItemStack::new(4, 5, 0));
        p.inventory.items[1] = Some(mc_core::item::ItemStack::new(264, 2, 0));
    }
    mount_boat(&mut server, eid, (pos.0, pos.1 + 0.3, pos.2), 30.0);
    for _ in 0..20 {
        server.tick();
    }
    let dead = match server.world.entity_map.get(&eid) {
        Some(Entity::Player(p)) => p.living.health <= 0.0,
        _ => false,
    };
    assert!(dead, "the 30-block fall killed the rider");
    assert!(server.world.entity_map.values().any(|e| matches!(e, Entity::Item(i) if i.stack.id == 264)), "its inventory spilled");
}

#[test]
fn a_player_leaving_with_its_vehicle_already_gone_is_saved_and_removed() {
    let (mut server, idx, eid, _pos) = server_with_player();
    let dir = std::env::temp_dir().join(format!("mc-chaos-regress-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    server.net().player_dir = Some(dir.clone());
    // the rider points at a vehicle that left the world (the soak reached it twice, in a quit and in a kick; the vehicle field of a
    // rider whose own tick did not run since the vehicle's removal stays set)
    let gone = server.world.entity_map.keys().max().copied().unwrap() + 1000;
    if let Some(Entity::Player(p)) = server.world.entity_map.get_mut(&eid) {
        p.base.vehicle = Some(gone);
    }
    let t = server.net().ticks + 1;
    server.lost_connection(idx, t);
    for _ in 0..5 {
        server.tick();
    }
    assert!(server.net().players.is_empty());
    let bytes = std::fs::read(dir.join("alice.dat")).expect("the player file");
    let root = mc_core::nbt::read_compressed(&bytes).unwrap().compound;
    assert!(root.get("Riding").is_none(), "a removed vehicle is not written");
    let _ = std::fs::remove_dir_all(&dir);
}
