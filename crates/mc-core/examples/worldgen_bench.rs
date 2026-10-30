//! `worldgen_bench` (world gen project, WG-A1): where the time and the bytes of world generation go.
//!
//!   cargo run --release -p mc-core --example worldgen_bench -- [--radius R] [--seeds a,b,c] [--runs N]
//!                                                               [--no-structures] [--large] [--quick]
//!                                                               [--preset ID] [--bounds MIN:MAX]
//!                                                               [--max-height N] [--height-scale S] [--shaped f1|f2|interior]
//!
//! For each seed a fresh overworld is made by loading the (2R+1)^2 chunk area around the origin, single thread, vanilla
//! settings (no perf layer: the plain path; the perf layer only moves the raw part to worker threads). Every run is made
//! twice, once with the stage timers off (the wall time) and once on (the split; `gen_timing`), and both must produce
//! byte-identical chunks (a hash is printed). Stage times are exclusive (a light update inside a tree is light) and are
//! normalised per generated chunk (raw stages) or per populated chunk (population stages), so the column sums to the
//! steady-state cost of one finished chunk. Medians over the runs, spread = (max - min) / median.
//!
//! The record part serialises the populated chunks as the save does: section kinds (empty / stone-only / mixed),
//! resident bytes, NBT bytes raw and zlib per chunk, zlib bytes per section by kind.
//!
//! `--quick` is a small smoke run (radius 2, one seed, one run) for the tests / CI.
//!
//! `--shaped graph` (WG-T2) is `f2` with the shaping converted into a node graph (the A/B of the graph's cost against the fields).
//!
//! `--shaped f1|f2` (WG-F2) generates with a 256-high config that places a custom highland biome among the vanilla ones (`f1`: its heights only;
//! `f2`: plus every shaping term, a 64-block blend radius and two surface rules): the A/B of the toolkit's cost on the same terrain height.
//!
//! `--preset ID` generates with a world gen preset (`mc-worldgen-config` presets; default vanilla), `--bounds MIN:MAX` gives the world
//! vertical bounds (WG-D2; `0:512` has a high band). Without them the run is the vanilla world it always was (the hashes are unchanged).

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::gen_timing::{self, Stage, STAGES};
use mc_core::world::{ChunkSource, World};
use std::time::Instant;

struct Args {
    radius: i32,
    seeds: Vec<i64>,
    runs: usize,
    structures: bool,
    large: bool,
    preset: Option<String>,
    bounds: Option<mc_worldgen_config::WorldBounds>,
    /// Overrides of the config's tall-terrain numbers (WG-D7).
    max_height: Option<i32>,
    height_scale: Option<f64>,
    /// WG-F2: a config with a custom highland biome (`f1` = heights only, `f2` = the whole shaping toolkit).
    shaped: Option<String>,
}

fn parse(argv: &[String]) -> Args {
    let mut a = Args { radius: 10, seeds: vec![12345, 1, 424242, -8675309], runs: 5, structures: true, large: false, preset: None, bounds: None, max_height: None, height_scale: None, shaped: None };
    let mut i = 0;
    while i < argv.len() {
        match argv[i].as_str() {
            "--radius" => {
                i += 1;
                a.radius = argv[i].parse().expect("--radius R");
            }
            "--seeds" => {
                i += 1;
                a.seeds = argv[i].split(',').map(|s| s.parse().expect("--seeds a,b,c")).collect();
            }
            "--runs" => {
                i += 1;
                a.runs = argv[i].parse().expect("--runs N");
            }
            "--no-structures" => a.structures = false,
            "--large" => a.large = true,
            "--preset" => {
                i += 1;
                a.preset = Some(argv[i].clone());
            }
            "--max-height" => {
                i += 1;
                a.max_height = Some(argv[i].parse().expect("--max-height N"));
            }
            "--height-scale" => {
                i += 1;
                a.height_scale = Some(argv[i].parse().expect("--height-scale S"));
            }
            "--shaped" => {
                i += 1;
                a.shaped = Some(argv[i].clone());
            }
            "--bounds" => {
                i += 1;
                let (lo, hi) = argv[i].split_once(':').expect("--bounds MIN:MAX");
                a.bounds = Some(mc_worldgen_config::WorldBounds::new(lo.parse().expect("MIN"), hi.parse().expect("MAX")).expect("valid bounds"));
            }
            "--quick" => {
                a.radius = 2;
                a.seeds = vec![12345];
                a.runs = 1;
            }
            other => panic!("unknown argument {other}"),
        }
        i += 1;
    }
    a
}

