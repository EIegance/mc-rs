//! The extension `fix-traveller-position` (`Net::fix_traveller_position`, `tracker_sync_placed_player`; not vanilla). A player who changes
//! dimension is sent to its watchers as the spawn packet at the position it had before the portal forcer moved it. Vanilla then sends
//! nothing that corrects it until the forced teleport (about 40 s: the `dimwatch` golden). On: the watcher that has the spawn packet gets an
//! absolute EntityTeleport at the placed position in the arrival's tick, and no second correction (the position is right already).
//! Off: no teleport in those ticks, as vanilla. Changes are made by `Net::change_dimension` (the same path a portal takes), so the tests
//! need no portal blocks and no walking.

use crate::Server;
use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::Entity;
use mc_net::packets_gen::EntityTeleport;
use mc_net::{In, Packet};

fn server(on: bool) -> Server {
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
    server.net().fix_traveller_position = on;
    server
}

/// The player `idx` goes to dimension `to` (from the dimension it is in), as a portal takes it.
fn travel(server: &mut Server, idx: usize, to: i32) {
    let from = server.net().players[idx].dim;
    server.with_net_in(from, |net, world| net.change_dimension(world, idx, to));
}

/// Where the player is now, in its own dimension: (x, y, z, yaw, pitch).
fn place(server: &mut Server, idx: usize) -> (f64, f64, f64, f32, f32) {
    let eid = server.net().players[idx].eid;
    let dim = server.net().players[idx].dim;
    server.with_net_in(dim, |_net, w| match w.entity_map.get(&eid) {
        Some(Entity::Player(p)) => (p.base.x, p.base.y, p.base.z, p.base.yaw, p.living.pitch),
        _ => panic!("the player is in its dimension"),
    })
}

/// The absolute teleports (packet 34) of the entity `nid` that the watcher was sent since its log was cleared.
fn teleports_of(server: &mut Server, watcher: usize, nid: i32) -> Vec<EntityTeleport> {
    server.net().players[watcher]
        .sent
        .iter()
        .filter(|s| s.id == 34)
        .map(|s| {
            let bytes = s.bytes.clone().expect("the log keeps the bytes");
            let mut p = EntityTeleport::default();
            p.read(&mut In::new(&bytes)).unwrap();
            p
        })
        .filter(|p| p.id == nid)
        .collect()
}

/// The watcher was sent the traveller's spawn packet (packet 20: the entity id leads it) since its log was cleared.
fn spawned(server: &mut Server, watcher: usize, nid: i32) -> bool {
    server.net().players[watcher].sent.iter().any(|s| s.id == 20 && s.bytes.as_ref().is_some_and(|b| b.len() >= 4 && i32::from_be_bytes([b[0], b[1], b[2], b[3]]) == nid))
}

