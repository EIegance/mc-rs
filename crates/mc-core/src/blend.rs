//! Chunk blending foundations (world gen project, WG-C1; the blending itself is WG-C2). The data layer the generator samples when it
//! makes a chunk next to chunks an older config made:
//!
//! * the **frontier** (`mc_worldgen_config::Frontier`): the chunks that existed when the active config version was switched on;
//! * the **blend summary** ([`BlendSummary`]) of a frontier chunk: per column the natural ground height (trees, plants and snow
//!   ignored), the water surface above it, the ground block and the biome, plus the chunk's generation stamp. Built lazily from
//!   the chunk on disk, cached in memory and in `worldgen/blend/r.X.Z.bin`; once built it is never rebuilt (so a new chunk's
//!   blend does not depend on what the player did to the old chunk afterwards);
//! * the **distance field** ([`BlendContext::field`]): for a chunk about to be generated, for each of the 5 x 5 points of the
//!   density grid (every 4 blocks, 0..=16), the distance to the nearest frontier column of a *foreign* chunk (one another
//!   generator made: same stamp = same terrain = seamless), that column, and the summary values there.
//!
//! The context is `None` ([`crate::world::ChunkSource::blend`]) while the active version has no frontier (a new world, or nothing
//! was there when it was switched on): the generator's cost is then one `Option` test. A chunk with no frontier chunk within
//! [`MAX_BLEND_BLOCKS`] gets `None` from [`BlendContext::field`] after at most four hash lookups.
#![deny(clippy::disallowed_methods)] // worldgen: no platform libm, use mc_jvm::det_math

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use mc_worldgen_config::{ConfigLoader, Frontier, GenConfig, GenStamp, WorldGenStore, ENGINE_VERSION};

use crate::chunk::Chunk;
use crate::region::{IoError, RandomAccess, RegionFile};

/// The widest blend zone (plan section 2): no frontier chunk further away than this has any influence.
pub const MAX_BLEND_BLOCKS: i32 = 96;
/// The narrowest blend zone.
pub const MIN_BLEND_BLOCKS: i32 = 16;
/// Chunks around the chunk searched for frontier chunks (a chunk further than this is at least [`MAX_BLEND_BLOCKS`] away from every
/// point of the density grid).
pub const SEARCH_CHUNKS: i32 = 6;
/// The density grid is 5 x 5 columns per chunk (cells of 4 blocks).
pub const GRID: usize = 5;

/// The blend width for a height difference between the old and the new terrain (plan section 2):
/// `clamp(|dH| / max_slope + biome_term, 16, 96)` blocks. `max_slope` is the steepest slope the transition may have (blocks of
/// height per block of width).
pub fn blend_width(height_diff: f32, max_slope: f32, biome_term: f32) -> f32 {
    (height_diff.abs() / max_slope.max(1e-3) + biome_term).clamp(MIN_BLEND_BLOCKS as f32, MAX_BLEND_BLOCKS as f32)
}

// --- summaries -------------------------------------------------------------------------------------------------------------

/// What the generator needs to know about an old chunk, per column (index `z * 16 + x`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlendSummary {
    pub cx: i32,
    pub cz: i32,
    /// What made the chunk (`None` = unstamped: a vanilla-config chunk of a world that predates the extension).
    pub stamp: Option<GenStamp>,
    /// The chunk was itself generated inside a blend zone (`Chunk::gen_blended`): its stamp's generator does not reproduce it, so
    /// only the heights below describe it.
    pub blended: bool,
    /// Y of the topmost natural ground block (not air, water, leaves, logs, plants, snow layers); -1: the column has none.
    pub height: [i16; 256],
    /// Y of the topmost water (or ice over water) block above the ground; -1: dry.
    pub water: [i16; 256],
    /// The id of the ground block at `height` (0 when there is none).
    pub top_block: [u16; 256],
    /// The biome id stored for the column (255 = never computed).
    pub biome: [u8; 256],
}

/// Blocks a column's natural height skips: trees, plants, snow layers (and their kin). Player-built blocks cannot be told apart.
fn is_cover(id: i32) -> bool {
    matches!(id, 0 | 6 | 17 | 18 | 30 | 31 | 32 | 37 | 38 | 39 | 40 | 51 | 59 | 78 | 81 | 83 | 86 | 99 | 100 | 103 | 106 | 111 | 127)
}

fn is_water(id: i32) -> bool {
    id == 8 || id == 9
}

impl BlendSummary {
    /// The summary of a chunk (any chunk: the generator's own or one read from disk).
    pub fn from_chunk(chunk: &Chunk) -> Self {
        let mut s = Self { cx: chunk.x, cz: chunk.z, stamp: chunk.gen_stamp.clone(), blended: chunk.gen_blended, height: [-1; 256], water: [-1; 256], top_block: [0; 256], biome: [255; 256] };
        let core_top = (chunk.highest_section_offset() + 15).min(255);
        // (a chunk with bands, e.g. a tall world's: the ground can stand above 255, so the walk down starts above the real height map
        // (`MCRS.Heights`), which the covers (trees, plants, snow) can only top by a block or so; the high band must be parsed to be read)
        let max_y = if chunk.ext.is_some() { chunk.bounds().max_y } else { 256 };
        for z in 0..16 {
            for x in 0..16 {
                let i = (z * 16 + x) as usize;
                let top = if max_y > 256 { core_top.max((chunk.get_height(x, z) + 1).min(max_y - 1)) } else { core_top };
                if let Some(&b) = chunk.biomes.get(i) {
                    s.biome[i] = b;
                }
                let mut y = top;
                while y >= 0 && is_cover(chunk.get_block(x, y, z)) {
                    y -= 1;
                }
                // water (or ice that covers water) on top: remember its surface, then go through it to the ground
                let first = if y >= 0 { chunk.get_block(x, y, z) } else { 0 };
                let covered_ice = first == 79 && y >= 1 && is_water(chunk.get_block(x, y - 1, z));
                if is_water(first) || covered_ice {
                    s.water[i] = y as i16;
                    while y >= 0 {
                        let id = chunk.get_block(x, y, z);
                        if is_water(id) || id == 79 {
                            y -= 1;
                        } else {
                            break;
                        }
                    }
                }
                if y >= 0 {
                    s.height[i] = y as i16;
                    s.top_block[i] = chunk.get_block(x, y, z) as u16;
                }
            }
        }
        s
    }