/// One generation of the area: wall time, per-stage totals, chunk counts, a hash of every chunk and the world.
struct Run {
    wall_ns: u64,
    totals: gen_timing::Totals,
    generated: u64,
    populated: u64,
    hash: u64,
    world: World,
}

/// The WG-F2 bench config: a 256-high world with a highland biome of weight 2.5 among the vanilla rows; `f2` gives it the whole toolkit.
fn shaped_config(cfg: &mut mc_core::gen_config::GenConfig, f2: bool, interior: bool, graph: bool) {
    use mc_core::gen_config::*;
    cfg.terrain.max_height = 256;
    let mut b = BandBiome::frozen_peaks();
    b.name = "bench_highlands".into();
    b.id = 40;
    b.title = "Bench Highlands".into();
    b.kind = BiomeKind::ExtremeHills;
    b.snowy = false;
    b.temperature = 0.4;
    b.top_block = 2;
    b.filler_block = 3;
    b.decorator.biome = 40;
    b.decorator.kind = BiomeKind::ExtremeHills;
    b.base_height = Some(0.8);
    b.height_variation = Some(0.9);
    if f2 {
        b.shaping = Some(BiomeShaping {
            ridged: Some(NoiseTerm::new(160.0, 40.0, 4)),
            billow: Some(NoiseTerm::new(90.0, 15.0, 3)),
            height_curve: Some(HeightCurve {
                input: CurveInput::Noise,
                scale: 300.0,
                octaves: 2,
                points: vec![CurvePoint { at: -1.0, offset: -10.0 }, CurvePoint { at: 0.3, offset: 5.0 }, CurvePoint { at: 1.0, offset: 60.0 }],
                smooth: false,
            }),
            terraces: Some(Terraces { step: 6.0, smoothness: 0.3 }),
            cliffs: Some(Cliffs { scale: 150.0, height: 20.0, threshold: 0.5, sharpness: 0.9 }),
            overhang: Some(0.4),
            peak_height: Some(200),
            blend_radius: Some(64),
            interior_rise: None,
        });
        let mut high = SurfaceRule::new(1, 1);
        high.min_y = Some(110);
        let mut steep = SurfaceRule::new(13, 3);
        steep.min_slope = Some(1.5);
        steep.noise = Some(RuleNoise { scale: 24.0, octaves: 2, threshold: 0.0, above: true });
        b.surface_rules = vec![high, steep];
    }
    if graph {
        // (WG-T2) `graph`: the f2 shaping converted to a node graph (the blend radius stays on the biome)
        let sh = b.shaping.take().expect("graph is f2 plus a conversion");
        b.graph = Some(Graph::from_shaping(&sh));
        b.shaping = sh.blend_radius.map(|r| BiomeShaping { blend_radius: Some(r), ..Default::default() });
    }
    if interior {
        // (WG-INTERIOR) the F1 highlands with a rise: 40 blocks, from 32 to 256 blocks inside, with crags
        let mut r = InteriorRise::new(32.0, 256.0, 40.0);
        r.summit = Some(SummitNoise { ridged: true, scale: 64.0, amplitude: 20.0, octaves: 3 });
        b.shaping = Some(BiomeShaping { interior_rise: Some(r), ..Default::default() });
    }
    cfg.band_biomes.push(b);
    cfg.layers.placements.push(BiomePlacement { biome: 40, climate: Climate::Any, weight: 2.5 });
}

