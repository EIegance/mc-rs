//! LK-4 (`docs/extensions/lod/LOOK-IMPL.md`, "Biome tint clipmap"; **not vanilla**, part of the distant terrain's look): the grass, foliage and water tint of
//! the distant terrain per world column, in a clipmap the fragment shader reads, instead of one biome per quad.
//!
//! Six levels, texel = 1, 2, 4, 8, 16, 32 blocks, 256 x 256 texels each (windows of 256 .. 8192 blocks), three kinds (grass, foliage, water) = 18 layers of
//! `0xFFRRGGBB`, toroidal: the column `X` of level `k` lives at texel `(X >> k) & 255`; the window's origin moves in steps of 16 texels. Level 0 is vanilla's
//! per-block colour: [`biome_blend::average`] of the (2r+1)^2 columns round the column with the user's `biome_blend` (1 = the 3 x 3 of `GrassBlock`,
//! `LeavesBlock` and `LiquidBlock`), so the distant terrain at the seam to the real chunks blends exactly as they do. A texel of level `k > 0` is the mean
//! of the four texels of level `k - 1` below it where that level has them, else the colour of its own biome.
//!
//! The biome of a column comes from, best first: the loaded real chunks ([`TintClip::feed_chunk`]), the surface maps of the level's sections
//! ([`TintClip::set_surface`], made by the mesher), the coarser level's texel above it (a column whose section is not there yet), plains.
//!
//! Plain data and no Vulkan: [`TintClip::process`] turns what changed into the rows the renderer writes into its buffer ([`Batch`]).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use mc_lod::mesh::Surface;

use crate::biome_blend;

/// Levels of the clipmap.
pub const LEVELS: usize = 6;
/// Texels on a side of every level's window.
pub const EDGE: i32 = 256;
/// The window's origin moves in steps of this many texels.
pub const STEP: i32 = 16;
/// Tint kinds in the clipmap (the shader's kinds 1..3: grass, foliage, water).
pub const KINDS: usize = 3;
/// Words of one layer.
pub const LAYER_WORDS: usize = (EDGE * EDGE) as usize;
/// The slot of a biome's row in the colour table that holds its plant cover.
pub const COVER_SLOT: usize = 6;
/// The slot of a biome's cold marker (the far canopies' snow, `lod_tables::SNOW_BIOME`).
pub const SNOW_SLOT: usize = 7;
/// The plains' id (the biome of a column nothing knows).
const PLAINS: u8 = 1;
const UNKNOWN: u16 = 0xFFFF;
/// What [`TintClip::process`] does in one call, in samples (a level 0 texel costs (2r+1)^2, the others 4): about a millisecond.
pub const WORK_PER_TICK: usize = 600_000;
/// The real chunks are read again this often (ticks).
pub const FEED_EVERY: u32 = 10;

/// The rows one [`TintClip::process`] made: `(word offset after the header, words)` runs of whole rows, and the origins when they changed.
#[derive(Default, Debug, PartialEq, Eq)]
pub struct Batch {
    pub header: Option<[i32; 12]>,
    pub rows: Vec<(usize, Vec<u32>)>,
}

impl Batch {
    pub fn is_empty(&self) -> bool {
        self.header.is_none() && self.rows.is_empty()
    }
}

pub struct TintClip {
    org: [Option<(i32, i32)>; LEVELS],
    /// Per level, `z & 255) * 256 + (x & 255)`: the biome of the column, [`UNKNOWN`] if no source has it.
    biome: Vec<Vec<u16>>,
    /// Level 0: the texel's biome came from a loaded real chunk (a surface map does not replace it).
    real: Vec<bool>,
    /// `layer * LAYER_WORDS + (z & 255) * 256 + (x & 255)`, layer = level * 3 + kind.
    colours: Vec<u32>,
    /// Absolute texel rows to compute, per level.
    dirty: [BTreeSet<i32>; LEVELS],
    surfaces: HashMap<(u8, i32, i32), BTreeMap<i32, Box<Surface>>>,
    /// `biome * 8 + kind`: 0x00RRGGBB (`LodTables::tints`).
    table: Vec<u32>,
    radius: u8,
    header_dirty: bool,
    want_feed: bool,
}

impl Default for TintClip {
    fn default() -> Self {
        Self::new()
    }
}

#[inline]
fn slot(x: i32, z: i32) -> usize {
    ((z & 255) * 256 + (x & 255)) as usize
}

/// The origin a camera column wants for a level: the window centred on it, in steps of [`STEP`].
fn snap(t: i32) -> i32 {
    (t + STEP / 2).div_euclid(STEP) * STEP
}

impl TintClip {
    pub fn new() -> TintClip {
        let mut c = TintClip {
            org: [None; LEVELS],
            biome: vec![vec![UNKNOWN; LAYER_WORDS]; LEVELS],
            real: vec![false; LAYER_WORDS],
            colours: Vec::new(),
            dirty: Default::default(),
            surfaces: HashMap::new(),
            table: Vec::new(),
            radius: biome_blend::VANILLA,
            header_dirty: false,
            want_feed: true,
        };
        c.fill_colours();
        c
    }

    /// Everything gone but the colour table (a new world or dimension).
    pub fn reset(&mut self) {
        let (table, radius) = (std::mem::take(&mut self.table), self.radius);
        *self = TintClip::new();
        self.table = table;
        self.radius = radius;
        self.fill_colours();
    }

    fn table_colour(&self, biome: u8, kind: usize) -> u32 {
        self.table.get(biome as usize * 8 + kind + 1).copied().unwrap_or(0xFF_FFFF) & 0xFF_FFFF
    }

    /// Slice 5: the plant cover (0..=255) of a biome, word 6 of its table row (`lod_tables::plant_cover`); 0 when the table has none.
    fn table_cover(&self, biome: u8) -> u32 {
        self.table.get(biome as usize * 8 + COVER_SLOT).copied().unwrap_or(0) & 0xFF
    }

