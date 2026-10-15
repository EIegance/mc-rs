//! A player that falls out of the End (or dies there) and respawns (play-test 2): the server runs the death in the End's world,
//! `PlayerManager.respawn(player, 0, false)` puts the new player in the overworld, and the world goes on ticking.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::Entity;
use mc_server::Server;

fn server_with_player_in_the_end(x: f64, y: f64, z: f64, tag: &str) -> (Server, usize, std::path::PathBuf) {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let spawn = world.spawn_point;
    let mut p = world.new_server_player("alice", spawn, 16, 0);
    p.base.dimension = 1;
    mc_core::world::World::update_position_and_angles(&mut p.base, &mut p.living, x, y, z, 0.0, 0.0);
    let raw = mc_core::nbt::write_ref(&mc_jvm::JString::new(), &mc_core::entity_nbt::write_player(&p)).unwrap();
    let dir = std::env::temp_dir().join(format!("mc-end-void-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("players")).unwrap();
    std::fs::write(dir.join("players").join("alice.dat"), mc_core::compression::gzip_compress(&raw)).unwrap();
    let mut server = Server::new(world, 3, 20, 4);
    server.enable_nether(3, 77, 0x5DEECE6, 300);
    server.enable_end(3, 78, 0x5DEECE7, 300);
    server.net().player_dir = Some(dir.join("players"));
    server.net().arbitrary_attr_hashes = true;
    let idx = server.login("alice");
    assert_eq!(server.net().players[idx].dim, 1);
    (server, idx, dir)
}

#[test]
fn falling_out_of_the_end_and_respawning() {
    // chunk 17,12 of the user's report: over the void, away from the island
    let (mut server, idx, dir) = server_with_player_in_the_end(272.5, 70.0, 192.5, "fall");
    let eid = server.net().players[idx].eid;
    let mut died_at = None;
    // the client drives the movement: a position packet (11) a tick, one block lower each
    let mut y = 70.0f64;
    for t in 0..400 {
        let mut pkt = vec![11u8];
        for v in [272.5f64, y, y + 1.62, 192.5] {
            pkt.extend_from_slice(&v.to_be_bytes());
        }
        pkt.push(0);
        let at = server.net().ticks + 1;
        server.queue_incoming(idx, at, pkt);
        server.tick();
        // (the first packet confirms the login teleport; the rest fall)
        y -= 1.0;
        let dead = server.with_end(|w| matches!(w.entity_map.get(&eid), Some(Entity::Player(p)) if p.living.health <= 0.0));
        if dead {
            died_at = Some(t);
            break;
        }
    }
    assert!(died_at.is_some(), "the player fell out of the world and died");
    for _ in 0..30 {
        server.tick();
    }
    let t = server.net().ticks + 1;
    server.queue_incoming(idx, t, vec![205, 1]);
    server.tick();
    assert_eq!(server.net().players[idx].dim, 0);
    let eid = server.net().players[idx].eid;
    assert!(matches!(server.world.entity_map.get(&eid), Some(Entity::Player(_))));
    for _ in 0..100 {
        server.tick();
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dying_on_the_islands_platform_and_respawning() {
    let (mut server, idx, dir) = server_with_player_in_the_end(100.5, 50.0, 0.5, "platform");
    for _ in 0..20 {
        server.tick();
    }
    assert!(server.damage_player_at(idx, 41, mc_core::world::mining::PlayerDamage::OutOfWorld, 100.0));
    for _ in 0..5 {
        server.tick();
    }
    let t = server.net().ticks + 1;
    server.queue_incoming(idx, t, vec![205, 1]);
    server.tick();
    assert_eq!(server.net().players[idx].dim, 0);
    for _ in 0..60 {
        server.tick();
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A tool, not a test (`cargo test -p mc-server --test end_void_death -- --ignored write_player_file`): writes the player file
/// `$MC_PLAYER_FILE` of a player named `$MC_PLAYER_NAME` standing in dimension `$MC_PLAYER_DIM` at `$MC_PLAYER_POS` ("x,y,z") of the
/// world with seed 3 - for a live server to log in (the scripted checks of the client).
#[test]
#[ignore]
fn write_player_file() {
    let path = std::env::var("MC_PLAYER_FILE").expect("MC_PLAYER_FILE");
    let name = std::env::var("MC_PLAYER_NAME").expect("MC_PLAYER_NAME");
    let dim: i32 = std::env::var("MC_PLAYER_DIM").expect("MC_PLAYER_DIM").parse().unwrap();
    let pos: Vec<f64> = std::env::var("MC_PLAYER_POS").expect("MC_PLAYER_POS").split(',').map(|v| v.parse().unwrap()).collect();
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    let spawn = world.spawn_point;
    let mut p = world.new_server_player(&name, spawn, 0, 0);
    p.base.dimension = dim;
    mc_core::world::World::update_position_and_angles(&mut p.base, &mut p.living, pos[0], pos[1], pos[2], 0.0, 0.0);
    let raw = mc_core::nbt::write_ref(&mc_jvm::JString::new(), &mc_core::entity_nbt::write_player(&p)).unwrap();
    std::fs::write(path, mc_core::compression::gzip_compress(&raw)).unwrap();
}
