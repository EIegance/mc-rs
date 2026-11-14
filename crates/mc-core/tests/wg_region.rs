//! WG-REGION (world gen presets 2, slice 5): rare multi-biome regions, shore variants (cliff coasts), the ocean-distance and region masks of layers, and
//! per-biome / per-region river handling (normal / avoid / valley / canyon). Every feature is behind its config key: a config without them is the
//! vanilla stack (the oracle tests and the frozen hashes prove that).

use mc_core::biome_source::BiomeSource;
use mc_core::overworld::{survey_regions, OverworldGenerator, RawChunk};
use mc_worldgen_config::{
    AxisBand, BandBiome, BiomeColors, BiomeKind, BiomeRivers, GenConfig, LayerKind, LayerMask, NoiseShape, RegionDef, RegionInterior, RingBand, RiverMode,
    ShoreVariant, SubBiomeRule, TerrainLayer, WeightedBiome,
};
use std::sync::Arc;

const SEED: i64 = 20261101;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

fn checked(c: GenConfig) -> GenConfig {
    let issues = mc_worldgen_config::validate(&c);
    assert!(issues.is_empty(), "{issues:?}");
    c
}

/// Noise-biome cells `(x0.., z0..)` of a `w * h` window.
fn cells(cfg: &GenConfig, x0: i32, z0: i32, w: i32, h: i32) -> Vec<i32> {
    BiomeSource::with_gen_config(SEED, cfg).get_noise_biomes(x0, z0, w, h)
}

fn hills_only() -> GenConfig {
    let mut c = GenConfig::default();
    c.layers.biome_table = vec![(3, 1.0)];
    c
}

fn region(interior: RegionInterior) -> RegionDef {
    let mut d = RegionDef::new("test", interior);
    d.spacing = 4096;
    d.chance = 1.0;
    d.radius = [500.0, 500.0];
    d.wobble.amount = 0.0;
    d
}

fn rings(a: i32, b: i32) -> RegionInterior {
    RegionInterior::Rings { rings: vec![RingBand { biome: a, from: 0.0, to: 0.5 }, RingBand { biome: b, from: 0.5, to: 1.0 }], wobble: 0.0 }
}

/// The 1024 x 1024 cells of the lattice cell (0, 0): the one region of a `chance 1` definition lies in them.
fn lattice_cell() -> (i32, i32, i32, i32) {
    (0, 0, 1024, 1024)
}

#[test]
fn a_region_replaces_the_biomes_in_its_footprint_and_nowhere_else() {
    let mut with = GenConfig::default();
    with.layers.regions.push(region(rings(2, 12)));
    let with = checked(with);
    let base = GenConfig::default();
    let (x0, z0, w, h) = lattice_cell();
    let (a, b) = (cells(&base, x0, z0, w, h), cells(&with, x0, z0, w, h));
    let sv = survey_regions(&with.layers, SEED, 0.0, 0.0, 4096.0);
    assert_eq!(sv.len(), 1);
    assert_eq!(sv[0].count, 1);
    let (rx, rz) = sv[0].nearest_to_origin.unwrap();
    let mut changed = 0;
    for j in 0..h {
        for i in 0..w {
            let k = (i + j * w) as usize;
            if a[k] != b[k] {
                changed += 1;
                let (bx, bz) = ((x0 + i) as f64 * 4.0 + 2.0 - rx as f64, (z0 + j) as f64 * 4.0 + 2.0 - rz as f64);
                let d = (bx * bx + bz * bz).sqrt();
                assert!(d < 503.0, "cell outside the footprint changed: {d}");
                // (the river layer still cuts through a normal region)
                if !matches!(b[k], 7 | 11) && (d - 250.0).abs() > 3.0 {
                    assert_eq!(b[k], if d < 250.0 { 2 } else { 12 }, "ring at {d}");
                }
            }
        }
    }
    assert!(changed > 200, "only {changed} cells changed (land in the footprint?)");
    // the same cells from many small windows
    let mut pieces = vec![0; (w * h) as usize];
    for tz in 0..8 {
        for tx in 0..8 {
            let part = cells(&with, x0 + tx * 128, z0 + tz * 128, 128, 128);
            for j in 0..128 {
                for i in 0..128 {
                    pieces[((tx * 128 + i) + (tz * 128 + j) * w) as usize] = part[(i + j * 128) as usize];
                }
            }
        }
    }
    assert_eq!(pieces, b, "a region must be the same from any window");
}

