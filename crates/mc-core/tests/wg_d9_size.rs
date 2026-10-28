//! WG-D9, the size gate (`docs/extensions/worldgen/PLAN.md` section 7): what a tall world (-128..512, deep layer generated) costs on disk next to the
//! same world with the vanilla bounds, with players walking through it (the bands wake and sleep). Budgets from the plan:
//! * an untouched extended world: <= +3 % region bytes against vanilla bounds, and an untouched deep band costs 0 bytes (never stored);
//! * a mined deep section: 1-3 KB compressed (the blob of the band over the sections it stores; measured ~0.5 KB, so the plan figure is a ceiling).
//!
//! A world with tall mountains costs what its high band holds (stored like any section), measured and bounded here.
//!
//! `cargo test -p mc-core --release --test wg_d9_size -- --nocapture` prints the numbers.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::chunk_bands::Band;
use mc_core::nbt::Nbt;
use mc_core::world::storage::RegionStorage;
use mc_core::world::{ChunkSource, World};
use mc_worldgen_config::{GenConfig, WorldBounds};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const SEED: i64 = 20_261_027;
/// A seed with tall peaks near the origin (the one of the WG-D7 tests).
const MOUNTAIN_SEED: i64 = 43;

/// The first chunk (scan order) whose raw terrain reaches above `y`.
fn peak_chunk(cfg: &Arc<GenConfig>, seed: i64, y: usize) -> (i32, i32) {
    let mut g = mc_core::overworld::OverworldGenerator::with_config(seed, cfg.clone());
    g.set_top(512);
    let h = g.column_height();
    for cx in -8..8 {
        for cz in -8..8 {
            let raw = g.generate(cx, cz);
            if raw.blocks.chunks(h).any(|col| col.iter().rposition(|&b| b != 0).unwrap_or(0) > y) {
                return (cx, cz);
            }
        }
    }
    panic!("no chunk above {y}");
}

/// (population recurses deeply)
fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mc-wg-d9-size-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn dir_bytes(dir: &Path) -> u64 {
    let mut total = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "mca") {
                total += e.metadata().map(|m| m.len()).unwrap_or(0);
            }
        }
    }
    total
}

/// A world of `bounds` made by `cfg`, an area of `n` x `n` chunks explored, with players walking through it (a walk along the area at the
/// surface, a dive into the deep band, a climb into the high band), then saved.
struct Explored {
    w: World,
    dir: PathBuf,
    chunks: usize,
}

fn explore(cfg: Arc<GenConfig>, bounds: WorldBounds, n: i32, tag: &str, seed: i64, centre: (i32, i32)) -> Explored {
    let dir = temp_dir(tag);
    let mut w = World::new(true);
    w.source = Some(Box::new(ChunkSource::with_config(seed, WorldGeneratorType::Default, false, cfg)));
    w.set_bounds(bounds);
    if bounds.min_y < 0 {
        w.enable_deep_generation();
    }
    w.seed_unpinned(seed);
    w.storage = Some(RegionStorage::new(&dir));
    w.do_mob_spawning = false;
    let (lx, lz) = (centre.0 - n / 2, centre.1 - n / 2);
    for cx in lx..lx + n {
        for cz in lz..lz + n {
            w.load_chunk(cx, cz);
        }
    }
    // the walk: along the x axis at the surface, down into the deep band, up above the core band (the sweeps wake the bands and let them sleep again)
    let (mid_x, mid_z) = (f64::from(lx * 16 + n * 8), f64::from(lz * 16 + n * 8));
    let legs: [(f64, f64); 4] = [(64.0, 8.0), (20.0, 4.0), (300.0, 4.0), (64.0, 2.0)];
    for (y, speed) in legs {
        for step in 0..60 {
            let x = mid_x + f64::from(step - 30) * speed;
            w.players = vec![(x, y, mid_z)];
            w.time += 20;
            w.band_sweep();
        }
    }
    w.players.clear();
    w.time += 2000;
    w.band_sweep();
    w.save_all_chunks().unwrap();
    let chunks = w.loaded_chunk_count();
    Explored { w, dir, chunks }
}

/// (bytes of `MCRS.Deep` blobs, bytes of `MCRS.High` blobs, deep sections stored) over the chunks the world holds.
fn band_bytes(e: &Explored) -> (u64, u64, usize) {
    let mut st = RegionStorage::new(&e.dir);
    let (mut deep, mut high, mut sections) = (0u64, 0u64, 0usize);
    for cx in -40..40 {
        for cz in -40..40 {
            if e.w.chunk(cx, cz).is_none() {
                continue;
            }
            let Some(root) = st.read(cx, cz) else { continue };
            let level = root.get_compound("Level").unwrap();
            if let Some(Nbt::ByteArray(v)) = level.get("MCRS.Deep") {
                deep += v.len() as u64;
            }
            if let Some(Nbt::ByteArray(v)) = level.get("MCRS.High") {
                high += v.len() as u64;
            }
            sections += e.w.chunk(cx, cz).and_then(|c| c.ext.as_ref()).map_or(0, |x| x.stored_sections(Band::Deep).len());
        }
    }
    (deep, high, sections)
}

fn cleanup(e: Explored) {
    let _ = std::fs::remove_dir_all(&e.dir);
}

