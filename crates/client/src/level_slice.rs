//! SOD-1 (docs/research/SODIUM_PLAN.md): the mesher's level slice. Not vanilla's data structure; the mesh it gives is vanilla's, byte for byte.
//!
//! `RenderChunk.compile` reads the world cell by cell through `WorldRegion`: a chunk lookup, a section lookup and a nibble pick for every read.
//! A section's compile makes tens of thousands of reads of the cells in and just round the section. A [`LevelSlice`] copies those cells once per
//! compile into one flat array - block id, metadata and the three light values the mesher asks for - and [`ChunkMapView`] answers a read from it
//! when the cell is inside, and as before (the chunk path, with its bound flags) when it is not.
//!
//! The light values are what `ChunkMapView` would have computed for the cell, not the raw nibbles: `light()` and `raw_brightness_with()` differ
//! for a section that is not there (sky access by the height map, or sky 15), so each cell stores the answer of each. The biome ids are the
//! column's. With the client relight's overlay on the light of the cells is not copied (the overlay is read per query), only ids, metadata and
//! biomes. A section whose arrays are not the standard length (the world would panic reading it) or a sky-lit view over a section without sky
//! light make no slice at all: the reads then raise what they always raised.
//!
//! The slice covers the section widened by `MARGIN` cells on every side, within the 3 x 3 columns of the view's window and the sections
//! `sy - 1 ..= sy + 1` (the part of the world a `mesh_ahead::MeshInput` copies, so a read the slice answers never was an escape).

use crate::block_renderer::ChunkMapView;
use mc_core::chunk::{Chunk, Section};
use std::cell::RefCell;
use std::sync::atomic::{AtomicU8, Ordering};

/// Cells round the section the slice holds (the face and AO samples are one cell away; the light neighbour rule reaches one more and falls back).
/// At most 16 (the window of columns, the sections one above and below). The bench (SOD-1, aws, 7 rounds interleaved) found 1 the cheapest of 1, 2 and 3.
static MARGIN: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(1);

#[cfg(test)]
pub fn set_margin(m: i32) {
    MARGIN.store(m.clamp(0, 16), Ordering::Relaxed);
}

/// How the mesher reads the world (tests and the bench flip it; the mesh is the same in every mode).
/// 0: through the chunk map as `WorldRegion` does, 1: a slice of ids, metadata and biomes only, 2: the full slice.
static MODE: AtomicU8 = AtomicU8::new(2);

#[cfg(test)]
pub fn set_mode(mode: u8) {
    MODE.store(mode, Ordering::Relaxed);
}

pub fn mode() -> u8 {
    MODE.load(Ordering::Relaxed)
}

/// What the mesher reads of one cell.
#[derive(Clone, Copy, Default)]
struct Cell {
    meta: u8,
    /// `ChunkMapView::light(true, ..)` (with `has_sky` applied for a section that is there).
    sky: u8,
    /// `ChunkMapView::light(false, ..)`.
    blk: u8,
    /// `ChunkMapView::raw_brightness_with`'s base case.
    raw: u8,
}

/// The arrays of a slice: cells, column biomes, block ids.
type SliceArrays = (Vec<Cell>, Vec<u8>, Vec<u16>);

thread_local! {
    /// The arrays of slices that were dropped (a compile makes one per section).
    static POOL: RefCell<Vec<SliceArrays>> = const { RefCell::new(Vec::new()) };
}

pub struct LevelSlice {
    x0: i32,
    y0: i32,
    z0: i32,
    nx: usize,
    ny: usize,
    nz: usize,
    cells: Vec<Cell>,
    /// SOD-23: the block ids apart from the rest of the cell (the face tests of a compile read ids alone: a third of the cache lines of a 6-byte cell).
    ids: Vec<u16>,
    /// Whether `sky` / `blk` / `raw` are filled (not with the client relight's overlay on).
    light: bool,
    /// The column biome ids, `nz * nx`.
    biomes: Vec<u8>,
}

impl Drop for LevelSlice {
    fn drop(&mut self) {
        let (c, b, i) = (std::mem::take(&mut self.cells), std::mem::take(&mut self.biomes), std::mem::take(&mut self.ids));
        POOL.with(|p| {
            let mut p = p.borrow_mut();
            if p.len() < 4 {
                p.push((c, b, i));
            }
        });
    }
}