    /// 255 when the biome is cold (its table row's slot 7 is `SNOW_BIOME`), else 0: the far canopies' snow flag (lod-fix3 H1; the quads carry no biome byte).
    fn table_cold(&self, biome: u8) -> u32 {
        if self.table.get(biome as usize * 8 + SNOW_SLOT).copied() == Some(crate::lod_tables::SNOW_BIOME) {
            255
        } else {
            0
        }
    }

    /// The top byte of a texel of `kind`: the plant cover of the grass layer (the shader mixes the far grass top toward the tall grass by it), the cold flag of the
    /// foliage layer (the shader wears the snow on the canopy tops by it; 255 in a cold biome, averaged like the cover), 0xFF for the water.
    fn alpha(&self, biome: u8, kind: usize) -> u32 {
        match kind {
            0 => self.table_cover(biome) << 24,
            1 => self.table_cold(biome) << 24,
            _ => 0xFF00_0000,
        }
    }

    /// Every texel the colour of plains until it is computed (the first frames show that, not black).
    fn fill_colours(&mut self) {
        self.colours = vec![0; LEVELS * KINDS * LAYER_WORDS];
        for l in 0..LEVELS * KINDS {
            let c = self.alpha(PLAINS, l % KINDS) | self.table_colour(PLAINS, l % KINDS);
            self.colours[l * LAYER_WORDS..(l + 1) * LAYER_WORDS].fill(c);
        }
    }

    /// The colour table (`biome * 8 + kind`), new with the atlas / colour maps: every row is made again.
    pub fn set_table(&mut self, table: Vec<u32>) {
        if self.table == table {
            return;
        }
        self.table = table;
        self.fill_colours();
        self.mark_all();
    }

    /// The `biome_blend` radius; a change makes level 0 again (the others follow).
    pub fn set_radius(&mut self, r: u8) {
        let r = r.min(biome_blend::MAX_RADIUS);
        if r != self.radius {
            self.radius = r;
            self.mark_all();
        }
    }

    fn mark_all(&mut self) {
        for k in 0..LEVELS {
            if let Some((_, oz)) = self.org[k] {
                self.dirty[k].extend(oz..oz + EDGE);
            }
        }
    }

    fn in_window(&self, k: usize, x: i32, z: i32) -> bool {
        self.org[k].is_some_and(|(ox, oz)| (ox..ox + EDGE).contains(&x) && (oz..oz + EDGE).contains(&z))
    }

    /// Moves the windows after the camera's block column. A level whose window the camera left by [`STEP`] texels or more gets a new one (its texels are
    /// read again from the maps; the real chunks are asked for again).
    pub fn move_to(&mut self, cx: i32, cz: i32) {
        for k in 0..LEVELS {
            let t = ((cx >> k) - EDGE / 2, (cz >> k) - EDGE / 2);
            let moved = match self.org[k] {
                None => true,
                Some((ox, oz)) => (t.0 - ox).abs() >= STEP || (t.1 - oz).abs() >= STEP,
            };
            if moved {
                self.org[k] = Some((snap(t.0), snap(t.1)));
                self.rebuild(k);
                self.header_dirty = true;
                if k == 0 {
                    self.want_feed = true;
                }
            }
        }
    }

    /// The biome map of level `k` from the surface maps (its window is new).
    fn rebuild(&mut self, k: usize) {
        let (ox, oz) = self.org[k].unwrap();
        self.biome[k].fill(UNKNOWN);
        if k == 0 {
            self.real.fill(false);
        }
        let (sx0, sx1) = (ox.div_euclid(32), (ox + EDGE - 1).div_euclid(32));
        let (sz0, sz1) = (oz.div_euclid(32), (oz + EDGE - 1).div_euclid(32));
        for sz in sz0..=sz1 {
            for sx in sx0..=sx1 {
                self.refresh(k, sx, sz);
            }
        }
        self.dirty[k].clear();
        self.dirty[k].extend(oz..oz + EDGE);
        // (a level that does not know a column shows its parent's: the children of this level's texels may change)
        if k > 0 {
            if let Some((_, coz)) = self.org[k - 1] {
                self.dirty[k - 1].extend(coz..coz + EDGE);
            }
        }
    }

    /// The biome of column `(tx, tz)` of level `k` from the surfaces: the highest section that has its top there.
    fn lod_biome(&self, k: usize, tx: i32, tz: i32) -> Option<u8> {
        let col = self.surfaces.get(&(k as u8, tx.div_euclid(32), tz.div_euclid(32)))?;
        let (lx, lz) = (tx.rem_euclid(32) as usize, tz.rem_euclid(32) as usize);
        col.values().rev().find(|s| s.has(lx, lz)).map(|s| s.biome[lz * 32 + lx])
    }

    /// Makes the texels of section column `(sx, sz)` of level `k` again from the surfaces (those inside the window).
    fn refresh(&mut self, k: usize, sx: i32, sz: i32) {
        let Some((ox, oz)) = self.org[k] else { return };
        let (x0, x1) = ((sx * 32).max(ox), (sx * 32 + 32).min(ox + EDGE));
        let (z0, z1) = ((sz * 32).max(oz), (sz * 32 + 32).min(oz + EDGE));
        if x0 >= x1 || z0 >= z1 {
            return;
        }
        for z in z0..z1 {
            for x in x0..x1 {
                let i = slot(x, z);
                if k == 0 && self.real[i] {
                    continue;
                }
                self.biome[k][i] = self.lod_biome(k, x, z).map_or(UNKNOWN, u16::from);
            }
        }
        self.mark_range(k, z0, z1);
    }

    /// Rows `z0..z1` of level `k` changed their biome: their colours (with the blend, the rows round them) and the texels below them that read this level
    /// where they know no biome of their own.
    fn mark_range(&mut self, k: usize, z0: i32, z1: i32) {
        let Some((_, oz)) = self.org[k] else { return };
        let r = if k == 0 { i32::from(self.radius) } else { 0 };
        let (lo, hi) = ((z0 - r).max(oz), (z1 + r).min(oz + EDGE));
        self.dirty[k].extend(lo..hi.max(lo));
        if k > 0 {
            self.mark_range(k - 1, z0 * 2, z1 * 2);
        }
    }

