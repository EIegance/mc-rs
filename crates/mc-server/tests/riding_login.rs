//! A player saved while riding (D195): `PlayerManager.remove` writes `Riding` and removes the vehicle; `PlayerManager.onLogin` makes
//! the vehicle again from it, adds it (`teleporting`: whatever its chunk) and puts the player on it.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::Entity;
use mc_server::Server;

#[test]
fn a_player_who_left_on_a_minecart_logs_in_on_a_new_one() {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let dir = std::env::temp_dir().join(format!("mc-riding-login-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut server = Server::new(world, 3, 20, 16);
    server.net().player_dir = Some(dir.join("players"));
    let idx = server.login("rider");
    let eid = server.net().players[idx].eid;
    for _ in 0..3 {
        server.tick();
    }
    let (x, y, z) = match server.world.entity_map.get(&eid) {
        Some(Entity::Player(p)) => (p.base.x, p.base.shape.min_y, p.base.z),
        _ => panic!("the player"),
    };
    let cart = server.world.new_minecart(0, x, y, z);
    let t = server.net().ticks + 1;
    assert!(server.add_entity_at(cart, t));
    let vid = *server.world.entity_map.iter().find(|(_, e)| matches!(e, Entity::Minecart(_))).map(|(k, _)| k).expect("the cart");
    server.with_net(|_net, world| {
        mc_server::handler::with_player(world, eid, |w, p| w.player_start_riding(p, Some(vid)));
    });
    for _ in 0..2 {
        server.tick();
    }
    // the player is on the cart; it leaves
    assert!(matches!(server.world.entity_map.get(&eid), Some(Entity::Player(p)) if p.base.vehicle == Some(vid)));
    let t = server.net().ticks + 1;
    server.lost_connection(idx, t);
    assert!(!server.world.entity_map.values().any(|e| matches!(e, Entity::Minecart(_))), "the vehicle left with its rider");
    let bytes = std::fs::read(dir.join("players").join("rider.dat")).unwrap();
    let root = mc_core::nbt::read_compressed(&bytes).unwrap().compound;
    assert!(root.contains("Riding"), "the file says what the player rode");
    // the next login: the cart is made again and the player rides it
    let idx = server.login("rider");
    let eid = server.net().players[idx].eid;
    let vehicle = match server.world.entity_map.get(&eid) {
        Some(Entity::Player(p)) => p.base.vehicle.expect("the player rides"),
        _ => panic!("the player"),
    };
    match server.world.entity_map.get(&vehicle) {
        Some(Entity::Minecart(m)) => assert!(m.base.rider.is_some(), "the cart carries its rider"),
        other => panic!("the vehicle is a minecart, not {:?}", other.map(|_| "something else")),
    }
    for _ in 0..3 {
        server.tick();
    }
    let _ = std::fs::remove_dir_all(&dir);
}
