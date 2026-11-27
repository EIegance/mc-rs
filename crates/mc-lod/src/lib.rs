//! LOD slice L1 (`docs/extensions/lod/PLAN.md` sections 3 and 9): the data model of distant terrain **without a renderer and without a
//! network**. Plain data in, data out, so everything is unit-tested; the voxelizer (L2), the mesher (L3) and the protocol (L5) build on it.
//!
//! - [`voxel`]: the `u32` voxel (state 16 | biome 8 | light 8) and the [`ClassTable`] (what a block id looks like from far away).
//! - [`key`]: [`SectionKey`] (dimension, level, x, y, z packed in a `u64`) and [`RegionId`] (the store's file granularity).
//! - [`section`]: [`Section`], 32^3 voxels at one level, with its source, stamp, content version and opaque-edge mask.
//! - [`codec`]: palette + bit-packed indices (+ deflate), the format of the store and (later) the wire.
//! - [`colplane`] (LOD F1): the column plane of a section of level >= 3: per column up to 4 segments with exact heights (DH-style columns for the far levels).
//! - [`mip`]: level L+1 from the eight children of level L (the "visible from outside" rule), and the incremental pyramid update.
//! - [`store`]: one append-log file per 32x32-chunk region with an in-memory index, an LRU byte budget, compaction.
//! - [`colmesh`] (LOD F3): the column mesher of the far levels (>= 3): top faces at exact heights and the exposed parts of the sides, from the column plane.
//! - [`mesh`] (L3): a section and its neighbours to packed 8-byte quads (greedy, per face direction).
//! - [`morph`] (V2, T1): the rise of every column top toward its parent's top, for the level morph of the vertex shader.
//! - [`select`] (L3): which column nodes are drawn at which level (distance and `lod_quality`), and the resident-set bookkeeping.
//! - [`horizon`] (V2-2, T7): a conservative terrain-horizon visibility field that only orders LOD work (never culls).
//! - [`pool`]: a small nearest-first worker pool; the frame thread only submits and polls, it never waits.

pub mod codec;
pub mod colmesh;
pub mod colplane;
pub mod column;
pub mod hash;
pub mod horizon;
pub mod key;
pub mod mesh;
pub mod mip;
pub mod morph;
pub mod pool;
pub mod section;
pub mod select;
pub mod store;
pub mod surf;
pub mod voxel;
pub mod zoom;

pub use codec::CodecError;
pub use key::{RegionId, SectionKey};
pub use pool::JobPool;
pub use section::{Section, SectionMeta, Source};
pub use store::LodStore;
pub use voxel::{Class, ClassTable, Voxel};

/// Voxels along one section edge.
pub const SECTION_DIM: usize = 32;
/// Voxels in a section.
pub const SECTION_VOLUME: usize = SECTION_DIM * SECTION_DIM * SECTION_DIM;
/// The highest level a key can carry (3 bits); the plan builds levels 0..=5 for 80 chunks, 0..=6 covers 256.
pub const MAX_LEVEL: u8 = 7;
/// The level the mip pyramid is built up to by default (L5 = 1024 blocks a section).
pub const DEFAULT_TOP_LEVEL: u8 = 5;

#[cfg(test)]
mod seam_faults;

#[cfg(test)]
pub(crate) mod testutil {
    use crate::voxel::{Class, ClassTable};
    pub const STONE: u16 = 1;
    pub const GRASS: u16 = 2;
    pub const WATER: u16 = 9;
    /// PT22-WATER: ice (translucent, marked as ice: the mips keep its surface like water's).
    pub const ICE: u16 = 79;
    pub const LEAVES: u16 = 18;
    pub const GLASS: u16 = 20;
    pub const TALLGRASS: u16 = 31;
    /// LK-6: a plant drawn as crossed squares (the table marks it as a card plant).
    pub const FLOWER: u16 = 37;
    /// LOD-RAILS: a fence (thin, translucent) and a fence gate (a fence connects to it); stone is a link too.
    pub const FENCE: u16 = 85;
    pub const GATE: u16 = 107;
    /// A small hand-made classification: stone / grass opaque, water / leaves / glass translucent, tall grass a plant.
    pub fn table() -> ClassTable {
        let mut t = ClassTable::new();
        t.set(STONE, Class::Opaque, false);
        t.set(GRASS, Class::Opaque, false);
        t.set(8, Class::Translucent, true);
        t.set(WATER, Class::Translucent, true);
        t.set(ICE, Class::Translucent, false);
        t.set_ice(ICE, true);
        t.set(LEAVES, Class::Translucent, false);
        t.set_leaves(LEAVES, true);
        t.set(GLASS, Class::Translucent, false);
        t.set(TALLGRASS, Class::Plant, false);
        t.set(FLOWER, Class::Plant, false);
        t.set_card(FLOWER, true);
        t.set(FENCE, Class::Translucent, false);
        t.set_thin(FENCE, true);
        t.set(GATE, Class::Translucent, false);
        t.set_link(GATE, true);
        t.set_link(STONE, true);
        t
    }
    pub fn v(id: u16) -> u32 {
        crate::voxel::pack(id << 4, 1, 0)
    }
}