/// The traveller (alice) is in dimension `from` and goes to `to` while the watcher (bob) is in `watcher_dim`. Returns the teleports of
/// alice that bob was sent in the arrival's tick, the number of them after one more tick, whether bob was sent the spawn packet, and where
/// alice is now.
fn arrival(on: bool, watcher_dim: i32, from: i32, to: i32) -> (Vec<EntityTeleport>, usize, bool, (f64, f64, f64)) {
    let mut server = server(on);
    let alice = server.login("alice");
    let bob = server.login("bob");
    // (the watcher sees a chunk only when its view has sent it: five chunks a tick fill the view after a login, and a chunk still
    // pending is not in view, so the arrival is not tracked yet; 150 ticks fill it)
    for _ in 0..150 {
        server.tick();
    }
    // (the traveller starts where the watcher stands: the login spreads the players, and a watcher more than the tracking range
    // away does not get the traveller's spawn at all, in the original too)
    let target = place(&mut server, bob);
    let eid = server.net().players[alice].eid;
    server.with_net_in(0, |_n, w| {
        if let Some(Entity::Player(p)) = w.entity_map.get_mut(&eid) {
            let (yaw, pitch) = (p.base.yaw, p.living.pitch);
            mc_core::world::World::set_position_and_angles(&mut p.base, &mut p.living, target.0, target.1, target.2, yaw, pitch);
        }
    });
    let nid = server.net().players[alice].network_id;
    for _ in 0..3 {
        server.tick();
    }
    if from != 0 {
        travel(&mut server, alice, from);
    }
    // (coming back from the Nether, the traveller comes out where the Nether portal it stands at is, times 8, and the Nether's forcer
    // may have moved it some blocks: the watcher stands there, within the tracking range; its view fills in the ticks below)
    if watcher_dim == 0 && to == 0 {
        let np = place(&mut server, alice);
        let beid = server.net().players[bob].eid;
        server.with_net_in(0, |_n, w| {
            if let Some(Entity::Player(p)) = w.entity_map.get_mut(&beid) {
                let (yaw, pitch, y) = (p.base.yaw, p.living.pitch, p.base.y);
                mc_core::world::World::set_position_and_angles(&mut p.base, &mut p.living, np.0 * 8.0, y, np.2 * 8.0, yaw, pitch);
            }
        });
    }
    if watcher_dim != 0 {
        travel(&mut server, bob, watcher_dim);
    }
    for _ in 0..150 {
        server.tick();
    }
    server.net().players[bob].sent.clear();
    travel(&mut server, alice, to);
    server.tick();
    let first = teleports_of(&mut server, bob, nid);
    // (the spawn packet of a traveller that arrives in a world the watcher is in can go out in the arrival's tick, not in the
    // travel call: the log since the clear is read after the second tick)
    server.tick();
    let spawn = spawned(&mut server, bob, nid);
    let total = teleports_of(&mut server, bob, nid).len();
    let (x, y, z, _, _) = place(&mut server, alice);
    (first, total, spawn, (x, y, z))
}

fn check_placed(seen: &[EntityTeleport], at: (f64, f64, f64)) {
    assert_eq!(seen.len(), 1, "one absolute teleport in the arrival's tick: {seen:?}");
    let t = &seen[0];
    assert!((t.x as f64 / 32.0 - at.0).abs() < 0.1, "x {} vs {}", t.x, at.0);
    assert!((t.y as f64 / 32.0 - at.1).abs() < 0.1, "y {} vs {}", t.y, at.1);
    assert!((t.z as f64 / 32.0 - at.2).abs() < 0.1, "z {} vs {}", t.z, at.2);
}

#[test]
fn a_watcher_in_the_nether_gets_the_placed_position_at_once() {
    let (first, total, spawn, at) = arrival(true, -1, 0, -1);
    assert!(spawn, "the watcher was sent the traveller's spawn packet");
    check_placed(&first, at);
    assert_eq!(total, 1, "no second correction: the position is right already");
}

#[test]
fn a_watcher_in_the_overworld_gets_the_placed_position_when_the_traveller_comes_back_from_the_nether() {
    let (first, total, spawn, at) = arrival(true, 0, -1, 0);
    assert!(spawn, "the watcher was sent the traveller's spawn packet");
    check_placed(&first, at);
    assert_eq!(total, 1);
}

#[test]
fn a_watcher_in_the_end_gets_the_placed_position_at_once() {
    let (first, total, spawn, at) = arrival(true, 1, 0, 1);
    assert!(spawn, "the watcher was sent the traveller's spawn packet");
    check_placed(&first, at);
    assert_eq!(total, 1);
}

#[test]
fn off_is_vanilla_no_teleport_in_the_arrival_ticks() {
    for (watcher_dim, from, to) in [(-1, 0, -1), (0, -1, 0), (1, 0, 1)] {
        let (first, total, spawn, _) = arrival(false, watcher_dim, from, to);
        assert!(spawn, "the watcher was sent the spawn packet ({from} -> {to})");
        assert!(first.is_empty() && total == 0, "vanilla sends no teleport in the arrival's ticks ({from} -> {to}): {first:?}");
    }
}
