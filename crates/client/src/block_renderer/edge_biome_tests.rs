//! lod-water: the biome of a column whose chunk is not loaded, for the tint blend at the edge of the loaded chunks.

use super::*;
use mc_core::chunk::Chunk;
use mc_core::pos_hash::ChunkMap;

fn chunk_of(cx: i32, cz: i32, biome: u8) -> Chunk {
    let mut c = Chunk::empty(cx, cz);
    c.biomes = vec![biome; 256];
    c
}

#[test]
fn an_unloaded_column_takes_the_nearest_loaded_columns_biome_only_with_lod_on() {
    let mut chunks: ChunkMap<Chunk> = ChunkMap::default();
    chunks.insert((0, 0), chunk_of(0, 0, 0));
    chunks.insert((1, 0), chunk_of(1, 0, 7));
    let v = ChunkMapView::new(&chunks, true);
    // (lod off: vanilla's plains)
    assert_eq!(v.edge_biome_with(false, -1, 5), 1);
    // west of chunk (0, 0): its own edge column (ocean)
    assert_eq!(v.edge_biome_with(true, -1, 5), 0);
    // a corner: (-1, 16) is in chunk (-1, 1), whose only loaded neighbour is (0, 0), across the diagonal
    assert_eq!(v.edge_biome_with(true, -1, 16), 0);
    // east of chunk (1, 0)
    assert_eq!(v.edge_biome_with(true, 32, 3), 7);
    // north of the pair: the first loaded neighbour in the order west, east, north, south, ... : chunk (0, 1)'s south is (0, 0): 0
    assert_eq!(v.edge_biome_with(true, 3, -1), 0);
    assert_eq!(v.edge_biome_with(true, 20, -1), 7);
    // nothing loaded round it: plains
    assert_eq!(v.edge_biome_with(true, 200, 200), 1);
}
