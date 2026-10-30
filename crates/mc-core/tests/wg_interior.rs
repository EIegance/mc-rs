//! WG-INTERIOR: the interior distance field and the interior rise of custom biomes.
//! A big patch of a biome with a rise reaches the full height, a small one stays a valley, the numbers do not depend on the order chunks are
//! made in, and a config without the option never computes anything.

use mc_core::biome_source::BiomeSource;
use mc_core::biome_layer::WorldGeneratorType;
use mc_core::overworld::{OverworldGenerator, RawChunk};
use mc_worldgen_config::{
    BandBiome, BiomeColors, BiomeKind, BiomePlacement, BiomeShaping, Climate, CurvePoint, Easing, GenConfig, InteriorRise, SummitNoise,
};
use std::sync::Arc;

const SEED: i64 = 20261030;
const VALLEY: i32 = 40;
const WEIGHT: f64 = 2.5;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

fn config(rise: Option<InteriorRise>) -> GenConfig {
    let mut c = GenConfig::default();
    let mut b = BandBiome::frozen_peaks();
    b.name = "valley".into();
    b.id = VALLEY;
    b.title = "valley".into();
    b.kind = BiomeKind::Forest;
    b.temperature = 0.8;
    b.rainfall = 0.4;
    b.snowy = false;
    b.rainy = true;
    b.top_block = 2;
    b.filler_block = 3;
    b.colors = BiomeColors::new(0x66AA66, 0x449944, 0x3F76E4, 0x78A7FF);
    b.decorator.biome = VALLEY;
    b.decorator.kind = BiomeKind::Forest;
    b.base_height = Some(0.15);
    b.height_variation = Some(0.25);
    b.shaping = rise.map(|r| BiomeShaping { interior_rise: Some(r), ..Default::default() });
    c.band_biomes.push(b);
    c.layers.placements.push(BiomePlacement { biome: VALLEY, climate: Climate::Any, weight: WEIGHT });
    c.terrain.max_height = 256;
    let issues = mc_worldgen_config::validate(&c);
    assert!(issues.is_empty(), "{issues:?}");
    c
}

fn generator(cfg: &GenConfig) -> OverworldGenerator {
    let mut g = OverworldGenerator::with_config(SEED, Arc::new(cfg.clone()));
    g.set_top(256);
    g
}

fn surface(raw: &RawChunk, x: usize, z: usize) -> i32 {
    let h = raw.blocks.len() / 256;
    raw.blocks[(x * 16 + z) * h..][..h].iter().rposition(|&b| b != 0 && b != 8 && b != 9).map_or(0, |p| p as i32)
}

fn mean_surface(raw: &RawChunk) -> f64 {
    (0..16).flat_map(|x| (0..16).map(move |z| (x, z))).map(|(x, z)| surface(raw, x, z) as f64).sum::<f64>() / 256.0
}

/// Whether no valley column of a chunk is within `start` blocks of an edge (so its rise is 0 and the terrain is the plain one).
fn quiet(g: &mut OverworldGenerator, src: &mut BiomeSource, x: i32, z: i32, start: f32) -> bool {
    let (d, _) = g.interior_distances(x * 4, z * 4, 5, 5).unwrap();
    let ids = src.get_noise_biomes(x * 4, z * 4, 5, 5);
    d.iter().zip(ids.iter()).all(|(&e, &id)| id != VALLEY || e < start)
}

/// Where the valley biome is deepest in a 1600 x 1600 block window: `(cell x, cell z, distance in blocks)`.
fn deepest(cfg: &GenConfig) -> (i32, i32, f32) {
    let cfg = cfg.clone();
    big(move || {
        let mut g = generator(&cfg);
        let mut src = BiomeSource::with_gen_config(SEED, &cfg);
        let (x0, z0, w) = (-200, -200, 400);
        let ids = src.get_noise_biomes(x0, z0, w, w);
        let (d, _) = g.interior_distances(x0, z0, w, w).expect("a rise is configured");
        let mut best = (0, 0, -1.0f32);
        for i in 0..(w * w) as usize {
            if ids[i] == VALLEY && d[i] > best.2 {
                best = (x0 + i as i32 % w, z0 + i as i32 / w, d[i]);
            }
        }
        best
    })
}

#[test]
fn a_config_without_a_rise_computes_no_field() {
    big(|| {
        let mut g = generator(&config(None));
        assert!(g.interior_distances(0, 0, 8, 8).is_none());
        // (a shaped biome without a rise does not build one either)
        let mut c = config(None);
        c.band_biomes[0].shaping = Some(BiomeShaping { overhang: Some(0.5), ..Default::default() });
        assert!(generator(&c).interior_distances(0, 0, 8, 8).is_none());
        let mut v = OverworldGenerator::new(1, WorldGeneratorType::Default);
        assert!(v.interior_distances(0, 0, 8, 8).is_none());
    });
}

