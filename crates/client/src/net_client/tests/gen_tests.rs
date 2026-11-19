//! SEEDGEN-LOD S3 (playtest 1115 L4), a real server and a real client (`MCRS|Gen`): the client lists the channel, the server sends the world's seed, bounds and
//! generator config, and the client puts the fragments back together into a message `SeedInfo::from_wire` reads. A server with the switch off sends none.

use super::*;
use mc_core::lod_seed::SeedInfo;
use mc_server::integrated::{IntegratedConfig, IntegratedServer, MemoryPipe};

fn open(tmp: &std::path::Path, share: bool) -> (IntegratedServer, Remote, World) {
    let pipe = MemoryPipe::new();
    let mut cfg = host_config(tmp);
    cfg.view_distance = 3;
    let mut server = IntegratedServer::open(IntegratedConfig::new(cfg, "McLocal"), pipe.clone()).expect("the world opens");
    server.host.server.net().lod_share_worldgen = share;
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

fn run(server: &mut IntegratedServer, remote: &mut Remote, world: &mut World, n: usize) {
    for _ in 0..n {
        server.step();
        remote.tick(world);
    }
}

fn finish(mut server: IntegratedServer, mut remote: Remote) {
    remote.disconnect();
    server.step();
    server.step();
    server.shutdown();
}

#[test]
fn the_client_receives_the_servers_seed_and_generator() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut server, mut remote, mut world) = open(tmp.path(), true);
    run(&mut server, &mut remote, &mut world, 20);
    let bytes = remote.take_gen_info().expect("the generator message came");
    let info = SeedInfo::from_wire(&bytes).expect("and decodes");
    assert_eq!(info.seed, 4242, "the seed of host_config");
    let source = server.host.server.world.source.as_ref().expect("a generator");
    assert_eq!(*info.config, *source.config);
    assert!(info.supported());
    // (LOD world id: the server's world folder holds a stamp, and the client got it with the message)
    let dir = server.host.server.world.storage.as_ref().expect("a world folder").dir.clone();
    let id = mc_core::lod_seed::read_world_id(&dir).expect("the server made the stamp");
    assert_eq!(info.world_id, Some(id));
    assert!(remote.take_gen_info().is_none(), "taken once");
    finish(server, remote);
}

#[test]
fn a_server_with_the_switch_off_sends_the_client_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut server, mut remote, mut world) = open(tmp.path(), false);
    run(&mut server, &mut remote, &mut world, 20);
    assert!(remote.take_gen_info().is_none());
    finish(server, remote);
}
