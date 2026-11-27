//! LOD slice L2 (`docs/extensions/lod/PLAN.md` sections 3 and 9; **not vanilla**): the voxelizer. A [`Chunk`] (any bounds, bands included) becomes a
//! [`ChunkColumn`] of level-0 voxel "slabs" (16 x 32 x 16, one per 32-block LOD section row), and [`commit_l0`] / [`commit_columns`] write the slabs
//! into the store's level-0 sections (a section is 32 x 32 x 32 blocks, so a chunk is one quarter of it) and rebuild the mips above.
//!
//! Pure functions over plain data: no `World`, no threads, no clock. `lod_ingest` runs them on workers. The block classes the mip rule needs come from
//! [`class_table`], built once from the block registry.
//!
//! What a voxel keeps of a block: id + metadata, the column's biome (the 3D band cells are not read), sky and block light. Air voxels inside a
//! non-empty section keep their light; a section row with no block at all is not stored (absent = air; the mesher reads an absent section as open sky).

use crate::block::{self, Material};
use crate::chunk::{Chunk, Section as ChunkSection};
use mc_worldgen_config::WorldBounds;
use mc_lod::mip::update_pyramid;
use mc_lod::voxel::{self, Class, ClassTable, Shape, Voxel};
use mc_lod::{LodStore, Section, SectionKey, Source, SECTION_VOLUME};
use std::collections::BTreeMap;
use std::io;
use std::sync::OnceLock;

/// Blocks a slab is high (one LOD section row).
pub const SLAB_HEIGHT: i32 = 32;
/// Voxels in a slab: 16 x 32 x 16, index `(y << 8) | (z << 4) | x` with y local to the slab.
pub const SLAB_VOLUME: usize = 16 * 32 * 16;

/// LOD-SHAPES: the partial shape of a block id: the half slabs (the stone and wooden slab classes, vanilla's and the backports', unless the block is the double
/// slab: a full cube) and the stairs.
pub fn shape_of(id: u16) -> Shape {
    let Some(b) = block::by_id(id as i32) else { return Shape::None };
    if block::is_stairs(id as i32) {
        Shape::Stair
    } else if !b.solid_render && matches!(b.class, "StoneSlabBlock" | "WoodenSlabBlock") {
        Shape::Slab
    } else {
        Shape::None
    }
}

/// What a block looks like from far away, for the mip rule and the edge masks.
fn classify(id: u16) -> (Class, bool) {
    if id == 0 {
        return (Class::Air, false);
    }
    let Some(b) = block::by_id(id as i32) else { return (Class::Air, false) };
    match b.material {
        Material::Water => return (Class::Translucent, true),
        Material::Lava => return (Class::Opaque, false),
        // (leaves: `solid_render` follows the graphics setting; at a distance they are always see-through)
        Material::Leaves => return (Class::Translucent, false),
        _ => {}
    }
    // snow layers and cacti are partial blocks, but they are what the ground shows from far away; so are the half slabs and stairs (LOD-SHAPES draws their tops lower)
    if id == 78 || id == 81 || b.solid_render || shape_of(id) != Shape::None {
        return (Class::Opaque, false);
    }
    match b.render_type {
        // cross plants, torches, fire, redstone, crops, ladders, rails, levers, repeaters, stems, vines, lily pads, cocoa, tripwire, flower pots
        1 | 2 | 3 | 5 | 6 | 8 | 9 | 12 | 15 | 19 | 20 | 23 | 28 | 29 | 30 | 33 => (Class::Plant, false),
        _ => (Class::Translucent, false),
    }
}

/// The block classes of the registry, built on first use.
pub fn class_table() -> &'static ClassTable {
    static TABLE: OnceLock<ClassTable> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = ClassTable::from_fn(classify);
        // (LK-3: the leaves keep a fill quartile in the mips and a depth in the mesh)
        for id in 1..4096u16 {
            if block::by_id(id as i32).is_some_and(|b| matches!(b.material, Material::Leaves)) {
                t.set_leaves(id, true);
            }
            // (PT22-WATER: ice keeps its surface in the mips like water does)
            if block::by_id(id as i32).is_some_and(|b| matches!(b.material, Material::Ice)) {
                t.set_ice(id, true);
            }
            // (LOD-SHAPES: the slabs and stairs keep their tops lower than a cube at level 0)
            let shape = shape_of(id);
            if shape != Shape::None && t.class(mc_lod::voxel::pack(id << 4, 0, 0)) == Class::Opaque {
                t.set_shape(id, shape);
            }
            // (LOD-RAILS: the fences and walls get rails toward their connected neighbours at the near levels; a fence connects to a full opaque cube and to a fence gate)
            if let Some(b) = block::by_id(id as i32) {
                if matches!(b.render_type, 11 | 32) && !b.solid_render {
                    t.set_thin(id, true);
                }
                // (vanilla `canConnectFenceTo`: an opaque material that renders as a normal block, not a pumpkin; the gate by id)
                if (b.solid_render && !matches!(b.material, Material::Pumpkin | Material::Lava | Material::Leaves)) || b.class == "FenceGateBlock" {
                    t.set_link(id, true);
                }
            }
            // (LK-6: the plants drawn as crossed squares get cards at level 0)
            if block::by_id(id as i32).is_some_and(|b| !b.solid_render && matches!(b.render_type, 1 | 6)) && t.class(mc_lod::voxel::pack(id << 4, 0, 0)) == Class::Plant {
                t.set_card(id, true);
            }
        }
        t
    })
}

/// LOD-PT0718-A (L-b, L-c): the biome of each column (`z << 4 | x`) of a real chunk as the tint of its top block reads it: the band cell holding the top block (the block under the
/// height map) when the chunk has cells there and the client has the id's definition (`block_renderer::biome_tint_at`), else the column's biome. The distant terrain's tint clipmap
/// is fed with this, so its colours at the seam are the real chunks' own. Without cells (every vanilla world) this is `chunk.biomes`.
pub fn tint_biomes(chunk: &Chunk) -> Vec<u8> {
    let Some(cells) = chunk.biome3d.as_ref().filter(|c| !c.is_empty() && crate::client_bands::count() > 0) else { return chunk.biomes.clone() };
    let mut out = chunk.biomes.clone();
    if out.len() < 256 {
        return out;
    }
    for z in 0..16i32 {
        for x in 0..16i32 {
            let y = chunk.get_height(x, z) - 1;
            if let Some(id) = cells.get(x, y, z) {
                if crate::client_bands::get(id).is_some() {
                    out[(z << 4 | x) as usize] = id;
                }
            }
        }
    }
    out
}

