#![allow(dead_code, clippy::all)] // D155 step 4: transcribed from vanilla, not wired in yet (WIP)
//! `BlockRenderer` (D155 part 2b): the world's blocks tesselated as the original does it - the standard block with
//! flat shading or smooth lighting / ambient occlusion (the "minimum" and "maximum" variants), the six face
//! tesselators with their texture rotations, crossed plants, crops, stems, torches, lily pads, liquids, cactus,
//! fences, stairs, pillars, vines, ladders and rails. Render types the port has not reached yet are drawn from an
//! approximation (boxes with the block's sprites) and listed once on stderr.
//!
//! Float semantics follow the original: `float` where it uses `float`, `double` for positions and texture
//! coordinates, the tesselator's `(float)` conversions at the vertex.
//!
//! Extending (mod system, planned, item 3): a mod block either uses a vanilla render type with its own sprites or
//! registers a render type of its own, drawn through the renderer seam (`rd::`, item 2) and never through `gl::`.
//! Mod sprites go in an atlas of their own, because adding them to the vanilla atlas would move vanilla's stitched
//! sprites. The vanilla render types here keep vanilla's call order.

#![allow(clippy::precedence, clippy::identity_op, clippy::if_same_then_else, clippy::manual_range_patterns, clippy::needless_range_loop, clippy::manual_clamp, dead_code, clippy::too_many_arguments)]

use crate::atlas::{Atlas, Sprite};
use crate::block_render_table::BlockRender;
use crate::render_world::Colormaps;
use mc_core::biome::Biome;
use mc_core::block::{self, Material};
use mc_core::chunk::Chunk;
use mc_core::relight::Kind;
use render_gl::Tesselator;
/// The bounds each `Block` object holds (`Block.minX` ...), by block id: a small map searched linearly (a section
/// meets a few dozen ids; the lookups happen per block, where hashing cost more than the search).
struct ShapeMap(Vec<(i32, [f64; 6])>);

impl Default for ShapeMap {
    fn default() -> Self {
        // (room for the ids of a section: the map grew by doubling for every section compiled)
        ShapeMap(Vec::with_capacity(64))
    }
}

impl ShapeMap {
    fn get(&self, id: &i32) -> Option<&[f64; 6]> {
        self.0.iter().find(|e| e.0 == *id).map(|e| &e.1)
    }

    fn insert(&mut self, id: i32, shape: [f64; 6]) {
        match self.0.iter_mut().find(|e| e.0 == id) {
            Some(e) => e.1 = shape,
            None => self.0.push((id, shape)),
        }
    }
}

mod connected;
mod generated;
mod special;
mod special2;
mod stained_pane;

/// `WorldView` as the chunk renderer sees it (`WorldRegion`): blocks, metadata, light colours, biomes.
pub trait BlockView {
    /// `getBlock`: 0 outside the world's height and in chunks that are not there.
    fn get_block(&self, x: i32, y: i32, z: i32) -> i32;
    fn get_metadata(&self, x: i32, y: i32, z: i32) -> i32;
    /// `ComparatorBlockEntity.getOutputSignal()` of the comparator at a position: always 0 on the client.
    fn comparator_output(&self, x: i32, y: i32, z: i32) -> i32;
    /// `getLightColor(x, y, z, blockLight)`: `skyLight << 20 | max(blockLight, light) << 4`.
    fn light_color(&self, x: i32, y: i32, z: i32, block_light: i32) -> i32;
    fn biome(&self, x: i32, z: i32) -> &'static Biome;
    /// WG-E2: the band biome id of the 3D cell holding (x, y, z) (`Chunk::biome3d`); None where the chunk has no cell there (every view of a
    /// world without band biomes).
    fn band_cell(&self, _x: i32, _y: i32, _z: i32) -> Option<u8> {
        None
    }
    /// WG-E2: whether any of the 3 x 3 chunks round chunk (cx, cz) has cells in section `sy` (the tints of that section read them).
    fn band_cells_near(&self, _cx: i32, _sy: i32, _cz: i32) -> bool {
        false
    }
    /// `WorldRegion.getRawBrightness(x, y, z)` (the neighbour rule of slabs, farmland and the old stairs included).
    fn raw_brightness(&self, x: i32, y: i32, z: i32) -> i32;
    /// `bp_dust_dots`: whether the redstone dust at the cell was made a cross (the block there is not looked at).
    fn dust_is_cross(&self, _x: i32, _y: i32, _z: i32) -> bool {
        false
    }
}

/// The sky light of a section the mesher reads in a world with sky light. A section without a sky array never exists there (1.6.4 would throw);
/// DIMS-PANIC: it showed up when a copy of a world without sky was meshed as one with, so this is a backstop that reads dark and says so once,
/// not a reason to stop the mesh worker.
fn sky_of(s: &mc_core::chunk::Section, x: i32, y: i32, z: i32) -> i32 {
    if s.sky_light.is_none() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| eprintln!("[mesh] a section without sky light in a world with sky light (read as dark); another world's data reached the mesher"));
        return 0;
    }
    s.get_sky_light(x, y, z)
}

/// The chunk map as a `WorldRegion` whose missing chunks are `EmptyChunk`s (block 0, light 0).
pub struct ChunkMapView<'a> {
    pub chunks: &'a mc_core::pos_hash::ChunkMap<Chunk>,
    pub has_sky: bool,
    /// The chunks of a 3 x 3 window looked up ahead (`around`): the lowest chunk x and z, and the map's answer for each
    /// (the same references a lookup gives: a cache of an unchanging map).
    pub window: Option<(i32, i32, [Option<&'a Chunk>; 9])>,
    /// A view of a copy of part of the world (`mesh_ahead::MeshInput`): the copy holds the window's columns and only
    /// the sections `lo..=hi` of each; a read anywhere else is flagged (the copy cannot answer it as the world would).
    pub bound: Option<&'a ViewBound>,
    /// The client relight's light (`client_light.rs`, option `client_relight`): read in place of the chunks' light where it has the
    /// chunk; `None` with the option off (vanilla's light).
    pub overlay: Option<crate::client_light::OverlayRef<'a>>,
    /// SOD-1: the cells in and round the section being compiled, copied flat (`level_slice.rs`); a read inside is answered from it, the rest as before.
    pub slice: Option<crate::level_slice::LevelSlice>,
    /// WG-D6: the world's block range `(min_y, max_y - 1)` when the view was made for one column's window (`around_with`: the centre chunk's);
    /// None: each read asks the chunk it reads (`y_span`). Vanilla bounds are `(0, 255)` either way.
    pub span: Option<(i32, i32)>,
}

/// What a copied part of the world holds (see [`ChunkMapView::bound`]), and whether a read went outside it.
pub struct ViewBound {
    pub lo: i32,
    pub hi: i32,
    pub escaped: std::cell::Cell<bool>,
}

impl<'a> ChunkMapView<'a> {
    /// A view of the map.
    pub fn new(chunks: &'a mc_core::pos_hash::ChunkMap<Chunk>, has_sky: bool) -> Self {
        Self { chunks, has_sky, window: None, bound: None, overlay: crate::client_light::read(), slice: None, span: None }
    }

    /// A view with the chunks round (cx, cz) looked up once.
    pub fn around(chunks: &'a mc_core::pos_hash::ChunkMap<Chunk>, has_sky: bool, cx: i32, cz: i32) -> Self {
        Self::around_with(chunks, has_sky, cx, cz, crate::client_light::read())
    }

    /// [`ChunkMapView::around`] with the overlay given (a mesh worker's copy, or none).
    pub fn around_with(chunks: &'a mc_core::pos_hash::ChunkMap<Chunk>, has_sky: bool, cx: i32, cz: i32, overlay: Option<crate::client_light::OverlayRef<'a>>) -> Self {
        let mut w: [Option<&'a Chunk>; 9] = [None; 9];
        for (i, slot) in w.iter_mut().enumerate() {
            let (dx, dz) = ((i % 3) as i32 - 1, (i / 3) as i32 - 1);
            *slot = chunks.get(&(cx.wrapping_add(dx), cz.wrapping_add(dz)));
        }
        let span = w[4].map_or((0, 255), |c| {
            let b = c.bounds();
            (b.min_y, b.max_y - 1)
        });
        Self { chunks, has_sky, window: Some((cx.wrapping_sub(1), cz.wrapping_sub(1), w)), bound: None, overlay, slice: None, span: Some(span) }
    }

    /// WG-D6: the block range `(min_y, max_y - 1)` of the world at column (x, z): the view's, or the one the chunk there is in (vanilla `(0, 255)`
    /// where it has no bands or is not there).
    #[inline]
    pub fn y_span(&self, x: i32, z: i32) -> (i32, i32) {
        match self.span {
            Some(s) => s,
            None => self.chunk(x, z).map_or((0, 255), |c| {
                let b = c.bounds();
                (b.min_y, b.max_y - 1)
            }),
        }
    }

    /// A read of the section of block y (inside the world's bounds) of a chunk that is there: flagged when a bounded view's copy does not
    /// hold that section.
    #[inline]
    fn touch(&self, y: i32) {
        if let Some(b) = self.bound {
            let s = y >> 4;
            if s < b.lo || s > b.hi {
                b.escaped.set(true);
            }
        }
    }

    fn chunk(&self, x: i32, z: i32) -> Option<&'a Chunk> {
        let (cx, cz) = (x >> 4, z >> 4);
        if let Some((x0, z0, w)) = &self.window {
            let (dx, dz) = (cx.wrapping_sub(*x0), cz.wrapping_sub(*z0));
            if (0..3).contains(&dx) && (0..3).contains(&dz) {
                return w[(dx + dz * 3) as usize];
            }
        }
        if let Some(b) = self.bound {
            // (the copy holds the window only)
            b.escaped.set(true);
        }
        self.chunks.get(&(cx, cz))
    }

    /// lod-water: the biome id of a column whose chunk is not loaded, for the tint blend of the columns at the edge of the loaded chunks. Vanilla (the client has
    /// no biome there) and without `lod`: plains, so the outermost column of a lake takes a 3 x 3 average with white (a one-block line of another water colour
    /// at the real terrain's edge, where the distant terrain's own blend uses the true biomes). With `lod` on: the nearest column of a loaded neighbouring chunk
    /// (the edge is replicated: the blend sees the water's own biome beyond the edge, the colour the distant terrain gives the columns there).
    fn edge_biome(&self, x: i32, z: i32) -> u8 {
        self.edge_biome_with(crate::lod_cfg::params().enabled, x, z)
    }

    fn edge_biome_with(&self, lod: bool, x: i32, z: i32) -> u8 {
        if !lod {
            return 1;
        }
        let (cx, cz) = (x >> 4, z >> 4);
        for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1), (-1, -1), (1, -1), (-1, 1), (1, 1)] {
            let (nx, nz) = (cx.wrapping_add(dx), cz.wrapping_add(dz));
            // (the copy of a mesh job holds its 3 x 3 window only: a chunk outside it is not asked)
            if let Some((x0, z0, _)) = &self.window {
                if !(0..3).contains(&nx.wrapping_sub(*x0)) || !(0..3).contains(&nz.wrapping_sub(*z0)) {
                    continue;
                }
            }
            let (px, pz) = (if dx < 0 { cx * 16 - 1 } else if dx > 0 { cx * 16 + 16 } else { x }, if dz < 0 { cz * 16 - 1 } else if dz > 0 { cz * 16 + 16 } else { z });
            if let Some(c) = self.chunk(px, pz) {
                if let Some(&b) = c.biomes.get(((pz & 15) << 4 | (px & 15)) as usize) {
                    return b;
                }
            }
        }
        1
    }

    /// `WorldChunk.getLightAt(type, x, y, z)` (y already clamped to 0..255); an `EmptyChunk` gives 0.
    fn light(&self, sky: bool, x: i32, y: i32, z: i32) -> i32 {
        if let Some(v) = self.slice.as_ref().and_then(|s| s.light(sky, x, y, z)) {
            return v;
        }
        let Some(c) = self.chunk(x, z) else { return 0 };
        self.touch(y);
        if let Some(v) = self.overlay.as_ref().and_then(|o| o.get(if sky { Kind::Sky } else { Kind::Block }, x, y, z)) {
            return if sky && !self.has_sky { 0 } else { v };
        }
        match c.section_at(y) {
            None => {
                if c.has_sky_access_at(x & 15, y, z & 15) {
                    if sky { 15 } else { 0 }
                } else {
                    0
                }
            }
            Some(s) => {
                if sky {
                    if self.has_sky { sky_of(s, x & 15, y & 15, z & 15) } else { 0 }
                } else {
                    s.get_block_light(x & 15, y & 15, z & 15)
                }
            }
        }
    }

    /// `WorldRegion.getBrightness(LightType, x, y, z)`.
    fn brightness(&self, sky: bool, x: i32, y: i32, z: i32) -> i32 {
        let (lo, hi) = self.y_span(x, z);
        let y = y.clamp(lo, hi);
        if sky && !self.has_sky {
            return 0;
        }
        if block::uses_neighbor_light(self.get_block(x, y, z)) {
            let mut v = self.light(sky, x, (y + 1).min(hi), z);
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let n = self.light(sky, x + dx, y, z + dz);
                if n > v {
                    v = n;
                }
            }
            v
        } else {
            self.light(sky, x, y, z)
        }
    }
}

impl ChunkMapView<'_> {
    /// `WorldRegion.getRawBrightness(x, y, z, useNeighborLight)` with `ambientDarkness` 0.
    fn raw_brightness_with(&self, x: i32, y: i32, z: i32, use_neighbor: bool) -> i32 {
        if use_neighbor && matches!(self.get_block(x, y, z), 44 | 126 | 60 | 53 | 67) {
            let mut v = self.raw_brightness_with(x, y + 1, z, false);
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                v = v.max(self.raw_brightness_with(x + dx, y, z + dz, false));
            }
            return v;
        }
        if (y as u32) >= 256 {
            let (lo, hi) = self.y_span(x, z);
            if y < lo {
                return 0;
            }
            if y > hi {
                return 15;
            }
        }
        if let Some(v) = self.slice.as_ref().and_then(|s| s.raw(x, y, z)) {
            return v;
        }
        let Some(c) = self.chunk(x, z) else { return 0 };
        self.touch(y);
        if let Some(o) = self.overlay.as_ref() {
            if let (Some(sky), Some(blk)) = (o.get(Kind::Sky, x, y, z), o.get(Kind::Block, x, y, z)) {
                return (if self.has_sky { sky } else { 0 }).max(blk);
            }
        }
        match c.section_at(y) {
            None => {
                // (WG-D6: a missing section below the core band is dark, not open sky; the core band's rows are always y >= 0)
                if self.has_sky && y >= 0 { 15 } else { 0 }
            }
            Some(s) => {
                let sky = if self.has_sky { sky_of(s, x & 15, y & 15, z & 15) } else { 0 };
                sky.max(s.get_block_light(x & 15, y & 15, z & 15))
            }
        }
    }
}

impl BlockView for ChunkMapView<'_> {
    fn raw_brightness(&self, x: i32, y: i32, z: i32) -> i32 {
        self.raw_brightness_with(x, y, z, true)
    }

    fn get_block(&self, x: i32, y: i32, z: i32) -> i32 {
        if (y as u32) >= 256 {
            let (lo, hi) = self.y_span(x, z);
            if y < lo || y > hi {
                return 0;
            }
        }
        if let Some(v) = self.slice.as_ref().and_then(|s| s.block(x, y, z)) {
            return v;
        }
        self.touch(y);
        self.chunk(x, z).map_or(0, |c| c.get_block(x & 15, y, z & 15))
    }

    fn get_metadata(&self, x: i32, y: i32, z: i32) -> i32 {
        if (y as u32) >= 256 {
            let (lo, hi) = self.y_span(x, z);
            if y < lo || y > hi {
                return 0;
            }
        }
        if let Some(v) = self.slice.as_ref().and_then(|s| s.metadata(x, y, z)) {
            return v;
        }
        self.touch(y);
        self.chunk(x, z).map_or(0, |c| c.get_metadata(x & 15, y, z & 15))
    }

    fn dust_is_cross(&self, x: i32, y: i32, z: i32) -> bool {
        self.chunk(x, z).is_some_and(|c| c.is_cross(x & 15, y, z & 15))
    }

    fn comparator_output(&self, _x: i32, _y: i32, _z: i32) -> i32 {
        // (the client's comparator block entities are made by `Chunk.getBlockEntity` with output 0 and nothing sets it: the
        // server sends no description packet and the client world runs no block updates)
        0
    }

    fn light_color(&self, x: i32, y: i32, z: i32, block_light: i32) -> i32 {
        let var5 = self.brightness(true, x, y, z);
        let mut var6 = self.brightness(false, x, y, z);
        if var6 < block_light {
            var6 = block_light;
        }
        var5 << 20 | var6 << 4
    }

    fn band_cell(&self, x: i32, y: i32, z: i32) -> Option<u8> {
        self.chunk(x, z)?.biome3d.as_ref()?.get(x & 15, y, z & 15)
    }

    fn band_cells_near(&self, cx: i32, sy: i32, cz: i32) -> bool {
        (-1..=1).any(|dz| {
            (-1..=1).any(|dx| {
                self.chunk(cx.wrapping_add(dx).wrapping_mul(16), cz.wrapping_add(dz).wrapping_mul(16)).is_some_and(|c| c.biome3d.as_ref().is_some_and(|b| b.has_section(sy)))
            })
        })
    }

    fn biome(&self, x: i32, z: i32) -> &'static Biome {
        if let Some(id) = self.slice.as_ref().and_then(|s| s.biome_id(x, z)) {
            return mc_core::client_bands::biome_of(id);
        }
        let id = match self.chunk(x, z) {
            Some(c) => c.biomes.get(((z & 15) << 4 | (x & 15)) as usize).copied().unwrap_or(1),
            None => self.edge_biome(x, z),
        };
        mc_core::client_bands::biome_of(id)
    }
}

/// SOD-23: `info(id).is_some_and(|b| b.solid_render)` for every id below 4096, made on the first ask (the table behind `info` is static).
fn solid_render_table() -> &'static [bool] {
    static T: std::sync::OnceLock<Vec<bool>> = std::sync::OnceLock::new();
    T.get_or_init(|| (0..4096).map(|id| info(id).is_some_and(|b| b.solid_render)).collect())
}

/// SOD-23: the blocks whose faces `should_render_face` decides by the full-cube shape and the neighbour's `solid_render` alone (the `_ => base` arm with the
/// full box): standard blocks (render type 0) that are full opaque cubes, but for the ids the rule has an arm of its own for.
fn plain_cube_table() -> &'static [bool] {
    static T: std::sync::OnceLock<Vec<bool>> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        // (the ids of `should_render_face`'s own arms, leaves (18) and the observer (203, drawn by its own function) with them)
        const OWN_RULE: [i32; 29] = [8, 9, 10, 11, 18, 20, 79, 44, 126, 78, 171, 85, 113, 107, 154, 145, 122, 139, 101, 102, 202, 201, 93, 94, 149, 150, 119, 90, 203];
        (0..4096)
            .map(|id| {
                info(id).is_some_and(|b| b.render_type == 0 && b.is_cube && b.solid_render && b.shape == [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]) && !OWN_RULE.contains(&id)
            })
            .collect()
    })
}

/// MESH-BITMASK: what the section mask (`LevelSlice::buried_rows`) needs of a block id, one byte: bit 0 = `solid_render_table` (leaves, id 18, are decided by `fancy`
/// at the call), bit 1 = the id is a plain cube of the standard layer (render layer 0): `tesselate_in_world` for it is the `buried_plain_cube` arm whenever its
/// six neighbours are solid.
fn class_table() -> &'static [u8] {
    static T: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        let (solid, plain) = (solid_render_table(), plain_cube_table());
        (0..4096).map(|id| solid[id] as u8 | (plain[id] && info(id as i32).is_some_and(|b| b.render_layer == 0)) as u8 * 2).collect()
    })
}

/// MESH-BITMASK: `(solid_render, plain cube of layer 0)` of a block id as the renderer reads it (`is_solid_render_id`, `plain_cube_table`).
#[inline(always)]
pub(crate) fn burial_class(id: i32, fancy: bool) -> (bool, bool) {
    if id == 18 {
        return (!fancy, false);
    }
    let c = class_table().get(id as usize).copied().unwrap_or(0);
    (c & 1 != 0, c & 2 != 0)
}

/// Whether the chunk compile skips the cells a section mask says are buried (tests and the bench flip it; the mesh is the same either way).
static BURIED_MASK_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

#[cfg(test)]
pub fn set_buried_mask(on: bool) {
    BURIED_MASK_ON.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Cells `skip_buried` took, for the tests.
#[cfg(test)]
pub static BURIED_SKIPPED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub(crate) fn buried_mask_on() -> bool {
    BURIED_MASK_ON.load(std::sync::atomic::Ordering::Relaxed)
}

/// The static table entry of a block id (unregistered ids render nothing).
fn info(id: i32) -> Option<&'static BlockRender> {
    crate::backport_blocks::render(id)
}

fn material(id: i32) -> Material {
    block::by_id(id).map_or(Material::Air, |b| b.material)
}

/// The renderer: the original's fields, with the chunk's tesselator.
pub struct BlockRenderer<'a, V: BlockView> {
    pub world: &'a V,
    pub atlas: &'a Atlas,
    pub colors: &'a Colormaps,
    pub fancy: bool,
    /// `options.ambientOcclusion` (0 off, 1 minimum, 2 maximum).
    pub ao_setting: i32,
    pub tess: Tesselator,
    /// Option `slab_shading_fix` (VK-S, PT9-STAIRS, not vanilla): a hanging half block (a top slab, an upside-down stair) is lit by the cell under it as
    /// well, and a stair by the slabs and stairs beside it on its open sides (see [`Self::light_color`]). Off: vanilla's light, byte for byte. Taken from the option when the renderer is made.
    pub slab_fix: bool,
    /// Option `cull_leaves` (LOWEND-1, not vanilla): with fancy leaves a leaf face is not made when this many blocks in front of it are all
    /// leaves (0 = off: vanilla's faces, byte for byte; see `leaf_cull.rs`). Taken from the option when the renderer is made.
    pub cull_leaves: u8,
    /// Option `cull_faces` (CULL-FACES, not vanilla): a face on the wall of its cell that looks into a solid neighbour is not made (see `face_cull.rs`;
    /// off: vanilla's faces, byte for byte). Taken from the option when the renderer is made.
    pub cull_faces: bool,
    /// Option `biome_blend` (GFXFIX-2, not vanilla unless 1): the radius of the square of biome columns whose colours grass, leaves and water
    /// average (1 = vanilla's 3 x 3, byte for byte; 0 = the column's own; see `biome_blend.rs`). Taken from the option when the renderer is made.
    pub biome_blend: u8,
    /// SOD-2: the light colour and ambient-occlusion light of the cells round the section being compiled, each computed once (see [`LightCache`]).
    light_cache: Option<LightCache>,
    /// SOD-3: the biome averages of the columns of the section being compiled, each worked out once (see [`TintCache`]).
    tint_cache: Option<TintCache>,
    /// WG-E2: whether the section (chunk x, section y, chunk z) of the last tinted block has band biome cells in or round it (the key and the answer).
    band_memo: std::cell::Cell<(i32, i32, i32, bool)>,
    /// SOD-4: the corner heights of the fluids and the fluid light of the cells of the section being compiled, each worked out once (see [`FluidCache`]).
    fluid_cache: Option<FluidCache>,
    /// EXT-CTM: the connected textures the atlas holds (`Atlas::ctm`); `Off` for the original's atlas.
    ctm: crate::ctm::CtmLevel,
    /// Option `clear_glass_water` (not vanilla, default on): the faces of water against glass and stained glass are left out.
    clear_glass: bool,
    forced_sprite: Option<&'a Sprite>,
    /// `PistonHeadBlock.forcedSprite`: the face of a piston head that looks forwards (the moving base shows its own top).
    piston_head_forced: Option<&'a Sprite>,
    render_flipped: bool,
    render_face_always: bool,
    /// Set while a moving piston's extended base is drawn: its open face follows the block's bounds (`PistonBaseBlock.getSprite`).
    moving_piston_base: bool,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
    min_z: f64,
    max_z: f64,
    max_ambient_occlusion: bool,
    /// The bounds of each `Block` object (`Block.minX` ...): `updateShape` and the piston's `setShapeForRendering`
    /// write them, `Block.shouldRenderFace` reads them; separate from the renderer's own `minX` ... after `prepare`.
    block_shapes: ShapeMap,
    /// SOD-23: the `grass_side_overlay` sprite, looked up on the first grass block of the compile.
    grass_overlay: std::cell::OnceCell<&'a Sprite>,
    /// `AnvilBlock.currentRenderPart`.
    anvil_part: i32,
    north_face_rotation: i32,
    south_face_rotation: i32,
    west_face_rotation: i32,
    east_face_rotation: i32,
    top_face_rotation: i32,
    bottom_face_rotation: i32,
    ambient_occlusion: bool,
    vertex_brightness: [i32; 4],
    vertex_r: [f32; 4],
    vertex_g: [f32; 4],
    vertex_b: [f32; 4],
    /// Render types drawn from the approximation, reported once.
    pub approximated: std::collections::BTreeSet<i32>,
}

/// Which neighbour the four vertex ambient-occlusion samples come from, per face (see the min-AO tesselator).
#[derive(Clone, Copy)]
struct Sample {
    ao: f32,
    light: i32,
}

/// SOD-2 (docs/research/SODIUM_PLAN.md): the answers of [`BlockRenderer::light_color`] and [`BlockRenderer::ao_light`] for the cells in and round the section
/// being compiled. Not vanilla's data structure; a read gives what the direct computation gives, which depends on the (unchanging) world alone, so the
/// mesh is vanilla's byte for byte. A face's samples and the samples of the blocks beside it reach the same cells again and again (the 3 x 3 corner
/// samples of each face, the six faces, the neighbouring blocks), each answered by block lookups, the neighbour rule and the light reads.
///
/// The cells are the section widened by [`LightCache::MARGIN`] on every side (the samples are one cell away, the cell under a hanging half block with the
/// slab shading fix and the neighbour rule's reads are inside the view's own work); a cell outside is computed as before. The storage is made on the
/// first read, so a section that draws nothing pays nothing.
struct LightCache {
    x0: i32,
    y0: i32,
    z0: i32,
    cells: std::cell::OnceCell<Box<[CacheEntry]>>,
}

/// One cell: the light colour (valid when `flags & LIGHT`) and the ambient-occlusion light (valid when `flags & AO`; `SOLID` = 0.2, else 1.0).
#[derive(Default)]
struct CacheEntry {
    light: std::cell::Cell<i32>,
    flags: std::cell::Cell<u8>,
}

impl LightCache {
    const MARGIN: i32 = 2;
    const N: usize = 16 + 2 * Self::MARGIN as usize;
    const LIGHT: u8 = 1;
    const AO: u8 = 2;
    const SOLID: u8 = 4;

    #[inline(always)]
    fn entry(&self, x: i32, y: i32, z: i32) -> Option<&CacheEntry> {
        let (dx, dy, dz) = (x.wrapping_sub(self.x0) as u32 as usize, y.wrapping_sub(self.y0) as u32 as usize, z.wrapping_sub(self.z0) as u32 as usize);
        if dx < Self::N && dy < Self::N && dz < Self::N {
            let cells = self.cells.get_or_init(scratch::light);
            Some(&cells[(dy * Self::N + dz) * Self::N + dx])
        } else {
            None
        }
    }
}

/// SOD-3 (docs/research/SODIUM_PLAN.md): the biome tint of the columns in and round the section being compiled. 1.6.4 colours grass, leaves and water with the
/// integer average of the 3 x 3 biomes round the block (nine biome reads and nine colormap lookups per block, [`BlockRenderer::color_tint`]); the same
/// column's average is wanted again for every tinted block above it, and each biome's colour for nine neighbouring columns. Not vanilla's data structure; a
/// read gives what the direct computation gives (the biomes of a world do not change during a compile), so the mesh is vanilla's byte for byte.
///
/// Per kind (grass, foliage, water): the colour of each biome column of the 18 x 18 window (the section's columns and one more on every side), and the
/// average of each of the section's 16 x 16 columns. Both are filled on the first read, which reads the same biome columns the direct computation would
/// (a read outside a `MeshInput` copy is flagged the same). The storage is made on the first tinted block, so a section with none pays nothing; a block
/// outside the section is computed as before.
struct TintCache {
    x0: i32,
    z0: i32,
    tables: std::cell::OnceCell<Box<TintTables>>,
    /// GFXFIX-2: the summed-area tables of the biome colours of the window `(16 + 2r)^2` round the section, for a radius other than 1 (made on the first read).
    blend: std::cell::RefCell<Option<Box<BlendTables>>>,
}

/// GFXFIX-2: per kind (grass, foliage, water) the summed-area table of the colours of the biome columns of the window, and whether it is made yet.
#[derive(Default)]
struct BlendTables {
    built: [bool; 3],
    sat: [crate::biome_blend::Sat; 3],
}

struct TintTables {
    /// Colour of the biome of column `(x0 - 1 + i % 18, z0 - 1 + i / 18)`, per kind; `UNSET` before the first read.
    raw: [[std::cell::Cell<i32>; TintCache::RAW]; 3],
    /// The 3 x 3 average round column `(x0 + i % 16, z0 + i / 16)`, per kind.
    avg: [[std::cell::Cell<i32>; 256]; 3],
}

impl TintCache {
    const RAW_N: usize = 18;
    const RAW: usize = Self::RAW_N * Self::RAW_N;
    /// No colour is negative (24 bits), so -1 marks a cell not read yet.
    const UNSET: i32 = -1;
    const GRASS: usize = 0;
    const FOLIAGE: usize = 1;
    const WATER: usize = 2;

    fn tables(&self) -> &TintTables {
        self.tables.get_or_init(scratch::tint)
    }

    fn new(x0: i32, z0: i32) -> Self {
        Self { x0, z0, tables: std::cell::OnceCell::new(), blend: std::cell::RefCell::new(None) }
    }

