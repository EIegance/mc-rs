//! Block storage of the 3D preview (WG-B3): one chunk's blocks as the generator makes them, and the rectangle of chunks the
//! mesher reads. The layout is the generator's own (`(x * 16 + z) * H + y`, `H` = 128 for the vanilla `x << 11 | z << 7 | y`; a tall
//! config's raw chunk is `H` = 256..512 high, WG-D7), so a raw chunk is moved in as it is. `H` is `ids.len() / 256`.

use std::sync::Arc;

use mc_core::band_cells::BiomeCells;
use mc_core::chunk::Chunk;
use mc_core::overworld::RawChunk;

/// The vanilla column height; a chunk is never lower.
pub const HEIGHT: usize = 128;
#[allow(dead_code)] // (the vanilla chunk size: the tests build 128-high chunks)
pub const CHUNK_BLOCKS: usize = 32768;
/// Rows of the deep band (y -128 to -1) that `ChunkBlocks::with_deep` puts under a chunk.
pub const DEEP_ROWS: usize = mc_core::deep_gen::ROWS;

/// Index of local block (x, y, z) in a vanilla-height (128) chunk array.
#[allow(dead_code)] // (the tests build 128-high chunks)
#[inline]
pub fn idx(x: usize, y: usize, z: usize) -> usize {
    (x << 11) | (z << 7) | y
}

/// What a chunk of the preview is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Terrain, surface and caves: the generator's raw chunk (no decoration).
    Raw,
    /// The finished chunk: raw plus every population that reaches it (ores, trees, lakes, structures...).
    Full,
    /// A far chunk of a big preview: terrain and surface only (a heightmap-like mesh; no caves, no decoration).
    Far,
}

/// Where a chunk of the blend preview came from (`ChunkBlocks::origin`); 0 everywhere else.
pub const ORIGIN_PLAIN: u8 = 0;
/// A chunk read from the real world.
pub const ORIGIN_REAL: u8 = 1;
/// A chunk the draft config generated inside the blend zone of real chunks.
pub const ORIGIN_BLENDED: u8 = 2;
/// A chunk the draft config generated outside every blend zone.
pub const ORIGIN_NEW: u8 = 3;

pub struct ChunkBlocks {
    pub cx: i32,
    pub cz: i32,
    pub kind: Kind,
    pub ids: Vec<u8>,
    /// Metadata nibbles, two per byte (`idx >> 1`, low nibble first); empty = all zero (a raw chunk has none).
    pub meta: Vec<u8>,
    /// Per-column biome ids, index `x | z << 4`.
    pub biomes: [u8; 256],
    /// `ORIGIN_*` (the blend preview tints and outlines by it).
    pub origin: u8,
    /// The 3D biome cells of the chunk (WG-E3: the biome tint overlay reads them), in world y.
    pub cells: Option<Arc<BiomeCells>>,
    /// World y of row 0 (0, or -128 with the deep band under the chunk).
    pub y0: i32,
}

/// Map colour of every band biome id (WG-E3): what the 3D view's biome overlay and the side view paint a band cell with.
pub type BandColors = [Option<[u8; 3]>; 256];

/// The tint colours of a custom biome (WG-F4): grass, foliage and water, as the game's mesher gives them to the blocks of a column or cell of the biome.
pub type BandTints = [Option<[[u8; 3]; 3]>; 256];

fn rgb(c: u32) -> [u8; 3] {
    [(c >> 16) as u8, (c >> 8) as u8, c as u8]
}

/// The tint table of the config's custom biomes (none for a config without).
pub fn band_tints(gen: &mc_worldgen_config::GenConfig) -> Arc<BandTints> {
    let mut t: BandTints = [None; 256];
    for b in &gen.band_biomes {
        if let Ok(id) = u8::try_from(b.id) {
            t[id as usize] = Some([rgb(b.colors.grass), rgb(b.colors.foliage), rgb(b.colors.water)]);
        }
    }
    Arc::new(t)
}

/// The map colour of a band biome: its grass colour.
pub fn band_map_color(b: &mc_worldgen_config::BandBiome) -> [u8; 3] {
    [(b.colors.grass >> 16) as u8, (b.colors.grass >> 8) as u8, b.colors.grass as u8]
}

/// The colours of the config's band biomes, and a number that changes when they do (0 for none).
pub fn band_colors(gen: &mc_worldgen_config::GenConfig) -> (Arc<BandColors>, u64) {
    let mut t: BandColors = [None; 256];
    let mut key = 0u64;
    for b in &gen.band_biomes {
        if let Ok(id) = u8::try_from(b.id) {
            let c = band_map_color(b);
            t[id as usize] = Some(c);
            key = key.wrapping_mul(0x100000001b3).wrapping_add(((id as u64) << 24) | ((c[0] as u64) << 16) | ((c[1] as u64) << 8) | c[2] as u64).wrapping_add(1);
            // (WG-F4) the foliage and water colours tint the blocks, so a change of them changes the picture too
            key = key.wrapping_mul(0x100000001b3).wrapping_add(((b.colors.foliage as u64) << 24) ^ b.colors.water as u64);
        }
    }
    (Arc::new(t), key)
}

