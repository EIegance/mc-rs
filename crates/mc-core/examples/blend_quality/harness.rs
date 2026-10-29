//! The blend quality harness (world gen project, WG-C4): measures how well chunk blending hides the seam between old (vanilla v0)
//! chunks and chunks of a new config, for a matrix of seeds x configs x frontier shapes. Shared by the `blend_quality` example
//! (full matrix, PNGs, markdown report) and `tests/blend_quality.rs` (a small matrix with asserted thresholds).
//!
//! Every case builds a canvas of `CW x CH` chunks. The chunks the shape names are "old": made by the vanilla generator and saved
//! (with the v0 stamp) to a world folder, so the config published afterwards has exactly that frontier. The other chunks are made
//! twice by the new config: plain (no blending) and blended. Both mosaics are measured, so every number can be read as "without
//! blending / with blending". Nothing here is part of the game; it only drives the generator.
#![allow(dead_code)]

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::chunk::Chunk;
use mc_core::gen_config::{BaseKind, GenConfig};
use mc_core::overworld::{BlendLink, OverworldGenerator};
use mc_core::world::storage::RegionStorage;
use mc_core::world::World;
use mc_core::worldgen_ext::{WorldGenSetup, WorldgenConfig};

/// The canvas, in chunks.
pub const CW: i32 = 24;
pub const CH: i32 = 18;
const WX: usize = CW as usize * 16;
const WZ: usize = CH as usize * 16;
const HEIGHT: usize = 128;
pub const SEEDS: [i64; 3] = [12345, 987_654_321, 31337];

// --- cases -------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// Old = everything west of chunk x 10: one straight seam, 18 chunks long.
    Edge,
    /// Old = west of x 10 or north of z 7: the new region is a quadrant, the seam turns a concave corner.
    Corner,
    /// Old = a 6 x 6 block of chunks in the middle: a small island in new terrain (seam turns four convex corners).
    Island,
    /// Old = west of x 8, a checkerboard for x 8..10, a 50 % scatter for x 10..13: a ragged frontier with holes.
    Ragged,
}

pub const SHAPES: [Shape; 4] = [Shape::Edge, Shape::Corner, Shape::Island, Shape::Ragged];

impl Shape {
    pub fn name(self) -> &'static str {
        match self {
            Shape::Edge => "edge",
            Shape::Corner => "corner",
            Shape::Island => "island",
            Shape::Ragged => "ragged",
        }
    }

    pub fn is_old(self, cx: i32, cz: i32) -> bool {
        match self {
            Shape::Edge => cx < 10,
            Shape::Corner => cx < 10 || cz < 7,
            Shape::Island => (9..15).contains(&cx) && (6..12).contains(&cz),
            Shape::Ragged => {
                if cx < 8 {
                    true
                } else if cx < 10 {
                    (cx + cz) % 2 == 0
                } else if cx < 13 {
                    hash2(cx, cz).is_multiple_of(2)
                } else {
                    false
                }
            }
        }
    }
}

fn hash2(a: i32, b: i32) -> u32 {
    let mut h = (a as u32).wrapping_mul(0x9E37_79B1) ^ (b as u32).wrapping_mul(0x85EB_CA6B);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^ (h >> 13)
}

/// A new config of the matrix.
#[derive(Clone)]
pub struct ConfigCase {
    pub id: String,
    pub cfg: WorldgenConfig,
}

/// The A3 presets and the two extreme configs.
pub fn all_configs() -> Vec<ConfigCase> {
    let mut v: Vec<ConfigCase> = mc_worldgen_config::preset_ids()
        .map(|id| ConfigCase {
            id: id.to_string(),
            cfg: mc_worldgen_config::preset(id).unwrap(),
        })
        .collect();
    // sea level +30: the new terrain is flooded to y 93 next to dry old land
    let mut sea = mc_worldgen_config::preset("vanilla").unwrap();
    sea.gen.terrain.sea_level = 93;
    sea.name = "sea+30".into();
    v.push(ConfigCase {
        id: "sea+30".into(),
        cfg: sea,
    });
    // terrain scale x3: hills three times as tall, the mountain-heavy biome table, base raised
    let mut mtn = mc_worldgen_config::preset("more-mountains").unwrap();
    mtn.gen.terrain.variation_mul *= 3.0;
    mtn.gen.terrain.height_sub -= 1.0;
    mtn.name = "mountains-x3".into();
    v.push(ConfigCase {
        id: "mountains-x3".into(),
        cfg: mtn,
    });
    v
}

// --- chunks and mosaics ------------------------------------------------------------------------------------------------------

/// One generated chunk: the block array before the carvers (terrain + surface), the final one, biomes, the time it took.
pub struct Cell {
    pub terrain: Vec<u8>,
    pub blocks: Vec<u8>,
    pub biomes: [u8; 256],
    /// CPU time of the generation (see `thread_cpu`; ratios only).
    pub cpu: f64,
    pub blended: bool,
}

/// Generations per side and zone cell in the cost measurement (the fastest one counts).
const COST_REPS: usize = 5;

/// The calling thread's CPU time, in units that only ever enter as ratios (so the unit does not matter): nanoseconds on Linux
/// (`CLOCK_THREAD_CPUTIME_ID`), cycles on Windows (`QueryThreadCycleTime`). Wall time would make the cost ratio depend on how
/// many other jobs share the machine (a full check runs ~16 at once); the CPU time a thread accrues while it runs does not
/// depend on that, so the same generator gives the same cost under load. Elsewhere it falls back to wall time.
#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
fn thread_cpu() -> f64 {
    #[repr(C)]
    struct Timespec {
        tv_sec: i64,
        tv_nsec: i64,
    }
    extern "C" {
        fn clock_gettime(clock: i32, tp: *mut Timespec) -> i32;
    }
    const CLOCK_THREAD_CPUTIME_ID: i32 = 3;
    let mut ts = Timespec { tv_sec: 0, tv_nsec: 0 };
    assert_eq!(unsafe { clock_gettime(CLOCK_THREAD_CPUTIME_ID, &mut ts) }, 0, "clock_gettime");
    ts.tv_sec as f64 * 1e9 + ts.tv_nsec as f64
}

#[cfg(windows)]
fn thread_cpu() -> f64 {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentThread() -> *mut std::ffi::c_void;
        fn QueryThreadCycleTime(h: *mut std::ffi::c_void, cycles: *mut u64) -> i32;
    }
    let mut c = 0u64;
    unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut c) };
    c as f64
}

#[cfg(not(any(windows, all(target_os = "linux", target_pointer_width = "64"))))]
fn thread_cpu() -> f64 {
    thread_epoch().elapsed().as_nanos() as f64
}

#[cfg(not(any(windows, all(target_os = "linux", target_pointer_width = "64"))))]
fn thread_epoch() -> std::time::Instant {
    static EPOCH: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    *EPOCH.get_or_init(std::time::Instant::now)
}

