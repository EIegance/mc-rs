//! WG-PERF-C: identity tests of the worldgen speed-ups that keep the same blocks for the same seed, and (on request, `WG_PERF_C_BENCH` set) the A/B timings
//! of each one (the "before" side is a switch of the same binary where the change has one, so the two sides run interleaved on the same machine state):
//!
//!   python -I tools/scripts/remote.py test --vm ovh --no-goldens -- --profile release -p mc-core -k wg_perf_c_bench --env WG_PERF_C_BENCH=1
//!
//! The numbers print as `PERFC <what> <side> median ms ... instr ...`; the hashes are the proof that the sides make the same bytes.

use mc_core::lod_seed::{Sampler, SeedInfo};
use mc_core::overworld::OverworldGenerator;
use mc_worldgen_config::custom_features::*;
use mc_worldgen_config::{BaseKind, GenConfig, WorldBounds};
use std::sync::Arc;
use std::time::Instant;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

fn fnv(h: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        *h = (*h ^ b as u64).wrapping_mul(0x100_0000_01b3);
    }
}

/// The thread's user-space instructions so far (Linux `perf_event_open`), `None` without a PMU.
#[cfg(target_os = "linux")]
fn instructions() -> Option<u64> {
    use std::cell::Cell;
    thread_local! { static FD: Cell<Option<i32>> = const { Cell::new(None) }; static TRIED: Cell<bool> = const { Cell::new(false) }; }
    extern "C" {
        fn syscall(num: i64, ...) -> i64;
        fn read(fd: i32, buf: *mut u8, n: usize) -> isize;
    }
    if FD.with(|f| f.get()).is_none() && !TRIED.with(|t| t.replace(true)) {
        let mut attr = [0u64; 14];
        attr[0] = 112u64 << 32;
        attr[1] = 1;
        attr[5] = (1 << 5) | (1 << 6);
        let fd = unsafe { syscall(298, attr.as_ptr(), 0i32, -1i32, -1i32, 8u64) } as i32;
        if fd >= 0 {
            FD.with(|f| f.set(Some(fd)));
        }
    }
    let fd = FD.with(|f| f.get())?;
    let mut v = 0u64;
    (unsafe { read(fd, (&mut v as *mut u64).cast(), 8) } == 8).then_some(v)
}
#[cfg(not(target_os = "linux"))]
fn instructions() -> Option<u64> {
    None
}

/// The generator's stages 0 and 1 over a square of chunks: (hash of blocks, biomes and metadata, blocks).
fn base_hash(g: &mut OverworldGenerator, half: i32) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut blocks = vec![0u8; 256 * g.column_height()];
    for cx in -half..half {
        for cz in -half..half {
            blocks.fill(0);
            let biomes = g.generate_base(cx, cz, &mut blocks, &mut |_, _| {});
            fnv(&mut h, &blocks);
            fnv(&mut h, &biomes.iter().map(|&b| b as u8).collect::<Vec<_>>());
            if let Some(m) = g.take_meta() {
                fnv(&mut h, &m);
            }
            let _ = g.take_band_cells();
        }
    }
    h
}

fn preset_cfg(id: &str) -> (GenConfig, WorldBounds) {
    let cfg = mc_worldgen_config::preset(id).unwrap_or_else(|| panic!("preset {id}"));
    let bounds = if cfg.gen.terrain.max_height > 256 { WorldBounds::TALL } else { WorldBounds::VANILLA };
    (cfg.gen, bounds)
}

fn gen_of(seed: i64, cfg: &GenConfig, bounds: WorldBounds, full_grids: bool) -> OverworldGenerator {
    let mut g = OverworldGenerator::with_config(seed, Arc::new(cfg.clone()));
    g.set_top(bounds.max_y);
    g.set_full_ground_grids(full_grids);
    g
}

/// A marker feature on the surface with a slope limit (the verdict reads the ground of every column its footprint touches).
fn marker_feature(spacing: u32, slope: Option<i32>, water: Water) -> CustomFeature {
    let mut p = Primitive::new(PrimKind::Sphere);
    p.size = [[7.0; 2]; 3];
    p.material = vec![MixEntry::new(57, 0, 1.0)];
    let mut f = CustomFeature::new();
    f.variants = vec![FeatureVariant::new(vec![p])];
    f.placement = Placement { spacing, chance: 0.8, place: Where::Surface, slope_max: slope, water, ..Placement::default() };
    f
}