    /// The index of the column in the section's 16 x 16, if it is one.
    #[inline(always)]
    fn column(&self, x: i32, z: i32) -> Option<usize> {
        let (dx, dz) = (x.wrapping_sub(self.x0) as u32 as usize, z.wrapping_sub(self.z0) as u32 as usize);
        if dx < 16 && dz < 16 { Some(dz * 16 + dx) } else { None }
    }
}

/// SOD-4 (docs/research/SODIUM_PLAN.md): what `tesselateLiquid` reads again and again for the fluid blocks of the section being compiled. Not vanilla's data
/// structure; a read gives what the direct computation gives (a pure function of the unchanging world), so the mesh is vanilla's byte for byte.
///
/// * The height of a fluid corner ([`BlockRenderer::liquid_height`], `getLiquidHeight`): a block asks for its four corners and every corner is asked for by the
///   four blocks that meet there (and by the column above and below it, which ask for the same corner at their own height), each time as four material tests,
///   four metadata reads and the loss table. Kept per (corner, fluid material) for the corners of the section's blocks: 17 x 16 x 17, water and lava apart.
/// * The light a fluid face is lit with (`LiquidBlock.getLightColor`, [`BlockRenderer::liquid_light_color`]): the larger sky and block light of the cell and the
///   one above it, so each cell's raw light is read for itself and as the cell above another one. Kept per cell (with no emission added) for the section widened
///   by one cell on every side: 18^3, on the same footing as [`LightCache`] (which keeps the light *with* the block's emission and the neighbour rule).
///
/// The cells are filled on the first read, and the storage on the first fluid block, so a section with no fluid pays nothing; a corner or cell outside the
/// window is computed as before.
struct FluidCache {
    x0: i32,
    y0: i32,
    z0: i32,
    /// Water (0) and lava (1).
    heights: [std::cell::OnceCell<Box<[HeightEntry]>>; 2],
    light: std::cell::OnceCell<Box<[std::cell::Cell<i32>]>>,
}

#[derive(Default)]
struct HeightEntry {
    height: std::cell::Cell<f32>,
    set: std::cell::Cell<bool>,
}

impl FluidCache {
    const HX: usize = 17;
    const HY: usize = 16;
    /// The light window: the section and one cell on every side.
    const LN: usize = 18;
    /// A raw light is `sky << 20 | block << 4` and never this.
    const UNSET: i32 = i32::MIN;

    fn kind(liquid: Material) -> Option<usize> {
        match liquid {
            Material::Water => Some(0),
            Material::Lava => Some(1),
            _ => None,
        }
    }

    /// The corner's index in the window, if it is in.
    #[inline(always)]
    fn height_index(&self, x: i32, y: i32, z: i32) -> Option<usize> {
        let (dx, dy, dz) = (x.wrapping_sub(self.x0) as u32 as usize, y.wrapping_sub(self.y0) as u32 as usize, z.wrapping_sub(self.z0) as u32 as usize);
        if dx < Self::HX && dy < Self::HY && dz < Self::HX { Some((dy * Self::HX + dz) * Self::HX + dx) } else { None }
    }

    fn heights(&self, kind: usize) -> &[HeightEntry] {
        self.heights[kind].get_or_init(scratch::fluid_heights)
    }

    #[inline(always)]
    fn light_index(&self, x: i32, y: i32, z: i32) -> Option<usize> {
        let (dx, dy, dz) = (
            x.wrapping_sub(self.x0).wrapping_add(1) as u32 as usize,
            y.wrapping_sub(self.y0).wrapping_add(1) as u32 as usize,
            z.wrapping_sub(self.z0).wrapping_add(1) as u32 as usize,
        );
        if dx < Self::LN && dy < Self::LN && dz < Self::LN { Some((dy * Self::LN + dz) * Self::LN + dx) } else { None }
    }

    fn light(&self) -> &[std::cell::Cell<i32>] {
        self.light.get_or_init(scratch::fluid_light)
    }
}

/// SOD-12 (docs/research/SODIUM_PLAN.md): the storage of the three caches above, kept per thread between compiles. A compile used to allocate and fill
/// them anew (a 64 KB array of light entries, 7 KB of tint tables, two 37 KB arrays of fluid corner heights, a 23 KB array of fluid light); each worker
/// thread (and the main thread, for the sections it meshes inline) now keeps the last ones its caches gave back and fills them again. The cells are
/// reset to what a new array holds, so a cache reads the same as before.
mod scratch {
    use super::{BlendTables, CacheEntry, FluidCache, HeightEntry, LightCache, TintCache, TintTables};
    use std::cell::{Cell, RefCell};
    use std::sync::atomic::{AtomicBool, Ordering};

    /// Whether the storage is kept (tests and the bench flip it; `MC_SOD12_SCRATCH=0` for an A/B run).
    pub static ON: AtomicBool = AtomicBool::new(true);

    /// Arrays kept per kind and thread (a compile holds one light array, one tint table, two height arrays and one fluid light array at most).
    const KEEP: usize = 2;

    thread_local! {
        static LIGHT: RefCell<Vec<Box<[CacheEntry]>>> = const { RefCell::new(Vec::new()) };
        static TINT: RefCell<Vec<Box<TintTables>>> = const { RefCell::new(Vec::new()) };
        static BLEND: RefCell<Vec<Box<BlendTables>>> = const { RefCell::new(Vec::new()) };
        static HEIGHTS: RefCell<Vec<Box<[HeightEntry]>>> = const { RefCell::new(Vec::new()) };
        static FLUID_LIGHT: RefCell<Vec<Box<[Cell<i32>]>>> = const { RefCell::new(Vec::new()) };
    }

    fn take<T>(pool: &'static std::thread::LocalKey<RefCell<Vec<T>>>) -> Option<T> {
        if ON.load(Ordering::Relaxed) {
            pool.with(|p| p.borrow_mut().pop())
        } else {
            None
        }
    }

    fn give<T>(pool: &'static std::thread::LocalKey<RefCell<Vec<T>>>, v: T) {
        if ON.load(Ordering::Relaxed) {
            pool.with(|p| {
                let mut p = p.borrow_mut();
                if p.len() < KEEP {
                    p.push(v);
                }
            });
        }
    }

    pub fn light() -> Box<[CacheEntry]> {
        match take(&LIGHT) {
            Some(mut b) => {
                b.iter_mut().for_each(|e| *e = CacheEntry::default());
                b
            }
            None => (0..LightCache::N * LightCache::N * LightCache::N).map(|_| CacheEntry::default()).collect(),
        }
    }

    pub fn tint() -> Box<TintTables> {
        let fresh = || TintTables {
            raw: std::array::from_fn(|_| std::array::from_fn(|_| Cell::new(TintCache::UNSET))),
            avg: std::array::from_fn(|_| std::array::from_fn(|_| Cell::new(TintCache::UNSET))),
        };
        match take(&TINT) {
            Some(mut b) => {
                *b = fresh();
                b
            }
            None => Box::new(fresh()),
        }
    }

    /// GFXFIX-2: summed-area tables not made yet (the storage of the last ones is kept).
    pub fn blend() -> Box<BlendTables> {
        match take(&BLEND) {
            Some(mut b) => {
                b.built = [false; 3];
                b
            }
            None => Box::default(),
        }
    }

    pub fn fluid_heights() -> Box<[HeightEntry]> {
        match take(&HEIGHTS) {
            Some(mut b) => {
                b.iter_mut().for_each(|e| *e = HeightEntry::default());
                b
            }
            None => (0..FluidCache::HX * FluidCache::HY * FluidCache::HX).map(|_| HeightEntry::default()).collect(),
        }
    }

    pub fn fluid_light() -> Box<[Cell<i32>]> {
        match take(&FLUID_LIGHT) {
            Some(mut b) => {
                b.iter_mut().for_each(|e| e.set(FluidCache::UNSET));
                b
            }
            None => (0..FluidCache::LN * FluidCache::LN * FluidCache::LN).map(|_| Cell::new(FluidCache::UNSET)).collect(),
        }
    }

    impl Drop for LightCache {
        fn drop(&mut self) {
            if let Some(b) = self.cells.take() {
                give(&LIGHT, b);
            }
        }
    }

    impl Drop for TintCache {
        fn drop(&mut self) {
            if let Some(b) = self.tables.take() {
                give(&TINT, b);
            }
            if let Some(b) = self.blend.get_mut().take() {
                give(&BLEND, b);
            }
        }
    }

    impl Drop for FluidCache {
        fn drop(&mut self) {
            for h in &mut self.heights {
                if let Some(b) = h.take() {
                    give(&HEIGHTS, b);
                }
            }
            if let Some(b) = self.light.take() {
                give(&FLUID_LIGHT, b);
            }
        }
    }
}