fn gen_cell(g: &mut OverworldGenerator, cx: i32, cz: i32) -> Cell {
    let mut blocks = vec![0u8; HEIGHT * 256];
    let mut terrain = Vec::new();
    let t = thread_cpu();
    let ids = g.generate_stages(cx, cz, &mut blocks, &mut |stage, b| {
        if stage == 1 {
            terrain = b.to_vec();
        }
    });
    let cpu = thread_cpu() - t;
    let mut biomes = [0u8; 256];
    for (o, b) in biomes.iter_mut().zip(ids.iter()) {
        *o = *b as u8;
    }
    Cell {
        terrain,
        blocks,
        biomes,
        cpu,
        blended: g.last_blended(),
    }
}

fn canvas(g: &mut OverworldGenerator, only: &dyn Fn(i32, i32) -> bool) -> Vec<Option<Cell>> {
    (0..CH)
        .flat_map(|z| (0..CW).map(move |x| (x, z)))
        .map(|(x, z)| only(x, z).then(|| gen_cell(g, x, z)))
        .collect()
}

fn idx(cx: i32, cz: i32) -> usize {
    (cz * CW + cx) as usize
}

/// Chunk classes of a mosaic.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Class {
    Old = 0,
    Band = 1,
    Far = 2,
}

pub struct Mosaic<'a> {
    pub cells: Vec<&'a Cell>,
    pub class: Vec<Class>,
}

impl<'a> Mosaic<'a> {
    fn cell(&self, wx: usize, wz: usize) -> &'a Cell {
        self.cells[(wz >> 4) * CW as usize + (wx >> 4)]
    }

    fn at(&self, wx: usize, y: usize, wz: usize) -> u8 {
        self.cell(wx, wz).blocks[(wx & 15) << 11 | (wz & 15) << 7 | y]
    }

    fn class_at(&self, wx: usize, wz: usize) -> Class {
        self.class[(wz >> 4) * CW as usize + (wx >> 4)]
    }
}

/// Per-column facts of a mosaic (index `wz * WX + wx`).
pub struct Columns {
    pub ground: Vec<i16>,
    /// y of the topmost water / ice block when it is the topmost block of the column, else -1.
    pub water: Vec<i16>,
    pub top: Vec<u8>,
    pub biome: Vec<u8>,
}

fn is_liquid(b: u8) -> bool {
    matches!(b, 8 | 9 | 79)
}

impl Columns {
    fn new(m: &Mosaic) -> Self {
        let n = WX * WZ;
        let mut c = Columns {
            ground: vec![0; n],
            water: vec![-1; n],
            top: vec![0; n],
            biome: vec![0; n],
        };
        for wz in 0..WZ {
            for wx in 0..WX {
                let cell = m.cell(wx, wz);
                let base = (wx & 15) << 11 | (wz & 15) << 7;
                let i = wz * WX + wx;
                c.biome[i] = cell.biomes[(wx & 15) | (wz & 15) << 4];
                let mut seen_water = -1i16;
                for y in (0..HEIGHT).rev() {
                    let b = cell.blocks[base | y];
                    if b == 0 {
                        continue;
                    }
                    if is_liquid(b) {
                        if seen_water < 0 {
                            seen_water = y as i16;
                        }
                        continue;
                    }
                    c.ground[i] = y as i16;
                    c.top[i] = b;
                    break;
                }
                c.water[i] = seen_water;
            }
        }
        c
    }
}

// --- metrics -----------------------------------------------------------------------------------------------------------------

#[derive(Clone, Default)]
pub struct Hist(pub Vec<u64>);

impl Hist {
    fn add(&mut self, v: usize) {
        if self.0.len() <= v {
            self.0.resize(v + 1, 0);
        }
        self.0[v] += 1;
    }

    pub fn total(&self) -> u64 {
        self.0.iter().sum()
    }

    pub fn max(&self) -> usize {
        self.0.iter().rposition(|&c| c > 0).unwrap_or(0)
    }

    pub fn pct(&self, q: f64) -> usize {
        let total = self.total();
        if total == 0 {
            return 0;
        }
        let want = (total as f64 * q).ceil() as u64;
        let mut acc = 0;
        for (v, &c) in self.0.iter().enumerate() {
            acc += c;
            if acc >= want {
                return v;
            }
        }
        self.max()
    }
}

#[derive(Clone, Default)]
pub struct Metrics {
    // height steps between adjacent columns, in blocks
    pub seam: Hist,
    pub in_old: Hist,
    pub in_new: Hist,
    pub band: Hist,
    /// Largest step to a neighbour of each column of a blended chunk: 0, 1, 2, 3, 4-5, 6-8, 9+.
    pub slope: [u64; 7],
    // surface material along the seam
    pub seam_pairs: u64,
    pub seam_biome_diff: u64,
    pub seam_top_diff: u64,
    pub in_pairs: u64,
    pub in_top_diff: u64,
    /// The longest straight line of consecutive seam pairs that all change biome / top block (blocks).
    pub straight_biome: u32,
    pub straight_top: u32,
    // water
    pub water_pairs_seam: u64,
    pub water_jumps_seam: u64,
    pub water_jump_max: u32,
    pub leaks_seam: u64,
    pub leaks_band: u64,
    pub leaks_in: u64,
    /// The tallest water wall of a leak (surface y of the water minus the ground of the dry column beside it).
    pub leak_h_seam: u32,
    pub leak_h_band: u32,
    pub band_water_pairs: u64,
    pub band_water_steps: u64,
    // floating solid components and one-block gaps, per chunk class
    pub chunks: [u64; 3],
    pub floating: [u64; 3],
    pub floating_voxels: [u64; 3],
    pub gap1: [u64; 3],
    // caves across chunk borders: one side void, the other solid (dead end) / both void (open)
    pub cave_dead_seam: u64,
    pub cave_open_seam: u64,
    pub cave_dead_in: u64,
    pub cave_open_in: u64,
    pub max_ground: i16,
}

fn is_solid_t(b: u8) -> bool {
    !matches!(b, 0 | 8 | 9 | 10 | 11 | 79)
}

fn void_final(b: u8) -> bool {
    matches!(b, 0 | 10 | 11)
}

fn solid_final(b: u8) -> bool {
    !matches!(b, 0 | 8 | 9 | 10 | 11)
}