/// Every preset's formations (sinkholes, craters, yardangs: the ground and water tests) and a custom feature on top of the vanilla and a tall terrain: the chunks
/// the early-out grids make are the chunks the whole grids make.
#[test]
fn the_ground_reads_of_formations_and_features_take_the_same_blocks_as_whole_grids() {
    big(|| {
        let mut worlds: Vec<(String, GenConfig, WorldBounds)> = Vec::new();
        for id in mc_worldgen_config::preset_ids().chain(mc_worldgen_config::LEGACY_PRESET_IDS) {
            let (c, b) = preset_cfg(id);
            if c.beta.is_none() {
                worlds.push((id.to_string(), c, b));
            }
        }
        for (name, tall) in [("custom-vanilla", false), ("custom-tall", true)] {
            let mut c = GenConfig::vanilla(BaseKind::VanillaDefault);
            if tall {
                c.terrain.max_height = 512;
                c.terrain.height_scale = 2.0;
            }
            c.custom_features = vec![marker_feature(24, Some(2), Water::Avoid), marker_feature(40, None, Water::Allow), marker_feature(32, Some(5), Water::Only)];
            worlds.push((name.into(), c, if tall { WorldBounds::TALL } else { WorldBounds::VANILLA }));
        }
        for (name, cfg, bounds) in worlds {
            for seed in [20_261_124i64, -77] {
                let a = base_hash(&mut gen_of(seed, &cfg, bounds, true), 3);
                let b = base_hash(&mut gen_of(seed, &cfg, bounds, false), 3);
                assert_eq!(a, b, "{name} seed {seed}: the chunks differ");
            }
        }
    });
}

/// The `Water` variants a marker can name (checked at compile time against the config crate).
#[test]
fn the_marker_features_are_valid_configs() {
    let mut c = GenConfig::vanilla(BaseKind::VanillaDefault);
    c.custom_features = vec![marker_feature(24, Some(2), Water::Avoid), marker_feature(32, Some(5), Water::Only)];
    assert!(mc_worldgen_config::validate(&c).is_empty(), "{:?}", mc_worldgen_config::validate(&c));
}

// ---------------------------------------------------------------------------------------------------------------------------------------------------------

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

/// Interleaved rounds of `a` and `b` (each is told the round, returns the hash of what it made); prints the medians of ms and instructions per side, and fails
/// when the hashes differ.
fn ab(what: &str, rounds: usize, mut a: impl FnMut(usize) -> u64, mut b: impl FnMut(usize) -> u64, names: (&str, &str)) {
    let mut t = [Vec::new(), Vec::new()];
    let mut ins = [Vec::new(), Vec::new()];
    let mut hash = [0u64; 2];
    for r in 0..rounds {
        for side in [r % 2, 1 - r % 2] {
            let (i0, t0) = (instructions(), Instant::now());
            hash[side] = if side == 0 { a(r) } else { b(r) };
            t[side].push(t0.elapsed().as_secs_f64() * 1000.0);
            ins[side].push(match (i0, instructions()) {
                (Some(x), Some(y)) => (y - x) as f64 / 1e6,
                _ => 0.0,
            });
        }
    }
    for (side, name) in [names.0, names.1].iter().enumerate() {
        println!("PERFC {what} {name} median {:.2} ms {:.1} Minstr (hash {:016x})", median(&mut t[side]), median(&mut ins[side]), hash[side]);
    }
    assert_eq!(hash[0], hash[1], "{what}: the sides differ");
}