    /// The surface map of section `key` (level, x, y, z) arrives, changes or goes (None).
    pub fn set_surface(&mut self, level: u8, sx: i32, sy: i32, sz: i32, s: Option<Box<Surface>>) {
        if level as usize >= LEVELS {
            return;
        }
        let k = (level, sx, sz);
        match s {
            Some(s) => {
                let col = self.surfaces.entry(k).or_default();
                if col.get(&sy).is_some_and(|old| **old == *s) {
                    return;
                }
                col.insert(sy, s);
            }
            None => {
                let Some(col) = self.surfaces.get_mut(&k) else { return };
                if col.remove(&sy).is_none() {
                    return;
                }
                if col.is_empty() {
                    self.surfaces.remove(&k);
                }
            }
        }
        self.refresh(level as usize, sx, sz);
    }

    /// Whether the real chunks should be read now (the window of level 0 moved).
    pub fn wants_feed(&self) -> bool {
        self.want_feed
    }

    /// A loaded real chunk's biomes (`z << 4 | x`; 255 = not known): they win over the surface maps in level 0's window.
    pub fn feed_chunk(&mut self, cx: i32, cz: i32, biomes: &[u8]) {
        if biomes.len() < 256 || self.org[0].is_none() {
            return;
        }
        let (x0, z0) = (cx * 16, cz * 16);
        for dz in 0..16 {
            let mut row = false;
            for dx in 0..16 {
                let b = biomes[(dz * 16 + dx) as usize];
                let (x, z) = (x0 + dx, z0 + dz);
                if b == 255 || !self.in_window(0, x, z) {
                    continue;
                }
                let i = slot(x, z);
                if !self.real[i] || self.biome[0][i] != u16::from(b) {
                    self.real[i] = true;
                    self.biome[0][i] = u16::from(b);
                    row = true;
                }
            }
            if row {
                self.mark_range(0, z0 + dz, z0 + dz + 1);
            }
        }
    }

    /// The feed is done for now.
    pub fn fed(&mut self) {
        self.want_feed = false;
    }

    /// The biome a column shows: its own, else its parent's, ..., else plains.
    fn effective(&self, mut k: usize, mut x: i32, mut z: i32) -> u8 {
        loop {
            if self.in_window(k, x, z) {
                let b = self.biome[k][slot(x, z)];
                if b != UNKNOWN {
                    return b as u8;
                }
            }
            k += 1;
            if k == LEVELS {
                return PLAINS;
            }
            x >>= 1;
            z >>= 1;
        }
    }

    /// The colour of the (2r+1) x (2r+1) columns round `(x, z)` for each kind, as vanilla's `getColorTint` (the sums per channel over n, integer division).
    fn level0_colours(&self, row: &[Vec<u8>], i: usize, n: i32) -> [i32; KINDS] {
        let side = row.len();
        let mut sums = [[0i32; 3]; KINDS];
        for line in row {
            for &b in &line[i..i + side] {
                for (kind, s) in sums.iter_mut().enumerate() {
                    let c = self.table_colour(b, kind) as i32;
                    s[0] += (c >> 16) & 255;
                    s[1] += (c >> 8) & 255;
                    s[2] += c & 255;
                }
            }
        }
        [0, 1, 2].map(|k| biome_blend::join(sums[k][0], sums[k][1], sums[k][2], n))
    }

    /// The plant cover of the (2r+1) x (2r+1) columns round a column (the mean of the biomes' covers: the blend of the grass tint's colour, so the two change together).
    fn level0_cover(&self, row: &[Vec<u8>], i: usize, n: i32) -> u32 {
        let side = row.len();
        let sum: i32 = row.iter().map(|line| line[i..i + side].iter().map(|&b| self.table_cover(b) as i32).sum::<i32>()).sum();
        (sum / n.max(1)) as u32
    }

    /// The cold flag (0..=255) of the foliage layer at texel `i` of a level-0 row set: the share of cold biomes in the blend window.
    fn level0_cold(&self, row: &[Vec<u8>], i: usize, n: i32) -> u32 {
        let side = row.len();
        let sum: i32 = row.iter().map(|line| line[i..i + side].iter().map(|&b| self.table_cold(b) as i32).sum::<i32>()).sum();
        (sum / n.max(1)) as u32
    }

    /// Computes row `z` of level `k` into `out` (`KINDS` rows of 256 words, the slot order of x).
    fn compute_row(&self, k: usize, z: i32, out: &mut [Vec<u32>; KINDS]) {
        let (ox, _) = self.org[k].unwrap();
        if k == 0 {
            let r = i32::from(self.radius);
            let side = (2 * r + 1) as usize;
            let n = (side * side) as i32;
            // the biomes of rows z-r..=z+r, columns ox-r .. ox+256+r
            let rows: Vec<Vec<u8>> = (-r..=r).map(|dz| (ox - r..ox + EDGE + r).map(|x| self.effective(0, x, z + dz)).collect()).collect();
            for t in 0..EDGE as usize {
                let c = self.level0_colours(&rows, t, n);
                let cover = self.level0_cover(&rows, t, n);
                let cold = self.level0_cold(&rows, t, n);
                let s = ((ox + t as i32) & 255) as usize;
                for kind in 0..KINDS {
                    out[kind][s] = match kind {
                        0 => cover << 24,
                        1 => cold << 24,
                        _ => 0xFF00_0000,
                    } | c[kind] as u32 & 0xFF_FFFF;
                }
            }
            return;
        }
        let child_ok = |cx: i32, cz: i32| self.in_window(k - 1, cx, cz) && self.in_window(k - 1, cx + 1, cz + 1);
        for t in 0..EDGE {
            let x = ox + t;
            let s = (x & 255) as usize;
            if child_ok(x * 2, z * 2) {
                for (kind, o) in out.iter_mut().enumerate() {
                    let layer = (k - 1) * KINDS + kind;
                    let at = |dx: i32, dz: i32| self.colours[layer * LAYER_WORDS + slot(x * 2 + dx, z * 2 + dz)] as i32;
                    let c4 = [at(0, 0), at(1, 0), at(0, 1), at(1, 1)];
                    let sum = |sh: i32| c4.iter().map(|c| (c >> sh) & 255).sum::<i32>();
                    let a = if kind <= 1 { ((c4.iter().map(|c| (c >> 24) & 255).sum::<i32>() / 4) as u32) << 24 } else { 0xFF00_0000 };
                    o[s] = a | biome_blend::join(sum(16), sum(8), sum(0), 4) as u32 & 0xFF_FFFF;
                }
            } else {
                let b = self.effective(k, x, z);
                for (kind, o) in out.iter_mut().enumerate() {
                    o[s] = self.alpha(b, kind) | self.table_colour(b, kind);
                }
            }
        }
    }

