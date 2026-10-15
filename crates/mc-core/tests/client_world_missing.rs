//! The client's world before its chunks arrive (play-test 2: dying in the End and respawning, a new `ClientWorld` with no chunk at all):
//! `ClientChunkCache.getChunk` answers the shared `EmptyChunk(world, 0, 0)`, so `getBiome` and `getPrecipitationHeight` never fail.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::biome_source::BiomeSource;
use mc_core::world::World;

fn client_world(dimension: i32) -> World {
    let mut w = World::new(dimension == 0);
    w.dimension = dimension;
    w.log_changes = false;
    w.empty_for_missing = true;
    w
}

#[test]
fn the_overworlds_biomes_come_from_the_seed_zero_source_at_the_empty_chunks_column() {
    let mut w = client_world(0);
    let mut source = BiomeSource::new(0, WorldGeneratorType::Default);
    // chunk (17, 12) of the report: the biome is the one of chunk 0's column with the same local coordinates, for every missing chunk
    for (x, z) in [(272, 192), (279, 205), (-1000, 3000), (5, 9)] {
        let expected = source.get_biome(x & 15, z & 15).id;
        assert_eq!(w.get_biome(x, z).id, expected, "biome at {x},{z}");
    }
}

#[test]
fn nothing_blocks_in_a_chunk_that_has_not_arrived() {
    let mut w = client_world(0);
    assert_eq!(w.get_precipitation_height(272, 192), -1);
    assert_eq!(w.get_block(272, 64, 192), 0);
    assert!(!w.has_sky_access(272, 64, 192));
}

#[test]
fn the_nether_and_the_end_have_fixed_biomes() {
    assert_eq!(client_world(-1).get_biome(272, 192).id, 8);
    assert_eq!(client_world(1).get_biome(272, 192).id, 9);
}