pub fn measure(m: &Mosaic) -> Metrics {
    let cols = Columns::new(m);
    let mut r = Metrics::default();
    for c in &m.class {
        r.chunks[*c as usize] += 1;
    }
    r.max_ground = cols.ground.iter().copied().max().unwrap_or(0);
    let mut cur_x_biome = vec![0u32; WX];
    let mut cur_x_top = vec![0u32; WX];
    for wz in 0..WZ {
        let (mut cur_z_biome, mut cur_z_top) = (0u32, 0u32);
        for wx in 0..WX {
            let a = wz * WX + wx;
            let ca = m.class_at(wx, wz);
            // the largest step to a neighbour, for the slope histogram of band columns
            if ca == Class::Band {
                let mut worst = 0i32;
                for (nx, nz) in [
                    (wx.wrapping_sub(1), wz),
                    (wx + 1, wz),
                    (wx, wz.wrapping_sub(1)),
                    (wx, wz + 1),
                ] {
                    if nx < WX && nz < WZ {
                        worst = worst
                            .max((cols.ground[a] as i32 - cols.ground[nz * WX + nx] as i32).abs());
                    }
                }
                let bin = match worst {
                    0..=3 => worst as usize,
                    4..=5 => 4,
                    6..=8 => 5,
                    _ => 6,
                };
                r.slope[bin] += 1;
            }
            for (orient, (nx, nz)) in [(0, (wx + 1, wz)), (1, (wx, wz + 1))] {
                let (mut seam_diff_biome, mut seam_diff_top, mut is_seam) = (false, false, false);
                if nx < WX && nz < WZ {
                    let b = nz * WX + nx;
                    let cb = m.class_at(nx, nz);
                    let step =
                        (cols.ground[a] as i32 - cols.ground[b] as i32).unsigned_abs() as usize;
                    let (old_a, old_b) = (ca == Class::Old, cb == Class::Old);
                    let top_diff = cols.top[a] != cols.top[b];
                    let biome_diff = cols.biome[a] != cols.biome[b];
                    let cross_chunk = (wx >> 4 != nx >> 4) || (wz >> 4 != nz >> 4);
                    if old_a != old_b {
                        is_seam = true;
                        r.seam.add(step);
                        r.seam_pairs += 1;
                        r.seam_biome_diff += biome_diff as u64;
                        r.seam_top_diff += top_diff as u64;
                        seam_diff_biome = biome_diff;
                        seam_diff_top = top_diff;
                        // water
                        let (wa, wb) = (cols.water[a], cols.water[b]);
                        if wa >= 0 && wb >= 0 {
                            r.water_pairs_seam += 1;
                            let d = (wa - wb).unsigned_abs() as u32;
                            r.water_jumps_seam += (d > 0) as u64;
                            r.water_jump_max = r.water_jump_max.max(d);
                        }
                        let h = leak(&cols, a, b);
                        r.leaks_seam += (h > 0) as u64;
                        r.leak_h_seam = r.leak_h_seam.max(h);
                        // caves
                        if cross_chunk {
                            let lim = cols.ground[a].min(cols.ground[b]) as usize;
                            let (d, o) = caves(m, (wx, wz), (nx, nz), lim);
                            r.cave_dead_seam += d;
                            r.cave_open_seam += o;
                        }
                    } else if old_a && old_b {
                        r.in_old.add(step);
                        r.in_pairs += 1;
                        r.in_top_diff += top_diff as u64;
                        r.leaks_in += (leak(&cols, a, b) > 0) as u64;
                        if cross_chunk {
                            let lim = cols.ground[a].min(cols.ground[b]) as usize;
                            let (d, o) = caves(m, (wx, wz), (nx, nz), lim);
                            r.cave_dead_in += d;
                            r.cave_open_in += o;
                        }
                    } else if ca == Class::Far && cb == Class::Far {
                        r.in_new.add(step);
                        r.in_pairs += 1;
                        r.in_top_diff += top_diff as u64;
                        r.leaks_in += (leak(&cols, a, b) > 0) as u64;
                        if cross_chunk {
                            let lim = cols.ground[a].min(cols.ground[b]) as usize;
                            let (d, o) = caves(m, (wx, wz), (nx, nz), lim);
                            r.cave_dead_in += d;
                            r.cave_open_in += o;
                        }
                    }
                    if ca == Class::Band && cb == Class::Band {
                        r.band.add(step);
                        let h = leak(&cols, a, b);
                        r.leaks_band += (h > 0) as u64;
                        r.leak_h_band = r.leak_h_band.max(h);
                        let (wa, wb) = (cols.water[a], cols.water[b]);
                        if wa >= 0 && wb >= 0 {
                            r.band_water_pairs += 1;
                            r.band_water_steps += (wa != wb) as u64;
                        }
                    }
                }
                // straight lines of seam pairs that all change
                let (cb_, ct_) = if orient == 0 {
                    (&mut cur_x_biome[wx], &mut cur_x_top[wx])
                } else {
                    (&mut cur_z_biome, &mut cur_z_top)
                };
                if is_seam && seam_diff_biome {
                    *cb_ += 1;
                    r.straight_biome = r.straight_biome.max(*cb_);
                } else {
                    *cb_ = 0;
                }
                if is_seam && seam_diff_top {
                    *ct_ += 1;
                    r.straight_top = r.straight_top.max(*ct_);
                } else {
                    *ct_ = 0;
                }
            }
        }
    }
    floating(m, &cols, &mut r);
    r
}

/// Water on one side, a lower dry column on the other: the water would run over the edge.
fn leak(c: &Columns, a: usize, b: usize) -> u32 {
    let one = |w: usize, d: usize| {
        if c.water[w] >= 0 && c.water[d] < 0 && c.ground[d] < c.water[w] {
            (c.water[w] - c.ground[d]) as u32
        } else {
            0
        }
    };
    one(a, b).max(one(b, a))
}

/// (dead ends, open) count of the void cells below both surfaces across one pair of columns.
fn caves(m: &Mosaic, a: (usize, usize), b: (usize, usize), limit: usize) -> (u64, u64) {
    let (mut dead, mut open) = (0, 0);
    for y in 1..limit.saturating_sub(2) {
        let (ba, bb) = (m.at(a.0, y, a.1), m.at(b.0, y, b.1));
        if void_final(ba) && void_final(bb) {
            open += 1;
        } else if (void_final(ba) && solid_final(bb)) || (void_final(bb) && solid_final(ba)) {
            dead += 1;
        }
    }
    (dead, open)
}