impl ChunkBlocks {
    pub fn from_raw(cx: i32, cz: i32, kind: Kind, raw: &RawChunk) -> Self {
        Self { cx, cz, kind, ids: raw.blocks.clone(), meta: Vec::new(), biomes: raw.biomes, origin: ORIGIN_PLAIN, cells: raw.bands.as_ref().map(|c| Arc::new((**c).clone())), y0: 0 }
    }

    /// This chunk with the deep band under it (WG-D8): `deep` is the deep generator's 128-row column array of the chunk (`DeepGenerator::column`,
    /// the same `(x * 16 + z) * 128 + row` layout), so every column gets 128 rows below row 0 and the row of world y is `y + 128` from here on.
    pub fn with_deep(&self, deep: &[u8]) -> ChunkBlocks {
        assert_eq!(deep.len(), 256 * DEEP_ROWS, "a deep column array has 128 rows per column");
        let (h, nh) = (self.height(), self.height() + DEEP_ROWS);
        let mut ids = vec![0u8; 256 * nh];
        for col in 0..256 {
            ids[col * nh..col * nh + DEEP_ROWS].copy_from_slice(&deep[col * DEEP_ROWS..(col + 1) * DEEP_ROWS]);
            ids[col * nh + DEEP_ROWS..(col + 1) * nh].copy_from_slice(&self.ids[col * h..(col + 1) * h]);
        }
        let mut meta = Vec::new();
        if !self.meta.is_empty() {
            meta = vec![0u8; 256 * nh / 2];
            for col in 0..256 {
                for y in 0..h {
                    let m = self.meta_at(col >> 4, y, col & 15);
                    if m != 0 {
                        let i = col * nh + DEEP_ROWS + y;
                        meta[i >> 1] |= m << ((i & 1) * 4);
                    }
                }
            }
        }
        ChunkBlocks { cx: self.cx, cz: self.cz, kind: self.kind, ids, meta, biomes: self.biomes, origin: self.origin, cells: self.cells.clone(), y0: self.y0 - DEEP_ROWS as i32 }
    }

    /// Blocks per column of this chunk (128 unless the generator made a tall one).
    #[inline]
    pub fn height(&self) -> usize {
        self.ids.len() / 256
    }

    /// Index of local block (x, y, z) in this chunk's arrays (`y < height()`).
    #[inline]
    pub fn at(&self, x: usize, y: usize, z: usize) -> usize {
        ((x << 4) | z) * self.height() + y
    }

    /// The blocks and metadata of a loaded world chunk. The column is 128 high, or as high as the chunk's highest block needs
    /// (the high band of a tall world, WG-D7).
    pub fn from_chunk(c: &Chunk, kind: Kind) -> Self {
        let top = c.sections.iter().flatten().map(|s| s.offset_y() + 16).max().unwrap_or(0).max(c.ext.as_ref().and_then(|e| e.highest_high_offset()).map_or(0, |o| o + 16));
        let h = (top as usize).div_ceil(16).max(1) * 16;
        let h = h.max(HEIGHT);
        let mut ids = vec![0u8; 256 * h];
        let mut meta = vec![0u8; 256 * h / 2];
        let mut put = |si: usize, sec: &mc_core::chunk::Section| {
            for ly in 0..16usize {
                for z in 0..16usize {
                    for x in 0..16usize {
                        let id = sec.get_block(x as i32, ly as i32, z as i32);
                        if id == 0 {
                            continue;
                        }
                        let i = ((x << 4) | z) * h + si * 16 + ly;
                        ids[i] = id as u8;
                        let m = sec.get_metadata(x as i32, ly as i32, z as i32) as u8 & 15;
                        if m != 0 {
                            meta[i >> 1] |= m << ((i & 1) * 4);
                        }
                    }
                }
            }
        };
        for (si, sec) in c.sections.iter().enumerate() {
            if let Some(sec) = sec {
                put(si, sec);
            }
        }
        if let Some(e) = c.ext.as_ref() {
            for (sy, sec) in e.sections() {
                if sy >= 16 {
                    put(sy as usize, sec);
                }
            }
        }
        let mut biomes = [0u8; 256];
        for (o, b) in biomes.iter_mut().zip(c.biomes.iter()) {
            *o = *b;
        }
        Self { cx: c.x, cz: c.z, kind, ids, meta, biomes, origin: ORIGIN_PLAIN, cells: c.biome3d.as_ref().map(|b| Arc::new((**b).clone())), y0: 0 }
    }

