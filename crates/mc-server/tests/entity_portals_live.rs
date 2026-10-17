//! Liveness of non-player entities through a nether portal with nobody in the Nether (P13): the player stays in the overworld; an
//! item, a pig, an arrow flying in, a snowball and an experience orb meet a lit portal and arrive in the Nether (the original's
//! `Entity.changeDimension`: the `PortalForcer` builds the Nether portal, a copy from the NBT stays). A falling sand block has no
//! base tick and stays. The Nether has no player, so its chunks unload at once: the copies must be in the saved chunk entities
//! afterwards (`WorldChunk.unload` then `saveEntities`). No golden: the original's capture of this setting is not deterministic (see
//! docs/decisions/pending/p13-entity-portals.md); the oracle tests `nethertransfer*`, `portalents` and `endtransfer` pin the transfer
//! itself.

mod common;
use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::Entity;
use mc_server::Server;

#[test]
fn entities_reach_the_nether_while_nobody_is_there() {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    // (without spawn-animals `ServerWorld.tickEntity` removes every animal, a pig in a portal included)
    world.spawn_animals = true;
    world.spawn_monsters = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 16);
    server.enable_nether(3, 77, 0x5DEECE6, 300);
    server.net().arbitrary_attr_hashes = true;
    let idx = server.login("alice");
    let eid = server.net().players[idx].eid;
    for _ in 0..3 {
        server.tick();
    }
    let (px, py, pz) = match server.world.entity_map.get(&eid) {
        Some(Entity::Player(p)) => (p.base.x.floor() as i32, p.base.y.floor() as i32, p.base.z.floor() as i32),
        _ => panic!("the player is in the overworld"),
    };
    let (cx, cz) = (px, pz + 3);
    let t = server.net().ticks + 1;
    // a lit portal three blocks ahead of the player: the frame along x on a stone floor, the portal blocks set without updates
    server.world_edit_at(t, |w| {
        let fill = |w: &mut mc_core::world::World, x0: i32, y0: i32, z0: i32, x1: i32, y1: i32, z1: i32, id: i32| {
            for x in x0..=x1 {
                for y in y0..=y1 {
                    for z in z0..=z1 {
                        w.set_block_with_metadata(x, y, z, id, 0, 2);
                    }
                }
            }
        };
        fill(w, cx - 4, py - 3, cz - 3, cx + 5, py + 8, cz + 3, 0);
        fill(w, cx - 4, py - 3, cz - 3, cx + 5, py - 1, cz + 3, 1);
        fill(w, cx, py - 1, cz, cx + 1, py - 1, cz, 49);
        fill(w, cx - 1, py, cz, cx - 1, py + 2, cz, 49);
        fill(w, cx + 2, py, cz, cx + 2, py + 2, cz, 49);
        fill(w, cx, py + 3, cz, cx + 1, py + 3, cz, 49);
        fill(w, cx, py, cz, cx + 1, py + 2, cz, 90);
    });
    // (kind, extra, flying: 1 starts 0.4 blocks north of the portal plane and flies in along +z)
    let script = [(1, 0, 0), (90, 0, 0), (10, 0, 1), (21, 12, 0), (11, 0, 1), (2, 3, 0)];
    let mut in_nether = std::collections::BTreeSet::new();
    for tick in 0..400 {
        if tick >= 5 && (tick - 5) % 20 == 0 && ((tick - 5) / 20) < script.len() {
            let (kind, extra, flying) = script[((tick - 5) / 20) as usize];
            let (x, y, z) = (cx as f64 + 0.5, py as f64 + if flying == 1 { 1.5 } else { 0.1 }, if flying == 1 { cz as f64 - 0.4 } else { cz as f64 + 0.5 });
            let vz = if flying == 1 { if kind == 10 { 0.15 } else { 0.25 } } else { 0.0 };
            let t = server.net().ticks + 1;
            server.world_edit_at(t, |w| common::add_probe_entity(w, kind, x, y, z, (0.0, 0.0, vz), extra));
        }
        server.tick();
        server.with_nether(|w| {
            for e in w.entity_map.values() {
                if e.base().removed {
                    continue;
                }
                in_nether.insert(match e {
                    Entity::Item(_) => "item",
                    Entity::PathMob(_) => "pig",
                    Entity::Arrow(_) => "arrow",
                    Entity::Thrown(_) => "snowball",
                    Entity::XpOrb(_) => "orb",
                    Entity::FallingBlock(_) => "falling",
                    _ => continue,
                });
            }
        });
    }
    // the copies in the Nether's chunks that have unloaded since (the Nether has no player: everything it loaded is queued)
    let saved: Vec<String> = server.with_nether(|w| w.saved_entities.values().flatten().map(|n| n.get_string("id").map(|s| s.to_string()).unwrap_or_default()).collect());
    eprintln!("entities_reach_the_nether: seen in the Nether {in_nether:?}, saved with unloaded chunks {saved:?}");
    for k in ["item", "pig", "arrow", "snowball", "orb"] {
        assert!(in_nether.contains(k) || saved.iter().any(|s| s.to_lowercase().contains(k)), "no {k} reached the Nether");
    }
    assert!(!in_nether.contains("falling"), "a falling block has no base tick: it never changes dimension");
}
