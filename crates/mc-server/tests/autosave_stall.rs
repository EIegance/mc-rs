//! The tick thread's cost of the 900-tick autosave on an explored world (AUTOSAVE-DIRTY), measured with the real queued storage:
//! a (2 R + 1)^2 chunk area is generated and saved once, then for three rounds 20 ticks pass and the autosave runs, once with every
//! chunk marked dirty (what the autosave did before it followed `WorldChunk.shouldSave`: every loaded chunk written) and once as it is now.
//! Off unless `AUTOSAVE_STALL_RADIUS` is set (`remote.py test -- --env AUTOSAVE_STALL_RADIUS=10 -k autosave_stall`); then the table of
//! `autosave_stall: R <r> <mode> round <n>: <ms> ms on the tick thread, <chunks> chunks, <entity chunks> with entities` is the panic message
//! of the test (the runner shows the output of failures only).

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::world::storage::RegionStorage;
use std::time::Instant;

#[test]
fn autosave_stall() {
    let Some(radius) = std::env::var("AUTOSAVE_STALL_RADIUS").ok().and_then(|r| r.parse::<i32>().ok()) else { return };
    let report = std::thread::Builder::new().stack_size(512 << 20).spawn(move || run(radius)).unwrap().join().unwrap();
    panic!("autosave_stall results:\n{}", report.join("\n"));
}

fn run(radius: i32) -> Vec<String> {
    let mut report = Vec::new();
    let dir = std::env::temp_dir().join(format!("mc-autosave-stall-{}-{radius}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let started = mc_core::server::start_with(4242, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.seed_unpinned(12345);
    let mut storage = RegionStorage::new(&dir);
    storage.set_async_io(true);
    world.storage = Some(storage);
    world.init_weather_and_darkness();
    let t = Instant::now();
    for cx in -radius..=radius {
        for cz in -radius..=radius {
            world.load_chunk(cx, cz);
        }
    }
    report.push(format!("autosave_stall: R {radius}: {} chunks loaded in {:.1} s", world.chunk_map().len(), t.elapsed().as_secs_f64()));
    // the world on disk, as a long-running server has it (every chunk was dirty: generated)
    world.save_all_chunks().expect("saves");
    let loaded = world.chunk_map().len();
    for (mode, all_dirty) in [("every chunk (before)", true), ("shouldSave (after)", false)] {
        for round in 0..3 {
            for _ in 0..20 {
                world.tick_server();
            }
            if all_dirty {
                let keys: Vec<(i32, i32)> = world.chunk_map().keys().copied().collect();
                for k in keys {
                    world.chunk_mut(k.0, k.1).unwrap().mark_dirty();
                }
            }
            let entity_chunks = world.chunk_map().values().filter(|c| c.last_save_had_entities).count();
            let dirty_chunks = world.chunk_map().values().filter(|c| c.dirty).count();
            let t = Instant::now();
            world.autosave_chunks();
            let held = t.elapsed();
            world.wait_chunk_io();
            report.push(format!(
                "autosave_stall: R {radius} {mode} round {round}: {:.1} ms on the tick thread, {loaded} chunks, {dirty_chunks} dirty, {entity_chunks} with entities",
                held.as_secs_f64() * 1e3
            ));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    report
}