/// Floating solid components (not connected to bedrock) and one-block gaps, on the block arrays before the carvers.
fn floating(m: &Mosaic, cols: &Columns, r: &mut Metrics) {
    let n = WX * WZ * HEIGHT;
    let vi = |wx: usize, wz: usize, y: usize| (wz * WX + wx) * HEIGHT + y;
    let mut solid = vec![false; n];
    for wz in 0..WZ {
        for wx in 0..WX {
            let cell = m.cell(wx, wz);
            let base = (wx & 15) << 11 | (wz & 15) << 7;
            for y in 0..HEIGHT {
                solid[vi(wx, wz, y)] = is_solid_t(cell.terrain[base | y]);
            }
        }
    }
    let mut seen = vec![false; n];
    let mut stack: Vec<usize> = Vec::new();
    let flood = |start: usize, seen: &mut Vec<bool>, stack: &mut Vec<usize>| -> u64 {
        let mut size = 0;
        seen[start] = true;
        stack.push(start);
        while let Some(v) = stack.pop() {
            size += 1;
            let (y, col) = (v % HEIGHT, v / HEIGHT);
            let (wx, wz) = (col % WX, col / WX);
            let mut push = |nv: usize, seen: &mut Vec<bool>| {
                if solid[nv] && !seen[nv] {
                    seen[nv] = true;
                    stack.push(nv);
                }
            };
            if y > 0 {
                push(v - 1, seen);
            }
            if y + 1 < HEIGHT {
                push(v + 1, seen);
            }
            if wx > 0 {
                push(v - HEIGHT, seen);
            }
            if wx + 1 < WX {
                push(v + HEIGHT, seen);
            }
            if wz > 0 {
                push(v - HEIGHT * WX, seen);
            }
            if wz + 1 < WZ {
                push(v + HEIGHT * WX, seen);
            }
        }
        size
    };
    // everything attached to the bedrock layer is ground
    for wz in 0..WZ {
        for wx in 0..WX {
            let v = vi(wx, wz, 0);
            if solid[v] && !seen[v] {
                flood(v, &mut seen, &mut stack);
            }
        }
    }
    for v in 0..n {
        if solid[v] && !seen[v] {
            let size = flood(v, &mut seen, &mut stack);
            let col = v / HEIGHT;
            let c = m.class_at(col % WX, col / WX) as usize;
            r.floating[c] += 1;
            r.floating_voxels[c] += size;
        }
    }
    // an air cell with solid above and below and air beside it: a 1-block overhang
    for wz in 0..WZ {
        for wx in 0..WX {
            let top = (cols.ground[wz * WX + wx] as usize + 2).min(HEIGHT - 2);
            let cls = m.class_at(wx, wz) as usize;
            for y in 1..top {
                let v = vi(wx, wz, y);
                if solid[v] || m.cell(wx, wz).terrain[(wx & 15) << 11 | (wz & 15) << 7 | y] != 0 {
                    continue;
                }
                if !(solid[v - 1] && solid[v + 1]) {
                    continue;
                }
                let side = |nx: usize, nz: usize| {
                    nx < WX
                        && nz < WZ
                        && m.cell(nx, nz).terrain[(nx & 15) << 11 | (nz & 15) << 7 | y] == 0
                };
                if side(wx.wrapping_sub(1), wz)
                    || side(wx + 1, wz)
                    || side(wx, wz.wrapping_sub(1))
                    || side(wx, wz + 1)
                {
                    r.gap1[cls] += 1;
                }
            }
        }
    }
}

impl Metrics {
    pub fn band_chunks(&self) -> u64 {
        self.chunks[1]
    }

    /// Fraction (0..1) of band columns with a neighbour step of at least `n` blocks (bins 4-5 count as 4, 6-8 as 6, 9+ as 9).
    pub fn slope_at_least(&self, n: usize) -> f64 {
        let total: u64 = self.slope.iter().sum();
        if total == 0 {
            return 0.0;
        }
        let first = match n {
            0..=3 => n,
            4..=5 => 4,
            6..=8 => 5,
            _ => 6,
        };
        self.slope[first..].iter().sum::<u64>() as f64 / total as f64
    }

    pub fn seam_p95(&self) -> usize {
        self.seam.pct(0.95)
    }

    /// How much worse the seam's p95 step is than the worse of the two sides' own p95.
    pub fn p95_excess(&self) -> i32 {
        self.seam_p95() as i32 - self.in_old.pct(0.95).max(self.in_new.pct(0.95)) as i32
    }

    pub fn seam_top_frac(&self) -> f64 {
        frac(self.seam_top_diff, self.seam_pairs)
    }

    pub fn in_top_frac(&self) -> f64 {
        frac(self.in_top_diff, self.in_pairs)
    }

    pub fn dead_frac_seam(&self) -> f64 {
        frac(
            self.cave_dead_seam,
            self.cave_dead_seam + self.cave_open_seam,
        )
    }

    pub fn dead_frac_in(&self) -> f64 {
        frac(self.cave_dead_in, self.cave_dead_in + self.cave_open_in)
    }

    /// Floating components + 1-block gaps per 100 chunks, of the band class and of the two plain classes pooled.
    pub fn defects_band(&self) -> f64 {
        100.0 * frac(self.floating[1] + self.gap1[1], self.chunks[1])
    }

    pub fn defects_base(&self) -> f64 {
        100.0
            * frac(
                self.floating[0] + self.floating[2] + self.gap1[0] + self.gap1[2],
                self.chunks[0] + self.chunks[2],
            )
    }
}

fn frac(a: u64, b: u64) -> f64 {
    if b == 0 {
        0.0
    } else {
        a as f64 / b as f64
    }
}

// --- running a case ----------------------------------------------------------------------------------------------------------

pub struct CaseResult {
    pub name: String,
    pub seed: i64,
    pub config: String,
    pub shape: Shape,
    pub plain: Metrics,
    pub blend: Metrics,
    pub zone_chunks: usize,
    pub plain_cpu: f64,
    pub blend_cpu: f64,
    pub score: f64,
}

impl CaseResult {
    pub fn cost_ratio(&self) -> f64 {
        if self.plain_cpu > 0.0 {
            self.blend_cpu / self.plain_cpu
        } else {
            1.0
        }
    }
}

/// The 0..100 score of a case (100 = no seam): penalties for the step excess, the worst step, straight biome lines, water jumps,
/// leaks, extra defects and cave dead ends. The weights are mine (decision file); only comparisons between runs matter.
pub fn score(m: &Metrics) -> f64 {
    let mut s = 100.0;
    s -= (m.p95_excess().max(0) as f64 * 4.0).min(30.0);
    s -= (m.seam.max() as f64 - 12.0).clamp(0.0, 20.0);
    s -= ((m.straight_biome.max(m.straight_top) as f64 - 32.0) / 8.0).clamp(0.0, 15.0);
    s -= (m.water_jump_max as f64 * 2.0).min(15.0);
    s -= ((m.leak_h_seam.max(m.leak_h_band) as f64 - 2.0).max(0.0) * 2.0).min(10.0);
    s -= ((m.seam_top_frac() - m.in_top_frac() - 0.1).max(0.0) * 10.0).min(5.0);
    s -= ((m.defects_band() - m.defects_base()).max(0.0) / 10.0).min(10.0);
    s -= ((m.dead_frac_seam() - m.dead_frac_in()).max(0.0) * 50.0).min(10.0);
    s.max(0.0)
}

pub struct Options {
    pub seeds: Vec<i64>,
    pub configs: Vec<String>,
    pub shapes: Vec<Shape>,
    pub out: Option<PathBuf>,
    pub serial: bool,
}

impl Options {
    pub fn full() -> Self {
        Self {
            seeds: SEEDS.to_vec(),
            configs: all_configs().into_iter().map(|c| c.id).collect(),
            shapes: SHAPES.to_vec(),
            out: None,
            serial: false,
        }
    }
}

/// Run the matrix. Seeds run on their own threads unless `serial`.
pub fn run(opts: &Options) -> Vec<CaseResult> {
    let configs: Vec<ConfigCase> = all_configs()
        .into_iter()
        .filter(|c| opts.configs.contains(&c.id))
        .collect();
    static RUNS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = std::env::temp_dir().join(format!("blend_quality_{}_{n}", std::process::id()));
    let mut results = Vec::new();
    let one = |seed: i64| {
        let (configs, shapes, out, tmp) = (
            configs.clone(),
            opts.shapes.clone(),
            opts.out.clone(),
            tmp.clone(),
        );
        move || run_seed(seed, &configs, &shapes, out.as_deref(), &tmp)
    };
    if opts.serial {
        for &s in &opts.seeds {
            results.extend(one(s)());
        }
    } else {
        let handles: Vec<_> = opts
            .seeds
            .iter()
            .map(|&s| {
                std::thread::Builder::new()
                    .stack_size(256 << 20)
                    .spawn(one(s))
                    .unwrap()
            })
            .collect();
        for h in handles {
            results.extend(h.join().unwrap());
        }
    }
    let _ = std::fs::remove_dir_all(&tmp);
    results
}