/// One chunk, voxelized: the slabs of every section row of its bounds (`None`: no block in that row).
#[derive(Clone, Debug, PartialEq)]
pub struct ChunkColumn {
    pub dim: i8,
    pub cx: i32,
    pub cz: i32,
    /// Real data: the save time (seconds) or the time the client saw it.
    pub stamp: u32,
    /// The section row of `slabs[0]`.
    pub min_sy: i32,
    pub slabs: Vec<Option<Box<[Voxel]>>>,
}

impl ChunkColumn {
    /// The L0 section key of row `sy` for this chunk.
    pub fn key(&self, sy: i32) -> SectionKey {
        SectionKey::new(self.dim, 0, self.cx >> 1, sy, self.cz >> 1)
    }
    /// Rows holding at least one block.
    pub fn solid_rows(&self) -> usize {
        self.slabs.iter().flatten().count()
    }
}

#[inline]
fn nib(d: &[u8], i: usize) -> u8 {
    d.get(i >> 1).map_or(0, |b| if i & 1 == 0 { b & 15 } else { b >> 4 })
}

/// The plain data a voxelization needs from a chunk: its non-empty sections (cloned), the biome column and the bounds. `Send`, no block
/// entities, no entity or tick lists; made on the game thread in microseconds ([`ChunkSnapshot::take`]) and voxelized on a worker.
#[derive(Clone, Debug)]
pub struct ChunkSnapshot {
    pub x: i32,
    pub z: i32,
    bounds: WorldBounds,
    biomes: [u8; 256],
    /// LOD-PT0718-A: the 3D biome cells (band biomes) of the chunk, kept only when the client has a definition for some id in them (the voxels' biome is then the cell's).
    cells: Option<Box<crate::band_cells::BiomeCells>>,
    /// Non-empty sections by their index (`y >> 4`).
    sections: BTreeMap<i32, ChunkSection>,
}

impl ChunkSnapshot {
    /// Copies what the voxelizer reads. A band that is still a pending blob is not parsed here (it reads as air): the client's chunks have their
    /// bands parsed; [`voxelize_chunk`] parses them first.
    pub fn take(chunk: &Chunk) -> ChunkSnapshot {
        let b = chunk.bounds();
        let mut sections = BTreeMap::new();
        for sy16 in b.min_y.div_euclid(16)..b.max_y.div_euclid(16) {
            let Some(sec) = chunk.section_at(sy16 * 16) else { continue };
            // (a section with no block is air: its light does not matter, see the module comment)
            if sec.blocks.iter().all(|&x| x == 0) && sec.add.as_ref().is_none_or(|a| a.iter().all(|&x| x == 0)) {
                continue;
            }
            sections.insert(sy16, sec.clone());
        }
        let mut biomes = [1u8; 256];
        for (i, slot) in biomes.iter_mut().enumerate() {
            // (255: not computed yet; plains)
            *slot = chunk.biomes.get(i).copied().filter(|&b| b != 255).unwrap_or(1);
        }
        // (the real renderer tints a block by the cell it stands in, where the chunk has cells and the client has the id's definition; a world without band biomes has neither)
        let cells = chunk.biome3d.as_ref().filter(|c| !c.is_empty() && crate::client_bands::count() > 0).cloned();
        ChunkSnapshot { x: chunk.x, z: chunk.z, bounds: b, biomes, cells, sections }
    }

    /// LOD-PT0718-A (L-b, L-c): for the 16-block section `sy16`, the biome of each of its 64 cells (index [`crate::band_cells::cell_index`]) that has a band id the client
    /// has a definition for: those voxels carry the cell's id (the tint colours of the real chunks' blocks, `block_renderer::biome_tint_at`), the others the column's biome.
    /// `None` when no cell of the section is usable.
    fn usable_cells(&self, sy16: i32) -> Option<[u8; 64]> {
        let cells = self.cells.as_ref()?;
        if !cells.has_section(sy16) {
            return None;
        }
        let (mut out, mut any) = ([crate::band_cells::NO_CELL; 64], false);
        let mut known: [Option<bool>; 256] = [None; 256];
        for cy in 0..4 {
            for cz in 0..4 {
                for cx in 0..4 {
                    let Some(id) = cells.get(cx * 4, sy16 * 16 + cy * 4, cz * 4) else { continue };
                    if *known[id as usize].get_or_insert_with(|| crate::client_bands::get(id).is_some()) {
                        out[crate::band_cells::cell_index(cx * 4, cy * 4, cz * 4)] = id;
                        any = true;
                    }
                }
            }
        }
        any.then_some(out)
    }

    /// Sections kept (those with a block).
    pub fn section_count(&self) -> usize {
        self.sections.len()
    }
}

/// One row of 32 blocks (two 16-block chunk sections) as a slab; `None` when it holds no block.
fn voxelize_slab(snap: &ChunkSnapshot, sy: i32, has_sky: bool) -> Option<Box<[Voxel]>> {
    let mut out: Option<Vec<Voxel>> = None;
    for half in 0..2usize {
        let Some(sec) = snap.sections.get(&(sy * 2 + half as i32)) else { continue };
        // (the half section without blocks, that is not in the snapshot, is air under the open sky: `voxel::OPEN_AIR`, with the column's biome)
        let slab = out.get_or_insert_with(|| (0..SLAB_VOLUME).map(|i| voxel::pack(0, snap.biomes[i & 255], 0xF0)).collect());
        let base = half * 4096;
        let cell_ids = snap.usable_cells(sy * 2 + half as i32);
        let (data, blk_light): (&[u8], &[u8]) = (&sec.data, &sec.block_light);
        let sky_arr = sec.sky_light.as_deref();
        for i in 0..4096usize {
            let id = sec.blocks.get(i).copied().unwrap_or(0) as u16 | (sec.add.as_deref().map_or(0, |a| nib(a, i)) as u16) << 8;
            let state = if id == 0 { 0 } else { id << 4 | nib(data, i) as u16 };
            let sky = match sky_arr {
                Some(s) => nib(s, i),
                None if has_sky => 15,
                None => 0,
            };
            let light = sky << 4 | nib(blk_light, i);
            let biome = match &cell_ids {
                Some(c) => match c[crate::band_cells::cell_index(i as i32 & 15, (i >> 8) as i32, (i as i32 >> 4) & 15)] {
                    crate::band_cells::NO_CELL => snap.biomes[i & 255],
                    id => id,
                },
                None => snap.biomes[i & 255],
            };
            slab[base + i] = voxel::pack(state, biome, light);
        }
    }
    out.map(Vec::into_boxed_slice)
}