/// Whether the arrays of a section are the length every read assumes.
fn standard(s: &Section, has_sky: bool) -> bool {
    s.blocks.len() == 4096
        && s.data.len() == 2048
        && s.block_light.len() == 2048
        && s.add.as_ref().is_none_or(|a| a.len() == 2048)
        && (!has_sky || s.sky_light.as_ref().is_some_and(|l| l.len() == 2048))
}

#[inline(always)]
fn nib(a: &[u8], i: usize) -> u8 {
    (a[i >> 1] >> ((i & 1) << 2)) & 15
}

impl LevelSlice {
    /// The slice for the section `(cx, sy, cz)` of the view's window, or None where the mode is 0, the view has no window, or a section cannot
    /// be copied (see the module docs).
    pub fn build(view: &ChunkMapView<'_>, cx: i32, sy: i32, cz: i32) -> Option<Self> {
        let mode = mode();
        if mode == 0 {
            return None;
        }
        let (wx0, wz0, win) = view.window.as_ref()?;
        if *wx0 != cx.wrapping_sub(1) || *wz0 != cz.wrapping_sub(1) {
            return None;
        }
        // a section without a block draws nothing and the compile only scans it: no slice (building one would cost more than the scan)
        let centre = win[4].and_then(|c| c.section_at(sy * 16))?;
        if centre.blocks.iter().all(|&b| b == 0) && centre.add.as_ref().is_none_or(|a| a.iter().all(|&b| b == 0)) {
            return None;
        }
        let has_sky = view.has_sky;
        let light = mode >= 2 && view.overlay.is_none();
        // the columns the slice reads from: the window's, and their sections within one of `sy`
        // (WG-D6: the world's section range, the centre chunk's: 0..16 for vanilla bounds)
        let bounds = win[4]?.bounds();
        let (smin, smax) = (bounds.min_section(), bounds.max_section() - 1);
        for c in win.iter().flatten() {
            for s in (sy - 1).max(smin)..=(sy + 1).min(smax) {
                if c.section_at(s * 16).is_some_and(|s| !standard(s, has_sky)) {
                    return None;
                }
            }
            if c.biomes.len() != 256 || (light && c.height_map.len() != 256) {
                return None;
            }
        }
        let margin = MARGIN.load(Ordering::Relaxed);
        let (ox, oy, oz) = (cx.wrapping_mul(16), sy * 16, cz.wrapping_mul(16));
        let (x0, z0) = (ox - margin, oz - margin);
        let y0 = (oy - margin).max(bounds.min_y);
        let y1 = (oy + 16 + margin).min(bounds.max_y);
        let (nx, ny, nz) = ((16 + 2 * margin) as usize, (y1 - y0) as usize, (16 + 2 * margin) as usize);
        let (mut cells, mut biomes, mut ids) = POOL.with(|p| p.borrow_mut().pop()).unwrap_or_default();
        cells.clear();
        cells.resize(nx * ny * nz, Cell::default());
        ids.clear();
        ids.resize(nx * ny * nz, 0);
        biomes.clear();
        biomes.resize(nx * nz, 1);
        // each of the (up to) 9 columns: its part of the slice
        for (i, col) in win.iter().enumerate() {
            let Some(c) = col else { continue };
            let (dx, dz) = (i as i32 % 3 - 1, i as i32 / 3 - 1);
            let (cbx, cbz) = (ox + dx * 16, oz + dz * 16);
            // the column's x and z cells inside the slice
            let (xa, xb) = ((x0).max(cbx), (x0 + nx as i32).min(cbx + 16));
            let (za, zb) = ((z0).max(cbz), (z0 + nz as i32).min(cbz + 16));
            if xa >= xb || za >= zb {
                continue;
            }
            for z in za..zb {
                for x in xa..xb {
                    biomes[(z - z0) as usize * nx + (x - x0) as usize] = c.biomes[((z & 15) << 4 | (x & 15)) as usize];
                }
            }
            for s in (sy - 1).max(smin)..=(sy + 1).min(smax) {
                let (sya, syb) = ((s * 16).max(y0), (s * 16 + 16).min(y1));
                if sya >= syb {
                    continue;
                }
                match c.section_at(s * 16) {
                    Some(sec) => Self::fill_section(&mut cells, &mut ids, sec, light, has_sky, (x0, y0, z0), (nx, nz), (xa, xb), (sya, syb), (za, zb)),
                    None => {
                        if light {
                            Self::fill_empty(&mut cells, c, has_sky, (x0, y0, z0), (nx, nz), (xa, xb), (sya, syb), (za, zb));
                        }
                    }
                }
            }
        }
        Some(Self { x0, y0, z0, nx, ny, nz, cells, ids, light, biomes })
    }

