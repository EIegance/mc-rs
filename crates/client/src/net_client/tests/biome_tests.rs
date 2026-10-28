//! WG-E2, vertical biomes through a real server and a real client (`MCRS|Biomes`): a tall world with the `tall-mountains` preset (Deep Caverns
//! below y 0, Frozen Peaks above 200) sends its band biome definitions and the 3D cells of each column it sends; the client answers `biome_at(x,
//! y, z)` from them and falls back to the column biome where the cell holds none. A vanilla world sends and stores nothing.

use super::*;
use mc_core::worldgen_ext::WorldBounds;
use mc_server::integrated::{IntegratedConfig, IntegratedServer, MemoryPipe};

fn open(tmp: &std::path::Path, preset: Option<&str>, bounds: Option<WorldBounds>) -> (IntegratedServer, Remote, World) {
    let pipe = MemoryPipe::new();
    let mut cfg = host_config(tmp);
    cfg.view_distance = 3;
    cfg.worldgen = preset.map(str::to_string);
    cfg.worldgen_bounds = bounds;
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

/// A block column of the first chunk a `BiomesLoaded` event named, which must still hold its cells.
fn banded_column(world: &World, events: &[Event]) -> (i32, i32) {
    let (cx, cz) = events.iter().find_map(|e| if let Event::BiomesLoaded(x, z) = e { Some((*x, *z)) } else { None }).expect("a column with cells");
    assert!(world.chunk(cx, cz).is_some_and(|c| c.biome3d.is_some()), "the cells stay in the chunk ({cx}, {cz})");
    (cx * 16 + 3, cz * 16 + 5)
}

#[test]
fn a_tall_world_syncs_band_biomes_and_the_client_reads_them_by_y() {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let _lock = mc_core::client_bands::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let tmp = tempfile::tempdir().unwrap();
            let (mut server, mut remote, mut world) = open(tmp.path(), Some("tall-mountains"), Some(WorldBounds::TALL));
            let events = run(&mut server, &mut remote, &mut world, 60);
            assert!(events.iter().any(|e| matches!(e, Event::BiomesLoaded(..))), "the cells came with the chunks");
            // the definitions
            let deep = mc_core::client_bands::get(40).expect("Deep Caverns is defined");
            let peaks = mc_core::client_bands::get(41).expect("Frozen Peaks is defined");
            assert_eq!((deep.biome.name, peaks.biome.name), ("Deep Caverns", "Frozen Peaks"));
            assert_eq!((peaks.biome.temperature, peaks.biome.is_snowy(), peaks.sky, peaks.fog), (0.0, true, 0xC8D8F0, 0xC8D8F0), "a biome with no fog colour of its own sends the sky colour as the fog");
            assert!(mc_core::client_bands::get(99).is_none(), "an id the server did not define is unknown");
            // the cells: below y 0 the column is Deep Caverns, at the surface it is the column's biome
            let (x, z) = banded_column(&world, &events);
            assert_eq!(world.band_id_at(x, -50, z), Some(40));
            assert_eq!(world.biome_at(x, -50, z).name, "Deep Caverns");
            let column = world.get_biome(x, z);
            assert_eq!(world.band_id_at(x, 100, z), None);
            assert_eq!(world.biome_at(x, 100, z).id, column.id, "no cell: the column biome");
            // the same lookup on the server's world agrees
            assert_eq!(server.host.server.world.biome_at(x, -50, z).id, 40);
            // a cell of an id nobody defined reads as the column biome
            mc_core::client_bands::set(Vec::new());
            assert_eq!(world.band_id_at(x, -50, z), Some(40), "the cell is still stored");
            assert_eq!(world.biome_at(x, -50, z).id, column.id, "an undefined id falls back to the column biome");
            finish(server, remote);
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn a_vanilla_world_sends_no_definitions_and_stores_no_cells() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut server, mut remote, mut world) = open(tmp.path(), None, None);
    let events = run(&mut server, &mut remote, &mut world, 40);
    assert!(!events.iter().any(|e| matches!(e, Event::BiomesLoaded(..))));
    let loaded: Vec<(i32, i32)> = events.iter().filter_map(|e| if let Event::ChunkLoaded(x, z) = e { Some((*x, *z)) } else { None }).collect();
    assert!(!loaded.is_empty());
    assert!(loaded.iter().all(|&(x, z)| world.chunk(x, z).is_some_and(|c| c.biome3d.is_none())));
    let net = server.host.server.net();
    assert!(net.players[0].biomes.registered, "the client listed the channel");
    assert!(net.players[0].biomes.defs_sent.is_none(), "a world without band biomes sends nothing");
    finish(server, remote);
}

#[test]
fn a_cells_message_for_a_column_the_client_lacks_is_ignored() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut server, mut remote, mut world) = open(tmp.path(), None, None);
    run(&mut server, &mut remote, &mut world, 10);
    let pal = [41u8; 64];
    let data = mc_net::biome_channel::encode_cells(1000, 1000, &[(3, &pal)]);
    let mut ev = Vec::new();
    remote.biomes_message(Some(&data), &mut world, &mut ev);
    assert!(ev.is_empty() && world.chunk(1000, 1000).is_none());
    remote.biomes_message(Some(&[9, 9, 9]), &mut world, &mut ev);
    remote.biomes_message(None, &mut world, &mut ev);
    assert!(ev.is_empty());
    finish(server, remote);
}