fn run_seed(
    seed: i64,
    configs: &[ConfigCase],
    shapes: &[Shape],
    out: Option<&Path>,
    tmp: &Path,
) -> Vec<CaseResult> {
    let vanilla = Arc::new(GenConfig::vanilla(BaseKind::VanillaDefault));
    let mut old_gen = OverworldGenerator::with_config(seed, vanilla.clone());
    let old_all: Vec<Cell> = canvas(&mut old_gen, &|_, _| true)
        .into_iter()
        .map(Option::unwrap)
        .collect();
    // one world folder per shape: its old chunks are saved once, each config is published on top
    let mut worlds = Vec::new();
    for &shape in shapes {
        let dir = tmp.join(format!("s{seed}_{}", shape.name()));
        let setup = WorldGenSetup::create(&dir, "vanilla", WorldGeneratorType::Default).unwrap();
        let mut w = World::new(true);
        w.storage = Some(RegionStorage::new(&dir));
        w.seed_unpinned(seed);
        for cz in 0..CH {
            for cx in 0..CW {
                if shape.is_old(cx, cz) {
                    let cell = &old_all[idx(cx, cz)];
                    let mut c = Chunk::from_blocks(&cell.blocks, cx, cz, true);
                    c.biomes = cell.biomes.to_vec();
                    c.populate_height_map(true);
                    c.gen_stamp = Some(setup.stamp.clone());
                    w.insert_chunk(c);
                }
            }
        }
        w.save_all_chunks().unwrap();
        worlds.push((shape, setup));
    }
    let mut results = Vec::new();
    for cc in configs {
        let mut plain_gen = OverworldGenerator::with_config(seed, Arc::new(cc.cfg.gen.clone()));
        let plain_all = canvas(&mut plain_gen, &|_, _| true);
        for (shape, setup) in worlds.iter_mut() {
            let shape = *shape;
            setup.publish(&cc.cfg).unwrap();
            let mut blend_gen = OverworldGenerator::with_config(seed, setup.config.clone());
            blend_gen.set_blend(setup.blend.clone().map(|ctx| BlendLink {
                ctx,
                unstamped: vanilla.clone(),
            }));
            let blend_all = canvas(&mut blend_gen, &|x, z| !shape.is_old(x, z));
            let name = format!("s{seed}_{}_{}", cc.id, shape.name());
            let (mut plain_cells, mut blend_cells, mut class_plain, mut class_blend) =
                (Vec::new(), Vec::new(), Vec::new(), Vec::new());
            let (mut zone, mut zone_list) = (0, Vec::new());
            for cz in 0..CH {
                for cx in 0..CW {
                    let i = idx(cx, cz);
                    if shape.is_old(cx, cz) {
                        plain_cells.push(&old_all[i]);
                        blend_cells.push(&old_all[i]);
                        class_plain.push(Class::Old);
                        class_blend.push(Class::Old);
                    } else {
                        let (p, b) = (
                            plain_all[i].as_ref().unwrap(),
                            blend_all[i].as_ref().unwrap(),
                        );
                        plain_cells.push(p);
                        blend_cells.push(b);
                        let c = if b.blended { Class::Band } else { Class::Far };
                        class_plain.push(c);
                        class_blend.push(c);
                        if b.blended {
                            zone += 1;
                            zone_list.push((cx, cz));
                        }
                    }
                }
            }
            // cost: a second (warm: noise tables and old generators built) pass over the zone chunks, blended vs plain, in thread CPU
            // time (`thread_cpu`, not wall time). Each cell is generated COST_REPS times per side, the two sides interleaved (plain,
            // blend, plain, ...), and keeps its cheapest run: the minimum of a few is the cost without interference.
            let (mut plain_cpu, mut blend_cpu) = (0.0, 0.0);
            for &(cx, cz) in &zone_list {
                let (mut p_best, mut b_best) = (f64::MAX, f64::MAX);
                for _ in 0..COST_REPS {
                    p_best = p_best.min(gen_cell(&mut plain_gen, cx, cz).cpu);
                    b_best = b_best.min(gen_cell(&mut blend_gen, cx, cz).cpu);
                }
                plain_cpu += p_best;
                blend_cpu += b_best;
            }
            let pm = Mosaic {
                cells: plain_cells,
                class: class_plain,
            };
            let bm = Mosaic {
                cells: blend_cells,
                class: class_blend,
            };
            let (plain, blend) = (measure(&pm), measure(&bm));
            if let Some(dir) = out {
                std::fs::create_dir_all(dir).unwrap();
                let (w, h, px) = render_iso(&bm);
                std::fs::write(dir.join(format!("{name}.png")), png(w, h, &px)).unwrap();
                let (w, h, px) = render_top(&pm, &bm);
                std::fs::write(dir.join(format!("{name}_top.png")), png(w, h, &px)).unwrap();
            }
            let sc = score(&blend);
            results.push(CaseResult {
                name,
                seed,
                config: cc.id.clone(),
                shape,
                plain,
                blend,
                zone_chunks: zone,
                plain_cpu,
                blend_cpu,
                score: sc,
            });
        }
    }
    results
}

// --- thresholds --------------------------------------------------------------------------------------------------------------

/// What the worst case of a run must stay within (chosen from the numbers of 2026-10-27, see `docs/decisions/pending/wg-c4.md`).
pub struct Thresholds {
    pub seam_p95: usize,
    /// The blended seam's tallest step may not exceed this, nor the same seam without blending plus 2 (blending never makes it worse).
    pub seam_max: usize,
    pub p95_excess: i32,
    pub straight_biome: u32,
    /// Share of seam column pairs whose top block differs (WG-C2b; inside one side it is ~1.5 %, a ragged frontier of one config ~6 %).
    pub seam_top: f64,
    /// Longest straight line of seam pairs that all change the top block (blocks).
    pub straight_top: u32,
    pub water_jump_max: u32,
    /// Tallest water wall left (a column of water above a dry neighbour), at the seam or in the band.
    pub leak_wall: u32,
    pub cost_ratio: f64,
    pub min_score: f64,
    /// Cave dead-end share at the seam minus inside; 1.0 = not asserted. WG-C3 (carver blending) should bring the `wild-caves` cases
    /// down; set this (about 0.2) when it lands.
    pub dead_excess: f64,
}