#[test]
fn voronoi_ridge_and_stack_interiors_use_only_their_biomes() {
    let (x0, z0, w, h) = lattice_cell();
    let base = cells(&GenConfig::default(), x0, z0, w, h);
    let cases: Vec<(&str, RegionInterior, Vec<i32>)> = vec![
        ("voronoi", RegionInterior::Voronoi { cells: 6, biomes: vec![WeightedBiome { biome: 2, weight: 1.0 }, WeightedBiome { biome: 12, weight: 1.0 }, WeightedBiome { biome: 6, weight: 1.0 }] }, vec![2, 12, 6, 7, 11]),
        (
            "ridge",
            RegionInterior::Ridge {
                length: [1400.0, 1400.0],
                bands: vec![AxisBand { biome: 3, from: -300.0, to: 0.0 }, AxisBand { biome: 21, from: 0.0, to: 300.0 }],
                taper: 0.5,
            },
            vec![3, 21, 7, 11],
        ),
        (
            "stack",
            RegionInterior::Stack { table: vec![WeightedBiome { biome: 2, weight: 1.0 }, WeightedBiome { biome: 4, weight: 1.0 }], zooms: 3, hills: vec![SubBiomeRule { parent: 4, biome: 18, odds: 2.0 }] },
            vec![2, 4, 18, 7, 11],
        ),
    ];
    for (name, interior, allowed) in cases {
        let mut cfg = GenConfig::default();
        let mut r = region(interior);
        if name == "ridge" {
            r.radius = [300.0, 300.0];
        }
        cfg.layers.regions.push(r);
        let cfg = checked(cfg);
        let b = cells(&cfg, x0, z0, w, h);
        let mut seen = std::collections::BTreeSet::new();
        for k in 0..b.len() {
            if base[k] != b[k] {
                assert!(allowed.contains(&b[k]), "{name}: cell id {} not in {allowed:?}", b[k]);
                seen.insert(b[k]);
            }
        }
        seen.remove(&7);
        seen.remove(&11);
        assert!(seen.len() >= 2, "{name}: only {seen:?} appeared");
        // chunk independence
        let again = cells(&cfg, x0 + 100, z0 + 100, 300, 300);
        for j in 0..300 {
            for i in 0..300 {
                assert_eq!(again[(i + j * 300) as usize], b[((i + 100) + (j + 100) * w) as usize], "{name}");
            }
        }
    }
}

fn count_in(cells: &[i32], w: i32, id: i32, inside: impl Fn(i32, i32) -> bool) -> usize {
    cells.iter().enumerate().filter(|(k, &v)| v == id && inside(*k as i32 % w, *k as i32 / w)).count()
}

#[test]
fn rivers_avoid_keeps_the_river_layer_out_of_a_biome_and_a_region() {
    let (x0, z0, w, h) = (-512, -512, 1024, 1024);
    // a biome
    let base = hills_only();
    let mut avoid = hills_only();
    avoid.layers.biome_rivers.push(BiomeRivers { biome: 3, rivers: RiverMode::Avoid, width: None, depth: None });
    let avoid = checked(avoid);
    let (a, b) = (cells(&base, x0, z0, w, h), cells(&avoid, x0, z0, w, h));
    let (ra, rb) = (count_in(&a, w, 7, |_, _| true), count_in(&b, w, 7, |_, _| true));
    assert!(ra > 500, "the baseline needs rivers ({ra})");
    assert!(rb * 10 < ra * 8 && ra - rb > 5000, "avoid left {rb} of {ra} river cells");
    for k in 0..a.len() {
        if b[k] == 7 {
            assert_eq!(a[k], 7, "avoid can only remove rivers");
        }
    }
    // a region: rings of plains over the whole footprint
    let mk = |mode: RiverMode| {
        let mut c = hills_only();
        let mut r = region(RegionInterior::Rings { rings: vec![RingBand { biome: 1, from: 0.0, to: 1.0 }], wobble: 0.0 });
        r.radius = [1500.0, 1500.0];
        r.rivers = mode;
        c.layers.regions.push(r);
        checked(c)
    };
    let (normal, avoid) = (mk(RiverMode::Normal), mk(RiverMode::Avoid));
    let (x0, z0, w, h) = lattice_cell();
    let sv = survey_regions(&normal.layers, SEED, 0.0, 0.0, 4096.0);
    let (rx, rz) = sv[0].nearest_to_origin.unwrap();
    let inside = |i: i32, j: i32| {
        let (dx, dz) = ((x0 + i) as f64 * 4.0 - rx as f64, (z0 + j) as f64 * 4.0 - rz as f64);
        (dx * dx + dz * dz).sqrt() < 1450.0
    };
    let (n, v) = (cells(&normal, x0, z0, w, h), cells(&avoid, x0, z0, w, h));
    let (rn, rv) = (count_in(&n, w, 7, inside), count_in(&v, w, 7, inside));
    assert!(rn > 50, "rivers must cross a normal region ({rn})");
    assert_eq!(rv, 0, "an avoid region has no river cell");
    // outside the footprint (and its wobble-free edge) nothing differs
    for k in 0..n.len() {
        let (i, j) = (k as i32 % w, k as i32 / w);
        let (dx, dz) = ((x0 + i) as f64 * 4.0 - rx as f64, (z0 + j) as f64 * 4.0 - rz as f64);
        if (dx * dx + dz * dz).sqrt() > 1520.0 {
            assert_eq!(n[k], v[k]);
        }
    }
}