fn make_world(seed: i64, a: &Args) -> World {
    let ty = if a.large { WorldGeneratorType::LargeBiomes } else { WorldGeneratorType::Default };
    let mut world = World::new(true);
    if a.preset.is_none() && a.max_height.is_none() && a.height_scale.is_none() && a.shaped.is_none() {
        world.source = Some(Box::new(ChunkSource::new(seed, ty, a.structures)));
    } else {
        let mut cfg = mc_core::worldgen_ext::initial_config(a.preset.as_deref().unwrap_or("vanilla"), ty).expect("preset").gen;
        if let Some(h) = a.max_height {
            cfg.terrain.max_height = h;
        }
        if let Some(s) = a.height_scale {
            cfg.terrain.height_scale = s;
        }
        if let Some(kind) = &a.shaped {
            shaped_config(&mut cfg, kind == "f2" || kind == "graph", kind == "interior", kind == "graph");
        }
        world.source = Some(Box::new(ChunkSource::with_config(seed, ty, a.structures, std::sync::Arc::new(cfg))));
    }
    if let Some(b) = a.bounds {
        world.set_bounds(b);
    }
    world.seed_unpinned(seed);
    world
}

fn fnv(h: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        *h ^= b as u64;
        *h = h.wrapping_mul(0x100_0000_01b3);
    }
}

/// FNV-1a over every generated chunk (in coordinate order) and its populated flag: (hash, populated chunk count). The
/// byte-identity check of the bench and the frozen-output goldens (`tests/worldgen_frozen.rs`) both use it.
pub fn chunk_hash(world: &World) -> (u64, u64) {
    let mut order = world.source.as_ref().expect("source").load_order.clone();
    order.sort();
    let mut populated = 0;
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &(cx, cz) in &order {
        let c = world.chunk(cx, cz).expect("generated chunk is loaded");
        populated += c.terrain_populated as u64;
        fnv(&mut hash, &cx.to_le_bytes());
        fnv(&mut hash, &cz.to_le_bytes());
        for s in c.sections.iter() {
            match s {
                Some(s) => {
                    fnv(&mut hash, &s.blocks);
                    fnv(&mut hash, &s.data);
                }
                None => fnv(&mut hash, &[0xff]),
            }
        }
        fnv(&mut hash, &c.biomes);
        // (a chunk with a high / deep band, WG-D2: its sections after the core ones; a vanilla chunk has none, its hash is the old one)
        if let Some(e) = c.ext.as_deref() {
            for (sy, s) in e.sections() {
                fnv(&mut hash, &sy.to_le_bytes());
                fnv(&mut hash, &s.blocks);
                fnv(&mut hash, &s.data);
            }
        }
    }
    (hash, populated)
}

fn run(seed: i64, a: &Args, timers: bool) -> Run {
    let mut world = make_world(seed, a);
    gen_timing::set_enabled(timers);
    gen_timing::take();
    let t = Instant::now();
    for cx in -a.radius..=a.radius {
        for cz in -a.radius..=a.radius {
            world.load_chunk(cx, cz);
        }
    }
    let wall_ns = t.elapsed().as_nanos() as u64;
    gen_timing::set_enabled(false);
    let totals = gen_timing::take();
    let generated = world.source.as_ref().expect("source").load_order.len() as u64;
    let (hash, populated) = chunk_hash(&world);
    Run { wall_ns, totals, generated, populated, hash, world }
}

/// What one timer scope costs: (nanoseconds charged to the scope itself, nanoseconds left in its parent) per
/// enter + leave pair, measured with an empty scope in a loop under a parent.
fn calibrate() -> (f64, f64) {
    const N: u64 = 400_000;
    gen_timing::set_enabled(true);
    gen_timing::take();
    {
        let _parent = gen_timing::scope(Stage::Populate);
        for _ in 0..N {
            let _c = gen_timing::scope(Stage::Light);
        }
    }
    gen_timing::set_enabled(false);
    let t = gen_timing::take();
    let idx = |s: Stage| STAGES.iter().position(|&x| x == s).unwrap();
    (t.nanos[idx(Stage::Light)] as f64 / N as f64, t.nanos[idx(Stage::Populate)] as f64 / N as f64)
}

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let n = v.len();
    if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    }
}

