//! SOD-0 (docs/research/SODIUM_PLAN.md): the mesher's benchmark, and the fixed worlds the Sodium-technique slices are proved on.
//!
//! The client is a binary crate, so the bench is a test that does nothing unless `MC_MESH_BENCH=1` is set (an `examples/` file
//! could not reach `render_world`). Run it on the VM:
//! `python -I tools/scripts/remote.py test --vm aws -- --profile release --env MC_MESH_BENCH=1 -k mesh_bench`.
//!
//! Worlds (fixed seeds, generated and lit by the server's own start-up code): `explore` (seed 3's spawn area), `forest`, `jungle`,
//! `ocean` (the first seed 1.. whose `findBiome` finds the biome near the origin; a 17 x 17 column window around the find),
//! `superflat` (default superflat), and `cave` (the underground sections, y < 80, of `explore`: caves, ravines, mineshafts).
//! Per world it prints `compile_all` (every section of the map, median of 7) and the ns of each section (compiled one by one,
//! median of 7 per section) by kind: sections that draw nothing, solid-only sections and sections with a translucent layer.
//! `MC_MESH_BENCH_MODES` compares ways of reading the world (see [`modes_from_env`]), rounds interleaved.

use crate::atlas::Atlas;
use crate::render_world::{self, Colormaps};
use mc_core::biome_layer::WorldGeneratorType;
use mc_core::chunk::Chunk;
use mc_core::pos_hash::ChunkMap;
use mc_core::world::{ChunkSource, World};
use mc_jvm::JavaRandom;
use std::time::Instant;

/// A fixed world of the bench: the chunk map and the sections that are timed one by one.
pub struct BenchWorld {
    pub name: &'static str,
    pub chunks: ChunkMap<Chunk>,
    pub keys: Vec<(i32, i32, i32)>,
}

pub fn resources() -> Option<(Atlas, Colormaps)> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    // (a worktree under .claude/worktrees reads the main tree's jar)
    let jar = [root.join("vendor-private/1.6.4/client.jar"), root.join("../../../vendor-private/1.6.4/client.jar")].into_iter().find(|j| j.exists())?;
    let mut res = crate::resources::Resources::open(&jar).ok()?;
    let atlas = Atlas::stitch(&mut res, 16384);
    let colors = Colormaps::load(&mut res);
    Some((atlas, colors))
}

/// The columns within `r` of (cx, cz) that the map holds, sections `0..=max_sy` of each: the sections that are timed.
fn keys_around(chunks: &ChunkMap<Chunk>, cx: i32, cz: i32, r: i32, max_sy: i32) -> Vec<(i32, i32, i32)> {
    let mut cols: Vec<(i32, i32)> = chunks.keys().copied().filter(|&(x, z)| (x - cx).abs() <= r && (z - cz).abs() <= r).collect();
    cols.sort();
    cols.iter().flat_map(|&(x, z)| (0..=max_sy).map(move |sy| (x, sy, z))).collect()
}

/// A world of the first seed that has `biome` near the origin, its window of (2 r + 1)^2 columns loaded round the find.
pub fn biome_world(name: &'static str, biome: i32, r: i32) -> BenchWorld {
    for seed in 1..200i64 {
        let mut world = World::new(true);
        world.source = Some(Box::new(ChunkSource::new(seed, WorldGeneratorType::Default, true)));
        let found = world.source.as_mut().unwrap().generator.biome_source.find_biome(0, 0, 512, &[biome], &JavaRandom::new(seed));
        let Some((bx, bz)) = found else { continue };
        let (cx, cz) = (bx >> 4, bz >> 4);
        for dx in -r..=r {
            for dz in -r..=r {
                world.load_chunk(cx + dx, cz + dz);
            }
        }
        let chunks = world.chunk_map().clone();
        let keys = keys_around(&chunks, cx, cz, r - 1, 15);
        eprintln!("[mesh_bench] {name}: seed {seed}, biome {biome} at block ({bx}, {bz}), {} columns", chunks.len());
        return BenchWorld { name, chunks, keys };
    }
    panic!("no seed with biome {biome} near the origin");
}

/// What a synthetic world is full of.
#[derive(Clone, Copy)]
pub enum Soup {
    /// Grass, leaves of every kind, tall grass, vines, lily pads and water over columns whose biomes change every few blocks (biome borders everywhere).
    Tint,
    /// Water and lava of every metadata (sources, flowing, falling) among rock and sand, with long falls: every corner-height case.
    Fluid,
}

