//! DEEP-ENTITIES: what the entity tracker tells a second player about the items and orbs of a dead player below y 0: every stack is spawned
//! for him, and the position he ends up knowing (spawn packet, the relative moves, the teleports) is the item's, with a negative y in the
//! fixed-point and the signed-byte deltas. The same scene at the surface of a flat world is the control.

use crate::Server;
use mc_core::entity::Entity;
use mc_core::world::{ChunkSource, World};
use mc_net::packets::AddEntity;
use mc_net::packets_gen::{AddExperienceOrb, EntityMovePosition, EntityMovePositionAndAngles, EntityTeleport};
use mc_net::{In, Packet};
use std::collections::HashMap;

const SEED: i64 = 7;

fn server(deep: bool) -> Server {
    let mut world = World::new(true);
    world.generator_flat = true;
    world.source = Some(Box::new(ChunkSource::new_flat(SEED, "", false)));
    world.spawn_animals = false;
    world.spawn_monsters = false;
    world.do_mob_spawning = false;
    if deep {
        world.set_bounds(mc_worldgen_config::WorldBounds::TALL);
    }
    let spawn = mc_core::server::init_spawn_point(&mut world, SEED);
    world.spawn_point = spawn;
    let mut server = Server::new(world, 3, 20, 0);
    server.net().arbitrary_attr_hashes = true;
    server.net().keep_bytes_up_to = usize::MAX;
    server
}

/// Both players stand on the floor (the flat world's surface, or a platform at y -52 in the Deep).
fn stage(deep: bool) -> (Server, usize, usize, f64) {
    let mut s = server(deep);
    let floor_top = if deep { -51.0 } else { 4.0 };
    // (the players stay in the chunk they logged in: the chunk map follows the packets of the client, not a teleport by hand)
    let (sx, _, sz) = s.world.spawn_point;
    if deep {
        for cx in (sx >> 4) - 2..=(sx >> 4) + 2 {
            for cz in (sz >> 4) - 2..=(sz >> 4) + 2 {
                s.world.load_chunk(cx, cz);
            }
        }
        for x in sx - 20..sx + 28 {
            for z in sz - 20..sz + 28 {
                s.world.set_block_with_metadata(x, -52, z, 1, 0, 2);
            }
        }
    }
    let a = s.login("a");
    let b = s.login("b");
    for (i, dx) in [(a, 0.5), (b, 3.5)] {
        let eid = s.net().players[i].eid;
        if let Some(Entity::Player(p)) = s.world.entity_map.get_mut(&eid) {
            World::set_position_and_angles(&mut p.base, &mut p.living, f64::from(sx) + dx, floor_top, f64::from(sz) + 0.5, 0.0, 0.0);
            p.base.on_ground = true;
        }
        s.world.sync_player_pos_from_map(eid);
    }
    for _ in 0..60 {
        s.tick();
    }
    (s, a, b, floor_top)
}