fn surface_y(raw: &RawChunk, x: usize, z: usize) -> i32 {
    let h = raw.blocks.len() / 256;
    raw.blocks[(x * 16 + z) * h..][..h].iter().rposition(|&b| !matches!(b, 0 | 8 | 9)).map_or(0, |p| p as i32)
}

/// Surface heights of the columns of the `n x n` chunks from `(cx0, cz0)`, index `x + z * 16n`.
fn heights(cfg: &GenConfig, seed: i64, cx0: i32, cz0: i32, n: i32) -> Vec<i32> {
    let cfg = cfg.clone();
    big(move || {
        let mut g = OverworldGenerator::with_config(seed, Arc::new(cfg));
        let w = (n * 16) as usize;
        let mut out = vec![0; w * w];
        for cx in 0..n {
            for cz in 0..n {
                let raw = g.generate(cx0 + cx, cz0 + cz);
                for x in 0..16 {
                    for z in 0..16 {
                        out[(cx as usize * 16 + x) + (cz as usize * 16 + z) * w] = surface_y(&raw, x, z);
                    }
                }
            }
        }
        out
    })
}

/// For every block column of the same square: the distance (blocks) to the nearest noise-biome cell of `ids`, looked up in a window with a margin.
fn distance_to(cfg: &GenConfig, seed: i64, cx0: i32, cz0: i32, n: i32, ids: &[i32]) -> Vec<f32> {
    let m = 80; // cells of margin
    let (x0, z0) = (cx0 * 4 - m, cz0 * 4 - m);
    let w = n * 4 + 2 * m;
    let win = BiomeSource::with_gen_config(seed, cfg).get_noise_biomes(x0, z0, w, w);
    let seeds: Vec<(i32, i32)> = (0..win.len()).filter(|&k| ids.contains(&win[k])).map(|k| (x0 + k as i32 % w, z0 + k as i32 / w)).collect();
    let side = (n * 16) as usize;
    let mut out = vec![0f32; side * side];
    for z in 0..side {
        for x in 0..side {
            let (cx, cz) = (cx0 * 4 + (x / 4) as i32, cz0 * 4 + (z / 4) as i32);
            let d2 = seeds.iter().map(|&(sx, sz)| ((sx - cx) as i64).pow(2) + ((sz - cz) as i64).pow(2)).min().unwrap_or(i64::MAX / 4);
            out[x + z * side] = (d2 as f32).sqrt() * 4.0;
        }
    }
    out
}