    /// The block at local (x, y, z); air above the column.
    #[inline]
    pub fn id(&self, x: usize, y: usize, z: usize) -> u8 {
        if y >= self.height() {
            return 0;
        }
        self.ids[self.at(x, y, z)]
    }

    /// The band biome id of the cell holding row `row` of the local column (`lx`, `lz`), if a band rule put one there.
    #[inline]
    pub fn band_at(&self, lx: usize, row: usize, lz: usize) -> Option<u8> {
        self.cells.as_ref()?.get(lx as i32, row as i32 + self.y0, lz as i32)
    }

    #[inline]
    pub fn meta_at(&self, x: usize, y: usize, z: usize) -> u8 {
        if self.meta.is_empty() || y >= self.height() {
            0
        } else {
            let i = self.at(x, y, z);
            (self.meta[i >> 1] >> ((i & 1) * 4)) & 15
        }
    }
}

/// An n x n rectangle of chunks (some not there yet), as the mesher sees it. Cheap to clone (Arcs).
#[derive(Clone)]
pub struct Region {
    pub cx0: i32,
    pub cz0: i32,
    pub n: i32,
    pub chunks: Vec<Option<Arc<ChunkBlocks>>>,
}

impl Region {
    pub fn new(cx0: i32, cz0: i32, n: i32) -> Self {
        Self { cx0, cz0, n, chunks: vec![None; (n * n) as usize] }
    }

    pub fn slot(&self, cx: i32, cz: i32) -> Option<usize> {
        let (dx, dz) = (cx - self.cx0, cz - self.cz0);
        (dx >= 0 && dz >= 0 && dx < self.n && dz < self.n).then(|| (dx + dz * self.n) as usize)
    }

    pub fn chunk(&self, cx: i32, cz: i32) -> Option<&Arc<ChunkBlocks>> {
        self.slot(cx, cz).and_then(|i| self.chunks[i].as_ref())
    }

    pub fn set(&mut self, c: Arc<ChunkBlocks>) {
        if let Some(i) = self.slot(c.cx, c.cz) {
            self.chunks[i] = Some(c);
        }
    }

    /// Width of the region in blocks.
    pub fn width(&self) -> i32 {
        self.n * 16
    }

    /// The tallest column of the chunks that are there (never below the vanilla 128).
    pub fn height(&self) -> usize {
        self.chunks.iter().flatten().map(|c| c.height()).max().unwrap_or(HEIGHT).max(HEIGHT)
    }

    /// Block id at region-relative (x, z) and y; air outside the region or the height.
    pub fn id_rel(&self, x: i32, y: i32, z: i32) -> u8 {
        if y < 0 || x < 0 || z < 0 || x >= self.width() || z >= self.width() {
            return 0;
        }
        match &self.chunks[((x >> 4) + (z >> 4) * self.n) as usize] {
            Some(c) => c.id((x & 15) as usize, y as usize, (z & 15) as usize),
            None => 0,
        }
    }

    pub fn loaded(&self) -> usize {
        self.chunks.iter().filter(|c| c.is_some()).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_region_reads_across_chunks_and_is_air_outside() {
        let mut r = Region::new(-1, -1, 2);
        let mut c = ChunkBlocks { cx: 0, cz: 0, kind: Kind::Raw, ids: vec![0; CHUNK_BLOCKS], meta: Vec::new(), biomes: [4; 256], origin: 0, cells: None, y0: 0 };
        c.ids[idx(0, 10, 0)] = 1;
        r.set(Arc::new(c));
        assert_eq!(r.id_rel(16, 10, 16), 1);
        assert_eq!(r.id_rel(15, 10, 16), 0);
        assert_eq!(r.id_rel(-1, 10, 0), 0);
        assert_eq!(r.id_rel(0, 200, 0), 0);
        assert_eq!(r.loaded(), 1);
    }

    #[test]
    fn metadata_nibbles_pack_two_to_a_byte() {
        let mut c = ChunkBlocks { cx: 0, cz: 0, kind: Kind::Full, ids: vec![0; CHUNK_BLOCKS], meta: vec![0; CHUNK_BLOCKS / 2], biomes: [0; 256], origin: 0, cells: None, y0: 0 };
        let a = idx(3, 64, 5);
        let b = idx(3, 65, 5);
        c.meta[a >> 1] |= 7 << ((a & 1) * 4);
        c.meta[b >> 1] |= 12 << ((b & 1) * 4);
        assert_eq!((c.meta_at(3, 64, 5), c.meta_at(3, 65, 5), c.meta_at(3, 66, 5)), (7, 12, 0));
    }
}