/// Today's worst over the 84-case matrix (2026-10-27): seam p95 2, seam max 39, p95 excess 1, straight biome line 9, water jump 0, wall 3,
/// cost 1.72x, lowest score 67 (wild-caves, dead-end share 91 % vs 29 % inside). The limits leave room for noise, not for a regression.
/// WG-C2b (surface blend): top block differs on at most 5.8 % of seam pairs (was up to 100 %; the vanilla control's ragged frontier has
/// 5.8 % too), longest straight top-block line 32 (was 149; control 32), lowest score 75.
pub const THRESHOLDS: Thresholds = Thresholds {
    seam_p95: 3,
    seam_max: 45,
    p95_excess: 2,
    straight_biome: 16,
    seam_top: 0.08,
    straight_top: 40,
    water_jump_max: 2,
    leak_wall: 4,
    cost_ratio: 2.0,
    min_score: 55.0,
    dead_excess: 1.0,
};

/// Every threshold a case breaks, as text.
pub fn violations(r: &CaseResult, t: &Thresholds) -> Vec<String> {
    let m = &r.blend;
    let mut v = Vec::new();
    let mut chk = |ok: bool, what: String| {
        if !ok {
            v.push(format!("{}: {what}", r.name));
        }
    };
    chk(
        m.seam_p95() <= t.seam_p95,
        format!("seam p95 step {} > {}", m.seam_p95(), t.seam_p95),
    );
    chk(
        m.seam.max() <= t.seam_max,
        format!("seam max step {} > {}", m.seam.max(), t.seam_max),
    );
    chk(
        m.p95_excess() <= t.p95_excess,
        format!("seam p95 excess {} > {}", m.p95_excess(), t.p95_excess),
    );
    chk(
        m.straight_biome <= t.straight_biome,
        format!(
            "straight biome line {} > {}",
            m.straight_biome, t.straight_biome
        ),
    );
    chk(
        m.seam_top_frac() <= t.seam_top,
        format!("seam top block differs on {:.1}% > {:.1}%", m.seam_top_frac() * 100.0, t.seam_top * 100.0),
    );
    chk(
        m.straight_top <= t.straight_top,
        format!("straight top-block line {} > {}", m.straight_top, t.straight_top),
    );
    chk(
        m.water_jump_max <= t.water_jump_max,
        format!("water jump {} > {}", m.water_jump_max, t.water_jump_max),
    );
    let wall = m.leak_h_seam.max(m.leak_h_band);
    chk(wall <= t.leak_wall, format!("water wall {wall} > {}", t.leak_wall));
    chk(
        m.seam.max() <= r.plain.seam.max() + 2,
        format!("seam max step {} worse than without blending {}", m.seam.max(), r.plain.seam.max()),
    );
    chk(
        m.dead_frac_seam() - m.dead_frac_in() <= t.dead_excess,
        format!("cave dead-end excess {:.2} > {}", m.dead_frac_seam() - m.dead_frac_in(), t.dead_excess),
    );
    chk(
        r.cost_ratio() <= t.cost_ratio,
        format!("cost {:.2}x > {}", r.cost_ratio(), t.cost_ratio),
    );
    chk(
        r.score >= t.min_score,
        format!("score {:.1} < {}", r.score, t.min_score),
    );
    v
}

// --- the report --------------------------------------------------------------------------------------------------------------

fn pc(x: f64) -> String {
    format!("{:.1}%", x * 100.0)
}

pub fn case_table(r: &CaseResult) -> String {
    let (p, b) = (&r.plain, &r.blend);
    let mut s = String::new();
    let _ = writeln!(
        s,
        "### {} (score {:.1}, {} zone chunks, cost {:.2}x)\n",
        r.name,
        r.score,
        r.zone_chunks,
        r.cost_ratio()
    );
    let _ = writeln!(
        s,
        "| metric | no blending | blended | inside (old / new) |\n|---|---|---|---|"
    );
    let row = |s: &mut String, name: &str, a: String, bl: String, inside: String| {
        let _ = writeln!(s, "| {name} | {a} | {bl} | {inside} |");
    };
    let inside_h = format!(
        "p95 {} / {}, max {} / {}",
        b.in_old.pct(0.95),
        b.in_new.pct(0.95),
        b.in_old.max(),
        b.in_new.max()
    );
    row(
        &mut s,
        "seam step p95 / max",
        format!("{} / {}", p.seam_p95(), p.seam.max()),
        format!("{} / {}", b.seam_p95(), b.seam.max()),
        inside_h,
    );
    row(
        &mut s,
        "seam p95 excess over sides",
        p.p95_excess().to_string(),
        b.p95_excess().to_string(),
        "".into(),
    );
    row(
        &mut s,
        "band step p95 / max",
        "-".into(),
        format!("{} / {}", b.band.pct(0.95), b.band.max()),
        "".into(),
    );
    row(
        &mut s,
        "band columns with a neighbour step >= 4 / >= 9",
        "-".into(),
        format!("{} / {}", pc(b.slope_at_least(4)), pc(b.slope_at_least(9))),
        "".into(),
    );
    row(
        &mut s,
        "slope histogram of band columns (0,1,2,3,4-5,6-8,9+)",
        "-".into(),
        format!("{:?}", b.slope),
        "".into(),
    );
    row(
        &mut s,
        "seam: biome differs",
        pc(frac(p.seam_biome_diff, p.seam_pairs)),
        pc(frac(b.seam_biome_diff, b.seam_pairs)),
        "".into(),
    );
    row(
        &mut s,
        "seam: top block differs",
        pc(p.seam_top_frac()),
        pc(b.seam_top_frac()),
        pc(b.in_top_frac()),
    );
    row(
        &mut s,
        "longest straight biome / top-block line (blocks)",
        format!("{} / {}", p.straight_biome, p.straight_top),
        format!("{} / {}", b.straight_biome, b.straight_top),
        "".into(),
    );
    row(
        &mut s,
        "water: seam pairs with different level / max jump",
        format!(
            "{} of {} / {}",
            p.water_jumps_seam, p.water_pairs_seam, p.water_jump_max
        ),
        format!(
            "{} of {} / {}",
            b.water_jumps_seam, b.water_pairs_seam, b.water_jump_max
        ),
        "".into(),
    );
    row(
        &mut s,
        "water leaks: pairs (seam / band / inside), tallest wall",
        format!(
            "{} / {} / {} (wall max {} / {})",
            p.leaks_seam, p.leaks_band, p.leaks_in, p.leak_h_seam, p.leak_h_band
        ),
        format!(
            "{} / {} / {} (wall max {} / {})",
            b.leaks_seam, b.leaks_band, b.leaks_in, b.leak_h_seam, b.leak_h_band
        ),
        "".into(),
    );
    row(
        &mut s,
        "band water steps (pairs with different level)",
        format!("{} of {}", p.band_water_steps, p.band_water_pairs),
        format!("{} of {}", b.band_water_steps, b.band_water_pairs),
        "".into(),
    );
    row(
        &mut s,
        "floating pieces + 1-block gaps per 100 chunks (band / elsewhere)",
        format!("{:.1} / {:.1}", p.defects_band(), p.defects_base()),
        format!("{:.1} / {:.1}", b.defects_band(), b.defects_base()),
        "".into(),
    );
    row(
        &mut s,
        "cave dead-end share across chunk borders (seam / inside)",
        format!("{} / {}", pc(p.dead_frac_seam()), pc(p.dead_frac_in())),
        format!("{} / {}", pc(b.dead_frac_seam()), pc(b.dead_frac_in())),
        "".into(),
    );
    row(
        &mut s,
        "tallest ground",
        p.max_ground.to_string(),
        b.max_ground.to_string(),
        "".into(),
    );
    s
}

