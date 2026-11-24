//! SEEDGEN-LOD S1: CPU milliseconds per chunk column of the sampler at each level, and the fill time of an empty cache to a radius with 1, 2 and 4 workers.
//!
//!   cargo run --release -p mc-core --example lod_seed_bench -- [--quick] [--radius 80] [--world vanilla|tall|amplified]
//!
//! (on the VM: `python -I tools/scripts/remote.py ...`; never on the user's PC). `--quick` times a few nodes per level and fills a 24 chunk radius.
//! A node of level L covers `2 << L` chunks a side, so its cost per chunk column is the node's time divided by `(2 << L)^2`.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::lod_ingest::LodIngest;
use mc_core::lod_seed::{Sampler, SeedInfo};
use mc_core::lod_seed_src::SeedSource;
use mc_worldgen_config::{BaseKind, GenConfig, WorldBounds};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn world(name: &str) -> SeedInfo {
    match name {
        "tall" => {
            let mut g = GenConfig::vanilla(BaseKind::VanillaDefault);
            g.terrain.max_height = 512;
            g.terrain.height_scale = 2.0;
            SeedInfo::new(4242, Arc::new(g), WorldBounds::TALL)
        }
        "amplified" => {
            let mut g = GenConfig::vanilla(BaseKind::VanillaDefault);
            g.terrain.max_height = 384;
            g.terrain.height_scale = 3.0;
            SeedInfo::new(4242, Arc::new(g), WorldBounds { min_y: 0, max_y: 384 })
        }
        _ => SeedInfo::new(4242, Arc::new(GenConfig::vanilla(WorldGeneratorType::Default)), WorldBounds::VANILLA),
    }
}