/// The snapshot as level-0 slabs, one per section row of its bounds. `stamp` is the time the data is from.
pub fn voxelize(snap: &ChunkSnapshot, dim: i8, has_sky: bool, stamp: u32) -> ChunkColumn {
    let (min_sy, max_sy) = (snap.bounds.min_y.div_euclid(SLAB_HEIGHT), (snap.bounds.max_y - 1).div_euclid(SLAB_HEIGHT));
    let slabs = (min_sy..=max_sy).map(|sy| voxelize_slab(snap, sy, has_sky)).collect();
    ChunkColumn { dim, cx: snap.x, cz: snap.z, stamp, min_sy, slabs }
}

/// [`voxelize`] of a chunk read from the save: `chunk` is `&mut` only to parse pending band blobs (the data is not changed).
pub fn voxelize_chunk(chunk: &mut Chunk, dim: i8, has_sky: bool, stamp: u32) -> ChunkColumn {
    let _ = chunk.ensure_all_bands(has_sky);
    voxelize(&ChunkSnapshot::take(chunk), dim, has_sky, stamp)
}

/// What a commit did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Commit {
    /// Level-0 sections written or removed (their content changed).
    pub l0: Vec<SectionKey>,
    /// For each of them (same order): the neighbours whose mesh the change can alter (`mc_lod::mesh::neighbor_reach`; every neighbour for a section that was not
    /// there before).
    pub reach: Vec<(SectionKey, u8)>,
}

/// Writes the columns into the store's level-0 sections: each chunk replaces its own 16 x 16 quarter of every row of its bounds (blocks that
/// are gone are cleared), the rest of the section stays. A section whose content did not change is not rewritten (its stamp stays). The mips
/// above are NOT touched (see [`commit_columns`]); the caller feeds the returned keys to `update_pyramid` later. Not thread-safe against another
/// commit on the same sections: callers serialize commits.
pub fn commit_l0(store: &LodStore, cols: &[ChunkColumn], table: &ClassTable) -> io::Result<Commit> {
    let mut parts: BTreeMap<SectionKey, Vec<(usize, usize)>> = BTreeMap::new();
    for (ci, c) in cols.iter().enumerate() {
        for si in 0..c.slabs.len() {
            parts.entry(c.key(c.min_sy + si as i32)).or_default().push((ci, si));
        }
    }
    let mut commit = Commit::default();
    for (key, list) in parts {
        let old = store.get(key)?;
        let before = old.as_ref().map(Section::to_dense);
        let mut dense = before.clone().unwrap_or_else(|| vec![voxel::OPEN_AIR; SECTION_VOLUME]);
        let mut stamp = 0;
        for &(ci, si) in &list {
            let c = &cols[ci];
            stamp = stamp.max(c.stamp);
            let (ox, oz) = (((c.cx & 1) * 16) as usize, ((c.cz & 1) * 16) as usize);
            for y in 0..32usize {
                for z in 0..16usize {
                    let dst = voxel::index(ox, y, oz + z);
                    match &c.slabs[si] {
                        Some(v) => dense[dst..dst + 16].copy_from_slice(&v[(y << 8) | (z << 4)..][..16]),
                        // (a chunk column with no block in this row: air the real chunk reported, "known empty", not "no data": a mip above and the seed fill leave
                        // it empty: LOD data audit H1)
                        None => dense[dst..dst + 16].fill(voxel::KNOWN_AIR),
                    }
                }
            }
        }
        // (a section that held distant terrain made from the seed keeps the parts the chunks did not replace: it is Mixed from now on)
        let source = match old.as_ref().map(|o| o.source) {
            Some(Source::Seed) | Some(Source::Mixed) => Source::Mixed,
            _ => Source::Real,
        };
        let faces = before.as_ref().map_or(mc_lod::mesh::ALL_FACES, |b| mc_lod::mesh::neighbor_reach(b, &dense));
        let fresh = Section::from_voxels(key, source, stamp, dense, table);
        match &old {
            Some(o) if o.version() == fresh.version() && o.source == source => continue,
            None if fresh.is_no_data() => continue,
            _ => {}
        }
        store.put(&fresh)?;
        commit.l0.push(key);
        commit.reach.push((key, faces));
    }
    Ok(commit)
}

