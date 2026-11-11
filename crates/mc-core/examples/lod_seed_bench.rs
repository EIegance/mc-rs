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

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let quick = args.iter().any(|a| a == "--quick");
    let arg = |name: &str, default: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned().unwrap_or_else(|| default.to_string());
    let radius: i32 = arg("--radius", if quick { "24" } else { "80" }).parse().unwrap();
    let name = arg("--world", "vanilla");
    let info = world(&name);
    println!("world {name}: seed {}, bounds {}..{}, config stamp {:08x}", info.seed, info.bounds.min_y, info.bounds.max_y, info.stamp());

    // ms per chunk column by level (a warm sampler: the biome layers and noise caches are built by the first node)
    let mut s = Sampler::new(&info).expect("supported");
    let _ = s.node(2, 7, 7);
    println!("\nlevel  nodes  ms/node   ms/column   (columns per node)");
    for level in 0..=5u8 {
        let n = if quick { 3 } else if level <= 1 { 6 } else { 12 };
        let t0 = Instant::now();
        for k in 0..n {
            let _ = s.node(level, 11 + 3 * k, -9 + 2 * k);
        }
        let per_node = t0.elapsed().as_secs_f64() * 1000.0 / n as f64;
        let cols = ((2u32 << level) * (2u32 << level)) as f64;
        println!("L{level}     {n:>4}  {per_node:>8.2}  {:>9.4}   ({cols})", per_node / cols);
    }

    // the fill: every node of a view of `radius` chunks (the plan the view makes: L0 within the first ring, coarser with the distance), made by the source
    for threads in [1usize, 2, 4] {
        let dir = std::env::temp_dir().join(format!("lod-seed-bench-{}-{threads}", std::process::id()));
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
            "\nfill to {radius} chunks, {threads} workers: {} nodes in {:.1} s ({:.1} s of generating), first 24 nodes {:.2} s, store {} sections",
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