/// (median, spread as a fraction of the median)
fn med_spread(v: &[f64]) -> (f64, f64) {
    let mut s = v.to_vec();
    let m = median(&mut s);
    let (lo, hi) = (s[0], s[s.len() - 1]);
    (m, if m > 0.0 { (hi - lo) / m } else { 0.0 })
}

fn per_generated(s: Stage) -> bool {
    matches!(s, Stage::Biomes | Stage::Terrain | Stage::Surface | Stage::Caves | Stage::Ravines | Stage::HeightMap)
}

/// Section kinds of the record part.
#[derive(Default)]
struct Kinds {
    chunks: u64,
    /// per kind (0 empty, 1 stone-only, 2 mixed): sections, summed zlib payload bytes, min, max
    sections: [u64; 3],
    zlib: [u64; 3],
    zmin: [u64; 3],
    /// mixed sections with at least 95 % stone (the deep-band candidates of the plan)
    mostly_stone: u64,
    zmax: [u64; 3],
    resident: u64,
    raw_nbt: u64,
    zlib_nbt: u64,
    saved_sections: u64,
}

fn classify(blocks: &[u8], add: bool) -> usize {
    if !add && blocks.iter().all(|&b| b == 0) {
        0
    } else if !add && blocks.iter().all(|&b| b == 1) {
        1
    } else {
        2
    }
}

fn records(world: &World, k: &mut Kinds) {
    let order = world.source.as_ref().expect("source").load_order.clone();
    for (cx, cz) in order {
        let c = world.chunk(cx, cz).expect("loaded");
        if !c.terrain_populated {
            continue;
        }
        k.chunks += 1;
        let mut resident = std::mem::size_of_val(c) + c.biomes.len();
        for s in c.sections.iter() {
            let kind = match s {
                None => 0,
                Some(s) => classify(&s.blocks, s.add.is_some()),
            };
            k.sections[kind] += 1;
            if let Some(s) = s {
                resident += std::mem::size_of::<mc_core::chunk::Section>()
                    + s.blocks.len()
                    + s.add.as_ref().map_or(0, |v| v.len())
                    + s.data.len()
                    + s.block_light.len()
                    + s.sky_light.as_ref().map_or(0, |v| v.len());
                if kind != 0 {
                    let mut payload = Vec::with_capacity(10240);
                    payload.extend_from_slice(&s.blocks);
                    payload.extend_from_slice(&s.data);
                    payload.extend_from_slice(s.sky_light.as_deref().unwrap_or(&[]));
                    payload.extend_from_slice(&s.block_light);
                    let z = mc_core::compression::zlib_compress(&payload).len() as u64;
                    k.zlib[kind] += z;
                    k.zmin[kind] = if k.zmin[kind] == 0 { z } else { k.zmin[kind].min(z) };
                    if kind == 2 && s.blocks.iter().filter(|&&b| b == 1).count() >= 4096 * 95 / 100 {
                        k.mostly_stone += 1;
                    }
                    k.zmax[kind] = k.zmax[kind].max(z);
                    k.saved_sections += 1;
                }
            }
        }
        k.resident += resident as u64;
        let root = world.saved_chunk_root(cx, cz);
        let raw = mc_core::nbt::write_ref(&mc_jvm::JString::new(), &root).expect("encodes");
        k.raw_nbt += raw.len() as u64;
        k.zlib_nbt += mc_core::compression::zlib_compress(&raw).len() as u64;
    }
}

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    run_on_big_stack(argv);
}

/// What a run found per seed, for the test that shares this file (`tests/worldgen_bench.rs`).
#[allow(dead_code)]
pub struct SeedResult {
    pub seed: i64,
    pub hash: u64,
    pub generated: u64,
    pub populated: u64,
    /// terrain scopes per generated chunk (1.0 when the plumbing counts every chunk once)
    pub terrain_calls_per_chunk: f64,
    pub stage_ms: Vec<f64>,
}