#[test]
fn the_field_does_not_depend_on_the_order_it_is_asked_in() {
    big(|| {
        let cfg = config(Some(InteriorRise::new(30.0, 200.0, 40.0)));
        // a window across the tile border at cell 0 (and 128)
        let mut a = generator(&cfg);
        let (win, cap) = a.interior_distances(-70, -70, 150, 150).unwrap();
        assert_eq!(cap, 200.0);
        assert!(win.iter().all(|&d| (0.0..=cap).contains(&d)));
        // another generator: far tiles first, then single cells in reverse order
        let mut b = generator(&cfg);
        b.interior_distances(5000, -3000, 4, 4).unwrap();
        b.interior_distances(-600, 700, 4, 4).unwrap();
        for i in (0..150 * 150).rev().step_by(7) {
            let (x, z) = (-70 + i % 150, -70 + i / 150);
            assert_eq!(b.interior_distances(x, z, 1, 1).unwrap().0[0], win[i as usize], "cell ({x}, {z})");
        }
        assert!(win.iter().any(|&d| d == 0.0) && win.iter().any(|&d| d > 60.0), "the window has edges and some depth");
    });
}

#[test]
fn chunks_are_the_same_in_any_generation_order() {
    big(|| {
        let cfg = config(Some(InteriorRise::new(20.0, 120.0, 40.0)));
        let list: Vec<(i32, i32)> = (-6..6).flat_map(|x| (-6..6).map(move |z| (x, z))).collect();
        let mut g1 = generator(&cfg);
        let first: Vec<Vec<u8>> = list.iter().map(|&(x, z)| g1.generate(x, z).blocks).collect();
        let mut g2 = generator(&cfg);
        let mut second = vec![Vec::new(); list.len()];
        for i in (0..list.len()).rev() {
            second[i] = g2.generate(list[i].0, list[i].1).blocks;
        }
        assert!(first == second);
    });
}

#[test]
fn a_big_patch_reaches_the_full_height_and_a_small_one_stays_a_valley() {
    big(|| {
        let probe = config(Some(InteriorRise::new(10.0, 500.0, 0.0)));
        let (cx, cz, max) = deepest(&probe);
        assert!(max >= 70.0, "the deepest valley cell of the window is {max} blocks inside; the test needs a bigger patch");
        let height = 50.0;
        let full = (max - 24.0).max(40.0);
        let start = full / 3.0;
        let with = config(Some(InteriorRise::new(start, full, height)));
        let plain = config(None);
        let (chunk_x, chunk_z) = (cx.div_euclid(4), cz.div_euclid(4));
        let mut gw = generator(&with);
        let mut gp = generator(&plain);
        let mut src = BiomeSource::with_gen_config(SEED, &with);
        // the core: all 25 columns are at the full distance, so the ground is H higher
        let (d, _) = gw.interior_distances(chunk_x * 4, chunk_z * 4, 5, 5).unwrap();
        assert!(d.iter().all(|&e| e >= full), "{d:?} (need >= {full})");
        let (a, b) = (mean_surface(&gw.generate(chunk_x, chunk_z)), mean_surface(&gp.generate(chunk_x, chunk_z)));
        assert!((a - b - height as f64).abs() <= 0.15 * height as f64, "rise {} for H {height}", a - b);
        // a small patch / the edge region: every chunk whose columns all lie inside `start` is byte-identical to the plain terrain
        let (mut flat, mut risen) = (0, 0);
        for ox in -40..40 {
            for oz in -40..40 {
                let (x, z) = (chunk_x + ox, chunk_z + oz);
                if quiet(&mut gw, &mut src, x, z, start) {
                    flat += 1;
                    assert!(gw.generate(x, z).blocks == gp.generate(x, z).blocks, "chunk ({x}, {z}) lies within {start} blocks of an edge");
                } else {
                    risen += (gw.generate(x, z).blocks != gp.generate(x, z).blocks) as i32;
                }
            }
        }
        assert!(flat > 400 && risen > 0, "{flat} flat chunks, {risen} risen");
    });
}

#[test]
fn a_rise_of_height_zero_changes_nothing() {
    big(|| {
        let zero = config(Some(InteriorRise::new(10.0, 100.0, 0.0)));
        let plain = config(None);
        let (mut a, mut b) = (generator(&zero), generator(&plain));
        for x in -5..5 {
            for z in -5..5 {
                assert!(a.generate(x, z).blocks == b.generate(x, z).blocks, "({x}, {z})");
            }
        }
    });
}

