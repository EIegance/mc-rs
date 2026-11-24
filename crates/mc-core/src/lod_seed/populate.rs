//! LOD v2 V2-7, near part (`docs/extensions/lod/V2-PLAN.md` D5; **not vanilla**, an extension): the seed land of levels 0 and 1 made from the world's own
//! population. Each sampler keeps a scratch [`World`] (a window of generated chunks, the World Studio preview's way) with the server's chunk source for the
//! seed's config; a chunk of a level-0 node is read once the 3 x 3 chunks round it are loaded, which is when every population that writes into it has run
//! (`WorldChunk.populate` needs the +x, +z and +x+z neighbours of a chunk loaded, so the populations of `(cx - 1 ..= cx, cz - 1 ..= cz)` have run). The
//! trees, flowers, tall grass, lakes, snow and structures are then the real ones: the 1.6.4 populate order and Random draws of `populate::populate_chunk`
//! (the same code the server runs), voxelized like a real chunk ([`lod_vox::voxelize`]).
//!
//! What can still differ from the world the player meets: a population whose features overlap a neighbour population's (a tree that does not fit because a
//! neighbour's tree came first, and the draws after it) when the server populated the two in the other order; the height of big oaks (`LargeOakTreeFeature`
//! keeps the first height it drew in a session, D31); a cascade (a feature that reaches a chunk not loaded yet) that the server ran differently.
//!
//! The window keeps at most [`WINDOW_CAP`] chunks; past it the window starts again from nothing (the chunk source, its structure starts and caches, is kept).
//! Only a whole reset is safe: a chunk dropped alone would come back without the features its populated neighbours had already put into it.

use super::{SeedInfo, SEED_SHADE_SKY};
use crate::lod_vox::{self, ChunkColumn, ChunkSnapshot, SLAB_HEIGHT};
use crate::world::{ChunkSource, World};
use mc_lod::voxel;

/// Chunks a window keeps before it starts again (about 64 MB at the vanilla height).
pub const WINDOW_CAP: usize = 576;

/// The scratch world of one sampler (one seed worker).
pub struct PopWindow {
    world: World,
    info: SeedInfo,
    /// Chunks before a reset ([`WINDOW_CAP`]; the tests lower it).
    pub cap: usize,
    /// Window resets so far.
    pub resets: u64,
}

impl PopWindow {
    pub fn new(info: &SeedInfo) -> PopWindow {
        let mut source = ChunkSource::with_config(info.seed, crate::biome_layer::WorldGeneratorType::Default, true, info.config.clone());
        source.set_top(info.bounds.max_y);
        PopWindow { world: Self::world(info, Box::new(source)), info: info.clone(), cap: WINDOW_CAP, resets: 0 }
    }

    fn world(info: &SeedInfo, source: Box<ChunkSource>) -> World {
        let mut w = World::new(true);
        w.seed_unpinned(info.seed);
        w.source = Some(source);
        // (the Deep is not made: the seed land has no rows below 0, as before)
        w.set_bounds(info.bounds);
        w
    }

    /// Chunks in the window now.
    pub fn len(&self) -> usize {
        self.world.chunk_map().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn reset(&mut self) {
        let mut source = self.world.source.take().expect("the window's chunk source");
        source.load_order.clear();
        source.cascades.clear();
        self.world = Self::world(&self.info, source);
        self.resets += 1;
    }

    /// Chunk `(cx, cz)` after every population that writes into it, voxelized as a real chunk (with `stamp`). The air keeps the seed land's shade floor
    /// ([`SEED_SHADE_SKY`]): the window's light is the generator's straight-down light and the populations' own updates, not the light the server spreads
    /// later.
    pub fn column(&mut self, cx: i32, cz: i32, stamp: u32) -> ChunkColumn {
        let missing = (-1..=1).flat_map(|dz| (-1..=1).map(move |dx| (cx + dx, cz + dz))).filter(|&(x, z)| self.world.chunk(x, z).is_none()).count();
        if missing > 0 && self.len() + missing > self.cap {
            self.reset();
        }
        for dz in -1..=1 {
            for dx in -1..=1 {
                self.world.load_chunk(cx + dx, cz + dz);
            }
        }
        let chunk = self.world.chunk(cx, cz).expect("loaded above");
        let mut col = lod_vox::voxelize(&ChunkSnapshot::take(chunk), 0, true, stamp);
        for (si, slab) in col.slabs.iter_mut().enumerate() {
            let Some(slab) = slab else { continue };
            let y0 = (col.min_sy + si as i32) * SLAB_HEIGHT;
            for (i, v) in slab.iter_mut().enumerate() {
                // (row 0 is never lit, as the straight-down rule has it)
                if voxel::is_air(*v) && y0 + (i >> 8) as i32 != 0 && voxel::sky_light(*v) < SEED_SHADE_SKY {
                    *v = voxel::with_light(*v, SEED_SHADE_SKY, voxel::block_light(*v));
                }
            }
        }
        col
    }

    /// The chunk as the window has it (the tests compare it with a world of their own).
    pub fn chunk(&self, cx: i32, cz: i32) -> Option<&crate::chunk::Chunk> {
        self.world.chunk(cx, cz)
    }
}

#[cfg(test)]
mod tests;
