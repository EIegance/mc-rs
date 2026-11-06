//! A player that dies standing in a portal (nether portal on either side, an end portal) can respawn: the portal's timer or touch
//! changes the dead player's dimension as vanilla's `baseTick` does, and the respawn request (205, 1) afterwards still puts a new,
//! living player at the overworld's spawn, with the client sent the respawn packet and the new world.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::Entity;
use crate::Server;

fn server() -> Server {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.spawn_monsters = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 16);
    server.enable_nether(3, 77, 0x5DEECE6, 300);
    server.enable_end(3, 78, 0x5DEECE7, 300);
    server.net().arbitrary_attr_hashes = true;
    server.net().keep_bytes_up_to = 1 << 20;
    server
}

fn player_info(server: &mut Server, idx: usize) -> (i32, f32, f64, f64, f64, bool, i32) {
    let eid = server.net().players[idx].eid;
    let dim = server.net().players[idx].dim;
    server.with_net_in(dim, |_n, w| match w.entity_map.get(&eid) {
        Some(Entity::Player(p)) => (dim, p.living.health, p.base.x, p.base.y, p.base.z, p.base.in_portal, p.base.portal_time),
        _ => panic!("the player is in its dimension {dim}"),
    })
}

/// Builds a block of `block` (90 nether portal, 119 end portal) around the player in its dimension and puts the player in it.
fn stand_in_portal(server: &mut Server, idx: usize, block: i32) {
    let dim = server.net().players[idx].dim;
    let eid = server.net().players[idx].eid;
    let (_, _, x, y, z, _, _) = player_info(server, idx);
    let (px, py, pz) = (x.floor() as i32, y.floor() as i32, z.floor() as i32);
    server.with_net_in(dim, |_n, w| {
        for bx in px - 2..=px + 2 {
            for bz in pz - 2..=pz + 2 {
                for by in py - 1..=py + 3 {
                    let id = if by == py - 1 {
                        1
                    } else if (bx, bz) == (px, pz) && by <= py + 1 {
                        block
                    } else {
                        0
                    };
                    w.set_block_with_metadata(bx, by, bz, id, 0, 2);
                }
            }
        }
        if let Some(Entity::Player(p)) = w.entity_map.get_mut(&eid) {
            mc_core::world::World::update_position_and_angles(&mut p.base, &mut p.living, px as f64 + 0.5, py as f64, pz as f64 + 0.5, 0.0, 0.0);
        }
    });
}

/// One tick of the client's play: a position packet (11) at `at`, as the client sends it every tick, alive or dead (`handleFlying`
/// moves a dead player too; it is what touches the portal block).
fn client_tick(server: &mut Server, idx: usize, at: (f64, f64, f64)) {
    let mut pkt = vec![11u8];
    for v in [at.0, at.1, at.1 + 1.62, at.2] {
        pkt.extend_from_slice(&v.to_be_bytes());
    }
    pkt.push(1);
    let t = server.net().ticks + 1;
    server.queue_incoming(idx, t, pkt);
    server.tick();
}

fn count_sent(server: &mut Server, idx: usize, id: i32) -> usize {
    server.net().players[idx].sent.iter().filter(|s| s.id as i32 == id).count()
}

/// Dies in the portal in `start_dim`, waits `wait` ticks dead, asks to respawn.
fn scenario(start_dim: i32, block: i32, wait: usize, expect_travel: bool) {
    let mut server = server();
    let idx = server.login("alice");
    // (the client's first packet confirms the teleport the server made: login, arrival in the Nether)
    let settle = |server: &mut Server| {
        for _ in 0..5 {
            let (_, _, x, y, z, _, _) = player_info(server, idx);
            client_tick(server, idx, (x, y, z));
        }
    };
    settle(&mut server);
    if start_dim != 0 {
        server.with_net_in(0, |net, world| net.change_dimension(world, idx, start_dim));
        settle(&mut server);
    }
    stand_in_portal(&mut server, idx, block);
    let (_, _, x, y, z, _, _) = player_info(&mut server, idx);
    let at = (x, y, z);
    // (an end portal sends the player away at the first touch: it dies in the very tick it steps in, before that first move)
    if block != 119 {
        for _ in 0..3 {
            client_tick(&mut server, idx, at);
        }
        let before = player_info(&mut server, idx);
        assert!(before.5, "the player stands in the nether portal: {before:?}");
    }
    let t = server.net().ticks + 1;
    assert!(server.damage_player_at(idx, t, mc_core::world::mining::PlayerDamage::OutOfWorld, 100.0));
    for _ in 0..wait {
        client_tick(&mut server, idx, at);
    }
    let dead = player_info(&mut server, idx);
    // (vanilla: the portal's timer or touch still changes a dead player's dimension; the player is then in limbo there)
    let travelled = dead.0 != start_dim;
    assert_eq!(travelled, expect_travel, "the dead player's dimension: {dead:?}");
    assert!(dead.1 <= 0.0, "dead: {dead:?}");
    if travelled {
        // the client made a new (living) player on the Respawn packet: the server tells it the health 0 again, so the death screen comes back
        let sent = &server.net().players[idx].sent;
        let last_respawn = sent.iter().rposition(|s| s.id == 9).expect("the world change was sent");
        let zero_health = sent[last_respawn..].iter().any(|s| {
            s.id == 8 && s.bytes.as_ref().is_some_and(|b| b.len() >= 4 && f32::from_be_bytes([b[0], b[1], b[2], b[3]]) <= 0.0)
        });
        assert!(zero_health, "health 0 follows the respawn packet of the world change: {:?}", sent[last_respawn..].iter().filter(|s| s.id == 8).map(|s| s.bytes.clone()).collect::<Vec<_>>());
    }
    let responses_before = count_sent(&mut server, idx, 9);
    let t = server.net().ticks + 1;
    server.queue_incoming(idx, t, vec![205, 1]);
    server.tick();
    let after = player_info(&mut server, idx);
    assert_eq!(after.0, 0, "respawned in the overworld ({start_dim}, {block}, {wait}): {after:?}");
    assert!(after.1 > 0.0, "alive again: {after:?}");
    assert!(count_sent(&mut server, idx, 9) > responses_before, "the client was sent the respawn packet");
    for _ in 0..100 {
        server.tick();
    }
    let later = player_info(&mut server, idx);
    assert_eq!(later.0, 0, "stays in the overworld: {later:?}");
    assert!(later.1 > 0.0);
}

#[test]
fn nether_portal_overworld_respawn_at_once() {
    scenario(0, 90, 5, false);
}

#[test]
fn nether_portal_overworld_respawn_after_the_timer() {
    scenario(0, 90, 120, true);
}

#[test]
fn nether_portal_nether_respawn_at_once() {
    scenario(-1, 90, 5, false);
}

#[test]
fn nether_portal_nether_respawn_after_the_timer() {
    scenario(-1, 90, 120, true);
}

#[test]
fn end_portal_respawn_at_once() {
    scenario(0, 119, 5, true);
}

#[test]
fn end_portal_respawn_later() {
    scenario(0, 119, 120, true);
}