pub fn summary_table(results: &[CaseResult]) -> String {
    let mut order: Vec<&CaseResult> = results.iter().collect();
    order.sort_by(|a, b| {
        a.score
            .partial_cmp(&b.score)
            .unwrap()
            .then(a.name.cmp(&b.name))
    });
    let mut s = String::new();
    let _ = writeln!(s, "| case | score | seam p95 (plain) | seam max (plain) | p95 excess | straight biome | water jump | leaks | defects band/base | dead seam/in | cost |");
    let _ = writeln!(s, "|---|---|---|---|---|---|---|---|---|---|---|");
    for r in order {
        let (p, b) = (&r.plain, &r.blend);
        let _ = writeln!(
            s,
            "| {} | {:.1} | {} ({}) | {} ({}) | {} | {} | {} | {} | {:.1}/{:.1} | {}/{} | {:.2}x |",
            r.name,
            r.score,
            b.seam_p95(),
            p.seam_p95(),
            b.seam.max(),
            p.seam.max(),
            b.p95_excess(),
            b.straight_biome,
            b.water_jump_max,
            b.leaks_seam,
            b.defects_band(),
            b.defects_base(),
            pc(b.dead_frac_seam()),
            pc(b.dead_frac_in()),
            r.cost_ratio()
        );
    }
    s
}

/// The worst value of each headline metric over the run, with the case.
pub fn worst_lines(results: &[CaseResult]) -> Vec<String> {
    let worst = |name: &str, f: &dyn Fn(&CaseResult) -> f64, fmt: &dyn Fn(f64) -> String| {
        let r = results
            .iter()
            .max_by(|a, b| f(a).partial_cmp(&f(b)).unwrap())
            .unwrap();
        format!("worst {name}: {} ({})", fmt(f(r)), r.name)
    };
    vec![
        worst("score (lowest)", &|r| -r.score, &|v| format!("{:.1}", -v)),
        worst("seam p95 step", &|r| r.blend.seam_p95() as f64, &|v| {
            format!("{v}")
        }),
        worst("seam max step", &|r| r.blend.seam.max() as f64, &|v| {
            format!("{v}")
        }),
        worst("seam p95 excess", &|r| r.blend.p95_excess() as f64, &|v| {
            format!("{v}")
        }),
        worst(
            "straight biome line",
            &|r| r.blend.straight_biome as f64,
            &|v| format!("{v} blocks"),
        ),
        worst("seam top block differs", &|r| r.blend.seam_top_frac(), &|v| pc(v)),
        worst("straight top-block line", &|r| r.blend.straight_top as f64, &|v| format!("{v} blocks")),
        worst("water jump", &|r| r.blend.water_jump_max as f64, &|v| {
            format!("{v}")
        }),
        worst(
            "water leaks at the seam",
            &|r| r.blend.leaks_seam as f64,
            &|v| format!("{v}"),
        ),
        worst(
            "cave dead-end share at the seam",
            &|r| r.blend.dead_frac_seam(),
            &|v| pc(v),
        ),
        worst("cost ratio", &|r| r.cost_ratio(), &|v| format!("{v:.2}x")),
    ]
}

pub fn report(results: &[CaseResult]) -> String {
    let mut s = String::from("# Blend quality report\n\n");
    let _ = writeln!(
        s,
        "{} cases. Each cell: blended (without blending in brackets). Score 100 = no seam.\n",
        results.len()
    );
    let _ = writeln!(s, "## Worst cases\n");
    for l in worst_lines(results) {
        let _ = writeln!(s, "- {l}");
    }
    let mean = results.iter().map(|r| r.score).sum::<f64>() / results.len().max(1) as f64;
    let plain_mean =
        results.iter().map(|r| score(&r.plain)).sum::<f64>() / results.len().max(1) as f64;
    let _ = writeln!(
        s,
        "- mean score {mean:.1} (the same cases without blending: {plain_mean:.1})\n"
    );
    let _ = writeln!(s, "## Summary (worst first)\n\n{}", summary_table(results));
    let mut sorted: Vec<&CaseResult> = results.iter().collect();
    sorted.sort_by(|a, b| a.name.cmp(&b.name));
    let _ = writeln!(s, "## Cases\n");
    for r in sorted {
        let _ = writeln!(s, "{}", case_table(r));
    }
    s
}

// --- pictures ----------------------------------------------------------------------------------------------------------------

/// The part of the canvas that is drawn: chunks x 4..18, z 3..15.
pub const WIN: (i32, i32, i32, i32) = (4, 3, 14, 12);

fn top_of(m: &Mosaic, wx: usize, wz: usize) -> (usize, u8) {
    let cell = m.cell(wx, wz);
    for y in (0..HEIGHT).rev() {
        let b = cell.blocks[(wx & 15) << 11 | (wz & 15) << 7 | y];
        if b != 0 {
            return (y, b);
        }
    }
    (0, 0)
}

fn colour(block: u8) -> [u8; 3] {
    match block {
        2 => [96, 160, 56],
        3 => [134, 96, 67],
        12 => [219, 207, 142],
        13 => [136, 126, 126],
        24 => [216, 203, 155],
        8 | 9 => [50, 90, 200],
        79 => [160, 190, 250],
        78 | 80 => [250, 250, 250],
        7 => [60, 60, 60],
        _ => [125, 125, 125],
    }
}

