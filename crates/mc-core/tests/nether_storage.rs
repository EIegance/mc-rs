//! The Nether in a world directory (D156): chunks generated and populated in a Nether world are saved under `DIM-1/region`
//! and come back unchanged when a new world reads them (`AnvilChunkStorage`: the same chunk NBT, bytes for bytes). The
//! generated chunks themselves are compared with the original's in `oracle_nether.rs` (their saved NBT is the vanilla
//! format), so a Nether directory the port writes is one the original loads.

use mc_core::nbt::{self, Nbt, NbtCompound};
use mc_core::world::{ChunkSource, World};

fn nether(dir: &std::path::Path) -> World {
    let mut world = World::new(false);
    world.dimension = -1;
    world.yeets_water = true;
    world.source = Some(Box::new(ChunkSource::new_nether(42)));
    world.random.set_seed(77);
    world.storage = Some(mc_core::world::storage::RegionStorage::new(dir.join("DIM-1")));
    world
}

fn chunk_bytes(world: &World, cx: i32, cz: i32) -> Vec<u8> {
    let level = world.chunk(cx, cz).expect("loaded").write_nbt(0, false, &[]);
    let mut root = NbtCompound::new();
    root.put("Level", Nbt::Compound(level));
    nbt::write_ref(&mc_jvm::JString::from(""), &root).unwrap()
}

#[test]
fn nether_chunks_survive_a_save_and_a_load() {
    let dir = std::env::temp_dir().join(format!("mc-nether-storage-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut w = nether(&dir);
    let chunks = [(0, 0), (1, 0), (0, 1), (-1, -1)];
    for &(cx, cz) in &chunks {
        w.load_chunk(cx, cz);
    }
    let before: Vec<Vec<u8>> = chunks.iter().map(|&(cx, cz)| chunk_bytes(&w, cx, cz)).collect();
    w.save_all_chunks().expect("the Nether saves");
    let region = dir.join("DIM-1").join("region").join("r.0.0.mca");
    assert!(region.exists(), "DIM-1/region/r.0.0.mca was written");
    let mut r = nether(&dir);
    for (k, &(cx, cz)) in chunks.iter().enumerate() {
        r.load_chunk(cx, cz);
        assert_eq!(chunk_bytes(&r, cx, cz), before[k], "chunk {cx},{cz} after the reload");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
