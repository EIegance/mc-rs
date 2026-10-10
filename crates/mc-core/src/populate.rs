//! Chunk population (`OverworldChunkGenerator.populateChunk`), bug-for-bug. Ported so far: the final snow and ice
//! pass. The features it runs are in `feature` / `tree`.

use crate::world::World;

const ICE: i32 = 79;
const SNOW_LAYER: i32 = 78;

/// The end of `populateChunk`: for the 16x16 columns from (chunkX * 16 + 8, chunkZ * 16 + 8) - offset by 8, so they
/// straddle four chunks - freeze the water just below the precipitation height (`canFreeze`, without the
/// non-water-neighbour requirement) and put a snow layer at it (`canSnowFall`). Both with flags 2.
pub fn snow_and_ice(world: &mut World, chunk_x: i32, chunk_z: i32) {
    let x0 = chunk_x.wrapping_mul(16) + 8;
    let z0 = chunk_z.wrapping_mul(16) + 8;
    for dx in 0..16 {
        for dz in 0..16 {
            let top = world.get_precipitation_height(x0 + dx, z0 + dz);
            if world.can_freeze(dx + x0, top - 1, dz + z0, false) {
                world.set_block_with_metadata(dx + x0, top - 1, dz + z0, ICE, 0, 2);
            }
            if world.can_snow_fall(dx + x0, top, dz + z0) {
                world.set_block_with_metadata(dx + x0, top, dz + z0, SNOW_LAYER, 0, 2);
            }
        }
    }
}
