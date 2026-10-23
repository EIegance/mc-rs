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

/// The columns within `r` of (cx, cz) that the map holds, every section of each: the sections that are timed.
fn keys_around(chunks: &ChunkMap<Chunk>, cx: i32, cz: i32, r: i32, max_sy: i32) -> Vec<(i32, i32, i32)> {
    let mut cols: Vec<(i32, i32)> = chunks.keys().copied().filter(|&(x, z)| (x - cx).abs() <= r && (z - cz).abs() <= r).collect();
    cols.sort();
    cols.iter().flat_map(|&(x, z)| (0..=max_sy).map(move |sy| (x, sy, z))).collect()
}

/// A world of `seed` whose window of (2 r + 1)^2 columns is loaded round a block position where `biome` is found.
fn biome_world(name: &'static str, biome: i32, r: i32) -> BenchWorld {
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

/// Every bench world (see the module docs), in the order they are reported.
pub fn bench_worlds() -> Vec<BenchWorld> {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let explore = started.world.chunk_map().clone();
    let (sx, sz) = (started.spawn.0 >> 4, started.spawn.2 >> 4);
    let keys = keys_around(&explore, sx, sz, 8, 15);
    let cave_keys = keys_around(&explore, sx, sz, 8, 4);
    let flat = mc_core::server::start_flat(42, "", true);
    let (fx, fz) = (flat.spawn.0 >> 4, flat.spawn.2 >> 4);
    let flat_chunks = flat.world.chunk_map().clone();
    let flat_keys = keys_around(&flat_chunks, fx, fz, 8, 15);
    vec![
        BenchWorld { name: "explore", chunks: explore.clone(), keys },
        biome_world("forest", 4, 8),
        biome_world("jungle", 21, 8),
        biome_world("ocean", 0, 8),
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

/// The numbers of one world: `compile_all` (ms, median) and the per-section statistics (ns, medians over the rounds).
fn measure(w: &BenchWorld, atlas: &Atlas, colors: &Colormaps) {
    let present = w.keys.iter().filter(|&&(x, sy, z)| w.chunks.get(&(x, z)).is_some_and(|c| c.sections[sy as usize].is_some())).count();
    // (one untimed pass first: page-in, allocator and pool warm-up)
    let first = pass(w, atlas, colors);
    let mut per_key: Vec<Vec<u64>> = first.ns.iter().map(|&n| vec![n]).collect();
    let mut totals = vec![first.ns.iter().sum::<u64>()];
    for _ in 1..ROUNDS {
        let p = pass(w, atlas, colors);
        for (v, &n) in per_key.iter_mut().zip(&p.ns) {
            v.push(n);
        }
        totals.push(p.ns.iter().sum::<u64>());
    }
    let med: Vec<u64> = per_key.iter_mut().map(|v| median(v)).collect();
    let total_med = median(&mut totals);
    let mut all_ms = Vec::new();
    let mut compiled = 0;
    for _ in 0..ROUNDS {
        let t = Instant::now();
        let v = render_world::compile_all(&w.chunks, atlas, colors, true, 2, true);
        all_ms.push(t.elapsed().as_micros() as u64);
        compiled = v.len();
    }
    let all_us = median(&mut all_ms);
    let stat = |sel: &dyn Fn(u8) -> bool| -> (usize, u64, u64, u64) {
        let mut v: Vec<u64> = med.iter().zip(&first.kind).filter(|&(_, &k)| sel(k)).map(|(&n, _)| n).collect();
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
        "MESHBENCH {:<9} cols {:>4} sections {:>5} (present {:>5}) | compile_all {:>8} us ({} drawn) | per section ns: sum {:>10} mean {:>7} p50 {:>7} p90 {:>7} | none {:>5} x {:>6} | solid {:>5} x {:>6} (p50 {:>6}) | fluid {:>4} x {:>6} (p50 {:>6}) | vertex bytes {}",
        w.name,
        w.chunks.len(),
        n_all,
        present,
        all_us,
        compiled,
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
        first.bytes
    );
}

/// `MC_MESH_BENCH=1`: prints the numbers of every bench world (see the module docs).
#[test]
fn mesh_bench() {
    if std::env::var("MC_MESH_BENCH").is_err() {
        return;
    }
    let Some((atlas, colors)) = resources() else {
        eprintln!("no client jar: skipped");
        return;
    };
    for w in bench_worlds() {
        measure(&w, &atlas, &colors);
    }
}