    fn encode(&self, out: &mut Vec<u8>) {
        match &self.stamp {
            None => out.push(0),
            Some(st) => {
                out.push(1);
                out.push(st.config.len().min(255) as u8);
                out.extend_from_slice(&st.config.as_bytes()[..st.config.len().min(255)]);
                out.extend_from_slice(&st.engine.to_be_bytes());
            }
        }
        out.push(self.blended as u8);
        for v in self.height {
            out.extend_from_slice(&v.to_be_bytes());
        }
        for v in self.water {
            out.extend_from_slice(&v.to_be_bytes());
        }
        for v in self.top_block {
            out.extend_from_slice(&v.to_be_bytes());
        }
        out.extend_from_slice(&self.biome);
    }

    fn decode(cx: i32, cz: i32, r: &mut Reader) -> Option<Self> {
        let stamp = match r.u8()? {
            0 => None,
            1 => {
                let n = r.u8()? as usize;
                let config = String::from_utf8(r.take(n)?.to_vec()).ok()?;
                Some(GenStamp { config, engine: r.u32()? })
            }
            _ => return None,
        };
        let blended = r.u8()? != 0;
        let mut s = Self { cx, cz, stamp, blended, height: [0; 256], water: [0; 256], top_block: [0; 256], biome: [0; 256] };
        for v in s.height.iter_mut() {
            *v = r.u16()? as i16;
        }
        for v in s.water.iter_mut() {
            *v = r.u16()? as i16;
        }
        for v in s.top_block.iter_mut() {
            *v = r.u16()?;
        }
        s.biome.copy_from_slice(r.take(256)?);
        Some(s)
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.bytes.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(s)
    }
    fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    fn u16(&mut self) -> Option<u16> {
        let b = self.take(2)?;
        Some(u16::from_be_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Option<u32> {
        let b = self.take(4)?;
        Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
}

const SIDE_MAGIC: &[u8; 4] = b"MCBS";
const SIDE_FORMAT: u32 = 3;

/// One region's summaries as `blend/r.X.Z.bin`: magic, format, count, then `u16 index (x + 32 z within the region)` + the summary.
fn encode_side_file(sums: &HashMap<u16, Option<Arc<BlendSummary>>>) -> Vec<u8> {
    let mut keys: Vec<u16> = sums.iter().filter(|(_, v)| v.is_some()).map(|(k, _)| *k).collect();
    keys.sort_unstable();
    let mut out = Vec::new();
    out.extend_from_slice(SIDE_MAGIC);
    out.extend_from_slice(&SIDE_FORMAT.to_be_bytes());
    out.extend_from_slice(&(keys.len() as u32).to_be_bytes());
    for k in keys {
        out.extend_from_slice(&k.to_be_bytes());
        sums[&k].as_ref().expect("filtered").encode(&mut out);
    }
    out
}

/// A damaged or foreign file gives an empty map (the summaries are rebuilt): a cache must never fail a world.
fn decode_side_file(rx: i32, rz: i32, bytes: &[u8]) -> HashMap<u16, Option<Arc<BlendSummary>>> {
    let mut out = HashMap::new();
    let mut r = Reader { bytes, at: 0 };
    let parsed = (|| {
        if r.take(4)? != SIDE_MAGIC || r.u32()? != SIDE_FORMAT {
            return None;
        }
        let n = r.u32()?;
        for _ in 0..n {
            let k = r.u16()?;
            if k >= 1024 {
                return None;
            }
            let (cx, cz) = (rx * 32 + (k & 31) as i32, rz * 32 + (k >> 5) as i32);
            out.insert(k, Some(Arc::new(BlendSummary::decode(cx, cz, &mut r)?)));
        }
        (r.at == bytes.len()).then_some(())
    })();
    if parsed.is_none() {
        out.clear();
    }
    out
}

// --- reading old chunks ----------------------------------------------------------------------------------------------------

/// A region file opened for reading only (a write fails like a full disk, which `RegionFile` swallows). Reads come from an 8 KiB window of the file:
/// the region header is read as 2048 four-byte ints, and a seek and a read system call for each (the far ring and the LOD import open the file for
/// every chunk) took tens of milliseconds per open on Windows.
pub(crate) struct DiskFile {
    file: std::fs::File,
    len: u64,
    pos: u64,
    window: Vec<u8>,
    window_at: u64,
}

impl DiskFile {
    const WINDOW: usize = 8192;

    pub(crate) fn new(file: std::fs::File, len: u64) -> Self {
        Self { file, len, pos: 0, window: Vec::new(), window_at: 0 }
    }
}

impl RandomAccess for DiskFile {
    fn length(&self) -> u64 {
        self.len
    }
    fn pointer(&self) -> u64 {
        self.pos
    }
    fn seek(&mut self, pos: i64) -> Result<(), IoError> {
        if pos < 0 {
            return Err(IoError);
        }
        self.pos = pos as u64;
        Ok(())
    }
    fn write(&mut self, _data: &[u8]) -> Result<(), IoError> {
        Err(IoError)
    }
    fn read(&mut self, buf: &mut [u8]) -> Result<i32, IoError> {
        use std::io::{Read, Seek, SeekFrom};
        if buf.is_empty() {
            return Ok(0);
        }
        if self.pos >= self.len {
            return Ok(-1);
        }
        let inside = self.pos >= self.window_at && self.pos < self.window_at + self.window.len() as u64;
        if !inside {
            self.file.seek(SeekFrom::Start(self.pos)).map_err(|_| IoError)?;
            // (a request longer than the window is read straight into the caller's buffer)
            if buf.len() >= Self::WINDOW {
                let n = self.file.read(buf).map_err(|_| IoError)?;
                if n == 0 {
                    return Ok(-1);
                }
                self.pos += n as u64;
                return Ok(n as i32);
            }
            self.window.resize(Self::WINDOW.min((self.len - self.pos) as usize), 0);
            let mut got = 0;
            while got < self.window.len() {
                match self.file.read(&mut self.window[got..]) {
                    Ok(0) => break,
                    Ok(n) => got += n,
                    Err(_) => {
                        self.window.clear();
                        return Err(IoError);
                    }
                }
            }
            self.window.truncate(got);
            self.window_at = self.pos;
            if got == 0 {
                return Ok(-1);
            }
        }
        let off = (self.pos - self.window_at) as usize;
        let n = buf.len().min(self.window.len() - off);
        buf[..n].copy_from_slice(&self.window[off..off + n]);
        self.pos += n as u64;
        Ok(n as i32)
    }
}

/// The chunk (cx, cz) as the region files in `<world_dir>/region` hold it (entities and block entities left out: a viewer's
/// copy, never saved back). `None`: no such chunk, or it cannot be read.
pub fn read_chunk_from_disk(world_dir: &Path, cx: i32, cz: i32) -> Option<Chunk> {
    let path = world_dir.join("region").join(format!("r.{}.{}.mca", cx >> 5, cz >> 5));
    let file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    if len < 8192 {
        return None;
    }
    let mut region = RegionFile::open(DiskFile::new(file, len), Box::new(|| 0)).ok()?;
    let root = region.chunk_stream(cx & 31, cz & 31)?.read_nbt().ok()?.compound;
    let mut chunk = Chunk::load_nbt_view_only(&root, cx, cz, true).ok().flatten()?;
    // (the summary reads the ground of a tall world: its high band is a blob until parsed)
    let _ = chunk.ensure_band(crate::chunk_bands::Band::High, true);
    Some(chunk)
}

// --- the distance field ---------------------------------------------------------------------------------------------------------

/// The nearest accepted frontier column of one density-grid point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Nearest {
    /// Blocks from the point to the column (`f32::INFINITY`: none within [`MAX_BLEND_BLOCKS`]).
    pub distance: f32,
    /// The frontier chunk the column is in.
    pub chunk: (i32, i32),
    /// The column (world block x, z).
    pub column: (i32, i32),
}

impl Nearest {
    pub const NONE: Nearest = Nearest { distance: f32::INFINITY, chunk: (0, 0), column: (0, 0) };
    pub fn is_none(&self) -> bool {
        self.distance.is_infinite()
    }
}

/// World block position of density-grid point (`ix`, `iz`) of chunk (cx, cz).
fn grid_point(cx: i32, cz: i32, ix: usize, iz: usize) -> (i32, i32) {
    (cx * 16 + 4 * ix as i32, cz * 16 + 4 * iz as i32)
}

/// (squared distance, chunk, column) of one frontier chunk seen from a grid point.
type Candidate = (i64, (i32, i32), (i32, i32));

/// For the 5 x 5 density grid points of chunk (cx, cz) (index `ix + 5 * iz`): the nearest column of a frontier chunk for which
/// `accept(chunk)` is true, if closer than [`MAX_BLEND_BLOCKS`]. The chunk itself is never a candidate. Chunks are asked in order of
/// distance and each at most once, so `accept` may be expensive. Pure geometry over the frontier: ties go to the smaller (cx, cz).
/// `None` when no point has one (the common, cheap answer: a lookup per region file of the window, then the bitmaps).
pub fn distance_field(frontier: &Frontier, cx: i32, cz: i32, accept: &mut dyn FnMut(i32, i32) -> bool) -> Option<[Nearest; GRID * GRID]> {
    let r = SEARCH_CHUNKS;
    if !frontier.may_touch(cx - r, cz - r, cx + r, cz + r) {
        return None;
    }
    let mut near: Vec<(i32, i32)> = Vec::new();
    for dz in -r..=r {
        for dx in -r..=r {
            if (dx, dz) != (0, 0) && frontier.contains(cx + dx, cz + dz) {
                near.push((cx + dx, cz + dz));
            }
        }
    }
    if near.is_empty() {
        return None;
    }
    let limit2 = (MAX_BLEND_BLOCKS * MAX_BLEND_BLOCKS) as i64;
    let mut verdict: HashMap<(i32, i32), bool> = HashMap::new();
    let mut out = [Nearest::NONE; GRID * GRID];
    let mut any = false;
    for iz in 0..GRID {
        for ix in 0..GRID {
            let (px, pz) = grid_point(cx, cz, ix, iz);
            let mut cand: Vec<Candidate> = near
                .iter()
                .filter_map(|&(qx, qz)| {
                    let col = (px.clamp(qx * 16, qx * 16 + 15), pz.clamp(qz * 16, qz * 16 + 15));
                    let (dx, dz) = ((px - col.0) as i64, (pz - col.1) as i64);
                    let d2 = dx * dx + dz * dz;
                    (d2 < limit2).then_some((d2, (qx, qz), col))
                })
                .collect();
            cand.sort_unstable();
            for (d2, chunk, column) in cand {
                if *verdict.entry(chunk).or_insert_with(|| accept(chunk.0, chunk.1)) {
                    out[ix + GRID * iz] = Nearest { distance: (d2 as f32).sqrt(), chunk, column };
                    any = true;
                    break;
                }
            }
        }
    }
    any.then_some(out)
}

/// One density-grid point of a [`BlendField`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FieldPoint {
    pub nearest: Nearest,
    /// The old terrain at that column (see [`BlendSummary`]); -1 / 0 / 255 when `nearest` is none.
    pub old_height: i16,
    pub old_water: i16,
    pub old_top_block: u16,
    pub old_biome: u8,
}

/// The input of C2's variable-width blend for one new chunk.
#[derive(Clone, Debug, PartialEq)]
pub struct BlendField {
    pub cx: i32,
    pub cz: i32,
    /// Index `ix + 5 * iz`: the point at block (cx * 16 + 4 ix, cz * 16 + 4 iz).
    pub points: [FieldPoint; GRID * GRID],
}

impl BlendField {
    /// The smallest distance of any point.
    pub fn min_distance(&self) -> f32 {
        self.points.iter().map(|p| p.nearest.distance).fold(f32::INFINITY, f32::min)
    }

