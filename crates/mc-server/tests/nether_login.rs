//! A player file with `Dimension: -1` (D156): `PlayerManager.onLogin` puts the player in the Nether's world (its chunk map,
//! tracker and player list); the server ticks with the player there; a player that dies in the Nether respawns in the overworld, and the file written when it leaves says 0.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::Entity;
use mc_server::Server;

#[test]
fn a_player_saved_in_the_nether_logs_in_there() {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let spawn = world.spawn_point;
    // the player file: a player standing in the Nether at (40.5, 70, 40.5)
    let mut p = world.new_server_player("alice", spawn, 16, 0);
    p.base.dimension = -1;
    mc_core::world::World::update_position_and_angles(&mut p.base, &mut p.living, 40.5, 70.0, 40.5, 0.0, 0.0);
    let raw = mc_core::nbt::write_ref(&mc_jvm::JString::new(), &mc_core::entity_nbt::write_player(&p)).unwrap();
    let dir = std::env::temp_dir().join(format!("mc-nether-login-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("players")).unwrap();
    std::fs::write(dir.join("players").join("alice.dat"), mc_core::compression::gzip_compress(&raw)).unwrap();

    let mut server = Server::new(world, 3, 20, 16);
    server.enable_nether(3, 77, 0x5DEECE6, 300);
    server.net().player_dir = Some(dir.join("players"));
    let idx = server.login("alice");
    assert_eq!(server.net().players[idx].dim, -1);
    let eid = server.net().players[idx].eid;
    // the world slot holds the overworld again; the player is in the other one
    assert_eq!(server.world.dimension, 0);
    assert!(!server.world.entity_map.contains_key(&eid));
    assert!(server.with_nether(|w| matches!(w.entity_map.get(&eid), Some(Entity::Player(_)))));
    for _ in 0..40 {
        server.tick();
    }
    assert!(server.with_nether(|w| w.loaded_chunk_count() > 0));
    // a save while the player is in the Nether writes its file there
    let _ = std::fs::remove_file(dir.join("players").join("alice.dat"));
    server.save_players();
    let bytes = std::fs::read(dir.join("players").join("alice.dat")).unwrap();
    let root = mc_core::nbt::read_compressed(&bytes).unwrap().compound;
    assert_eq!(root.get_int("Dimension").unwrap(), -1);
    // dying there: the respawn (the client's status 1) puts a new player in the overworld
    assert!(server.damage_player_at(idx, 41, mc_core::world::mining::PlayerDamage::OutOfWorld, 100.0));
    for _ in 0..5 {
        server.tick();
    }
    let t = server.net().ticks + 1;
    server.queue_incoming(idx, t, vec![205, 1]);
    server.tick();
    assert_eq!(server.net().players[idx].dim, 0);
    let eid = server.net().players[idx].eid;
    assert!(matches!(server.world.entity_map.get(&eid), Some(Entity::Player(_))));
    assert!(!server.with_nether(|w| w.entity_map.values().any(|e| matches!(e, Entity::Player(_)))));
    for _ in 0..5 {
        server.tick();
    }
    // leaving writes the file with the dimension
    server.lost_connection(idx, 41);
    let bytes = std::fs::read(dir.join("players").join("alice.dat")).unwrap();
    let root = mc_core::nbt::read_compressed(&bytes).unwrap().compound;
    assert_eq!(root.get_int("Dimension").unwrap(), 0);
    let _ = std::fs::remove_dir_all(&dir);
}