    /// The cells of a section that is there.
    #[allow(clippy::too_many_arguments)]
    fn fill_section(
        cells: &mut [Cell],
        ids: &mut [u16],
        sec: &Section,
        light: bool,
        has_sky: bool,
        (x0, y0, z0): (i32, i32, i32),
        (nx, nz): (usize, usize),
        (xa, xb): (i32, i32),
        (ya, yb): (i32, i32),
        (za, zb): (i32, i32),
    ) {
        let sky = if light && has_sky { sec.sky_light.as_deref() } else { None };
        // (SECTION-UNIFORM: the nibble arrays resolved to slices once, not per cell)
        let (data, blk_light): (&[u8], &[u8]) = (&sec.data, &sec.block_light);
        for y in ya..yb {
            for z in za..zb {
                let base = ((y & 15) << 8 | (z & 15) << 4) as usize;
                let row = ((y - y0) as usize * nz + (z - z0) as usize) * nx;
                for x in xa..xb {
                    let i = base | (x & 15) as usize;
                    let mut id = sec.blocks[i] as u16;
                    if let Some(add) = &sec.add {
                        id |= (nib(add, i) as u16) << 8;
                    }
                    let at = row + (x - x0) as usize;
                    ids[at] = id;
                    let cell = &mut cells[at];
                    cell.meta = nib(data, i);
                    if light {
                        let s = sky.map_or(0, |l| nib(l, i));
                        let b = nib(blk_light, i);
                        cell.sky = s;
                        cell.blk = b;
                        cell.raw = s.max(b);
                    }
                }
            }
        }
    }

    /// The cells of a section that is not there (air): `light()` gives the sky 15 above the height map and nothing else, the raw brightness 15 with
    /// sky light.
    #[allow(clippy::too_many_arguments)]
    fn fill_empty(
        cells: &mut [Cell],
        c: &Chunk,
        has_sky: bool,
        (x0, y0, z0): (i32, i32, i32),
        (nx, nz): (usize, usize),
        (xa, xb): (i32, i32),
        (ya, yb): (i32, i32),
        (za, zb): (i32, i32),
    ) {
        for y in ya..yb {
            // (WG-D6: below the core band a missing section is dark, `ChunkMapView::raw_brightness_with`)
            let raw = if has_sky && y >= 0 { 15 } else { 0 };
            for z in za..zb {
                let row = ((y - y0) as usize * nz + (z - z0) as usize) * nx;
                for x in xa..xb {
                    let cell = &mut cells[row + (x - x0) as usize];
                    cell.sky = if c.has_sky_access_at(x & 15, y, z & 15) { 15 } else { 0 };
                    cell.blk = 0;
                    cell.raw = raw;
                }
            }
        }
    }

    #[inline(always)]
    fn index(&self, x: i32, y: i32, z: i32) -> Option<usize> {
        let (dx, dy, dz) = (x.wrapping_sub(self.x0) as u32 as usize, y.wrapping_sub(self.y0) as u32 as usize, z.wrapping_sub(self.z0) as u32 as usize);
        if dx < self.nx && dy < self.ny && dz < self.nz {
            Some((dy * self.nz + dz) * self.nx + dx)
        } else {
            None
        }
    }

    /// `getBlock` of a cell inside the slice (y inside the world's bounds).
    #[inline(always)]
    pub fn block(&self, x: i32, y: i32, z: i32) -> Option<i32> {
        self.index(x, y, z).map(|i| self.ids[i] as i32)
    }

    /// SOD-23: `getBlock` of the 16 cells (x .. x + 16, y, z) when all of them are inside the slice (the compile's scan of its own section).
    #[inline]
    pub fn block_row(&self, x: i32, y: i32, z: i32) -> Option<[u16; 16]> {
        let i = self.index(x, y, z)?;
        if x.wrapping_sub(self.x0) as u32 as usize + 16 > self.nx {
            return None;
        }
        let mut row = [0u16; 16];
        row.copy_from_slice(&self.ids[i..i + 16]);
        Some(row)
    }