    /// |old height - `new_height`| at point `i` (a water surface counts when the old column is submerged: the surface the player sees).
    pub fn height_difference(&self, i: usize, new_height: f32) -> f32 {
        let p = &self.points[i];
        let old = if p.old_water >= 0 { p.old_water } else { p.old_height };
        (old as f32 - new_height).abs()
    }
}

// --- carvers and structures (WG-C3) -------------------------------------------------------------------------------------------

/// How far (chunks) a structure piece can lie from its start chunk: vanilla scans `range` 8 around every generated chunk, so a start
/// further than this from a chunk has no piece in it.
pub const STRUCTURE_RANGE: i32 = 8;
/// "No foreign chunk within the window" in [`CarveMap`].
const FAR: u8 = u8::MAX;

/// For the carvers of a new chunk: per chunk of a window around it, the Chebyshev distance (in chunks) to the nearest foreign frontier
/// chunk and which stamp that chunk has. Only the frontier's *border* chunks (a frontier chunk with a missing neighbour) are
/// sources: a start deeper inside the old world than a carver reaches could not touch the new chunk anyway, and the border is all a
/// stamp check (a summary) is paid for.
#[derive(Clone, Debug)]
pub struct CarveMap {
    cx0: i32,
    cz0: i32,
    side: i32,
    dist: Vec<u8>,
    src: Vec<u8>,
    /// The stamps of the sources (`None` inside: an unstamped vanilla chunk).
    pub stamps: Vec<Option<GenStamp>>,
}

impl CarveMap {
    /// The distance (chunks) from chunk (sx, sz) to the nearest foreign border chunk and that chunk's index in [`stamps`](Self::stamps).
    /// `None`: none in the window (or (sx, sz) is outside it).
    pub fn start(&self, sx: i32, sz: i32) -> Option<(i32, usize)> {
        let (i, j) = (sx - self.cx0, sz - self.cz0);
        if i < 0 || j < 0 || i >= self.side || j >= self.side {
            return None;
        }
        let k = (j * self.side + i) as usize;
        (self.dist[k] != FAR).then(|| (self.dist[k] as i32, self.src[k] as usize))
    }
}

/// The [`CarveMap`] of the window `cx - half ..= cx + half` (and likewise z). `foreign(x, z)` answers for a frontier chunk: `Some(stamp)`
/// when it is foreign, `None` when it is the generator's own. `None` when the window has no foreign border chunk.
pub fn carve_map_from(frontier: &Frontier, cx: i32, cz: i32, half: i32, foreign: &mut dyn FnMut(i32, i32) -> Option<Option<GenStamp>>) -> Option<CarveMap> {
    let side = 2 * half + 1;
    let (cx0, cz0) = (cx - half, cz - half);
    // presence of the window plus a ring around it (to tell a border chunk on the window's edge)
    let ext = side + 2;
    let mut present = vec![false; (ext * ext) as usize];
    let mut any = false;
    for j in 0..ext {
        for i in 0..ext {
            let p = frontier.contains(cx0 - 1 + i, cz0 - 1 + j);
            present[(j * ext + i) as usize] = p;
            any |= p;
        }
    }
    if !any {
        return None;
    }
    let mut dist = vec![FAR; (side * side) as usize];
    let mut src = vec![0u8; (side * side) as usize];
    let mut stamps: Vec<Option<GenStamp>> = Vec::new();
    for j in 0..side {
        for i in 0..side {
            let e = ((j + 1) * ext + i + 1) as usize;
            if !present[e] {
                continue;
            }
            let border = (-1..=1).any(|dj| (-1..=1).any(|di| !present[(e as i32 + dj * ext + di) as usize]));
            if !border {
                continue;
            }
            if let Some(stamp) = foreign(cx0 + i, cz0 + j) {
                let at = stamps.iter().position(|s| *s == stamp).unwrap_or_else(|| {
                    stamps.push(stamp);
                    stamps.len() - 1
                });
                dist[(j * side + i) as usize] = 0;
                src[(j * side + i) as usize] = at.min(254) as u8;
            }
        }
    }
    if stamps.is_empty() {
        return None;
    }
    // chessboard distance transform: two passes, exact for the 8-neighbourhood
    let relax = |dist: &mut [u8], src: &mut [u8], k: usize, from: usize| {
        if dist[from] != FAR && dist[from] + 1 < dist[k] {
            dist[k] = dist[from] + 1;
            src[k] = src[from];
        }
    };
    for j in 0..side {
        for i in 0..side {
            let k = (j * side + i) as usize;
            for (di, dj) in [(-1, -1), (0, -1), (1, -1), (-1, 0)] {
                let (ni, nj) = (i + di, j + dj);
                if ni >= 0 && nj >= 0 && ni < side {
                    relax(&mut dist, &mut src, k, (nj * side + ni) as usize);
                }
            }
        }
    }
    for j in (0..side).rev() {
        for i in (0..side).rev() {
            let k = (j * side + i) as usize;
            for (di, dj) in [(1, 1), (0, 1), (-1, 1), (1, 0)] {
                let (ni, nj) = (i + di, j + dj);
                if ni >= 0 && nj < side && ni < side {
                    relax(&mut dist, &mut src, k, (nj * side + ni) as usize);
                }
            }
        }
    }
    Some(CarveMap { cx0, cz0, side, dist, src, stamps })
}

// --- the context -------------------------------------------------------------------------------------------------------------

struct RegionCache {
    /// Summaries by chunk index in the region (`None`: tried and unreadable, not saved).
    sums: HashMap<u16, Option<Arc<BlendSummary>>>,
    dirty: bool,
}

/// The frontier of the active config version plus the lazily built summaries. Shared between the generator's threads.
pub struct BlendContext {
    world_dir: PathBuf,
    blend_dir: PathBuf,
    frontier: Frontier,
    /// The stamp of the chunks being generated: frontier chunks with this stamp are not foreign.
    current: Option<GenStamp>,
    regions: Mutex<HashMap<(i32, i32), RegionCache>>,
    chunks_read: std::sync::atomic::AtomicUsize,
    /// The world's stored versions (exact continuation runs an old chunk's own generator, so it needs that config); `None`: every old
    /// chunk is approximated from its summary.
    loader: Option<ConfigLoader>,
    configs: Mutex<HashMap<String, Option<Arc<GenConfig>>>>,
    /// How long a frontier chunk that cannot be read is retried before it counts as gone (see [`summary`](Self::summary)).
    read_budget: std::time::Duration,
}

/// The default of [`BlendContext::with_read_budget`]: far longer than the autosave's rewrite of one region file takes.
const READ_BUDGET: std::time::Duration = std::time::Duration::from_secs(4);

impl BlendContext {
    pub fn new(world_dir: PathBuf, blend_dir: PathBuf, frontier: Frontier, current: Option<GenStamp>) -> Self {
        Self {
            world_dir,
            blend_dir,
            frontier,
            current,
            regions: Mutex::new(HashMap::new()),
            chunks_read: 0.into(),
            loader: None,
            configs: Mutex::new(HashMap::new()),
            read_budget: READ_BUDGET,
        }
    }