#[cfg(any(test, feature = "perf-layer"))]
pub fn set_scratch(on: bool) {
    scratch::ON.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Whether the cache of light and ambient-occlusion inputs is used by the chunk compile (tests and the bench flip it; the mesh is the same either way).
static LIGHT_CACHE_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

#[cfg(test)]
pub fn set_light_cache(on: bool) {
    LIGHT_CACHE_ON.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Whether the biome tint cache is used by the chunk compile (tests and the bench flip it; the mesh is the same either way).
static TINT_CACHE_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

#[cfg(test)]
pub fn set_tint_cache(on: bool) {
    TINT_CACHE_ON.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Whether the fluid cache is used by the chunk compile (tests and the bench flip it; the mesh is the same either way).
static FLUID_CACHE_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

#[cfg(test)]
pub fn set_fluid_cache(on: bool) {
    FLUID_CACHE_ON.store(on, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(test)]
thread_local! {
    /// The slab shading fix as a test sets it for its own thread, in place of the option (which is global to the test process).
    pub static SLAB_FIX_TEST: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// The horizontal step `(dx, dz)` from a stair to the cell at its back (the side its step quarter is on): metadata 0 east, 1 west, 2 south, 3 north.
fn stair_back(meta: i32) -> (i32, i32) {
    match meta & 3 {
        0 => (1, 0),
        1 => (-1, 0),
        2 => (0, 1),
        _ => (0, -1),
    }
}

fn slab_fix_now() -> bool {
    #[cfg(test)]
    if let Some(v) = SLAB_FIX_TEST.with(|c| c.get()) {
        return v;
    }
    crate::gfx_options::slab_shading_fix()
}

#[cfg(test)]
thread_local! {
    /// The `cull_leaves` depth as a test sets it for its own thread, in place of the option (which is global to the test process).
    pub static CULL_LEAVES_TEST: std::cell::Cell<Option<u8>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
thread_local! {
    /// The `biome_blend` radius as a test sets it for its own thread, in place of the option (which is global to the test process).
    pub static BIOME_BLEND_TEST: std::cell::Cell<Option<u8>> = const { std::cell::Cell::new(None) };
}

fn biome_blend_now() -> u8 {
    #[cfg(test)]
    if let Some(v) = BIOME_BLEND_TEST.with(|c| c.get()) {
        return v;
    }
    crate::biome_blend::radius()
}

#[cfg(test)]
thread_local! {
    /// The `cull_faces` switch as a test sets it for its own thread, in place of the option (which is global to the test process).
    pub static CULL_FACES_TEST: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

fn cull_faces_now() -> bool {
    #[cfg(test)]
    if let Some(v) = CULL_FACES_TEST.with(|c| c.get()) {
        return v;
    }
    crate::face_cull::enabled()
}

fn cull_leaves_now() -> u8 {
    #[cfg(test)]
    if let Some(v) = CULL_LEAVES_TEST.with(|c| c.get()) {
        return v;
    }
    crate::leaf_cull::depth()
}

impl<'a, V: BlockView> BlockRenderer<'a, V> {
    pub fn new(world: &'a V, atlas: &'a Atlas, colors: &'a Colormaps, fancy: bool, ao_setting: i32) -> Self {
        Self {
            world,
            atlas,
            colors,
            fancy,
            ao_setting,
            tess: Tesselator::new(),
            slab_fix: slab_fix_now(),
            cull_leaves: cull_leaves_now(),
            cull_faces: cull_faces_now(),
            biome_blend: biome_blend_now(),
            light_cache: None,
            tint_cache: None,
            band_memo: std::cell::Cell::new((i32::MIN, 0, 0, false)),
            fluid_cache: None,
            ctm: atlas.ctm,
            clear_glass: crate::gfx_options::clear_glass_water(),
            forced_sprite: None,
            piston_head_forced: None,
            render_flipped: false,
            render_face_always: false,
            moving_piston_base: false,
            min_x: 0.0,
            max_x: 1.0,
            min_y: 0.0,
            max_y: 1.0,
            min_z: 0.0,
            max_z: 1.0,
            max_ambient_occlusion: false,
            block_shapes: ShapeMap::default(),
            grass_overlay: std::cell::OnceCell::new(),
            anvil_part: 0,
            north_face_rotation: 0,
            south_face_rotation: 0,
            west_face_rotation: 0,
            east_face_rotation: 0,
            top_face_rotation: 0,
            bottom_face_rotation: 0,
            ambient_occlusion: false,
            vertex_brightness: [0; 4],
            vertex_r: [0.0; 4],
            vertex_g: [0.0; 4],
            vertex_b: [0.0; 4],
            approximated: Default::default(),
        }
    }

    /// `FallingBlockRenderer.render` after the matrix and texture are set: the block at the entity's cell (x, y, z) with its own
    /// metadata, drawn at the origin. An anvil and a dragon egg go through their world tesselators (the tesselator's offset puts the
    /// cell at the origin), every other block through `tesselateFallingBlock`: fixed face shades, the brightness of the cell.
    pub fn render_falling_block(&mut self, id: i32, meta: i32, x: i32, y: i32, z: i32) {
        let Some(b) = info(id) else { return };
        if id == 145 && b.render_type == 35 {
            self.tess.begin();
            self.tess.offset(((-x) as f32 - 0.5f32) as f64, ((-y) as f32 - 0.5f32) as f64, ((-z) as f32 - 0.5f32) as f64);
            self.tesselate_anvil_meta(id, x, y, z, meta);
            self.tess.offset(0.0, 0.0, 0.0);
            self.tess.end();
        } else if b.render_type == 27 {
            self.tess.begin();
            self.tess.offset(((-x) as f32 - 0.5f32) as f64, ((-y) as f32 - 0.5f32) as f64, ((-z) as f32 - 0.5f32) as f64);
            self.tesselate_dragon_egg(id, x, y, z);
            self.tess.offset(0.0, 0.0, 0.0);
            self.tess.end();
        } else {
            // `prepare(block)`: the block object's bounds
            let s = self.block_shape(id);
            self.prepare(s[0], s[1], s[2], s[3], s[4], s[5]);
            self.tesselate_falling_block(id, meta, x, y, z);
        }
    }

    /// `tesselateFallingBlock(block, world, x, y, z, metadata)`.
    fn tesselate_falling_block(&mut self, id: i32, meta: i32, x: i32, y: i32, z: i32) {
        let (var7, var8, var9, var10) = (0.5f32, 1.0f32, 0.8f32, 0.6f32);
        let l = self.light_color(x, y, z);
        self.tess.begin();
        self.tess.brightness(l);
        // (`var13 = 1.0F; if (var13 < var12) var13 = var12` with var12 = 1.0F: no change)
        let k = 1.0f32;
        self.tess.color_f3(var7 * k, var7 * k, var7 * k);
        let s = self.sprite(id, 0, meta);
        self.tesselate_bottom_face(-0.5, -0.5, -0.5, s);
        self.tess.color_f3(var8 * k, var8 * k, var8 * k);
        let s = self.sprite(id, 1, meta);
        self.tesselate_top_face(-0.5, -0.5, -0.5, s);
        self.tess.color_f3(var9 * k, var9 * k, var9 * k);
        let s = self.sprite(id, 2, meta);
        self.tesselate_north_face(-0.5, -0.5, -0.5, s);
        self.tess.color_f3(var9 * k, var9 * k, var9 * k);
        let s = self.sprite(id, 3, meta);
        self.tesselate_south_face(-0.5, -0.5, -0.5, s);
        self.tess.color_f3(var10 * k, var10 * k, var10 * k);
        let s = self.sprite(id, 4, meta);
        self.tesselate_west_face(-0.5, -0.5, -0.5, s);
        self.tess.color_f3(var10 * k, var10 * k, var10 * k);
        let s = self.sprite(id, 5, meta);
        self.tesselate_east_face(-0.5, -0.5, -0.5, s);
        self.tess.end();
    }

    /// `setForcedSprite` / `clearForcedSprite` (the mining crack).
    pub fn set_forced_sprite(&mut self, sprite: Option<&'a Sprite>) {
        self.forced_sprite = sprite;
    }

    /// `Block.PISTON_HEAD.setForcedSprite(sprite)` / `clearForcedSprite()`.
    pub fn set_piston_head_forced_sprite(&mut self, sprite: Option<&'a Sprite>) {
        self.piston_head_forced = sprite;
    }

    /// `BlockRenderer.renderMovingBlock(block, x, y, z)`: every face of the block drawn, whatever lies next to it.
    pub fn render_moving_block(&mut self, id: i32, x: i32, y: i32, z: i32) {
        self.render_face_always = true;
        self.tesselate_in_world(id, x, y, z);
        self.render_face_always = false;
    }

    /// `BlockRenderer.renderExtendedPistonBase(block, x, y, z)`.
    pub fn render_extended_piston_base(&mut self, id: i32, x: i32, y: i32, z: i32) {
        self.render_face_always = true;
        self.moving_piston_base = true;
        self.tesselate_piston_base(id, x, y, z, true);
        self.moving_piston_base = false;
        self.render_face_always = false;
    }

    /// `BlockRenderer.renderPistonHead(block, x, y, z, isShort)`.
    pub fn render_piston_head(&mut self, id: i32, x: i32, y: i32, z: i32, is_short: bool) {
        self.render_face_always = true;
        self.tesselate_piston_head(id, x, y, z, is_short);
        self.render_face_always = false;
    }

    /// `renderMovingBlock`'s flag: every face is drawn (falling blocks, pistons).
    pub fn set_render_face_always(&mut self, always: bool) {
        self.render_face_always = always;
    }

    // ---- block attributes

    /// `Block.isSolidRender()` of the block at a position (leaves: `!culling`, which fancy graphics toggle).
    fn is_solid_render_at(&self, x: i32, y: i32, z: i32) -> bool {
        self.is_solid_render_id(self.world.get_block(x, y, z))
    }

    fn is_solid_render_id(&self, id: i32) -> bool {
        if id == 18 {
            return !self.fancy;
        }
        // (SOD-23: the table of `info(id).is_some_and(|b| b.solid_render)`, one byte a block id)
        solid_render_table().get(id as usize).copied().unwrap_or(false)
    }

    /// `WorldRegion.isSolidBlock`: `material.blocksMovement() && isCube()`.
    fn is_solid_block(&self, x: i32, y: i32, z: i32) -> bool {
        let id = self.world.get_block(x, y, z);
        match info(id) {
            Some(b) => material(id).props().blocks_movement && b.is_cube,
            None => false,
        }
    }

    /// `Block.getLightColor(world, x, y, z)`.
    ///
    /// With `slab_fix` (VK-S) a cell that holds a hanging half block also takes the light of the cell under it, per light type as the
    /// neighbour rule of `WorldRegion.getBrightness` does for the cells above and beside it. Vanilla reads such a cell as the larger light
    /// of the cell above and the four beside it: for a top slab that is rock or other slabs, 0, so every face sampled there (the wall
    /// beside the slab's layer, the slab's own rim) goes black although the half under the slab is open air.
    fn light_color(&self, x: i32, y: i32, z: i32) -> i32 {
        if let Some(e) = self.light_cache.as_ref().and_then(|c| c.entry(x, y, z)) {
            return self.cached_light(e, x, y, z);
        }
        self.light_color_direct(x, y, z)
    }

    /// The entry's light colour, computed on the first read.
    #[inline(always)]
    fn cached_light(&self, e: &CacheEntry, x: i32, y: i32, z: i32) -> i32 {
        let f = e.flags.get();
        if f & LightCache::LIGHT != 0 {
            return e.light.get();
        }
        let v = self.light_color_direct(x, y, z);
        e.light.set(v);
        e.flags.set(f | LightCache::LIGHT);
        v
    }

    /// The entry's ambient-occlusion light, computed on the first read.
    #[inline(always)]
    fn cached_ao(&self, e: &CacheEntry, x: i32, y: i32, z: i32) -> f32 {
        let f = e.flags.get();
        if f & LightCache::AO != 0 {
            return if f & LightCache::SOLID != 0 { 0.2 } else { 1.0 };
        }
        let solid = self.is_solid_block(x, y, z);
        e.flags.set(f | LightCache::AO | if solid { LightCache::SOLID } else { 0 });
        if solid { 0.2 } else { 1.0 }
    }

    /// Turns on the cache of light and ambient-occlusion inputs for a compile of the section whose lowest block is `(ox, oy, oz)`.
    pub fn enable_light_cache(&mut self, ox: i32, oy: i32, oz: i32) {
        if LIGHT_CACHE_ON.load(std::sync::atomic::Ordering::Relaxed) {
            let m = LightCache::MARGIN;
            self.light_cache = Some(LightCache { x0: ox.wrapping_sub(m), y0: oy.wrapping_sub(m), z0: oz.wrapping_sub(m), cells: std::cell::OnceCell::new() });
        }
    }

    /// Turns on the cache of fluid corner heights and fluid light for a compile of the section whose lowest block is `(ox, oy, oz)`.
    pub fn enable_fluid_cache(&mut self, ox: i32, oy: i32, oz: i32) {
        if FLUID_CACHE_ON.load(std::sync::atomic::Ordering::Relaxed) {
            self.fluid_cache = Some(FluidCache { x0: ox, y0: oy, z0: oz, heights: [std::cell::OnceCell::new(), std::cell::OnceCell::new()], light: std::cell::OnceCell::new() });
        }
    }

    /// Turns on the cache of biome averages for a compile of the section whose lowest block is `(ox, _, oz)`.
    pub fn enable_tint_cache(&mut self, ox: i32, oz: i32) {
        if TINT_CACHE_ON.load(std::sync::atomic::Ordering::Relaxed) {
            self.tint_cache = Some(TintCache::new(ox, oz));
        }
    }

    fn light_color_direct(&self, x: i32, y: i32, z: i32) -> i32 {
        if !self.slab_fix {
            return self.world.light_color(x, y, z, block::light(self.world.get_block(x, y, z)));
        }
        let c = self.half_block_light(x, y, z);
        let id = self.world.get_block(x, y, z);
        if Self::is_stair(id) {
            return self.stair_light(c, x, y, z, self.world.get_metadata(x, y, z));
        }
        c
    }

    /// The per-type maximum of two light colours (the sky part is `>> 16 & 0xFF`, the block part `& 0xFF`, as in `world.light_color`).
    #[inline(always)]
    fn merge_light(a: i32, b: i32) -> i32 {
        (a & 0xFF).max(b & 0xFF) | ((a >> 16 & 0xFF).max(b >> 16 & 0xFF)) << 16
    }

    /// The slab shading fix's light of a cell (`slab_fix` on): vanilla's, and under a hanging half block also the cell under it.
    fn half_block_light(&self, x: i32, y: i32, z: i32) -> i32 {
        let c = self.world.light_color(x, y, z, block::light(self.world.get_block(x, y, z)));
        if self.hangs_from_above(x, y, z) {
            let below = self.world.light_color(x, y - 1, z, block::light(self.world.get_block(x, y - 1, z)));
            return Self::merge_light(c, below);
        }
        c
    }

    /// Whether the cell holds a slab or a stair: a block whose stored light is 0 (light opacity 255) although part of the cell is open.
    fn is_half_block(&self, x: i32, y: i32, z: i32) -> bool {
        let id = self.world.get_block(x, y, z);
        id == 44 || id == 126 || Self::is_stair(id)
    }

    /// PT9-STAIRS (`slab_shading_fix` on, a stair cell): the light of the stair's open part also comes through a slab or stair beside it. The open
    /// part of a stair (metadata `meta`: bits 0-1 the side of its step, the back, bit 4 upside down) is the side its half slab leaves free (above;
    /// below when upside down) and its front and both flanks, so those five neighbours are read; the back is solid over the full height and is not.
    /// A neighbour that is itself a half block stores light 0 (vanilla reads it as a wall: a stair ring, a stair beside a slab, a stair stack all
    /// stay black); it passes its own light (`half_block_light`, not this rule again) on. `c` is the cell's light so far; the result is the
    /// larger of it and what the open neighbours pass on.
    fn stair_light(&self, c: i32, x: i32, y: i32, z: i32, meta: i32) -> i32 {
        let (bx, bz) = stair_back(meta);
        let vertical = if meta & 4 != 0 { -1 } else { 1 };
        let mut out = c;
        for (dx, dy, dz) in [(0, vertical, 0), (1, 0, 0), (-1, 0, 0), (0, 0, 1), (0, 0, -1)] {
            if (dx, dz) == (bx, bz) {
                continue;
            }
            let (nx, ny, nz) = (x + dx, y + dy, z + dz);
            if self.is_half_block(nx, ny, nz) {
                out = Self::merge_light(out, self.half_block_light(nx, ny, nz));
            }
        }
        out
    }

    /// Whether the cell holds a half block whose open half is the lower one: a top slab (`SlabBlock` metadata bit 8) or an upside-down
    /// stair (`StairsBlock` metadata bit 4).
    fn hangs_from_above(&self, x: i32, y: i32, z: i32) -> bool {
        let id = self.world.get_block(x, y, z);
        match id {
            44 | 126 => self.world.get_metadata(x, y, z) & 8 != 0,
            _ => Self::is_stair(id) && self.world.get_metadata(x, y, z) & 4 != 0,
        }
    }

    /// `LiquidBlock.getLightColor`: the larger sky and block light of the cell and the one above it.
    fn liquid_light_color(&self, x: i32, y: i32, z: i32) -> i32 {
        let var5 = self.raw_light(x, y, z);
        let var6 = self.raw_light(x, y + 1, z);
        let var7 = var5 & 0xFF;
        let var8 = var6 & 0xFF;
        let var9 = var5 >> 16 & 0xFF;
        let var10 = var6 >> 16 & 0xFF;
        (if var7 > var8 { var7 } else { var8 }) | (if var9 > var10 { var9 } else { var10 }) << 16
    }

    /// `world.getLightColor(x, y, z, 0)`, computed once per cell of the fluid cache's window.
    #[inline(always)]
    fn raw_light(&self, x: i32, y: i32, z: i32) -> i32 {
        if let Some((f, i)) = self.fluid_cache.as_ref().and_then(|f| f.light_index(x, y, z).map(|i| (f, i))) {
            let cell = &f.light()[i];
            let v = cell.get();
            if v != FluidCache::UNSET {
                return v;
            }
            let v = self.world.light_color(x, y, z, 0);
            cell.set(v);
            return v;
        }
        self.world.light_color(x, y, z, 0)
    }

    /// `Block.getAmbientOcclusionLight(world, x, y, z)`.
    fn ao_light(&self, x: i32, y: i32, z: i32) -> f32 {
        if let Some(e) = self.light_cache.as_ref().and_then(|c| c.entry(x, y, z)) {
            return self.cached_ao(e, x, y, z);
        }
        if self.is_solid_block(x, y, z) { 0.2 } else { 1.0 }
    }

    /// `Block.IS_TRANSLUCENT[world.getBlock(x, y, z)]`.
    fn translucent(&self, x: i32, y: i32, z: i32) -> bool {
        block::is_translucent(self.world.get_block(x, y, z))
    }

    fn material_at(&self, x: i32, y: i32, z: i32) -> Material {
        material(self.world.get_block(x, y, z))
    }

    /// `atlas.sprite("grass_side_overlay")`, looked up once per renderer.
    fn grass_overlay(&self) -> &'a Sprite {
        self.grass_overlay.get_or_init(|| self.atlas.sprite("grass_side_overlay"))
    }

    /// `getSprite(block, face, metadata)`, `missingno` where the block has none.
    fn sprite(&self, id: i32, face: i32, meta: i32) -> &'a Sprite {
        if id == 145 {
            // AnvilBlock.getSprite: the damaged tops on the top part's up face
            if self.anvil_part == 3 && face == 1 {
                let n = ["anvil_top_damaged_0", "anvil_top_damaged_1", "anvil_top_damaged_2"];
                return self.atlas.sprite(n[((meta >> 2) % 3) as usize]);
            }
            return self.atlas.sprite("anvil_base");
        }
        if (id == 29 || id == 33) && self.moving_piston_base {
            // PistonBaseBlock.getSprite: the open face shows the inner sprite when the metadata says extended or the block's bounds are
            // not the whole cube (a base drawn extended while it moves)
            let facing = meta & 7;
            let top = crate::block_entity_render::piston_top_sprite_name(id);
            if facing > 5 {
                return self.atlas.sprite(top);
            }
            if face == facing {
                let b = self.block_shape(id);
                let whole = b[0] <= 0.0 && b[1] <= 0.0 && b[2] <= 0.0 && b[3] >= 1.0 && b[4] >= 1.0 && b[5] >= 1.0;
                return self.atlas.sprite(if meta & 8 == 0 && whole { top } else { "piston_inner" });
            }
            // (Directions.OPPOSITE)
            return self.atlas.sprite(if face == [1, 0, 3, 2, 5, 4][facing as usize] { "piston_bottom" } else { "piston_side" });
        }
        if id == 34 && face == (meta & 7) {
            // PistonHeadBlock.getSprite: the forced sprite on the front
            if let Some(f) = self.piston_head_forced {
                return f;
            }
        }
        if id == 18 && !self.fancy {
            // LeavesBlock.getSprite: spriteIndex 1 (the opaque set) when culling is off (fast graphics)
            let n = ["leaves_oak_opaque", "leaves_spruce_opaque", "leaves_birch_opaque", "leaves_jungle_opaque"];
            return self.atlas.sprite(n[(meta & 3) as usize]);
        }
        // `bp_sponge`: the wet sponge (19:1) has a sprite of its own when the backports' file is in the atlas; without it (or with the switch off) it is the sponge
        if id == 19 && meta & 1 == 1 && mc_core::bp_ext::render::is(mc_backports::Feature::Sponge) {
            if let Some(s) = self.atlas.try_sprite(crate::backport::WET_SPONGE_SPRITE) {
                return s;
            }
        }
        // `bp_sponge`: the dry sponge (19:0) is the user's own texture when its file is in the atlas
        if id == 19 && meta & 1 == 0 && crate::backport::dry_sprite_in_atlas() && mc_core::bp_ext::render::is(mc_backports::Feature::Sponge) {
            if let Some(s) = self.atlas.try_sprite(crate::backport::DRY_SPONGE_SPRITE) {
                return s;
            }
        }
        // (SOD-23: the table entry's sprite is looked up once per atlas: `Atlas::table_sprite` gives what `sprite(name)` of `BlockRender::sprite` gives)
        match info(id) {
            Some(b) => self.atlas.table_sprite(b.sprite_index(face, meta)),
            None => self.atlas.missing(),
        }
    }

    /// `getSprite(block, world, x, y, z, face)`: grass and mycelium show their snowed side under snow.
    fn sprite_world(&self, id: i32, x: i32, y: i32, z: i32, face: i32) -> &'a Sprite {
        if (id == 2 || id == 110) && face != 0 && face != 1 {
            let above = self.material_at(x, y + 1, z);
            if above == Material::SnowLayer || above == Material::Snow {
                return self.atlas.sprite(if id == 2 { "grass_side_snowed" } else { "mycelium_side_snowed" });
            }
        }
        let meta = self.world.get_metadata(x, y, z);
        if self.atlas.pack_ctm.is_some() && self.forced_sprite.is_none() {
            // EXT-CTM: the resource pack's connected textures first
            let base = self.sprite(id, face, meta);
            if let Some(s) = self.pack_tile(base, id, x, y, z, face) {
                return s;
            }
        }
        if (id == 20 || (id == 201 && mc_core::bp_ext::render::is(mc_backports::Feature::StainedGlass))) && self.ctm >= crate::ctm::CtmLevel::Glass && self.forced_sprite.is_none() {
            // EXT-CTM: the glass block's face with its border dropped where glass continues
            return self.ctm_glass_face(self.sprite(id, face, meta), id, x, y, z, face);
        }
        self.sprite(id, face, meta)
    }

    /// `Block.shouldRenderFace(world, x, y, z, face)` of the block `id` for its neighbour at (x, y, z).
    fn should_render_face(&self, id: i32, x: i32, y: i32, z: i32, face: i32) -> bool {
        let bs = self.block_shape(id);
        let base = |s: &Self| -> bool {
            if face == 0 && bs[1] > 0.0 {
                true
            } else if face == 1 && bs[4] < 1.0 {
                true
            } else if face == 2 && bs[2] > 0.0 {
                true
            } else if face == 3 && bs[5] < 1.0 {
                true
            } else if face == 4 && bs[0] > 0.0 {
                true
            } else if face == 5 && bs[3] < 1.0 {
                true
            } else {
                !s.is_solid_render_at(x, y, z)
            }
        };
        match id {
            8 | 9 | 10 | 11 => {
                let m = self.material_at(x, y, z);
                if m == material(id) {
                    false
                } else if self.clear_glass && matches!(self.world.get_block(x, y, z), 20 | 201) {
                    // (a glass cube: its own face is drawn, the water's is not, so the glass looks as clear under water as in the air)
                    false
                } else if face == 1 {
                    true
                } else if m == Material::Ice {
                    false
                } else {
                    base(self)
                }
            }
            // TransparentBlock / TranslucentBlock without culling hide against their own kind (leaves cull when fancy)
            20 => {
                if self.world.get_block(x, y, z) == id { false } else { base(self) }
            }
            18 => {
                if !self.fancy && self.world.get_block(x, y, z) == id {
                    false
                } else if self.fancy && self.cull_leaves > 0 && self.leaf_face_buried(x, y, z, face) {
                    // `cull_leaves` (LOWEND-1, not vanilla): the blocks in front of the face are leaves, `cull_leaves` of them
                    false
                } else {
                    base(self)
                }
            }
            // IceBlock: the base rule with the face mirrored
            79 => {
                if self.world.get_block(x, y, z) == id {
                    false
                } else {
                    let face = 1 - face;
                    if face == 0 && bs[1] > 0.0 {
                        true
                    } else if face == 1 && bs[4] < 1.0 {
                        true
                    } else if face == 2 && bs[2] > 0.0 {
                        true
                    } else if face == 3 && bs[5] < 1.0 {
                        true
                    } else if face == 4 && bs[0] > 0.0 {
                        true
                    } else if face == 5 && bs[3] < 1.0 {
                        true
                    } else {
                        !self.is_solid_render_at(x, y, z)
                    }
                }
            }
            44 | 126 => self.slab_should_render_face(id, x, y, z, face, base(self)),
            78 | 171 => face == 1 || base(self),
            85 | 113 | 107 | 154 | 145 | 122 => true,
            139 => {
                if face == 0 { base(self) } else { true }
            }
            101 | 102 => {
                if self.world.get_block(x, y, z) == id { false } else { base(self) }
            }
            // stained glass (`bp_stained_glass`): hides its face against glass of the same colour, shows it against another colour
            // (`BlockStainedGlass.shouldSideBeRendered`: the neighbour's metadata differs -> draw); the stained pane likewise (modern: each colour
            // is its own block, and a pane hides its face only against a pane of the same block)
            201 | 202 => {
                let (sx, sy, sz) = match face {
                    0 => (x, y + 1, z),
                    1 => (x, y - 1, z),
                    2 => (x, y, z + 1),
                    3 => (x, y, z - 1),
                    4 => (x + 1, y, z),
                    _ => (x - 1, y, z),
                };
                if self.world.get_block(x, y, z) == id && self.world.get_metadata(x, y, z) == self.world.get_metadata(sx, sy, sz) { false } else { base(self) }
            }
            93 | 94 | 149 | 150 => face != 0 && face != 1,
            119 => {
                if face != 0 { false } else { base(self) }
            }
            90 => {
                if self.world.get_block(x, y, z) == id {
                    return false;
                }
                let at = |dx: i32, dz: i32| self.world.get_block(x + dx, y, z + dz) == id;
                let var6 = at(-1, 0) && !at(-2, 0);
                let var7 = at(1, 0) && !at(2, 0);
                let var8 = at(0, -1) && !at(0, -2);
                let var9 = at(0, 1) && !at(0, 2);
                let var10 = var6 || var7;
                let var11 = var8 || var9;
                if var10 && face == 4 {
                    true
                } else if var10 && face == 5 {
                    true
                } else if var11 && face == 2 {
                    true
                } else {
                    var11 && face == 3
                }
            }
            _ => base(self),
        }
    }

    /// `cull_leaves` (LOWEND-1): whether the `cull_leaves` blocks from (x, y, z) (the leaf's neighbour) onwards in the direction of `face` are all
    /// leaves (`CullLessLeaves.shouldCullSide`; depth 1 is CullLeaves' "the neighbour is a leaf"). A cell the slice does not hold is read the
    /// ordinary way (the chunk path), and one that is not loaded is air, which ends the run.
    fn leaf_face_buried(&self, x: i32, y: i32, z: i32, face: i32) -> bool {
        let (dx, dy, dz) = match face {
            0 => (0, -1, 0),
            1 => (0, 1, 0),
            2 => (0, 0, -1),
            3 => (0, 0, 1),
            4 => (-1, 0, 0),
            _ => (1, 0, 0),
        };
        (0..i32::from(self.cull_leaves)).all(|i| self.world.get_block(x + dx * i, y + dy * i, z + dz * i) == 18)
    }

    /// `SlabBlock.shouldRenderFace` for a single slab.
    fn slab_should_render_face(&self, id: i32, x: i32, y: i32, z: i32, face: i32, base: bool) -> bool {
        if face != 1 && face != 0 && !base {
            return false;
        }
        // the slab's own position: the neighbour stepped back by the opposite direction
        let (ox, oy, oz) = match face {
            0 => (0, 1, 0),
            1 => (0, -1, 0),
            2 => (0, 0, 1),
            3 => (0, 0, -1),
            4 => (1, 0, 0),
            _ => (-1, 0, 0),
        };
        let (var6, var7, var8) = (x + ox, y + oy, z + oz);
        let var9 = (self.world.get_metadata(var6, var7, var8) & 8) != 0;
        let is_single = |b: i32| b == 44 || b == 126;
        let _ = id;
        if var9 {
            if face == 0 {
                true
            } else if face == 1 && base {
                true
            } else {
                !is_single(self.world.get_block(x, y, z)) || (self.world.get_metadata(x, y, z) & 8) == 0
            }
        } else if face == 1 {
            true
        } else if face == 0 && base {
            true
        } else {
            !is_single(self.world.get_block(x, y, z)) || (self.world.get_metadata(x, y, z) & 8) != 0
        }
    }

    /// The colour a biome gives the kind of tint (0 grass, 1 foliage, 2 water): `Biome.getGrassColor()`, `getFoliageColor()`, and the swamp's water.
    fn biome_tint(&self, kind: usize, b: &'static Biome) -> i32 {
        // WG-F1: a custom surface biome (an id past the vanilla 22) tints with the colours its definition carries, as a band biome does
        if b.id > 22 {
            if let Some(band) = u8::try_from(b.id).ok().and_then(mc_core::client_bands::get) {
                let c = match kind {
                    TintCache::GRASS => band.grass,
                    TintCache::FOLIAGE => band.foliage,
                    _ => band.water,
                };
                return (c & 0xFFFFFF) as i32;
            }
        }
        match kind {
            TintCache::GRASS => self.colors.grass_color(b),
            TintCache::FOLIAGE => self.colors.foliage_color(b),
            _ => {
                if b.id == 6 { 0xE0FFAE } else { 0xFFFFFF }
            }
        }
    }

    /// The 3 x 3 integer average of the biome colours round the column (`Block.getColorTint` for grass, leaves and water).
    fn tint_average(&self, kind: usize, x: i32, z: i32) -> i32 {
        let (mut r, mut g, mut b) = (0i32, 0i32, 0i32);
        let cache = self.tint_cache.as_ref().filter(|c| c.column(x, z).is_some());
        for var8 in -1..=1 {
            for var9 in -1..=1 {
                let c = match cache {
                    // (the 18 x 18 window holds the 3 x 3 round every column of the section)
                    Some(t) => {
                        let (cx, cz) = ((x + var9).wrapping_sub(t.x0).wrapping_add(1) as usize, (z + var8).wrapping_sub(t.z0).wrapping_add(1) as usize);
                        let cell = &t.tables().raw[kind][cz * TintCache::RAW_N + cx];
                        let v = cell.get();
                        if v != TintCache::UNSET {
                            v
                        } else {
                            let v = self.biome_tint(kind, self.world.biome(x + var9, z + var8));
                            cell.set(v);
                            v
                        }
                    }
                    None => self.biome_tint(kind, self.world.biome(x + var9, z + var8)),
                };
                r += (c & 0xFF0000) >> 16;
                g += (c & 0xFF00) >> 8;
                b += c & 0xFF;
            }
        }
        (r / 9 & 0xFF) << 16 | (g / 9 & 0xFF) << 8 | b / 9 & 0xFF
    }

    /// GFXFIX-2: the average over the (2r+1) x (2r+1) biome columns round `(x, z)` for the radius `biome_blend` (not 1). A column of the section takes
    /// the summed-area table of its window (made on the first read: every cell is read once, the colour of a biome worked out once); any other column
    /// the direct sum.
    fn blend_average(&self, kind: usize, x: i32, z: i32) -> i32 {
        let r = i32::from(self.biome_blend);
        if let Some((t, i)) = self.tint_cache.as_ref().and_then(|t| t.column(x, z).map(|i| (t, i))) {
            let mut slot = t.blend.borrow_mut();
            let tables = slot.get_or_insert_with(scratch::blend);
            if !tables.built[kind] {
                let (wx, wz) = (t.x0 - r, t.z0 - r);
                let mut memo = [TintCache::UNSET; 256];
                tables.sat[kind].rebuild(16 + 2 * r as usize, |i, j| {
                    let b = self.world.biome(wx + i as i32, wz + j as i32);
                    match memo.get_mut(b.id as usize) {
                        Some(m) if *m != TintCache::UNSET => *m,
                        Some(m) => {
                            *m = self.biome_tint(kind, b);
                            *m
                        }
                        None => self.biome_tint(kind, b),
                    }
                });
                tables.built[kind] = true;
            }
            return tables.sat[kind].average(i % 16, i / 16, 2 * r as usize + 1);
        }
        crate::biome_blend::average(self.biome_blend, x, z, |cx, cz| self.biome_tint(kind, self.world.biome(cx, cz)))
    }

    /// The biome average of the radius in force: vanilla's 3 x 3 ([`Self::tint_average`], untouched) or [`Self::blend_average`].
    fn tint_value(&self, kind: usize, x: i32, z: i32) -> i32 {
        if self.biome_blend == crate::biome_blend::VANILLA { self.tint_average(kind, x, z) } else { self.blend_average(kind, x, z) }
    }

    /// [`Self::tint_value`], computed once per column of the section when the cache is on.
    fn tint_average_cached(&self, kind: usize, x: i32, z: i32) -> i32 {
        if let Some((t, i)) = self.tint_cache.as_ref().and_then(|t| t.column(x, z).map(|i| (t, i))) {
            let cell = &t.tables().avg[kind][i];
            let v = cell.get();
            if v != TintCache::UNSET {
                return v;
            }
            let v = self.tint_value(kind, x, z);
            cell.set(v);
            return v;
        }
        self.tint_value(kind, x, z)
    }

    /// WG-E2: the tint a band biome gives a block at its own y, or the column biome's where the cell holds none. `kind` as [`Self::biome_tint`].
    fn biome_tint_at(&self, kind: usize, x: i32, y: i32, z: i32) -> i32 {
        if let Some(band) = self.world.band_cell(x, y, z).and_then(mc_core::client_bands::get) {
            let c = match kind {
                TintCache::GRASS => band.grass,
                TintCache::FOLIAGE => band.foliage,
                _ => band.water,
            };
            return (c & 0xFFFFFF) as i32;
        }
        self.biome_tint(kind, self.world.biome(x, z))
    }

    /// WG-E2: whether the block at (x, y, z) is tinted from 3D biome cells: some chunk of the 3 x 3 round its chunk has cells in its section.
    /// Everywhere else (every section of a world without band biomes) the column path runs, untouched.
    fn band_tint_here(&self, x: i32, y: i32, z: i32) -> bool {
        let (cx, sy, cz) = (x >> 4, y >> 4, z >> 4);
        let (mx, my, mz, v) = self.band_memo.get();
        if (mx, my, mz) == (cx, sy, cz) {
            return v;
        }
        let v = self.world.band_cells_near(cx, sy, cz);
        self.band_memo.set((cx, sy, cz, v));
        v
    }

    /// WG-E2: `getColorTint` of a grass, foliage or water block in a section with band biome cells: the average of the (2r+1)^2 columns round it
    /// read at the block's own y (r is the blend radius; the plants that take their own column in vanilla take r = 0 while the radius is 3 x 3).
    fn band_tint(&self, kind: usize, own_column: bool, x: i32, y: i32, z: i32) -> i32 {
        let r = if own_column && self.biome_blend == crate::biome_blend::VANILLA { 0 } else { self.biome_blend };
        crate::biome_blend::average(r, x, z, |cx, cz| self.biome_tint_at(kind, cx, y, cz))
    }

    /// `Block.getColorTint(world, x, y, z)`.
    fn color_tint(&self, id: i32, x: i32, y: i32, z: i32) -> i32 {
        // (WG-E2: the biome-tinted blocks of a section with band biome cells)
        let band = match id {
            2 => Some((TintCache::GRASS, false)),
            18 if matches!(self.world.get_metadata(x, y, z) & 3, 0 | 3) => Some((TintCache::FOLIAGE, false)),
            31 if self.world.get_metadata(x, y, z) != 0 => Some((TintCache::GRASS, true)),
            106 => Some((TintCache::FOLIAGE, true)),
            8 | 9 => Some((TintCache::WATER, false)),
            _ => None,
        };
        if let Some((kind, own_column)) = band {
            if self.band_tint_here(x, y, z) {
                return self.band_tint(kind, own_column, x, y, z);
            }
        }
        match id {
            2 => self.tint_average_cached(TintCache::GRASS, x, z),
            18 => {
                let meta = self.world.get_metadata(x, y, z);
                if (meta & 3) == 1 {
                    6396257
                } else if (meta & 3) == 2 {
                    8431445
                } else {
                    self.tint_average_cached(TintCache::FOLIAGE, x, z)
                }
            }
            31 => {
                if self.world.get_metadata(x, y, z) == 0 {
                    16777215
                } else if self.biome_blend != crate::biome_blend::VANILLA {
                    // (GFXFIX-2: tall grass takes the radius of the grass it stands in)
                    self.tint_average_cached(TintCache::GRASS, x, z)
                } else {
                    self.biome_tint(TintCache::GRASS, self.world.biome(x, z))
                }
            }
            106 => {
                if self.biome_blend != crate::biome_blend::VANILLA {
                    self.tint_average_cached(TintCache::FOLIAGE, x, z)
                } else {
                    self.biome_tint(TintCache::FOLIAGE, self.world.biome(x, z))
                }
            }
            111 => 2129968,
            104 | 105 => {
                let meta = self.world.get_metadata(x, y, z);
                (meta * 32) << 16 | (255 - meta * 8) << 8 | meta * 4
            }
            55 => 8388608,
            8 | 9 => self.tint_average_cached(TintCache::WATER, x, z),
            _ => 16777215,
        }
    }

    /// `block.updateShape(world, x, y, z)` then `prepare(block)`: the block's bounds for this position.
    fn update_shape(&mut self, id: i32, x: i32, y: i32, z: i32) {
        let Some(b) = info(id) else { return };
        let meta = self.world.get_metadata(x, y, z);
        let f = |v: f32| v as f64;
        let shape: [f64; 6] = match id {
            78 => [0.0, 0.0, 0.0, 1.0, f((2 * (1 + (meta & 7))) as f32 / 16.0), 1.0],
            44 | 126 => {
                if meta & 8 != 0 { [0.0, 0.5, 0.0, 1.0, 1.0, 1.0] } else { [0.0, 0.0, 0.0, 1.0, 0.5, 1.0] }
            }
            43 | 125 => [0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            171 => [0.0, 0.0, 0.0, 1.0, f(1.0 / 16.0), 1.0],
            70 | 72 | 147 | 148 => {
                let var3 = 0.0625f32;
                // (`getPower(metadata)`: the stone and wooden plates are pressed at metadata 1 only, the weighted ones above 0)
                if if id < 147 { meta == 1 } else { meta > 0 } {
                    [f(var3), 0.0, f(var3), f(1.0 - var3), f(0.03125), f(1.0 - var3)]
                } else {
                    [f(var3), 0.0, f(var3), f(1.0 - var3), f(0.0625), f(1.0 - var3)]
                }
            }
            77 | 143 => {
                let var2 = meta & 7;
                let var3 = (meta & 8) > 0;
                let (var4, var5, var6) = (0.375f32, 0.625f32, 0.1875f32);
                let var7 = if var3 { 0.0625f32 } else { 0.125f32 };
                match var2 {
                    1 => [0.0, f(var4), f(0.5 - var6), f(var7), f(var5), f(0.5 + var6)],
                    2 => [f(1.0 - var7), f(var4), f(0.5 - var6), 1.0, f(var5), f(0.5 + var6)],
                    3 => [f(0.5 - var6), f(var4), 0.0, f(0.5 + var6), f(var5), f(var7)],
                    4 => [f(0.5 - var6), f(var4), f(1.0 - var7), f(0.5 + var6), f(var5), 1.0],
                    // (`bp_floor_buttons`: flat on the floor or the ceiling)
                    _ => match mc_core::bp_ext::render::floor_buttons_kept().then(|| mc_core::bp_ext::building::button_shape(meta)).flatten() {
                        Some(s) => s.map(|v| v as f64),
                        None => b.shape,
                    },
                }
            }
            96 => {
                let var2 = 0.1875f32;
                let mut s = if meta & 8 != 0 { [0.0, f(1.0 - var2), 0.0, 1.0, 1.0, 1.0] } else { [0.0, 0.0, 0.0, 1.0, f(var2), 1.0] };
                if meta & 4 != 0 {
                    s = match meta & 3 {
                        0 => [0.0, 0.0, f(1.0 - var2), 1.0, 1.0, 1.0],
                        1 => [0.0, 0.0, 0.0, 1.0, 1.0, f(var2)],
                        2 => [f(1.0 - var2), 0.0, 0.0, 1.0, 1.0, 1.0],
                        _ => [0.0, 0.0, 0.0, f(var2), 1.0, 1.0],
                    };
                }
                s
            }
            92 => {
                let var6 = 0.0625f32;
                let var7 = (1 + meta * 2) as f32 / 16.0;
                [f(var7), 0.0, f(var6), f(1.0 - var6), 0.5, f(1.0 - var6)]
            }
            151 | 205 => [0.0, 0.0, 0.0, 1.0, 0.375, 1.0],
            119 => [0.0, 0.0, 0.0, 1.0, f(0.0625), 1.0],
            54 | 146 => {
                let same = |dx: i32, dz: i32| self.world.get_block(x + dx, y, z + dz) == id;
                if same(0, -1) {
                    [f(0.0625), 0.0, 0.0, f(0.9375), f(0.875), f(0.9375)]
                } else if same(0, 1) {
                    [f(0.0625), 0.0, f(0.0625), f(0.9375), f(0.875), 1.0]
                } else if same(-1, 0) {
                    [0.0, 0.0, f(0.0625), f(0.9375), f(0.875), f(0.9375)]
                } else if same(1, 0) {
                    [f(0.0625), 0.0, f(0.0625), 1.0, f(0.875), f(0.9375)]
                } else {
                    [f(0.0625), 0.0, f(0.0625), f(0.9375), f(0.875), f(0.9375)]
                }
            }
            90 => {
                if self.world.get_block(x - 1, y, z) != id && self.world.get_block(x + 1, y, z) != id {
                    [f(0.5 - 0.125), 0.0, 0.0, f(0.5 + 0.125), 1.0, 1.0]
                } else {
                    [0.0, 0.0, f(0.5 - 0.125), 1.0, 1.0, f(0.5 + 0.125)]
                }
            }
            65 => {
                let var3 = 0.125f32;
                match meta {
                    2 => [0.0, 0.0, f(1.0 - var3), 1.0, 1.0, 1.0],
                    3 => [0.0, 0.0, 0.0, 1.0, 1.0, f(var3)],
                    4 => [f(1.0 - var3), 0.0, 0.0, 1.0, 1.0, 1.0],
                    5 => [0.0, 0.0, 0.0, f(var3), 1.0, 1.0],
                    _ => b.shape,
                }
            }
            104 | 105 => {
                let mut s = b.shape;
                s[4] = f((meta * 2 + 2) as f32 / 16.0);
                s
            }
            _ => match self.special_shape(id, x, y, z, meta) {
                Some(s) => s,
                None => match self.block_shapes.get(&id) {
                    // a block whose updateShape has no case for this metadata keeps its previous bounds
                    Some(s) if matches!(id, 29 | 33 | 34 | 131 | 69) => *s,
                    _ => b.shape,
                },
            },
        };
        self.block_shapes.insert(id, shape);
        self.prepare(shape[0], shape[1], shape[2], shape[3], shape[4], shape[5]);
    }

    /// The box of block `id` at (x, y, z) in world coordinates that `WorldRenderer.renderBlockOutline` draws (before it is grown by
    /// 0.002) and `Minecraft.getMouseOver` aims at (D209): the ray trace first (`TorchBlock.rayTrace` sets its facing's bounds; every
    /// other `rayTrace` is `updateShape` then the box), then `updateShape` and `getOutlineShape`. A block with no own `updateShape`
    /// keeps the bounds its object has: the constructor's, or for the end portal frame the 0.8125 high box `addCollisions` /
    /// `resetShape` leave (a player near it does that; the chunk renderer only changes the renderer's own bounds).
    pub fn selection_box(&mut self, id: i32, x: i32, y: i32, z: i32) -> [f64; 6] {
        let meta = self.world.get_metadata(x, y, z);
        let f = |v: f32| v as f64;
        let s: [f64; 6] = if matches!(id, 50 | 75 | 76) {
            // TorchBlock.rayTrace: bounds by facing (floats)
            let mut w = 0.15f32;
            match meta & 7 {
                1 => [0.0, f(0.2), f(0.5 - w), f(w * 2.0), f(0.8), f(0.5 + w)],
                2 => [f(1.0 - w * 2.0), f(0.2), f(0.5 - w), 1.0, f(0.8), f(0.5 + w)],
                3 => [f(0.5 - w), f(0.2), 0.0, f(0.5 + w), f(0.8), f(w * 2.0)],
                4 => [f(0.5 - w), f(0.2), f(1.0 - w * 2.0), f(0.5 + w), f(0.8), 1.0],
                _ => {
                    w = 0.1;
                    [f(0.5 - w), 0.0, f(0.5 - w), f(0.5 + w), f(0.6), f(0.5 + w)]
                }
            }
        } else if id == 120 {
            [0.0, 0.0, 0.0, 1.0, f(0.8125), 1.0]
        } else if let Some(s) = self.selection_only_shape(id, x, y, z, meta) {
            s
        } else {
            self.update_shape(id, x, y, z);
            self.block_shape(id)
        };
        let (fx, fy, fz) = (x as f64, y as f64, z as f64);
        match id {
            // CactusBlock.getOutlineShape: `x + var5` and `x + 1 - var5` are float sums
            81 => {
                let e = 0.0625f32;
                [f(x as f32 + e), fy, f(z as f32 + e), f((x + 1) as f32 - e), fy + 1.0, f((z + 1) as f32 - e)]
            }
            // CakeBlock.getOutlineShape (floats again, the top is `y + 0.5F`)
            92 => {
                let e = 0.0625f32;
                let bites = (1 + meta * 2) as f32 / 16.0f32;
                [f(x as f32 + bites), fy, f(z as f32 + e), f((x + 1) as f32 - e), f(y as f32 + 0.5f32), f((z + 1) as f32 - e)]
            }
            // StairsBlock.getOutlineShape: the base block's (a full cube)
            53 | 67 | 108 | 109 | 114 | 128 | 134 | 135 | 136 | 156 => [fx, fy, fz, fx + 1.0, fy + 1.0, fz + 1.0],
            _ => [fx + s[0], fy + s[1], fz + s[2], fx + s[3], fy + s[4], fz + s[5]],
        }
    }

    /// The `updateShape` of the classes the chunk renderer does not need the bounds of (vines, rails, wall signs, skulls): only the
    /// outline and the aim read them.
    fn selection_only_shape(&self, id: i32, x: i32, y: i32, z: i32, meta: i32) -> Option<[f64; 6]> {
        let f = |v: f32| v as f64;
        Some(match id {
            // VineBlock.updateShape: a thin sheet against each side it grows on, else under a block above
            106 => {
                let (mut v7, mut v8, mut v9, mut v10, mut v11, mut v12) = (1.0f32, 1.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32);
                let mut any = meta > 0;
                if meta & 2 != 0 {
                    v10 = v10.max(0.0625f32);
                    (v7, v8, v11, v9, v12) = (0.0, 0.0, 1.0, 0.0, 1.0);
                    any = true;
                }
                if meta & 8 != 0 {
                    v7 = v7.min(0.9375f32);
                    (v10, v8, v11, v9, v12) = (1.0, 0.0, 1.0, 0.0, 1.0);
                    any = true;
                }
                if meta & 4 != 0 {
                    v12 = v12.max(0.0625f32);
                    (v9, v7, v10, v8, v11) = (0.0, 0.0, 1.0, 0.0, 1.0);
                    any = true;
                }
                if meta & 1 != 0 {
                    v9 = v9.min(0.9375f32);
                    (v12, v7, v10, v8, v11) = (1.0, 0.0, 1.0, 0.0, 1.0);
                    any = true;
                }
                if !any && self.is_solid_block(x, y + 1, z) {
                    v8 = v8.min(0.9375f32);
                    (v11, v7, v10, v9, v12) = (1.0, 0.0, 1.0, 0.0, 1.0);
                }
                [f(v7), f(v8), f(v9), f(v10), f(v11), f(v12)]
            }
            // AbstractRailBlock.updateShape: a slope (2..5) is 5/8 high, the rest 1/8
            66 | 27 | 28 | 157 => {
                if (2..=5).contains(&meta) {
                    [0.0, 0.0, 0.0, 1.0, f(0.625), 1.0]
                } else {
                    [0.0, 0.0, 0.0, 1.0, f(0.125), 1.0]
                }
            }
            // SignBlock.updateShape: a wall sign is a flat board on its wall
            68 => {
                let (a, b, t) = (0.28125f32, 0.78125f32, 0.125f32);
                match meta {
                    2 => [0.0, f(a), f(1.0 - t), 1.0, f(b), 1.0],
                    3 => [0.0, f(a), 0.0, 1.0, f(b), f(t)],
                    4 => [f(1.0 - t), f(a), 0.0, 1.0, f(b), 1.0],
                    5 => [0.0, f(a), 0.0, f(t), f(b), 1.0],
                    _ => [0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                }
            }
            // the VOX bell: its box follows how it hangs (playtest 0.7.16 item 14: a hanging bell's box was the floor bell's, 5 pixels under the model)
            mc_core::bp_ext::vox_blocks::BELL => mc_core::bp_ext::vox_blocks::bell_shape(meta),
            // SkullBlock.updateShape (metadata & 7): the floor skull by default
            144 => match meta & 7 {
                2 => [0.25, 0.25, 0.5, 0.75, 0.75, 1.0],
                3 => [0.25, 0.25, 0.0, 0.75, 0.75, 0.5],
                4 => [0.5, 0.25, 0.25, 1.0, 0.75, 0.75],
                5 => [0.0, 0.25, 0.25, 0.5, 0.75, 0.75],
                _ => [0.25, 0.0, 0.25, 0.75, 0.5, 0.75],
            },
            _ => return None,
        })
    }

    /// `Block.setShape` right after `prepare`: the block object takes the renderer's bounds (the stairs' steps).
    fn sync_block_shape(&mut self, id: i32) {
        self.block_shapes.insert(id, [self.min_x, self.min_y, self.min_z, self.max_x, self.max_y, self.max_z]);
    }

    /// The current bounds of the `Block` object `id`.
    fn block_shape(&self, id: i32) -> [f64; 6] {
        match self.block_shapes.get(&id) {
            Some(s) => *s,
            None => info(id).map_or([0.0, 0.0, 0.0, 1.0, 1.0, 1.0], |b| b.shape),
        }
    }

    /// `prepare(minX, minY, minZ, maxX, maxY, maxZ)`.
    fn prepare(&mut self, min_x: f64, min_y: f64, min_z: f64, max_x: f64, max_y: f64, max_z: f64) {
        self.min_x = min_x;
        self.max_x = max_x;
        self.min_y = min_y;
        self.max_y = max_y;
        self.min_z = min_z;
        self.max_z = max_z;
        self.max_ambient_occlusion = self.ao_setting >= 2
            && (self.min_x > 0.0 || self.max_x < 1.0 || self.min_y > 0.0 || self.max_y < 1.0 || self.min_z > 0.0 || self.max_z < 1.0);
    }

    fn prepare_f(&mut self, min_x: f32, min_y: f64, min_z: f32, max_x: f32, max_y: f64, max_z: f32) {
        self.prepare(min_x as f64, min_y, min_z as f64, max_x as f64, max_y, max_z as f64);
    }

    // ---- dispatch

    /// `tesselateInWorld(block, x, y, z)`: whether anything was drawn.
    pub fn tesselate_in_world(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let Some(b) = info(id) else { return false };
        let var5 = b.render_type;
        if var5 == -1 {
            return false;
        }
        self.update_shape(id, x, y, z);
        match var5 {
            // `bp_observer` (203): its model is turned as a whole per facing (`tesselate_observer`)
            0 if id == 203 => self.tesselate_observer(id, x, y, z),
            // the VOX barrel (207): its staves turn with its axis (`vox_blocks::barrel_face_rotations`)
            0 if id == 207 => self.tesselate_barrel(id, x, y, z),
            // the VOX loom (212) and grindstone (214): their tops turn with their facing, so the threads / the top layer line up with the front face (`vox_blocks::top_rotation`)
            0 if id == mc_core::bp_ext::vox_blocks::LOOM || id == mc_core::bp_ext::vox_blocks::GRINDSTONE => self.tesselate_loom(id, x, y, z),
            // the VOX bell (216): a lip and a body (`vox_blocks::BELL_PARTS`)
            0 if id == mc_core::bp_ext::vox_blocks::BELL => self.tesselate_bell(id, x, y, z),
            0 if self.buried_plain_cube(id, x, y, z) => {
                // SOD-23: every face is culled (`tesselate_block` would test the six, draw none and return false); what it leaves behind is
                // the end state of its two paths: no ambient occlusion pending, and the AO path's `tess.brightness(983055)`
                if self.ao_setting != 0 && block::light(id) == 0 {
                    self.tess.brightness(983055);
                }
                self.ambient_occlusion = false;
                false
            }
            0 => self.tesselate_block(id, x, y, z),
            4 => self.tesselate_liquid(id, x, y, z),
            31 => self.tesselate_axis_block(id, x, y, z),
            1 => self.tesselate_cross_world(id, x, y, z),
            2 => self.tesselate_torch_world(id, x, y, z),
            20 => self.tesselate_vine(id, x, y, z),
            11 => self.tesselate_fence(id, x, y, z),
            39 => self.tesselate_quartz(id, x, y, z),
            13 => self.tesselate_cactus_world(id, x, y, z),
            9 => self.tesselate_rail(id, x, y, z),
            19 => self.tesselate_stem_world(id, x, y, z),
            23 => self.tesselate_lily_pad(id, x, y, z),
            6 => self.tesselate_plant_world(id, x, y, z),
            8 => self.tesselate_ladder(id, x, y, z),
            10 => self.tesselate_stairs(id, x, y, z),
            3 => self.tesselate_fire(id, x, y, z),
            5 => self.tesselate_redstone_wire(id, x, y, z),
            7 => self.tesselate_door(id, x, y, z),
            12 => self.tesselate_lever(id, x, y, z),
            15 => self.tesselate_repeater(id, x, y, z),
            16 => self.tesselate_piston_base(id, x, y, z, false),
            17 => self.tesselate_piston_head(id, x, y, z, true),
            18 => self.tesselate_pane(id, x, y, z),
            21 => self.tesselate_fence_gate(id, x, y, z),
            27 => self.tesselate_dragon_egg(id, x, y, z),
            28 => self.tesselate_cocoa(id, x, y, z),
            29 => self.tesselate_tripwire_hook(id, x, y, z),
            30 => self.tesselate_tripwire(id, x, y, z),
            32 => self.tesselate_wall(id, x, y, z),
            34 => self.tesselate_beacon(id, x, y, z),
            36 => self.tesselate_diode(id, x, y, z),
            37 => self.tesselate_comparator(id, x, y, z),
            38 => self.tesselate_hopper(id, x, y, z),
            14 => self.tesselate_bed(id, x, y, z),
            24 => self.tesselate_cauldron(id, x, y, z),
            25 => self.tesselate_brewing_stand(id, x, y, z),
            26 => self.tesselate_end_portal_frame(id, x, y, z),
            33 => self.tesselate_flower_pot(id, x, y, z),
            35 => self.tesselate_anvil(id, x, y, z),
            // every other render type (22, the chest-like block entities included) draws nothing here
            _ => false,
        }
    }

    /// MESH-BITMASK: what `tesselate_in_world` does for a plain cube of layer 0 whose six neighbours are solid (the section mask said so), without the table
    /// rows, the `updateShape` and the six reads: the renderer and the tessellator end as in the `buried_plain_cube` arm (a plain cube's `updateShape` is the
    /// full box, see `buried_tests`).
    pub(crate) fn skip_buried(&mut self, id: i32) {
        #[cfg(test)]
        BURIED_SKIPPED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.prepare(0.0, 0.0, 0.0, 1.0, 1.0, 1.0);
        if self.ao_setting != 0 && block::light(id) == 0 {
            self.tess.brightness(983055);
        }
        self.ambient_occlusion = false;
    }

    /// SOD-23: whether the block `id` at (x, y, z), whose shape was just prepared, is a full opaque cube (a block whose faces `should_render_face` decides by
    /// the neighbour alone) with a full opaque cube on all six sides: no face of it is drawn. `tesselate_with_ambient_occlusion` and `tesselate_without_
    /// ambient_occlusion` then draw nothing, return false and change no state but the two things the caller restores. Not in force while the faces are forced.
    fn buried_plain_cube(&self, id: i32, x: i32, y: i32, z: i32) -> bool {
        plain_cube_table().get(id as usize).copied().unwrap_or(false)
            && !self.render_face_always
            && self.forced_sprite.is_none()
            && (self.min_x, self.min_y, self.min_z, self.max_x, self.max_y, self.max_z) == (0.0, 0.0, 0.0, 1.0, 1.0, 1.0)
            && self.is_solid_render_at(x, y - 1, z)
            && self.is_solid_render_at(x, y + 1, z)
            && self.is_solid_render_at(x, y, z - 1)
            && self.is_solid_render_at(x, y, z + 1)
            && self.is_solid_render_at(x - 1, y, z)
            && self.is_solid_render_at(x + 1, y, z)
    }

    /// CULL-FACES (`face_cull.rs`): whether the face `face` of the box being drawn for the block `id` is made for nothing: it lies on the wall of its cell,
    /// so it looks into the neighbour at (nx, ny, nz), and that neighbour is an opaque cube. Back faces are culled, so the quad could only be seen from inside
    /// the neighbour. False when the option is off, while every face is forced (falling blocks, pistons) or a sprite is, for a full cube (vanilla's own test
    /// decided it), for a cell on a section's wall and for fences, gates and doors.
    fn face_hidden(&self, id: i32, face: i32, nx: i32, ny: i32, nz: i32) -> bool {
        if !self.cull_faces || self.render_face_always || self.forced_sprite.is_some() {
            return false;
        }
        let b = [self.min_x, self.min_y, self.min_z, self.max_x, self.max_y, self.max_z];
        if b == [0.0, 0.0, 0.0, 1.0, 1.0, 1.0] {
            return false;
        }
        let flush = match face {
            0 => b[1] == 0.0,
            1 => b[4] == 1.0,
            2 => b[2] == 0.0,
            3 => b[5] == 1.0,
            4 => b[0] == 0.0,
            _ => b[3] == 1.0,
        };
        if !flush {
            return false;
        }
        // (the cell of the block: the neighbour stepped back. A cell that touches a section's wall keeps its faces: the sections' quads are joined by float
        // translates that differ, so a hairline can open between them and show what the quad behind it plugs)
        let (dx, dy, dz) = match face {
            0 => (0, -1, 0),
            1 => (0, 1, 0),
            2 => (0, 0, -1),
            3 => (0, 0, 1),
            4 => (-1, 0, 0),
            _ => (1, 0, 0),
        };
        let edge = |c: i32| matches!(c & 15, 0 | 15);
        if edge(nx - dx) || edge(ny - dy) || edge(nz - dz) {
            return false;
        }
        // (fences, fence gates and doors keep their faces: in the picture gate a few random cameras in a village saw a hairline through them)
        if info(id).is_some_and(|r| matches!(r.render_type, 7 | 11 | 21)) {
            return false;
        }
        self.is_solid_render_id(self.world.get_block(nx, ny, nz))
    }

    /// `tesselateBlock(block, x, y, z)`.
    fn tesselate_block(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let var5 = self.color_tint(id, x, y, z);
        let var6 = (var5 >> 16 & 0xFF) as f32 / 255.0;
        let var7 = (var5 >> 8 & 0xFF) as f32 / 255.0;
        let var8 = (var5 & 0xFF) as f32 / 255.0;
        if self.ao_setting == 0 || block::light(id) != 0 {
            self.tesselate_without_ambient_occlusion(id, x, y, z, var6, var7, var8)
        } else {
            let partial = self.max_ambient_occlusion;
            self.tesselate_with_ambient_occlusion(id, x, y, z, var6, var7, var8, partial)
        }
    }

    fn tesselate_axis_block(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let var5 = self.world.get_metadata(x, y, z);
        let var6 = var5 & 12;
        if var6 == 4 {
            self.north_face_rotation = 1;
            self.south_face_rotation = 1;
            self.top_face_rotation = 1;
            self.bottom_face_rotation = 1;
        } else if var6 == 8 {
            self.west_face_rotation = 1;
            self.east_face_rotation = 1;
        }
        let var7 = self.tesselate_block(id, x, y, z);
        self.clear_rotations();
        var7
    }

    fn tesselate_quartz(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let var5 = self.world.get_metadata(x, y, z);
        if var5 == 3 {
            self.north_face_rotation = 1;
            self.south_face_rotation = 1;
            self.top_face_rotation = 1;
            self.bottom_face_rotation = 1;
        } else if var5 == 4 {
            self.west_face_rotation = 1;
            self.east_face_rotation = 1;
        }
        let var6 = self.tesselate_block(id, x, y, z);
        self.clear_rotations();
        var6
    }

    /// The observer (`bp_observer`): a cube whose faces take `backport_blocks::observer_face_rotations` of its facing (the whole model's turn).
    fn tesselate_observer(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let facing = self.world.get_metadata(x, y, z) & 7;
        let r = crate::backport_blocks::observer_face_rotations(facing);
        self.bottom_face_rotation = r[0];
        self.top_face_rotation = r[1];
        self.north_face_rotation = r[2];
        self.south_face_rotation = r[3];
        // as in vanilla 1.6.4, `tesselate_west_face` reads `east_face_rotation` and `tesselate_east_face` reads `west_face_rotation`
        self.east_face_rotation = r[4];
        self.west_face_rotation = r[5];
        let drew = self.tesselate_block(id, x, y, z);
        self.clear_rotations();
        drew
    }

    /// The VOX barrel: a cube whose staves run along its axis (`vox_blocks::barrel_face_rotations` of its facing).
    fn tesselate_barrel(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let r = crate::vox_blocks::barrel_face_rotations(self.world.get_metadata(x, y, z));
        self.bottom_face_rotation = r[0];
        self.top_face_rotation = r[1];
        self.north_face_rotation = r[2];
        self.south_face_rotation = r[3];
        // (as for the observer: `tesselate_west_face` reads `east_face_rotation`)
        self.east_face_rotation = r[4];
        self.west_face_rotation = r[5];
        let drew = self.tesselate_block(id, x, y, z);
        self.clear_rotations();
        drew
    }

    /// The VOX loom: a cube whose top turns with its facing (`vox_blocks::top_rotation`).
    fn tesselate_loom(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        self.top_face_rotation = crate::vox_blocks::top_rotation(id, self.world.get_metadata(x, y, z));
        let drew = self.tesselate_block(id, x, y, z);
        self.clear_rotations();
        drew
    }

    fn clear_rotations(&mut self) {
        self.west_face_rotation = 0;
        self.north_face_rotation = 0;
        self.south_face_rotation = 0;
        self.east_face_rotation = 0;
        self.top_face_rotation = 0;
        self.bottom_face_rotation = 0;
    }

    // ---- the standard block

    /// `tesselateWithoutAmbientOcclusion`.
    fn tesselate_without_ambient_occlusion(&mut self, id: i32, x: i32, y: i32, z: i32, r: f32, g: f32, b: f32) -> bool {
        self.ambient_occlusion = false;
        let mut var9 = false;
        let (var10, var11, var12, var13) = (0.5f32, 1.0f32, 0.8f32, 0.6f32);
        let (var14, var15, var16) = (var11 * r, var11 * g, var11 * b);
        let (mut var17, mut var18, mut var19) = (var10, var12, var13);
        let (mut var20, mut var21, mut var22) = (var10, var12, var13);
        let (mut var23, mut var24, mut var25) = (var10, var12, var13);
        if id != 2 {
            var17 *= r;
            var18 *= r;
            var19 *= r;
            var20 *= g;
            var21 *= g;
            var22 *= g;
            var23 *= b;
            var24 *= b;
            var25 *= b;
        }
        let var26 = self.light_color(x, y, z);
        let (xd, yd, zd) = (x as f64, y as f64, z as f64);
        if self.render_face_always || (self.should_render_face(id, x, y - 1, z, 0) && !self.face_hidden(id, 0, x, y - 1, z)) {
            let l = if self.min_y > 0.0 { var26 } else { self.light_color(x, y - 1, z) };
            self.tess.brightness(l);
            self.tess.color_f3(var17, var20, var23);
            let s = self.sprite_world(id, x, y, z, 0);
            self.tesselate_bottom_face(xd, yd, zd, s);
            var9 = true;
        }
        if self.render_face_always || (self.should_render_face(id, x, y + 1, z, 1) && !self.face_hidden(id, 1, x, y + 1, z)) {
            let l = if self.max_y < 1.0 { var26 } else { self.light_color(x, y + 1, z) };
            self.tess.brightness(l);
            self.tess.color_f3(var14, var15, var16);
            let s = self.sprite_world(id, x, y, z, 1);
            self.tesselate_top_face(xd, yd, zd, s);
            var9 = true;
        }
        if self.render_face_always || (self.should_render_face(id, x, y, z - 1, 2) && !self.face_hidden(id, 2, x, y, z - 1)) {
            let l = if self.min_z > 0.0 { var26 } else { self.light_color(x, y, z - 1) };
            self.tess.brightness(l);
            self.tess.color_f3(var18, var21, var24);
            let var28 = self.sprite_world(id, x, y, z, 2);
            self.tesselate_north_face(xd, yd, zd, var28);
            if self.fancy && var28.name == "grass_side" && self.forced_sprite.is_none() {
                self.tess.color_f3(var18 * r, var21 * g, var24 * b);
                let o = self.grass_overlay();
                self.tesselate_north_face(xd, yd, zd, o);
            }
            var9 = true;
        }
        if self.render_face_always || (self.should_render_face(id, x, y, z + 1, 3) && !self.face_hidden(id, 3, x, y, z + 1)) {
            let l = if self.max_z < 1.0 { var26 } else { self.light_color(x, y, z + 1) };
            self.tess.brightness(l);
            self.tess.color_f3(var18, var21, var24);
            let var29 = self.sprite_world(id, x, y, z, 3);
            self.tesselate_south_face(xd, yd, zd, var29);
            if self.fancy && var29.name == "grass_side" && self.forced_sprite.is_none() {
                self.tess.color_f3(var18 * r, var21 * g, var24 * b);
                let o = self.grass_overlay();
                self.tesselate_south_face(xd, yd, zd, o);
            }
            var9 = true;
        }
        if self.render_face_always || (self.should_render_face(id, x - 1, y, z, 4) && !self.face_hidden(id, 4, x - 1, y, z)) {
            let l = if self.min_x > 0.0 { var26 } else { self.light_color(x - 1, y, z) };
            self.tess.brightness(l);
            self.tess.color_f3(var19, var22, var25);
            let var30 = self.sprite_world(id, x, y, z, 4);
            self.tesselate_west_face(xd, yd, zd, var30);
            if self.fancy && var30.name == "grass_side" && self.forced_sprite.is_none() {
                self.tess.color_f3(var19 * r, var22 * g, var25 * b);
                let o = self.grass_overlay();
                self.tesselate_west_face(xd, yd, zd, o);
            }
            var9 = true;
        }
        if self.render_face_always || (self.should_render_face(id, x + 1, y, z, 5) && !self.face_hidden(id, 5, x + 1, y, z)) {
            let l = if self.max_x < 1.0 { var26 } else { self.light_color(x + 1, y, z) };
            self.tess.brightness(l);
            self.tess.color_f3(var19, var22, var25);
            let var31 = self.sprite_world(id, x, y, z, 5);
            self.tesselate_east_face(xd, yd, zd, var31);
            if self.fancy && var31.name == "grass_side" && self.forced_sprite.is_none() {
                self.tess.color_f3(var19 * r, var22 * g, var25 * b);
                let o = self.grass_overlay();
                self.tesselate_east_face(xd, yd, zd, o);
            }
            var9 = true;
        }
        var9
    }

    /// `interpolateLightColor`.
    fn interpolate_light_color(&self, mut c1: i32, mut c2: i32, mut c3: i32, center: i32) -> i32 {
        if c1 == 0 {
            c1 = center;
        }
        if c2 == 0 {
            c2 = center;
        }
        if c3 == 0 {
            c3 = center;
        }
        (c1 + c2 + c3 + center) >> 2 & 16711935
    }

    /// `getVertexBrightness`.
    fn get_vertex_brightness(&self, c1: i32, c2: i32, c3: i32, c4: i32, s1: f64, s2: f64, s3: f64, s4: f64) -> i32 {
        let var13 = ((c1 >> 16 & 0xFF) as f64 * s1 + (c2 >> 16 & 0xFF) as f64 * s2 + (c3 >> 16 & 0xFF) as f64 * s3 + (c4 >> 16 & 0xFF) as f64 * s4) as i32 & 0xFF;
        let var14 = ((c1 & 0xFF) as f64 * s1 + (c2 & 0xFF) as f64 * s2 + (c3 & 0xFF) as f64 * s3 + (c4 & 0xFF) as f64 * s4) as i32 & 0xFF;
        var13 << 16 | var14
    }

    /// The light colour and ambient-occlusion light of a cell, as the AO tesselators sample them.
    fn sample(&self, x: i32, y: i32, z: i32) -> Sample {
        if let Some(e) = self.light_cache.as_ref().and_then(|c| c.entry(x, y, z)) {
            // (one lookup for both: the light colour is read first, as below)
            return Sample { light: self.cached_light(e, x, y, z), ao: self.cached_ao(e, x, y, z) };
        }
        Sample { light: self.light_color(x, y, z), ao: self.ao_light(x, y, z) }
    }

    /// Sets the four vertex colours to `base * tint` (or `base` for grass sides and bottom) times the AO values.
    fn set_vertex_colors(&mut self, tinted: bool, base: f32, r: f32, g: f32, b: f32, ao: [f32; 4]) {
        let (cr, cg, cb) = if tinted { (r * base, g * base, b * base) } else { (base, base, base) };
        for i in 0..4 {
            self.vertex_r[i] = cr * ao[i];
            self.vertex_g[i] = cg * ao[i];
            self.vertex_b[i] = cb * ao[i];
        }
    }

    fn multiply_vertex_colors(&mut self, r: f32, g: f32, b: f32) {
        for i in 0..4 {
            self.vertex_r[i] *= r;
            self.vertex_g[i] *= g;
            self.vertex_b[i] *= b;
        }
    }

    /// `tesselateWithMinAmbientOcclusion` (`partial` false) and `tesselateWithMaxAmbientOcclusion` (`partial`
    /// true: the side faces interpolate the corner values over the block's bounds).
    fn tesselate_with_ambient_occlusion(&mut self, id: i32, x: i32, y: i32, z: i32, r: f32, g: f32, b: f32, partial: bool) -> bool {
        self.ambient_occlusion = true;
        let mut var8 = false;
        let mut var13 = true;
        let var14 = self.light_color(x, y, z);
        self.tess.brightness(983055);
        if self.sprite(id, 1, 0).name == "grass_top" {
            var13 = false;
        } else if self.forced_sprite.is_some() {
            var13 = false;
        }
        let (xd, yd, zd) = (x as f64, y as f64, z as f64);

        // bottom
        if self.render_face_always || (self.should_render_face(id, x, y - 1, z, 0) && !self.face_hidden(id, 0, x, y - 1, z)) {
            let yy = if self.min_y <= 0.0 { y - 1 } else { y };
            let west = self.sample(x - 1, yy, z);
            let north = self.sample(x, yy, z - 1);
            let south = self.sample(x, yy, z + 1);
            let east = self.sample(x + 1, yy, z);
            let var16 = self.translucent(x + 1, yy - 1, z);
            let var17 = self.translucent(x - 1, yy - 1, z);
            let var18 = self.translucent(x, yy - 1, z + 1);
            let var19 = self.translucent(x, yy - 1, z - 1);
            let nw = if !var19 && !var17 { west } else { self.sample(x - 1, yy, z - 1) };
            let sw = if !var18 && !var17 { west } else { self.sample(x - 1, yy, z + 1) };
            let ne = if !var19 && !var16 { east } else { self.sample(x + 1, yy, z - 1) };
            let se = if !var18 && !var16 { east } else { self.sample(x + 1, yy, z + 1) };
            let mut var20 = var14;
            if self.min_y <= 0.0 || !self.is_solid_render_at(x, y - 1, z) {
                var20 = self.light_color(x, y - 1, z);
            }
            let var21 = self.ao_light(x, y - 1, z);
            let var9 = (sw.ao + west.ao + south.ao + var21) / 4.0;
            let var12 = (south.ao + var21 + se.ao + east.ao) / 4.0;
            let var11 = (var21 + north.ao + east.ao + ne.ao) / 4.0;
            let var10 = (west.ao + nw.ao + var21 + north.ao) / 4.0;
            self.vertex_brightness[0] = self.interpolate_light_color(sw.light, west.light, south.light, var20);
            self.vertex_brightness[3] = self.interpolate_light_color(south.light, se.light, east.light, var20);
            self.vertex_brightness[2] = self.interpolate_light_color(north.light, east.light, ne.light, var20);
            self.vertex_brightness[1] = self.interpolate_light_color(west.light, nw.light, north.light, var20);
            self.set_vertex_colors(var13, 0.5, r, g, b, [var9, var10, var11, var12]);
            let s = self.sprite_world(id, x, y, z, 0);
            self.tesselate_bottom_face(xd, yd, zd, s);
            var8 = true;
        }

        // top
        if self.render_face_always || (self.should_render_face(id, x, y + 1, z, 1) && !self.face_hidden(id, 1, x, y + 1, z)) {
            let yy = if self.max_y >= 1.0 { y + 1 } else { y };
            let west = self.sample(x - 1, yy, z);
            let east = self.sample(x + 1, yy, z);
            let north = self.sample(x, yy, z - 1);
            let south = self.sample(x, yy, z + 1);
            let var47 = self.translucent(x + 1, yy + 1, z);
            let var52 = self.translucent(x - 1, yy + 1, z);
            let var57 = self.translucent(x, yy + 1, z + 1);
            let var62 = self.translucent(x, yy + 1, z - 1);
            let nw = if !var62 && !var52 { west } else { self.sample(x - 1, yy, z - 1) };
            let ne = if !var62 && !var47 { east } else { self.sample(x + 1, yy, z - 1) };
            let sw = if !var57 && !var52 { west } else { self.sample(x - 1, yy, z + 1) };
            let se = if !var57 && !var47 { east } else { self.sample(x + 1, yy, z + 1) };
            let mut var67 = var14;
            if self.max_y >= 1.0 || !self.is_solid_render_at(x, y + 1, z) {
                var67 = self.light_color(x, y + 1, z);
            }
            let var72 = self.ao_light(x, y + 1, z);
            let var12 = (sw.ao + west.ao + south.ao + var72) / 4.0;
            let var9 = (south.ao + var72 + se.ao + east.ao) / 4.0;
            let var10 = (var72 + north.ao + east.ao + ne.ao) / 4.0;
            let var11 = (west.ao + nw.ao + var72 + north.ao) / 4.0;
            self.vertex_brightness[3] = self.interpolate_light_color(sw.light, west.light, south.light, var67);
            self.vertex_brightness[0] = self.interpolate_light_color(south.light, se.light, east.light, var67);
            self.vertex_brightness[1] = self.interpolate_light_color(north.light, east.light, ne.light, var67);
            self.vertex_brightness[2] = self.interpolate_light_color(west.light, nw.light, north.light, var67);
            self.set_vertex_colors(true, 1.0, r, g, b, [var9, var10, var11, var12]);
            let s = self.sprite_world(id, x, y, z, 1);
            self.tesselate_top_face(xd, yd, zd, s);
            var8 = true;
        }

        // north
        if self.render_face_always || (self.should_render_face(id, x, y, z - 1, 2) && !self.face_hidden(id, 2, x, y, z - 1)) {
            let zz = if self.min_z <= 0.0 { z - 1 } else { z };
            let west = self.sample(x - 1, y, zz);
            let bottom = self.sample(x, y - 1, zz);
            let top = self.sample(x, y + 1, zz);
            let east = self.sample(x + 1, y, zz);
            let var48 = self.translucent(x + 1, y, zz - 1);
            let var53 = self.translucent(x - 1, y, zz - 1);
            let var58 = self.translucent(x, y + 1, zz - 1);
            let var63 = self.translucent(x, y - 1, zz - 1);
            let bw = if !var53 && !var63 { west } else { self.sample(x - 1, y - 1, zz) };
            let tw = if !var53 && !var58 { west } else { self.sample(x - 1, y + 1, zz) };
            let be = if !var48 && !var63 { east } else { self.sample(x + 1, y - 1, zz) };
            let te = if !var48 && !var58 { east } else { self.sample(x + 1, y + 1, zz) };
            let mut var68 = var14;
            if self.min_z <= 0.0 || !self.is_solid_render_at(x, y, z - 1) {
                var68 = self.light_color(x, y, z - 1);
            }
            let var73 = self.ao_light(x, y, z - 1);
            let c0 = (west.ao + tw.ao + var73 + top.ao) / 4.0;
            let c1 = (var73 + top.ao + east.ao + te.ao) / 4.0;
            let c2 = (bottom.ao + var73 + be.ao + east.ao) / 4.0;
            let c3 = (bw.ao + west.ao + bottom.ao + var73) / 4.0;
            let l0 = self.interpolate_light_color(west.light, tw.light, top.light, var68);
            let l1 = self.interpolate_light_color(top.light, east.light, te.light, var68);
            let l2 = self.interpolate_light_color(bottom.light, be.light, east.light, var68);
            let l3 = self.interpolate_light_color(bw.light, west.light, bottom.light, var68);
            let ao;
            if partial {
                let (min_x, max_x, min_y, max_y) = (self.min_x, self.max_x, self.min_y, self.max_y);
                ao = [
                    (c0 as f64 * max_y * (1.0 - min_x) + c1 as f64 * min_y * min_x + c2 as f64 * (1.0 - max_y) * min_x + c3 as f64 * (1.0 - max_y) * (1.0 - min_x)) as f32,
                    (c0 as f64 * max_y * (1.0 - max_x) + c1 as f64 * max_y * max_x + c2 as f64 * (1.0 - max_y) * max_x + c3 as f64 * (1.0 - max_y) * (1.0 - max_x)) as f32,
                    (c0 as f64 * min_y * (1.0 - max_x) + c1 as f64 * min_y * max_x + c2 as f64 * (1.0 - min_y) * max_x + c3 as f64 * (1.0 - min_y) * (1.0 - max_x)) as f32,
                    (c0 as f64 * min_y * (1.0 - min_x) + c1 as f64 * min_y * min_x + c2 as f64 * (1.0 - min_y) * min_x + c3 as f64 * (1.0 - min_y) * (1.0 - min_x)) as f32,
                ];
                self.vertex_brightness[0] = self.get_vertex_brightness(l0, l1, l2, l3, max_y * (1.0 - min_x), max_y * min_x, (1.0 - max_y) * min_x, (1.0 - max_y) * (1.0 - min_x));
                self.vertex_brightness[1] = self.get_vertex_brightness(l0, l1, l2, l3, max_y * (1.0 - max_x), max_y * max_x, (1.0 - max_y) * max_x, (1.0 - max_y) * (1.0 - max_x));
                self.vertex_brightness[2] = self.get_vertex_brightness(l0, l1, l2, l3, min_y * (1.0 - max_x), min_y * max_x, (1.0 - min_y) * max_x, (1.0 - min_y) * (1.0 - max_x));
                self.vertex_brightness[3] = self.get_vertex_brightness(l0, l1, l2, l3, min_y * (1.0 - min_x), min_y * min_x, (1.0 - min_y) * min_x, (1.0 - min_y) * (1.0 - min_x));
            } else {
                ao = [c0, c1, c2, c3];
                self.vertex_brightness = [l0, l1, l2, l3];
            }
            self.set_vertex_colors(var13, 0.8, r, g, b, ao);
            let var22 = self.sprite_world(id, x, y, z, 2);
            self.tesselate_north_face(xd, yd, zd, var22);
            if self.fancy && var22.name == "grass_side" && self.forced_sprite.is_none() {
                self.multiply_vertex_colors(r, g, b);
                let o = self.grass_overlay();
                self.tesselate_north_face(xd, yd, zd, o);
            }
            var8 = true;
        }

        // south
        if self.render_face_always || (self.should_render_face(id, x, y, z + 1, 3) && !self.face_hidden(id, 3, x, y, z + 1)) {
            let zz = if self.max_z >= 1.0 { z + 1 } else { z };
            let west = self.sample(x - 1, y, zz);
            let east = self.sample(x + 1, y, zz);
            let bottom = self.sample(x, y - 1, zz);
            let top = self.sample(x, y + 1, zz);
            let var49 = self.translucent(x + 1, y, zz + 1);
            let var54 = self.translucent(x - 1, y, zz + 1);
            let var59 = self.translucent(x, y + 1, zz + 1);
            let var64 = self.translucent(x, y - 1, zz + 1);
            let bw = if !var54 && !var64 { west } else { self.sample(x - 1, y - 1, zz) };
            let tw = if !var54 && !var59 { west } else { self.sample(x - 1, y + 1, zz) };
            let be = if !var49 && !var64 { east } else { self.sample(x + 1, y - 1, zz) };
            let te = if !var49 && !var59 { east } else { self.sample(x + 1, y + 1, zz) };
            let mut var69 = var14;
            if self.max_z >= 1.0 || !self.is_solid_render_at(x, y, z + 1) {
                var69 = self.light_color(x, y, z + 1);
            }
            let var74 = self.ao_light(x, y, z + 1);
            let c0 = (west.ao + tw.ao + var74 + top.ao) / 4.0;
            let c1 = (var74 + top.ao + east.ao + te.ao) / 4.0;
            let c2 = (bottom.ao + var74 + be.ao + east.ao) / 4.0;
            let c3 = (bw.ao + west.ao + bottom.ao + var74) / 4.0;
            let l0 = self.interpolate_light_color(west.light, tw.light, top.light, var69);
            let l1 = self.interpolate_light_color(top.light, east.light, te.light, var69);
            let l2 = self.interpolate_light_color(bottom.light, be.light, east.light, var69);
            let l3 = self.interpolate_light_color(bw.light, west.light, bottom.light, var69);
            let ao;
            if partial {
                let (min_x, max_x, min_y, max_y) = (self.min_x, self.max_x, self.min_y, self.max_y);
                ao = [
                    (c0 as f64 * max_y * (1.0 - min_x) + c1 as f64 * max_y * min_x + c2 as f64 * (1.0 - max_y) * min_x + c3 as f64 * (1.0 - max_y) * (1.0 - min_x)) as f32,
                    (c0 as f64 * min_y * (1.0 - min_x) + c1 as f64 * min_y * min_x + c2 as f64 * (1.0 - min_y) * min_x + c3 as f64 * (1.0 - min_y) * (1.0 - min_x)) as f32,
                    (c0 as f64 * min_y * (1.0 - max_x) + c1 as f64 * min_y * max_x + c2 as f64 * (1.0 - min_y) * max_x + c3 as f64 * (1.0 - min_y) * (1.0 - max_x)) as f32,
                    (c0 as f64 * max_y * (1.0 - max_x) + c1 as f64 * max_y * max_x + c2 as f64 * (1.0 - max_y) * max_x + c3 as f64 * (1.0 - max_y) * (1.0 - max_x)) as f32,
                ];
                self.vertex_brightness[0] = self.get_vertex_brightness(l0, l3, l2, l1, max_y * (1.0 - min_x), (1.0 - max_y) * (1.0 - min_x), (1.0 - max_y) * min_x, max_y * min_x);
                self.vertex_brightness[1] = self.get_vertex_brightness(l0, l3, l2, l1, min_y * (1.0 - min_x), (1.0 - min_y) * (1.0 - min_x), (1.0 - min_y) * min_x, min_y * min_x);
                self.vertex_brightness[2] = self.get_vertex_brightness(l0, l3, l2, l1, min_y * (1.0 - max_x), (1.0 - min_y) * (1.0 - max_x), (1.0 - min_y) * max_x, min_y * max_x);
                self.vertex_brightness[3] = self.get_vertex_brightness(l0, l3, l2, l1, max_y * (1.0 - max_x), (1.0 - max_y) * (1.0 - max_x), (1.0 - max_y) * max_x, max_y * max_x);
            } else {
                // vertex 1 west-top, 4 east-top, 3 east-bottom, 2 west-bottom
                ao = [c0, c3, c2, c1];
                self.vertex_brightness = [l0, l3, l2, l1];
            }
            self.set_vertex_colors(var13, 0.8, r, g, b, ao);
            let var77 = self.sprite_world(id, x, y, z, 3);
            self.tesselate_south_face(xd, yd, zd, var77);
            if self.fancy && var77.name == "grass_side" && self.forced_sprite.is_none() {
                self.multiply_vertex_colors(r, g, b);
                let o = self.grass_overlay();
                self.tesselate_south_face(xd, yd, zd, o);
            }
            var8 = true;
        }

        // west
        if self.render_face_always || (self.should_render_face(id, x - 1, y, z, 4) && !self.face_hidden(id, 4, x - 1, y, z)) {
            let xx = if self.min_x <= 0.0 { x - 1 } else { x };
            let bottom = self.sample(xx, y - 1, z);
            let north = self.sample(xx, y, z - 1);
            let south = self.sample(xx, y, z + 1);
            let top = self.sample(xx, y + 1, z);
            let var50 = self.translucent(xx - 1, y + 1, z);
            let var55 = self.translucent(xx - 1, y - 1, z);
            let var60 = self.translucent(xx - 1, y, z - 1);
            let var65 = self.translucent(xx - 1, y, z + 1);
            let bn = if !var60 && !var55 { north } else { self.sample(xx, y - 1, z - 1) };
            let bs = if !var65 && !var55 { south } else { self.sample(xx, y - 1, z + 1) };
            let tn = if !var60 && !var50 { north } else { self.sample(xx, y + 1, z - 1) };
            let ts = if !var65 && !var50 { south } else { self.sample(xx, y + 1, z + 1) };
            let mut var70 = var14;
            if self.min_x <= 0.0 || !self.is_solid_render_at(x - 1, y, z) {
                var70 = self.light_color(x - 1, y, z);
            }
            let var75 = self.ao_light(x - 1, y, z);
            let c87 = (bottom.ao + bs.ao + var75 + south.ao) / 4.0;
            let c92 = (var75 + south.ao + top.ao + ts.ao) / 4.0;
            let c95 = (north.ao + var75 + tn.ao + top.ao) / 4.0;
            let c98 = (bn.ao + bottom.ao + north.ao + var75) / 4.0;
            let l101 = self.interpolate_light_color(bottom.light, bs.light, south.light, var70);
            let l104 = self.interpolate_light_color(south.light, top.light, ts.light, var70);
            let l107 = self.interpolate_light_color(north.light, tn.light, top.light, var70);
            let l110 = self.interpolate_light_color(bn.light, bottom.light, north.light, var70);
            let ao;
            if partial {
                let (min_y, max_y, min_z, max_z) = (self.min_y, self.max_y, self.min_z, self.max_z);
                ao = [
                    (c92 as f64 * max_y * max_z + c95 as f64 * max_y * (1.0 - max_z) + c98 as f64 * (1.0 - max_y) * (1.0 - max_z) + c87 as f64 * (1.0 - max_y) * max_z) as f32,
                    (c92 as f64 * max_y * min_z + c95 as f64 * max_y * (1.0 - min_z) + c98 as f64 * (1.0 - max_y) * (1.0 - min_z) + c87 as f64 * (1.0 - max_y) * min_z) as f32,
                    (c92 as f64 * min_y * min_z + c95 as f64 * min_y * (1.0 - min_z) + c98 as f64 * (1.0 - min_y) * (1.0 - min_z) + c87 as f64 * (1.0 - min_y) * min_z) as f32,
                    (c92 as f64 * min_y * max_z + c95 as f64 * min_y * (1.0 - max_z) + c98 as f64 * (1.0 - min_y) * (1.0 - max_z) + c87 as f64 * (1.0 - min_y) * max_z) as f32,
                ];
                self.vertex_brightness[0] = self.get_vertex_brightness(l104, l107, l110, l101, max_y * max_z, max_y * (1.0 - max_z), (1.0 - max_y) * (1.0 - max_z), (1.0 - max_y) * max_z);
                self.vertex_brightness[1] = self.get_vertex_brightness(l104, l107, l110, l101, max_y * min_z, max_y * (1.0 - min_z), (1.0 - max_y) * (1.0 - min_z), (1.0 - max_y) * min_z);
                self.vertex_brightness[2] = self.get_vertex_brightness(l104, l107, l110, l101, min_y * min_z, min_y * (1.0 - min_z), (1.0 - min_y) * (1.0 - min_z), (1.0 - min_y) * min_z);
                self.vertex_brightness[3] = self.get_vertex_brightness(l104, l107, l110, l101, min_y * max_z, min_y * (1.0 - max_z), (1.0 - min_y) * (1.0 - max_z), (1.0 - min_y) * max_z);
            } else {
                // var12 = bottom-south, var9 = top-south, var10 = top-north, var11 = bottom-north
                ao = [c92, c95, c98, c87];
                self.vertex_brightness = [l104, l107, l110, l101];
            }
            self.set_vertex_colors(var13, 0.6, r, g, b, ao);
            let var78 = self.sprite_world(id, x, y, z, 4);
            self.tesselate_west_face(xd, yd, zd, var78);
            if self.fancy && var78.name == "grass_side" && self.forced_sprite.is_none() {
                self.multiply_vertex_colors(r, g, b);
                let o = self.grass_overlay();
                self.tesselate_west_face(xd, yd, zd, o);
            }
            var8 = true;
        }

        // east
        if self.render_face_always || (self.should_render_face(id, x + 1, y, z, 5) && !self.face_hidden(id, 5, x + 1, y, z)) {
            let xx = if self.max_x >= 1.0 { x + 1 } else { x };
            let bottom = self.sample(xx, y - 1, z);
            let north = self.sample(xx, y, z - 1);
            let south = self.sample(xx, y, z + 1);
            let top = self.sample(xx, y + 1, z);
            let var51 = self.translucent(xx + 1, y + 1, z);
            let var56 = self.translucent(xx + 1, y - 1, z);
            let var61 = self.translucent(xx + 1, y, z + 1);
            let var66 = self.translucent(xx + 1, y, z - 1);
            let bn = if !var56 && !var66 { north } else { self.sample(xx, y - 1, z - 1) };
            let bs = if !var56 && !var61 { south } else { self.sample(xx, y - 1, z + 1) };
            let tn = if !var51 && !var66 { north } else { self.sample(xx, y + 1, z - 1) };
            let ts = if !var51 && !var61 { south } else { self.sample(xx, y + 1, z + 1) };
            let mut var71 = var14;
            if self.max_x >= 1.0 || !self.is_solid_render_at(x + 1, y, z) {
                var71 = self.light_color(x + 1, y, z);
            }
            let var76 = self.ao_light(x + 1, y, z);
            let c89 = (bottom.ao + bs.ao + var76 + south.ao) / 4.0;
            let c93 = (bn.ao + bottom.ao + north.ao + var76) / 4.0;
            let c96 = (north.ao + var76 + tn.ao + top.ao) / 4.0;
            let c99 = (var76 + south.ao + top.ao + ts.ao) / 4.0;
            let l102 = self.interpolate_light_color(bottom.light, bs.light, south.light, var71);
            let l105 = self.interpolate_light_color(south.light, top.light, ts.light, var71);
            let l108 = self.interpolate_light_color(north.light, tn.light, top.light, var71);
            let l111 = self.interpolate_light_color(bn.light, bottom.light, north.light, var71);
            let ao;
            if partial {
                let (min_y, max_y, min_z, max_z) = (self.min_y, self.max_y, self.min_z, self.max_z);
                ao = [
                    (c89 as f64 * (1.0 - min_y) * max_z + c93 as f64 * (1.0 - min_y) * (1.0 - max_z) + c96 as f64 * min_y * (1.0 - max_z) + c99 as f64 * min_y * max_z) as f32,
                    (c89 as f64 * (1.0 - min_y) * min_z + c93 as f64 * (1.0 - min_y) * (1.0 - min_z) + c96 as f64 * min_y * (1.0 - min_z) + c99 as f64 * min_y * min_z) as f32,
                    (c89 as f64 * (1.0 - max_y) * min_z + c93 as f64 * (1.0 - max_y) * (1.0 - min_z) + c96 as f64 * max_y * (1.0 - min_z) + c99 as f64 * max_y * min_z) as f32,
                    (c89 as f64 * (1.0 - max_y) * max_z + c93 as f64 * (1.0 - max_y) * (1.0 - max_z) + c96 as f64 * max_y * (1.0 - max_z) + c99 as f64 * max_y * max_z) as f32,
                ];
                self.vertex_brightness[0] = self.get_vertex_brightness(l102, l111, l108, l105, (1.0 - min_y) * max_z, (1.0 - min_y) * (1.0 - max_z), min_y * (1.0 - max_z), min_y * max_z);
                self.vertex_brightness[1] = self.get_vertex_brightness(l102, l111, l108, l105, (1.0 - min_y) * min_z, (1.0 - min_y) * (1.0 - min_z), min_y * (1.0 - min_z), min_y * min_z);
                self.vertex_brightness[2] = self.get_vertex_brightness(l102, l111, l108, l105, (1.0 - max_y) * min_z, (1.0 - max_y) * (1.0 - min_z), max_y * (1.0 - min_z), max_y * min_z);
                self.vertex_brightness[3] = self.get_vertex_brightness(l102, l111, l108, l105, (1.0 - max_y) * max_z, (1.0 - max_y) * (1.0 - max_z), max_y * (1.0 - max_z), max_y * max_z);
            } else {
                ao = [c89, c93, c96, c99];
                self.vertex_brightness = [l102, l111, l108, l105];
            }
            self.set_vertex_colors(var13, 0.6, r, g, b, ao);
            let var79 = self.sprite_world(id, x, y, z, 5);
            self.tesselate_east_face(xd, yd, zd, var79);
            if self.fancy && var79.name == "grass_side" && self.forced_sprite.is_none() {
                self.multiply_vertex_colors(r, g, b);
                let o = self.grass_overlay();
                self.tesselate_east_face(xd, yd, zd, o);
            }
            var8 = true;
        }

        self.ambient_occlusion = false;
        var8
    }

    // ---- faces

    fn forced_or<'s>(&self, sprite: &'s Sprite) -> &'s Sprite
    where
        'a: 's,
    {
        match self.forced_sprite {
            Some(f) => f,
            None => sprite,
        }
    }

    fn emit(&mut self, i: usize, x: f64, y: f64, z: f64, u: f64, v: f64) {
        if self.ambient_occlusion {
            self.tess.color_f3(self.vertex_r[i], self.vertex_g[i], self.vertex_b[i]);
            self.tess.brightness(self.vertex_brightness[i]);
        }
        self.tess.vertex_uv(x, y, z, u, v);
    }

    /// `tesselateBottomFace`.
    pub fn tesselate_bottom_face(&mut self, x: f64, y: f64, z: f64, sprite: &Sprite) {
        let sprite = self.forced_or(sprite);
        let mut var10 = sprite.get_u(self.min_x * 16.0) as f64;
        let mut var12 = sprite.get_u(self.max_x * 16.0) as f64;
        let mut var14 = sprite.get_v(self.min_z * 16.0) as f64;
        let mut var16 = sprite.get_v(self.max_z * 16.0) as f64;
        if self.min_x < 0.0 || self.max_x > 1.0 {
            var10 = sprite.u_min() as f64;
            var12 = sprite.u_max() as f64;
        }
        if self.min_z < 0.0 || self.max_z > 1.0 {
            var14 = sprite.v_min() as f64;
            var16 = sprite.v_max() as f64;
        }
        let mut var18 = var12;
        let mut var20 = var10;
        let mut var22 = var14;
        let mut var24 = var16;
        if self.bottom_face_rotation == 2 {
            var10 = sprite.get_u(self.min_z * 16.0) as f64;
            var14 = sprite.get_v(16.0 - self.max_x * 16.0) as f64;
            var12 = sprite.get_u(self.max_z * 16.0) as f64;
            var16 = sprite.get_v(16.0 - self.min_x * 16.0) as f64;
            var22 = var14;
            var24 = var16;
            var18 = var10;
            var20 = var12;
            var14 = var16;
            var16 = var22;
        } else if self.bottom_face_rotation == 1 {
            var10 = sprite.get_u(16.0 - self.max_z * 16.0) as f64;
            var14 = sprite.get_v(self.min_x * 16.0) as f64;
            var12 = sprite.get_u(16.0 - self.min_z * 16.0) as f64;
            var16 = sprite.get_v(self.max_x * 16.0) as f64;
            var18 = var12;
            var20 = var10;
            var10 = var18;
            var12 = var20;
            var22 = var16;
            var24 = var14;
        } else if self.bottom_face_rotation == 3 {
            var10 = sprite.get_u(16.0 - self.min_x * 16.0) as f64;
            var12 = sprite.get_u(16.0 - self.max_x * 16.0) as f64;
            var14 = sprite.get_v(16.0 - self.min_z * 16.0) as f64;
            var16 = sprite.get_v(16.0 - self.max_z * 16.0) as f64;
            var18 = var12;
            var20 = var10;
            var22 = var14;
            var24 = var16;
        }
        let var26 = x + self.min_x;
        let var28 = x + self.max_x;
        let var30 = y + self.min_y;
        let var32 = z + self.min_z;
        let var34 = z + self.max_z;
        self.emit(0, var26, var30, var34, var20, var24);
        self.emit(1, var26, var30, var32, var10, var14);
        self.emit(2, var28, var30, var32, var18, var22);
        self.emit(3, var28, var30, var34, var12, var16);
    }

    /// `tesselateTopFace`.
    pub fn tesselate_top_face(&mut self, x: f64, y: f64, z: f64, sprite: &Sprite) {
        let sprite = self.forced_or(sprite);
        let mut var10 = sprite.get_u(self.min_x * 16.0) as f64;
        let mut var12 = sprite.get_u(self.max_x * 16.0) as f64;
        let mut var14 = sprite.get_v(self.min_z * 16.0) as f64;
        let mut var16 = sprite.get_v(self.max_z * 16.0) as f64;
        if self.min_x < 0.0 || self.max_x > 1.0 {
            var10 = sprite.u_min() as f64;
            var12 = sprite.u_max() as f64;
        }
        if self.min_z < 0.0 || self.max_z > 1.0 {
            var14 = sprite.v_min() as f64;
            var16 = sprite.v_max() as f64;
        }
        let mut var18 = var12;
        let mut var20 = var10;
        let mut var22 = var14;
        let mut var24 = var16;
        if self.top_face_rotation == 1 {
            var10 = sprite.get_u(self.min_z * 16.0) as f64;
            var14 = sprite.get_v(16.0 - self.max_x * 16.0) as f64;
            var12 = sprite.get_u(self.max_z * 16.0) as f64;
            var16 = sprite.get_v(16.0 - self.min_x * 16.0) as f64;
            var22 = var14;
            var24 = var16;
            var18 = var10;
            var20 = var12;
            var14 = var16;
            var16 = var22;
        } else if self.top_face_rotation == 2 {
            var10 = sprite.get_u(16.0 - self.max_z * 16.0) as f64;
            var14 = sprite.get_v(self.min_x * 16.0) as f64;
            var12 = sprite.get_u(16.0 - self.min_z * 16.0) as f64;
            var16 = sprite.get_v(self.max_x * 16.0) as f64;
            var18 = var12;
            var20 = var10;
            var10 = var18;
            var12 = var20;
            var22 = var16;
            var24 = var14;
        } else if self.top_face_rotation == 3 {
            var10 = sprite.get_u(16.0 - self.min_x * 16.0) as f64;
            var12 = sprite.get_u(16.0 - self.max_x * 16.0) as f64;
            var14 = sprite.get_v(16.0 - self.min_z * 16.0) as f64;
            var16 = sprite.get_v(16.0 - self.max_z * 16.0) as f64;
            var18 = var12;
            var20 = var10;
            var22 = var14;
            var24 = var16;
        }
        let var26 = x + self.min_x;
        let var28 = x + self.max_x;
        let var30 = y + self.max_y;
        let var32 = z + self.min_z;
        let var34 = z + self.max_z;
        self.emit(0, var28, var30, var34, var12, var16);
        self.emit(1, var28, var30, var32, var18, var22);
        self.emit(2, var26, var30, var32, var10, var14);
        self.emit(3, var26, var30, var34, var20, var24);
    }

    /// `tesselateNorthFace`.
    pub fn tesselate_north_face(&mut self, x: f64, y: f64, z: f64, sprite: &Sprite) {
        let sprite = self.forced_or(sprite);
        let mut var10 = sprite.get_u(self.min_x * 16.0) as f64;
        let mut var12 = sprite.get_u(self.max_x * 16.0) as f64;
        let mut var14 = sprite.get_v(16.0 - self.max_y * 16.0) as f64;
        let mut var16 = sprite.get_v(16.0 - self.min_y * 16.0) as f64;
        if self.render_flipped {
            std::mem::swap(&mut var10, &mut var12);
        }
        if self.min_x < 0.0 || self.max_x > 1.0 {
            var10 = sprite.u_min() as f64;
            var12 = sprite.u_max() as f64;
        }
        if self.min_y < 0.0 || self.max_y > 1.0 {
            var14 = sprite.v_min() as f64;
            var16 = sprite.v_max() as f64;
        }
        let mut var40 = var12;
        let mut var20 = var10;
        let mut var22 = var14;
        let mut var24 = var16;
        if self.north_face_rotation == 2 {
            var10 = sprite.get_u(self.min_y * 16.0) as f64;
            var14 = sprite.get_v(16.0 - self.min_x * 16.0) as f64;
            var12 = sprite.get_u(self.max_y * 16.0) as f64;
            var16 = sprite.get_v(16.0 - self.max_x * 16.0) as f64;
            var22 = var14;
            var24 = var16;
            var40 = var10;
            var20 = var12;
            var14 = var16;
            var16 = var22;
        } else if self.north_face_rotation == 1 {
            var10 = sprite.get_u(16.0 - self.max_y * 16.0) as f64;
            var14 = sprite.get_v(self.max_x * 16.0) as f64;
            var12 = sprite.get_u(16.0 - self.min_y * 16.0) as f64;
            var16 = sprite.get_v(self.min_x * 16.0) as f64;
            var40 = var12;
            var20 = var10;
            var10 = var40;
            var12 = var20;
            var22 = var16;
            var24 = var14;
        } else if self.north_face_rotation == 3 {
            var10 = sprite.get_u(16.0 - self.min_x * 16.0) as f64;
            var12 = sprite.get_u(16.0 - self.max_x * 16.0) as f64;
            var14 = sprite.get_v(self.max_y * 16.0) as f64;
            var16 = sprite.get_v(self.min_y * 16.0) as f64;
            var40 = var12;
            var20 = var10;
            var22 = var14;
            var24 = var16;
        }
        let var26 = x + self.min_x;
        let var28 = x + self.max_x;
        let var30 = y + self.min_y;
        let var32 = y + self.max_y;
        let var34 = z + self.min_z;
        self.emit(0, var26, var32, var34, var40, var22);
        self.emit(1, var28, var32, var34, var10, var14);
        self.emit(2, var28, var30, var34, var20, var24);
        self.emit(3, var26, var30, var34, var12, var16);
    }

    /// `tesselateSouthFace`.
    pub fn tesselate_south_face(&mut self, x: f64, y: f64, z: f64, sprite: &Sprite) {
        let sprite = self.forced_or(sprite);
        let mut var10 = sprite.get_u(self.min_x * 16.0) as f64;
        let mut var12 = sprite.get_u(self.max_x * 16.0) as f64;
        let mut var14 = sprite.get_v(16.0 - self.max_y * 16.0) as f64;
        let mut var16 = sprite.get_v(16.0 - self.min_y * 16.0) as f64;
        if self.render_flipped {
            std::mem::swap(&mut var10, &mut var12);
        }
        if self.min_x < 0.0 || self.max_x > 1.0 {
            var10 = sprite.u_min() as f64;
            var12 = sprite.u_max() as f64;
        }
        if self.min_y < 0.0 || self.max_y > 1.0 {
            var14 = sprite.v_min() as f64;
            var16 = sprite.v_max() as f64;
        }
        let mut var40 = var12;
        let mut var20 = var10;
        let mut var22 = var14;
        let mut var24 = var16;
        if self.south_face_rotation == 1 {
            var10 = sprite.get_u(self.min_y * 16.0) as f64;
            var16 = sprite.get_v(16.0 - self.min_x * 16.0) as f64;
            var12 = sprite.get_u(self.max_y * 16.0) as f64;
            var14 = sprite.get_v(16.0 - self.max_x * 16.0) as f64;
            var22 = var14;
            var24 = var16;
            var40 = var10;
            var20 = var12;
            var14 = var16;
            var16 = var22;
        } else if self.south_face_rotation == 2 {
            var10 = sprite.get_u(16.0 - self.max_y * 16.0) as f64;
            var14 = sprite.get_v(self.min_x * 16.0) as f64;
            var12 = sprite.get_u(16.0 - self.min_y * 16.0) as f64;
            var16 = sprite.get_v(self.max_x * 16.0) as f64;
            var40 = var12;
            var20 = var10;
            var10 = var40;
            var12 = var20;
            var22 = var16;
            var24 = var14;
        } else if self.south_face_rotation == 3 {
            var10 = sprite.get_u(16.0 - self.min_x * 16.0) as f64;
            var12 = sprite.get_u(16.0 - self.max_x * 16.0) as f64;
            var14 = sprite.get_v(self.max_y * 16.0) as f64;
            var16 = sprite.get_v(self.min_y * 16.0) as f64;
            var40 = var12;
            var20 = var10;
            var22 = var14;
            var24 = var16;
        }
        let var26 = x + self.min_x;
        let var28 = x + self.max_x;
        let var30 = y + self.min_y;
        let var32 = y + self.max_y;
        let var34 = z + self.max_z;
        self.emit(0, var26, var32, var34, var10, var14);
        self.emit(1, var26, var30, var34, var20, var24);
        self.emit(2, var28, var30, var34, var12, var16);
        self.emit(3, var28, var32, var34, var40, var22);
    }

    /// `tesselateWestFace`.
    pub fn tesselate_west_face(&mut self, x: f64, y: f64, z: f64, sprite: &Sprite) {
        let sprite = self.forced_or(sprite);
        let mut var10 = sprite.get_u(self.min_z * 16.0) as f64;
        let mut var12 = sprite.get_u(self.max_z * 16.0) as f64;
        let mut var14 = sprite.get_v(16.0 - self.max_y * 16.0) as f64;
        let mut var16 = sprite.get_v(16.0 - self.min_y * 16.0) as f64;
        if self.render_flipped {
            std::mem::swap(&mut var10, &mut var12);
        }
        if self.min_z < 0.0 || self.max_z > 1.0 {
            var10 = sprite.u_min() as f64;
            var12 = sprite.u_max() as f64;
        }
        if self.min_y < 0.0 || self.max_y > 1.0 {
            var14 = sprite.v_min() as f64;
            var16 = sprite.v_max() as f64;
        }
        let mut var40 = var12;
        let mut var20 = var10;
        let mut var22 = var14;
        let mut var24 = var16;
        if self.east_face_rotation == 1 {
            var10 = sprite.get_u(self.min_y * 16.0) as f64;
            var14 = sprite.get_v(16.0 - self.max_z * 16.0) as f64;
            var12 = sprite.get_u(self.max_y * 16.0) as f64;
            var16 = sprite.get_v(16.0 - self.min_z * 16.0) as f64;
            var22 = var14;
            var24 = var16;
            var40 = var10;
            var20 = var12;
            var14 = var16;
            var16 = var22;
        } else if self.east_face_rotation == 2 {
            var10 = sprite.get_u(16.0 - self.max_y * 16.0) as f64;
            var14 = sprite.get_v(self.min_z * 16.0) as f64;
            var12 = sprite.get_u(16.0 - self.min_y * 16.0) as f64;
            var16 = sprite.get_v(self.max_z * 16.0) as f64;
            var40 = var12;
            var20 = var10;
            var10 = var40;
            var12 = var20;
            var22 = var16;
            var24 = var14;
        } else if self.east_face_rotation == 3 {
            var10 = sprite.get_u(16.0 - self.min_z * 16.0) as f64;
            var12 = sprite.get_u(16.0 - self.max_z * 16.0) as f64;
            var14 = sprite.get_v(self.max_y * 16.0) as f64;
            var16 = sprite.get_v(self.min_y * 16.0) as f64;
            var40 = var12;
            var20 = var10;
            var22 = var14;
            var24 = var16;
        }
        let var26 = x + self.min_x;
        let var28 = y + self.min_y;
        let var30 = y + self.max_y;
        let var32 = z + self.min_z;
        let var34 = z + self.max_z;
        self.emit(0, var26, var30, var34, var40, var22);
        self.emit(1, var26, var30, var32, var10, var14);
        self.emit(2, var26, var28, var32, var20, var24);
        self.emit(3, var26, var28, var34, var12, var16);
    }

    /// `tesselateEastFace`.
    pub fn tesselate_east_face(&mut self, x: f64, y: f64, z: f64, sprite: &Sprite) {
        let sprite = self.forced_or(sprite);
        let mut var10 = sprite.get_u(self.min_z * 16.0) as f64;
        let mut var12 = sprite.get_u(self.max_z * 16.0) as f64;
        let mut var14 = sprite.get_v(16.0 - self.max_y * 16.0) as f64;
        let mut var16 = sprite.get_v(16.0 - self.min_y * 16.0) as f64;
        if self.render_flipped {
            std::mem::swap(&mut var10, &mut var12);
        }
        if self.min_z < 0.0 || self.max_z > 1.0 {
            var10 = sprite.u_min() as f64;
            var12 = sprite.u_max() as f64;
        }
        if self.min_y < 0.0 || self.max_y > 1.0 {
            var14 = sprite.v_min() as f64;
            var16 = sprite.v_max() as f64;
        }
        let mut var40 = var12;
        let mut var20 = var10;
        let mut var22 = var14;
        let mut var24 = var16;
        if self.west_face_rotation == 2 {
            var10 = sprite.get_u(self.min_y * 16.0) as f64;
            var14 = sprite.get_v(16.0 - self.min_z * 16.0) as f64;
            var12 = sprite.get_u(self.max_y * 16.0) as f64;
            var16 = sprite.get_v(16.0 - self.max_z * 16.0) as f64;
            var22 = var14;
            var24 = var16;
            var40 = var10;
            var20 = var12;
            var14 = var16;
            var16 = var22;
        } else if self.west_face_rotation == 1 {
            var10 = sprite.get_u(16.0 - self.max_y * 16.0) as f64;
            var14 = sprite.get_v(self.max_z * 16.0) as f64;
            var12 = sprite.get_u(16.0 - self.min_y * 16.0) as f64;
            var16 = sprite.get_v(self.min_z * 16.0) as f64;
            var40 = var12;
            var20 = var10;
            var10 = var40;
            var12 = var20;
            var22 = var16;
            var24 = var14;
        } else if self.west_face_rotation == 3 {
            var10 = sprite.get_u(16.0 - self.min_z * 16.0) as f64;
            var12 = sprite.get_u(16.0 - self.max_z * 16.0) as f64;
            var14 = sprite.get_v(self.max_y * 16.0) as f64;
            var16 = sprite.get_v(self.min_y * 16.0) as f64;
            var40 = var12;
            var20 = var10;
            var22 = var14;
            var24 = var16;
        }
        let var26 = x + self.max_x;
        let var28 = y + self.min_y;
        let var30 = y + self.max_y;
        let var32 = z + self.min_z;
        let var34 = z + self.max_z;
        self.emit(0, var26, var28, var34, var20, var24);
        self.emit(1, var26, var28, var32, var12, var16);
        self.emit(2, var26, var30, var32, var40, var22);
        self.emit(3, var26, var30, var34, var10, var14);
    }

    // ---- crosses, crops, stems, torches, lily pads

    /// `tesselateCross(block, x, y, z)` (tall grass is jittered by the position hash).
    fn tesselate_cross_world(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let l = self.light_color(x, y, z);
        self.tess.brightness(l);
        let var6 = 1.0f32;
        let var7 = self.color_tint(id, x, y, z);
        let var8 = (var7 >> 16 & 0xFF) as f32 / 255.0;
        let var9 = (var7 >> 8 & 0xFF) as f32 / 255.0;
        let var10 = (var7 & 0xFF) as f32 / 255.0;
        self.tess.color_f3(var6 * var8, var6 * var9, var6 * var10);
        let mut var19 = x as f64;
        let mut var20 = y as f64;
        let mut var15 = z as f64;
        if id == 31 {
            let mut var17: i64 = (x.wrapping_mul(3129871) as i64) ^ (z as i64).wrapping_mul(116129781) ^ y as i64;
            var17 = var17.wrapping_mul(var17).wrapping_mul(42317861).wrapping_add(var17.wrapping_mul(11));
            var19 += (((var17 >> 16 & 15) as f32 / 15.0) as f64 - 0.5) * 0.5;
            var20 += (((var17 >> 20 & 15) as f32 / 15.0) as f64 - 1.0) * 0.2;
            var15 += (((var17 >> 24 & 15) as f32 / 15.0) as f64 - 0.5) * 0.5;
        }
        let meta = self.world.get_metadata(x, y, z);
        self.tesselate_cross(id, meta, var19, var20, var15, 1.0);
        true
    }

    /// `tesselateCross(block, metadata, x, y, z, size)`.
    pub fn tesselate_cross(&mut self, id: i32, meta: i32, x: f64, y: f64, z: f64, size: f32) {
        let var11 = self.forced_or(self.sprite(id, 0, meta));
        let var12 = var11.u_min() as f64;
        let var14 = var11.v_min() as f64;
        let var16 = var11.u_max() as f64;
        let var18 = var11.v_max() as f64;
        let var20 = 0.45 * size as f64;
        let var22 = x + 0.5 - var20;
        let var24 = x + 0.5 + var20;
        let var26 = z + 0.5 - var20;
        let var28 = z + 0.5 + var20;
        let sz = size as f64;
        let t = &mut self.tess;
        t.vertex_uv(var22, y + sz, var26, var12, var14);
        t.vertex_uv(var22, y + 0.0, var26, var12, var18);
        t.vertex_uv(var24, y + 0.0, var28, var16, var18);
        t.vertex_uv(var24, y + sz, var28, var16, var14);
        t.vertex_uv(var24, y + sz, var28, var12, var14);
        t.vertex_uv(var24, y + 0.0, var28, var12, var18);
        t.vertex_uv(var22, y + 0.0, var26, var16, var18);
        t.vertex_uv(var22, y + sz, var26, var16, var14);
        t.vertex_uv(var22, y + sz, var28, var12, var14);
        t.vertex_uv(var22, y + 0.0, var28, var12, var18);
        t.vertex_uv(var24, y + 0.0, var26, var16, var18);
        t.vertex_uv(var24, y + sz, var26, var16, var14);
        t.vertex_uv(var24, y + sz, var26, var12, var14);
        t.vertex_uv(var24, y + 0.0, var26, var12, var18);
        t.vertex_uv(var22, y + 0.0, var28, var16, var18);
        t.vertex_uv(var22, y + sz, var28, var16, var14);
    }

    /// `tesselatePlant(block, x, y, z)` (crops).
    fn tesselate_plant_world(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let l = self.light_color(x, y, z);
        self.tess.brightness(l);
        self.tess.color_f3(1.0, 1.0, 1.0);
        let meta = self.world.get_metadata(x, y, z);
        self.tesselate_plant(id, meta, x as f64, y as f64 - 0.0625f32 as f64, z as f64);
        true
    }

    /// `tesselatePlant(block, metadata, x, y, z)`.
    fn tesselate_plant(&mut self, id: i32, meta: i32, x: f64, y: f64, z: f64) {
        let var10 = self.forced_or(self.sprite(id, 0, meta));
        let var11 = var10.u_min() as f64;
        let var13 = var10.v_min() as f64;
        let var15 = var10.u_max() as f64;
        let var17 = var10.v_max() as f64;
        let mut var19 = x + 0.5 - 0.25;
        let mut var21 = x + 0.5 + 0.25;
        let mut var23 = z + 0.5 - 0.5;
        let mut var25 = z + 0.5 + 0.5;
        let t = &mut self.tess;
        t.vertex_uv(var19, y + 1.0, var23, var11, var13);
        t.vertex_uv(var19, y + 0.0, var23, var11, var17);
        t.vertex_uv(var19, y + 0.0, var25, var15, var17);
        t.vertex_uv(var19, y + 1.0, var25, var15, var13);
        t.vertex_uv(var19, y + 1.0, var25, var11, var13);
        t.vertex_uv(var19, y + 0.0, var25, var11, var17);
        t.vertex_uv(var19, y + 0.0, var23, var15, var17);
        t.vertex_uv(var19, y + 1.0, var23, var15, var13);
        t.vertex_uv(var21, y + 1.0, var25, var11, var13);
        t.vertex_uv(var21, y + 0.0, var25, var11, var17);
        t.vertex_uv(var21, y + 0.0, var23, var15, var17);
        t.vertex_uv(var21, y + 1.0, var23, var15, var13);
        t.vertex_uv(var21, y + 1.0, var23, var11, var13);
        t.vertex_uv(var21, y + 0.0, var23, var11, var17);
        t.vertex_uv(var21, y + 0.0, var25, var15, var17);
        t.vertex_uv(var21, y + 1.0, var25, var15, var13);
        var19 = x + 0.5 - 0.5;
        var21 = x + 0.5 + 0.5;
        var23 = z + 0.5 - 0.25;
        var25 = z + 0.5 + 0.25;
        t.vertex_uv(var19, y + 1.0, var23, var11, var13);
        t.vertex_uv(var19, y + 0.0, var23, var11, var17);
        t.vertex_uv(var21, y + 0.0, var23, var15, var17);
        t.vertex_uv(var21, y + 1.0, var23, var15, var13);
        t.vertex_uv(var21, y + 1.0, var23, var11, var13);
        t.vertex_uv(var21, y + 0.0, var23, var11, var17);
        t.vertex_uv(var19, y + 0.0, var23, var15, var17);
        t.vertex_uv(var19, y + 1.0, var23, var15, var13);
        t.vertex_uv(var21, y + 1.0, var25, var11, var13);
        t.vertex_uv(var21, y + 0.0, var25, var11, var17);
        t.vertex_uv(var19, y + 0.0, var25, var15, var17);
        t.vertex_uv(var19, y + 1.0, var25, var15, var13);
        t.vertex_uv(var19, y + 1.0, var25, var11, var13);
        t.vertex_uv(var19, y + 0.0, var25, var11, var17);
        t.vertex_uv(var21, y + 0.0, var25, var15, var17);
        t.vertex_uv(var21, y + 1.0, var25, var15, var13);
    }

    /// `tesselateStem(block, x, y, z)`.
    fn tesselate_stem_world(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let l = self.light_color(x, y, z);
        self.tess.brightness(l);
        let var7 = 1.0f32;
        let var8 = self.color_tint(id, x, y, z);
        let var9 = (var8 >> 16 & 0xFF) as f32 / 255.0;
        let var10 = (var8 >> 8 & 0xFF) as f32 / 255.0;
        let var11 = (var8 & 0xFF) as f32 / 255.0;
        self.tess.color_f3(var7 * var9, var7 * var10, var7 * var11);
        // StemBlock.getConnectDirection: a grown stem bends towards its fruit
        let meta = self.world.get_metadata(x, y, z);
        let fruit = if id == 104 { 86 } else { 103 };
        let var15 = if meta < 7 {
            -1
        } else if self.world.get_block(x - 1, y, z) == fruit {
            0
        } else if self.world.get_block(x + 1, y, z) == fruit {
            1
        } else if self.world.get_block(x, y, z - 1) == fruit {
            2
        } else if self.world.get_block(x, y, z + 1) == fruit {
            3
        } else {
            -1
        };
        let (xd, yd, zd) = (x as f64, y as f64 - 0.0625f32 as f64, z as f64);
        let max_y = self.max_y;
        if var15 < 0 {
            self.tesselate_stem(id, meta, max_y, xd, yd, zd);
        } else {
            self.tesselate_stem(id, meta, 0.5, xd, yd, zd);
            self.tesselate_connected_stem(id, var15, max_y, xd, yd, zd);
        }
        true
    }

    /// `tesselateStem(block, metadata, height, x, y, z)`.
    fn tesselate_stem(&mut self, id: i32, meta: i32, height: f64, x: f64, y: f64, z: f64) {
        let var12 = self.forced_or(self.sprite(id, 0, meta));
        let var13 = var12.u_min() as f64;
        let var15 = var12.v_min() as f64;
        let var17 = var12.u_max() as f64;
        let var19 = var12.get_v(height * 16.0) as f64;
        let var21 = x + 0.5 - 0.45f32 as f64;
        let var23 = x + 0.5 + 0.45f32 as f64;
        let var25 = z + 0.5 - 0.45f32 as f64;
        let var27 = z + 0.5 + 0.45f32 as f64;
        let t = &mut self.tess;
        t.vertex_uv(var21, y + height, var25, var13, var15);
        t.vertex_uv(var21, y + 0.0, var25, var13, var19);
        t.vertex_uv(var23, y + 0.0, var27, var17, var19);
        t.vertex_uv(var23, y + height, var27, var17, var15);
        t.vertex_uv(var23, y + height, var27, var13, var15);
        t.vertex_uv(var23, y + 0.0, var27, var13, var19);
        t.vertex_uv(var21, y + 0.0, var25, var17, var19);
        t.vertex_uv(var21, y + height, var25, var17, var15);
        t.vertex_uv(var21, y + height, var27, var13, var15);
        t.vertex_uv(var21, y + 0.0, var27, var13, var19);
        t.vertex_uv(var23, y + 0.0, var25, var17, var19);
        t.vertex_uv(var23, y + height, var25, var17, var15);
        t.vertex_uv(var23, y + height, var25, var13, var15);
        t.vertex_uv(var23, y + 0.0, var25, var13, var19);
        t.vertex_uv(var21, y + 0.0, var27, var17, var19);
        t.vertex_uv(var21, y + height, var27, var17, var15);
    }

    /// `tesselateConnectedStem`.
    fn tesselate_connected_stem(&mut self, id: i32, dir: i32, height: f64, x: f64, y: f64, z: f64) {
        let name = if id == 104 { "pumpkin_stem_connected" } else { "melon_stem_connected" };
        let var13 = self.forced_or(self.atlas.sprite(name));
        let mut var14 = var13.u_min() as f64;
        let var16 = var13.v_min() as f64;
        let mut var18 = var13.u_max() as f64;
        let var20 = var13.v_max() as f64;
        let var22 = x + 0.5 - 0.5;
        let var24 = x + 0.5 + 0.5;
        let var26 = z + 0.5 - 0.5;
        let var28 = z + 0.5 + 0.5;
        let var30 = x + 0.5;
        let var32 = z + 0.5;
        if (dir + 1) / 2 % 2 == 1 {
            std::mem::swap(&mut var14, &mut var18);
        }
        let t = &mut self.tess;
        if dir < 2 {
            t.vertex_uv(var22, y + height, var32, var14, var16);
            t.vertex_uv(var22, y + 0.0, var32, var14, var20);
            t.vertex_uv(var24, y + 0.0, var32, var18, var20);
            t.vertex_uv(var24, y + height, var32, var18, var16);
            t.vertex_uv(var24, y + height, var32, var18, var16);
            t.vertex_uv(var24, y + 0.0, var32, var18, var20);
            t.vertex_uv(var22, y + 0.0, var32, var14, var20);
            t.vertex_uv(var22, y + height, var32, var14, var16);
        } else {
            t.vertex_uv(var30, y + height, var28, var14, var16);
            t.vertex_uv(var30, y + 0.0, var28, var14, var20);
            t.vertex_uv(var30, y + 0.0, var26, var18, var20);
            t.vertex_uv(var30, y + height, var26, var18, var16);
            t.vertex_uv(var30, y + height, var26, var18, var16);
            t.vertex_uv(var30, y + 0.0, var26, var18, var20);
            t.vertex_uv(var30, y + 0.0, var28, var14, var20);
            t.vertex_uv(var30, y + height, var28, var14, var16);
        }
    }

    /// `tesselateTorch(block, x, y, z)`.
    fn tesselate_torch_world(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let var5 = self.world.get_metadata(x, y, z);
        let l = self.light_color(x, y, z);
        self.tess.brightness(l);
        self.tess.color_f3(1.0, 1.0, 1.0);
        let var7 = 0.4f32 as f64;
        let var9 = 0.5 - var7;
        let var11 = 0.2f32 as f64;
        let (xd, yd, zd) = (x as f64, y as f64, z as f64);
        if var5 == 1 {
            self.tesselate_torch(id, xd - var9, yd + var11, zd, -var7, 0.0, 0);
        } else if var5 == 2 {
            self.tesselate_torch(id, xd + var9, yd + var11, zd, var7, 0.0, 0);
        } else if var5 == 3 {
            self.tesselate_torch(id, xd, yd + var11, zd - var9, 0.0, -var7, 0);
        } else if var5 == 4 {
            self.tesselate_torch(id, xd, yd + var11, zd + var9, 0.0, var7, 0);
        } else {
            self.tesselate_torch(id, xd, yd, zd, 0.0, 0.0, 0);
        }
        true
    }

    /// `tesselateTorch(block, x, y, z, offsetX, offsetZ, metadata)`.
    pub fn tesselate_torch(&mut self, id: i32, mut x: f64, y: f64, mut z: f64, offset_x: f64, offset_z: f64, meta: i32) {
        let var14 = self.forced_or(self.sprite(id, 0, meta));
        let var15 = var14.u_min() as f64;
        let var17 = var14.v_min() as f64;
        let var19 = var14.u_max() as f64;
        let var21 = var14.v_max() as f64;
        let var23 = var14.get_u(7.0) as f64;
        let var25 = var14.get_v(6.0) as f64;
        let var27 = var14.get_u(9.0) as f64;
        let var29 = var14.get_v(8.0) as f64;
        let var31 = var14.get_u(7.0) as f64;
        let var33 = var14.get_v(13.0) as f64;
        let var35 = var14.get_u(9.0) as f64;
        let var37 = var14.get_v(15.0) as f64;
        x += 0.5;
        z += 0.5;
        let var39 = x - 0.5;
        let var41 = x + 0.5;
        let var43 = z - 0.5;
        let var45 = z + 0.5;
        let var47 = 0.0625;
        let var49 = 0.625;
        let t = &mut self.tess;
        t.vertex_uv(x + offset_x * (1.0 - var49) - var47, y + var49, z + offset_z * (1.0 - var49) - var47, var23, var25);
        t.vertex_uv(x + offset_x * (1.0 - var49) - var47, y + var49, z + offset_z * (1.0 - var49) + var47, var23, var29);
        t.vertex_uv(x + offset_x * (1.0 - var49) + var47, y + var49, z + offset_z * (1.0 - var49) + var47, var27, var29);
        t.vertex_uv(x + offset_x * (1.0 - var49) + var47, y + var49, z + offset_z * (1.0 - var49) - var47, var27, var25);
        t.vertex_uv(x + var47 + offset_x, y, z - var47 + offset_z, var35, var33);
        t.vertex_uv(x + var47 + offset_x, y, z + var47 + offset_z, var35, var37);
        t.vertex_uv(x - var47 + offset_x, y, z + var47 + offset_z, var31, var37);
        t.vertex_uv(x - var47 + offset_x, y, z - var47 + offset_z, var31, var33);
        t.vertex_uv(x - var47, y + 1.0, var43, var15, var17);
        t.vertex_uv(x - var47 + offset_x, y + 0.0, var43 + offset_z, var15, var21);
        t.vertex_uv(x - var47 + offset_x, y + 0.0, var45 + offset_z, var19, var21);
        t.vertex_uv(x - var47, y + 1.0, var45, var19, var17);
        t.vertex_uv(x + var47, y + 1.0, var45, var15, var17);
        t.vertex_uv(x + offset_x + var47, y + 0.0, var45 + offset_z, var15, var21);
        t.vertex_uv(x + offset_x + var47, y + 0.0, var43 + offset_z, var19, var21);
        t.vertex_uv(x + var47, y + 1.0, var43, var19, var17);
        t.vertex_uv(var39, y + 1.0, z + var47, var15, var17);
        t.vertex_uv(var39 + offset_x, y + 0.0, z + var47 + offset_z, var15, var21);
        t.vertex_uv(var41 + offset_x, y + 0.0, z + var47 + offset_z, var19, var21);
        t.vertex_uv(var41, y + 1.0, z + var47, var19, var17);
        t.vertex_uv(var41, y + 1.0, z - var47, var15, var17);
        t.vertex_uv(var41 + offset_x, y + 0.0, z - var47 + offset_z, var15, var21);
        t.vertex_uv(var39 + offset_x, y + 0.0, z - var47 + offset_z, var19, var21);
        t.vertex_uv(var39, y + 1.0, z - var47, var19, var17);
    }

    /// `tesselateLilyPad`.
    fn tesselate_lily_pad(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let var6 = self.forced_or(self.sprite(id, 1, 0));
        let var7 = 0.015625f32;
        let var8 = var6.u_min() as f64;
        let var10 = var6.v_min() as f64;
        let var12 = var6.u_max() as f64;
        let var14 = var6.v_max() as f64;
        let mut var16: i64 = (x.wrapping_mul(3129871) as i64) ^ (z as i64).wrapping_mul(116129781) ^ y as i64;
        var16 = var16.wrapping_mul(var16).wrapping_mul(42317861).wrapping_add(var16.wrapping_mul(11));
        let var18 = (var16 >> 16 & 3) as i32;
        let l = self.light_color(x, y, z);
        self.tess.brightness(l);
        let var19 = x as f32 + 0.5;
        let var20 = z as f32 + 0.5;
        let var21 = (var18 & 1) as f32 * 0.5 * (1 - var18 / 2 % 2 * 2) as f32;
        let var22 = (var18 + 1 & 1) as f32 * 0.5 * (1 - (var18 + 1) / 2 % 2 * 2) as f32;
        let color = 2129968;
        let yv = y as f64 + var7 as f64;
        let t = &mut self.tess;
        t.color_rgb(color);
        t.vertex_uv((var19 + var21 - var22) as f64, yv, (var20 + var21 + var22) as f64, var8, var10);
        t.vertex_uv((var19 + var21 + var22) as f64, yv, (var20 - var21 + var22) as f64, var12, var10);
        t.vertex_uv((var19 - var21 + var22) as f64, yv, (var20 - var21 - var22) as f64, var12, var14);
        t.vertex_uv((var19 - var21 - var22) as f64, yv, (var20 + var21 - var22) as f64, var8, var14);
        t.color_rgb((color & 16711422) >> 1);
        t.vertex_uv((var19 - var21 - var22) as f64, yv, (var20 + var21 - var22) as f64, var8, var14);
        t.vertex_uv((var19 - var21 + var22) as f64, yv, (var20 - var21 - var22) as f64, var12, var14);
        t.vertex_uv((var19 + var21 + var22) as f64, yv, (var20 - var21 + var22) as f64, var12, var10);
        t.vertex_uv((var19 + var21 - var22) as f64, yv, (var20 + var21 + var22) as f64, var8, var10);
        true
    }

    // ---- liquids

    /// `tesselateLiquid`.
    fn tesselate_liquid(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let var6 = self.color_tint(id, x, y, z);
        let var7 = (var6 >> 16 & 0xFF) as f32 / 255.0;
        let var8 = (var6 >> 8 & 0xFF) as f32 / 255.0;
        let var9 = (var6 & 0xFF) as f32 / 255.0;
        let var10 = self.should_render_face(id, x, y + 1, z, 1);
        let var11 = self.should_render_face(id, x, y - 1, z, 0);
        let var12 = [
            self.should_render_face(id, x, y, z - 1, 2),
            self.should_render_face(id, x, y, z + 1, 3),
            self.should_render_face(id, x - 1, y, z, 4),
            self.should_render_face(id, x + 1, y, z, 5),
        ];
        if !var10 && !var11 && !var12[0] && !var12[1] && !var12[2] && !var12[3] {
            return false;
        }
        let mut var13 = false;
        let var14 = 0.5f32;
        let var15 = 1.0f32;
        let var16 = 0.8f32;
        let var17 = 0.6f32;
        let var18 = 0.0;
        let var20 = 1.0;
        let var22 = material(id);
        let var23 = self.world.get_metadata(x, y, z);
        let mut var24 = self.liquid_height(x, y, z, var22) as f64;
        let mut var26 = self.liquid_height(x, y, z + 1, var22) as f64;
        let mut var28 = self.liquid_height(x + 1, y, z + 1, var22) as f64;
        let mut var30 = self.liquid_height(x + 1, y, z, var22) as f64;
        let var32 = 0.001f32 as f64;
        let (xd, yd, zd) = (x as f64, y as f64, z as f64);
        if self.render_face_always || var10 {
            var13 = true;
            let mut var34 = self.sprite(id, 1, var23);
            let var35 = self.flow_angle(x, y, z, var22) as f32;
            if var35 > -999.0 {
                var34 = self.sprite(id, 2, var23);
            }
            var24 -= var32;
            var26 -= var32;
            var28 -= var32;
            var30 -= var32;
            let (var36, var38, var40, var42, var44, var46, var48, var50);
            if var35 < -999.0 {
                var36 = var34.get_u(0.0) as f64;
                var44 = var34.get_v(0.0) as f64;
                var38 = var36;
                var46 = var34.get_v(16.0) as f64;
                var40 = var34.get_u(16.0) as f64;
                var48 = var46;
                var42 = var40;
                var50 = var44;
            } else {
                let var52 = mc_core::math_helper::sin(var35) * 0.25;
                let var53 = mc_core::math_helper::cos(var35) * 0.25;
                var36 = var34.get_u((8.0 + (-var53 - var52) * 16.0) as f64) as f64;
                var44 = var34.get_v((8.0 + (-var53 + var52) * 16.0) as f64) as f64;
                var38 = var34.get_u((8.0 + (-var53 + var52) * 16.0) as f64) as f64;
                var46 = var34.get_v((8.0 + (var53 + var52) * 16.0) as f64) as f64;
                var40 = var34.get_u((8.0 + (var53 + var52) * 16.0) as f64) as f64;
                var48 = var34.get_v((8.0 + (var53 - var52) * 16.0) as f64) as f64;
                var42 = var34.get_u((8.0 + (var53 - var52) * 16.0) as f64) as f64;
                var50 = var34.get_v((8.0 + (-var53 - var52) * 16.0) as f64) as f64;
            }
            let l = self.liquid_light_color(x, y, z);
            self.tess.brightness(l);
            let var62 = 1.0f32;
            self.tess.color_f3(var15 * var62 * var7, var15 * var62 * var8, var15 * var62 * var9);
            self.tess.vertex_uv(xd + 0.0, yd + var24, zd + 0.0, var36, var44);
            self.tess.vertex_uv(xd + 0.0, yd + var26, zd + 1.0, var38, var46);
            self.tess.vertex_uv(xd + 1.0, yd + var28, zd + 1.0, var40, var48);
            self.tess.vertex_uv(xd + 1.0, yd + var30, zd + 0.0, var42, var50);
        }
        if self.render_face_always || var11 {
            let l = self.liquid_light_color(x, y - 1, z);
            self.tess.brightness(l);
            let var57 = 1.0f32;
            self.tess.color_f3(var14 * var57, var14 * var57, var14 * var57);
            let s = self.sprite(id, 0, 0);
            self.tesselate_bottom_face(xd, yd + var32, zd, s);
            var13 = true;
        }
        for var58 in 0..4 {
            let mut var59 = x;
            let var60 = y;
            let mut var37 = z;
            if var58 == 0 {
                var37 -= 1;
            }
            if var58 == 1 {
                var37 += 1;
            }
            if var58 == 2 {
                var59 -= 1;
            }
            if var58 == 3 {
                var59 += 1;
            }
            let var61 = self.sprite(id, var58 + 2, var23);
            if self.render_face_always || var12[var58 as usize] {
                let (var39, var41, var43, var45, var47, var49);
                if var58 == 0 {
                    var39 = var24;
                    var41 = var30;
                    var43 = xd;
                    var47 = xd + 1.0;
                    var45 = zd + var32;
                    var49 = zd + var32;
                } else if var58 == 1 {
                    var39 = var28;
                    var41 = var26;
                    var43 = xd + 1.0;
                    var47 = xd;
                    var45 = zd + 1.0 - var32;
                    var49 = zd + 1.0 - var32;
                } else if var58 == 2 {
                    var39 = var26;
                    var41 = var24;
                    var43 = xd + var32;
                    var47 = xd + var32;
                    var45 = zd + 1.0;
                    var49 = zd;
                } else {
                    var39 = var30;
                    var41 = var28;
                    var43 = xd + 1.0 - var32;
                    var47 = xd + 1.0 - var32;
                    var45 = zd;
                    var49 = zd + 1.0;
                }
                var13 = true;
                let var51 = var61.get_u(0.0);
                let var63 = var61.get_u(8.0);
                let var64 = var61.get_v((1.0 - var39) * 16.0 * 0.5);
                let var65 = var61.get_v((1.0 - var41) * 16.0 * 0.5);
                let var55 = var61.get_v(8.0);
                let l = self.liquid_light_color(var59, var60, var37);
                self.tess.brightness(l);
                let mut var56 = 1.0f32;
                if var58 < 2 {
                    var56 *= var16;
                } else {
                    var56 *= var17;
                }
                self.tess.color_f3(var15 * var56 * var7, var15 * var56 * var8, var15 * var56 * var9);
                self.tess.vertex_uv(var43, yd + var39, var45, var51 as f64, var64 as f64);
                self.tess.vertex_uv(var47, yd + var41, var49, var63 as f64, var65 as f64);
                self.tess.vertex_uv(var47, yd + 0.0, var49, var63 as f64, var55 as f64);
                self.tess.vertex_uv(var43, yd + 0.0, var45, var51 as f64, var55 as f64);
            }
        }
        self.min_y = var18;
        self.max_y = var20;
        var13
    }

    /// `getLiquidHeight`, computed once per corner (and fluid) of the section when the fluid cache is on.
    fn liquid_height(&self, x: i32, y: i32, z: i32, liquid: Material) -> f32 {
        if let Some((f, i, kind)) = self.fluid_cache.as_ref().and_then(|f| Some((f, f.height_index(x, y, z)?, FluidCache::kind(liquid)?))) {
            let e = &f.heights(kind)[i];
            if e.set.get() {
                return e.height.get();
            }
            let v = self.liquid_height_direct(x, y, z, liquid);
            e.height.set(v);
            e.set.set(true);
            return v;
        }
        self.liquid_height_direct(x, y, z, liquid)
    }

    /// `getLiquidHeight`.
    fn liquid_height_direct(&self, x: i32, y: i32, z: i32, liquid: Material) -> f32 {
        let mut var5 = 0;
        let mut var6 = 0.0f32;
        for var7 in 0..4 {
            let var8 = x - (var7 & 1);
            let var9 = y;
            let var10 = z - (var7 >> 1 & 1);
            if self.material_at(var8, var9 + 1, var10) == liquid {
                return 1.0;
            }
            let var11 = self.material_at(var8, var9, var10);
            if var11 == liquid {
                let var12 = self.world.get_metadata(var8, var9, var10);
                if var12 >= 8 || var12 == 0 {
                    var6 += height_loss(var12) * 10.0;
                    var5 += 10;
                }
                var6 += height_loss(var12);
                var5 += 1;
            } else if !var11.props().solid {
                var6 += 1.0;
                var5 += 1;
            }
        }
        1.0 - var6 / var5 as f32
    }

    /// `LiquidBlock.getLiquidDepth`.
    fn liquid_depth(&self, x: i32, y: i32, z: i32, liquid: Material) -> i32 {
        if self.material_at(x, y, z) != liquid {
            return -1;
        }
        let mut var5 = self.world.get_metadata(x, y, z);
        if var5 >= 8 {
            var5 = 0;
        }
        var5
    }

    /// `LiquidBlock.isFaceSolid`.
    fn liquid_face_solid(&self, x: i32, y: i32, z: i32, face: i32, liquid: Material) -> bool {
        let var6 = self.material_at(x, y, z);
        if var6 == liquid {
            false
        } else if face == 1 {
            true
        } else if var6 == Material::Ice {
            false
        } else {
            var6.props().solid
        }
    }

    /// `LiquidBlock.getFlowAngle` through `getFlow` (`Vec3d.normalize` uses `MathHelper.sqrt`, a float).
    fn flow_angle(&self, x: i32, y: i32, z: i32, liquid: Material) -> f64 {
        let (mut vx, mut vy, mut vz) = (0.0f64, 0.0f64, 0.0f64);
        let var6 = self.liquid_depth(x, y, z, liquid);
        for var7 in 0..4 {
            let mut var8 = x;
            let var9 = y;
            let mut var10 = z;
            if var7 == 0 {
                var8 -= 1;
            }
            if var7 == 1 {
                var10 -= 1;
            }
            if var7 == 2 {
                var8 += 1;
            }
            if var7 == 3 {
                var10 += 1;
            }
            let mut var11 = self.liquid_depth(var8, var9, var10, liquid);
            if var11 < 0 {
                if !self.material_at(var8, var9, var10).props().blocks_movement {
                    var11 = self.liquid_depth(var8, var9 - 1, var10, liquid);
                    if var11 >= 0 {
                        let var12 = var11 - (var6 - 8);
                        vx += ((var8 - x) * var12) as f64;
                        vy += ((var9 - y) * var12) as f64;
                        vz += ((var10 - z) * var12) as f64;
                    }
                }
            } else if var11 >= 0 {
                let var15 = var11 - var6;
                vx += ((var8 - x) * var15) as f64;
                vy += ((var9 - y) * var15) as f64;
                vz += ((var10 - z) * var15) as f64;
            }
        }
        let normalize = |x: f64, y: f64, z: f64| -> (f64, f64, f64) {
            let var1 = ((x * x + y * y + z * z) as f32).sqrt() as f64;
            if var1 < 1.0E-4 { (0.0, 0.0, 0.0) } else { (x / var1, y / var1, z / var1) }
        };
        if self.world.get_metadata(x, y, z) >= 8 {
            let mut var13 = false;
            for (dx, dy, dz, face) in [(0, 0, -1, 2), (0, 0, 1, 3), (-1, 0, 0, 4), (1, 0, 0, 5), (0, 1, -1, 2), (0, 1, 1, 3), (-1, 1, 0, 4), (1, 1, 0, 5)] {
                if var13 || self.liquid_face_solid(x + dx, y + dy, z + dz, face, liquid) {
                    var13 = true;
                }
            }
            if var13 {
                let (nx, ny, nz) = normalize(vx, vy, vz);
                vx = nx;
                vy = ny + -6.0;
                vz = nz;
            }
        }
        let (fx, _fy, fz) = normalize(vx, vy, vz);
        if fx == 0.0 && fz == 0.0 {
            -1000.0
        } else {
            mc_jvm::strict_trig::atan2(fz, fx) - std::f64::consts::FRAC_PI_2
        }
    }

    // ---- cactus, fences, stairs, vines, ladders, rails

    fn tesselate_cactus_world(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let var5 = self.color_tint(id, x, y, z);
        let var6 = (var5 >> 16 & 0xFF) as f32 / 255.0;
        let var7 = (var5 >> 8 & 0xFF) as f32 / 255.0;
        let var8 = (var5 & 0xFF) as f32 / 255.0;
        self.tesselate_cactus(id, x, y, z, var6, var7, var8)
    }

    /// `tesselateCactus(block, x, y, z, r, g, b)`.
    fn tesselate_cactus(&mut self, id: i32, x: i32, y: i32, z: i32, r: f32, g: f32, b: f32) -> bool {
        let (var10, var11, var12, var13) = (0.5f32, 1.0f32, 0.8f32, 0.6f32);
        let var14 = var10 * r;
        let var15 = var11 * r;
        let var16 = var12 * r;
        let var17 = var13 * r;
        let var18 = var10 * g;
        let var19 = var11 * g;
        let var20 = var12 * g;
        let var21 = var13 * g;
        let var22 = var10 * b;
        let var23 = var11 * b;
        let var24 = var12 * b;
        let var25 = var13 * b;
        let var26 = 0.0625f32;
        let var27 = self.light_color(x, y, z);
        let (xd, yd, zd) = (x as f64, y as f64, z as f64);
        if self.render_face_always || self.should_render_face(id, x, y - 1, z, 0) {
            let l = if self.min_y > 0.0 { var27 } else { self.light_color(x, y - 1, z) };
            self.tess.brightness(l);
            self.tess.color_f3(var14, var18, var22);
            let s = self.sprite_world(id, x, y, z, 0);
            self.tesselate_bottom_face(xd, yd, zd, s);
        }
        if self.render_face_always || self.should_render_face(id, x, y + 1, z, 1) {
            let l = if self.max_y < 1.0 { var27 } else { self.light_color(x, y + 1, z) };
            self.tess.brightness(l);
            self.tess.color_f3(var15, var19, var23);
            let s = self.sprite_world(id, x, y, z, 1);
            self.tesselate_top_face(xd, yd, zd, s);
        }
        self.tess.brightness(var27);
        self.tess.color_f3(var16, var20, var24);
        self.tess.add_offset(0.0, 0.0, var26);
        let s = self.sprite_world(id, x, y, z, 2);
        self.tesselate_north_face(xd, yd, zd, s);
        self.tess.add_offset(0.0, 0.0, -var26);
        self.tess.add_offset(0.0, 0.0, -var26);
        let s = self.sprite_world(id, x, y, z, 3);
        self.tesselate_south_face(xd, yd, zd, s);
        self.tess.add_offset(0.0, 0.0, var26);
        self.tess.color_f3(var17, var21, var25);
        self.tess.add_offset(var26, 0.0, 0.0);
        let s = self.sprite_world(id, x, y, z, 4);
        self.tesselate_west_face(xd, yd, zd, s);
        self.tess.add_offset(-var26, 0.0, 0.0);
        self.tess.add_offset(-var26, 0.0, 0.0);
        let s = self.sprite_world(id, x, y, z, 5);
        self.tesselate_east_face(xd, yd, zd, s);
        self.tess.add_offset(var26, 0.0, 0.0);
        true
    }

    /// `FenceBlock.shouldConnectTo`.
    fn fence_connects(&self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let var5 = self.world.get_block(x, y, z);
        if var5 != id && var5 != 107 {
            match (info(var5), block::by_id(var5)) {
                (Some(r), Some(p)) => p.material.props().solid_blocking && r.is_cube && p.material != Material::Pumpkin,
                _ => false,
            }
        } else {
            true
        }
    }

    /// `tesselateFence`.
    fn tesselate_fence(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let mut var6 = 0.375f32;
        let mut var7 = 0.625f32;
        self.prepare_f(var6, 0.0, var6, var7, 1.0, var7);
        self.tesselate_block(id, x, y, z);
        let mut var8 = false;
        let mut var9 = false;
        if self.fence_connects(id, x - 1, y, z) || self.fence_connects(id, x + 1, y, z) {
            var8 = true;
        }
        if self.fence_connects(id, x, y, z - 1) || self.fence_connects(id, x, y, z + 1) {
            var9 = true;
        }
        let var10 = self.fence_connects(id, x - 1, y, z);
        let var11 = self.fence_connects(id, x + 1, y, z);
        let var12 = self.fence_connects(id, x, y, z - 1);
        let var13 = self.fence_connects(id, x, y, z + 1);
        if !var8 && !var9 {
            var8 = true;
        }
        var6 = 0.4375;
        var7 = 0.5625;
        let mut var14 = 0.75f32;
        let mut var15 = 0.9375f32;
        let var16 = if var10 { 0.0f32 } else { var6 };
        let var17 = if var11 { 1.0f32 } else { var7 };
        let var18 = if var12 { 0.0f32 } else { var6 };
        let var19 = if var13 { 1.0f32 } else { var7 };
        if var8 {
            self.prepare_f(var16, var14 as f64, var6, var17, var15 as f64, var7);
            self.tesselate_block(id, x, y, z);
        }
        if var9 {
            self.prepare_f(var6, var14 as f64, var18, var7, var15 as f64, var19);
            self.tesselate_block(id, x, y, z);
        }
        var14 = 0.375;
        var15 = 0.5625;
        if var8 {
            self.prepare_f(var16, var14 as f64, var6, var17, var15 as f64, var7);
            self.tesselate_block(id, x, y, z);
        }
        if var9 {
            self.prepare_f(var6, var14 as f64, var18, var7, var15 as f64, var19);
            self.tesselate_block(id, x, y, z);
        }
        true
    }

    /// `StairsBlock.isStair`.
    fn is_stair(id: i32) -> bool {
        id > 0 && info(id).is_some_and(|b| b.render_type == 10)
    }

    fn is_stair_same(&self, x: i32, y: i32, z: i32, meta: i32) -> bool {
        Self::is_stair(self.world.get_block(x, y, z)) && self.world.get_metadata(x, y, z) == meta
    }

    /// `tesselateStairs` with `StairsBlock.setBaseShapeForCollisions`, `isInnerStair`, `setStepShapeForCollisions`.
    fn tesselate_stairs(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let var5 = self.world.get_metadata(x, y, z);
        // setBaseShapeForCollisions
        if var5 & 4 != 0 {
            self.prepare(0.0, 0.5, 0.0, 1.0, 1.0, 1.0);
        } else {
            self.prepare(0.0, 0.0, 0.0, 1.0, 0.5, 1.0);
        }
        self.sync_block_shape(id);
        self.tesselate_block(id, x, y, z);
        // isInnerStair
        let var6 = var5 & 3;
        let (mut var7, mut var8) = (0.5f32, 1.0f32);
        if var5 & 4 != 0 {
            var7 = 0.0;
            var8 = 0.5;
        }
        let (mut var9, mut var10, mut var11, mut var12) = (0.0f32, 1.0f32, 0.0f32, 0.5f32);
        let mut var13 = true;
        let w = self.world;
        if var6 == 0 {
            var9 = 0.5;
            var12 = 1.0;
            let var14 = w.get_block(x + 1, y, z);
            let var15 = w.get_metadata(x + 1, y, z);
            if Self::is_stair(var14) && (var5 & 4) == (var15 & 4) {
                let var16 = var15 & 3;
                if var16 == 3 && !self.is_stair_same(x, y, z + 1, var5) {
                    var12 = 0.5;
                    var13 = false;
                } else if var16 == 2 && !self.is_stair_same(x, y, z - 1, var5) {
                    var11 = 0.5;
                    var13 = false;
                }
            }
        } else if var6 == 1 {
            var10 = 0.5;
            var12 = 1.0;
            let var17 = w.get_block(x - 1, y, z);
            let var20 = w.get_metadata(x - 1, y, z);
            if Self::is_stair(var17) && (var5 & 4) == (var20 & 4) {
                let var23 = var20 & 3;
                if var23 == 3 && !self.is_stair_same(x, y, z + 1, var5) {
                    var12 = 0.5;
                    var13 = false;
                } else if var23 == 2 && !self.is_stair_same(x, y, z - 1, var5) {
                    var11 = 0.5;
                    var13 = false;
                }
            }
        } else if var6 == 2 {
            var11 = 0.5;
            var12 = 1.0;
            let var18 = w.get_block(x, y, z + 1);
            let var21 = w.get_metadata(x, y, z + 1);
            if Self::is_stair(var18) && (var5 & 4) == (var21 & 4) {
                let var24 = var21 & 3;
                if var24 == 1 && !self.is_stair_same(x + 1, y, z, var5) {
                    var10 = 0.5;
                    var13 = false;
                } else if var24 == 0 && !self.is_stair_same(x - 1, y, z, var5) {
                    var9 = 0.5;
                    var13 = false;
                }
            }
        } else if var6 == 3 {
            let var19 = w.get_block(x, y, z - 1);
            let var22 = w.get_metadata(x, y, z - 1);
            if Self::is_stair(var19) && (var5 & 4) == (var22 & 4) {
                let var25 = var22 & 3;
                if var25 == 1 && !self.is_stair_same(x + 1, y, z, var5) {
                    var10 = 0.5;
                    var13 = false;
                } else if var25 == 0 && !self.is_stair_same(x - 1, y, z, var5) {
                    var9 = 0.5;
                    var13 = false;
                }
            }
        }
        self.prepare_f(var9, var7 as f64, var11, var10, var8 as f64, var12);
        self.sync_block_shape(id);
        self.tesselate_block(id, x, y, z);
        if var13 {
            // setStepShapeForCollisions
            let (mut var9, mut var10, mut var11, mut var12) = (0.0f32, 0.5f32, 0.5f32, 1.0f32);
            let mut var13 = false;
            if var6 == 0 {
                let var14 = w.get_block(x - 1, y, z);
                let var15 = w.get_metadata(x - 1, y, z);
                if Self::is_stair(var14) && (var5 & 4) == (var15 & 4) {
                    let var16 = var15 & 3;
                    if var16 == 3 && !self.is_stair_same(x, y, z - 1, var5) {
                        var11 = 0.0;
                        var12 = 0.5;
                        var13 = true;
                    } else if var16 == 2 && !self.is_stair_same(x, y, z + 1, var5) {
                        var11 = 0.5;
                        var12 = 1.0;
                        var13 = true;
                    }
                }
            } else if var6 == 1 {
                let var17 = w.get_block(x + 1, y, z);
                let var20 = w.get_metadata(x + 1, y, z);
                if Self::is_stair(var17) && (var5 & 4) == (var20 & 4) {
                    var9 = 0.5;
                    var10 = 1.0;
                    let var23 = var20 & 3;
                    if var23 == 3 && !self.is_stair_same(x, y, z - 1, var5) {
                        var11 = 0.0;
                        var12 = 0.5;
                        var13 = true;
                    } else if var23 == 2 && !self.is_stair_same(x, y, z + 1, var5) {
                        var11 = 0.5;
                        var12 = 1.0;
                        var13 = true;
                    }
                }
            } else if var6 == 2 {
                let var18 = w.get_block(x, y, z - 1);
                let var21 = w.get_metadata(x, y, z - 1);
                if Self::is_stair(var18) && (var5 & 4) == (var21 & 4) {
                    var11 = 0.0;
                    var12 = 0.5;
                    let var24 = var21 & 3;
                    if var24 == 1 && !self.is_stair_same(x - 1, y, z, var5) {
                        var13 = true;
                    } else if var24 == 0 && !self.is_stair_same(x + 1, y, z, var5) {
                        var9 = 0.5;
                        var10 = 1.0;
                        var13 = true;
                    }
                }
            } else if var6 == 3 {
                let var19 = w.get_block(x, y, z + 1);
                let var22 = w.get_metadata(x, y, z + 1);
                if Self::is_stair(var19) && (var5 & 4) == (var22 & 4) {
                    let var25 = var22 & 3;
                    if var25 == 1 && !self.is_stair_same(x - 1, y, z, var5) {
                        var13 = true;
                    } else if var25 == 0 && !self.is_stair_same(x + 1, y, z, var5) {
                        var9 = 0.5;
                        var10 = 1.0;
                        var13 = true;
                    }
                }
            }
            if var13 {
                self.prepare_f(var9, var7 as f64, var11, var10, var8 as f64, var12);
                self.sync_block_shape(id);
                self.tesselate_block(id, x, y, z);
            }
        }
        true
    }

    /// `tesselateVine`.
    fn tesselate_vine(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let var6 = self.forced_or(self.sprite(id, 0, 0));
        let var7 = 1.0f32;
        let l = self.light_color(x, y, z);
        self.tess.brightness(l);
        let var8 = self.color_tint(id, x, y, z);
        let var9 = (var8 >> 16 & 0xFF) as f32 / 255.0;
        let var10 = (var8 >> 8 & 0xFF) as f32 / 255.0;
        let var11 = (var8 & 0xFF) as f32 / 255.0;
        self.tess.color_f3(var7 * var9, var7 * var10, var7 * var11);
        let var19 = var6.u_min() as f64;
        let var20 = var6.v_min() as f64;
        let var12 = var6.u_max() as f64;
        let var14 = var6.v_max() as f64;
        let var16 = 0.05f32 as f64;
        let var18 = self.world.get_metadata(x, y, z);
        let (xd, yd, zd) = (x as f64, y as f64, z as f64);
        let solid_above = self.is_solid_block(x, y + 1, z);
        let t = &mut self.tess;
        if var18 & 2 != 0 {
            t.vertex_uv(xd + var16, yd + 1.0, zd + 1.0, var19, var20);
            t.vertex_uv(xd + var16, yd + 0.0, zd + 1.0, var19, var14);
            t.vertex_uv(xd + var16, yd + 0.0, zd + 0.0, var12, var14);
            t.vertex_uv(xd + var16, yd + 1.0, zd + 0.0, var12, var20);
            t.vertex_uv(xd + var16, yd + 1.0, zd + 0.0, var12, var20);
            t.vertex_uv(xd + var16, yd + 0.0, zd + 0.0, var12, var14);
            t.vertex_uv(xd + var16, yd + 0.0, zd + 1.0, var19, var14);
            t.vertex_uv(xd + var16, yd + 1.0, zd + 1.0, var19, var20);
        }
        if var18 & 8 != 0 {
            t.vertex_uv(xd + 1.0 - var16, yd + 0.0, zd + 1.0, var12, var14);
            t.vertex_uv(xd + 1.0 - var16, yd + 1.0, zd + 1.0, var12, var20);
            t.vertex_uv(xd + 1.0 - var16, yd + 1.0, zd + 0.0, var19, var20);
            t.vertex_uv(xd + 1.0 - var16, yd + 0.0, zd + 0.0, var19, var14);
            t.vertex_uv(xd + 1.0 - var16, yd + 0.0, zd + 0.0, var19, var14);
            t.vertex_uv(xd + 1.0 - var16, yd + 1.0, zd + 0.0, var19, var20);
            t.vertex_uv(xd + 1.0 - var16, yd + 1.0, zd + 1.0, var12, var20);
            t.vertex_uv(xd + 1.0 - var16, yd + 0.0, zd + 1.0, var12, var14);
        }
        if var18 & 4 != 0 {
            t.vertex_uv(xd + 1.0, yd + 0.0, zd + var16, var12, var14);
            t.vertex_uv(xd + 1.0, yd + 1.0, zd + var16, var12, var20);
            t.vertex_uv(xd + 0.0, yd + 1.0, zd + var16, var19, var20);
            t.vertex_uv(xd + 0.0, yd + 0.0, zd + var16, var19, var14);
            t.vertex_uv(xd + 0.0, yd + 0.0, zd + var16, var19, var14);
            t.vertex_uv(xd + 0.0, yd + 1.0, zd + var16, var19, var20);
            t.vertex_uv(xd + 1.0, yd + 1.0, zd + var16, var12, var20);
            t.vertex_uv(xd + 1.0, yd + 0.0, zd + var16, var12, var14);
        }
        if var18 & 1 != 0 {
            t.vertex_uv(xd + 1.0, yd + 1.0, zd + 1.0 - var16, var19, var20);
            t.vertex_uv(xd + 1.0, yd + 0.0, zd + 1.0 - var16, var19, var14);
            t.vertex_uv(xd + 0.0, yd + 0.0, zd + 1.0 - var16, var12, var14);
            t.vertex_uv(xd + 0.0, yd + 1.0, zd + 1.0 - var16, var12, var20);
            t.vertex_uv(xd + 0.0, yd + 1.0, zd + 1.0 - var16, var12, var20);
            t.vertex_uv(xd + 0.0, yd + 0.0, zd + 1.0 - var16, var12, var14);
            t.vertex_uv(xd + 1.0, yd + 0.0, zd + 1.0 - var16, var19, var14);
            t.vertex_uv(xd + 1.0, yd + 1.0, zd + 1.0 - var16, var19, var20);
        }
        if solid_above {
            t.vertex_uv(xd + 1.0, yd + 1.0 - var16, zd + 0.0, var19, var20);
            t.vertex_uv(xd + 1.0, yd + 1.0 - var16, zd + 1.0, var19, var14);
            t.vertex_uv(xd + 0.0, yd + 1.0 - var16, zd + 1.0, var12, var14);
            t.vertex_uv(xd + 0.0, yd + 1.0 - var16, zd + 0.0, var12, var20);
        }
        true
    }

    /// `tesselateLadder`.
    fn tesselate_ladder(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let var6 = self.forced_or(self.sprite(id, 0, 0));
        let l = self.light_color(x, y, z);
        self.tess.brightness(l);
        let var7 = 1.0f32;
        self.tess.color_f3(var7, var7, var7);
        let var20 = var6.u_min() as f64;
        let var9 = var6.v_min() as f64;
        let var11 = var6.u_max() as f64;
        let var13 = var6.v_max() as f64;
        let var15 = self.world.get_metadata(x, y, z);
        let var16 = 0.0;
        let var18 = 0.05f32 as f64;
        let (xd, yd, zd) = (x as f64, y as f64, z as f64);
        let t = &mut self.tess;
        if var15 == 5 {
            t.vertex_uv(xd + var18, yd + 1.0 + var16, zd + 1.0 + var16, var20, var9);
            t.vertex_uv(xd + var18, yd + 0.0 - var16, zd + 1.0 + var16, var20, var13);
            t.vertex_uv(xd + var18, yd + 0.0 - var16, zd + 0.0 - var16, var11, var13);
            t.vertex_uv(xd + var18, yd + 1.0 + var16, zd + 0.0 - var16, var11, var9);
        }
        if var15 == 4 {
            t.vertex_uv(xd + 1.0 - var18, yd + 0.0 - var16, zd + 1.0 + var16, var11, var13);
            t.vertex_uv(xd + 1.0 - var18, yd + 1.0 + var16, zd + 1.0 + var16, var11, var9);
            t.vertex_uv(xd + 1.0 - var18, yd + 1.0 + var16, zd + 0.0 - var16, var20, var9);
            t.vertex_uv(xd + 1.0 - var18, yd + 0.0 - var16, zd + 0.0 - var16, var20, var13);
        }
        if var15 == 3 {
            t.vertex_uv(xd + 1.0 + var16, yd + 0.0 - var16, zd + var18, var11, var13);
            t.vertex_uv(xd + 1.0 + var16, yd + 1.0 + var16, zd + var18, var11, var9);
            t.vertex_uv(xd + 0.0 - var16, yd + 1.0 + var16, zd + var18, var20, var9);
            t.vertex_uv(xd + 0.0 - var16, yd + 0.0 - var16, zd + var18, var20, var13);
        }
        if var15 == 2 {
            t.vertex_uv(xd + 1.0 + var16, yd + 1.0 + var16, zd + 1.0 - var18, var20, var9);
            t.vertex_uv(xd + 1.0 + var16, yd + 0.0 - var16, zd + 1.0 - var18, var20, var13);
            t.vertex_uv(xd + 0.0 - var16, yd + 0.0 - var16, zd + 1.0 - var18, var11, var13);
            t.vertex_uv(xd + 0.0 - var16, yd + 1.0 + var16, zd + 1.0 - var18, var11, var9);
        }
        true
    }

    /// `tesselateRail`.
    fn tesselate_rail(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let mut var6 = self.world.get_metadata(x, y, z);
        let var7 = self.forced_or(self.sprite(id, 0, var6));
        // AbstractRailBlock.isAlwaysStraight: every rail but the plain one
        if id != 66 {
            var6 &= 7;
        }
        let l = self.light_color(x, y, z);
        self.tess.brightness(l);
        self.tess.color_f3(1.0, 1.0, 1.0);
        let var8 = var7.u_min() as f64;
        let var10 = var7.v_min() as f64;
        let var12 = var7.u_max() as f64;
        let var14 = var7.v_max() as f64;
        let var16 = 0.0625;
        let (xd, yd, zd) = (x as f64, y as f64, z as f64);
        let mut var18 = xd + 1.0;
        let mut var20 = xd + 1.0;
        let mut var22 = xd + 0.0;
        let mut var24 = xd + 0.0;
        let mut var26 = zd + 0.0;
        let mut var28 = zd + 1.0;
        let mut var30 = zd + 1.0;
        let mut var32 = zd + 0.0;
        let mut var34 = yd + var16;
        let mut var36 = yd + var16;
        let mut var38 = yd + var16;
        let mut var40 = yd + var16;
        if var6 == 1 || var6 == 2 || var6 == 3 || var6 == 7 {
            var18 = xd + 1.0;
            var24 = xd + 1.0;
            var20 = xd + 0.0;
            var22 = xd + 0.0;
            var26 = zd + 1.0;
            var28 = zd + 1.0;
            var30 = zd + 0.0;
            var32 = zd + 0.0;
        } else if var6 == 8 {
            var18 = xd + 0.0;
            var20 = xd + 0.0;
            var22 = xd + 1.0;
            var24 = xd + 1.0;
            var26 = zd + 1.0;
            var32 = zd + 1.0;
            var28 = zd + 0.0;
            var30 = zd + 0.0;
        } else if var6 == 9 {
            var18 = xd + 0.0;
            var24 = xd + 0.0;
            var20 = xd + 1.0;
            var22 = xd + 1.0;
            var26 = zd + 0.0;
            var28 = zd + 0.0;
            var30 = zd + 1.0;
            var32 = zd + 1.0;
        }
        if var6 == 2 || var6 == 4 {
            var34 += 1.0;
            var40 += 1.0;
        } else if var6 == 3 || var6 == 5 {
            var36 += 1.0;
            var38 += 1.0;
        }
        let t = &mut self.tess;
        t.vertex_uv(var18, var34, var26, var12, var10);
        t.vertex_uv(var20, var36, var28, var12, var14);
        t.vertex_uv(var22, var38, var30, var8, var14);
        t.vertex_uv(var24, var40, var32, var8, var10);
        t.vertex_uv(var24, var40, var32, var8, var10);
        t.vertex_uv(var22, var38, var30, var8, var14);
        t.vertex_uv(var20, var36, var28, var12, var14);
        t.vertex_uv(var18, var34, var26, var12, var10);
        true
    }
}

/// `LiquidBlock.getHeightLoss`.
pub fn height_loss(mut state: i32) -> f32 {
    if state >= 8 {
        state = 0;
    }
    (state + 1) as f32 / 9.0
}

#[cfg(test)]
mod piston_sprite_tests {
    use super::*;

    /// `PistonHeadBlock.getSprite` with no forced sprite: the front face shows the sticky top when metadata bit 8 is set, the normal
    /// top otherwise (the moving head of a retracting piston is drawn this way when it is the short head, `progress < 0.5`).
    #[test]
    fn a_plain_piston_head_has_the_normal_top_and_a_sticky_one_the_sticky_top() {
        let front = 1; // facing up: the front face is 1
        assert_eq!(info(34).and_then(|b| b.sprite(front, 1)), Some("piston_top_normal"));
        assert_eq!(info(34).and_then(|b| b.sprite(front, 1 | 8)), Some("piston_top_sticky"));
    }

    /// The moving base's top (`PistonBaseBlock.getTopSprite`, the head's forced sprite): the sticky base 29 has the sticky top, the
    /// plain base 33 the normal one. The retracting regular piston's head must not carry the sticky texture.
    #[test]
    fn the_moving_base_top_follows_the_base_stickiness() {
        assert_eq!(crate::block_entity_render::piston_top_sprite_name(29), "piston_top_sticky");
        assert_eq!(crate::block_entity_render::piston_top_sprite_name(33), "piston_top_normal");
    }
}


/// VK-S: the slab shading fix reads the light under a hanging half block, and only there.
#[cfg(test)]
mod buried_tests;
#[cfg(test)]
mod unknown_tests;
#[cfg(test)]
mod bell_tests;
#[cfg(test)]
mod edge_biome_tests;

/// CULL-FACES: the faces on the wall of a cell that look into a solid neighbour.
#[cfg(test)]
mod face_cull_tests;

#[cfg(test)]
mod slab_shading_tests {
    use super::*;
    use std::collections::HashMap;

    /// A world of a few cells: block ids, metadata and (sky, block) light; every other cell is air with no light. The light a cell holds is
    /// what the view returns for it (a slab among rock holds 0, as in the chunk data the vanilla game sends).
    #[derive(Default)]
    struct Cells {
        blocks: HashMap<(i32, i32, i32), (i32, i32)>,
        light: HashMap<(i32, i32, i32), (i32, i32)>,
        /// Biome id by column; plains elsewhere.
        biomes: HashMap<(i32, i32), i32>,
        /// WG-E2: the band biome id of the 4x4x4 cell holding a block, by the cell's (x >> 2, y >> 2, z >> 2).
        bands: HashMap<(i32, i32, i32), u8>,
    }

    impl BlockView for Cells {
        fn get_block(&self, x: i32, y: i32, z: i32) -> i32 {
            self.blocks.get(&(x, y, z)).map_or(0, |b| b.0)
        }
        fn get_metadata(&self, x: i32, y: i32, z: i32) -> i32 {
            self.blocks.get(&(x, y, z)).map_or(0, |b| b.1)
        }
        fn comparator_output(&self, _: i32, _: i32, _: i32) -> i32 {
            0
        }
        fn light_color(&self, x: i32, y: i32, z: i32, block_light: i32) -> i32 {
            let (sky, blk) = self.light.get(&(x, y, z)).copied().unwrap_or((0, 0));
            sky << 20 | blk.max(block_light) << 4
        }
        fn biome(&self, x: i32, z: i32) -> &'static Biome {
            // (as the client world reads a column's biome byte: a custom surface biome resolves through the definitions the server sent)
            mc_core::client_bands::biome_of(self.biomes.get(&(x, z)).copied().unwrap_or(1) as u8)
        }
        fn band_cell(&self, x: i32, y: i32, z: i32) -> Option<u8> {
            self.bands.get(&(x >> 2, y >> 2, z >> 2)).copied()
        }
        fn band_cells_near(&self, cx: i32, sy: i32, cz: i32) -> bool {
            self.bands.keys().any(|&(x, y, z)| ((x >> 2) - cx).abs() <= 1 && (y >> 2) == sy && ((z >> 2) - cz).abs() <= 1)
        }
        fn raw_brightness(&self, x: i32, y: i32, z: i32) -> i32 {
            let (sky, blk) = self.light.get(&(x, y, z)).copied().unwrap_or((0, 0));
            sky.max(blk)
        }
    }

    fn atlas() -> Atlas {
        Atlas::test_atlas(8, 8, vec![Sprite::test_sprite("missingno", 0, 0, 4)])
    }

    fn colors() -> Colormaps {
        Colormaps { grass: vec![0xFFFFFF; 65536], foliage: vec![0xFFFFFF; 65536] }
    }

    /// Cobblestone at (5, 7, 5); a half block `slab` (id, metadata) at (5, 7, 6) in front of its south face; the cell under the slab holds
    /// sky 3 and block light 12 (everything else is dark, the slab's own cell included).
    fn corner(slab: (i32, i32)) -> Cells {
        let mut w = Cells::default();
        w.blocks.insert((5, 7, 5), (4, 0));
        w.blocks.insert((5, 7, 6), slab);
        w.light.insert((5, 6, 6), (3, 12));
        w
    }

    fn renderer<'a>(w: &'a Cells, a: &'a Atlas, c: &'a Colormaps, fix: bool) -> BlockRenderer<'a, Cells> {
        let mut r = BlockRenderer::new(w, a, c, true, 2);
        r.slab_fix = fix;
        r
    }

    /// The vertices of the cobblestone's faces.
    fn wall(w: &Cells, fix: bool) -> Vec<u32> {
        let (a, c) = (atlas(), colors());
        let mut r = renderer(w, &a, &c, fix);
        r.tess.begin();
        assert!(r.tesselate_in_world(4, 5, 7, 5));
        r.tess.take().data
    }

    #[test]
    fn a_hanging_half_block_is_a_top_slab_or_an_upside_down_stair() {
        let (a, c) = (atlas(), colors());
        for (block, hangs) in [((44, 8), true), ((126, 9), true), ((44, 0), false), ((126, 7), false), ((43, 8), false), ((125, 8), false), ((1, 8), false)] {
            let w = corner(block);
            assert_eq!(renderer(&w, &a, &c, true).hangs_from_above(5, 7, 6), hangs, "{block:?}");
        }
        for id in [53, 67, 108, 109, 114, 128, 134, 135, 136, 156] {
            for meta in 0..8 {
                let w = corner((id, meta));
                assert_eq!(renderer(&w, &a, &c, true).hangs_from_above(5, 7, 6), meta & 4 != 0, "stair {id} metadata {meta}");
            }
        }
    }

    #[test]
    fn the_light_of_a_top_slab_cell_takes_the_open_half_under_it_with_the_fix_only() {
        let (a, c) = (atlas(), colors());
        for slab in [(44, 8), (126, 8), (53, 4), (67, 7)] {
            let w = corner(slab);
            // vanilla: the cell holds nothing; the fix: the larger of each light type of the cell and the one under it
            assert_eq!(renderer(&w, &a, &c, false).light_color(5, 7, 6), 0, "{slab:?}");
            assert_eq!(renderer(&w, &a, &c, true).light_color(5, 7, 6), 3 << 20 | 12 << 4, "{slab:?}");
        }
        // per type: a brighter sky light in the slab's own cell and a brighter block light under it
        let mut w = corner((44, 8));
        w.light.insert((5, 7, 6), (9, 2));
        assert_eq!(renderer(&w, &a, &c, true).light_color(5, 7, 6), 9 << 20 | 12 << 4);
        assert_eq!(renderer(&w, &a, &c, false).light_color(5, 7, 6), 9 << 20 | 2 << 4);
        // the cell under the slab holds a light source: its own emission counts there as it does for any cell
        let mut w = corner((126, 8));
        w.light.remove(&(5, 6, 6));
        w.blocks.insert((5, 6, 6), (50, 5));
        assert_eq!(renderer(&w, &a, &c, true).light_color(5, 7, 6), 14 << 4);
    }

    #[test]
    fn every_other_cell_reads_exactly_as_vanilla_does() {
        let (a, c) = (atlas(), colors());
        for slab in [(44, 0), (126, 1), (43, 8), (53, 0), (53, 3), (67, 2), (1, 0), (0, 0)] {
            let w = corner(slab);
            for fix in [false, true] {
                let r = renderer(&w, &a, &c, fix);
                assert_eq!(r.light_color(5, 7, 6), 0, "{slab:?} fix {fix}");
                assert_eq!(r.light_color(5, 6, 6), 3 << 20 | 12 << 4, "the lit cell itself");
                assert_eq!(r.light_color(5, 7, 5), 0, "rock");
            }
        }
    }

    const LIT: i32 = 7 << 20 | 3 << 4;

    /// A stair `(id, meta)` at (5, 7, 6) alone in the dark, `neighbour` (id, meta) in the cell one step `(dx, dy, dz)` away holding light `LIT`.
    fn stair_beside(stair: (i32, i32), (dx, dy, dz): (i32, i32, i32), neighbour: (i32, i32)) -> Cells {
        let mut w = Cells::default();
        w.blocks.insert((5, 7, 6), stair);
        w.blocks.insert((5 + dx, 7 + dy, 6 + dz), neighbour);
        w.light.insert((5 + dx, 7 + dy, 6 + dz), (7, 3));
        w
    }

    const DIRS: [(i32, i32, i32); 6] = [(0, 1, 0), (0, -1, 0), (1, 0, 0), (-1, 0, 0), (0, 0, 1), (0, 0, -1)];

    /// PT9-STAIRS: the step of a stair's back, per facing (metadata 0 east, 1 west, 2 south, 3 north).
    #[test]
    fn the_back_of_a_stair_is_the_side_of_its_step() {
        assert_eq!([0, 1, 2, 3, 4, 5, 6, 7].map(stair_back), [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 0), (-1, 0), (0, 1), (0, -1)]);
    }

    /// PT9-STAIRS: with the fix, a stair takes the light of a slab or stair in each of its open directions (the side its half slab leaves free, its
    /// front and its flanks), not through its back or through the side of its half slab; every facing, upside down or not, every id of a stair.
    #[test]
    fn a_stair_takes_the_light_of_a_half_block_in_its_open_directions_only() {
        let (a, c) = (atlas(), colors());
        for id in [53, 109, 134] {
            for meta in 0..8 {
                let (back, vertical) = (stair_back(meta), if meta & 4 != 0 { -1 } else { 1 });
                for d in DIRS {
                    for beside in [(44, 0), (126, 8), (53, 2), (109, 5)] {
                        let open = (d.0, d.2) != back && (d.1 == 0 || d.1 == vertical);
                        let w = stair_beside((id, meta), d, beside);
                        let want = if open { LIT } else { 0 };
                        assert_eq!(renderer(&w, &a, &c, true).light_color(5, 7, 6), want, "stair {id}/{meta} beside {beside:?} at {d:?}");
                        // vanilla's light (and the fix off) reads the cell's own value alone in this view: nothing
                        assert_eq!(renderer(&w, &a, &c, false).light_color(5, 7, 6), 0, "off: stair {id}/{meta} beside {beside:?} at {d:?}");
                    }
                }
            }
        }
    }

    /// PT9-STAIRS: only a half block passes its light on; a stair reads its neighbours one step deep (the neighbour's own rule is not run again), slabs
    /// read as before, and the stair's own light stays when nothing beside it is a half block.
    #[test]
    fn only_half_blocks_pass_light_on_and_only_one_step_and_slabs_are_unchanged() {
        let (a, c) = (atlas(), colors());
        // a full block or a lit air cell beside the stair: nothing is added (the view's own value of the cell is all that is read)
        for d in DIRS {
            for beside in [(4, 0), (1, 0), (0, 0), (53, 0)] {
                let mut w = stair_beside((109, 0), d, beside);
                w.blocks.remove(&(5, 7, 6));
                w.blocks.insert((5, 7, 6), (109, 0));
                let got = renderer(&w, &a, &c, true).light_color(5, 7, 6);
                let half = beside.0 == 53;
                let open = (d.0, d.2) != (1, 0) && (d.1 == 0 || d.1 == 1);
                assert_eq!(got, if half && open { LIT } else { 0 }, "{beside:?} at {d:?}");
            }
        }
        // two steps: stair X (5,7,6), stair N1 east-ward (5,7,7) (a flank of X facing east... metadata 0: back +x), a lit slab N2 behind N1
        let mut w = Cells::default();
        w.blocks.insert((5, 7, 6), (109, 0));
        w.blocks.insert((5, 7, 7), (109, 0));
        w.blocks.insert((5, 7, 8), (44, 0));
        w.light.insert((5, 7, 8), (7, 3));
        let r = renderer(&w, &a, &c, true);
        assert_eq!(r.light_color(5, 7, 7), LIT, "the nearer stair takes the slab's light");
        assert_eq!(r.light_color(5, 7, 6), 0, "the farther one does not (one step only)");
        // slabs: a top slab beside a lit stair or slab reads what it read before (its own cell and the one under it)
        for beside in [(44, 0), (53, 3), (109, 4)] {
            for d in DIRS {
                let w = stair_beside((44, 8), d, beside);
                let got = renderer(&w, &a, &c, true).light_color(5, 7, 6);
                assert_eq!(got, if d == (0, -1, 0) { LIT } else { 0 }, "top slab, {beside:?} at {d:?}");
            }
        }
    }

    #[test]
    fn the_wall_beside_a_top_slab_is_lit_only_with_the_fix_and_a_bottom_slab_changes_nothing() {
        let top = corner((44, 8));
        let (off, on) = (wall(&top, false), wall(&top, true));
        assert!(!off.is_empty() && off.len() == on.len());
        assert_ne!(off, on, "the fix lights the faces the dark slab cell made black");
        let bottom = corner((44, 0));
        assert_eq!(wall(&bottom, false), wall(&bottom, true), "a bottom slab: nothing differs");
        // a game without the option draws vanilla's light
        let (a, c) = (atlas(), colors());
        let w = corner((44, 8));
        assert!(!BlockRenderer::new(&w, &a, &c, true, 2).slab_fix, "off by default");
        // and a wall away from any hanging half block is the same with both
        let mut far = Cells::default();
        far.blocks.insert((5, 7, 5), (4, 0));
        far.light.insert((5, 6, 6), (3, 12));
        assert_eq!(wall(&far, false), wall(&far, true));
    }

    /// SOD-2: the cache of light and ambient-occlusion inputs answers every cell as the direct computation does, in and outside its window, read in any
    /// order and more than once, in worlds full of slabs, stairs, farmland and other blocks the neighbour rules name, with the slab shading fix on and off.
    #[test]
    fn the_light_cache_gives_what_the_direct_computation_gives() {
        const IDS: [i32; 16] = [0, 0, 1, 1, 20, 18, 44, 44, 126, 53, 67, 108, 60, 134, 9, 78];
        let (a, c) = (atlas(), colors());
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut next = move |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n) as i32
        };
        let mut checked = 0;
        for world in 0..40 {
            let mut w = Cells::default();
            for x in -6..22 {
                for y in -6..22 {
                    for z in -6..22 {
                        if next(3) > 0 {
                            let id = IDS[next(IDS.len() as u64) as usize];
                            if id != 0 {
                                w.blocks.insert((x, y, z), (id, next(16)));
                            }
                        }
                        if next(2) == 0 {
                            w.light.insert((x, y, z), (next(16), next(16)));
                        }
                    }
                }
            }
            let origin = (next(3) - 1, next(3) - 1, next(3) - 1);
            for fix in [false, true] {
                let direct = renderer(&w, &a, &c, fix);
                let mut cached = renderer(&w, &a, &c, fix);
                cached.light_cache = Some(LightCache {
                    x0: origin.0 - LightCache::MARGIN,
                    y0: origin.1 - LightCache::MARGIN,
                    z0: origin.2 - LightCache::MARGIN,
                    cells: std::cell::OnceCell::new(),
                });
                for _ in 0..4000 {
                    let (x, y, z) = (next(26) - 5, next(26) - 5, next(26) - 5);
                    match next(3) {
                        0 => assert_eq!(cached.light_color(x, y, z), direct.light_color(x, y, z), "light {x} {y} {z} world {world} fix {fix}"),
                        1 => assert_eq!(cached.ao_light(x, y, z).to_bits(), direct.ao_light(x, y, z).to_bits(), "ao {x} {y} {z} world {world} fix {fix}"),
                        _ => {
                            let (s, d) = (cached.sample(x, y, z), direct.sample(x, y, z));
                            assert_eq!((s.light, s.ao.to_bits()), (d.light, d.ao.to_bits()), "sample {x} {y} {z} world {world} fix {fix}");
                        }
                    }
                    checked += 1;
                }
            }
        }
        assert_eq!(checked, 40 * 2 * 4000);
        // the window is the section widened by the margin
        let w = Cells::default();
        let mut r = renderer(&w, &a, &c, false);
        r.light_cache = Some(LightCache { x0: -2, y0: -2, z0: -2, cells: std::cell::OnceCell::new() });
        let cache = r.light_cache.as_ref().unwrap();
        assert!(cache.entry(-2, -2, -2).is_some() && cache.entry(17, 17, 17).is_some());
        assert!(cache.entry(-3, 0, 0).is_none() && cache.entry(0, 18, 0).is_none() && cache.entry(0, 0, 18).is_none());
    }
    fn band(id: u8, grass: u32, foliage: u32, water: u32) -> (u8, mc_core::client_bands::ClientBand) {
        (id, mc_core::client_bands::ClientBand { biome: Biome::custom_raw(i32::from(id), "Test Band", 0.0, 0.3, 1, 1, true, true), grass, foliage, water, sky: 0, fog: 0 })
    }

    /// WG-E2: a grass block, leaves and water in a band biome cell take the band's colours at their own y; the same column below the band keeps
    /// the column biome's; a section no cell reaches takes the untouched vanilla path (its colour is the column's).
    #[test]
    fn band_biome_cells_tint_grass_foliage_and_water_at_the_blocks_y() {
        let _lock = mc_core::client_bands::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        mc_core::client_bands::set(vec![band(201, 0x112233, 0x445566, 0x778899)]);
        let (a, c) = (atlas(), Colormaps { grass: vec![0x336699; 65536], foliage: vec![0x996633; 65536] });
        let mut w = Cells::default();
        // the cells of y 192..208 over x, z 0..64 are the band; the section above and below hold none
        for cx in -2..20 {
            for cz in -2..20 {
                for cy in 48..52 {
                    w.bands.insert((cx, cy, cz), 201);
                }
            }
        }
        let mut r = renderer(&w, &a, &c, false);
        r.biome_blend = 1;
        let (grass, foliage, water) = ((0x112233), (0x445566), (0x778899));
        assert_eq!(r.color_tint(2, 8, 200, 8), grass, "grass in the band");
        assert_eq!(r.color_tint(18, 8, 200, 8), foliage, "oak leaves in the band");
        assert_eq!(r.color_tint(9, 8, 200, 8), water, "water in the band");
        // below the band: the plains' colour from the colormap, as before
        assert_eq!(r.color_tint(2, 8, 100, 8), 0x336699);
        assert_eq!(r.color_tint(18, 8, 100, 8), 0x996633);
        assert_eq!(r.color_tint(9, 8, 100, 8), 0xFFFFFF);
        // an undefined id reads as the column biome
        mc_core::client_bands::set(Vec::new());
        assert_eq!(r.color_tint(2, 8, 200, 8), 0x336699, "no definition: the column biome");
        // tall grass takes its own column in vanilla's 3 x 3 mode; at the band's lower edge a grass block averages bands and column cells
        mc_core::client_bands::set(vec![band(201, 0x112233, 0x445566, 0x778899)]);
        w.blocks.insert((8, 200, 8), (31, 1));
        let mut r = renderer(&w, &a, &c, false);
        r.biome_blend = 1;
        assert_eq!(r.color_tint(31, 8, 200, 8), grass);
        let mut edge = Cells::default();
        edge.bands.insert((2, 50, 2), 201);
        let mut r = renderer(&edge, &a, &c, false);
        r.biome_blend = 1;
        // the cell (x 8..12, z 8..12) is the band: a block at (8, 8) averages the 4 columns of its 3 x 3 that are in it and 5 that are not
        let avg = r.color_tint(2, 8, 200, 8);
        let (band_c, col_c) = (0x112233i32, 0x336699i32);
        let want = |s: u32| ((((band_c >> s) & 0xFF) * 4 + ((col_c >> s) & 0xFF) * 5) / 9) & 0xFF;
        assert_eq!(avg, want(16) << 16 | want(8) << 8 | want(0));
        mc_core::client_bands::set(Vec::new());
    }

    /// WG-E2: with no band cells at all the renderer answers exactly as before (the column path), and the section check is off.
    #[test]
    fn a_view_without_band_cells_tints_by_the_column() {
        let _lock = mc_core::client_bands::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        mc_core::client_bands::set(vec![band(201, 0x112233, 0x445566, 0x778899)]);
        let (a, c) = (atlas(), Colormaps { grass: vec![0x336699; 65536], foliage: vec![0x996633; 65536] });
        let w = Cells::default();
        let mut r = renderer(&w, &a, &c, false);
        r.biome_blend = 1;
        assert!(!r.band_tint_here(8, 200, 8));
        assert_eq!((r.color_tint(2, 8, 200, 8), r.color_tint(18, 8, 200, 8)), (0x336699, 0x996633));
        mc_core::client_bands::set(Vec::new());
    }

    /// WG-F4: a custom surface biome (its id is the column's biome byte, no cells) tints grass, leaves and water with the colours of its definition
    /// in the mesh; the vanilla columns next to it blend with it as usual, and a column of an id nobody defined stays plains.
    #[test]
    fn a_custom_column_biome_tints_the_mesh_with_its_definition() {
        let _lock = mc_core::client_bands::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        mc_core::client_bands::set(vec![band(201, 0x112233, 0x445566, 0x778899)]);
        let (a, c) = (atlas(), Colormaps { grass: vec![0x336699; 65536], foliage: vec![0x996633; 65536] });
        let mut w = Cells::default();
        for x in -4..22 {
            for z in -4..22 {
                w.biomes.insert((x, z), 201);
            }
        }
        let mut r = renderer(&w, &a, &c, false);
        r.biome_blend = 1;
        assert_eq!((r.color_tint(2, 8, 70, 8), r.color_tint(18, 8, 70, 8), r.color_tint(9, 8, 70, 8)), (0x112233, 0x445566, 0x778899));
        // the radius-5 blend and the tint cache see the same colours
        r.biome_blend = 5;
        assert_eq!(r.color_tint(2, 8, 70, 8), 0x112233);
        // no definition: plains (the colormap), as vanilla reads an unregistered id
        mc_core::client_bands::set(Vec::new());
        r.biome_blend = 1;
        assert_eq!(r.color_tint(2, 8, 70, 8), 0x336699);
        mc_core::client_bands::set(Vec::new());
    }

    /// SOD-3: the biome tint cache answers every column as the direct 3 x 3 average does, in and outside its window, in any order and more than once,
    /// over worlds whose biome changes every column and colormaps of random colours.
    #[test]
    fn the_tint_cache_gives_what_the_direct_average_gives() {
        let a = atlas();
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = move |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n) as i32
        };
        let mut checked = 0;
        for world in 0..30 {
            let colors = Colormaps { grass: (0..65536).map(|_| next(1 << 24) as u32).collect(), foliage: (0..65536).map(|_| next(1 << 24) as u32).collect() };
            let mut w = Cells::default();
            for x in -4..22 {
                for z in -4..22 {
                    w.biomes.insert((x, z), next(23));
                }
            }
            for x in -4..22 {
                for y in -2..20 {
                    for z in -4..22 {
                        if next(2) == 0 {
                            w.blocks.insert((x, y, z), (18, next(16)));
                        }
                    }
                }
            }
            let origin = (next(3) - 1, next(3) - 1);
            let direct = renderer(&w, &a, &colors, false);
            let mut cached = renderer(&w, &a, &colors, false);
            cached.tint_cache = Some(TintCache::new(origin.0, origin.1));
            for _ in 0..4000 {
                let (x, y, z) = (next(24) - 3, next(20) - 2, next(24) - 3);
                let id = [2, 18, 31, 106, 8, 9, 111, 1][next(8) as usize];
                assert_eq!(cached.color_tint(id, x, y, z), direct.color_tint(id, x, y, z), "tint of {id} at {x} {y} {z} world {world}");
                checked += 1;
            }
        }
        assert_eq!(checked, 30 * 4000);
        // the window is the section's 16 x 16 columns
        let (w, colors) = (Cells::default(), colors());
        let mut r = renderer(&w, &a, &colors, false);
        r.tint_cache = Some(TintCache::new(0, 0));
        let cache = r.tint_cache.as_ref().unwrap();
        assert!(cache.column(0, 0) == Some(0) && cache.column(15, 15) == Some(255) && cache.column(0, 15) == Some(240));
        assert!(cache.column(-1, 0).is_none() && cache.column(16, 0).is_none() && cache.column(0, 16).is_none() && cache.column(0, -1).is_none());
    }
    /// GFXFIX-2: for every radius 0 to 7 the summed-area tables give what a brute-force average over the (2r+1)^2 biome columns gives (written out here as
    /// `getColorTint` writes it, with its integer division), for the columns in and outside the section, at its corners, with and without the cache, over a
    /// world whose biome changes every few blocks (and plains beyond it) and colormaps of random colours. Radius 1 is vanilla's own code, tall grass and
    /// vines keep their own column there and take the radius otherwise.
    #[test]
    fn the_biome_blend_radius_gives_the_brute_force_average() {
        let a = atlas();
        let mut seed = 0xD1B5_4A32_D192_ED03u64;
        let mut next = move |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n) as i32
        };
        let mut checked = 0;
        for world in 0..6 {
            let colors = Colormaps { grass: (0..65536).map(|_| next(1 << 24) as u32).collect(), foliage: (0..65536).map(|_| next(1 << 24) as u32).collect() };
            let mut w = Cells::default();
            // (a new biome every few blocks, within 12 of the section; plains beyond)
            for x in -12..28 {
                for z in -12..28 {
                    w.biomes.insert((x, z), if (x + 2 * z) % 3 == 0 { next(23) } else { w.biomes.get(&(x - 1, z)).copied().unwrap_or(6) });
                }
            }
            let origin = (next(3) - 1, next(3) - 1);
            let brute = |colors: &Colormaps, kind: usize, r: i32, x: i32, z: i32| {
                let (mut sr, mut sg, mut sb) = (0i32, 0i32, 0i32);
                for var8 in -r..=r {
                    for var9 in -r..=r {
                        let b = w.biome(x + var9, z + var8);
                        let c = match kind {
                            0 => colors.grass_color(b),
                            1 => colors.foliage_color(b),
                            _ => {
                                if b.id == 6 { 0xE0FFAE } else { 0xFFFFFF }
                            }
                        };
                        sr += (c & 0xFF0000) >> 16;
                        sg += (c & 0xFF00) >> 8;
                        sb += c & 0xFF;
                    }
                }
                let n = (2 * r + 1) * (2 * r + 1);
                (sr / n & 0xFF) << 16 | (sg / n & 0xFF) << 8 | sb / n & 0xFF
            };
            for r in 0..=7u8 {
                let mut cached = renderer(&w, &a, &colors, false);
                cached.biome_blend = r;
                cached.tint_cache = Some(TintCache::new(origin.0, origin.1));
                let mut direct = renderer(&w, &a, &colors, false);
                direct.biome_blend = r;
                let mut cells: Vec<(i32, i32)> = (0..300).map(|_| (origin.0 - 3 + next(22), origin.1 - 3 + next(22))).collect();
                // (the section's corners and the columns just outside it)
                for (dx, dz) in [(0, 0), (15, 0), (0, 15), (15, 15), (-1, 0), (16, 15), (7, -1), (8, 16)] {
                    cells.push((origin.0 + dx, origin.1 + dz));
                }
                for (x, z) in cells {
                    let ri = i32::from(r);
                    let (grass, foliage, water) = (brute(&colors, 0, ri, x, z), brute(&colors, 1, ri, x, z), brute(&colors, 2, ri, x, z));
                    for rn in [&cached, &direct] {
                        assert_eq!(rn.color_tint(2, x, 4, z), grass, "grass r {r} at {x} {z} world {world}");
                        assert_eq!(rn.color_tint(8, x, 4, z), water, "water r {r} at {x} {z} world {world}");
                        assert_eq!(rn.color_tint(9, x, 4, z), water, "still water r {r} at {x} {z} world {world}");
                        // (oak leaves, meta 0; spruce and birch are fixed colours)
                        assert_eq!(rn.color_tint(18, x, 4, z), foliage, "leaves r {r} at {x} {z} world {world}");
                    }
                    checked += 5;
                    // tall grass (meta != 0) and vines: their own column at 1 (vanilla), the radius otherwise
                    for rn in [&cached, &direct] {
                        let mut w2 = Cells { biomes: w.biomes.clone(), ..Cells::default() };
                        w2.blocks.insert((x, 4, z), (31, 1));
                        w2.blocks.insert((x, 5, z), (106, 0));
                        let mut t = renderer(&w2, &a, &colors, false);
                        t.biome_blend = r;
                        if rn.tint_cache.is_some() {
                            t.tint_cache = Some(TintCache::new(origin.0, origin.1));
                        }
                        let own = |kind: usize| brute(&colors, kind, 0, x, z);
                        let (grass1, foliage1) = if r == 1 { (own(0), own(1)) } else { (grass, foliage) };
                        assert_eq!(t.color_tint(31, x, 4, z), grass1, "tall grass r {r} at {x} {z} world {world}");
                        assert_eq!(t.color_tint(106, x, 5, z), foliage1, "vine r {r} at {x} {z} world {world}");
                        checked += 2;
                    }
                }
            }
        }
        assert!(checked > 6 * 8 * 300, "{checked}");
        // (the table is made per kind, once; a renderer for another section builds its own)
        let w = Cells::default();
        let colors = colors();
        let mut r = renderer(&w, &a, &colors, false);
        r.biome_blend = 3;
        r.tint_cache = Some(TintCache::new(0, 0));
        assert_eq!(r.color_tint(2, 0, 0, 0), 0xFFFFFF);
        let tables = r.tint_cache.as_ref().unwrap().blend.borrow();
        assert_eq!(tables.as_ref().map(|t| t.built), Some([true, false, false]));
    }

    /// SOD-4: the fluid cache answers every corner height and every fluid light as the direct computation does, in and outside its window, in any order and more
    /// than once, over worlds of water, lava, rock, air and other blocks with every metadata.
    #[test]
    fn the_fluid_cache_gives_what_the_direct_computation_gives() {
        const IDS: [i32; 10] = [0, 8, 9, 10, 11, 1, 20, 44, 78, 0];
        let (a, c) = (atlas(), colors());
        let mut seed = 0x1B87_3593_CC9E_2D51u64;
        let mut next = move |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n) as i32
        };
        let mut checked = 0;
        for world in 0..40 {
            let mut w = Cells::default();
            for x in -4..22 {
                for y in -4..22 {
                    for z in -4..22 {
                        let id = IDS[next(IDS.len() as u64) as usize];
                        if id != 0 {
                            w.blocks.insert((x, y, z), (id, next(16)));
                        }
                        if next(2) == 0 {
                            w.light.insert((x, y, z), (next(16), next(16)));
                        }
                    }
                }
            }
            let origin = (next(3) - 1, next(3) - 1, next(3) - 1);
            let direct = renderer(&w, &a, &c, false);
            let mut cached = renderer(&w, &a, &c, false);
            cached.fluid_cache = Some(FluidCache {
                x0: origin.0,
                y0: origin.1,
                z0: origin.2,
                heights: [std::cell::OnceCell::new(), std::cell::OnceCell::new()],
                light: std::cell::OnceCell::new(),
            });
            for _ in 0..4000 {
                let (x, y, z) = (next(26) - 4, next(26) - 4, next(26) - 4);
                if next(2) == 0 {
                    let liquid = [Material::Water, Material::Lava, Material::Water, Material::Lava, Material::Stone, Material::Air][next(6) as usize];
                    assert_eq!(cached.liquid_height(x, y, z, liquid).to_bits(), direct.liquid_height(x, y, z, liquid).to_bits(), "height {x} {y} {z} world {world}");
                } else {
                    assert_eq!(cached.liquid_light_color(x, y, z), direct.liquid_light_color(x, y, z), "light {x} {y} {z} world {world}");
                }
                checked += 1;
            }
        }
        assert_eq!(checked, 40 * 4000);
        // the windows: the corners of the section's blocks (17 x 16 x 17), the light of the section widened by one cell
        let w = Cells::default();
        let mut r = renderer(&w, &a, &c, false);
        r.fluid_cache = Some(FluidCache { x0: 0, y0: 0, z0: 0, heights: [std::cell::OnceCell::new(), std::cell::OnceCell::new()], light: std::cell::OnceCell::new() });
        let f = r.fluid_cache.as_ref().unwrap();
        assert!(f.height_index(0, 0, 0) == Some(0) && f.height_index(16, 15, 16).is_some() && f.height_index(16, 16, 0).is_none() && f.height_index(17, 0, 0).is_none());
        assert!(f.height_index(-1, 0, 0).is_none() && f.height_index(0, -1, 0).is_none() && f.height_index(0, 0, -1).is_none());
        assert!(f.light_index(-1, -1, -1) == Some(0) && f.light_index(16, 16, 16).is_some() && f.light_index(17, 0, 0).is_none() && f.light_index(0, -2, 0).is_none());
    }

    /// DIMS-PANIC: a section without a sky array read by a view of a world with sky light is dark (and says so once), not a panic of the mesh worker;
    /// one with the array reads as before.
    #[test]
    fn a_section_without_sky_light_reads_dark_in_a_world_with_sky() {
        let mut map = mc_core::pos_hash::ChunkMap::default();
        let mut nether = Chunk::empty(0, 0);
        nether.set_block(1, 5, 1, 1, 0, false);
        assert!(nether.section_at(5).unwrap().sky_light.is_none(), "a chunk of a world without sky has no sky arrays");
        map.insert((0, 0), nether);
        let v = ChunkMapView::new(&map, true);
        assert_eq!(v.raw_brightness(1, 5, 1), 0);
        let mut lit = Chunk::empty(1, 0);
        lit.set_block(1, 5, 1, 1, 0, true);
        let sec = lit.sections[0].as_mut().unwrap();
        sec.set_sky_light(1, 5, 1, 9);
        assert_eq!(sky_of(sec, 1, 5, 1), 9);
    }
}
