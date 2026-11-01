//! BP-DUST (`bp_dust_dots`) through a real server and a real client: a right-click on a lone redstone dust reaches the server, which marks the cross
//! and tells the client on `MCRS|Dust`; the cross is saved with the world and comes back to a client that joins again; with the switch off nothing
//! of it happens.

use super::*;
use mc_server::integrated::{IntegratedConfig, IntegratedServer, MemoryPipe};

fn open(tmp: &std::path::Path, backports: mc_backports::Backports) -> (IntegratedServer, Remote, World) {
    let pipe = MemoryPipe::new();
    let mut cfg = host_config(tmp);
    cfg.view_distance = 3;
    cfg.backports = backports;
    let mut server = IntegratedServer::open(IntegratedConfig::new(cfg, "McLocal"), pipe.clone()).expect("the world opens");
    server.step();
    let mut remote = Remote::local(pipe.clone(), "McLocal", settings());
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

fn run(server: &mut IntegratedServer, remote: &mut Remote, world: &mut World, n: usize) -> Vec<Event> {
    let mut all = Vec::new();
    for _ in 0..n {
        server.step();
        all.extend(remote.tick(world));
    }
    all
}

fn finish(mut server: IntegratedServer, mut remote: Remote) {
    remote.disconnect();
    server.step();
    server.step();
    server.shutdown();
}

fn on() -> mc_backports::Backports {
    mc_backports::Backports::none().with(mc_backports::Feature::DustDots, true)
}

/// The cell of a lone dust two blocks from the player's feet, on a stone floor with air all round; the player's chunk holds it.
fn lone_dust(server: &mut IntegratedServer) -> (i32, i32, i32) {
    use mc_core::entity::Entity;
    let eid = server.host.server.net().players[0].eid;
    let (px, py, pz) = match server.host.server.world.entity_map.get(&eid) {
        Some(Entity::Player(p)) => (p.base.x.floor() as i32, p.base.shape.min_y.floor() as i32, p.base.z.floor() as i32),
        _ => panic!("the player is in the overworld"),
    };
    let at = (px + 2, py, pz);
    let t = server.host.server.net().ticks + 1;
    server.host.server.world_edit_at(t, |w| {
        for dx in -1..=1 {
            for dz in -1..=1 {
                for dy in 0..=2 {
                    w.set_block_with_metadata(at.0 + dx, at.1 + dy, at.2 + dz, 0, 0, 2);
                }
                w.set_block_with_metadata(at.0 + dx, at.1 - 1, at.2 + dz, 1, 0, 2);
            }
        }
        w.set_block_with_metadata(at.0, at.1, at.2, 55, 0, 2);
    });
    at
}

fn dust_changes(events: &[Event]) -> Vec<(i32, i32, i32)> {
    events.iter().filter_map(|e| if let Event::DustChanged(x, y, z) = e { Some((*x, *y, *z)) } else { None }).collect()
}

#[test]
fn a_click_on_a_lone_dust_makes_it_a_cross_on_both_sides_and_the_cross_is_saved() {
    let tmp = tempfile::tempdir().unwrap();
    let at = {
        let (mut server, mut remote, mut world) = open(tmp.path(), on());
        run(&mut server, &mut remote, &mut world, 40);
        let at = lone_dust(&mut server);
        run(&mut server, &mut remote, &mut world, 10);
        assert_eq!(world.get_block(at.0, at.1, at.2), 55, "the client has the dust");
        assert!(!world.dust_is_cross(at.0, at.1, at.2) && !server.host.server.world.dust_is_cross(at.0, at.1, at.2));
        // (this client has no game loop, so it never answered the server's join teleport; the server takes clicks from a player that did)
        server.host.server.net().players[0].teleported = true;
        // the click: empty hand, the top face
        remote.send_use(at.0, at.1, at.2, 1, &None, (0.5, 1.0, 0.5));
        let events = run(&mut server, &mut remote, &mut world, 10);
        if !server.host.server.world.dust_is_cross(at.0, at.1, at.2) {
            let (id, meta) = (server.host.server.world.get_block(at.0, at.1, at.2), server.host.server.world.get_block_metadata(at.0, at.1, at.2));
            let cells = server.host.server.world.chunk(at.0 >> 4, at.2 >> 4).map(|c| c.dust_cross.clone());
            let t = server.host.server.net().ticks + 1;
            let mut direct = None;
            server.host.server.world_edit_at(t, |w| direct = Some(w.dust_use(at.0, at.1, at.2)));
            panic!("the click did not mark the cross: block {id}:{meta} at {at:?}, cells {cells:?}, a direct dust_use gives {direct:?}");
        }
        assert!(world.dust_is_cross(at.0, at.1, at.2), "and told the client");
        assert_eq!(dust_changes(&events), vec![at], "once");
        // again: a dot
        remote.send_use(at.0, at.1, at.2, 1, &None, (0.5, 1.0, 0.5));
        let events = run(&mut server, &mut remote, &mut world, 10);
        assert!(!server.host.server.world.dust_is_cross(at.0, at.1, at.2) && !world.dust_is_cross(at.0, at.1, at.2));
        assert_eq!(dust_changes(&events), vec![at]);
        // and a cross once more, which the world saves
        remote.send_use(at.0, at.1, at.2, 1, &None, (0.5, 1.0, 0.5));
        run(&mut server, &mut remote, &mut world, 10);
        assert!(world.dust_is_cross(at.0, at.1, at.2));
        server.host.save(true);
        server.host.wait_chunk_io();
        finish(server, remote);
        at
    };
    // the world is opened again: the cross is read from the chunk and sent with it to the client that joins
    let (mut server, mut remote, mut world) = open(tmp.path(), on());
    let events = run(&mut server, &mut remote, &mut world, 60);
    assert!(server.host.server.world.dust_is_cross(at.0, at.1, at.2), "the server read the cross from the chunk");
    assert_eq!(world.get_block(at.0, at.1, at.2), 55);
    assert!(world.dust_is_cross(at.0, at.1, at.2), "the client was told with the chunk");
    assert!(dust_changes(&events).contains(&at));
    finish(server, remote);
}

#[test]
fn with_the_switch_off_the_click_does_nothing_and_nothing_is_sent() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut server, mut remote, mut world) = open(tmp.path(), mc_backports::Backports::none());
    run(&mut server, &mut remote, &mut world, 40);
    let at = lone_dust(&mut server);
    run(&mut server, &mut remote, &mut world, 10);
    server.host.server.net().players[0].teleported = true;
    remote.send_use(at.0, at.1, at.2, 1, &None, (0.5, 1.0, 0.5));
    let events = run(&mut server, &mut remote, &mut world, 10);
    assert!(!server.host.server.world.dust_is_cross(at.0, at.1, at.2) && !world.dust_is_cross(at.0, at.1, at.2));
    assert!(dust_changes(&events).is_empty());
    finish(server, remote);
}

#[test]
fn a_dust_message_for_a_chunk_the_client_lacks_or_a_bad_one_is_ignored() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut server, mut remote, mut world) = open(tmp.path(), on());
    run(&mut server, &mut remote, &mut world, 10);
    let mut ev = Vec::new();
    remote.dust_message(Some(&mc_net::dust_channel::encode(16_000, 64, 16_000, true)), &mut world, &mut ev);
    remote.dust_message(Some(&[1, 2, 3]), &mut world, &mut ev);
    remote.dust_message(None, &mut world, &mut ev);
    assert!(ev.is_empty());
    finish(server, remote);
}
