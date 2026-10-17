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

/// Q2 (play-test 3: "dying in the End crashes the client: chunk 2,2 not loaded"): everything else that asks a client world for a chunk
/// that has not arrived gets `ClientChunkCache`'s `EmptyChunk`, whose writes are ignored: nothing panics, whichever dimension.
#[test]
fn any_read_or_write_of_a_chunk_that_has_not_arrived_meets_the_empty_chunk() {
    for dimension in [0, -1, 1] {
        let mut w = client_world(dimension);
        // the spawn chunk of the report
        assert_eq!(w.get_surface_height(40, 40), -1);
        w.update_height_map(2, 2, 8, 70, 8);
        w.check_light(40, 70, 40);
        w.update_light(mc_core::world::LightType::Block, 40, 70, 40);
        assert_eq!(w.get_height(40, 40), 0);
        w.client_tick_chunks(&[(40.5, 70.0, 40.5)]);
        assert_eq!(w.loaded_chunk_count(), 0, "nothing was written into a chunk of the world");
    }
}

#[test]
fn the_nether_and_the_end_have_fixed_biomes() {
    assert_eq!(client_world(-1).get_biome(272, 192).id, 8);
    assert_eq!(client_world(1).get_biome(272, 192).id, 9);
}