/// [`commit_l0`] and the mip pyramid above the changed sections up to `top_level`; returns every key written or removed, all levels.
pub fn commit_columns(store: &LodStore, cols: &[ChunkColumn], top_level: u8) -> io::Result<Vec<SectionKey>> {
    let table = class_table();
    let mut keys = commit_l0(store, cols, table)?.l0;
    let above = update_pyramid(store, &keys.clone(), table, top_level)?;
    keys.extend(above);
    Ok(keys)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_lod::mip::downsample;
    use mc_lod::DEFAULT_TOP_LEVEL;
    use mc_worldgen_config::WorldBounds;

    const STONE: i32 = 1;
    const GRASS: i32 = 2;
    const DIRT: i32 = 3;
    const WATER: i32 = 9;
    const GLASS: i32 = 20;
    const TALLGRASS: i32 = 31;
    const TORCH: i32 = 50;

    fn store() -> (tempfile::TempDir, LodStore) {
        let d = tempfile::tempdir().unwrap();
        let s = LodStore::open(d.path(), 0).unwrap();
        (d, s)
    }

    /// A chunk with a stone floor up to y = 39 (so the section row 1 holds blocks too), grass on top, full sky light above the floor.
    fn floor_chunk(cx: i32, cz: i32, top: i32) -> Chunk {
        let mut c = Chunk::empty(cx, cz);
        for x in 0..16 {
            for z in 0..16 {
                for y in 0..top {
                    c.set_block(x, y, z, STONE, 0, true);
                }
                c.set_block(x, top, z, GRASS, 0, true);
                for y in (top + 1)..((top + 16) & !15) {
                    if let Some(s) = c.section_at_mut(y) {
                        s.set_sky_light(x, y & 15, z, 15);
                    }
                }
            }
        }
        c
    }

    fn at(s: &Section, x: usize, y: usize, z: usize) -> Voxel {
        s.get(x, y, z)
    }

    #[test]
    fn the_half_section_without_blocks_is_open_air_not_light_zero() {
        // the floor reaches y = 39: row 1 (32..63) has blocks in its lower half section only; the upper half (48..63) is not in the snapshot
        let mut c = floor_chunk(0, 0, 39);
        c.biomes = vec![4; 256];
        let col = voxelize_chunk(&mut c, 0, true, 1);
        let row1 = col.slabs[1].as_ref().unwrap();
        let air = row1[(20 << 8) | (5 << 4) | 3];
        assert!(voxel::is_air(air) && voxel::sky_light(air) == 15, "y 52: {air:#x}");
        assert_eq!(voxel::biome(air), 4, "the column's biome");
    }

    #[test]
    fn classes_follow_the_registry() {
        let t = class_table();
        let c = |id: i32| t.class(voxel::pack((id << 4) as u16, 0, 0));
        assert_eq!(c(0), Class::Air);
        assert_eq!(c(STONE), Class::Opaque);
        assert_eq!(c(GRASS), Class::Opaque);
        assert_eq!(c(7), Class::Opaque, "bedrock");
        assert_eq!(c(WATER), Class::Translucent);
        assert_eq!(c(8), Class::Translucent);
        assert!(t.is_water(voxel::pack((WATER << 4) as u16, 0, 0)) && t.is_water(voxel::pack((8 << 4) as u16, 0, 0)));
        assert!(!t.is_water(voxel::pack((10 << 4) as u16, 0, 0)), "lava is not water");
        assert_eq!(c(10), Class::Opaque, "lava");
        assert_eq!(c(18), Class::Translucent, "leaves");
        assert_eq!(c(GLASS), Class::Translucent);
        assert_eq!(c(79), Class::Translucent, "ice");
        assert_eq!(c(TALLGRASS), Class::Plant);
        assert_eq!(c(TORCH), Class::Plant);
        assert_eq!(c(78), Class::Opaque, "snow layer");
    }

    /// LOD-RAILS: the fences and the wall are thin posts; a fence connects to full cubes and fence gates, not to glass, other fences, plants or air.
    #[test]
    fn fences_and_walls_are_thin_and_cubes_and_gates_are_what_they_link_to() {
        let t = class_table();
        let st = |id: i32| voxel::pack((id << 4) as u16, 0, 0);
        for thin in [85, 113, 139] {
            assert!(t.is_thin(st(thin)), "block {thin}");
            assert_eq!(t.class(st(thin)), Class::Translucent, "block {thin} keeps its class");
        }
        assert!(!t.is_thin(st(1)) && !t.is_thin(st(GLASS)) && !t.is_thin(0));
        for linked in [1, 4, 5, 107] {
            assert!(t.connects(st(85), st(linked)), "block {linked}");
        }
        assert!(t.connects(st(85), st(85)) && t.connects(st(139), st(139)));
        for not in [GLASS, 113, 139, 44, 10, 31, 18, 86, 78] {
            assert!(!t.connects(st(85), st(not)), "block {not}");
        }
        assert!(!t.connects(st(85), 0));
    }

    /// LOD-SHAPES: the half slabs and the stairs of the registry (vanilla's and the backports') are shaped opaque ground; the double slabs, panes and the rest are not.
    #[test]
    fn slabs_and_stairs_are_shaped_opaque_ground_and_nothing_else_is() {
        let t = class_table();
        let st = |id: i32, meta: u16| voxel::pack(((id << 4) as u16) | meta, 0, 0);
        for slab in [44, 126] {
            assert_eq!(t.class(st(slab, 0)), Class::Opaque, "slab {slab}");
            assert_eq!(t.shape(st(slab, 0)), Shape::Slab, "slab {slab}");
            assert_eq!(t.shape_fill(st(slab, 2)), Some(voxel::SLAB_FILL), "the lower half, any type");
            assert_eq!(t.shape_fill(st(slab, 8 | 2)), Some(255), "the upper half is a cube from above");
        }
        // every stairs block (oak, cobble, brick, stone brick, nether brick, sandstone, spruce, birch, jungle)
        for stairs in [53, 67, 108, 109, 114, 128, 134, 135, 136] {
            assert_eq!(t.class(st(stairs, 0)), Class::Opaque, "stairs {stairs}");
            assert_eq!(t.shape_fill(st(stairs, 1)), Some(voxel::STAIR_FILL), "stairs {stairs}: upright");
            assert_eq!(t.shape_fill(st(stairs, 4 | 1)), Some(255), "stairs {stairs}: upside down");
        }
        // the double slabs are full cubes, the other blocks have no shape (fences and panes keep their own way)
        for id in [43, 125, STONE, GRASS, 85, 102, 101, 20, 78, 0] {
            assert!(!t.is_shaped(st(id, 0)), "block {id}");
            assert_eq!(t.shape_fill(st(id, 0)), None, "block {id}");
        }
        assert_eq!(t.class(st(43, 0)), Class::Opaque, "double slab");
        assert_eq!(t.class(st(102, 0)), Class::Translucent, "glass pane");
    }

    /// LOD-SHAPES: the voxelizer keeps the slab / stair state (id + meta) of the chunk, so the mapping to a height is the table's alone.
    #[test]
    fn a_chunk_with_slabs_and_stairs_keeps_their_states_in_the_voxels() {
        let mut c = floor_chunk(0, 0, 39);
        c.set_block(2, 40, 2, 44, 3, true);
        c.set_block(3, 40, 2, 44, 8 | 3, true);
        c.set_block(4, 40, 2, 67, 2, true);
        c.set_block(5, 40, 2, 67, 4 | 2, true);
        let col = voxelize_chunk(&mut c, 0, true, 1);
        let row1 = col.slabs[1].as_ref().unwrap();
        let at = |x: usize| row1[(8 << 8) | (2 << 4) | x];
        let t = class_table();
        assert_eq!((voxel::block_id(at(2)), voxel::meta(at(2))), (44, 3));
        assert_eq!(t.shape_fill(at(2)), Some(voxel::SLAB_FILL));
        assert_eq!(t.shape_fill(at(3)), Some(255));
        assert_eq!(t.shape_fill(at(4)), Some(voxel::STAIR_FILL));
        assert_eq!(t.shape_fill(at(5)), Some(255));
    }

    #[test]
    fn the_crossed_square_plants_are_cards_and_the_other_plants_are_not() {
        let t = class_table();
        let card = |id: u16| t.is_card(voxel::pack(id << 4, 0, 0));
        // tall grass, dandelion, rose, brown mushroom, saplings, dead bush, sugar cane, wheat
        for id in [31u16, 37, 38, 39, 6, 32, 83, 59] {
            assert!(card(id), "block {id}");
            assert_eq!(t.class(voxel::pack(id << 4, 0, 0)), Class::Plant);
        }
        // torch, fire, rails, vines, stone, leaves, air
        for id in [50u16, 51, 66, 106, 1, 18, 0] {
            assert!(!card(id), "block {id}");
        }
    }

    #[test]
    fn a_chunk_becomes_its_blocks_light_and_biome() {
        let mut c = floor_chunk(0, 0, 39);
        c.biomes = vec![4; 256];
        c.set_block(3, 40, 5, TALLGRASS, 2, true);
        if let Some(s) = c.section_at_mut(40) {
            s.set_block_light(3, 40 & 15, 5, 7);
        }
        let col = voxelize_chunk(&mut c, 0, true, 123);
        assert_eq!((col.min_sy, col.slabs.len()), (0, 8), "vanilla bounds: eight rows");
        assert_eq!(col.solid_rows(), 2, "rows 0 and 1 hold blocks; the air above is not stored");
        let row1 = col.slabs[1].as_ref().unwrap();
        // y 39 is local 7 of row 1 (32..63)
        let top = row1[(7 << 8) | (5 << 4) | 3];
        assert_eq!((voxel::block_id(top), voxel::meta(top), voxel::biome(top)), (GRASS as u16, 0, 4));
        let plant = row1[(8 << 8) | (5 << 4) | 3];
        assert_eq!((voxel::block_id(plant), voxel::meta(plant), voxel::block_light(plant)), (TALLGRASS as u16, 2, 7));
        let air = row1[(9 << 8) | (5 << 4) | 3];
        assert!(voxel::is_air(air) && voxel::sky_light(air) == 15, "air above the floor keeps its sky light: {air:#x}");
        let deep = col.slabs[0].as_ref().unwrap()[(2 << 8) | (1 << 4) | 1];
        assert_eq!(voxel::block_id(deep), STONE as u16);
    }

    #[test]
    fn a_snapshot_is_a_copy_and_voxelizes_like_the_chunk() {
        let mut c = floor_chunk(0, 0, 39);
        let snap = ChunkSnapshot::take(&c);
        assert_eq!(snap.section_count(), 3, "y 0..47 hold blocks; the empty sections above are not copied");
        let before = voxelize(&snap, 0, true, 1);
        assert_eq!(before, voxelize_chunk(&mut c.clone(), 0, true, 1));
        // the game goes on editing: the snapshot does not change
        c.set_block(0, 0, 0, DIRT, 0, true);
        assert_eq!(voxelize(&snap, 0, true, 1), before);
        assert_ne!(voxelize_chunk(&mut c, 0, true, 1), before);
    }

    #[test]
    fn a_l0_section_is_four_chunks_and_a_chunk_replaces_only_its_quarter() {
        let (_d, st) = store();
        let a = voxelize_chunk(&mut floor_chunk(0, 0, 39), 0, true, 10);
        let b = voxelize_chunk(&mut floor_chunk(1, 0, 20), 0, true, 11);
        commit_columns(&st, &[a, b], DEFAULT_TOP_LEVEL).unwrap();
        let k = SectionKey::new(0, 0, 0, 1, 0);
        let s = st.get(k).unwrap().expect("row 1 of section column (0,0)");
        assert_eq!(voxel::block_id(at(&s, 5, 7, 5)), GRASS as u16, "chunk (0,0)'s quarter");
        assert!(voxel::is_air(at(&s, 16 + 5, 7, 5)), "chunk (1,0) tops out at 20: row 1 is air there");
        assert_eq!(s.source, Source::Real);
        // chunk (0,0) is dug out completely: only its quarter of row 1 is cleared
        let mut dug = Chunk::empty(0, 0);
        dug.set_block(0, 0, 0, STONE, 0, true);
        commit_columns(&st, &[voxelize_chunk(&mut dug, 0, true, 12)], DEFAULT_TOP_LEVEL).unwrap();
        // (the row is real air now, known: the mips above must not take seed terrain there)
        let gone = st.get(k).unwrap().expect("row 1 holds known air, not nothing");
        assert!(gone.is_all_air() && !gone.is_no_data(), "row 1 held only chunk (0,0)'s blocks: it is air now");
        assert_eq!(gone.get(5, 7, 5), voxel::KNOWN_AIR, "the dug chunk's quarter");
        assert_eq!(gone.get(5, 7, 16 + 5), voxel::OPEN_AIR, "a quarter no chunk wrote is still no data");
        let row0 = st.get(SectionKey::new(0, 0, 0, 0, 0)).unwrap().unwrap();
        assert_eq!(voxel::block_id(at(&row0, 0, 0, 0)), STONE as u16);
        assert!(voxel::is_air(at(&row0, 5, 5, 5)), "the old floor of chunk (0,0) is gone");
        assert_eq!(voxel::block_id(at(&row0, 16 + 5, 5, 5)), STONE as u16, "chunk (1,0)'s quarter is untouched");
    }

    #[test]
    fn an_unchanged_chunk_is_not_rewritten_and_keeps_its_stamp() {
        let (_d, st) = store();
        let a = voxelize_chunk(&mut floor_chunk(0, 0, 39), 0, true, 10);
        let first = commit_l0(&st, std::slice::from_ref(&a), class_table()).unwrap();
        assert!(!first.l0.is_empty());
        let mut again = a.clone();
        again.stamp = 999;
        let second = commit_l0(&st, &[again], class_table()).unwrap();
        assert!(second.l0.is_empty(), "same blocks: nothing to write");
        assert_eq!(st.get(first.l0[0]).unwrap().unwrap().stamp, 10);
    }

    #[test]
    fn a_commit_names_the_neighbours_a_change_can_reach() {
        use mc_lod::mesh::{ALL_FACES, FACE_DOWN, FACE_WEST};
        let (_d, st) = store();
        let mut chunk = floor_chunk(0, 0, 39);
        let first = commit_l0(&st, &[voxelize_chunk(&mut chunk, 0, true, 10)], class_table()).unwrap();
        assert!(!first.l0.is_empty());
        assert!(first.reach.iter().all(|r| r.1 == ALL_FACES), "a section that was not there reaches every neighbour");
        assert_eq!(first.reach.iter().map(|r| r.0).collect::<Vec<_>>(), first.l0, "one entry per written section, in order");
        let row0 = first.l0.iter().copied().find(|k| k.y() == 0).unwrap();
        let reach_of = |c: &mut Chunk| -> u8 {
            let r = commit_l0(&st, &[voxelize_chunk(c, 0, true, 11)], class_table()).unwrap();
            r.reach.into_iter().find(|e| e.0 == row0).map_or(255, |e| e.1)
        };
        // deep inside the section (chunk x 8, y 20, z 8): only its own mesh changes
        chunk.set_block(8, 20, 8, GLASS, 0, true);
        assert_eq!(reach_of(&mut chunk), 0);
        // on the west border of the section, and low in it
        chunk.set_block(0, 20, 8, GLASS, 0, true);
        assert_eq!(reach_of(&mut chunk), 1 << FACE_WEST);
        chunk.set_block(8, 2, 8, GLASS, 0, true);
        assert_eq!(reach_of(&mut chunk), 1 << FACE_DOWN);
        // nothing changed: nothing written
        assert_eq!(reach_of(&mut chunk), 255);
    }

    /// The mip of `parent` computed straight from the store's children with the L1 rule.
    fn expect_mip(st: &LodStore, parent: SectionKey) -> Section {
        let kids: Vec<Option<Section>> = (0..8).map(|i| st.get(parent.child(i)).unwrap()).collect();
        let refs: [Option<&Section>; 8] = std::array::from_fn(|i| kids[i].as_ref());
        downsample(parent, &refs, class_table())
    }

    #[test]
    fn the_pyramid_above_an_ingested_region_matches_the_mip_rule() {
        let (_d, st) = store();
        // a 4 x 4 chunk region (two L0 sections a side) with water, glass, a plant and a torch on a hilly floor
        let mut cols = Vec::new();
        for cx in 0..4 {
            for cz in 0..4 {
                let mut c = floor_chunk(cx, cz, 30 + (cx * 3 + cz) % 7);
                c.set_block(2, 45, 2, WATER, 0, true);
                c.set_block(3, 33, 3, GLASS, 0, true);
                c.set_block(4, 41, 4, TALLGRASS, 0, true);
                c.set_block(5, 41, 5, TORCH, 0, true);
                cols.push(voxelize_chunk(&mut c, 0, true, 50));
            }
        }
        let touched = commit_columns(&st, &cols, DEFAULT_TOP_LEVEL).unwrap();
        let levels: std::collections::BTreeSet<u8> = touched.iter().map(|k| k.level()).collect();
        assert_eq!(levels.into_iter().collect::<Vec<_>>(), vec![0, 1, 2, 3, 4, 5], "every level up to the top was built");
        // every stored section above L0 equals the rule applied to its stored children
        let mut checked = 0;
        for id in st.region_ids() {
            for k in st.region_keys(id) {
                if k.level() >= 1 {
                    let have = st.get(k).unwrap().unwrap();
                    assert!(have.to_dense() == expect_mip(&st, k).to_dense(), "{k:?} is the mip of its children");
                    checked += 1;
                }
            }
        }
        assert!(checked >= 5, "{checked} mips checked");
        // hand check: the torch never appears above L0; LOD-SNOWGRASS: the tall grass may stay as its plant mark at levels 1 and 2 (a plant voxel of the tall grass state), and is
        // gone from level 3 up
        let t = class_table();
        for level in [1u8, 2] {
            for v in st.get(SectionKey::new(0, level, 0, 0, 0)).unwrap().unwrap().to_dense() {
                if t.class(v) == Class::Plant {
                    assert_eq!(voxel::state(v), 31 << 4 | 1, "level {level}: only the tall grass mark is a plant above L0");
                }
            }
        }
        let l3 = st.get(SectionKey::new(0, 3, 0, 0, 0)).unwrap().unwrap();
        assert!(l3.to_dense().iter().all(|&v| t.class(v) != Class::Plant), "no plants from level 3 up");
    }

    #[test]
    fn a_block_change_updates_every_level() {
        let (_d, st) = store();
        // a 32 x 32 x 32 cube of stone = one L0 section, so one voxel of every higher level
        let cube = |id: i32| {
            let mut cols = Vec::new();
            for (cx, cz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let mut c = Chunk::empty(cx, cz);
                for x in 0..16 {
                    for z in 0..16 {
                        for y in 0..32 {
                            c.set_block(x, y, z, id, 0, true);
                        }
                    }
                }
                cols.push(voxelize_chunk(&mut c, 0, true, 5));
            }
            cols
        };
        commit_columns(&st, &cube(STONE), DEFAULT_TOP_LEVEL).unwrap();
        let versions: Vec<u32> = (0..=5).map(|l| st.get(SectionKey::new(0, l, 0, 0, 0)).unwrap().unwrap().version()).collect();
        for l in 1..=5u8 {
            let s = st.get(SectionKey::new(0, l, 0, 0, 0)).unwrap().unwrap();
            // (the 32-block cube is 32 >> l voxels wide at level l)
            let edge = 32usize >> l;
            assert_eq!(voxel::block_id(at(&s, 0, 0, 0)), STONE as u16, "level {l}");
            assert_eq!(voxel::block_id(at(&s, edge - 1, edge - 1, edge - 1)), STONE as u16, "level {l}: the far corner of the cube");
            assert!(voxel::is_air(at(&s, edge, 0, 0)), "level {l}: beyond the cube");
        }
        // every block of the cube changes
        let touched = commit_columns(&st, &cube(DIRT), DEFAULT_TOP_LEVEL).unwrap();
        for l in 0..=5u8 {
            let s = st.get(SectionKey::new(0, l, 0, 0, 0)).unwrap().unwrap();
            assert_eq!(voxel::block_id(at(&s, 0, 0, 0)), DIRT as u16, "level {l} follows");
            assert_ne!(s.version(), versions[l as usize], "level {l} got a new version");
            assert!(touched.contains(&SectionKey::new(0, l, 0, 0, 0)), "level {l} is reported");
        }
        // the same data again changes nothing
        assert!(commit_columns(&st, &cube(DIRT), DEFAULT_TOP_LEVEL).unwrap().is_empty());
    }

    #[test]
    fn one_block_stops_where_the_coarse_view_does_not_change() {
        let (_d, st) = store();
        let mut c = floor_chunk(0, 0, 39);
        commit_columns(&st, &[voxelize_chunk(&mut c, 0, true, 1)], DEFAULT_TOP_LEVEL).unwrap();
        let l3 = st.get(SectionKey::new(0, 3, 0, 0, 0)).unwrap().unwrap().version();
        // a torch on the grass: a plant, invisible from L1 up, so the pyramid stops at L0
        c.set_block(8, 40, 8, TORCH, 0, true);
        let touched = commit_columns(&st, &[voxelize_chunk(&mut c, 0, true, 2)], DEFAULT_TOP_LEVEL).unwrap();
        assert!(touched.iter().all(|k| k.level() <= 1), "{touched:?}");
        assert_eq!(st.get(SectionKey::new(0, 3, 0, 0, 0)).unwrap().unwrap().version(), l3);
    }

    #[test]
    fn tall_bounds_reach_the_deep_and_high_rows() {
        let (_d, st) = store();
        let mut c = Chunk::empty(0, 0);
        c.adopt_bounds(WorldBounds::TALL);
        assert!(c.set_block(1, -100, 1, STONE, 0, true));
        assert!(c.set_block(2, 300, 2, STONE, 0, true));
        assert!(c.set_block(3, 511, 3, STONE, 0, true));
        let col = voxelize_chunk(&mut c, 0, true, 9);
        assert_eq!((col.min_sy, col.slabs.len()), (-4, 20), "-128..512 is twenty rows");
        assert_eq!(col.solid_rows(), 3);
        commit_columns(&st, &[col], DEFAULT_TOP_LEVEL).unwrap();
        // y -100 = row -4 (-128..-97) local 28; y 300 = row 9 local 12; y 511 = row 15 local 31
        for (row, ly, x) in [(-4, 28, 1), (9, 12, 2), (15, 31, 3)] {
            let s = st.get(SectionKey::new(0, 0, 0, row, 0)).unwrap().unwrap_or_else(|| panic!("row {row}"));
            assert_eq!(voxel::block_id(at(&s, x, ly, x)), STONE as u16, "row {row}");
        }
        // the pyramid reaches the top level on the same rows
        assert!(st.get(SectionKey::new(0, 5, 0, -1, 0)).unwrap().is_some() || st.get(SectionKey::new(0, 5, 0, 0, 0)).unwrap().is_some());
    }

    #[test]
    fn empty_and_unloaded_columns_do_not_crash() {
        let (_d, st) = store();
        let mut empty = Chunk::empty(-3, 7);
        let col = voxelize_chunk(&mut empty, 0, true, 1);
        assert_eq!(col.solid_rows(), 0);
        // (an empty chunk is real air: every row is stored as known air, so the mips above and the seed fill leave the column empty)
        assert!(!commit_columns(&st, &[col], DEFAULT_TOP_LEVEL).unwrap().is_empty());
        assert!(st.section_count() >= 8);
        assert!(st.get(SectionKey::new(0, 0, -2, 3, 3)).unwrap().is_some_and(|s| s.is_all_air() && !s.is_no_data()));
        assert!(commit_columns(&st, &[], DEFAULT_TOP_LEVEL).unwrap().is_empty());
        // a chunk without sky light (the Nether) and one with short arrays
        let mut dark = Chunk::empty(0, 0);
        dark.set_block(0, 5, 0, STONE, 0, false);
        dark.biomes.clear();
        let col = voxelize_chunk(&mut dark, -1, false, 1);
        let v = col.slabs[0].as_ref().unwrap()[5 << 8];
        assert_eq!((voxel::block_id(v), voxel::biome(v), voxel::sky_light(v)), (STONE as u16, 1, 0));
    }

    #[test]
    fn negative_chunks_land_in_the_right_sections_and_the_store_survives_a_reopen() {
        let d = tempfile::tempdir().unwrap();
        let k;
        {
            let st = LodStore::open(d.path(), 0).unwrap();
            let col = voxelize_chunk(&mut floor_chunk(-1, -1, 10), 0, true, 77);
            k = col.key(0);
            assert_eq!(k, SectionKey::new(0, 0, -1, 0, -1), "chunk (-1,-1) is the high quarter of section (-1,-1)");
            commit_columns(&st, &[col], DEFAULT_TOP_LEVEL).unwrap();
        }
        let st = LodStore::open(d.path(), 0).unwrap();
        let s = st.get(k).unwrap().expect("persisted");
        assert_eq!(voxel::block_id(at(&s, 16 + 3, 10, 16 + 3)), GRASS as u16);
        assert!(voxel::is_air(at(&s, 3, 10, 3)), "chunk (-2,-2)'s quarter was never ingested");
        assert_eq!((s.source, s.stamp), (Source::Real, 77));
        assert!(st.get(k.parent().unwrap()).unwrap().is_some(), "and its mips");
    }

    /// LOD data audit H1: a real chunk with an empty row stores that row as known air: the seed hills of the level-1 node over it are gone, and a pillar
    /// removed later leaves no seed behind; the unexplored quarters keep the seed.
    #[test]
    fn real_empty_rows_replace_the_seed_terrain_in_the_mips() {
        let (_d, st) = store();
        let t = class_table();
        // a seed node at level 1: stone in row 1 (L1 y 1 = world 64..127) over the chunk's quarter (voxels x, z < 8) and over unexplored land (x, z >= 32)
        let seed_key = SectionKey::new(0, 1, 0, 1, 0);
        let mut seed = Section::empty(seed_key, Source::Seed, 9);
        seed.set(2, 3, 2, voxel::pack((STONE << 4) as u16, 1, 0xF0));
        seed.set(20, 3, 20, voxel::pack((STONE << 4) as u16, 1, 0xF0));
        seed.refresh(t);
        st.put(&seed).unwrap();
        // the real chunk (0, 0): floor to y = 39, rows 2 and 3 (y 64..127) hold no block
        let col = voxelize_chunk(&mut floor_chunk(0, 0, 39), 0, true, 5);
        let keys = commit_columns(&st, &[col], DEFAULT_TOP_LEVEL).unwrap();
        let l0_row2 = st.get(SectionKey::new(0, 0, 0, 2, 0)).unwrap().expect("known air is stored");
        assert!(l0_row2.is_all_air() && !l0_row2.is_no_data());
        assert!(keys.contains(&SectionKey::new(0, 0, 0, 2, 0)));
        let l1 = st.get(seed_key).unwrap().expect("the level-1 node stays: unexplored land has seed terrain");
        assert!(voxel::is_air(l1.get(2, 3, 2)), "the seed hill over the explored chunk is gone: {:#x}", l1.get(2, 3, 2));
        assert_eq!(voxel::block_id(l1.get(20, 3, 20)), STONE as u16, "the unexplored quarter keeps its seed terrain");
        // a pillar in the chunk (row 2), then removed again
        let mut c = floor_chunk(0, 0, 39);
        for y in 64..80 {
            c.set_block(2, y, 2, STONE, 0, true);
        }
        commit_columns(&st, &[voxelize_chunk(&mut c, 0, true, 6)], DEFAULT_TOP_LEVEL).unwrap();
        let l1 = st.get(seed_key).unwrap().unwrap();
        assert_eq!(voxel::block_id(l1.get(1, 0, 1)), STONE as u16, "the pillar shows at level 1");
        commit_columns(&st, &[voxelize_chunk(&mut floor_chunk(0, 0, 39), 0, true, 7)], DEFAULT_TOP_LEVEL).unwrap();
        let l1 = st.get(seed_key).unwrap().unwrap();
        assert!(voxel::is_air(l1.get(1, 0, 1)), "the removed pillar is gone from the mip");
        assert_eq!(voxel::block_id(l1.get(20, 3, 20)), STONE as u16);
    }

    /// LOD data audit M3: a drained ocean (real air with biome 0, sky 15) is not "no data".
    #[test]
    fn real_air_over_an_ocean_column_is_not_no_data() {
        let mut c = floor_chunk(0, 0, 39);
        c.biomes = vec![0; 256];
        let col = voxelize_chunk(&mut c, 0, true, 1);
        let row2 = col.slabs[2].as_ref();
        // the row holds no block: None; committed it is KNOWN_AIR, never OPEN_AIR
        assert!(row2.is_none());
        let (_d, st) = store();
        commit_columns(&st, &[col], DEFAULT_TOP_LEVEL).unwrap();
        let s = st.get(SectionKey::new(0, 0, 0, 2, 0)).unwrap().unwrap();
        assert_eq!(s.get(3, 3, 3), voxel::KNOWN_AIR);
        assert_ne!(s.get(3, 3, 3), voxel::OPEN_AIR);
        assert_eq!(s.get(20, 3, 20), voxel::OPEN_AIR, "the quarter no chunk wrote stays no data");
    }

    /// LOD-PT0718-A (L-b, L-c): a voxel in a band cell the client has a definition for carries the cell's id, so the tint clipmap reads the band's colours; a cell without a
    /// definition, a chunk without cells and a world without definitions keep the column biome.
    #[test]
    fn a_voxel_in_a_defined_band_cell_carries_the_cells_biome() {
        let _g = crate::client_bands::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut c = floor_chunk(0, 0, 39);
        c.biomes = vec![1; 256];
        let mut cells = crate::band_cells::BiomeCells::new();
        // the cell x 0..3, z 0..3, y 36..39 (section 2, cell row 1) is band 200 (defined); the cell x 4..7 of the same row is band 201 (no definition)
        cells.set(0, 36, 0, 200);
        cells.set(4, 36, 0, 201);
        c.biome3d = Some(Box::new(cells));
        let band = crate::client_bands::ClientBand { biome: crate::biome::Biome::by_id(1).unwrap(), grass: 0x11_2233, foliage: 0x44_5566, water: 0x77_8899, sky: 0, fog: 0 };
        let biome_at = |col: &ChunkColumn, x: usize, y: usize, z: usize| {
            let slab = col.slabs[(y as i32 / 32 - col.min_sy) as usize].as_ref().unwrap();
            voxel::biome(slab[((y % 32) << 8) | (z << 4) | x])
        };
        crate::client_bands::set(vec![(200, band)]);
        let col = voxelize(&ChunkSnapshot::take(&c), 0, true, 1);
        assert_eq!(biome_at(&col, 1, 37, 1), 200, "the cell's id");
        assert_eq!(biome_at(&col, 5, 37, 1), 1, "no definition for 201: the column's biome");
        assert_eq!(biome_at(&col, 1, 40, 1), 1, "another cell row of the same columns");
        assert_eq!(biome_at(&col, 9, 37, 9), 1);
        // the clipmap's feed: the top block (the grass at y 39, the last row of cell row 1) stands in the defined cell; the next column's cell has no definition
        c.populate_height_map(true);
        assert_eq!(c.get_height(0, 0), 40);
        assert_eq!(tint_biomes(&c)[0], 200, "the grass top block stands in a defined cell");
        assert_eq!(tint_biomes(&c)[5], 1, "band 201 has no definition");
        assert_eq!(tint_biomes(&c)[8 << 4 | 8], 1);
        // no definitions at all: the cells are not read
        crate::client_bands::clear();
        let col = voxelize(&ChunkSnapshot::take(&c), 0, true, 1);
        assert_eq!(biome_at(&col, 1, 37, 1), 1);
        assert_eq!(tint_biomes(&c), c.biomes);
    }

    /// LOD-PT0718-A (L-e): the plains village well (cobblestone box with water, fence posts, cobblestone roof, gravel ring) through the voxelizer, the mips and the mesher:
    /// the roof's top face is never dark (sky light under 8) at any level (the mean light of a coarse group takes no part in a face's light: the face takes the voxel in front of it), and
    /// the blocks seen are the well's own (cobblestone, fence, gravel, water, the grass), never another block.
    #[test]
    fn a_village_well_has_no_dark_or_foreign_faces_at_any_level() {
        use mc_lod::mesh::{mesh_section, unpack_quad, Neighbors};
        let (_d, st) = store();
        let mut c = floor_chunk(0, 0, 62);
        // (the sky light above the ground is full; the roof shades the 2 x 2 under it)
        let (x0, y0, z0) = (4, 52, 4);
        let mut put = |x: i32, y: i32, z: i32, id: i32| {
            c.set_block(x0 + x, y0 + y, z0 + z, id, 0, true);
        };
        for x in 1..=4 {
            for z in 1..=4 {
                for y in 0..=12 {
                    let edge = x == 1 || x == 4 || z == 1 || z == 4;
                    put(x, y, z, if edge { 4 } else { WATER });
                }
            }
        }
        for (x, z) in [(2, 2), (3, 2), (2, 3), (3, 3)] {
            put(x, 12, z, 0);
        }
        for (x, y, z) in [(1, 13, 1), (1, 14, 1), (4, 13, 1), (4, 14, 1), (1, 13, 4), (1, 14, 4), (4, 13, 4), (4, 14, 4)] {
            put(x, y, z, 85);
        }
        for x in 1..=4 {
            for z in 1..=4 {
                put(x, 15, z, 4);
            }
        }
        for z in 0..=5 {
            for x in 0..=5 {
                if x == 0 || x == 5 || z == 0 || z == 5 {
                    put(x, 11, z, 13);
                    put(x, 12, z, 0);
                }
            }
        }
        for x in 0..16 {
            for z in 0..16 {
                for y in 64..96 {
                    let under_roof = (5..=8).contains(&x) && (5..=8).contains(&z) && y <= y0 + 15 + 8;
                    if let Some(s) = c.section_at_mut(y) {
                        s.set_sky_light(x, y & 15, z, if under_roof && y <= y0 + 15 { 0 } else { 15 });
                    }
                }
            }
        }
        commit_columns(&st, &[voxelize_chunk(&mut c, 0, true, 1)], DEFAULT_TOP_LEVEL).unwrap();
        let table = class_table();
        let mut dark = Vec::new();
        let mut states = std::collections::BTreeSet::new();
        for level in 0..=3u8 {
            for sy in 1..3 {
                let Some(sec) = st.get(SectionKey::new(0, level, 0, sy, 0)).unwrap() else { continue };
                let m = mesh_section(&sec, &Neighbors::default(), table, &|_, _| false);
                for q in &m.solid {
                    let (x, y, z, w, h, face, state, light, _) = unpack_quad(*q);
                    let _ = (x, z, w, h);
                    let wy = (sy as i64 * 32 + y as i64) << level;
                    if wy < 63 {
                        continue;
                    }
                    states.insert((level, state >> 4));
                    // (the faces under the roof are dark in the real world too; the roof's own top face, the posts' tops, the ring and the pool are in the open)
                    if (light >> 4) < 8 && face == mc_lod::mesh::FACE_UP && wy >= 66 {
                        dark.push((level, face, wy, state >> 4, light));
                    }
                }
            }
        }
        assert!(dark.is_empty(), "dark top faces of the roof: {dark:?} (blocks seen: {states:?})");
        assert!(states.iter().all(|&(_, b)| matches!(b, 4 | 85 | 13 | 9 | 2 | 1 | 3)), "foreign blocks: {states:?}");
    }
}
