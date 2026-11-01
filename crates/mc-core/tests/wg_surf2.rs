//! Surface rules v2 (world gen presets 2, WG-SURF2): block metadata, altitude jitter, distance conditions, snow layers, the sea-floor block,
//! the distance fields, and "nothing changes while unused". Rock strata are tested in `overworld/surface2.rs` (they need no biome layer).

use mc_core::overworld::{meta_get, OverworldGenerator, RawChunk};
use mc_worldgen_config::{
    BandBiome, BiomeColors, BiomeKind, BiomePlacement, Climate, DistRange, DistanceCond, DistanceTarget, GenConfig, NoiseTerm, SurfaceRule, UnderWater,
};
use std::sync::Arc;

const SEED: i64 = 20261101;
const ID: i32 = 40;
const WEIGHT: f64 = 3.0;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

fn config(base: f32, var: f32, rules: Vec<SurfaceRule>) -> GenConfig {
    let mut c = GenConfig::default();
    let mut b = BandBiome::frozen_peaks();
    b.name = "test_biome".into();
    b.id = ID;
    b.title = "test biome".into();
    b.kind = BiomeKind::Forest;
    b.temperature = 0.6;
    b.rainfall = 0.5;
    b.snowy = false;
    b.rainy = true;
    b.top_block = 2;
    b.filler_block = 3;
    b.colors = BiomeColors::new(0x66AA66, 0x449944, 0x3F76E4, 0x78A7FF);
    b.decorator.biome = ID;
    b.decorator.kind = BiomeKind::Forest;
    b.base_height = Some(base);
    b.height_variation = Some(var);
    b.surface_rules = rules;
    c.band_biomes.push(b);
    c.layers.placements.push(BiomePlacement { biome: ID, climate: Climate::Any, weight: WEIGHT });
    let issues = mc_worldgen_config::validate(&c);
    assert!(issues.is_empty(), "{issues:?}");
    c
}

fn generator(cfg: &GenConfig) -> OverworldGenerator {
    OverworldGenerator::with_config(SEED, Arc::new(cfg.clone()))
}

fn chunks(cfg: &GenConfig, c0: i32, c1: i32) -> Vec<(i32, i32, RawChunk)> {
    let cfg = cfg.clone();
    big(move || {
        let mut g = generator(&cfg);
        let mut out = Vec::new();
        for cx in c0..c1 {
            for cz in c0..c1 {
                out.push((cx, cz, g.generate(cx, cz)));
            }
        }
        out
    })
}

/// The highest block that is not air, water or a snow layer, and its y.
fn surface(raw: &RawChunk, x: usize, z: usize) -> (u8, usize) {
    let h = raw.blocks.len() / 256;
    let col = &raw.blocks[(x * 16 + z) * h..][..h];
    let y = col.iter().rposition(|&b| !matches!(b, 0 | 8 | 9 | 78)).unwrap_or(0);
    (col[y], y)
}

/// Every column of the test biome: (chunk x, chunk z, x, z, surface block, y, meta of the surface block).
fn biome_columns(cs: &[(i32, i32, RawChunk)]) -> Vec<(i32, i32, usize, usize, u8, usize, u8)> {
    let mut out = Vec::new();
    for (cx, cz, raw) in cs {
        let h = raw.blocks.len() / 256;
        for x in 0..16 {
            for z in 0..16 {
                if raw.biomes[x | z << 4] as i32 == ID {
                    let (b, y) = surface(raw, x, z);
                    out.push((*cx, *cz, x, z, b, y, raw.meta.as_ref().map_or(0, |m| meta_get(m, (x * 16 + z) * h + y))));
                }
            }
        }
    }
    out
}

