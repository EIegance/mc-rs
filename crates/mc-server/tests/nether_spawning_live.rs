//! D210: the Nether of a live server (`mc_serve`, the integrated server) has its natural population. The oracle probes run with
//! `spawn-monsters=false` unless a scenario switches them on, and `World::new` keeps that default; a server for players must call
//! `set_allowed_mob_spawns(true, true)` (`MinecraftServer.setDifficulty`, `spawn-monsters` true by default) before the Nether is
//! made from the overworld, or nothing ever spawns anywhere. The spawning itself is verified against the original by
//! `oracle_netherfortress` / `oracle_netherghast`.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::{Entity, MobKind};
use mc_server::Server;
use std::collections::BTreeMap;

/// A player saved in the Nether, a server built with `monsters`, `ticks` ticks: the kinds of mobs the Nether holds.
fn nether_mobs(monsters: bool, ticks: usize) -> BTreeMap<String, usize> {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.set_allowed_mob_spawns(monsters, true);
    let spawn = world.spawn_point;
    let mut p = world.new_server_player("alice", spawn, 16, 0);
    p.base.dimension = -1;
    mc_core::world::World::update_position_and_angles(&mut p.base, &mut p.living, 40.5, 70.0, 40.5, 0.0, 0.0);
    let raw = mc_core::nbt::write_ref(&mc_jvm::JString::new(), &mc_core::entity_nbt::write_player(&p)).unwrap();
    let dir = std::env::temp_dir().join(format!("mc-nether-spawn-{}-{monsters}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("players")).unwrap();
    std::fs::write(dir.join("players").join("alice.dat"), mc_core::compression::gzip_compress(&raw)).unwrap();
    let mut server = Server::new(world, 3, 20, 16);
    server.enable_nether(3, 77, 0x5DEECE6, 300);
    // (as `mc_serve` runs it: live identity hashes for the tracker)
    server.net().net_mode = true;
    server.net().player_dir = Some(dir.join("players"));
    let idx = server.login("alice");
    assert_eq!(server.net().players[idx].dim, -1);
    for _ in 0..ticks {
        server.tick();
    }
    let mut kinds = BTreeMap::new();
    server.with_nether(|w| {
        for e in w.entity_map.values() {
            if let Entity::PathMob(m) = e {
                *kinds.entry(format!("{:?}", m.kind)).or_insert(0) += 1;
            }
        }
    });
    let _ = std::fs::remove_dir_all(&dir);
    kinds
}

#[test]
fn the_nether_of_a_live_server_spawns_its_monsters() {
    let kinds = nether_mobs(true, 400);
    eprintln!("the Nether after 400 ticks: {kinds:?}");
    assert!(!kinds.is_empty(), "something spawned in the Nether");
    let nether = [MobKind::Ghast, MobKind::ZombiePigman, MobKind::MagmaCube, MobKind::Blaze, MobKind::Skeleton].map(|k| format!("{k:?}"));
    for k in kinds.keys() {
        assert!(nether.contains(k), "{k} is not a Nether monster");
    }
}

#[test]
fn without_the_flag_nothing_spawns() {
    // (the probes' server.properties and the default of `World::new`)
    let kinds = nether_mobs(false, 100);
    assert!(kinds.is_empty(), "{kinds:?}");
}