/// (the world generation recurses deeper than the 1 MB main thread stack of Windows)
#[allow(dead_code)]
pub fn run_on_big_stack(argv: Vec<String>) -> Vec<SeedResult> {
    std::thread::Builder::new().stack_size(512 << 20).spawn(move || real_main(&argv)).unwrap().join().unwrap()
}

fn real_main(argv: &[String]) -> Vec<SeedResult> {
    let a = parse(argv);
    let mut results = Vec::new();
    println!(
        "worldgen_bench v1: radius {} ({}x{} chunks requested), seeds {:?}, {} run(s), structures {}, {} biomes, perf-layer off, 1 thread",
        a.radius,
        2 * a.radius + 1,
        2 * a.radius + 1,
        a.seeds,
        a.runs,
        if a.structures { "on" } else { "off" },
        if a.large { "large" } else { "default" }
    );
    let cal = calibrate();
    println!("timer scope cost: {:.0} ns in the scope + {:.0} ns left in its parent (taken off the stages)", cal.0, cal.1);
    // per stage and seed: ms per finished chunk (median over runs), spread
    let mut seed_stage_ms: Vec<Vec<f64>> = Vec::new();
    let mut seed_stage_spread: Vec<Vec<f64>> = Vec::new();
    let mut seed_unscoped_ms = Vec::new();
    let mut seed_total_ms = Vec::new();
    let mut seed_overhead = Vec::new();
    let mut kinds = Kinds::default();
    // stage calls per populated / generated chunk (from the first seed's first run), for ms per call
    let mut seed_calls: Vec<Vec<f64>> = Vec::new();
    let mut seed_counts: Vec<(u64, u64)> = Vec::new();
    for &seed in a.seeds.iter() {
        let mut stage_runs: Vec<Vec<f64>> = vec![Vec::new(); STAGES.len()];
        let mut unscoped = Vec::new();
        let mut off_total = Vec::new();
        let mut on_total = Vec::new();
        let mut calls = vec![0.0; STAGES.len()];
        let mut hash0 = None;
        let mut counts = (0, 0);
        for r in 0..a.runs {
            let off = run(seed, &a, false);
            let on = run(seed, &a, true);
            assert_eq!(off.hash, on.hash, "seed {seed}: the timers changed the chunks");
            assert_eq!((off.generated, off.populated), (on.generated, on.populated));
            match hash0 {
                None => hash0 = Some(off.hash),
                Some(h) => assert_eq!(h, off.hash, "seed {seed}: two runs differ"),
            }
            counts = (on.generated, on.populated);
            let (g, p) = (on.generated as f64, on.populated as f64);
            let raw_ns: f64 = on.totals.nanos.iter().map(|&n| n as f64).sum();
            for (i, &s) in STAGES.iter().enumerate() {
                // the timers' own cost taken off: a scope's part from its stage, the part left in the parent from the parent
                let children: u64 = (0..STAGES.len()).map(|c| on.totals.under[i][c]).sum();
                let n = (on.totals.nanos[i] as f64 - on.totals.calls[i] as f64 * cal.0 - children as f64 * cal.1).max(0.0);
                let per = if per_generated(s) { g } else { p };
                stage_runs[i].push(n / per / 1e6);
                calls[i] = on.totals.calls[i] as f64 / per;
            }
            unscoped.push((on.wall_ns as f64 - raw_ns) / p / 1e6);
            off_total.push(off.wall_ns as f64 / p / 1e6);
            on_total.push(on.wall_ns as f64 / p / 1e6);
            if r == 0 {
                // record sizes: the first run of each seed, populated chunks only
                records(&off.world, &mut kinds);
            }
        }
        let mut ms = Vec::new();
        let mut sp = Vec::new();
        for v in &stage_runs {
            let (m, s) = med_spread(v);
            ms.push(m);
            sp.push(s);
        }
        let (um, _) = med_spread(&unscoped);
        let (tm, tsp) = med_spread(&off_total);
        let (om, _) = med_spread(&on_total);
        let _ = (&unscoped, &on_total);
        println!(
            "seed {seed}: hash {:016x} generated {} populated {} | full pipeline {:.3} ms per populated chunk (spread {:.0} %), timers on {:.3} (+{:.0} %)",
            hash0.unwrap(),
            counts.0,
            counts.1,
            tm,
            tsp * 100.0,
            om,
            (om / tm - 1.0) * 100.0
        );
        seed_stage_ms.push(ms.clone());
        seed_stage_spread.push(sp);
        seed_unscoped_ms.push(um);
        seed_total_ms.push(tm);
        seed_overhead.push(om / tm - 1.0);
        results.push(SeedResult {
            seed,
            hash: hash0.unwrap(),
            generated: counts.0,
            populated: counts.1,
            terrain_calls_per_chunk: calls[STAGES.iter().position(|&x| x == Stage::Terrain).unwrap()],
            stage_ms: ms.clone(),
        });
        seed_calls.push(calls);
        seed_counts.push(counts);
    }
    // the summary over seeds: mean of the per-seed medians
    let ns = a.seeds.len() as f64;
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    println!();
    println!("stage              per    ms/chunk  chunks/s/core   %total   ms/call   spread(max over seeds)");
    let total_on: f64 = (0..STAGES.len()).map(|i| mean(&seed_stage_ms.iter().map(|v| v[i]).collect::<Vec<_>>())).sum::<f64>()
        + mean(&seed_unscoped_ms);
    for (i, &s) in STAGES.iter().enumerate() {
        let ms = mean(&seed_stage_ms.iter().map(|v| v[i]).collect::<Vec<_>>());
        let calls = mean(&seed_calls.iter().map(|v| v[i]).collect::<Vec<_>>());
        let spread = seed_stage_spread.iter().map(|v| v[i]).fold(0.0, f64::max);
        println!(
            "{:<18} {:<5} {:>9.4} {:>14.0} {:>8.1} {:>9.5} {:>8.0} %",
            s.name(),
            if per_generated(s) { "gen" } else { "pop" },
            ms,
            if ms > 0.0 { 1000.0 / ms } else { 0.0 },
            ms / total_on * 100.0,
            if calls > 0.0 { ms / calls } else { 0.0 },
            spread * 100.0
        );
    }
    let um = mean(&seed_unscoped_ms);
    println!("{:<18} {:<5} {:>9.4} {:>14.0} {:>8.1}", "unscoped (world)", "pop", um, 1000.0 / um.max(1e-9), um / total_on * 100.0);
    let tm = mean(&seed_total_ms);
    println!(
        "{:<18} {:<5} {:>9.4} {:>14.0}   (timers off; stage sum with timers on {:.4}, timer overhead +{:.0} %)",
        "FULL PIPELINE",
        "",
        tm,
        1000.0 / tm,
        total_on,
        mean(&seed_overhead) * 100.0
    );
    let _ = (ns, &seed_counts);

    // record part
    println!();
    let c = kinds.chunks.max(1) as f64;
    let names = ["empty (not saved)", "stone-only", "mixed"];
    println!("records: {} populated chunks over {} seed(s), one run each", kinds.chunks, a.seeds.len());
    println!("section kind        per chunk (of 16)   zlib bytes/section avg (min..max, raw payload 10240)");
    for (k, name) in names.iter().enumerate() {
        let n = kinds.sections[k] as f64;
        if k == 0 {
            println!("{:<19} {:>8.2}", name, n / c);
        } else {
            println!(
                "{:<19} {:>8.2}   {:>8.0} ({}..{})",
                name,
                n / c,
                if n > 0.0 { kinds.zlib[k] as f64 / n } else { 0.0 },
                kinds.zmin[k],
                kinds.zmax[k]
            );
        }
    }
    println!("  of which mixed with >= 95 % stone: {:.2} per chunk", kinds.mostly_stone as f64 / c);
    println!(
        "per chunk: resident {:.1} KB, saved NBT {:.1} KB raw / {:.1} KB zlib, {:.2} saved sections",
        kinds.resident as f64 / c / 1024.0,
        kinds.raw_nbt as f64 / c / 1024.0,
        kinds.zlib_nbt as f64 / c / 1024.0,
        kinds.saved_sections as f64 / c
    );
    results
}