#[test]
fn a_valley_lowers_the_ground_gradually_towards_a_river_and_a_canyon_cuts_a_gorge() {
    let (c0, n) = (-10, 20);
    let base = hills_only();
    let mk = |mode: RiverMode, width: f32| {
        let mut c = hills_only();
        c.layers.biome_rivers.push(BiomeRivers { biome: 3, rivers: mode, width: Some(width), depth: None });
        checked(c)
    };
    let (valley, canyon) = (mk(RiverMode::Valley, 160.0), mk(RiverMode::Canyon, 16.0));
    let rd = distance_to(&base, SEED, c0, c0, n, &[7, 11]);
    let (hb, hv, hc) = (heights(&base, SEED, c0, c0, n), heights(&valley, SEED, c0, c0, n), heights(&canyon, SEED, c0, c0, n));
    // the river layer is untouched by both modes: the river cells are the same
    assert_eq!(cells(&base, -40, -40, 80, 80), cells(&valley, -40, -40, 80, 80));
    let near_river = rd.iter().filter(|&&d| d < 100.0).count();
    assert!(near_river > 400, "the window needs a river ({near_river} columns within 100 blocks)");
    let mut lowered_valley = 0.0;
    let mut lowered_canyon = 0.0;
    let mut n_valley = 0;
    let mut n_canyon = 0;
    for k in 0..rd.len() {
        let d = rd[k];
        // beyond the reach nothing changes (the distance here is the cell-centre distance, a few blocks off the field's)
        if d > 190.0 {
            assert_eq!(hv[k], hb[k], "valley changed a column {d} blocks from the river");
        }
        if d > 40.0 {
            assert_eq!(hc[k], hb[k], "canyon changed a column {d} blocks from the river");
        }
        if (24.0..120.0).contains(&d) && hb[k] >= 75 {
            lowered_valley += (hb[k] - hv[k]) as f64;
            n_valley += 1;
        }
        if d < 16.0 && hb[k] >= 66 {
            lowered_canyon += (hb[k] - hc[k]) as f64;
            n_canyon += 1;
        }
    }
    assert!(n_valley > 50 && n_canyon > 5, "{n_valley} {n_canyon}");
    assert!(lowered_valley / n_valley as f64 > 5.0, "valley lowered only {} blocks on average", lowered_valley / n_valley as f64);
    assert!(lowered_canyon / n_canyon as f64 > 2.0, "canyon lowered only {} blocks on average near the river", lowered_canyon / n_canyon as f64);
}

fn variant_biome(id: i32) -> BandBiome {
    let mut b = BandBiome::frozen_peaks();
    b.name = "cliff_coast".into();
    b.id = id;
    b.title = "cliff coast".into();
    b.kind = BiomeKind::Forest;
    b.temperature = 0.8;
    b.rainfall = 0.4;
    b.snowy = false;
    b.rainy = true;
    b.top_block = 2;
    b.filler_block = 3;
    b.colors = BiomeColors::new(0x66AA66, 0x449944, 0x3F76E4, 0x78A7FF);
    b.decorator.biome = id;
    b.decorator.kind = BiomeKind::Forest;
    b.base_height = Some(0.2);
    b.height_variation = Some(0.2);
    b
}

#[test]
fn shore_variants_only_replace_land_near_the_ocean_and_end_in_beaches() {
    let mut c = GenConfig::default();
    c.layers.biome_table = vec![(1, 1.0), (4, 1.0)];
    c.layers.shore_variants.push(ShoreVariant { parents: vec![1, 4], ..ShoreVariant::new(22, [24.0, 64.0]) });
    let c = checked(c);
    let (x0, z0, w, h) = (-600, -600, 1200, 1200);
    let v = cells(&c, x0, z0, w, h);
    let mut plain = c.clone();
    plain.layers.shore_variants.clear();
    let p = cells(&plain, x0, z0, w, h);
    let variant: Vec<usize> = (0..v.len()).filter(|&k| v[k] == 22).collect();
    assert!(variant.len() > 300, "{} variant cells", variant.len());
    // every variant cell is land within the strip of the ocean (cells of 4 blocks; +2 cells of slack for the smoothing)
    let reach = (64.0f32 / 4.0).ceil() as i32 + 3;
    let ocean = |id: i32| matches!(id, 0 | 24);
    for &k in &variant {
        let (i, j) = (k as i32 % w, k as i32 / w);
        let mut near = false;
        'scan: for dj in -reach..=reach {
            for di in -reach..=reach {
                let (a, b) = (i + di, j + dj);
                if (0..w).contains(&a) && (0..h).contains(&b) && ocean(v[(a + b * w) as usize]) && di * di + dj * dj <= reach * reach {
                    near = true;
                    break 'scan;
                }
            }
        }
        // (a cell at the window border can not be judged)
        if i >= reach && i < w - reach && j >= reach && j < h - reach {
            assert!(near, "variant cell {i},{j} is not near the ocean");
        }
    }
    // the variant only takes plains, forest and beach cells; the ocean is untouched
    for k in 0..v.len() {
        if v[k] != p[k] {
            if v[k] == 22 {
                // (the smoothing after the variant can spread it a cell further: any land cell, never the sea itself next to nothing)
            } else {
                // (the smoothing layer after the variant moves a cell next to it)
                let (i, j) = (k as i32 % w, k as i32 / w);
                let near = (-reach - 1..=reach + 1).any(|dj| (-reach - 1..=reach + 1).any(|di| (0..w).contains(&(i + di)) && (0..h).contains(&(j + dj)) && ocean(p[((i + di) + (j + dj) * w) as usize])));
                assert!(near || i < reach + 1 || j < reach + 1 || i >= w - reach - 1 || j >= h - reach - 1, "cell {i},{j} changed from {} to {} far from the ocean", p[k], v[k]);
            }
        }
    }
    // some coast is still a beach (the stretches end)
    assert!((0..v.len()).any(|k| v[k] == 16), "the whole coast became cliffs");
    // the same from another window
    let part = cells(&c, 0, 0, 300, 300);
    for j in 0..300 {
        for i in 0..300 {
            assert_eq!(part[(i + j * 300) as usize], v[((i - x0) + (j - z0) * w) as usize]);
        }
    }
}