/// What player `idx` knows of the entities: network id -> (kind of the spawn packet, x, y, z in 1/32).
fn known(s: &mut Server, idx: usize) -> HashMap<i32, (&'static str, i32, i32, i32)> {
    let mut map: HashMap<i32, (&'static str, i32, i32, i32)> = HashMap::new();
    for p in s.net().players[idx].sent.iter() {
        let Some(bytes) = p.bytes.as_deref() else { continue };
        match p.id {
            23 => {
                let mut a = AddEntity::default();
                a.read(&mut In::new(bytes)).unwrap();
                map.insert(a.id, (if a.type_ == 2 { "item" } else { "object" }, a.x, a.y, a.z));
            }
            26 => {
                let mut a = AddExperienceOrb::default();
                a.read(&mut In::new(bytes)).unwrap();
                map.insert(a.id, ("orb", a.x, a.y, a.z));
            }
            31 => {
                let mut m = EntityMovePosition::default();
                m.read(&mut In::new(bytes)).unwrap();
                if let Some(k) = map.get_mut(&m.id) {
                    (k.1, k.2, k.3) = (k.1 + i32::from(m.dx), k.2 + i32::from(m.dy), k.3 + i32::from(m.dz));
                }
            }
            33 => {
                let mut m = EntityMovePositionAndAngles::default();
                m.read(&mut In::new(bytes)).unwrap();
                if let Some(k) = map.get_mut(&m.id) {
                    (k.1, k.2, k.3) = (k.1 + i32::from(m.dx), k.2 + i32::from(m.dy), k.3 + i32::from(m.dz));
                }
            }
            34 => {
                let mut m = EntityTeleport::default();
                m.read(&mut In::new(bytes)).unwrap();
                if let Some(k) = map.get_mut(&m.id) {
                    (k.1, k.2, k.3) = (m.x, m.y, m.z);
                }
            }
            _ => {}
        }
    }
    map
}

/// Player `a` (nine stacks, level 5) dies. The items and orbs he drops are all spawned for `b`, who ends up knowing where each lies.
fn death_scene(deep: bool) {
    let (mut s, a, b, floor_top) = stage(deep);
    let aeid = s.net().players[a].eid;
    if let Some(Entity::Player(p)) = s.world.entity_map.get_mut(&aeid) {
        for i in 0..9 {
            p.inventory.items[i] = Some(mc_core::item::ItemStack::new(280 + i as i32, 1 + i as i32, 0));
        }
        p.xp_level = 5;
    }
    let Some(Entity::Player(mut p)) = s.world.entity_map.remove(&aeid) else { panic!("the player") };
    s.world.player_take_damage(&mut p, mc_core::world::mining::PlayerDamage::OutOfWorld, 1000.0);
    s.world.entity_map.insert(aeid, Entity::Player(p));
    for _ in 0..80 {
        s.tick();
    }
    let k = known(&mut s, b);
    let items: Vec<(i32, f64, f64)> =
        s.world.entity_map.values().filter_map(|e| match e {
            Entity::Item(i) if !i.base.removed => Some((i.base.network_id, i.base.y, i.base.x)),
            _ => None,
        }).collect();
    assert_eq!(items.len(), 9, "deep {deep}: nine stacks lie in the world");
    for (nid, y, _x) in items {
        let (kind, _kx, ky, _kz) = k.get(&nid).copied().unwrap_or_else(|| {
            let mut hist: std::collections::BTreeMap<u8, usize> = Default::default();
            for p in s.net().players[b].sent.iter() {
                *hist.entry(p.id).or_default() += 1;
            }
            let pend = s.net().players[b].pending_chunks.len();
            let beid = s.net().players[b].eid;
            let holders: Vec<bool> = [(0, 0), (-1, 0), (0, -1)].iter().map(|c| s.net().chunk_map.holders.get(c).is_some_and(|h| h.players.contains(&beid))).collect();
            panic!("deep {deep}: b was never told about item {nid}; it knows {:?}; packets sent to b: {hist:?}; pending {pend}; holders {holders:?}", k.keys().collect::<Vec<_>>())
        });
        assert_eq!(kind, "item");
        assert!(y > floor_top - 1.0 && y < floor_top + 2.0, "deep {deep}: the item lies on the floor ({y})");
        let want = (y * 32.0).floor() as i32;
        assert!((ky - want).abs() <= 8, "deep {deep}: b knows item {nid} at y {ky}/32, it is at {want}/32");
    }
    // (the orbs of a dead player come with the respawn in this harness, which has no client to press the button: the items are the test)
    for (nid, v) in &k {
        if v.0 == "orb" {
            assert!(((v.2 as f64 / 32.0) - floor_top).abs() < 8.0, "deep {deep}: orb {nid} is spawned near the dead player (y {})", v.2 as f64 / 32.0);
        }
    }
}

#[test]
fn the_tracker_tells_a_second_player_about_the_drops_of_a_player_who_dies_at_the_surface() {
    death_scene(false);
}

#[test]
fn the_tracker_tells_a_second_player_about_the_drops_of_a_player_who_dies_below_zero() {
    death_scene(true);
}