/// An isometric height field of the window: column (x, z) at screen (4 (x - z), 2 (x + z) - 2 y), drawn far to near. Old chunks are
/// drawn a little brighter at their top so the frontier shows.
pub fn render_iso(m: &Mosaic) -> (usize, usize, Vec<u8>) {
    let (cx0, cz0, ncx, ncz) = WIN;
    let (x0, z0) = ((cx0 * 16) as usize, (cz0 * 16) as usize);
    let (wx, wz) = (ncx * 16, ncz * 16);
    let width = ((wx + wz) * 4 + 16) as usize;
    let height = ((wx + wz) * 2 + 128 * 2 + 40) as usize;
    let mut px = vec![0u8; width * height * 3];
    for p in px.chunks_mut(3) {
        p.copy_from_slice(&[170, 200, 235]);
    }
    let col = |x: i32, z: i32| -> Option<(usize, u8)> {
        if x < 0 || z < 0 || x >= wx || z >= wz {
            None
        } else {
            Some(top_of(m, x0 + x as usize, z0 + z as usize))
        }
    };
    for d in 0..(wx + wz) {
        for x in 0..wx {
            let z = d - x;
            if z < 0 || z >= wz {
                continue;
            }
            let (y, b) = col(x, z).unwrap();
            let ahead = [col(x + 1, z), col(x, z + 1)]
                .into_iter()
                .flatten()
                .map(|(h, _)| h as i32)
                .min()
                .unwrap_or(y as i32);
            let sx = (4 * (x - z) + 4 * wz) as usize;
            let sy = (2 * (x + z) - 2 * y as i32 + 128 * 2) as usize;
            let base = colour(b);
            let slope = col(x - 1, z).map_or(0, |(h, _)| y as i32 - h as i32)
                + col(x, z - 1).map_or(0, |(h, _)| y as i32 - h as i32);
            let mut k = (1.0 + 0.05 * slope as f32).clamp(0.7, 1.25);
            let (ux, uz) = (x0 + x as usize, z0 + z as usize);
            let old = m.class_at(ux, uz) == Class::Old;
            if old {
                k *= 1.12;
            }
            let frontier = old
                && [
                    (ux + 1, uz),
                    (ux.wrapping_sub(1), uz),
                    (ux, uz + 1),
                    (ux, uz.wrapping_sub(1)),
                ]
                .into_iter()
                .any(|(nx, nz)| nx < WX && nz < WZ && m.class_at(nx, nz) != Class::Old);
            let mut top_c = [
                (base[0] as f32 * k).min(255.0) as u8,
                (base[1] as f32 * k).min(255.0) as u8,
                (base[2] as f32 * k).min(255.0) as u8,
            ];
            if frontier {
                top_c = [230, 30, 30];
            }
            let side_c = [base[0] * 3 / 5, base[1] * 3 / 5, base[2] * 3 / 5];
            let cliff = ((y as i32 - ahead).max(0) * 2) as usize;
            for dy in 0..(3 + cliff) {
                for dx in 0..4 {
                    let (xx, yy) = (sx + dx, sy + dy);
                    if xx < width && yy < height {
                        let c = if dy < 3 { top_c } else { side_c };
                        px[(yy * width + xx) * 3..][..3].copy_from_slice(&c);
                    }
                }
            }
        }
    }
    (width, height, px)
}

fn biome_colour(id: u8) -> [u8; 3] {
    match id {
        0 | 24 => [30, 60, 160],
        1 => [141, 179, 96],
        2 => [250, 148, 24],
        3 | 20 => [96, 96, 96],
        4 | 18 => [5, 102, 33],
        5 | 19 => [11, 102, 89],
        6 => [7, 249, 178],
        7 => [0, 0, 255],
        10 | 11 => [160, 160, 255],
        12 | 13 => [255, 255, 255],
        14 | 15 => [255, 0, 255],
        16 => [250, 222, 85],
        17 => [210, 95, 18],
        21 | 22 => [83, 123, 9],
        _ => {
            let h = hash2(id as i32, 77);
            [(h & 255) as u8, (h >> 8 & 255) as u8, (h >> 16 & 255) as u8]
        }
    }
}

/// Three top-down panels of the window, 3 px per block: ground height (no blending), ground height (blended), biomes (blended).
/// The frontier (old / new chunk border) is a red line; height is grey, water blue by depth.
pub fn render_top(plain: &Mosaic, blend: &Mosaic) -> (usize, usize, Vec<u8>) {
    let (cx0, cz0, ncx, ncz) = WIN;
    let (x0, z0) = ((cx0 * 16) as usize, (cz0 * 16) as usize);
    let (bw, bh) = ((ncx * 16) as usize, (ncz * 16) as usize);
    const S: usize = 3;
    let gap = 8;
    let (width, height) = (3 * bw * S + 2 * gap, bh * S);
    let mut px = vec![255u8; width * height * 3];
    for (panel, (m, kind)) in [(plain, 0), (blend, 0), (blend, 1)].into_iter().enumerate() {
        let ox = panel * (bw * S + gap);
        for z in 0..bh {
            for x in 0..bw {
                let (wx, wz) = (x0 + x, z0 + z);
                let (y, b) = top_of(m, wx, wz);
                let c = if kind == 1 {
                    let cell = m.cell(wx, wz);
                    let bc = biome_colour(cell.biomes[(wx & 15) | (wz & 15) << 4]);
                    let shade = 0.75 + 0.25 * (y as f32 / 100.0).min(1.0);
                    [
                        (bc[0] as f32 * shade) as u8,
                        (bc[1] as f32 * shade) as u8,
                        (bc[2] as f32 * shade) as u8,
                    ]
                } else if is_liquid(b) {
                    let depth = (y as i32 - top_of_ground(m, wx, wz) as i32).clamp(1, 30) as f32;
                    [30, (70.0 - depth) as u8, (200.0 - depth * 3.0) as u8]
                } else {
                    // hill shade from the west / north neighbours
                    let west = if wx > 0 {
                        top_of(m, wx - 1, wz).0 as i32
                    } else {
                        y as i32
                    };
                    let north = if wz > 0 {
                        top_of(m, wx, wz - 1).0 as i32
                    } else {
                        y as i32
                    };
                    let g = (y as f32 * 1.6
                        + 25.0
                        + ((y as i32 - west) + (y as i32 - north)) as f32 * 6.0)
                        .clamp(0.0, 255.0) as u8;
                    [g, g, g]
                };
                // the frontier
                let edge = {
                    let here = m.class_at(wx, wz) == Class::Old;
                    let other = |nx: usize, nz: usize| {
                        nx < WX && nz < WZ && (m.class_at(nx, nz) == Class::Old) != here
                    };
                    other(wx + 1, wz)
                        || other(wx, wz + 1)
                        || (wx > 0 && other(wx - 1, wz))
                        || (wz > 0 && other(wx, wz - 1))
                };
                let c = if edge { [230, 30, 30] } else { c };
                for dy in 0..S {
                    for dx in 0..S {
                        let i = ((z * S + dy) * width + ox + x * S + dx) * 3;
                        px[i..i + 3].copy_from_slice(&c);
                    }
                }
            }
        }
    }
    (width, height, px)
}

fn top_of_ground(m: &Mosaic, wx: usize, wz: usize) -> usize {
    let cell = m.cell(wx, wz);
    (0..HEIGHT)
        .rev()
        .find(|&y| {
            !matches!(
                cell.blocks[(wx & 15) << 11 | (wz & 15) << 7 | y],
                0 | 8 | 9 | 79
            )
        })
        .unwrap_or(0)
}

// --- a PNG writer (the crate has no png dependency) --------------------------------------------------------------------------

pub fn png(w: usize, h: usize, rgb: &[u8]) -> Vec<u8> {
    use std::io::Write;
    fn crc(data: &[u8]) -> u32 {
        let mut c = 0xFFFF_FFFFu32;
        for &b in data {
            c ^= b as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 {
                    0xEDB8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
            }
        }
        !c
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend_from_slice(&crc(&body).to_be_bytes());
    }
    let mut raw = Vec::with_capacity((w * 3 + 1) * h);
    for row in rgb.chunks(w * 3) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(&raw).unwrap();
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z.finish().unwrap());
    chunk(&mut out, b"IEND", &[]);
    out
}