#[test]
fn unused_v2_fields_change_nothing_and_a_v1_world_has_no_meta_plane() {
    let v1 = config(0.3, 0.4, vec![SurfaceRule::new(12, 12)]);
    let mut v1b = v1.clone();
    v1b.band_biomes[0].surface_rules[0].top_meta = Some(0);
    v1b.band_biomes[0].strata = Vec::new();
    let (a, b) = (chunks(&v1, -10, 10), chunks(&v1b, -10, 10));
    assert!(a.iter().zip(&b).all(|(p, q)| p.2.blocks == q.2.blocks && p.2.meta == q.2.meta));
    assert!(a.iter().all(|c| c.2.meta.is_none()));
    assert!(!biome_columns(&a).is_empty());
    let vanilla = chunks(&GenConfig::default(), -6, 6);
    assert!(vanilla.iter().all(|c| c.2.meta.is_none()));
}

#[test]
fn a_rule_places_blocks_with_metadata_and_its_own_depth() {
    let mut r = SurfaceRule::new(159, 159);
    r.top_meta = Some(11);
    r.filler_meta = Some(3);
    r.depth = Some(5);
    let cs = chunks(&config(0.3, 0.4, vec![r]), -14, 14);
    let cols = biome_columns(&cs);
    assert!(cols.len() > 300, "{}", cols.len());
    let (mut tops, mut tops_filled, mut full_depth) = (0, 0, 0);
    for &(cx, cz, x, z, b, y, m) in &cols {
        // the sea floor and the shore use the filler / the top of the same rule; nothing else is 159
        if b == 159 {
            assert!(m == 11 || m == 3, "meta {m}");
            if m == 11 && y >= 64 {
                tops += 1;
                let raw = &cs.iter().find(|c| c.0 == cx && c.1 == cz).unwrap().2;
                let h = raw.blocks.len() / 256;
                let plane = raw.meta.as_ref().unwrap();
                // five filler blocks under the top (where no cave cut them)
                let fill = (1..=5).filter(|d| raw.blocks[(x * 16 + z) * h + y - d] == 159 && meta_get(plane, (x * 16 + z) * h + y - d) == 3).count();
                // (a thin ledge or a cave cut can leave a top without its filler)
                tops_filled += (fill >= 1) as i32;
                full_depth += (fill == 5) as i32;
            }
        }
    }
    assert!(tops > 100, "{tops}");
    assert!(tops_filled * 10 >= tops * 9 && full_depth * 2 >= tops, "tops {tops} filled {tops_filled} five deep {full_depth}");
    // 159 lies only in the test biome's columns
    for (_, _, raw) in &cs {
        let h = raw.blocks.len() / 256;
        for x in 0..16 {
            for z in 0..16 {
                if raw.biomes[x | z << 4] as i32 != ID {
                    assert!(raw.blocks[(x * 16 + z) * h..][..h].iter().all(|&b| b != 159));
                }
            }
        }
    }
}

#[test]
fn a_jittered_altitude_makes_a_ragged_line() {
    let plain = || {
        let mut r = SurfaceRule::new(1, 1);
        r.min_y = Some(72);
        r
    };
    let mut jit = plain();
    jit.y_jitter = Some(NoiseTerm::new(40.0, 10.0, 2));
    let (a, b) = (biome_columns(&chunks(&config(0.5, 0.9, vec![plain()]), -14, 14)), biome_columns(&chunks(&config(0.5, 0.9, vec![jit]), -14, 14)));
    assert_eq!(a.len(), b.len());
    let mut off = 0;
    for (p, q) in a.iter().zip(&b) {
        assert_eq!((p.5, p.2, p.3), (q.5, q.2, q.3), "the terrain is the same");
        // a sharp line: stone from y 72 up (the surface block of a land column; the shore band shows the rule too, so only high columns count)
        if p.5 >= 74 {
            assert_eq!(p.4, 1);
        }
        if p.5 >= 83 {
            assert_eq!(q.4, 1, "above line + amplitude every column has it");
        }
        if p.5 >= 66 && q.4 != 1 && p.4 == 1 {
            off += 1;
        }
    }
    assert!(a.iter().any(|c| c.5 >= 74) && a.iter().any(|c| c.5 >= 83));
    assert!(off > 0, "some column above the plain line lost it to the jitter");
}