#[test]
fn the_ocean_distance_mask_lifts_the_ground_only_near_the_sea() {
    // a coast biome (id 40) takes the land within 100 blocks of the ocean; its own layer adds 40 blocks of noise masked to 0..48 blocks from the ocean
    let mk = |layered: bool| {
        let mut c = GenConfig::default();
        c.layers.biome_table = vec![(1, 1.0)];
        let mut b = variant_biome(40);
        if layered {
            let mut l = TerrainLayer::new(LayerKind::Noise { shape: NoiseShape::Billow, scale: 96.0, octaves: 2, amplitude: 40.0, warp: 0.0 });
            l.masks = vec![LayerMask::OceanDistance { min: 0.0, max: 48.0, fade: 12.0 }];
            l.salt = Some(7);
            b.layers = vec![l];
        }
        c.band_biomes.push(b);
        c.layers.shore_variants.push(ShoreVariant { parents: vec![1], ..ShoreVariant::new(40, [100.0, 100.0]) });
        checked(c)
    };
    let (with, without) = (mk(true), mk(false));
    // find a coast
    let win = cells(&with, -500, -500, 1000, 1000);
    let k = (0..win.len()).find(|&k| win[k] == 40 && (k as i32 % 1000) > 100 && (k as i32 % 1000) < 900 && (k as i32 / 1000) > 100 && (k as i32 / 1000) < 900).expect("a coast in the window");
    let (cx, cz) = (-500 + k as i32 % 1000, -500 + k as i32 / 1000);
    let (c0x, c0z, n) = (cx.div_euclid(4) - 5, cz.div_euclid(4) - 5, 10);
    let ocean_d = distance_to(&with, SEED, c0x, c0z, n, &[0, 24]);
    let (a, b) = (heights(&with, SEED, c0x, c0z, n), heights(&without, SEED, c0x, c0z, n));
    let mut near_diff = 0;
    for k in 0..a.len() {
        let d = ocean_d[k];
        if d > 110.0 {
            assert_eq!(a[k], b[k], "the mask let the layer act {d} blocks from the ocean");
        }
        if d < 40.0 && a[k] != b[k] {
            near_diff += 1;
        }
    }
    assert!(near_diff > 20, "the layer did nothing near the ocean ({near_diff} columns)");
}