    /// Change how long an unreadable frontier chunk is retried (tests).
    pub fn with_read_budget(mut self, budget: std::time::Duration) -> Self {
        self.read_budget = budget;
        self
    }

    /// The context of the store's active version: `None` when that version has no frontier (nothing to blend with).
    pub fn from_store(store: &WorldGenStore) -> Option<Arc<Self>> {
        let frontier = store.load_frontier(store.active_number())?;
        Some(Arc::new(Self::new(store.world_dir().to_path_buf(), store.blend_dir(), frontier, Some(store.active_stamp())).with_loader(store.config_loader())))
    }

    pub fn frontier(&self) -> &Frontier {
        &self.frontier
    }

    pub fn current_stamp(&self) -> Option<&GenStamp> {
        self.current.as_ref()
    }

    /// How many chunks were read from disk to build summaries (tests: a summary is built once).
    pub fn chunks_read(&self) -> usize {
        self.chunks_read.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn side_path(&self, rx: i32, rz: i32) -> PathBuf {
        self.blend_dir.join(format!("r.{rx}.{rz}.bin"))
    }

    /// The summary of a frontier chunk (built from the chunk on disk on first use, then cached); `None` for a chunk that is not on
    /// the frontier or is gone. A frontier chunk that cannot be read right now (the autosave is rewriting its region file) is retried
    /// with a growing pause for [`with_read_budget`](Self::with_read_budget) before it counts as gone: it must not be taken for "not
    /// foreign", or the new chunk next to it would be made without blending toward it (a cliff, a structure cut at the seam).
    pub fn summary(&self, cx: i32, cz: i32) -> Option<Arc<BlendSummary>> {
        if !self.frontier.contains(cx, cz) {
            return None;
        }
        let (rx, rz) = (cx >> 5, cz >> 5);
        let key = ((cx & 31) + 32 * (cz & 31)) as u16;
        {
            let mut regions = self.regions.lock().unwrap_or_else(PoisonError::into_inner);
            let region = regions.entry((rx, rz)).or_insert_with(|| RegionCache {
                sums: std::fs::read(self.side_path(rx, rz)).map(|b| decode_side_file(rx, rz, &b)).unwrap_or_default(),
                dirty: false,
            });
            if let Some(found) = region.sums.get(&key) {
                return found.clone();
            }
        }
        // built outside the lock (a decompression); two threads racing build the same values, the first insert wins
        let built = self.read_with_retry(cx, cz).map(|c| Arc::new(BlendSummary::from_chunk(&c)));
        self.chunks_read.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut regions = self.regions.lock().unwrap_or_else(PoisonError::into_inner);
        let region = regions.get_mut(&(rx, rz)).expect("inserted above and never removed");
        let Some(built) = built else {
            // gone for good (not readable after the whole budget): remembered for this run so the budget is paid once, never saved
            return region.sums.entry(key).or_insert(None).clone();
        };
        let slot = region.sums.entry(key).or_insert_with(|| {
            region.dirty = true;
            Some(built)
        });
        slot.clone()
    }

    /// Read frontier chunk (cx, cz) from disk, trying again for the read budget when it fails (the file may be caught in the middle of
    /// an autosave rewrite; the chunk exists, so a failed read is not an answer yet).
    fn read_with_retry(&self, cx: i32, cz: i32) -> Option<Chunk> {
        let start = std::time::Instant::now();
        let mut pause = std::time::Duration::from_millis(1);
        loop {
            if let Some(c) = read_chunk_from_disk(&self.world_dir, cx, cz) {
                return Some(c);
            }
            if start.elapsed() >= self.read_budget {
                return None;
            }
            std::thread::sleep(pause.min(self.read_budget.saturating_sub(start.elapsed())));
            pause = (pause * 2).min(std::time::Duration::from_millis(100));
        }
    }

    /// The config an old chunk's generator used, when it can be run again: a stamp of the current engine version whose version file is
    /// in the world's `worldgen/versions`. `None` for an unknown or newer engine, a missing version, or a context made without a store.
    /// (An unstamped chunk has no entry here: the caller knows the vanilla config of the world's level type.)
    pub fn old_config(&self, stamp: &GenStamp) -> Option<Arc<GenConfig>> {
        if stamp.engine != ENGINE_VERSION {
            return None;
        }
        let loader = self.loader.as_ref()?;
        let mut cache = self.configs.lock().unwrap_or_else(PoisonError::into_inner);
        cache.entry(stamp.config.clone()).or_insert_with(|| loader.config_for_hash(&stamp.config).map(|c| Arc::new(c.gen))).clone()
    }

    /// Give the context a reader of the world's stored versions (what [`from_store`](Self::from_store) does).
    pub fn with_loader(mut self, loader: ConfigLoader) -> Self {
        self.loader = Some(loader);
        self
    }

    /// Write the summaries built since the last call to their side files (atomically). Call it when the world saves.
    pub fn flush(&self) -> std::io::Result<()> {
        let mut regions = self.regions.lock().unwrap_or_else(PoisonError::into_inner);
        for (&(rx, rz), region) in regions.iter_mut().filter(|(_, r)| r.dirty) {
            std::fs::create_dir_all(&self.blend_dir)?;
            let path = self.side_path(rx, rz);
            let tmp = path.with_extension("tmp");
            std::fs::write(&tmp, encode_side_file(&region.sums))?;
            std::fs::rename(&tmp, &path)?;
            region.dirty = false;
        }
        Ok(())
    }

    /// Whether `summary` is of a chunk another generator made than the one making new chunks now.
    fn is_foreign(&self, s: &BlendSummary) -> bool {
        s.stamp != self.current
    }

    /// `Some(stamp)` when frontier chunk (cx, cz) was made by another generator than the one making new chunks now.
    pub fn foreign_stamp(&self, cx: i32, cz: i32) -> Option<Option<GenStamp>> {
        let s = self.summary(cx, cz)?;
        self.is_foreign(&s).then(|| s.stamp.clone())
    }

    /// The carver map of new chunk (cx, cz) for a window of `half` chunks (see [`CarveMap`]): `None` when no foreign frontier chunk is
    /// that near (after one cheap region check: the common answer, at no cost).
    pub fn carve_map(&self, cx: i32, cz: i32, half: i32) -> Option<CarveMap> {
        if self.frontier.contains(cx, cz) || !self.frontier.may_touch(cx - half - 1, cz - half - 1, cx + half + 1, cz + half + 1) {
            return None;
        }
        carve_map_from(&self.frontier, cx, cz, half, &mut |x, z| self.foreign_stamp(x, z))
    }

    /// Whether a structure start at chunk (sx, sz) must not be made: a foreign frontier chunk lies within [`STRUCTURE_RANGE`] of it, so
    /// some piece could land in a chunk that is already populated (the seam would cut the structure).
    pub fn blocks_new_start(&self, sx: i32, sz: i32) -> bool {
        let r = STRUCTURE_RANGE;
        if !self.frontier.may_touch(sx - r, sz - r, sx + r, sz + r) {
            return false;
        }
        (sz - r..=sz + r).any(|z| (sx - r..=sx + r).any(|x| self.frontier.contains(x, z) && self.foreign_stamp(x, z).is_some()))
    }

    /// Whether a foreign frontier chunk lies within `blocks` blocks (a square window) of block column (wx, wz): a formation or custom feature
    /// centred there would sit on ground the blend has not shaped, or reach into a chunk that is already made (audit 1125 S1).
    pub fn foreign_within(&self, wx: i32, wz: i32, blocks: i32) -> bool {
        let (x0, z0, x1, z1) = ((wx - blocks) >> 4, (wz - blocks) >> 4, (wx + blocks) >> 4, (wz + blocks) >> 4);
        if !self.frontier.may_touch(x0, z0, x1, z1) {
            return false;
        }
        (z0..=z1).any(|z| (x0..=x1).any(|x| self.frontier.contains(x, z) && self.foreign_stamp(x, z).is_some()))
    }

    /// The blend input for the new chunk (cx, cz): `None` when no foreign frontier chunk is within [`MAX_BLEND_BLOCKS`] of any
    /// density-grid point (the generator then runs exactly as it does without blending).
    pub fn field(&self, cx: i32, cz: i32) -> Option<BlendField> {
        if self.frontier.contains(cx, cz) {
            return None; // an old chunk is never generated again
        }
        let nearest = distance_field(&self.frontier, cx, cz, &mut |qx, qz| self.summary(qx, qz).is_some_and(|s| self.is_foreign(&s)))?;
        let mut points = [FieldPoint { nearest: Nearest::NONE, old_height: -1, old_water: -1, old_top_block: 0, old_biome: 255 }; GRID * GRID];
        for (p, n) in points.iter_mut().zip(nearest) {
            p.nearest = n;
            if n.is_none() {
                continue;
            }
            if let Some(s) = self.summary(n.chunk.0, n.chunk.1) {
                let i = ((n.column.1 & 15) * 16 + (n.column.0 & 15)) as usize;
                (p.old_height, p.old_water, p.old_top_block, p.old_biome) = (s.height[i], s.water[i], s.top_block[i], s.biome[i]);
            }
        }
        Some(BlendField { cx, cz, points })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frontier_of(chunks: &[(i32, i32)]) -> Frontier {
        let mut f = Frontier::new();
        for &(x, z) in chunks {
            f.insert(x, z);
        }
        f
    }

    fn all(_: i32, _: i32) -> bool {
        true
    }

    #[test]
    fn width_is_clamped_to_the_plan_range() {
        assert_eq!(blend_width(0.0, 1.0, 0.0), 16.0);
        assert_eq!(blend_width(50.0, 1.0, 0.0), 50.0);
        assert_eq!(blend_width(-400.0, 1.0, 10.0), 96.0);
        assert_eq!(blend_width(50.0, 2.0, 4.0), 29.0);
    }

    #[test]
    fn grid_distances_to_a_straight_edge() {
        // old chunks fill x <= -1; new chunk (0, 0) is directly east of them
        let f = frontier_of(&(-8..=-1).flat_map(|x| (-8..=8).map(move |z| (x, z))).collect::<Vec<_>>());
        let field = distance_field(&f, 0, 0, &mut all).expect("an edge");
        for iz in 0..GRID {
            for ix in 0..GRID {
                // point x = 4 ix, nearest old column x = -1: distance 4 ix + 1
                assert_eq!(field[ix + 5 * iz].distance, (4 * ix + 1) as f32, "{ix},{iz}");
                assert_eq!(field[ix + 5 * iz].column, (-1, 4 * iz as i32));
                assert_eq!(field[ix + 5 * iz].chunk, (-1, iz as i32 / 4), "the last row is the first column of the next chunk");
            }
        }
    }

    #[test]
    fn grid_point_on_a_neighbour_chunk_is_at_distance_zero() {
        // the new chunk's east edge (x = 16) is the first column of chunk (1, 0)
        let f = frontier_of(&[(1, 0)]);
        let field = distance_field(&f, 0, 0, &mut all).unwrap();
        assert_eq!(field[4].distance, 0.0);
        assert_eq!(field[3].distance, 4.0);
        assert_eq!(field[0].distance, 16.0);
    }

    #[test]
    fn l_shaped_frontier_uses_the_nearer_arm_and_the_corner() {
        // arm 1: x = -3..-1 along z = 0..10 ; arm 2: z = -3..-1 along x = -3..10 ; the new chunk (0,0) sits in the inner corner
        let mut cs = Vec::new();
        for x in -3..=-1 {
            for z in -3..=10 {
                cs.push((x, z));
            }
        }
        for z in -3..=-1 {
            for x in -3..=10 {
                cs.push((x, z));
            }
        }
        let f = frontier_of(&cs);
        let field = distance_field(&f, 0, 0, &mut all).unwrap();
        // point (0,0) = block (0,0): the corner chunk (-1,-1)'s column (-1,-1)... but (-1,0) and (0,-1) are nearer: distance 1
        assert_eq!(field[0].distance, 1.0);
        // point (12, 12): arm 1 at x = -1 is 13 away, arm 2 at z = -1 is 13 away
        assert_eq!(field[3 + 5 * 3].distance, 13.0);
        // point (16, 4): the arm-2 chunk (1, -1) is 5 away in z; the arm-1 side is 17 away
        assert_eq!(field[4 + 5].distance, 5.0);
        assert_eq!(field[4 + 5].chunk, (1, -1));
        // symmetric under swapping x and z
        for iz in 0..GRID {
            for ix in 0..GRID {
                assert_eq!(field[ix + 5 * iz].distance, field[iz + 5 * ix].distance);
            }
        }
    }

    #[test]
    fn an_island_of_old_chunks_gives_euclidean_distances_around_it() {
        // a 2 x 2 island at chunks (10..=11, 10..=11): blocks 160..=191
        let f = frontier_of(&[(10, 10), (11, 10), (10, 11), (11, 11)]);
        // new chunk (8, 8) is diagonal to it: block x 128..=143, grid point (16,16) = block (144,144): 16 from (160,160) on both axes
        let field = distance_field(&f, 8, 8, &mut all).unwrap();
        assert_eq!(field[24].distance, ((16.0f32 * 16.0) * 2.0).sqrt());
        assert_eq!(field[24].column, (160, 160));
        // a chunk 7 chunks away on an axis has nothing within 96 blocks: no field at all
        assert!(distance_field(&f, 3, 10, &mut all).is_none());
        // 6 chunks away (chunk 4, island from block 160): the points at x = 64, 68, .. 80 are 96, 92, .. 80 away; 96 is out of reach
        let near = distance_field(&f, 4, 10, &mut all).unwrap();
        assert!(near[0].is_none());
        assert_eq!(near[1].distance, 92.0);
        assert_eq!(near[4].distance, 80.0);
    }

    #[test]
    fn rejected_chunks_are_skipped_and_asked_once() {
        let f = frontier_of(&[(-1, 0), (-2, 0), (-3, 0)]);
        let mut asked = Vec::new();
        let field = distance_field(&f, 0, 0, &mut |x, z| {
            asked.push((x, z));
            x != -1
        })
        .unwrap();
        // chunk -1 is refused (same generator): the nearest accepted column is in chunk -2 (x = -17)
        assert_eq!(field[0].chunk, (-2, 0));
        assert_eq!(field[0].distance, 17.0);
        asked.sort();
        assert_eq!(asked, vec![(-2, 0), (-1, 0)], "each chunk is asked at most once, nearest first");
    }

    fn foreign_all(_: i32, _: i32) -> Option<Option<GenStamp>> {
        Some(None)
    }

    #[test]
    fn carve_map_distances_are_chessboard_distances_to_the_border_chunks() {
        // old block x -3..=-1, z -3..=3: only its border chunks are sources, the chunk (-2, 0) in the middle is not
        let f = frontier_of(&(-3..=-1).flat_map(|x| (-3..=3).map(move |z| (x, z))).collect::<Vec<_>>());
        let mut asked = Vec::new();
        let m = carve_map_from(&f, 4, 0, 16, &mut |x, z| {
            asked.push((x, z));
            Some(None)
        })
        .expect("foreign chunks near");
        assert!(!asked.contains(&(-2, 0)), "an inner chunk is never asked");
        assert!(asked.contains(&(-1, 0)));
        // east of the block: distance = x + 1 along z in -3..=3
        assert_eq!(m.start(-1, 0), Some((0, 0)));
        assert_eq!(m.start(0, 0), Some((1, 0)));
        assert_eq!(m.start(7, 0).map(|s| s.0), Some(8));
        // diagonal: Chebyshev, so (2, 5) is max(3, 2) = 3 from (-1, 3)
        assert_eq!(m.start(2, 5).map(|s| s.0), Some(3));
        // inside the old block the nearest border chunk is next door
        assert_eq!(m.start(-2, 0).map(|s| s.0), Some(1));
        // outside the window nothing is known
        assert_eq!(m.start(4 + 17, 0), None);
    }

    #[test]
    fn carve_map_ignores_own_chunks_and_remembers_which_stamp() {
        let f = frontier_of(&[(-1, 0), (-2, 0), (-1, 1), (-2, 1), (6, 0), (7, 0), (6, 1), (7, 1)]);
        let a = GenStamp::new("aaaaaaaaaaaaaaaa");
        let m = carve_map_from(&f, 2, 0, 16, &mut |x, _| if x < 0 { Some(Some(a.clone())) } else { None }).unwrap();
        // the east block (x 6..7) is the generator's own: only the west one is a source, so the distance from (3, 0) is 4
        assert_eq!(m.start(3, 0).map(|s| s.0), Some(4));
        assert_eq!(m.stamps, vec![Some(a)]);
        // nothing foreign at all: no map
        assert!(carve_map_from(&f, 2, 0, 16, &mut |_, _| None).is_none());
        // no frontier in the window: no map
        assert!(carve_map_from(&f, 200, 200, 16, &mut foreign_all).is_none());
    }

    #[test]
    fn carve_map_tells_two_stamps_apart() {
        let f = frontier_of(&[(-1, 0), (9, 0)]);
        let (a, b) = (GenStamp::new("aaaaaaaaaaaaaaaa"), GenStamp::new("bbbbbbbbbbbbbbbb"));
        let m = carve_map_from(&f, 4, 0, 16, &mut |x, _| Some(Some(if x < 4 { a.clone() } else { b.clone() }))).unwrap();
        let (_, near_a) = m.start(0, 0).unwrap();
        let (_, near_b) = m.start(8, 0).unwrap();
        assert_eq!(m.stamps[near_a], Some(a));
        assert_eq!(m.stamps[near_b], Some(b));
    }

    #[test]
    fn no_frontier_chunk_near_is_none_and_the_chunk_itself_is_not_a_candidate() {
        assert!(distance_field(&Frontier::new(), 0, 0, &mut all).is_none());
        assert!(distance_field(&frontier_of(&[(0, 0)]), 0, 0, &mut all).is_none());
        assert!(distance_field(&frontier_of(&[(500, 500)]), 0, 0, &mut all).is_none());
    }

    #[test]
    fn negative_coordinates_and_region_borders() {
        let f = frontier_of(&[(-33, -1), (-32, -1)]);
        let field = distance_field(&f, -32, 0, &mut all).unwrap();
        // chunk (-32, -1) lies directly north (z = -16..-1): point (x=-512.., z=0) is 1 away
        assert_eq!(field[0].distance, 1.0);
        assert_eq!(field[0].chunk, (-32, -1));
    }

    /// AUDIT-1115 #2: the ground of a tall world's chunk above y 255 is the summary's height (it was capped at 255).
    #[test]
    fn summary_of_a_tall_chunk_reads_the_high_band() {
        let h = 512;
        let mut blocks = vec![0u8; 256 * h];
        // column (x 0, z 0): stone to 300, grass 301 with tall grass above; column (1, 0): stone to 200
        blocks[..=300].fill(1);
        blocks[301] = 2;
        blocks[302] = 31;
        blocks[16 * h..16 * h + 201].fill(1);
        let mut c = Chunk::from_tall_blocks(&blocks, 0, 0, true);
        c.populate_height_map(true);
        let s = BlendSummary::from_chunk(&c);
        assert_eq!(s.height[0], 301);
        assert_eq!(s.top_block[0], 2);
        assert_eq!(s.height[1], 200);
    }

    #[test]
    fn summary_of_a_known_chunk() {
        let mut c = Chunk::empty(3, -2);
        // column (0, 0): stone to y 60, dirt 61, grass 62, a log tower on top (63..66) with leaves
        for y in 0..=60 {
            set(&mut c, 0, y, 0, 1);
        }
        set(&mut c, 0, 61, 0, 3);
        set(&mut c, 0, 62, 0, 2);
        for y in 63..=66 {
            set(&mut c, 0, y, 0, 17);
        }
        set(&mut c, 0, 67, 0, 18);
        // column (1, 0): ocean: stone to 50, water 51..=62
        for y in 0..=50 {
            set(&mut c, 1, y, 0, 1);
        }
        for y in 51..=62 {
            set(&mut c, 1, y, 0, 9);
        }
        // column (2, 0): ice over water over sand
        set(&mut c, 2, 40, 0, 12);
        set(&mut c, 2, 41, 0, 9);
        set(&mut c, 2, 42, 0, 9);
        set(&mut c, 2, 43, 0, 79);
        // column (3, 0): grass with tall grass and a snow layer above
        set(&mut c, 3, 70, 0, 2);
        set(&mut c, 3, 71, 0, 31);
        set(&mut c, 3, 72, 0, 78);
        c.biomes[0] = 4;
        c.biomes[1] = 0;
        let s = BlendSummary::from_chunk(&c);
        assert_eq!((s.cx, s.cz), (3, -2));
        assert_eq!((s.height[0], s.water[0], s.top_block[0], s.biome[0]), (62, -1, 2, 4));
        assert_eq!((s.height[1], s.water[1], s.top_block[1], s.biome[1]), (50, 62, 1, 0));
        assert_eq!((s.height[2], s.water[2], s.top_block[2]), (40, 43, 12));
        assert_eq!((s.height[3], s.water[3], s.top_block[3]), (70, -1, 2));
        // an empty column
        assert_eq!((s.height[5], s.water[5], s.top_block[5], s.biome[5]), (-1, -1, 0, 255));
    }

    fn set(c: &mut Chunk, x: i32, y: i32, z: i32, id: i32) {
        let sec = (y >> 4) as usize;
        if c.sections[sec].is_none() {
            c.sections[sec] = Some(Box::new(crate::chunk::Section::new(y & !15, true)));
        }
        c.sections[sec].as_mut().unwrap().set_block(x, y & 15, z, id);
    }

    #[test]
    fn side_file_roundtrip_and_damage() {
        let mut c = Chunk::empty(33, 1);
        set(&mut c, 4, 30, 4, 1);
        c.gen_stamp = Some(GenStamp::new("0123456789abcdef"));
        let s = Arc::new(BlendSummary::from_chunk(&c));
        let plain = Arc::new(BlendSummary::from_chunk(&Chunk::empty(34, 1)));
        let mut map = HashMap::new();
        map.insert(1u16 + 32, Some(s.clone()));
        map.insert(2u16 + 32, Some(plain.clone()));
        map.insert(9u16, None);
        let bytes = encode_side_file(&map);
        let back = decode_side_file(1, 0, &bytes);
        assert_eq!(back.len(), 2);
        assert_eq!(back[&33].as_deref(), Some(&*s));
        assert_eq!(back[&34].as_deref(), Some(&*plain));
        assert!(decode_side_file(1, 0, &bytes[..bytes.len() - 1]).is_empty());
        assert!(decode_side_file(1, 0, b"junk").is_empty());
        assert!(decode_side_file(1, 0, &[]).is_empty());
    }
}
