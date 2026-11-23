//! SRV-TICK-PKG2 (2): the moved-player pass walks the table once; what the viewers are sent and who tracks what are those of the old
//! per-entity loop (`tracker_update_player` for every key), on two servers built the same way.

use crate::{Net, Server};
use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::{Entity, MobKind};
use mc_core::world::World;

type Digest = (Vec<Vec<(i32, u8, usize, i64)>>, Vec<Vec<i32>>, Vec<(i32, Vec<i32>)>);

/// Two players and a grid of pigs round the spawn (a few of them `teleporting`, so they are added even outside the real view).
fn scene(spectator: bool) -> (Server, [i32; 2], (f64, f64)) {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 16);
    server.net().arbitrary_attr_hashes = true;
    let a = server.login("alice");
    let b = server.login("bob");
    let nids = [server.net().players[a].network_id, server.net().players[b].network_id];
    for _ in 0..10 {
        server.tick();
    }
    let origin = server.with_net(|net, world| {
        net.keep_bytes_up_to = usize::MAX;
        net.spectator_mode = spectator;
        let (sx, sy, sz) = world.spawn_point;
        let mut n = 0;
        for dx in (-40..=40).step_by(20) {
            for dz in (-40..=40).step_by(20) {
                let m = world.new_animal(MobKind::Pig, sx as f64 + 0.5 + dx as f64, sy as f64, sz as f64 + 0.5 + dz as f64);
                let eid = world.add_entity_id(Entity::PathMob(Box::new(m))).expect("the pig is added");
                if n % 4 == 0 {
                    world.entity_map.get_mut(&eid).unwrap().base_mut().teleporting = true;
                }
                n += 1;
            }
        }
        net.drain_entity_events(world);
        (sx as f64 + 0.5, sz as f64 + 0.5)
    });
    (server, nids, origin)
}

fn digest(server: &mut Server) -> Digest {
    let net = server.net();
    let sent = net.players.iter().map(|p| p.sent.iter().map(|s| (s.tick, s.id, s.len, s.hash)).collect()).collect();
    let removed = net.players.iter().map(|p| p.removed_entities.clone()).collect();
    let tracked = net.entity_map.entities.iter().map(|(k, t)| (*k, t.as_ref().unwrap().players.key_list())).collect();
    (sent, removed, tracked)
}

/// The loop `entity_map_tick` ran before.
fn old_pass(net: &mut Net, world: &mut World, p: i32) {
    for k in net.entity_map.entities.key_list() {
        if k != p {
            net.tracker_update_player(world, k, p);
        }
    }
}

fn walk(server: &mut Server, nid: i32, origin: (f64, f64), shift: f64, new: bool) {
    server.with_net(|net, world| {
        for who in [net.players[0].eid, net.players[1].eid] {
            if let Some(Entity::Player(p)) = world.entity_map.get_mut(&who) {
                p.base.x = origin.0 + shift;
                p.base.z = origin.1 - shift / 2.0;
            }
        }
        if new {
            net.tracker_update_moved_player(world, nid);
            // (a viewer that is not connected: nothing happens)
            net.tracker_update_moved_player(world, 987_654);
        } else {
            old_pass(net, world, nid);
            old_pass(net, world, 987_654);
        }
    });
}

#[test]
fn the_walk_gives_the_old_loops_packets_and_viewers() {
    for spectator in [false, true] {
        let shifts = [100.0, 200.0, 0.0, 60.0, -100.0, 0.0, 400.0, 30.0];
        let (mut old, nids, origin) = scene(spectator);
        let (mut new, _, _) = scene(spectator);
        assert_eq!(digest(&mut old), digest(&mut new), "the scenes start equal");
        for (step, &s) in shifts.iter().enumerate() {
            for nid in nids {
                walk(&mut old, nid, origin, s, false);
                walk(&mut new, nid, origin, s, true);
                assert_eq!(digest(&mut old), digest(&mut new), "spectator {spectator}, step {step}, player {nid}");
            }
        }
        // the passes did something: viewers were removed along the way
        let (_, removed, _) = digest(&mut new);
        assert!(removed.iter().any(|r| !r.is_empty()), "some entity left a viewer's range");
    }
}