/// A synthetic world: the default superflat's columns round `(cx, cz)` (7 x 7 of them, sections 0..=2) filled with random blocks of the `kind`.
pub fn soup_world(name: &'static str, flat: &ChunkMap<Chunk>, (cx, cz): (i32, i32), kind: Soup) -> BenchWorld {
    use mc_core::chunk::Section;
    let mut chunks = flat.clone();
    let mut rng = Rng(0xD1B5_4A32_D192_ED03 ^ (name.len() as u64) << 32);
    let r = 3;
    for dx in -r..=r {
        for dz in -r..=r {
            let Some(c) = chunks.get_mut(&(cx + dx, cz + dz)) else { continue };
            for sy in 0..3usize {
                if c.sections[sy].is_none() {
                    c.sections[sy] = Some(Box::new(Section::new(sy as i32 * 16, true)));
                }
            }
            // a falling run is a column of the same liquid, the metadata of a fall (8) or a source (0)
            let mut falls = Vec::new();
            for _ in 0..10 {
                falls.push((rng.below(16), rng.below(16), 4 + rng.below(30), 3 + rng.below(18), [8, 10][rng.below(2)], [0, 8][rng.below(2)]));
            }
            for x in 0..16usize {
                for z in 0..16usize {
                    // the biome patches: 3 x 3 blocks, a new biome from a small set each
                    let patch = ((cx + dx) * 16 + x as i32).div_euclid(3).wrapping_mul(31).wrapping_add(((cz + dz) * 16 + z as i32).div_euclid(3).wrapping_mul(17));
                    if let Soup::Tint = kind {
                        c.biomes[z * 16 + x] = [1, 4, 6, 7, 21, 2, 0, 5, 12, 3][(patch.rem_euclid(10)) as usize] as u8;
                    }
                    for y in 1..48usize {
                        let (sy, ly) = (y / 16, (y % 16) as i32);
                        let (id, meta) = match kind {
                            Soup::Tint => match rng.below(14) {
                                0 | 1 => (2, 0),
                                2 | 3 => (18, rng.below(16) as i32),
                                4 => (31, rng.below(3) as i32),
                                5 => (106, rng.below(16) as i32),
                                6 | 7 => (8 + rng.below(2) as i32, rng.below(16) as i32),
                                8 => (111, 0),
                                9 => (1, 0),
                                _ => (0, 0),
                            },
                            Soup::Fluid => match rng.below(20) {
                                0..=3 => (8 + rng.below(2) as i32, [0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 15][rng.below(12)]),
                                4..=7 => (10 + rng.below(2) as i32, [0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 15][rng.below(12)]),
                                8..=11 => ([1, 3, 13][rng.below(3)], 0),
                                12 => (12, 0),
                                _ => (0, 0),
                            },
                        };
                        let s = c.sections[sy].as_mut().unwrap();
                        s.set_block(x as i32, ly, z as i32, id);
                        s.set_metadata(x as i32, ly, z as i32, meta);
                    }
                    if let Soup::Fluid = kind {
                        for &(fx, fz, y0, len, id, meta) in &falls {
                            if (fx, fz) == (x, z) {
                                for y in y0..(y0 + len).min(48) {
                                    let s = c.sections[y / 16].as_mut().unwrap();
                                    s.set_block(x as i32, (y % 16) as i32, z as i32, id);
                                    s.set_metadata(x as i32, (y % 16) as i32, z as i32, meta);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    let keys = keys_around(&chunks, cx, cz, r - 1, 2);
    eprintln!("[mesh_bench] {name}: synthetic, {} columns", chunks.len());
    BenchWorld { name, chunks, keys }
}

/// Every bench world (see the module docs), in the order they are reported. `r` is the window radius of the biome worlds in columns (8 for the bench)
/// and `timed` the radius of the timed columns of `explore` / `superflat`.
pub fn bench_worlds(r: i32, timed: i32) -> Vec<BenchWorld> {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let explore = started.world.chunk_map().clone();
    let (sx, sz) = (started.spawn.0 >> 4, started.spawn.2 >> 4);
    let keys = keys_around(&explore, sx, sz, timed, 15);
    let cave_keys = keys_around(&explore, sx, sz, timed, 4);
    let flat = mc_core::server::start_flat(42, "", true);
    let (fx, fz) = (flat.spawn.0 >> 4, flat.spawn.2 >> 4);
    let flat_chunks = flat.world.chunk_map().clone();
    let flat_keys = keys_around(&flat_chunks, fx, fz, timed, 15);
    vec![
        BenchWorld { name: "explore", chunks: explore.clone(), keys },
        biome_world("forest", 4, r),
        biome_world("jungle", 21, r),
        biome_world("ocean", 0, r),
        biome_world("swamp", 6, r),
        biome_world("river", 7, r),
        soup_world("tint_soup", &flat_chunks, (fx, fz), Soup::Tint),
        soup_world("fluid_soup", &flat_chunks, (fx, fz), Soup::Fluid),
        BenchWorld { name: "cave", chunks: explore, keys: cave_keys },
        BenchWorld { name: "superflat", chunks: flat_chunks, keys: flat_keys },
    ]
}

fn median(v: &mut [u64]) -> u64 {
    v.sort_unstable();
    v[v.len() / 2]
}

/// The vertex bytes of a section's layers (28 bytes a vertex, 7 words).
fn vertex_bytes(c: &render_world::CompiledChunk) -> usize {
    c.layers.iter().flatten().map(|l| l.data.len() * 4).sum()
}

/// A way of reading the world: the level slice's mode and margin (`level_slice.rs`).
#[derive(Clone, Copy)]
pub struct ReadMode {
    pub mode: u8,
    pub margin: i32,
    /// SOD-2: the light / AO input cache of the block renderer.
    pub cache: bool,
    /// SOD-3: the biome tint cache.
    pub tint: bool,
    /// SOD-4: the fluid corner height / fluid light cache.
    pub fluid: bool,
    /// MESH-BITMASK: the section mask that skips buried plain cubes.
    pub mask: bool,
}

impl ReadMode {
    pub fn apply(self) {
        crate::level_slice::set_mode(self.mode);
        crate::level_slice::set_margin(self.margin);
        crate::block_renderer::set_light_cache(self.cache);
        crate::block_renderer::set_tint_cache(self.tint);
        crate::block_renderer::set_fluid_cache(self.fluid);
        crate::block_renderer::set_buried_mask(self.mask);
    }

    fn label(self) -> String {
        let c = format!("{}{}{}{}", if self.cache { "+lc" } else { "" }, if self.tint { "+tc" } else { "" }, if self.fluid { "+fc" } else { "" }, if self.mask { "+bm" } else { "" });
        if self.mode == 0 { format!("direct{c}") } else { format!("slice{}m{}{c}", self.mode, self.margin) }
    }
}

/// `MC_MESH_BENCH_MODES=2:1:1:1:0,2:1:1:1:1`: the modes compared, `mode[:margin[:light cache[:tint cache[:fluid cache[:buried mask]]]]]` each (the mask defaults to on) (default `2:1:1:1:0,2:1:1:1:1`: the level slice
/// with SOD-2's light cache and SOD-3's biome tint cache, without and with SOD-4's fluid cache).
fn modes_from_env() -> Vec<ReadMode> {
    let spec = std::env::var("MC_MESH_BENCH_MODES").unwrap_or_else(|_| "2:1:1:1:0,2:1:1:1:1".to_string());
    spec.split(',')
        .map(|m| {
            let mut it = m.split(':');
            let mode = it.next().unwrap().parse().unwrap();
            let margin = it.next().map_or(1, |x| x.parse().unwrap());
            let cache = it.next().is_some_and(|x| x == "1");
            let tint = it.next().is_some_and(|x| x == "1");
            let fluid = it.next().is_some_and(|x| x == "1");
            ReadMode { mode, margin, cache, tint, fluid, mask: it.next().is_none_or(|x| x == "1") }
        })
        .collect()
}

/// What one pass over the world's timed sections gives.
struct Pass {
    /// ns per section, in `keys` order.
    ns: Vec<u64>,
    /// 0: draws nothing, 1: layer 0 only, 2: has a translucent layer.
    kind: Vec<u8>,
    bytes: usize,
}

fn pass(w: &BenchWorld, atlas: &Atlas, colors: &Colormaps) -> Pass {
    let (mut ns, mut kind, mut bytes) = (Vec::with_capacity(w.keys.len()), Vec::with_capacity(w.keys.len()), 0);
    for &k in &w.keys {
        let t = Instant::now();
        let c = render_world::compile_chunk(&w.chunks, atlas, colors, true, 2, true, k);
        ns.push(t.elapsed().as_nanos() as u64);
        kind.push(match &c {
            None => 0,
            Some(c) if c.layers[1].is_some() => 2,
            Some(_) => 1,
        });
        bytes += c.as_ref().map_or(0, vertex_bytes);
    }
    Pass { ns, kind, bytes }
}

const ROUNDS: usize = 7;

/// The read modes are process-wide switches: the tests that flip them run one at a time.
pub(crate) static MODES: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// What a mode accumulates over the rounds.
struct Acc {
    per_key: Vec<Vec<u64>>,
    totals: Vec<u64>,
    all_us: Vec<u64>,
    kind: Vec<u8>,
    bytes: usize,
    compiled: usize,
}

/// The numbers of one world for each mode, rounds interleaved (the order of the modes alternates every round): `compile_all` (us, median) and the
/// per-section statistics (ns, medians over the rounds).
fn measure(w: &BenchWorld, atlas: &Atlas, colors: &Colormaps, modes: &[ReadMode]) {
    let present = w.keys.iter().filter(|&&(x, sy, z)| w.chunks.get(&(x, z)).is_some_and(|c| c.sections[sy as usize].is_some())).count();
    let mut accs: Vec<Acc> = modes
        .iter()
        .map(|_| Acc { per_key: vec![Vec::new(); w.keys.len()], totals: Vec::new(), all_us: Vec::new(), kind: Vec::new(), bytes: 0, compiled: 0 })
        .collect();
    // round 0 is the warm-up (page-in, allocator and pool), not counted
    for round in 0..=ROUNDS {
        let order: Vec<usize> = if round % 2 == 0 { (0..modes.len()).collect() } else { (0..modes.len()).rev().collect() };
        for &mi in &order {
            modes[mi].apply();
            let p = pass(w, atlas, colors);
            let t = Instant::now();
            let v = render_world::compile_all(&w.chunks, atlas, colors, true, 2, true);
            let all_us = t.elapsed().as_micros() as u64;
            if round == 0 {
                continue;
            }
            let a = &mut accs[mi];
            for (v, &n) in a.per_key.iter_mut().zip(&p.ns) {
                v.push(n);
            }
            a.totals.push(p.ns.iter().sum());
            a.all_us.push(all_us);
            a.kind = p.kind;
            a.bytes = p.bytes;
            a.compiled = v.len();
        }
    }
    ReadMode { mode: 2, margin: 1, cache: true, tint: true, fluid: true, mask: true }.apply();
    let mut base: Option<(u64, u64)> = None;
    for (mode, a) in modes.iter().zip(&mut accs) {
        let med: Vec<u64> = a.per_key.iter_mut().map(|v| median(v)).collect();
        let total_med = median(&mut a.totals);
        let all_us = median(&mut a.all_us);
        let stat = |sel: &dyn Fn(u8) -> bool| -> (usize, u64, u64, u64) {
            let mut v: Vec<u64> = med.iter().zip(&a.kind).filter(|&(_, &k)| sel(k)).map(|(&n, _)| n).collect();
            if v.is_empty() {
                return (0, 0, 0, 0);
            }
            let n = v.len();
            let mean = v.iter().sum::<u64>() / n as u64;
            v.sort_unstable();
            (n, mean, v[n / 2], v[(n * 9 / 10).min(n - 1)])
        };
        let (n_all, mean_all, p50_all, p90_all) = stat(&|_| true);
        let (n_e, mean_e, ..) = stat(&|k| k == 0);
        let (n_s, mean_s, p50_s, _) = stat(&|k| k == 1);
        let (n_f, mean_f, p50_f, _) = stat(&|k| k == 2);
        eprintln!(
            "MESHBENCH {:<9} {:<9} cols {:>4} sections {:>5} (present {:>5}) | compile_all {:>8} us ({} drawn) | per section ns: sum {:>10} mean {:>7} p50 {:>7} p90 {:>7} | none {:>5} x {:>6} | solid {:>5} x {:>6} (p50 {:>6}) | fluid {:>4} x {:>6} (p50 {:>6}) | vertex bytes {}",
            w.name,
            mode.label(),
            w.chunks.len(),
            n_all,
            present,
            all_us,
            a.compiled,
            total_med,
            mean_all,
            p50_all,
            p90_all,
            n_e,
            mean_e,
            n_s,
            mean_s,
            p50_s,
            n_f,
            mean_f,
            p50_f,
            a.bytes
        );
        match base {
            None => base = Some((all_us, total_med)),
            Some((b_all, b_sum)) => eprintln!(
                "MESHBENCH {:<9} {:<9} vs {}: compile_all {:+.1} %, per-section sum {:+.1} %",
                w.name,
                mode.label(),
                modes[0].label(),
                (all_us as f64 / b_all as f64 - 1.0) * 100.0,
                (total_med as f64 / b_sum as f64 - 1.0) * 100.0
            ),
        }
    }
}

/// `MC_MESH_BENCH=1`: prints the numbers of every bench world (see the module docs).
#[test]
fn mesh_bench() {
    let _g = MODES.lock().unwrap_or_else(|e| e.into_inner());
    if std::env::var("MC_MESH_BENCH").is_err() {
        return;
    }
    let Some((atlas, colors)) = resources() else {
        eprintln!("no client jar: skipped");
        return;
    };
    let modes = modes_from_env();
    for w in bench_worlds(8, 8) {
        measure(&w, &atlas, &colors, &modes);
    }
    // (the runner shows the output of a failing test only: `MC_MESH_BENCH_SHOW=1` fails it on purpose so the figures come back)
    assert!(std::env::var("MC_MESH_BENCH_SHOW").is_err(), "bench figures above");
}

fn same_layer(x: &Option<render_gl::TessBuffer>, y: &Option<render_gl::TessBuffer>) -> bool {
    match (x, y) {
        (None, None) => true,
        (Some(x), Some(y)) => {
            x.data == y.data
                && x.vertex_count == y.vertex_count
                && x.mode == y.mode
                && (x.textured, x.colored, x.has_brightness, x.has_normals) == (y.textured, y.colored, y.has_brightness, y.has_normals)
        }
        _ => false,
    }
}

/// Whether two compiles gave the same section: the same layers with the same vertex words and flags.
pub fn same_mesh(a: &Option<render_world::CompiledChunk>, b: &Option<render_world::CompiledChunk>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.key == b.key && same_layer(&a.layers[0], &b.layers[0]) && same_layer(&a.layers[1], &b.layers[1]),
        _ => false,
    }
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// Random edits of a world, the kinds that move what the mesher reads: blocks (the ids of the special renderers, ids above 255 and ids no block has),
/// metadata, block and sky light, a section that is gone, a height map entry and a biome.
fn edit(chunks: &mut ChunkMap<Chunk>, keys: &[(i32, i32, i32)], rng: &mut Rng, edits: usize) {
    const IDS: [i32; 40] = [
        0, 1, 2, 3, 8, 9, 10, 11, 12, 17, 18, 20, 26, 31, 37, 44, 50, 53, 54, 55, 60, 64, 65, 67, 78, 85, 95, 96, 101, 106, 107, 108, 109, 126, 128, 134, 156, 160, 300, 1000,
    ];
    for _ in 0..edits {
        let (cx, sy, cz) = keys[rng.below(keys.len())];
        let Some(c) = chunks.get_mut(&(cx, cz)) else { continue };
        let (x, y, z) = (rng.below(16) as i32, rng.below(16) as i32, rng.below(16) as i32);
        match rng.below(10) {
            0..=3 => {
                if let Some(s) = c.sections[sy as usize].as_mut() {
                    s.set_block(x, y, z, IDS[rng.below(IDS.len())]);
                }
            }
            4 | 5 => {
                if let Some(s) = c.sections[sy as usize].as_mut() {
                    s.set_metadata(x, y, z, rng.below(16) as i32);
                }
            }
            6 => {
                if let Some(s) = c.sections[sy as usize].as_mut() {
                    s.set_block_light(x, y, z, rng.below(16) as i32);
                }
            }
            7 => {
                if let Some(s) = c.sections[sy as usize].as_mut() {
                    if s.sky_light.is_some() {
                        s.set_sky_light(x, y, z, rng.below(16) as i32);
                    }
                }
            }
            8 => {
                if rng.below(3) == 0 {
                    c.sections[sy as usize] = None;
                } else {
                    c.height_map[z as usize * 16 + x as usize] = (sy * 16 + y) + rng.below(5) as i32 - 2;
                }
            }
            _ => c.biomes[(z * 16 + x) as usize] = rng.below(23) as u8,
        }
    }
}

/// The part of the world `mesh_ahead::MeshInput` copies for section `key`: the 9 columns with the sections `sy - 1 ..= sy + 1`, height maps and
/// biomes. (`MeshInput` itself is in the performance layer's build only.)
fn copy_for(live: &ChunkMap<Chunk>, key: (i32, i32, i32)) -> (ChunkMap<Chunk>, crate::block_renderer::ViewBound) {
    let (cx, sy, cz) = key;
    let (lo, hi) = ((sy - 1).max(0), (sy + 1).min(15));
    let mut chunks = ChunkMap::default();
    for dz in -1..=1 {
        for dx in -1..=1 {
            let (x, z) = (cx + dx, cz + dz);
            if let Some(c) = live.get(&(x, z)) {
                let mut t = Chunk::empty(x, z);
                for s in lo..=hi {
                    t.sections[s as usize] = c.sections[s as usize].clone();
                }
                t.height_map = c.height_map.clone();
                t.biomes = c.biomes.clone();
                chunks.insert((x, z), t);
            }
        }
    }
    (chunks, crate::block_renderer::ViewBound { lo, hi, escaped: std::cell::Cell::new(false) })
}

/// SOD-1's gate: every section of every bench world, and of each world after random edits, is meshed byte for byte as without the slice, in every mode
/// and margin, from the world and from a `MeshInput`-style copy (whose escaped-read flag must also be the same).
#[test]
fn level_slice_meshes_are_identical() {
    let _g = MODES.lock().unwrap_or_else(|e| e.into_inner());
    let Some((atlas, colors)) = resources() else {
        eprintln!("no client jar: skipped");
        return;
    };
    let release = !cfg!(debug_assertions);
    let worlds = if release { bench_worlds(5, 5) } else { bench_worlds(3, 2) };
    // (the sections compared per world after the edits)
    let samples = if release { 1700 } else { 120 };
    let variants = [ReadMode { mode: 2, margin: 1, cache: false, tint: false, fluid: false, mask: true }, ReadMode { mode: 1, margin: 1, cache: false, tint: false, fluid: false, mask: true }, ReadMode { mode: 2, margin: 0, cache: false, tint: false, fluid: false, mask: true }, ReadMode { mode: 2, margin: 2, cache: false, tint: false, fluid: false, mask: true }, ReadMode { mode: 2, margin: 16, cache: false, tint: false, fluid: false, mask: true }];
    let (mut compared, mut drawn, mut escapes) = (0usize, 0usize, 0usize);
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for w in &worlds {
        let mut edited = w.chunks.clone();
        edit(&mut edited, &w.keys, &mut rng, w.keys.len() / 8 + 200);
        for (label, chunks, picks) in [("plain", &w.chunks, w.keys.len().min(samples / 2)), ("edited", &edited, samples)] {
            for _ in 0..picks {
                let key = w.keys[rng.below(w.keys.len())];
                let (fancy, ao) = [(true, 2), (false, 0), (true, 1)][rng.below(3)];
                let has_sky = w.name != "cave" || rng.below(2) == 0;
                ReadMode { mode: 0, margin: 2, cache: false, tint: false, fluid: false, mask: true }.apply();
                let direct = render_world::compile_chunk(chunks, &atlas, &colors, fancy, ao, has_sky, key);
                let (copy, bound) = copy_for(chunks, key);
                let direct_copy = render_world::compile_chunk_in(&copy, &atlas, &colors, fancy, ao, has_sky, key, Some(&bound), None);
                let direct_escaped = bound.escaped.get();
                for v in variants {
                    v.apply();
                    let sliced = render_world::compile_chunk(chunks, &atlas, &colors, fancy, ao, has_sky, key);
                    assert!(same_mesh(&direct, &sliced), "{} {label}: section {key:?} (fancy {fancy}, ao {ao}, sky {has_sky}) differs with the slice (mode {}, margin {})", w.name, v.mode, v.margin);
                    let (copy, bound) = copy_for(chunks, key);
                    let sliced_copy = render_world::compile_chunk_in(&copy, &atlas, &colors, fancy, ao, has_sky, key, Some(&bound), None);
                    assert_eq!(direct_escaped, bound.escaped.get(), "{} {label}: section {key:?} reads outside its copy differently with the slice", w.name);
                    if !direct_escaped {
                        assert!(same_mesh(&direct_copy, &sliced_copy), "{} {label}: section {key:?} differs from its copy with the slice (mode {}, margin {})", w.name, v.mode, v.margin);
                    }
                }
                compared += 1;
                drawn += direct.is_some() as usize;
                escapes += direct_escaped as usize;
            }
        }
    }
    ReadMode { mode: 2, margin: 1, cache: true, tint: true, fluid: true, mask: true }.apply();
    eprintln!("level slice: {compared} sections identical in {} modes ({drawn} drawn, {escapes} reads outside their copy)", variants.len());
    assert!(compared > if release { 8000 } else { 300 } && drawn * 4 > compared);
}

/// MESH-BITMASK's gate: every section of every bench world, plain and after random edits (blocks, leaves, glass, water, missing sections), meshed with
/// the section mask and without it (same slice, caches and options), fast / fancy graphics, AO off / minimum / maximum, from the world and from a
/// `MeshInput`-style copy, is byte for byte the same mesh; and the mask really skips cells.
#[test]
fn buried_mask_meshes_are_identical() {
    let _g = MODES.lock().unwrap_or_else(|e| e.into_inner());
    let Some((atlas, colors)) = resources() else {
        eprintln!("no client jar: skipped");
        return;
    };
    let release = !cfg!(debug_assertions);
    let worlds = if release { bench_worlds(5, 5) } else { bench_worlds(3, 2) };
    let samples = if release { 1700 } else { 120 };
    let on = ReadMode { mode: 2, margin: 1, cache: true, tint: true, fluid: true, mask: true };
    let off = ReadMode { mask: false, ..on };
    let (mut compared, mut drawn) = (0usize, 0usize);
    let mut rng = Rng(0xA076_1D64_78BD_642F);
    let skipped0 = crate::block_renderer::BURIED_SKIPPED.load(std::sync::atomic::Ordering::Relaxed);
    for w in &worlds {
        let mut edited = w.chunks.clone();
        edit(&mut edited, &w.keys, &mut rng, w.keys.len() / 8 + 200);
        for (label, chunks, picks) in [("plain", &w.chunks, w.keys.len().min(samples / 2)), ("edited", &edited, samples)] {
            for _ in 0..picks {
                let key = w.keys[rng.below(w.keys.len())];
                let (fancy, ao) = [(true, 2), (false, 0), (true, 1), (false, 2)][rng.below(4)];
                let has_sky = w.name != "cave" || rng.below(2) == 0;
                off.apply();
                let a = render_world::compile_chunk(chunks, &atlas, &colors, fancy, ao, has_sky, key);
                let (copy, bound) = copy_for(chunks, key);
                let a_copy = render_world::compile_chunk_in(&copy, &atlas, &colors, fancy, ao, has_sky, key, Some(&bound), None);
                let a_escaped = bound.escaped.get();
                on.apply();
                let b = render_world::compile_chunk(chunks, &atlas, &colors, fancy, ao, has_sky, key);
                assert!(same_mesh(&a, &b), "{} {label}: section {key:?} (fancy {fancy}, ao {ao}, sky {has_sky}) differs with the mask", w.name);
                let (copy, bound) = copy_for(chunks, key);
                let b_copy = render_world::compile_chunk_in(&copy, &atlas, &colors, fancy, ao, has_sky, key, Some(&bound), None);
                assert_eq!(a_escaped, bound.escaped.get(), "{} {label}: section {key:?} reads outside its copy differently with the mask", w.name);
                assert!(same_mesh(&a_copy, &b_copy), "{} {label}: section {key:?} differs from its copy with the mask", w.name);
                compared += 1;
                drawn += a.is_some() as usize;
            }
        }
    }
    on.apply();
    let skipped = crate::block_renderer::BURIED_SKIPPED.load(std::sync::atomic::Ordering::Relaxed) - skipped0;
    eprintln!("buried mask: {compared} sections identical ({drawn} drawn), {skipped} cells skipped");
    assert!(compared > if release { 8000 } else { 300 } && drawn * 4 > compared);
    assert!(skipped > compared * 100, "the mask skipped only {skipped} cells");
}

/// SOD-2's gate: the light / AO input cache changes no byte. Every bench world, plain and after random edits, meshed without the cache (reads direct) and with
/// it (over direct reads and over the level slice's modes), with AO off / minimum / maximum, fast and fancy graphics, the slab shading fix on and off, and
/// from the world and from a `MeshInput`-style copy with the client relight's overlay on and off.
#[test]
fn light_cache_meshes_are_identical() {
    let _g = MODES.lock().unwrap_or_else(|e| e.into_inner());
    let Some((atlas, colors)) = resources() else {
        eprintln!("no client jar: skipped");
        return;
    };
    let release = !cfg!(debug_assertions);
    let worlds = if release { bench_worlds(5, 5) } else { bench_worlds(3, 2) };
    let samples = if release { 1700 } else { 120 };
    let variants = [ReadMode { mode: 0, margin: 1, cache: true, tint: false, fluid: false, mask: true }, ReadMode { mode: 2, margin: 1, cache: true, tint: false, fluid: false, mask: true }, ReadMode { mode: 1, margin: 1, cache: true, tint: false, fluid: false, mask: true }];
    let (mut compared, mut drawn, mut with_fix, mut with_overlay) = (0usize, 0usize, 0usize, 0usize);
    let mut rng = Rng(0xC2B2_AE3D_27D4_EB4F);
    for w in &worlds {
        let mut edited = w.chunks.clone();
        edit(&mut edited, &w.keys, &mut rng, w.keys.len() / 8 + 200);
        for (label, chunks, picks) in [("plain", &w.chunks, w.keys.len().min(samples / 2)), ("edited", &edited, samples)] {
            // the client relight's light of the same blocks
            let mut overlay = crate::client_light::LightMap::new(true);
            for &(x, z) in chunks.keys() {
                overlay.chunk_loaded(chunks, x, z);
            }
            for _ in 0..picks {
                let key = w.keys[rng.below(w.keys.len())];
                let (fancy, ao) = [(true, 2), (false, 0), (true, 1), (false, 2)][rng.below(4)];
                let has_sky = w.name != "cave" || rng.below(2) == 0;
                let fix = rng.below(2) == 0;
                let relight = rng.below(2) == 0;
                crate::block_renderer::SLAB_FIX_TEST.with(|c| c.set(Some(fix)));
                ReadMode { mode: 0, margin: 2, cache: false, tint: false, fluid: false, mask: true }.apply();
                let (copy, bound) = copy_for(chunks, key);
                let win = overlay.window(key.0, key.2, (key.1 - 1).max(0), (key.1 + 1).min(15));
                let ov = if relight { Some(&win) } else { None };
                let direct = render_world::compile_chunk(chunks, &atlas, &colors, fancy, ao, has_sky, key);
                let direct_copy = render_world::compile_chunk_in(&copy, &atlas, &colors, fancy, ao, has_sky, key, Some(&bound), ov);
                let direct_escaped = bound.escaped.get();
                for v in variants {
                    v.apply();
                    let cached = render_world::compile_chunk(chunks, &atlas, &colors, fancy, ao, has_sky, key);
                    assert!(same_mesh(&direct, &cached), "{} {label}: section {key:?} (fancy {fancy}, ao {ao}, sky {has_sky}, slab fix {fix}) differs with the light cache ({})", w.name, v.label());
                    let (copy, bound) = copy_for(chunks, key);
                    let cached_copy = render_world::compile_chunk_in(&copy, &atlas, &colors, fancy, ao, has_sky, key, Some(&bound), ov);
                    assert_eq!(direct_escaped, bound.escaped.get(), "{} {label}: section {key:?} reads outside its copy differently with the light cache", w.name);
                    assert!(
                        same_mesh(&direct_copy, &cached_copy),
                        "{} {label}: section {key:?} (fancy {fancy}, ao {ao}, sky {has_sky}, slab fix {fix}, relight {relight}) differs from its copy with the light cache ({})",
                        w.name,
                        v.label()
                    );
                }
                compared += 1;
                drawn += direct.is_some() as usize;
                with_fix += fix as usize;
                with_overlay += relight as usize;
            }
        }
    }
    crate::block_renderer::SLAB_FIX_TEST.with(|c| c.set(None));
    ReadMode { mode: 2, margin: 1, cache: true, tint: true, fluid: true, mask: true }.apply();
    eprintln!("light cache: {compared} sections identical in {} modes ({drawn} drawn, {with_fix} with the slab fix, {with_overlay} with the relight overlay)", variants.len());
    assert!(compared > if release { 8000 } else { 300 } && drawn * 4 > compared);
}

/// SOD-3's gate: the biome tint cache changes no byte. Every bench world (the swamp, the river and the synthetic worlds with a new biome every few blocks
/// included), plain and after random edits (biome edits among them), meshed without the cache and with it (over direct reads and over the level slice's
/// modes), fast and fancy graphics, from the world and from a `MeshInput`-style copy (the escaped-read flag equal too).
#[test]
fn tint_cache_meshes_are_identical() {
    let _g = MODES.lock().unwrap_or_else(|e| e.into_inner());
    let Some((atlas, colors)) = resources() else {
        eprintln!("no client jar: skipped");
        return;
    };
    let release = !cfg!(debug_assertions);
    let worlds = if release { bench_worlds(5, 5) } else { bench_worlds(3, 2) };
    let samples = if release { 1700 } else { 120 };
    let variants = [ReadMode { mode: 0, margin: 1, cache: false, tint: true, fluid: false, mask: true }, ReadMode { mode: 2, margin: 1, cache: true, tint: true, fluid: false, mask: true }, ReadMode { mode: 1, margin: 1, cache: false, tint: true, fluid: false, mask: true }];
    let (mut compared, mut drawn, mut tinted) = (0usize, 0usize, 0usize);
    let mut rng = Rng(0x1656_67B1_9E37_79F9);
    for w in &worlds {
        let mut edited = w.chunks.clone();
        edit(&mut edited, &w.keys, &mut rng, w.keys.len() / 8 + 200);
        for (label, chunks, picks) in [("plain", &w.chunks, w.keys.len().min(samples / 2)), ("edited", &edited, samples)] {
            for _ in 0..picks {
                let key = w.keys[rng.below(w.keys.len())];
                let (fancy, ao) = [(true, 2), (false, 0), (true, 1), (false, 2)][rng.below(4)];
                let has_sky = w.name != "cave" || rng.below(2) == 0;
                ReadMode { mode: 0, margin: 2, cache: false, tint: false, fluid: false, mask: true }.apply();
                let (copy, bound) = copy_for(chunks, key);
                let direct = render_world::compile_chunk(chunks, &atlas, &colors, fancy, ao, has_sky, key);
                let direct_copy = render_world::compile_chunk_in(&copy, &atlas, &colors, fancy, ao, has_sky, key, Some(&bound), None);
                let direct_escaped = bound.escaped.get();
                for v in variants {
                    v.apply();
                    let cached = render_world::compile_chunk(chunks, &atlas, &colors, fancy, ao, has_sky, key);
                    assert!(same_mesh(&direct, &cached), "{} {label}: section {key:?} (fancy {fancy}, ao {ao}, sky {has_sky}) differs with the tint cache ({})", w.name, v.label());
                    let (copy, bound) = copy_for(chunks, key);
                    let cached_copy = render_world::compile_chunk_in(&copy, &atlas, &colors, fancy, ao, has_sky, key, Some(&bound), None);
                    assert_eq!(direct_escaped, bound.escaped.get(), "{} {label}: section {key:?} reads outside its copy differently with the tint cache", w.name);
                    assert!(same_mesh(&direct_copy, &cached_copy), "{} {label}: section {key:?} differs from its copy with the tint cache ({})", w.name, v.label());
                }
                compared += 1;
                drawn += direct.is_some() as usize;
                tinted += direct.as_ref().is_some_and(|c| c.layers.iter().flatten().any(|l| l.colored)) as usize;
            }
        }
    }
    ReadMode { mode: 2, margin: 1, cache: true, tint: true, fluid: true, mask: true }.apply();
    eprintln!("tint cache: {compared} sections identical in {} modes ({drawn} drawn, {tinted} coloured)", variants.len());
    assert!(compared > if release { 8000 } else { 300 } && drawn * 4 > compared);
}

/// SOD-4's gate: the fluid cache changes no byte. Every bench world (the ocean, the river and the synthetic `fluid_soup` of sources, flowing and falling water and
/// lava among rock, plus lava lakes of the caves), plain and after random edits, meshed without the cache and with it (over direct reads and over the level
/// slice's modes), fast and fancy graphics, AO off / minimum / maximum, from the world and from a `MeshInput`-style copy with the client relight's overlay on and
/// off (the escaped-read flag equal too).
#[test]
fn fluid_cache_meshes_are_identical() {
    let _g = MODES.lock().unwrap_or_else(|e| e.into_inner());
    let Some((atlas, colors)) = resources() else {
        eprintln!("no client jar: skipped");
        return;
    };
    let release = !cfg!(debug_assertions);
    let worlds = if release { bench_worlds(5, 5) } else { bench_worlds(3, 2) };
    let samples = if release { 1700 } else { 120 };
    let variants = [
        ReadMode { mode: 0, margin: 1, cache: false, tint: false, fluid: true, mask: true },
        ReadMode { mode: 2, margin: 1, cache: true, tint: true, fluid: true, mask: true },
        ReadMode { mode: 1, margin: 1, cache: false, tint: false, fluid: true, mask: true },
    ];
    let (mut compared, mut drawn, mut translucent, mut with_overlay) = (0usize, 0usize, 0usize, 0usize);
    let mut rng = Rng(0x2545_F491_4F6C_DD1D);
    for w in &worlds {
        let mut edited = w.chunks.clone();
        edit(&mut edited, &w.keys, &mut rng, w.keys.len() / 8 + 200);
        for (label, chunks, picks) in [("plain", &w.chunks, w.keys.len().min(samples / 2)), ("edited", &edited, samples)] {
            let mut overlay = crate::client_light::LightMap::new(true);
            for &(x, z) in chunks.keys() {
                overlay.chunk_loaded(chunks, x, z);
            }
            for _ in 0..picks {
                let key = w.keys[rng.below(w.keys.len())];
                let (fancy, ao) = [(true, 2), (false, 0), (true, 1), (false, 2)][rng.below(4)];
                let has_sky = w.name != "cave" || rng.below(2) == 0;
                let relight = rng.below(2) == 0;
                ReadMode { mode: 0, margin: 2, cache: false, tint: false, fluid: false, mask: true }.apply();
                let (copy, bound) = copy_for(chunks, key);
                let win = overlay.window(key.0, key.2, (key.1 - 1).max(0), (key.1 + 1).min(15));
                let ov = if relight { Some(&win) } else { None };
                let direct = render_world::compile_chunk(chunks, &atlas, &colors, fancy, ao, has_sky, key);
                let direct_copy = render_world::compile_chunk_in(&copy, &atlas, &colors, fancy, ao, has_sky, key, Some(&bound), ov);
                let direct_escaped = bound.escaped.get();
                for v in variants {
                    v.apply();
                    let cached = render_world::compile_chunk(chunks, &atlas, &colors, fancy, ao, has_sky, key);
                    assert!(same_mesh(&direct, &cached), "{} {label}: section {key:?} (fancy {fancy}, ao {ao}, sky {has_sky}) differs with the fluid cache ({})", w.name, v.label());
                    let (copy, bound) = copy_for(chunks, key);
                    let cached_copy = render_world::compile_chunk_in(&copy, &atlas, &colors, fancy, ao, has_sky, key, Some(&bound), ov);
                    assert_eq!(direct_escaped, bound.escaped.get(), "{} {label}: section {key:?} reads outside its copy differently with the fluid cache", w.name);
                    assert!(
                        same_mesh(&direct_copy, &cached_copy),
                        "{} {label}: section {key:?} (relight {relight}) differs from its copy with the fluid cache ({})",
                        w.name,
                        v.label()
                    );
                }
                compared += 1;
                drawn += direct.is_some() as usize;
                translucent += direct.as_ref().is_some_and(|c| c.layers[1].is_some()) as usize;
                with_overlay += relight as usize;
            }
        }
    }
    ReadMode { mode: 2, margin: 1, cache: true, tint: true, fluid: true, mask: true }.apply();
    eprintln!("fluid cache: {compared} sections identical in {} modes ({drawn} drawn, {translucent} with a translucent layer, {with_overlay} with the relight overlay)", variants.len());
    assert!(compared > if release { 8000 } else { 300 } && drawn * 4 > compared && translucent * 10 > compared);
}

/// SOD-8's gate: the animated sprites a compiled section reports per layer (`CompiledChunk::anim`, `AnimGrid::scan` on the mesher's vertices) are exactly
/// those whose rectangle a quad's texel footprint touches, worked out here the long way (every quad against every animated sprite's rectangle, no grid).
/// Every bench world, plain and with water, lava, fire and portal blocks scattered through it, so that every animated block sprite occurs.
#[test]
fn animated_sprite_sets_match_a_brute_force_scan() {
    let _g = MODES.lock().unwrap_or_else(|e| e.into_inner());
    let Some((atlas, colors)) = resources() else {
        eprintln!("no client jar: skipped");
        return;
    };
    crate::anim_lazy::set_enabled(true);
    let release = !cfg!(debug_assertions);
    let worlds = if release { bench_worlds(5, 5) } else { bench_worlds(3, 2) };
    let samples = if release { 1200 } else { 100 };
    let animated: Vec<&crate::atlas::Sprite> = atlas.sprites.iter().filter(|s| s.anim.is_some()).collect();
    assert!(animated.len() >= 7, "the water, lava, fire and portal sprites are animated");
    let brute = |b: &render_gl::TessBuffer| -> u64 {
        assert!(b.mode == 7 && b.vertex_count % 4 == 0, "mode {} vertices {}", b.mode, b.vertex_count);
        let mut mask = 0u64;
        for quad in b.data[..b.vertex_count as usize * 8].as_chunks::<32>().0 {
            let (mut u0, mut u1, mut v0, mut v1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
            for v in quad.as_chunks::<8>().0 {
                // (a batch that never set a texture coordinate samples (0, 0))
                let (u, w) = if b.textured { (f64::from(f32::from_bits(v[3])), f64::from(f32::from_bits(v[4]))) } else { (0.0, 0.0) };
                (u0, u1, v0, v1) = (u0.min(u), u1.max(u), v0.min(w), v1.max(w));
            }
            let (x0, x1) = ((u0 * f64::from(atlas.width) - 0.001).floor() as i32, (u1 * f64::from(atlas.width) + 0.001).floor() as i32);
            let (y0, y1) = ((v0 * f64::from(atlas.height) - 0.001).floor() as i32, (v1 * f64::from(atlas.height) + 0.001).floor() as i32);
            for (k, s) in animated.iter().enumerate() {
                if x1 >= s.x && x0 < s.x + s.width && y1 >= s.y && y0 < s.y + s.height {
                    mask |= 1u64 << k.min(63);
                }
            }
        }
        mask
    };
    let mut rng = Rng(0xA5A5_1234_9E37_79B9);
    let (mut compared, mut layers, mut bits_seen) = (0usize, 0usize, 0u64);
    let (mut compile_ns, mut scan_ns) = (0u128, 0u128);
    for w in &worlds {
        let mut scattered = w.chunks.clone();
        // water, lava, fire and portal blocks in random cells of the timed sections
        for _ in 0..w.keys.len() * 6 {
            let (cx, sy, cz) = w.keys[rng.below(w.keys.len())];
            if let Some(Some(s)) = scattered.get_mut(&(cx, cz)).map(|c| c.sections[sy as usize].as_mut()) {
                s.set_block(rng.below(16) as i32, rng.below(16) as i32, rng.below(16) as i32, [8, 9, 10, 11, 51, 90][rng.below(6)]);
            }
        }
        for (chunks, picks) in [(&w.chunks, w.keys.len().min(samples / 2)), (&scattered, samples)] {
            for _ in 0..picks {
                let key = w.keys[rng.below(w.keys.len())];
                let (fancy, ao) = [(true, 2), (false, 0)][rng.below(2)];
                let started = Instant::now();
                let compiled = render_world::compile_chunk(chunks, &atlas, &colors, fancy, ao, true, key);
                compile_ns += started.elapsed().as_nanos();
                let Some(c) = compiled else { continue };
                // (the scan alone, for its share of the compile)
                let started = Instant::now();
                for l in c.layers.iter().flatten() {
                    std::hint::black_box(atlas.anim_grid().scan(l));
                }
                scan_ns += started.elapsed().as_nanos();
                let reported = c.anim.expect("compiled with the lazy uploads on");
                for (l, layer) in c.layers.iter().enumerate() {
                    let want = layer.as_ref().map_or(0, brute);
                    assert_eq!(reported[l], want, "{}: section {key:?} layer {l}: reported {:#b}, brute force {:#b}", w.name, reported[l], want);
                    layers += layer.is_some() as usize;
                    bits_seen |= want;
                }
                compared += 1;
            }
        }
    }
    crate::anim_lazy::set_enabled(false);
    let report = format!(
        "animated sprite sets: {compared} sections ({layers} layers) match; the sprites seen (bits) {bits_seen:#b}; the scan is {:.2} % of a compile ({} ns of {} ns per compared section)",
        scan_ns as f64 * 100.0 / compile_ns as f64,
        scan_ns / compared as u128,
        compile_ns / compared as u128
    );
    eprintln!("{report}");
    // (a passing test's output is not shown by the test runner: with `MC_MESH_BENCH=1` the figures come as the failure message)
    assert!(std::env::var("MC_MESH_BENCH").is_ok_and(|v| v == "1").then_some(()).is_none(), "{report}");
    assert!(compared > if release { 4000 } else { 200 });
    // (water, lava and fire / portal, at least, were met)
    assert!(bits_seen.count_ones() >= 4, "{bits_seen:#b}");
}

mod hash;
mod blend;
mod face_cull;

/// SOD-12's gate for the per-thread scratch: the caches' storage kept between compiles (`block_renderer::scratch`) changes no byte. Every bench world,
/// plain and after random edits, meshed with the storage allocated anew for each compile and then with it kept and reset, the sections in a random
/// order of kinds (a fluid section after a plain one, so a stale cell would show), fast and fancy graphics, AO 0 / 1 / 2, and from a `MeshInput`-style
/// copy (the escaped-read flag equal too).
#[test]
fn scratch_meshes_are_identical() {
    let _g = MODES.lock().unwrap_or_else(|e| e.into_inner());
    let Some((atlas, colors)) = resources() else {
        eprintln!("no client jar: skipped");
        return;
    };
    let release = !cfg!(debug_assertions);
    let worlds = if release { bench_worlds(5, 5) } else { bench_worlds(3, 2) };
    let samples = if release { 1500 } else { 120 };
    ReadMode { mode: 2, margin: 1, cache: true, tint: true, fluid: true, mask: true }.apply();
    let (mut compared, mut drawn) = (0usize, 0usize);
    let mut rng = Rng(0x2545_F491_4F6C_DD1D);
    for w in &worlds {
        let mut edited = w.chunks.clone();
        edit(&mut edited, &w.keys, &mut rng, w.keys.len() / 8 + 200);
        for (label, chunks, picks) in [("plain", &w.chunks, samples / 2), ("edited", &edited, samples)] {
            let jobs: Vec<((i32, i32, i32), bool, i32)> = (0..picks)
                .map(|_| {
                    let (fancy, ao) = [(true, 2), (false, 0), (true, 1), (false, 2)][rng.below(4)];
                    (w.keys[rng.below(w.keys.len())], fancy, ao)
                })
                .collect();
            let has_sky = w.name != "cave";
            crate::block_renderer::set_scratch(false);
            let fresh: Vec<_> = jobs
                .iter()
                .map(|&(key, fancy, ao)| {
                    let (copy, bound) = copy_for(chunks, key);
                    let m = render_world::compile_chunk_in(&copy, &atlas, &colors, fancy, ao, has_sky, key, Some(&bound), None);
                    (render_world::compile_chunk(chunks, &atlas, &colors, fancy, ao, has_sky, key), m, bound.escaped.get())
                })
                .collect();
            crate::block_renderer::set_scratch(true);
            // (twice: the second pass starts with arrays the first one left behind)
            for pass in 0..2 {
                for (&(key, fancy, ao), want) in jobs.iter().zip(&fresh) {
                    let got = render_world::compile_chunk(chunks, &atlas, &colors, fancy, ao, has_sky, key);
                    assert!(same_mesh(&want.0, &got), "{} {label} pass {pass}: section {key:?} (fancy {fancy}, ao {ao}) differs with the kept storage", w.name);
                    let (copy, bound) = copy_for(chunks, key);
                    let got = render_world::compile_chunk_in(&copy, &atlas, &colors, fancy, ao, has_sky, key, Some(&bound), None);
                    assert_eq!(want.2, bound.escaped.get(), "{} {label}: section {key:?} reads outside its copy differently with the kept storage", w.name);
                    assert!(same_mesh(&want.1, &got), "{} {label} pass {pass}: section {key:?} differs from its copy with the kept storage", w.name);
                    compared += 1;
                    drawn += want.0.is_some() as usize;
                }
            }
        }
    }
    eprintln!("scratch: {compared} sections identical ({drawn} drawn)");
    assert!(compared > if release { 10000 } else { 300 } && drawn * 4 > compared);
}

/// `MC_MESH_BENCH=1` (with `--nocapture`): what the kept storage saves a compile. Every section of the first bench worlds meshed one after the other,
/// with the storage allocated anew each time and kept, the rounds interleaved; the sum of the per-section times (median of the rounds).
#[test]
fn scratch_bench() {
    let _g = MODES.lock().unwrap_or_else(|e| e.into_inner());
    if std::env::var("MC_MESH_BENCH").is_err() {
        return;
    }
    let Some((atlas, colors)) = resources() else {
        eprintln!("no client jar: skipped");
        return;
    };
    ReadMode { mode: 2, margin: 1, cache: true, tint: true, fluid: true, mask: true }.apply();
    for w in bench_worlds(8, 8).into_iter().filter(|w| ["explore", "ocean", "jungle", "fluid_soup", "superflat"].contains(&w.name)) {
        let mut totals = [Vec::new(), Vec::new()];
        for round in 0..=ROUNDS + 2 {
            let order = if round % 2 == 0 { [0, 1] } else { [1, 0] };
            for on in order {
                crate::block_renderer::set_scratch(on == 1);
                let p = pass(&w, &atlas, &colors);
                if round > 0 {
                    totals[on].push(p.ns.iter().sum::<u64>());
                }
            }
        }
        crate::block_renderer::set_scratch(true);
        let (off, on) = (median(&mut totals[0]), median(&mut totals[1]));
        eprintln!("[scratch_bench] {:10} allocated anew {:9} us, kept {:9} us ({:+.2} %)", w.name, off / 1000, on / 1000, (on as f64 / off as f64 - 1.0) * 100.0);
    }
}

/// User-space instructions so far on the calling thread (`perf_event_open`; needs `kernel.perf_event_paranoid <= 2`, a PMU): the bench that does not move with the
/// machine's load (BENCH-DET).
#[cfg(target_os = "linux")]
fn instructions() -> Option<u64> {
    use std::cell::Cell;
    extern "C" {
        fn syscall(num: i64, ...) -> i64;
    }
    thread_local!(static FD: Cell<Option<i32>> = const { Cell::new(None) });
    thread_local!(static TRIED: Cell<bool> = const { Cell::new(false) });
    if !TRIED.with(|t| t.replace(true)) {
        let mut attr = [0u64; 14];
        attr[0] = 112u64 << 32;
        attr[1] = 1; // PERF_COUNT_HW_INSTRUCTIONS
        attr[5] = (1 << 5) | (1 << 6); // exclude_kernel, exclude_hv
        let fd = unsafe { syscall(298, attr.as_ptr(), 0i32, -1i32, -1i32, 8u64) as i32 };
        if fd >= 0 {
            FD.with(|f| f.set(Some(fd)));
        }
    }
    let fd = FD.with(|f| f.get())?;
    use std::io::Read;
    use std::os::fd::FromRawFd;
    let mut f = std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(fd) });
    let mut b = [0u8; 8];
    f.read_exact(&mut b).ok().map(|()| u64::from_ne_bytes(b))
}
#[cfg(not(target_os = "linux"))]
fn instructions() -> Option<u64> {
    None
}

/// `MC_MESH_INSTR=1` (with a PMU): the user-space instructions (millions) and the wall time of one pass over every timed section of each bench world, one
/// thread, the same sections in the same order, after a warm-up pass. Deterministic to a fraction of a percent: the A/B for the mesher's speed-ups.
#[test]
fn mesh_instr() {
    let _g = MODES.lock().unwrap_or_else(|e| e.into_inner());
    if std::env::var("MC_MESH_INSTR").is_err() {
        return;
    }
    let Some((atlas, colors)) = resources() else {
        eprintln!("no client jar: skipped");
        return;
    };
    ReadMode { mode: 2, margin: 1, cache: true, tint: true, fluid: true, mask: true }.apply();
    for w in bench_worlds(8, 8) {
        let _ = pass(&w, &atlas, &colors);
        let (i0, t0) = (instructions(), Instant::now());
        let p = pass(&w, &atlas, &colors);
        let (ms, i1) = (t0.elapsed().as_secs_f64() * 1e3, instructions());
        let minsn = i0.zip(i1).map_or(f64::NAN, |(a, b)| (b - a) as f64 / 1e6);
        eprintln!("MESHINSTR {:<10} sections {:>5} Minsn {:>9.2} ms {:>8.1} vertex bytes {}", w.name, w.keys.len(), minsn, ms, p.bytes);
    }
}