pub fn main() {
    // (`LOD_SEED_BENCH` = the arguments, when the bench runs as a test on a VM: tests/lod_seed_bench_run.rs)
    let args: Vec<String> = match std::env::var("LOD_SEED_BENCH") {
        Ok(a) => std::iter::once("lod_seed_bench".to_string()).chain(a.split_whitespace().map(String::from)).collect(),
        Err(_) => std::env::args().collect(),
    };
    let quick = args.iter().any(|a| a == "--quick");
    let arg = |name: &str, default: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned().unwrap_or_else(|| default.to_string());
    let radius: i32 = arg("--radius", if quick { "24" } else { "80" }).parse().unwrap();
    let name = arg("--world", "vanilla");
    if let Some(id) = args.iter().position(|a| a == "--preset").and_then(|i| args.get(i + 1)) {
        for id in id.split(',') {
            preset_bench(id, quick);
        }
        return;
    }
    let info = world(&name);
    println!("world {name}: seed {}, bounds {}..{}, config stamp {:08x}", info.seed, info.bounds.min_y, info.bounds.max_y, info.stamp());

    // ms per chunk column by level (a warm sampler: the biome layers and noise caches are built by the first node)
    let mut s = Sampler::new(&info).expect("supported");
    // (V2-7: the rows below are the statistical near land; the populated one has its own rows, `pop`)
    s.populate = false;
    let _ = s.node(2, 7, 7);
    println!("\nlevel  nodes  forests  ms/node   ms/column   (columns per node)");
    for level in 0..=5u8 {
        let n = if quick { 3 } else if level <= 1 { 6 } else { 12 };
        let cols = ((2u32 << level) * (2u32 << level)) as f64;
        for forests in [false, true] {
            s.forests = forests;
            let t0 = Instant::now();
            for k in 0..n {
                let _ = s.node(level, 11 + 3 * k, -9 + 2 * k);
            }
            let per_node = t0.elapsed().as_secs_f64() * 1000.0 / n as f64;
            println!("L{level}     {n:>4}  {:>7}  {per_node:>8.2}  {:>9.4}   ({cols})", if forests { "on" } else { "off" }, per_node / cols);
        }
        if level <= 1 {
            // V2-7: the populated near land, made a region (8 x 8 chunks) at a time and cached: `popnode` = the nodes of a region one after the other (the first
            // pays for the region; ms/column = the region's cost per chunk), each run in a region no earlier run made (regions are shared by every sampler)
            let mut p = Sampler::new(&info).expect("supported");
            p.populate = true;
            let per_region = if level == 0 { 16 } else { 4 };
            let regions = if quick { 2 } else { 4 };
            let t0 = Instant::now();
            for r in 0..regions {
                let (rx, rz) = (20 + 7 * r + 3 * level as i32, -13 + 5 * r);
                let side = 4 >> level;
                for k in 0..per_region {
                    let _ = p.node(level, rx * side + k % side, rz * side + k / side);
                }
            }
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            let nodes = (regions * per_region) as f64;
            println!("L{level}     {:>4}  {:>7}  {:>8.2}  {:>9.4}   ({cols})", regions * per_region, "popnode", ms / nodes, ms / nodes / cols);
        }
    }
    // V2-7: where a region's time goes (the gen_timing stages, exclusive ms)
    {
        let mut p = Sampler::new(&info).expect("supported");
        p.populate = true;
        mc_core::gen_timing::set_enabled(true);
        let _ = mc_core::gen_timing::take();
        let t0 = Instant::now();
        let _ = p.node(0, -400, 360);
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        let t = mc_core::gen_timing::take();
        mc_core::gen_timing::set_enabled(false);
        let parts: Vec<String> = mc_core::gen_timing::STAGES.iter().enumerate().filter(|(i, _)| t.nanos[*i] > 0).map(|(i, st)| format!("{} {:.1}", st.name(), t.nanos[i] as f64 / 1e6)).collect();
        println!("
region profile: {ms:.1} ms (64 chunks, 144 generated): {}", parts.join(", "));
    }
    // the worst node: the slowest of a spread of nodes per level, forests on against off (a forest-heavy biome stands out by its ratio)
    println!("\nlevel  spread  slowest on (ms)  same node off (ms)  ratio");
    for level in 0..=3u8 {
        let n = if quick { 8 } else { 40 };
        let mut worst = (0.0f64, 0.0f64);
        for k in 0..n {
            let (x, z) = (5 * k - 17, 3 * k + 2 * (k % 7) - 20);
            s.forests = true;
            let t0 = Instant::now();
            let _ = s.node(level, x, z);
            let on = t0.elapsed().as_secs_f64() * 1000.0;
            s.forests = false;
            let t0 = Instant::now();
            let _ = s.node(level, x, z);
            let off = t0.elapsed().as_secs_f64() * 1000.0;
            if on > worst.0 {
                worst = (on, off);
            }
        }
        println!("L{level}     {n:>5}  {:>14.2}  {:>18.2}  {:>5.2}", worst.0, worst.1, worst.0 / worst.1.max(1e-9));
    }
    s.forests = true;
    s.populate = true;
    // a forced jungle (50 tries a chunk): the tree list of a level-3 node's 256 chunks, and the leaves of those trees counted
    let t0 = Instant::now();
    let (mut trees, mut leaves) = (0usize, 0u64);
    for cz in 0..16 {
        for cx in 0..16 {
            for t in mc_core::lod_seed::forest::trees_of_chunk(info.seed, cx, cz, 21) {
                trees += 1;
                leaves += u64::from(t.leaf_blocks());
            }
        }
    }
    println!("\njungle list of 256 chunks: {trees} trees, {leaves} leaf blocks, {:.2} ms", t0.elapsed().as_secs_f64() * 1000.0);

    // the fill: every node of a view of `radius` chunks (the plan the view makes: L0 within the first ring, coarser with the distance), made by the source
    // (V2-7: `pop off` = the statistical near land, MC_LOD_SEED_POPULATE=0, the before of the populated one)
    for (threads, pop) in [(1usize, false), (1, true), (2, true), (4, false), (4, true)] {
        // (no other thread reads the environment now: the previous source's workers are joined)
        std::env::set_var("MC_LOD_SEED_POPULATE", if pop { "1" } else { "0" });
        let dir = std::env::temp_dir().join(format!("lod-seed-bench-{}-{threads}-{pop}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ing = LodIngest::open(&dir, 0, mc_lod::DEFAULT_TOP_LEVEL).unwrap();
        let src = SeedSource::start(info.clone(), ing.seed_sink(), threads, Duration::ZERO).expect("source");
        let nodes = plan(radius);
        let t0 = Instant::now();
        src.want(&nodes);
        let mut first_ring = None;
        while !src.idle() {
            std::thread::sleep(Duration::from_millis(20));
            if first_ring.is_none() && src.stats().made >= 24 {
                first_ring = Some(t0.elapsed());
            }
        }
        let wall = t0.elapsed();
        let st = src.stats();
        println!(
            "\nfill to {radius} chunks, {threads} workers, pop {}: {} nodes in {:.1} s ({:.1} s of generating), first 24 nodes {:.2} s, store {} sections",
            if pop { "on" } else { "off" },
            st.made,
            wall.as_secs_f64(),
            st.gen_ns as f64 / 1e9,
            first_ring.map_or(0.0, |d| d.as_secs_f64()),
            ing.store().section_count()
        );
        drop(src);
        drop(ing);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The nodes of a view of `radius` chunks round the origin: level 0 out to 8 chunks, then each level twice as far as the one before it (the view's own plan
/// picks by the screen size of a voxel; this is the same shape), coarse levels first.
fn plan(radius: i32) -> Vec<(u8, i32, i32)> {
    let mut out = Vec::new();
    let mut inner = 0i32;
    for level in 0..=5u8 {
        let outer = if level == 5 { radius } else { (8 << level).min(radius) };
        if inner >= radius {
            break;
        }
        let side = 2i32 << level; // chunks per node side
        let (lo, hi) = ((-outer).div_euclid(side), (outer - 1).div_euclid(side));
        for z in lo..=hi {
            for x in lo..=hi {
                let (cx, cz) = (x * side + side / 2, z * side + side / 2);
                let d = cx.abs().max(cz.abs());
                if d >= inner && d < outer + side {
                    out.push((level, x, z));
                }
            }
        }
        inner = outer;
    }
    out.sort_by_key(|&(l, x, z)| (std::cmp::Reverse(l), (x * x + z * z) as i64));
    out
}

/// `--preset ID`: per level, the mean ms per node over a few nodes of a world gen preset, and an FNV hash of the nodes' sections (voxels and fill plane)
/// (the same on every build that keeps the LOD data: the before / after proof of a seedgen speed-up).
fn preset_bench(id: &str, quick: bool) {
    let cfg = mc_worldgen_config::preset(id).unwrap_or_else(|| panic!("preset {id}"));
    let bounds = if id.contains("tall") || cfg.gen.terrain.max_height > 256 { WorldBounds::TALL } else { WorldBounds::VANILLA };
    let info = SeedInfo::new(4242, Arc::new(cfg.gen.clone()), bounds);
    let mut s = Sampler::new(&info).expect("supported");
    let _ = s.node(2, 7, 7);
    let n = if quick { 2 } else { 4 };
    println!("preset {id}: bounds {}..{}", bounds.min_y, bounds.max_y);
    let mut all = 0xcbf29ce484222325u64;
    for level in 0..=5u8 {
        let mut h = 0xcbf29ce484222325u64;
        let t0 = Instant::now();
        let mut nodes = Vec::new();
        for k in 0..n {
            nodes.push(s.node(level, 11 + 3 * k, -9 + 2 * k));
        }
        let ms = t0.elapsed().as_secs_f64() * 1000.0 / n as f64;
        for m in &nodes {
            for (row, sec) in m {
                h = (h ^ *row as u64).wrapping_mul(0x100000001b3);
                // (`version` hashes the voxels and the fill plane of the section)
                h = (h ^ u64::from(sec.version())).wrapping_mul(0x100000001b3);
                for b in sec.fill().unwrap_or(&[]) {
                    h = (h ^ u64::from(*b)).wrapping_mul(0x100000001b3);
                }
            }
        }
        all = (all ^ h).wrapping_mul(0x100000001b3);
        println!("BENCH {id} L{level} ms/node {ms:.2} hash {h:016x}");
    }
    println!("BENCH {id} HASH {all:016x}");
}
