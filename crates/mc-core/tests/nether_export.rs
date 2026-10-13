//! Not a test: the Nether's side of the vanilla-export check (`tools/scripts/check_nether_export.py`). With
//! `NETHER_EXPORT_DIR` (a world directory), `NETHER_EXPORT_SEED` and `NETHER_EXPORT_RADIUS` set it generates and populates
//! the chunks -R..R of a Nether (the port's `NetherChunkGenerator`) and saves them under `DIM-1/region`, as the server does;
//! the script then lets the original server load, re-save and compare them. Run with `-- --ignored`.

use mc_core::world::{ChunkSource, World};

#[test]
#[ignore]
fn export_a_nether() {
    let Ok(dir) = std::env::var("NETHER_EXPORT_DIR") else { return };
    let seed: i64 = std::env::var("NETHER_EXPORT_SEED").expect("NETHER_EXPORT_SEED").parse().expect("a seed");
    let radius: i32 = std::env::var("NETHER_EXPORT_RADIUS").expect("NETHER_EXPORT_RADIUS").parse().expect("a radius");
    let mut world = World::new(false);
    world.dimension = -1;
    world.yeets_water = true;
    world.source = Some(Box::new(ChunkSource::new_nether(seed)));
    world.random.set_seed(77);
    world.storage = Some(mc_core::world::storage::RegionStorage::new(std::path::Path::new(&dir).join("DIM-1")));
    for cx in -radius..=radius {
        for cz in -radius..=radius {
            world.load_chunk(cx, cz);
        }
    }
    world.save_all_chunks().expect("the Nether saves");
    eprintln!("nether export: {} chunks saved under {dir}/DIM-1/region", world.loaded_chunk_count());
}