#[test]
fn wg_perf_c_bench_on_request() {
    if std::env::var_os("WG_PERF_C_BENCH").is_none() {
        return;
    }
    big(|| {
        let rounds: usize = std::env::var("WG_PERF_C_ROUNDS").ok().and_then(|s| s.parse().ok()).unwrap_or(9);
        let only = std::env::var("WG_PERF_C_ONLY").unwrap_or_default();
        let want = |k: &str| only.is_empty() || only.split(',').any(|o| o == k);

        // #9: the light run of a level-0 column from its highest block, on a 512 high world
        if want("9") {
            for id in ["vanilla", "wonders-tall", "jagged-peaks-tall"] {
                let (cfg, bounds) = preset_cfg(id);
                let bounds = if id == "vanilla" { WorldBounds::TALL } else { bounds };
                let info = SeedInfo::new(4242, Arc::new(cfg), bounds);
                let (mut fast, mut slow) = (Sampler::new(&info).unwrap(), Sampler::new(&info).unwrap());
                slow.scan_all_rows = true;
                fast.forests = true;
                slow.forests = true;
                fn run(s: &mut Sampler, r: usize) -> u64 {
                    let mut h = 0xcbf2_9ce4_8422_2325u64;
                    for cx in 0..4 {
                        for cz in 0..4 {
                            let c = s.column_with(cx * 3 + 40 * r as i32, cz * 3 - 5, true);
                            for slab in c.slabs.iter().flatten() {
                                for v in slab.iter() {
                                    fnv(&mut h, &v.to_le_bytes());
                                }
                            }
                        }
                    }
                    h
                }
                ab(&format!("9 L0-chunks {id}"), rounds, |r| run(&mut slow, r), |r| run(&mut fast, r), ("all-rows", "from-top"));
            }
        }

        // #7: the Deep's band cells of the overworld chunks (a deep carver with a band biome), carved for nothing by a caller that never reads y < 0
        if want("7") {
            use mc_worldgen_config::{ExtraCarver, ExtraKind};
            for (name, kinds) in [("1-carver", vec![ExtraKind::Cheese]), ("8-carvers", vec![ExtraKind::Cheese, ExtraKind::Noodles, ExtraKind::Sheets, ExtraKind::Tubes, ExtraKind::Rifts, ExtraKind::Geode, ExtraKind::Recipe, ExtraKind::FluidZone])] {
                let mut c = GenConfig::vanilla(BaseKind::VanillaDefault);
                c.deep.enabled = true;
                c.deep.carvers.extra = kinds
                    .iter()
                    .map(|&k| {
                        let mut e = ExtraCarver::new(k, true);
                        e.band_biome = Some(41);
                        e
                    })
                    .collect();
                let bounds = WorldBounds::TALL;
                let (mut full, mut skip) = (gen_of(5, &c, bounds, false), gen_of(5, &c, bounds, false));
                skip.set_skip_deep_tags(true);
                ab(&format!("7 deep-tags {name}"), rounds, |r| chunks_hash(&mut full, 8 * r as i32), |r| chunks_hash(&mut skip, 8 * r as i32), ("with-deep-carve", "skipped"));
            }
        }

        // #8: chunks of the presets with formations, whole grids against early-out / capped grids
        if want("8") {
            let ids: Vec<&str> = mc_worldgen_config::preset_ids().chain(mc_worldgen_config::LEGACY_PRESET_IDS).collect();
            let (mut tot_a, mut tot_b) = (0.0, 0.0);
            for id in ids {
                let (cfg, bounds) = preset_cfg(id);
                if cfg.formations.is_empty() || cfg.beta.is_some() {
                    continue;
                }
                let (mut full, mut fast) = (gen_of(31, &cfg, bounds, true), gen_of(31, &cfg, bounds, false));
                // (fresh chunks every round: the formations' verdict caches would otherwise answer)
                let (mut ta, mut tb) = (Vec::new(), Vec::new());
                ab(
                    &format!("8 generate_base {id}"),
                    rounds,
                    |r| {
                        let t0 = Instant::now();
                        let h = chunks_hash(&mut full, 8 * r as i32);
                        ta.push(t0.elapsed().as_secs_f64());
                        h
                    },
                    |r| {
                        let t0 = Instant::now();
                        let h = chunks_hash(&mut fast, 8 * r as i32);
                        tb.push(t0.elapsed().as_secs_f64());
                        h
                    },
                    ("whole-grids", "capped"),
                );
                tot_a += median(&mut ta);
                tot_b += median(&mut tb);
            }
            println!("PERFC 8 TOTAL whole-grids {:.1} ms  capped {:.1} ms", tot_a * 1000.0, tot_b * 1000.0);
        }
    });
}

/// The 4 x 4 chunks at `(k, k)` of the generator's stages 0 and 1: the hash of their blocks.
fn chunks_hash(g: &mut OverworldGenerator, k: i32) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut blocks = vec![0u8; 256 * g.column_height()];
    for cx in k..k + 4 {
        for cz in k..k + 4 {
            blocks.fill(0);
            let _ = g.generate_base(cx, cz, &mut blocks, &mut |_, _| {});
            fnv(&mut h, &blocks);
            let _ = g.take_meta();
            let _ = g.take_band_cells();
        }
    }
    h
}