    /// Computes the dirty rows (level 0 first, then the finer-grained levels they feed) until `work` samples are spent; returns what the renderer writes.
    pub fn process(&mut self, work: usize) -> Batch {
        let mut batch = Batch::default();
        if self.header_dirty {
            self.header_dirty = false;
            let mut h = [0i32; 12];
            for (k, o) in self.org.iter().enumerate() {
                let (ox, oz) = o.unwrap_or((0, 0));
                h[2 * k] = ox;
                h[2 * k + 1] = oz;
            }
            batch.header = Some(h);
        }
        let mut left = work as i64;
        let r = i64::from(self.radius);
        'levels: for k in 0..LEVELS {
            let cost = if k == 0 { EDGE as i64 * (2 * r + 1) * (2 * r + 1) } else { EDGE as i64 * 4 };
            while left > 0 {
                let Some(z) = self.dirty[k].pop_first() else { continue 'levels };
                if self.org[k].is_none() || !(self.org[k].unwrap().1..self.org[k].unwrap().1 + EDGE).contains(&z) {
                    continue;
                }
                left -= cost;
                let mut out = [vec![0u32; 256], vec![0u32; 256], vec![0u32; 256]];
                self.compute_row(k, z, &mut out);
                for (kind, row) in out.into_iter().enumerate() {
                    let at = (k * KINDS + kind) * LAYER_WORDS + ((z & 255) * 256) as usize;
                    self.colours[at..at + 256].copy_from_slice(&row);
                    batch.rows.push((at, row));
                }
                if k + 1 < LEVELS && self.in_window(k + 1, self.org[k + 1].map_or(0, |o| o.0), z >> 1) {
                    self.dirty[k + 1].insert(z >> 1);
                }
            }
            break;
        }
        batch
    }

    /// Whether `process` has anything to do (rows to compute, origins to report).
    pub fn has_work(&self) -> bool {
        self.header_dirty || self.dirty.iter().any(|d| !d.is_empty())
    }

    /// Rows still to compute.
    #[cfg(test)]
    pub fn pending(&self) -> usize {
        self.dirty.iter().map(|d| d.len()).sum()
    }

    /// The colour of column `(x, z)` at level `k`, kind 0..3 (tests).
    #[cfg(test)]
    pub fn colour(&self, k: usize, kind: usize, x: i32, z: i32) -> u32 {
        self.colours[(k * KINDS + kind) * LAYER_WORDS + slot(x, z)] & 0xFF_FFFF
    }

