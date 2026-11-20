//! MOB-WALL-SNAP (`entity_net_smooth`) through a real server and a real client: a still mob at a place that is not a multiple of 1/32 is drawn at
//! the exact place when both ends have the setting; with the server off, or a client that never registered the channel, the picture is vanilla's
//! (rounded to 1/32), and the server sends such a client no `MCRS|Prec` at all.

use super::*;
use mc_core::entity::{Entity, MobKind};
use mc_server::integrated::{IntegratedConfig, IntegratedServer, MemoryPipe};

fn open(tmp: &std::path::Path, server_smooth: bool, client_registers: bool) -> (IntegratedServer, Remote, World) {
    let pipe = MemoryPipe::new();
    let mut cfg = host_config(tmp);
    cfg.view_distance = 3;
    cfg.entity_net_smooth = server_smooth;
    let mut server = IntegratedServer::open(IntegratedConfig::new(cfg, "McLocal"), pipe.clone()).expect("the world opens");
    server.step();
    let mut remote = Remote::local(pipe.clone(), "McLocal", settings());
    remote.vanilla = !client_registers;
    let mut steps = 0;
    loop {
        server.step();
        steps += 1;
        match remote.pump_login() {
            Ok(Some(_)) => break,
            Ok(None) => assert!(steps < 20, "no login after {steps} ticks"),
            Err(f) => panic!("the login failed: {f:?}"),
        }
    }
    (server, remote, live_client_world())
}

fn run(server: &mut IntegratedServer, remote: &mut Remote, world: &mut World, n: usize) {
    for _ in 0..n {
        server.step();
        remote.tick(world);
    }
}

/// A cow on a flat stone platform three blocks from the player, at a place half way between two 1/32 steps (it may wander off later).
fn still_cow(server: &mut IntegratedServer) -> (u64, f64, f64) {
    let eid = server.host.server.net().players[0].eid;
    let (px, py, pz) = match server.host.server.world.entity_map.get(&eid) {
        Some(Entity::Player(p)) => (p.base.x.floor() as i32, p.base.shape.min_y.floor() as i32, p.base.z.floor() as i32),
        _ => panic!("the player is in the overworld"),
    };
    let (x, z) = (f64::from(px + 3) + 0.5 + 1.0 / 64.0, f64::from(pz) + 0.5 + 1.0 / 64.0);
    let t = server.host.server.net().ticks + 1;
    server.host.server.world_edit_at(t, |w| {
        for dx in -2..=2 {
            for dz in -2..=2 {
                for dy in 0..=2 {
                    w.set_block_with_metadata(px + 3 + dx, py + dy, pz + dz, 0, 0, 2);
                }
                w.set_block_with_metadata(px + 3 + dx, py - 1, pz + dz, 1, 0, 2);
            }
        }
    });
    let w = &mut server.host.server.world;
    let mut m = w.new_animal(MobKind::Cow, x, f64::from(py), z);
    mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, f64::from(py), z, 0.0, 0.0);
    let id = w.add_entity_id(Entity::PathMob(Box::new(m))).expect("the chunk is loaded");
    (id, x, z)
}

/// How far the client's picture of the cow is from the server's once the cow has stood still for 90 ticks (past the forced position packet every 60 and
/// the lerp). A cow wanders now and then, so the run goes on until such a stretch has been seen.
fn picture_error(server_smooth: bool, client_registers: bool) -> f64 {
    let tmp = tempfile::tempdir().unwrap();
    let (mut server, mut remote, mut world) = open(tmp.path(), server_smooth, client_registers);
    run(&mut server, &mut remote, &mut world, 30);
    let (id, _, _) = still_cow(&mut server);
    let at = |server: &IntegratedServer| {
        let b = server.host.server.world.entity_map.get(&id).expect("the cow lives").base();
        (b.x, b.z)
    };
    let (mut last, mut still) = (at(&server), 0);
    let mut found = None;
    for _ in 0..1500 {
        run(&mut server, &mut remote, &mut world, 1);
        let now = at(&server);
        still = if now == last { still + 1 } else { 0 };
        last = now;
        if still >= 90 {
            found = Some(now);
            break;
        }
    }
    let (x, z) = found.expect("the cow stood still for 90 ticks at some point");
    let cow = remote.entities.map.values().find(|r| matches!(&r.entity, Entity::PathMob(m) if m.kind == MobKind::Cow)).expect("the client has the cow");
    let b = cow.entity.base();
    let err = (b.x - x).abs().max((b.z - z).abs());
    remote.disconnect();
    server.step();
    server.step();
    server.shutdown();
    err
}

#[test]
fn with_both_ends_on_a_still_mob_is_drawn_at_its_exact_place() {
    let err = picture_error(true, true);
    assert!(err < 1e-5, "the picture is {err} off");
}

#[test]
fn with_the_server_off_the_picture_is_rounded_to_a_32nd_as_in_vanilla() {
    let err = picture_error(false, true);
    assert!(err > 1e-3, "the rounding is {err}");
}

#[test]
fn a_client_that_never_registered_the_channel_gets_the_vanilla_picture() {
    let err = picture_error(true, false);
    assert!(err > 1e-3, "the rounding is {err}");
}