#[test]
fn the_summit_noise_roughens_only_the_high_part() {
    big(|| {
        let probe = config(Some(InteriorRise::new(10.0, 500.0, 0.0)));
        let (cx, cz, max) = deepest(&probe);
        let full = (max - 24.0).max(40.0);
        let smooth = InteriorRise::new(full / 3.0, full, 40.0);
        let mut crags = smooth.clone();
        crags.summit = Some(SummitNoise { ridged: true, scale: 48.0, amplitude: 30.0, octaves: 3 });
        let (chunk_x, chunk_z) = (cx.div_euclid(4), cz.div_euclid(4));
        let (mut gs, mut gc) = (generator(&config(Some(smooth))), generator(&config(Some(crags))));
        let mut src = BiomeSource::with_gen_config(SEED, &config(None));
        let spread = |g: &mut OverworldGenerator| {
            let raw = g.generate(chunk_x, chunk_z);
            let m = mean_surface(&raw);
            (0..256).map(|i| (surface(&raw, i % 16, i / 16) as f64 - m).powi(2)).sum::<f64>() / 256.0
        };
        assert!(spread(&mut gc) > spread(&mut gs) * 1.3, "crags {} vs {}", spread(&mut gc), spread(&mut gs));
        // (where the rise is 0 the crags are 0 too: chunks inside `start` are equal)
        let mut equal = 0;
        for ox in -30..30 {
            let (x, z) = (chunk_x + ox, chunk_z + 25);
            if quiet(&mut gs, &mut src, x, z, full / 3.0) {
                assert!(gs.generate(x, z).blocks == gc.generate(x, z).blocks);
                equal += 1;
            }
        }
        assert!(equal > 0);
    });
}

#[test]
fn every_easing_goes_from_nothing_to_everything() {
    for e in Easing::ALL {
        let mut r = InteriorRise::new(20.0, 120.0, 10.0);
        r.easing = e;
        if e == Easing::Custom {
            r.curve = vec![CurvePoint { at: 0.0, offset: 0.0 }, CurvePoint { at: 0.5, offset: 0.9 }, CurvePoint { at: 1.0, offset: 1.0 }];
        }
        assert_eq!(r.factor(0.0), 0.0, "{e:?}");
        assert_eq!(r.factor(20.0), 0.0, "{e:?}");
        assert!((r.factor(120.0) - 1.0).abs() < 1e-9 && (r.factor(500.0) - 1.0).abs() < 1e-9, "{e:?}");
        let mut last = 0.0;
        for d in (20..=120).step_by(5) {
            let f = r.factor(d as f64);
            assert!(f >= last - 1e-12, "{e:?} not monotone at {d}");
            last = f;
        }
    }
    let mut r = InteriorRise::new(0.0, 100.0, 10.0);
    r.sharpness = Some(1.0);
    r.easing = Easing::Linear;
    assert!((r.factor(50.0) - 0.5f64.powi(4)).abs() < 1e-9);
}

/// Timing (WG_INTERIOR_BENCH=1, prints to the log): ms per chunk of `generate` for the valley biome without / with a rise (same biome heights),
/// interleaved rounds, and what the first tile of the field costs (cold) for caps 256 and 512.
#[test]
fn interior_bench() {
    if std::env::var("WG_INTERIOR_BENCH").is_err() {
        return;
    }
    big(|| {
        let mut crags = InteriorRise::new(32.0, 256.0, 40.0);
        crags.summit = Some(SummitNoise { ridged: true, scale: 64.0, amplitude: 20.0, octaves: 3 });
        let (plain, with) = (config(None), config(Some(crags)));
        let area: Vec<(i32, i32)> = (-20..20).flat_map(|x| (-20..20).map(move |z| (x, z))).collect();
        let run = |cfg: &GenConfig| {
            let mut g = generator(cfg);
            let t = std::time::Instant::now();
            for &(x, z) in &area {
                std::hint::black_box(g.generate(x, z));
            }
            t.elapsed().as_secs_f64() * 1000.0 / area.len() as f64
        };
        let (mut a, mut b) = (Vec::new(), Vec::new());
        for _ in 0..5 {
            a.push(run(&plain));
            b.push(run(&with));
        }
        let med = |v: &mut Vec<f64>| {
            v.sort_by(|x, y| x.partial_cmp(y).unwrap());
            v[v.len() / 2]
        };
        eprintln!("INTERIOR-BENCH generate ms/chunk (1600 chunks incl. the cold tile): plain median {:.3}; with rise median {:.3}", med(&mut a), med(&mut b));
        for cap in [256.0f32, 512.0] {
            let mut g = generator(&config(Some(InteriorRise::new(16.0, cap, 10.0))));
            let t = std::time::Instant::now();
            g.interior_distances(0, 0, 1, 1).unwrap();
            let first = t.elapsed().as_secs_f64() * 1000.0;
            let t = std::time::Instant::now();
            g.interior_distances(0, 0, 128, 128).unwrap();
            let warm = t.elapsed().as_secs_f64() * 1000.0;
            eprintln!("INTERIOR-BENCH cap {cap}: first tile {first:.1} ms (= {:.3} ms per chunk over its 1024 chunks), 128 x 128 cells warm {warm:.2} ms", first / 1024.0);
        }
    });
}