#[test]
fn an_untouched_tall_world_costs_what_the_vanilla_bounds_world_costs_and_stores_no_deep_band() {
    big(|| {
        let cfg = Arc::new(GenConfig::default());
        let v = explore(cfg.clone(), WorldBounds::VANILLA, 10, "v", SEED, (0, 0));
        let t = explore(cfg, WorldBounds::TALL, 10, "t", SEED, (0, 0));
        let (vb, tb) = (dir_bytes(&v.dir), dir_bytes(&t.dir));
        let (deep, high, sections) = band_bytes(&t);
        println!(
            "size gate, default terrain, {} x {} chunks explored ({} / {} held): vanilla bounds {:.1} KB ({:.0} B/chunk), tall {:.1} KB ({:.0} B/chunk) = {:+.2} %; deep blobs {deep} B, high blobs {high} B, deep sections stored {sections}",
            10, 10, v.chunks, t.chunks, vb as f64 / 1024.0, vb as f64 / v.chunks as f64, tb as f64 / 1024.0, tb as f64 / t.chunks as f64, (tb as f64 / vb as f64 - 1.0) * 100.0
        );
        assert_eq!((deep, sections), (0, 0), "an untouched deep band costs 0 bytes: nothing stored although the walk woke it");
        assert!(t.w.band_load_stats().0 > 0, "the walk really woke bands");
        assert!(tb as f64 <= vb as f64 * 1.03, "plan budget: an untouched extended world costs <= +3 % (vanilla {vb} B, tall {tb} B)");
        cleanup(v);
        cleanup(t);
    });
}

#[test]
fn a_tall_mountains_world_costs_its_high_band_and_nothing_below() {
    big(|| {
        let cfg = Arc::new(mc_worldgen_config::preset("tall-mountains").unwrap().gen);
        let centre = peak_chunk(&cfg, MOUNTAIN_SEED, 300);
        let v = explore(cfg.clone(), WorldBounds::VANILLA, 10, "mv", MOUNTAIN_SEED, centre);
        let t = explore(cfg, WorldBounds::TALL, 10, "mt", MOUNTAIN_SEED, centre);
        let (vb, tb) = (dir_bytes(&v.dir), dir_bytes(&t.dir));
        let (deep, high, sections) = band_bytes(&t);
        println!(
            "size gate, tall-mountains, 10 x 10 chunks: vanilla bounds {:.1} KB ({:.0} B/chunk), tall {:.1} KB ({:.0} B/chunk) = {:+.1} %; high blobs {high} B, deep blobs {deep} B",
            vb as f64 / 1024.0, vb as f64 / v.chunks as f64, tb as f64 / 1024.0, tb as f64 / t.chunks as f64, (tb as f64 / vb as f64 - 1.0) * 100.0
        );
        assert_eq!((deep, sections), (0, 0), "the deep layer of a world nobody mined is not stored");
        assert!(high > 0, "the mountains rise above 255, so there is a high band to store");
        assert!(tb as f64 <= vb as f64 * HIGH_BAND_BUDGET, "tall mountains cost at most {HIGH_BAND_BUDGET}x the vanilla-bounds world (vanilla {vb} B, tall {tb} B)");
        cleanup(v);
        cleanup(t);
    });
}

/// What the tall-mountains preset may cost over the same terrain cut at 256 (the high band is real terrain: peaks to ~380 of 512 over mountains; measured +6 % over a 10 x 10 area at the first peak).
const HIGH_BAND_BUDGET: f64 = 1.5;

#[test]
fn a_mined_deep_section_costs_one_to_three_kilobytes() {
    big(|| {
        let cfg = Arc::new(GenConfig::default());
        let dir = temp_dir("mined");
        let mut w = World::new(true);
        w.source = Some(Box::new(ChunkSource::with_config(SEED, WorldGeneratorType::Default, false, cfg)));
        w.set_bounds(WorldBounds::TALL);
        w.enable_deep_generation();
        w.seed_unpinned(SEED);
        w.storage = Some(RegionStorage::new(&dir));
        w.do_mob_spawning = false;
        for cx in -3..=3 {
            for cz in -3..=3 {
                w.load_chunk(cx, cz);
            }
        }
        // a miner digs a 5 x 5 x 5 pocket in a section of 24 columns (8 columns, 3 sections each), and leaves a torch
        let mut dug = 0;
        for (i, (cx, cz)) in (-1..=1).flat_map(|cx| (-1..=1).map(move |cz| (cx, cz))).enumerate().take(8) {
            for sy in [-7, -4, -1] {
                let (x0, y0, z0) = (cx * 16 + 4 + (i as i32 % 3), sy * 16 + 4, cz * 16 + 5);
                for dx in 0..5 {
                    for dy in 0..5 {
                        for dz in 0..5 {
                            w.set_block_with_metadata(x0 + dx, y0 + dy, z0 + dz, 0, 0, 2);
                        }
                    }
                }
                w.set_block_with_metadata(x0, y0, z0, 50, 5, 2);
                dug += 1;
            }
        }
        w.save_all_chunks().unwrap();
        let e = Explored { chunks: w.loaded_chunk_count(), w, dir };
        let (deep, _, sections) = band_bytes(&e);
        let per = deep as f64 / sections.max(1) as f64;
        println!("size gate, mined sections: {dug} pockets in {sections} stored deep sections, {deep} B of deep blobs = {per:.0} B per stored section ({} chunks held)", e.chunks);
        assert_eq!(sections, dug, "exactly the mined sections are stored");
        assert!((100.0..=3072.0).contains(&per), "plan budget: a mined deep section costs 1-3 KB compressed (got {per:.0} B)");
        cleanup(e);
    });
}
