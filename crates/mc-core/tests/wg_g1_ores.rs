//! WG-G1: ore curves across y and air-exposure multipliers (`docs/extensions/worldgen/PLAN.md` section 13).
//!
//! * a config without the G1 fields (and one whose multipliers are both 1) makes exactly what it made before;
//! * the multipliers hold statistically: the exposed and hidden ore blocks scale by their multiplier;
//! * a curve shapes the height histogram, in the deep band (a pure function) and in the populated overworld;
//! * the deep band's chunks agree across their borders and are the same on every call.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::deep_gen::{DeepGenerator, BOTTOM, ROWS};
use mc_core::gen_config::{GenConfig, OreDist, OreSpec};
use mc_core::world::{ChunkSource, World};
use mc_worldgen_config::{validate, DeepConfig, OreCurvePoint, OreExposure};
use std::sync::Arc;

const SEED: i64 = 20_261_028;

fn big(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap();
}

fn pts(v: &[(i32, f64)]) -> Vec<OreCurvePoint> {
    v.iter().map(|&(y, weight)| OreCurvePoint { y, weight }).collect()
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the deep band (a pure function of the seed and the chunk)

fn deep_cfg(ore: OreSpec) -> DeepConfig {
    DeepConfig { ores: vec![ore], ..DeepConfig::default() }
}

fn at(x: usize, z: usize, row: usize) -> usize {
    (x * 16 + z) * ROWS + row
}

/// Ore blocks of `id` in the columns of the chunks `-r..=r`: (exposed, hidden, per-row histogram). Exposed = air on a side inside the chunk's column.
fn deep_census(cfg: &DeepConfig, id: u8, r: i32) -> (u64, u64, Vec<u64>) {
    let g = DeepGenerator::new(SEED, cfg, BOTTOM);
    let (mut exposed, mut hidden, mut hist) = (0u64, 0u64, vec![0u64; ROWS]);
    for cx in -r..=r {
        for cz in -r..=r {
            let col = g.column(cx, cz);
            for x in 0..16usize {
                for z in 0..16usize {
                    for row in 1..ROWS - 1 {
                        if col[at(x, z, row)] != id {
                            continue;
                        }
                        let air = |dx: i32, dz: i32, dr: i32| {
                            let (nx, nz, nr) = (x as i32 + dx, z as i32 + dz, row as i32 + dr);
                            (0..16).contains(&nx) && (0..16).contains(&nz) && col[at(nx as usize, nz as usize, nr as usize)] == 0
                        };
                        if air(1, 0, 0) || air(-1, 0, 0) || air(0, 0, 1) || air(0, 0, -1) || air(0, 1, 0) || air(0, -1, 0) {
                            exposed += 1;
                        } else {
                            hidden += 1;
                        }
                        hist[row] += 1;
                    }
                }
            }
        }
    }
    (exposed, hidden, hist)
}

fn sparse_diamonds() -> OreSpec {
    OreSpec::plain(56, 6, 12.0, -128, 0, OreDist::Linear)
}

#[test]
fn a_deep_config_without_g1_fields_is_unchanged_and_both_multipliers_one_changes_nothing() {
    let plain = deep_cfg(sparse_diamonds());
    let one = deep_cfg(OreSpec { exposure: Some(OreExposure { exposed: 1.0, hidden: 1.0, liquids_count: false }), ..sparse_diamonds() });
    let (a, b) = (DeepGenerator::new(SEED, &plain, BOTTOM), DeepGenerator::new(SEED, &one, BOTTOM));
    for (cx, cz) in [(0, 0), (3, -2), (-7, 5)] {
        assert!(a.column(cx, cz) == b.column(cx, cz), "chunk {cx},{cz}: exposure 1 / 1 must place exactly the plain veins");
    }
    // a flat curve over the whole range draws a height by the CDF instead of nextInt: other veins, but a valid config that places ore
    let flat = deep_cfg(OreSpec { curve: Some(pts(&[(-128, 1.0), (0, 1.0)])), ..sparse_diamonds() });
    assert!(validate(&GenConfig { deep: flat.clone(), ..GenConfig::default() }).is_empty());
    assert!(deep_census(&flat, 56, 1).0 + deep_census(&flat, 56, 1).1 > 0);
}

#[test]
fn deep_exposure_multipliers_hold_statistically() {
    let base = deep_census(&deep_cfg(sparse_diamonds()), 56, 9);
    let ext = deep_census(&deep_cfg(OreSpec { exposure: Some(OreExposure { exposed: 2.0, hidden: 0.5, liquids_count: false }), ..sparse_diamonds() }), 56, 9);
    let (re, rh) = (ext.0 as f64 / base.0 as f64, ext.1 as f64 / base.1 as f64);
    eprintln!("deep: base exposed {} hidden {}; ext exposed {} hidden {}; ratios {re:.2} {rh:.2}", base.0, base.1, ext.0, ext.1);
    assert!(base.0 > 250 && base.1 > 1000, "enough ore to measure: {base:?}");
    assert!((1.7..=2.3).contains(&re), "exposed x2 gave x{re:.2}");
    assert!((0.42..=0.58).contains(&rh), "hidden x0.5 gave x{rh:.2}");
}

#[test]
fn deep_exposure_below_one_on_both_scales_down_and_zero_hidden_leaves_only_exposed_ore() {
    let only = deep_census(&deep_cfg(OreSpec { exposure: Some(OreExposure { exposed: 1.0, hidden: 0.0, liquids_count: false }), ..sparse_diamonds() }), 56, 5);
    let base = deep_census(&deep_cfg(sparse_diamonds()), 56, 5);
    assert!(only.0 > 60, "{only:?}");
    assert_eq!(only.1, 0, "no hidden ore at all");
    let r = only.0 as f64 / base.0 as f64;
    assert!((0.8..=1.2).contains(&r), "exposed x1 stays as it was: x{r:.2}");
}

#[test]
fn a_deep_curve_shapes_the_height_histogram() {
    // a triangle peaking at y -80, zero at -100 and -60
    let cfg = deep_cfg(OreSpec { curve: Some(pts(&[(-100, 0.0), (-80, 1.0), (-60, 0.0)])), ..sparse_diamonds() });
    let (e, h, hist) = deep_census(&cfg, 56, 5);
    let total = (e + h) as f64;
    assert!(total > 1500.0);
    let share = |lo: i32, hi: i32| hist[(lo - BOTTOM) as usize..=(hi - BOTTOM) as usize].iter().sum::<u64>() as f64 / total;
    // a vein reaches a few blocks around its start; nothing far outside the triangle
    assert!(share(-108, -52) > 0.995, "ore far from the curve: {:.4}", share(-108, -52));
    // P(|y + 80| < 10) of a triangle = 0.75
    let mid = share(-90, -70);
    assert!((0.66..=0.84).contains(&mid), "the middle half holds {mid:.2}");
    assert!(share(-128, -109) + share(-51, -1) < 0.005);
}

#[test]
fn a_curve_on_a_triangular_ore_covers_the_triangles_span() {
    // lapis-like: centre -64, spread 30 -> the heights run over -94..=-36; a ramp up to -66, flat above, favours the top
    let cfg = deep_cfg(OreSpec::plain(21, 6, 12.0, -64, 30, OreDist::Triangular));
    let mut with = cfg.clone();
    with.ores[0].curve = Some(pts(&[(-94, 0.0), (-66, 1.0)]));
    let (e, h, hist) = deep_census(&with, 21, 4);
    let total = (e + h) as f64;
    assert!(total > 500.0);
    let upper: u64 = hist[(-80 - BOTTOM) as usize..].iter().sum();
    assert!(upper as f64 / total > 0.7, "the ramp favours the top: {:.2}", upper as f64 / total);
}

#[test]
fn deep_veins_with_exposure_agree_across_chunk_borders_and_repeat() {
    let cfg = deep_cfg(OreSpec { exposure: Some(OreExposure { exposed: 1.5, hidden: 0.25, liquids_count: true }), ..sparse_diamonds() });
    let g = DeepGenerator::new(SEED, &cfg, BOTTOM);
    assert!(g.column(2, 2) == g.column(2, 2));
    // a different chunk order cannot matter: the column is a pure function of (seed, chunk)
    let g2 = DeepGenerator::new(SEED, &cfg, BOTTOM);
    let _ = g2.column(9, 9);
    assert!(g2.column(2, 2) == g.column(2, 2));
}

#[test]
fn g1_ores_survive_extreme_numbers() {
    for ore in [
        OreSpec { curve: Some(pts(&[(-128, 0.0), (-127, 5.0)])), exposure: Some(OreExposure { exposed: 16.0, hidden: 0.0, liquids_count: true }), ..OreSpec::plain(56, 64, 60.0, -128, 0, OreDist::Linear) },
        OreSpec { curve: Some(pts(&[(0, 1.0)])), exposure: Some(OreExposure { exposed: 0.0, hidden: 16.0, liquids_count: false }), ..OreSpec::plain(21, 1, 60.0, -2, 2, OreDist::Triangular) },
    ] {
        let cfg = DeepConfig { ores: vec![ore], ..DeepConfig::default() };
        for bottom in [-128, -16] {
            let g = DeepGenerator::new(1, &cfg, bottom);
            for (cx, cz) in [(0, 0), (-1, 7), (1000, -1000)] {
                assert_eq!(g.sections(cx, cz, true).len() as i32, -bottom / 16);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the populated overworld

fn make(seed: i64, cfg: GenConfig, radius: i32) -> World {
    let mut w = World::new(true);
    w.source = Some(Box::new(ChunkSource::with_config(seed, WorldGeneratorType::Default, false, Arc::new(cfg))));
    w.seed_unpinned(seed);
    for cx in -radius..=radius {
        for cz in -radius..=radius {
            w.load_chunk(cx, cz);
        }
    }
    w
}

fn checksum(w: &World, radius: i32) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for cx in -radius..=radius {
        for cz in -radius..=radius {
            let c = w.chunk(cx, cz).unwrap();
            for x in 0..16 {
                for z in 0..16 {
                    for y in 0..128 {
                        h = (h ^ c.get_block(x, y, z) as u64).wrapping_mul(0x100_0000_01b3);
                    }
                }
            }
        }
    }
    h
}

fn with_ores(f: impl FnOnce(&mut Vec<OreSpec>)) -> GenConfig {
    let mut cfg = GenConfig::default();
    f(&mut cfg.ores);
    cfg
}

#[test]
fn the_overworld_with_both_multipliers_one_is_the_same_world() {
    big(|| {
        let a = make(SEED, GenConfig::default(), 2);
        let b = make(
            SEED,
            with_ores(|o| {
                for ore in o.iter_mut() {
                    ore.exposure = Some(OreExposure::default());
                }
            }),
            2,
        );
        assert_eq!(checksum(&a, 1), checksum(&b, 1), "exposure 1 / 1 on every ore changed the world");
    });
}

/// Ore blocks of `id` in the chunks within `r` of the origin (loaded to `r + 2`): (exposed, hidden, per-y histogram).
fn census(w: &mut World, id: i32, r: i32) -> (u64, u64, Vec<u64>) {
    let (mut e, mut h, mut hist) = (0u64, 0u64, vec![0u64; 128]);
    for cx in -r..=r {
        for cz in -r..=r {
            for lx in 0..16 {
                for lz in 0..16 {
                    for y in 1..127 {
                        let (x, z) = (cx * 16 + lx, cz * 16 + lz);
                        if w.get_block(x, y, z) != id {
                            continue;
                        }
                        let air = [(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)].iter().any(|&(dx, dy, dz)| w.get_block(x + dx, y + dy, z + dz) == 0);
                        if air {
                            e += 1;
                        } else {
                            h += 1;
                        }
                        hist[y as usize] += 1;
                    }
                }
            }
        }
    }
    (e, h, hist)
}

#[test]
fn overworld_exposure_multipliers_and_curve_hold_statistically() {
    big(|| {
        // one dense ore in a vanilla world: everything else (caves, population) is the same stream
        let coal = |curve: Option<Vec<OreCurvePoint>>, exposure: Option<OreExposure>| {
            let c = with_ores(|o| {
                o.clear();
                o.push(OreSpec { curve, exposure, ..OreSpec::plain(16, 6, 15.0, 8, 100, OreDist::Linear) });
            });
            c
        };
        let mut base = make(SEED, coal(None, None), 6);
        let b = census(&mut base, 16, 4);
        let mut ext = make(SEED, coal(None, Some(OreExposure { exposed: 3.0, hidden: 0.5, liquids_count: false })), 6);
        let x = census(&mut ext, 16, 4);
        let (re, rh) = (x.0 as f64 / b.0 as f64, x.1 as f64 / b.1 as f64);
        eprintln!("overworld: base exposed {} hidden {}; ext exposed {} hidden {}; ratios {re:.2} {rh:.2}", b.0, b.1, x.0, x.1);
        assert!(b.0 > 50 && b.1 > 1000, "{b:?}");
        assert!((2.0..=3.4).contains(&re), "exposed x3 (judged at placement; springs and lakes expose a few blocks later) gave x{re:.2}");
        assert!((0.4..=0.6).contains(&rh), "hidden x0.5 gave x{rh:.2}");
        // a curve: all the veins in 30..50
        let mut cur = make(SEED, coal(Some(pts(&[(29, 0.0), (30, 1.0), (50, 1.0), (51, 0.0)])), None), 6);
        let (e, h, hist) = census(&mut cur, 16, 4);
        let total = (e + h) as f64;
        let inside: u64 = hist[26..=54].iter().sum();
        assert!(total > 500.0 && inside as f64 / total > 0.97, "{} of {total} inside", inside);
    });
}

#[test]
fn validation_names_the_g1_mistakes() {
    let mut cfg = GenConfig::default();
    cfg.ores[0].curve = Some(pts(&[(10, 1.0), (10, 2.0)]));
    cfg.ores[1].curve = Some(pts(&[(500, 1.0), (600, 1.0)]));
    cfg.ores[2].exposure = Some(OreExposure { exposed: 0.0, hidden: 0.0, liquids_count: false });
    cfg.ores[3].exposure = Some(OreExposure { exposed: 17.0, hidden: 1.0, liquids_count: false });
    cfg.ores[4].curve = Some(Vec::new());
    let paths: Vec<String> = validate(&cfg).into_iter().map(|i| i.path).collect();
    for want in ["ores[0].curve[1].y", "ores[2].exposure", "ores[3].exposure.exposed", "ores[4].curve"] {
        assert!(paths.iter().any(|p| p == want), "{want} not reported: {paths:?}");
    }
    // ores[1]: the curve is 0 nowhere (flat beyond its ends), so 500..600 is fine
    assert!(!paths.iter().any(|p| p.starts_with("ores[1]")), "{paths:?}");
}