    /// MESH-BITMASK: for the section whose lowest block is `(ox, oy, oz)`, one `u16` per row `(y - oy) * 16 + (z - oz)`, bit `x - ox` set when the cell is a
    /// plain cube of layer 0 (`burial_class`) whose six neighbours are all `solid_render` as `BlockRenderer::is_solid_render_at` reads them: `tesselate_in_world`
    /// draws nothing for it. The neighbours outside the section are read as the renderer reads them (the slice where it holds the cell, else the view); only
    /// the six face neighbours of the section's cells are read (no corner or edge cell of the 18 x 18 x 18 box).
    pub fn buried_rows(&self, view: &ChunkMapView<'_>, ox: i32, oy: i32, oz: i32, fancy: bool) -> [u16; 256] {
        use crate::block_renderer::{burial_class, BlockView};
        // solid bits of the 18 x 18 rows (x - ox + 1 is the bit), candidate bits of the 16 x 16 rows of the section
        let mut solid = [0u32; 324];
        let mut cand = [0u16; 256];
        for yy in 0..18usize {
            for zz in 0..18usize {
                let (y, z) = (oy - 1 + yy as i32, oz - 1 + zz as i32);
                let (iy, iz) = ((1..=16).contains(&yy), (1..=16).contains(&zz));
                if !iy && !iz {
                    continue;
                }
                let mut bits = 0u32;
                if iy && iz {
                    let mut cb = 0u16;
                    let row = self.block_row(ox, y, z);
                    for i in 0..16usize {
                        let id = match &row {
                            Some(r) => r[i] as i32,
                            None => view.get_block(ox + i as i32, y, z),
                        };
                        let (s, c) = burial_class(id, fancy);
                        bits |= (s as u32) << (i + 1);
                        cb |= (c as u16) << i;
                    }
                    for (xx, x) in [(0u32, ox - 1), (17, ox + 16)] {
                        bits |= (burial_class(view.get_block(x, y, z), fancy).0 as u32) << xx;
                    }
                    cand[(yy - 1) * 16 + zz - 1] = cb;
                } else {
                    for i in 0..16usize {
                        bits |= (burial_class(view.get_block(ox + i as i32, y, z), fancy).0 as u32) << (i + 1);
                    }
                }
                solid[yy * 18 + zz] = bits;
            }
        }
        let mut out = [0u16; 256];
        for y in 0..16usize {
            for z in 0..16usize {
                let c = cand[y * 16 + z];
                if c == 0 {
                    continue;
                }
                let (yy, zz) = (y + 1, z + 1);
                let s = solid[yy * 18 + zz];
                let (west, east) = ((s & 0xFFFF) as u16, ((s >> 2) & 0xFFFF) as u16);
                let at = |a: usize, b: usize| ((solid[a * 18 + b] >> 1) & 0xFFFF) as u16;
                out[y * 16 + z] = c & west & east & at(yy - 1, zz) & at(yy + 1, zz) & at(yy, zz - 1) & at(yy, zz + 1);
            }
        }
        out
    }

    #[inline(always)]
    pub fn metadata(&self, x: i32, y: i32, z: i32) -> Option<i32> {
        self.index(x, y, z).map(|i| self.cells[i].meta as i32)
    }

    /// `ChunkMapView::light(sky, ..)` of a cell inside the slice, when the slice holds light.
    #[inline(always)]
    pub fn light(&self, sky: bool, x: i32, y: i32, z: i32) -> Option<i32> {
        if !self.light {
            return None;
        }
        self.index(x, y, z).map(|i| {
            let c = &self.cells[i];
            (if sky { c.sky } else { c.blk }) as i32
        })
    }

    /// The base case of `raw_brightness_with` for a cell inside the slice.
    #[inline(always)]
    pub fn raw(&self, x: i32, y: i32, z: i32) -> Option<i32> {
        if !self.light {
            return None;
        }
        self.index(x, y, z).map(|i| self.cells[i].raw as i32)
    }

    /// The biome id of a column inside the slice's footprint (1, plains, where the chunk is not there).
    #[inline(always)]
    pub fn biome_id(&self, x: i32, z: i32) -> Option<u8> {
        let (dx, dz) = (x.wrapping_sub(self.x0) as u32 as usize, z.wrapping_sub(self.z0) as u32 as usize);
        if dx < self.nx && dz < self.nz {
            Some(self.biomes[dz * self.nx + dx])
        } else {
            None
        }
    }
}