#[test]
fn region_masks_shape_the_ground_inside_a_region_only() {
    // a region of plains (id 1) over land; a custom biome would be needed to read the mask, so the region's interior is that biome
    let mk = |layered: bool| {
        let mut c = GenConfig::default();
        let mut b = variant_biome(40);
        if layered {
            let mut l = TerrainLayer::new(LayerKind::Curve {
                input: mc_worldgen_config::CurveSource::Region { field: "radial".into() },
                points: vec![mc_worldgen_config::CurvePoint { at: 0.0, offset: 30.0 }, mc_worldgen_config::CurvePoint { at: 0.8, offset: 0.0 }],
                smooth: true,
            });
            l.salt = Some(3);
            b.layers = vec![l];
        }
        c.band_biomes.push(b);
        let mut r = region(RegionInterior::Rings { rings: vec![RingBand { biome: 40, from: 0.0, to: 1.0 }], wobble: 0.0 });
        r.radius = [600.0, 600.0];
        r.allow.land_fraction_min = 0.9;
        c.layers.regions.push(r);
        checked(c)
    };
    let (with, without) = (mk(true), mk(false));
    // where is the region?
    let mut found = None;
    for seed in 0..40i64 {
        let sv = survey_regions(&with.layers, seed, -8192.0, -8192.0, 16384.0);
        if sv[0].count > 0 {
            found = Some((seed, sv[0].nearest_to_origin.unwrap()));
            break;
        }
    }
    let (seed, (rx, rz)) = found.expect("a region on land for some seed");
    let run = |cfg: &GenConfig| {
        let cfg = cfg.clone();
        big(move || {
            let mut g = OverworldGenerator::with_config(seed, Arc::new(cfg));
            let (c0x, c0z) = ((rx as i32).div_euclid(16) - 6, (rz as i32).div_euclid(16) - 6);
            let mut out = Vec::new();
            for cx in c0x..c0x + 12 {
                for cz in c0z..c0z + 12 {
                    let raw = g.generate(cx, cz);
                    for x in 0..16 {
                        for z in 0..16 {
                            out.push((cx * 16 + x as i32, cz * 16 + z as i32, surface_y(&raw, x, z)));
                        }
                    }
                }
            }
            out
        })
    };
    let (a, b) = (run(&with), run(&without));
    let (mut centre_gain, mut centre_n) = (0.0, 0);
    for (p, q) in a.iter().zip(b.iter()) {
        let (dx, dz) = ((p.0 - rx as i32) as f64, (p.1 - rz as i32) as f64);
        let rho = (dx * dx + dz * dz).sqrt() / 600.0;
        if rho > 1.05 {
            assert_eq!(p.2, q.2, "the region mask changed a column outside the region (rho {rho})");
        }
        if rho < 0.3 {
            centre_gain += (p.2 - q.2) as f64;
            centre_n += 1;
        }
    }
    assert!(centre_n > 100);
    assert!(centre_gain / centre_n as f64 > 10.0, "the centre rose only {} blocks", centre_gain / centre_n as f64);
}

#[test]
fn terrain_with_regions_ocean_masks_and_rivers_is_the_same_in_any_order() {
    let mut c = hills_only();
    let mut b = variant_biome(40);
    let mut l = TerrainLayer::new(LayerKind::Noise { shape: NoiseShape::Billow, scale: 96.0, octaves: 2, amplitude: 30.0, warp: 0.0 });
    l.masks = vec![LayerMask::OceanDistance { min: 0.0, max: 80.0, fade: 20.0 }, LayerMask::Region { field: "inside".into(), min: 0.3, max: 1.0, fade: 0.2 }];
    l.salt = Some(9);
    b.layers = vec![l];
    c.band_biomes.push(b);
    let mut r = region(RegionInterior::Rings { rings: vec![RingBand { biome: 40, from: 0.0, to: 0.7 }, RingBand { biome: 3, from: 0.7, to: 1.0 }], wobble: 0.1 });
    r.radius = [1200.0, 1200.0];
    r.rivers = RiverMode::Valley;
    c.layers.regions.push(r);
    c.layers.biome_rivers.push(BiomeRivers { biome: 3, rivers: RiverMode::Canyon, width: None, depth: None });
    let c = checked(c);
    let coords: Vec<(i32, i32)> = (0..8).flat_map(|x| (0..8).map(move |z| (x * 3 - 6, z * 3 - 6))).collect();
    let run = |order: Vec<(i32, i32)>| {
        let cfg = c.clone();
        big(move || {
            let mut g = OverworldGenerator::with_config(SEED, Arc::new(cfg));
            let mut out: Vec<((i32, i32), Vec<u8>)> = order.into_iter().map(|(x, z)| ((x, z), g.generate(x, z).blocks)).collect();
            out.sort_by_key(|e| e.0);
            out
        })
    };
    let forward = run(coords.clone());
    let mut rev = coords;
    rev.reverse();
    assert!(forward == run(rev), "a chunk differs with the generation order");
}