    pub fn origin(&self, k: usize) -> Option<(i32, i32)> {
        self.org[k]
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------------
// the worker thread

/// What [`TintClip::process`] does in one slice of the worker (samples): about 50 microseconds, the longest the game thread can wait for the lock
/// while rows are computed.
pub const SLICE_WORK: usize = 12_000;
/// How often the worker wakes (milliseconds), and its budget per wake: [`WORK_PER_TICK`] per 50 ms, as the game thread had it.
pub const CYCLE_MS: u64 = 25;
pub const CYCLE_WORK: usize = WORK_PER_TICK / 2;

/// What the game thread asks of the clipmap; the worker applies it in order.
enum Cmd {
    Surface(u8, i32, i32, i32, Option<Box<Surface>>),
    /// Loaded real chunks' biomes `(cx, cz, biomes)`, read while level 0's window had this origin.
    Feed(Vec<(i32, i32, Vec<u8>)>, (i32, i32)),
    Table(Vec<u32>),
    Reset,
}

#[derive(Default)]
struct Inbox {
    cmds: Vec<Cmd>,
    cam: Option<(i32, i32)>,
    radius: Option<u8>,
}

/// The clipmap and its queues (LK-4 cost fix): everything that costs CPU (the windows' moves, the surface maps, the real chunks' biomes, the rows)
/// runs on the worker thread; the game thread only queues what happened and takes the rows that are ready ([`TintShared::take_batch`]).
pub struct TintShared {
    clip: Mutex<TintClip>,
    inbox: Mutex<Inbox>,
    outbox: Mutex<Batch>,
    stop: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Batch {
    /// Appends `b`: its rows go after ours, its origins (the later ones) replace ours.
    pub fn merge(&mut self, b: Batch) {
        if b.header.is_some() {
            self.header = b.header;
        }
        self.rows.extend(b.rows);
    }
}

impl TintShared {
    fn new() -> TintShared {
        TintShared { clip: Mutex::new(TintClip::new()), inbox: Mutex::default(), outbox: Mutex::default(), stop: AtomicBool::new(false) }
    }

    /// The surface map of section `(level, x, y, z)` arrives, changes or goes.
    pub fn surface(&self, level: u8, x: i32, y: i32, z: i32, s: Option<Box<Surface>>) {
        lock(&self.inbox).cmds.push(Cmd::Surface(level, x, y, z, s));
    }

    /// The camera's block column and the `biome_blend` radius (the last call before the worker wakes counts).
    pub fn camera(&self, x: i32, z: i32, radius: u8) {
        let mut i = lock(&self.inbox);
        i.cam = Some((x, z));
        i.radius = Some(radius);
    }

    /// The colour table of a new atlas.
    pub fn table(&self, table: Vec<u32>) {
        lock(&self.inbox).cmds.push(Cmd::Table(table));
    }

    /// A new world or dimension: what is queued and what is ready is dropped, the clipmap starts again.
    pub fn reset(&self) {
        let mut i = lock(&self.inbox);
        i.cmds.clear();
        i.cmds.push(Cmd::Reset);
        drop(i);
        *lock(&self.outbox) = Batch::default();
    }

    /// Whether the real chunks should be read now, and the origin of level 0's window to read them for; `None` while the worker holds the clipmap
    /// (asked again next tick: the game thread never waits for it).
    pub fn feed_state(&self) -> Option<(bool, Option<(i32, i32)>)> {
        let c = self.clip.try_lock().ok()?;
        Some((c.wants_feed(), c.origin(0)))
    }

    /// The biomes of the real chunks round level 0's window, read while it had `origin` (a later window drops what it does not cover).
    pub fn feed(&self, chunks: Vec<(i32, i32, Vec<u8>)>, origin: (i32, i32)) {
        lock(&self.inbox).cmds.push(Cmd::Feed(chunks, origin));
    }

    /// The rows that are ready, to go to the renderer in order.
    pub fn take_batch(&self) -> Batch {
        std::mem::take(&mut *lock(&self.outbox))
    }

    /// One wake of the worker: the queued changes, then up to [`CYCLE_WORK`] samples of rows. Returns whether rows are still to compute.
    pub fn cycle(&self) -> bool {
        let (cmds, cam, radius) = {
            let mut i = lock(&self.inbox);
            (std::mem::take(&mut i.cmds), i.cam.take(), i.radius.take())
        };
        for cmd in cmds {
            let mut c = lock(&self.clip);
            match cmd {
                Cmd::Surface(l, x, y, z, s) => c.set_surface(l, x, y, z, s),
                Cmd::Feed(chunks, origin) => {
                    for (cx, cz, b) in &chunks {
                        c.feed_chunk(*cx, *cz, b);
                    }
                    if c.origin(0) == Some(origin) {
                        c.fed();
                    }
                }
                Cmd::Table(t) => c.set_table(t),
                Cmd::Reset => c.reset(),
            }
        }
        if cam.is_some() || radius.is_some() {
            let mut c = lock(&self.clip);
            if let Some(r) = radius {
                c.set_radius(r);
            }
            if let Some((x, z)) = cam {
                c.move_to(x, z);
            }
        }
        let mut left = CYCLE_WORK as i64;
        while left > 0 {
            let b = {
                let mut c = lock(&self.clip);
                if !c.has_work() {
                    return false;
                }
                c.process(SLICE_WORK)
            };
            left -= SLICE_WORK as i64;
            if !b.is_empty() {
                lock(&self.outbox).merge(b);
            }
        }
        true
    }
}

/// The thread that runs [`TintShared::cycle`]; it ends when this is dropped.
pub struct TintWorker {
    shared: Arc<TintShared>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl TintWorker {
    pub fn spawn() -> TintWorker {
        let shared = Arc::new(TintShared::new());
        let s = shared.clone();
        let thread = std::thread::Builder::new()
            .name("lod-tint".into())
            .spawn(move || {
                while !s.stop.load(Ordering::Relaxed) {
                    s.cycle();
                    std::thread::park_timeout(Duration::from_millis(CYCLE_MS));
                }
            })
            .ok();
        TintWorker { shared, thread }
    }

    /// No thread: the caller runs [`TintShared::cycle`] itself (tests).
    #[cfg(test)]
    pub fn manual() -> TintWorker {
        TintWorker { shared: Arc::new(TintShared::new()), thread: None }
    }

    pub fn shared(&self) -> &Arc<TintShared> {
        &self.shared
    }
}

impl Drop for TintWorker {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            t.thread().unpark();
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SWAMP: u8 = 6;
    const FOREST: u8 = 4;

    /// A colour table: every biome a grass colour of its own, foliage twice as dark, water white except the swamp.
    fn table() -> Vec<u32> {
        let mut t = vec![0xFF_FFFFu32; 256 * 8];
        for b in 0..256usize {
            let g = ((b as u32 * 37 + 11) & 0xFF) << 16 | ((b as u32 * 91 + 5) & 0xFF) << 8 | ((b as u32 * 53 + 200) & 0xFF);
            t[b * 8 + 1] = g;
            t[b * 8 + 2] = (g >> 1) & 0x7F_7F7F;
            t[b * 8 + 3] = if b == SWAMP as usize { 0xE0FFAE } else { 0xFF_FFFF };
        }
        t
    }

    fn clip_at(x: i32, z: i32) -> TintClip {
        let mut c = TintClip::new();
        c.set_table(table());
        c.move_to(x, z);
        c
    }

    fn drain(c: &mut TintClip) -> Batch {
        let mut all = Batch::default();
        for _ in 0..10_000 {
            let b = c.process(10_000_000);
            if b.header.is_some() {
                all.header = b.header;
            }
            all.rows.extend(b.rows);
            if c.pending() == 0 {
                break;
            }
        }
        assert_eq!(c.pending(), 0);
        all
    }

    /// Real chunks `cx0..=cx1` x `cz0..=cz1` with `biome(x, z)` per world column.
    fn feed(c: &mut TintClip, cx: std::ops::RangeInclusive<i32>, cz: std::ops::RangeInclusive<i32>, biome: impl Fn(i32, i32) -> u8) {
        for chunk_z in cz {
            for chunk_x in cx.clone() {
                let bytes: Vec<u8> = (0..256).map(|i| biome(chunk_x * 16 + i % 16, chunk_z * 16 + i / 16)).collect();
                c.feed_chunk(chunk_x, chunk_z, &bytes);
            }
        }
    }

    /// The edge between swamp (x < 3) and forest: the swamp's columns on the left.
    fn edge(x: i32, _z: i32) -> u8 {
        if x < 3 { SWAMP } else { FOREST }
    }

    #[test]
    fn level_0_is_the_three_by_three_average_of_grassblock_on_a_biome_edge() {
        let mut c = clip_at(0, 0);
        feed(&mut c, -8..=7, -8..=7, edge);
        drain(&mut c);
        let t = table();
        for kind in 0..KINDS {
            for x in -20..20 {
                let want = biome_blend::average(1, x, 5, |cx, cz| t[edge(cx, cz) as usize * 8 + kind + 1] as i32);
                assert_eq!(c.colour(0, kind, x, 5) as i32, want, "kind {kind} column {x}");
            }
        }
        // (the columns beside the edge are a mix, the ones far from it are the biome's own colour)
        assert_ne!(c.colour(0, 0, 2, 5), t[SWAMP as usize * 8 + 1]);
        assert_eq!(c.colour(0, 0, -10, 5), t[SWAMP as usize * 8 + 1]);
        assert_eq!(c.colour(0, 0, 10, 5), t[FOREST as usize * 8 + 1]);
    }

    /// The raw word of a texel (the top byte is the plant cover in the grass layer).
    fn raw(c: &TintClip, k: usize, kind: usize, x: i32, z: i32) -> u32 {
        c.colours[(k * KINDS + kind) * LAYER_WORDS + slot(x, z)]
    }

    #[test]
    fn the_grass_layers_top_byte_is_the_plant_cover_blended_like_the_colour_and_the_other_layers_stay_opaque() {
        // slice 5: the swamp covers 30, the forest 200; the other biomes' words are the table's default (0xFFFFFF: cover 255)
        let mut t = table();
        t[SWAMP as usize * 8 + COVER_SLOT] = 30;
        t[FOREST as usize * 8 + COVER_SLOT] = 200;
        let mut c = TintClip::new();
        c.set_table(t);
        c.move_to(0, 0);
        feed(&mut c, -8..=7, -8..=7, edge);
        drain(&mut c);
        // far from the edge: the biome's own cover; beside it the mean of the 3 x 3 (x = 2: columns 1, 2 swamp, 3 forest, three rows each)
        assert_eq!(raw(&c, 0, 0, -10, 5) >> 24, 30);
        assert_eq!(raw(&c, 0, 0, 10, 5) >> 24, 200);
        assert_eq!(raw(&c, 0, 0, 2, 5) >> 24, (30 * 6 + 200 * 3) / 9);
        assert_eq!(raw(&c, 0, 1, -10, 5) >> 24, 0, "no cold biome: the foliage layer carries no cold flag");
        assert_eq!(raw(&c, 0, 2, -10, 5) >> 24, 0xFF, "water carries no cover");
        // the colour is untouched by the byte
        assert_eq!(c.colour(0, 0, 10, 5), table()[FOREST as usize * 8 + 1]);
        // a level-1 texel: the mean of its four texels' covers
        let kids: u32 = [(0, 0), (1, 0), (0, 1), (1, 1)].iter().map(|&(dx, dz)| raw(&c, 0, 0, 2 + dx, 4 + dz) >> 24).sum();
        assert_eq!(raw(&c, 1, 0, 1, 2) >> 24, kids / 4);
        // before anything is computed the texels hold plains' cover
        let fresh = TintClip::new();
        let mut f = fresh;
        let mut t2 = table();
        t2[PLAINS as usize * 8 + COVER_SLOT] = 77;
        f.set_table(t2);
        assert_eq!(raw(&f, 0, 0, 0, 0) >> 24, 77);
    }

    #[test]
    fn the_foliage_layers_top_byte_is_the_cold_flag_blended_and_averaged_like_the_cover() {
        // lod-fix3 H1: the shader cannot read a biome off the quads (the byte is 0), it reads the cold flag of the column's foliage texel
        let mut t = table();
        t[SWAMP as usize * 8 + SNOW_SLOT] = crate::lod_tables::SNOW_BIOME; // the "taiga" of this test
        let mut c = TintClip::new();
        c.set_table(t);
        c.move_to(0, 0);
        feed(&mut c, -8..=7, -8..=7, edge);
        drain(&mut c);
        assert_eq!(raw(&c, 0, 1, -10, 5) >> 24, 255, "a taiga column's foliage texel is flagged");
        assert_eq!(raw(&c, 0, 1, 10, 5) >> 24, 0, "a forest column's is not");
        assert_eq!(raw(&c, 0, 1, 2, 5) >> 24, 255 * 6 / 9, "beside the edge the share of cold columns in the blend window");
        let kids: u32 = [(0, 0), (1, 0), (0, 1), (1, 1)].iter().map(|&(dx, dz)| raw(&c, 0, 1, 2 + dx, 4 + dz) >> 24).sum();
        assert_eq!(raw(&c, 1, 1, 1, 2) >> 24, kids / 4, "a level-1 texel averages its four");
        assert_eq!(raw(&c, 1, 1, -5, 2) >> 24, 255, "the coarser levels keep the flag of a cold area");
        // the grass and water layers are untouched by it, the colour too
        assert_eq!(raw(&c, 0, 2, -10, 5) >> 24, 0xFF);
        assert_eq!(c.colour(0, 1, 10, 5), table()[FOREST as usize * 8 + 2]);
        // a table with no cold biome flags nothing at any level
        let mut f = TintClip::new();
        f.set_table(table());
        f.move_to(0, 0);
        feed(&mut f, -8..=7, -8..=7, edge);
        drain(&mut f);
        assert_eq!(raw(&f, 1, 1, -5, 2) >> 24, 0);
    }

    #[test]
    fn the_blend_follows_biome_blend() {
        let t = table();
        for r in [0u8, 1, 3, 7] {
            let mut c = TintClip::new();
            c.set_table(t.clone());
            c.set_radius(r);
            c.move_to(0, 0);
            feed(&mut c, -8..=7, -8..=7, edge);
            drain(&mut c);
            for x in [-6, 0, 1, 2, 3, 5, 9] {
                let want = biome_blend::average(r, x, -3, |cx, cz| t[edge(cx, cz) as usize * 8 + 1] as i32);
                assert_eq!(c.colour(0, 0, x, -3) as i32, want, "radius {r} column {x}");
            }
        }
        // changing the radius later makes the rows again
        let mut c = clip_at(0, 0);
        feed(&mut c, -8..=7, -8..=7, edge);
        drain(&mut c);
        let before = c.colour(0, 0, 2, 0);
        c.set_radius(0);
        assert!(c.pending() >= 256);
        drain(&mut c);
        assert_eq!(c.colour(0, 0, 2, 0), t[SWAMP as usize * 8 + 1]);
        assert_ne!(before, c.colour(0, 0, 2, 0));
    }

    #[test]
    fn a_level_1_texel_is_the_mean_of_its_four_level_0_texels() {
        let mut c = clip_at(0, 0);
        feed(&mut c, -8..=7, -8..=7, edge);
        drain(&mut c);
        for kind in 0..KINDS {
            for (x, z) in [(0, 0), (1, 2), (-3, 4), (-1, -1)] {
                let at = |dx: i32, dz: i32| c.colour(0, kind, 2 * x + dx, 2 * z + dz) as i32;
                let sum = |sh: i32| [at(0, 0), at(1, 0), at(0, 1), at(1, 1)].iter().map(|v| (v >> sh) & 255).sum::<i32>();
                assert_eq!(c.colour(1, kind, x, z) as i32, biome_blend::join(sum(16), sum(8), sum(0), 4), "kind {kind} texel ({x}, {z})");
            }
        }
    }

    #[test]
    fn a_shifted_window_keeps_the_texels_it_kept() {
        let mut c = clip_at(0, 0);
        feed(&mut c, -8..=7, -8..=7, edge);
        drain(&mut c);
        let org = c.origin(0).unwrap();
        let kept: Vec<u32> = (-5..10).map(|x| c.colour(0, 0, x, 5)).collect();
        // the camera walks 20 blocks east: level 0 moves by one or more steps, level 1 not yet
        c.move_to(20, 0);
        let moved = c.origin(0).unwrap();
        assert_ne!(org, moved, "level 0 moved");
        assert_eq!(c.origin(1), Some((snap(-128), snap(-128))), "level 1's window is 2 blocks a texel: 20 blocks are 10 texels, it stays");
        feed(&mut c, -8..=9, -8..=7, edge);
        drain(&mut c);
        assert_eq!((-5..10).map(|x| c.colour(0, 0, x, 5)).collect::<Vec<_>>(), kept);
    }

    /// The biome map the incremental test paints: patches of forest and swamp.
    fn patches(x: i32, z: i32) -> u8 {
        if (x.div_euclid(40) + z.div_euclid(24)) & 1 == 0 { FOREST } else { SWAMP }
    }

    /// The surface map of section column `(sx, sz)` at level `k`: every column has its top, the biome of the patch at the column's corner.
    fn patch_surface(k: u8, sx: i32, sz: i32) -> Box<Surface> {
        let mut s = Box::new(Surface { biome: [0; 1024], mask: [u32::MAX; 32] });
        for lz in 0..32 {
            for lx in 0..32 {
                s.biome[lz * 32 + lx] = patches((sx * 32 + lx as i32) << k, (sz * 32 + lz as i32) << k);
            }
        }
        s
    }

    /// The texels the shader reads (within 120 texels of the camera's column, `lod.wgsl` CLIP_HALF_VALID) of every level, keyed by level, kind and absolute texel.
    fn valid_texels(c: &TintClip, cam: (i32, i32)) -> std::collections::BTreeMap<(usize, usize, i32, i32), u32> {
        let mut out = std::collections::BTreeMap::new();
        for k in 0..LEVELS {
            let Some((ox, oz)) = c.origin(k) else { continue };
            let (cx, cz) = (cam.0 >> k, cam.1 >> k);
            for kind in 0..KINDS {
                for z in (cz - 119).max(oz)..(cz + 119).min(oz + EDGE) {
                    for x in (cx - 119).max(ox)..(cx + 119).min(ox + EDGE) {
                        out.insert((k, kind, x, z), raw(c, k, kind, x, z));
                    }
                }
            }
        }
        out
    }

    /// lod-colours (the stripes of water tint in the user's 0.7.21 shots): a clipmap that got its surfaces, moves and real chunks piece by piece, with the rows computed a few at a time
    /// in between, holds what one made in a single go holds (no row left stale, no texel from the window before).
    #[test]
    fn an_incremental_clipmap_equals_one_built_in_one_go() {
        let sections = |c: &mut TintClip| {
            for k in 0..4u8 {
                let reach = 3i32 << (3 - k).min(2);
                for sz in -reach..reach {
                    for sx in -reach..reach {
                        c.set_surface(k, sx, 0, sz, Some(patch_surface(k, sx, sz)));
                    }
                }
            }
        };
        let end = (97, -61);
        let mut a = clip_at(end.0, end.1);
        sections(&mut a);
        feed(&mut a, 0..=12, -9..=-1, patches);
        drain(&mut a);
        // the walk: from the origin to `end` in steps of 7 blocks, 40000 samples of rows a step, the surfaces and the chunks arriving on the way
        let mut b = clip_at(0, 0);
        let mut now = (0, 0);
        let mut n = 0;
        while now != end {
            now = ((now.0 + 7).min(end.0), (now.1 - 5).max(end.1));
            b.move_to(now.0, now.1);
            if n == 3 {
                sections(&mut b);
            }
            if n == 5 {
                feed(&mut b, -3..=4, -9..=2, patches);
            }
            b.process(40_000);
            n += 1;
        }
        feed(&mut b, 0..=12, -9..=-1, patches);
        drain(&mut b);
        let (wa, wb) = (valid_texels(&a, end), valid_texels(&b, end));
        let bad: Vec<_> = wa.iter().filter(|(k, v)| wb.get(k).is_some_and(|w| w != *v)).collect();
        let shared = wa.keys().filter(|k| wb.contains_key(k)).count();
        assert!(shared > 1_000_000, "the windows overlap: {shared}");
        assert!(bad.is_empty(), "{} of {} texels differ, first: {:x?}", bad.len(), shared, &bad[..bad.len().min(6)]);
    }

    #[test]
    fn the_highest_surface_of_a_column_gives_its_biome_and_a_removed_one_gives_it_back() {
        let surf = |biome: u8, cols: &[(usize, usize)]| {
            let mut s = Box::new(Surface { biome: [0; 1024], mask: [0; 32] });
            for &(x, z) in cols {
                s.biome[z * 32 + x] = biome;
                let i = z * 32 + x;
                s.mask[i >> 5] |= 1 << (i & 31);
            }
            s
        };
        let mut c = clip_at(0, 0);
        c.set_surface(0, 0, 1, 0, Some(surf(FOREST, &[(3, 3)])));
        c.set_surface(0, 0, 3, 0, Some(surf(SWAMP, &[(3, 3)])));
        drain(&mut c);
        assert_eq!(c.biome[0][slot(3, 3)], u16::from(SWAMP), "the higher section wins");
        c.set_surface(0, 0, 3, 0, None);
        drain(&mut c);
        assert_eq!(c.biome[0][slot(3, 3)], u16::from(FOREST));
        c.set_surface(0, 0, 1, 0, None);
        assert_eq!(c.biome[0][slot(3, 3)], UNKNOWN);
        assert!(c.surfaces.is_empty(), "nothing is kept for a column that has no surface");
    }

    #[test]
    fn a_column_without_a_biome_shows_its_coarser_level_and_then_plains() {
        let t = table();
        let mut c = clip_at(0, 0);
        drain(&mut c);
        assert_eq!(c.colour(0, 0, 7, 7), t[PLAINS as usize * 8 + 1], "nothing known: plains");
        // a level 1 section says swamp for the texels (0..2, 0..2) of its column 0
        let mut s = Box::new(Surface { biome: [0; 1024], mask: [0; 32] });
        s.biome[0] = SWAMP;
        s.mask[0] = 1;
        c.set_surface(1, 0, 0, 0, Some(s));
        drain(&mut c);
        // level 1 texel (0, 0) is swamp; its four level 0 texels know nothing and show it (blended with their unknown = parent-less neighbours)
        let own = c.effective(0, 0, 0);
        assert_eq!(own, SWAMP);
        assert_eq!(c.effective(0, 2, 0), PLAINS);
    }

    #[test]
    fn the_rows_go_out_whole_and_the_header_once() {
        let mut c = clip_at(100, -50);
        let first = c.process(1_000_000_000);
        let h = first.header.expect("origins on the first call");
        assert_eq!(h[0], snap(100 - 128));
        assert_eq!(h[1], snap(-50 - 128));
        assert_eq!(h[2], snap(50 - 128), "level 1 is in texels of 2 blocks");
        assert!(first.rows.iter().all(|(at, w)| w.len() == 256 && at % 256 == 0));
        assert!(c.process(1_000_000_000).header.is_none());
        assert_eq!(c.pending(), 0);
        // an empty clipmap with a budget of nothing does no work and loses none
        let mut c = clip_at(0, 0);
        let none = c.process(0);
        assert!(none.rows.is_empty());
        assert!(c.pending() > 0);
    }

    #[test]
    fn reset_and_far_cameras_do_not_crash() {
        let mut c = clip_at(-30_000_000, 29_999_999);
        drain(&mut c);
        c.set_surface(9, 0, 0, 0, None);
        c.feed_chunk(0, 0, &[1; 10]);
        c.reset();
        assert_eq!(c.origin(0), None);
        c.move_to(i32::MAX / 2, i32::MIN / 2);
        drain(&mut c);
    }

    /// The words of a clipmap buffer (without its header) after the batches were written in order.
    fn buffer_of(batches: &[Batch]) -> Vec<u32> {
        let mut buf = vec![0u32; LEVELS * KINDS * LAYER_WORDS];
        for b in batches {
            for (at, words) in &b.rows {
                buf[*at..*at + words.len()].copy_from_slice(words);
            }
        }
        buf
    }

    fn edge_chunks(origin: (i32, i32)) -> Vec<(i32, i32, Vec<u8>)> {
        let mut out = Vec::new();
        for cz in (origin.1 >> 4)..=((origin.1 + EDGE - 1) >> 4) {
            for cx in (origin.0 >> 4)..=((origin.0 + EDGE - 1) >> 4) {
                out.push((cx, cz, (0..256).map(|i| edge(cx * 16 + i % 16, cz * 16 + i / 16)).collect()));
            }
        }
        out
    }

    #[test]
    fn the_worker_makes_the_rows_the_direct_calls_make() {
        let mut direct = clip_at(0, 0);
        feed(&mut direct, -8..=7, -8..=7, edge);
        let want = buffer_of(&[drain(&mut direct)]);

        let w = TintWorker::manual();
        let s = w.shared();
        s.table(table());
        s.camera(0, 0, biome_blend::VANILLA);
        let mut batches = Vec::new();
        s.cycle();
        let (wants, origin) = s.feed_state().unwrap();
        assert!(wants);
        s.feed(edge_chunks(origin.unwrap()), origin.unwrap());
        for _ in 0..1000 {
            let more = s.cycle();
            batches.push(s.take_batch());
            if !more {
                break;
            }
        }
        batches.push(s.take_batch());
        assert!(!s.feed_state().unwrap().0, "the feed is done");
        assert_eq!(buffer_of(&batches), want);
        assert!(batches.iter().any(|b| b.header.is_some()), "the origins went out");
    }

    #[test]
    fn a_cycle_with_nothing_queued_does_nothing_and_a_reset_drops_what_is_ready() {
        let w = TintWorker::manual();
        let s = w.shared();
        assert!(!s.cycle());
        assert!(s.take_batch().is_empty());
        s.table(table());
        s.camera(0, 0, 1);
        s.cycle();
        assert!(!s.take_batch().is_empty());
        s.camera(5, 5, 1);
        s.cycle();
        s.reset();
        assert!(s.take_batch().is_empty(), "the rows of the old world are gone");
        // (no camera yet: the clipmap has no window, the cycle finds no work)
        assert!(!s.cycle());
        assert_eq!(s.feed_state(), Some((true, None)));
        s.camera(0, 0, 1);
        assert!(s.cycle() || !s.take_batch().is_empty());
    }

    #[test]
    fn the_worker_thread_makes_rows_and_ends_with_its_owner() {
        let w = TintWorker::spawn();
        w.shared().table(table());
        w.shared().camera(100, 100, 1);
        let mut got = Batch::default();
        for _ in 0..500 {
            got.merge(w.shared().take_batch());
            if got.header.is_some() && got.rows.len() >= 3 * 256 {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(got.header.is_some() && got.rows.len() >= 3 * 256, "{} rows", got.rows.len());
        drop(w); // (joins: a hang here is the test failing)
    }
}