#[test]
fn a_distance_condition_picks_the_strip_the_field_names() {
    let mut r = SurfaceRule::new(13, 13);
    // (the spawn area of this seed has no sea within reach of the biome, so the end-to-end check measures the way to plains; the ocean set is
    // covered by the field test below and by the same plumbing)
    let to = DistanceTarget::Ids(vec![1]);
    r.distance = Some(DistanceCond { to: to.clone(), min: None, max: Some(20.0) });
    let cfg = config(0.2, 0.3, vec![r]);
    let cs = chunks(&cfg, -20, 20);
    let near = {
        let (cfg, to) = (cfg.clone(), to.clone());
        big(move || {
            let mut g = generator(&cfg);
            let mut res = Vec::new();
            for (cx, cz, raw) in chunks(&cfg, -20, 20) {
                if (0..256).any(|i| raw.biomes[i] as i32 == ID) {
                    let d = g.distance_columns(&to, 24.0, cx, cz);
                    res.push((cx, cz, d));
                }
            }
            res
        })
    };
    let (mut gravel_near, mut other_far, mut wrong) = (0, 0, 0);
    for (cx, cz, d) in &near {
        let raw = &cs.iter().find(|c| c.0 == *cx && c.1 == *cz).unwrap().2;
        for x in 0..16 {
            for z in 0..16 {
                if raw.biomes[x | z << 4] as i32 != ID {
                    continue;
                }
                let (b, _) = surface(raw, x, z);
                let dist = d[x | z << 4];
                if dist <= 20.0 {
                    gravel_near += (b == 13) as i32;
                    wrong += (b != 13) as i32;
                } else {
                    other_far += (b != 13) as i32;
                    wrong += (b == 13) as i32;
                }
            }
        }
    }
    assert!(gravel_near > 30 && other_far > 30, "near {gravel_near} far {other_far}");
    // (an odd column where the natural depth is 0 or a cave cut the top is no mismatch of the rule)
    assert!(wrong * 50 < gravel_near + other_far, "wrong {wrong}");
}

#[test]
fn the_distance_field_is_the_same_in_any_window_and_order() {
    let cfg = config(0.2, 0.3, vec![]);
    let (a, b, c) = big(move || {
        let (mut g1, mut g2) = (generator(&cfg), generator(&cfg));
        // a window over the tile border (cell 128 = block 512) and two smaller ones inside it
        let big_w = g1.distance_cells(&DistanceTarget::Ocean, 64.0, 100, -40, 60, 50);
        let part = g2.distance_cells(&DistanceTarget::Ocean, 64.0, 120, -30, 30, 20);
        let part2 = g2.distance_cells(&DistanceTarget::Land, 64.0, 100, -40, 8, 8);
        let land = g1.distance_cells(&DistanceTarget::Land, 64.0, 100, -40, 8, 8);
        let cols_a = g1.distance_columns(&DistanceTarget::Ocean, 64.0, 31, -2);
        let cols_b = g2.distance_columns(&DistanceTarget::Ocean, 64.0, 31, -2);
        let mut ok_window = true;
        for z in 0..20 {
            for x in 0..30 {
                ok_window &= big_w[(x + 20) + (z + 10) * 60] == part[x + z * 30];
            }
        }
        (ok_window && land == part2, cols_a == cols_b, big_w)
    });
    assert!(a && b);
    // the field has an ocean edge and an interior in this window
    assert!(c.iter().any(|&d| d == 0.0) && c.iter().any(|&d| d >= 64.0));
}

#[test]
fn a_generation_order_does_not_change_chunks_with_rules_distances_and_meta() {
    let mut r = SurfaceRule::new(159, 159);
    r.top_meta = Some(4);
    r.ocean_distance = Some(DistRange { min: Some(8.0), max: Some(60.0) });
    r.y_jitter = Some(NoiseTerm::new(64.0, 6.0, 2));
    r.min_y = Some(66);
    r.y_blend = Some(10.0);
    let mut grass = SurfaceRule::new(13, 13);
    grass.min_slope = Some(0.5);
    let cfg = config(0.3, 0.5, vec![r, grass]);
    let (a, b) = big(move || {
        let spots = [(-30, -20), (-29, -20), (-30, -19), (4, 9), (-20, -25), (0, 0), (7, 7)];
        let (mut g1, mut g2) = (generator(&cfg), generator(&cfg));
        let first: Vec<RawChunk> = spots.iter().map(|&(x, z)| g1.generate(x, z)).collect();
        let mut second: Vec<RawChunk> = spots.iter().rev().map(|&(x, z)| g2.generate(x, z)).collect();
        second.reverse();
        (first, second)
    });
    assert!(a.iter().zip(&b).all(|(p, q)| p.blocks == q.blocks && p.meta == q.meta && p.biomes == q.biomes));
}

#[test]
fn a_snow_layer_goes_on_the_surface_and_the_sea_floor_block_goes_under_water() {
    let mut snow = SurfaceRule::new(1, 1);
    snow.snow_layer = true;
    snow.min_y = Some(70);
    let cs = chunks(&config(0.6, 0.9, vec![snow]), -14, 14);
    let (mut capped, mut bare) = (0, 0);
    for (_, _, raw) in &cs {
        let h = raw.blocks.len() / 256;
        for x in 0..16 {
            for z in 0..16 {
                if raw.biomes[x | z << 4] as i32 != ID {
                    continue;
                }
                let (b, y) = surface(raw, x, z);
                if b == 1 && y >= 70 && y + 1 < h {
                    if raw.blocks[(x * 16 + z) * h + y + 1] == 78 {
                        capped += 1;
                    } else {
                        bare += 1;
                    }
                }
            }
        }
    }
    assert!(capped > 100 && bare * 10 < capped, "capped {capped} bare {bare}");

    let mut sea = SurfaceRule::new(2, 3);
    sea.under_water = Some(UnderWater { block: 82, meta: 0 });
    let cols = biome_columns(&chunks(&config(-0.8, 0.1, vec![sea]), -14, 14));
    let (mut clay, mut other) = (0, 0);
    for c in cols.iter().filter(|c| c.5 < 58) {
        if c.4 == 82 {
            clay += 1;
        } else {
            other += 1;
        }
    }
    assert!(clay > 100 && other * 20 < clay, "clay {clay} other {other}");
}

#[test]
fn a_blend_band_mixes_the_two_blocks_across_the_threshold_and_nowhere_else() {
    let mut r = SurfaceRule::new(1, 1);
    r.min_y = Some(76);
    r.y_blend = Some(16.0);
    let cs = chunks(&config(0.5, 0.9, vec![r]), -16, 16);
    let cols = biome_columns(&cs);
    // below the band (y < 68) never stone, above it (y > 84) always, inside it both, and more stone the higher
    let (mut inside, mut lo_stone, mut hi_stone, mut lo_n, mut hi_n) = (0, 0, 0, 0, 0);
    let (mut below_n, mut below_stone) = (0, 0);
    for c in &cols {
        let stone = c.4 == 1;
        match c.5 {
            // (a bare-stone column of the natural surface can be stone anywhere; the rule adds none below the band)
            0..=67 => {
                below_n += 1;
                below_stone += stone as i32;
            }
            85.. => assert!(stone, "y {} not stone above the band", c.5),
            68..=75 => {
                lo_n += 1;
                lo_stone += stone as i32;
            }
            77..=84 => {
                hi_n += 1;
                hi_stone += stone as i32;
            }
            _ => {}
        }
        inside += (68..=84).contains(&c.5) as i32;
    }
    assert!(below_n > 50 && below_stone * 20 < below_n, "below: {below_stone}/{below_n}");
    assert!(inside > 100 && lo_n > 20 && hi_n > 20, "{inside} {lo_n} {hi_n}");
    assert!(lo_stone > 0 && lo_stone < lo_n && hi_stone > 0 && hi_stone < hi_n, "lo {lo_stone}/{lo_n} hi {hi_stone}/{hi_n}");
    assert!(lo_stone * hi_n < hi_stone * lo_n, "the share rises with the height");
}
