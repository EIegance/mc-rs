//! The shaping toolkit of custom biomes (world gen project, WG-F2): extra density terms, the wide biome blend kernel and surface rules.
//! Each term changes terrain only where its biome is; the blend radius turns the wall at a tall biome's edge into a ramp; rules pick blocks in order.

use mc_core::biome_source::BiomeSource;
use mc_core::overworld::{OverworldGenerator, RawChunk};
use mc_worldgen_config::{
    BandBiome, BiomeColors, BiomeKind, BiomePlacement, BiomeShaping, Climate, Cliffs, CurveInput, CurvePoint, GenConfig, HeightCurve, NoiseTerm, RuleNoise,
    SurfaceRule, Terraces,
};
use std::sync::Arc;

const SEED: i64 = 20261028;
const PEAKS: i32 = 40;
/// The pick weight of the custom biome against the 7 vanilla rows: about a quarter of the land.
const WEIGHT: f64 = 2.5;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

/// A custom surface biome (heights as given) with the placement that makes it a major land biome.
fn biome(id: i32, name: &str, base: f32, var: f32) -> BandBiome {
    let mut b = BandBiome::frozen_peaks();
    b.name = name.into();
    b.id = id;
    b.title = name.replace('_', " ");
    b.kind = BiomeKind::ExtremeHills;
    b.temperature = 0.4;
    b.rainfall = 0.5;
    b.snowy = false;
    b.rainy = true;
    b.top_block = 2;
    b.filler_block = 3;
    b.colors = BiomeColors::new(0x66AA66, 0x449944, 0x3F76E4, 0x78A7FF);
    b.decorator.biome = id;
    b.decorator.kind = BiomeKind::ExtremeHills;
    b.base_height = Some(base);
    b.height_variation = Some(var);
    b
}

fn config(weight: f64, shaping: Option<BiomeShaping>) -> GenConfig {
    let mut c = GenConfig::default();
    let mut b = biome(PEAKS, "peaks", 0.6, 0.6);
    b.shaping = shaping;
    c.band_biomes.push(b);
    c.layers.placements.push(BiomePlacement { biome: PEAKS, climate: Climate::Any, weight });
    c
}

/// The config, after checking the validator is happy with it.
fn checked(c: GenConfig) -> GenConfig {
    let issues = mc_worldgen_config::validate(&c);
    assert!(issues.is_empty(), "{issues:?}");
    c
}

fn generator(cfg: &GenConfig) -> OverworldGenerator {
    let mut g = OverworldGenerator::with_config(SEED, Arc::new(cfg.clone()));
    g.set_top(512);
    g
}

/// The y of the highest solid (not air, not water) block of a column.
fn surface(raw: &RawChunk, x: usize, z: usize) -> i32 {
    let h = raw.blocks.len() / 256;
    let col = &raw.blocks[(x * 16 + z) * h..][..h];
    col.iter().rposition(|&b| b != 0 && b != 8 && b != 9).map_or(0, |p| p as i32)
}

fn heights(cfg: &GenConfig, chunks: std::ops::Range<i32>, rows: std::ops::Range<i32>) -> Vec<Vec<i32>> {
    let cfg = cfg.clone();
    let (chunks, rows) = (chunks.clone(), rows.clone());
    big(move || {
        let mut g = generator(&cfg);
        let mut out = Vec::new();
        for cz in rows {
            // (a strip of chunks along x, one row of blocks per z)
            let strip: Vec<RawChunk> = chunks.clone().map(|cx| g.generate(cx, cz)).collect();
            for z in 0..16 {
                out.push(strip.iter().flat_map(|c| (0..16).map(move |x| surface(c, x, z))).collect());
            }
        }
        out
    })
}

/// A line of noise-biome cells (z fixed) where `left` vanilla land cells (plains / forest) are followed by `right` cells of the custom biome:
/// returns the block coordinates `(chunk row, x of the boundary)`.
fn find_transect(cfg: &GenConfig, left: i32, right: i32) -> (i32, i32) {
    let cfg = cfg.clone();
    big(move || {
        let mut src = BiomeSource::with_gen_config(SEED, &cfg);
        let (w, h) = (600, 600);
        let (x0, z0) = (-300, -300);
        let ids = src.get_noise_biomes(x0, z0, w, h);
        let land = |i: i32| ![0, 7, 10, 11, 14, 15, 16, 24, PEAKS].contains(&i);
        for cz in (0..h).step_by(4) {
            // the chunk row cz covers the cells cz..cz+4; use the middle cell row (block row 8 of the chunk) for the test
            let row = &ids[(cz * w) as usize..((cz + 1) * w) as usize];
            for x in left..w - right {
                let l = (x - left..x).all(|i| land(row[i as usize]));
                let r = (x..x + right).all(|i| row[i as usize] == PEAKS);
                // (the neighbouring rows must agree, so the boundary is straight enough to read a profile from)
                let rows_ok = (-1..=1).all(|dz| {
                    let zr = cz + dz;
                    zr >= 0 && zr < h && {
                        let rr = &ids[(zr * w) as usize..((zr + 1) * w) as usize];
                        (x - left..x).all(|i| land(rr[i as usize])) && (x..x + right).all(|i| rr[i as usize] == PEAKS)
                    }
                });
                if l && r && rows_ok {
                    return ((z0 + cz) / 4, (x0 + x) * 4);
                }
            }
        }
        panic!("no transect found");
    })
}

fn profile(cfg: &GenConfig, row: i32, from: i32, to: i32) -> Vec<i32> {
    let (c0, c1) = (from.div_euclid(16), to.div_euclid(16) + 1);
    let all = heights(cfg, c0..c1, row..row + 1);
    let line = &all[8];
    (from..to).map(|x| line[(x - c0 * 16) as usize]).collect()
}

fn max_step(p: &[i32]) -> i32 {
    p.windows(2).map(|w| (w[1] - w[0]).abs()).max().unwrap_or(0)
}

fn flat_peaks(base: f32, var: f32, radius: Option<i32>) -> GenConfig {
    let mut c = config(1.2, Some(BiomeShaping { blend_radius: radius, ..Default::default() }));
    c.band_biomes[0].base_height = Some(base);
    c.band_biomes[0].height_variation = Some(var);
    c
}

/// The terrain and surface of a chunk (before the carvers): `x * 16 * H + z * H + y`.
fn base_chunk(g: &mut OverworldGenerator, cx: i32, cz: i32) -> Vec<u8> {
    base_chunk_biomes(g, cx, cz).0
}

fn base_chunk_biomes(g: &mut OverworldGenerator, cx: i32, cz: i32) -> (Vec<u8>, Vec<i32>) {
    let mut blocks = vec![0u8; 256 * g.column_height()];
    let biomes = g.generate_base(cx, cz, &mut blocks, &mut |_, _| {});
    (blocks, biomes)
}

fn surface_of(blocks: &[u8], x: usize, z: usize) -> i32 {
    let h = blocks.len() / 256;
    blocks[(x * 16 + z) * h..][..h].iter().rposition(|&b| b != 0 && b != 8 && b != 9).map_or(0, |p| p as i32)
}

/// A square of chunks `[c0, c1)` x `[c0, c1)` of a config: (chunk, blocks) with whether a custom biome lies within `reach` noise cells of it.
/// (chunk x, chunk z, a custom biome in reach, blocks, column biomes)
type AreaChunk = (i32, i32, bool, Vec<u8>, Vec<i32>);

struct Area {
    chunks: Vec<AreaChunk>,
}

fn area(cfg: &GenConfig, c0: i32, c1: i32, reach: i32) -> Area {
    let cfg = cfg.clone();
    big(move || {
        let mut g = generator(&cfg);
        let mut src = BiomeSource::with_gen_config(SEED, &cfg);
        let mut chunks = Vec::new();
        for cx in c0..c1 {
            for cz in c0..c1 {
                let n = 5 + 2 * reach;
                let ids = src.get_noise_biomes(cx * 4 - reach, cz * 4 - reach, n, n);
                let touches = ids.contains(&PEAKS);
                let (blocks, biomes) = base_chunk_biomes(&mut g, cx, cz);
                chunks.push((cx, cz, touches, blocks, biomes));
            }
        }
        Area { chunks }
    })
}

/// Every chunk without a custom biome in reach is byte-identical to the plain config's; some chunk with one differs.
fn only_where_its_biome_is(shaping: BiomeShaping, tweak: impl Fn(&mut GenConfig)) {
    let (mut with, mut plain) = (config(WEIGHT, Some(shaping)), config(WEIGHT, None));
    tweak(&mut with);
    tweak(&mut plain);
    let (a, b) = (area(&checked(with), -24, 24, 2), area(&checked(plain), -24, 24, 2));
    let (mut far, mut near, mut changed) = (0, 0, 0);
    for (x, y) in a.chunks.iter().zip(b.chunks.iter()) {
        assert_eq!((x.0, x.1, x.2), (y.0, y.1, y.2));
        if x.2 {
            near += 1;
            changed += (x.3 != y.3) as i32;
        } else {
            far += 1;
            assert_eq!(x.3, y.3, "chunk ({}, {}) has no custom biome in reach and must not change", x.0, x.1);
        }
    }
    assert!(far >= 20 && near >= 20, "the area has {far} far and {near} near chunks");
    assert!(changed >= near / 2, "only {changed} of {near} chunks next to the biome changed");
}

fn cliffs() -> Cliffs {
    Cliffs { scale: 160.0, height: 24.0, threshold: 0.5, sharpness: 0.9 }
}

fn ridged() -> BiomeShaping {
    BiomeShaping { ridged: Some(NoiseTerm::new(128.0, 40.0, 3)), ..Default::default() }
}

#[test]
fn ridged_noise_changes_terrain_only_in_its_biome() {
    only_where_its_biome_is(ridged(), |_| {});
}

#[test]
fn billow_noise_changes_terrain_only_in_its_biome() {
    only_where_its_biome_is(BiomeShaping { billow: Some(NoiseTerm::new(96.0, 30.0, 2)), ..Default::default() }, |_| {});
}

#[test]
fn a_noise_height_curve_changes_terrain_only_in_its_biome() {
    let curve = HeightCurve {
        input: CurveInput::Noise,
        scale: 200.0,
        octaves: 2,
        points: vec![CurvePoint { at: -1.0, offset: -20.0 }, CurvePoint { at: 0.0, offset: 0.0 }, CurvePoint { at: 1.0, offset: 50.0 }],
        smooth: false,
    };
    only_where_its_biome_is(BiomeShaping { height_curve: Some(curve), ..Default::default() }, |_| {});
}

#[test]
fn a_y_height_curve_changes_terrain_only_in_its_biome() {
    let curve = HeightCurve { input: CurveInput::Y, scale: 0.0, octaves: 0, points: vec![CurvePoint { at: 60.0, offset: 0.0 }, CurvePoint { at: 100.0, offset: 30.0 }], smooth: false };
    only_where_its_biome_is(BiomeShaping { height_curve: Some(curve), ..Default::default() }, |_| {});
}

#[test]
fn terraces_change_terrain_only_in_their_biome() {
    only_where_its_biome_is(BiomeShaping { terraces: Some(Terraces { step: 8.0, smoothness: 0.2 }), ..Default::default() }, |_| {});
}

#[test]
fn cliffs_change_terrain_only_in_their_biome() {
    only_where_its_biome_is(BiomeShaping { cliffs: Some(cliffs()), ..Default::default() }, |_| {});
}

#[test]
fn overhang_changes_terrain_only_in_its_biome() {
    only_where_its_biome_is(BiomeShaping { overhang: Some(1.0), ..Default::default() }, |_| {});
}

#[test]
fn peak_height_changes_terrain_only_in_its_biome() {
    only_where_its_biome_is(BiomeShaping { peak_height: Some(200), ..Default::default() }, |c| c.terrain.max_height = 256);
}

/// The largest rise of the ground over `span` blocks along a profile.
fn max_rise(p: &[i32], span: usize) -> i32 {
    p.windows(span + 1).map(|w| (w[span] - w[0]).abs()).max().unwrap_or(0)
}

// ---------------------------------------------------------------------------------------------------------------------------------
// what each term does

/// Columns of the chunks next to the custom biome, the 15 x 15 inside each chunk (so every column has a right and a lower neighbour).
fn near_columns(a: &Area) -> impl Iterator<Item = (&Vec<u8>, usize, usize)> {
    a.chunks.iter().filter(|c| c.2).flat_map(|c| (0..15).flat_map(move |x| (0..15).map(move |z| (&c.3, x, z))))
}

/// The columns whose biome is the custom one (15 x 15 inside each chunk).
fn peak_columns(a: &Area) -> impl Iterator<Item = (&Vec<u8>, usize, usize)> {
    a.chunks.iter().flat_map(|c| (0..15).flat_map(move |x| (0..15).map(move |z| (c, x, z)))).filter(|(c, x, z)| c.4[x | z << 4] == PEAKS).map(|(c, x, z)| (&c.3, x, z))
}

fn stats(a: &Area) -> (f64, i32, f64, f64, i64) {
    let (mut sum, mut n, mut max, mut flat, mut steep, mut pockets) = (0i64, 0i64, 0, 0i64, 0i64, 0i64);
    for (blocks, x, z) in near_columns(a) {
        let h = blocks.len() / 256;
        let s = surface_of(blocks, x, z);
        sum += s as i64;
        n += 1;
        max = max.max(s);
        let (sr, sd) = (surface_of(blocks, x + 1, z), surface_of(blocks, x, z + 1));
        flat += (s == sr && s == sd) as i64;
        steep += ((s - sr).abs() >= 3 || (s - sd).abs() >= 3) as i64;
        let col = &blocks[(x * 16 + z) * h..][..h];
        let top = s as usize;
        pockets += (1..top).filter(|&y| col[y] == 0 && col[y - 1] != 0 && col[y + 1..=top].iter().any(|&b| b != 0)).count() as i64;
    }
    (sum as f64 / n as f64, max, flat as f64 / n as f64, steep as f64 / n as f64, pockets)
}

fn stats_of(shaping: Option<BiomeShaping>, tall: bool) -> (f64, i32, f64, f64, i64) {
    let mut cfg = config(WEIGHT, shaping);
    if tall {
        cfg.terrain.max_height = 256;
    }
    stats(&area(&checked(cfg), -24, 24, 2))
}

#[test]
fn ridged_noise_raises_crests_and_roughens_the_land() {
    let (plain, ridged) = (stats_of(None, false), stats_of(Some(ridged()), false));
    assert!(ridged.0 > plain.0 + 6.0, "mean {} vs {}", ridged.0, plain.0);
    assert!(ridged.1 > plain.1 + 15, "max {} vs {}", ridged.1, plain.1);
    assert!(ridged.2 < plain.2 - 0.1, "flat share {} vs {}", ridged.2, plain.2);
}

#[test]
fn terraces_flatten_the_treads() {
    let sh = |terraces| BiomeShaping { ridged: Some(NoiseTerm::new(160.0, 50.0, 2)), terraces, ..Default::default() };
    let (plain, terraced) = (stats_of(Some(sh(None)), false), stats_of(Some(sh(Some(Terraces { step: 10.0, smoothness: 0.0 }))), false));
    assert!(terraced.2 > plain.2 + 0.08, "flat share {} vs {}", terraced.2, plain.2);
    // a softer terrace keeps more of the noise
    let soft = stats_of(Some(sh(Some(Terraces { step: 10.0, smoothness: 0.9 }))), false);
    assert!(soft.2 < terraced.2, "soft {} hard {}", soft.2, terraced.2);
}

#[test]
fn cliffs_make_steep_faces() {
    let (plain, cliffs_) = (stats_of(None, false), stats_of(Some(BiomeShaping { cliffs: Some(cliffs()), ..Default::default() }), false));
    assert!(cliffs_.3 > plain.3 * 3.0, "steep share {} vs {}", cliffs_.3, plain.3);
    let gentle = stats_of(Some(BiomeShaping { cliffs: Some(Cliffs { sharpness: 0.0, ..cliffs() }), ..Default::default() }), false);
    assert!(gentle.3 < cliffs_.3, "gentle {} sheer {}", gentle.3, cliffs_.3);
}

#[test]
fn overhang_grows_ledges_and_arches() {
    let (plain, over) = (stats_of(None, false), stats_of(Some(BiomeShaping { overhang: Some(1.0), ..Default::default() }), false));
    assert!(over.4 > plain.4 + 50, "pockets {} vs {}", over.4, plain.4);
    assert_eq!(plain.4, 0, "the plain land has no pocket");
}

#[test]
fn peak_height_puts_the_crests_near_the_wanted_y() {
    for peak in [160, 200] {
        let (plain, peaked) = (stats_of(None, true), stats_of(Some(BiomeShaping { peak_height: Some(peak), ..Default::default() }), true));
        assert!(plain.1 < peak - 40, "the plain biome peaks at {}", plain.1);
        assert!(peaked.1 as f64 >= peak as f64 * 0.8 && peaked.1 as f64 <= peak as f64 * 1.25, "peak {peak}: crests at {}", peaked.1);
    }
}

#[test]
fn a_y_curve_lifts_the_layer_it_names() {
    let curve = HeightCurve { input: CurveInput::Y, scale: 0.0, octaves: 0, points: vec![CurvePoint { at: 60.0, offset: 0.0 }, CurvePoint { at: 100.0, offset: 30.0 }], smooth: false };
    let (plain, lifted) = (stats_of(None, false), stats_of(Some(BiomeShaping { height_curve: Some(curve), ..Default::default() }), false));
    assert!(lifted.0 > plain.0 + 4.0, "mean {} vs {}", lifted.0, plain.0);
}

#[test]
fn a_noise_curve_moves_the_land_by_its_offsets() {
    // a curve that is +30 everywhere is a plain lift
    let curve = HeightCurve {
        input: CurveInput::Noise,
        scale: 200.0,
        octaves: 2,
        points: vec![CurvePoint { at: -1.0, offset: 30.0 }, CurvePoint { at: 1.0, offset: 30.0 }],
        smooth: false,
    };
    let mean = |sh| {
        let a = area(&checked(config(WEIGHT, sh)), -24, 24, 2);
        let (sum, n) = peak_columns(&a).fold((0i64, 0i64), |(s, n), (b, x, z)| (s + surface_of(b, x, z) as i64, n + 1));
        sum as f64 / n as f64
    };
    let (plain, lifted) = (mean(None), mean(Some(BiomeShaping { height_curve: Some(curve), ..Default::default() })));
    assert!(lifted > plain + 24.0 && lifted < plain + 34.0, "mean {lifted} vs {plain}");
}

// ---------------------------------------------------------------------------------------------------------------------------------
// unchanged where it must be, deterministic

fn blocks_of(cfg: &GenConfig, c0: i32, c1: i32) -> Vec<Vec<u8>> {
    area(&checked(cfg.clone()), c0, c1, 2).chunks.into_iter().map(|c| c.3).collect()
}

#[test]
fn shaping_without_terms_or_with_a_vanilla_sized_radius_is_the_f1_terrain() {
    let plain = blocks_of(&config(WEIGHT, None), -12, 12);
    for sh in [BiomeShaping::default(), BiomeShaping { blend_radius: Some(8), ..Default::default() }, BiomeShaping { blend_radius: Some(0), overhang: Some(0.0), ..Default::default() }] {
        assert!(blocks_of(&config(WEIGHT, Some(sh.clone())), -12, 12) == plain, "{sh:?}");
    }
}

#[test]
fn a_shaped_biome_that_nothing_places_leaves_the_vanilla_world_alone() {
    let vanilla = blocks_of(&GenConfig::default(), -10, 10);
    let mut cfg = config(0.0, Some(BiomeShaping { ridged: Some(NoiseTerm::new(64.0, 80.0, 3)), blend_radius: Some(64), ..Default::default() }));
    cfg.band_biomes[0].surface_rules.push(SurfaceRule::new(12, 12));
    assert!(blocks_of(&cfg, -10, 10) == vanilla);
}

#[test]
fn shaped_terrain_is_deterministic_and_does_not_depend_on_the_order() {
    let sh = BiomeShaping {
        ridged: Some(NoiseTerm::new(128.0, 30.0, 3)),
        terraces: Some(Terraces { step: 6.0, smoothness: 0.3 }),
        cliffs: Some(cliffs()),
        overhang: Some(0.5),
        blend_radius: Some(48),
        ..Default::default()
    };
    let cfg = checked(config(WEIGHT, Some(sh)));
    let (a, b) = big(move || {
        let mut g1 = generator(&cfg);
        let mut g2 = generator(&cfg);
        let spots = [(-30, -20), (-29, -20), (-30, -19), (4, 9), (-20, -25), (0, 0)];
        let first: Vec<Vec<u8>> = spots.iter().map(|&(x, z)| base_chunk(&mut g1, x, z)).collect();
        // (another order, and a generator that has made other chunks in between)
        let second: Vec<Vec<u8>> = spots.iter().rev().map(|&(x, z)| base_chunk(&mut g2, x, z)).collect();
        (first, second.into_iter().rev().collect::<Vec<_>>())
    });
    assert!(a == b);
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the wide blend kernel

#[test]
fn a_wide_blend_radius_turns_the_wall_at_a_tall_biome_into_a_ramp() {
    let mk = |radius| {
        let mut c = flat_peaks(3.0, 0.0, radius);
        c.terrain.max_height = 256;
        checked(c)
    };
    let (row, bx) = find_transect(&mk(None), 20, 20);
    let wall = profile(&mk(None), row, bx - 200, bx + 200);
    let ramp = profile(&mk(Some(64)), row, bx - 200, bx + 200);
    let mid = profile(&mk(Some(32)), row, bx - 200, bx + 200);
    // the same plains far from the edge, the same plateau inside (to a few blocks), and a much gentler climb between
    assert!(max_rise(&wall, 16) >= 40 && max_step(&wall) >= 9, "vanilla: rise {} step {}", max_rise(&wall, 16), max_step(&wall));
    assert!(max_rise(&ramp, 16) <= 20 && max_step(&ramp) <= 6, "wide: rise {} step {}", max_rise(&ramp, 16), max_step(&ramp));
    assert!(max_rise(&mid, 16) < max_rise(&wall, 16) && max_rise(&mid, 16) > max_rise(&ramp, 16), "radius 32: rise {}", max_rise(&mid, 16));
    // far from the edge on both sides nothing changed
    assert_eq!(&wall[..60], &ramp[..60]);
    assert!((wall[380] - ramp[380]).abs() <= 20);
}

#[test]
fn a_wide_kernel_leaves_vanilla_to_vanilla_edges_alone() {
    // the only wide biome sits far away from this area: its chunks must equal the plain config's
    let mut wide = config(0.0, Some(BiomeShaping { blend_radius: Some(64), ..Default::default() }));
    let mut plain = config(0.0, None);
    // (give both configs the same biome list, one of them with the radius)
    wide.band_biomes[0].shaping = Some(BiomeShaping { blend_radius: Some(64), ..Default::default() });
    plain.band_biomes[0].shaping = None;
    assert!(blocks_of(&wide, -8, 8) == blocks_of(&plain, -8, 8));
}

// ---------------------------------------------------------------------------------------------------------------------------------
// surface rules

const SAND: i32 = 12;
const GRAVEL: i32 = 13;
const CLAY: i32 = 82;

fn ruled(rules: Vec<SurfaceRule>) -> Area {
    let mut cfg = config(WEIGHT, Some(BiomeShaping { ridged: Some(NoiseTerm::new(128.0, 40.0, 3)), ..Default::default() }));
    cfg.band_biomes[0].surface_rules = rules;
    area(&checked(cfg), -24, 24, 2)
}

/// The block at the surface of a column (the highest block that is not air or water).
fn top_block(blocks: &[u8], x: usize, z: usize) -> u8 {
    let h = blocks.len() / 256;
    blocks[(x * 16 + z) * h + surface_of(blocks, x, z) as usize]
}

#[test]
fn surface_rules_are_tried_in_order() {
    let first_sand = ruled(vec![SurfaceRule::new(SAND, SAND), SurfaceRule::new(GRAVEL, GRAVEL)]);
    let first_gravel = ruled(vec![SurfaceRule::new(GRAVEL, GRAVEL), SurfaceRule::new(SAND, SAND)]);
    let none = ruled(vec![]);
    let (mut ruled_columns, mut checked_columns) = (0, 0);
    for (a, b) in peak_columns(&first_sand).zip(peak_columns(&first_gravel)) {
        let (s, g) = (top_block(a.0, a.1, a.2), top_block(b.0, b.1, b.2));
        ruled_columns += 1;
        // the whole biome is covered by the first rule
        assert!(s == SAND as u8 || s == 0 || s == 1 || s == 9 || s == 8, "sand first: {s}");
        assert!(g == GRAVEL as u8 || g == 1 || g == 0 || g == 8 || g == 9, "gravel first: {g}");
        checked_columns += (s == SAND as u8 && g == GRAVEL as u8) as i32;
    }
    assert!(ruled_columns > 5000 && checked_columns > ruled_columns / 2, "{checked_columns} of {ruled_columns}");
    // the biome without rules keeps its own grass
    assert!(peak_columns(&none).any(|(b, x, z)| top_block(b, x, z) == 2));
    assert!(!peak_columns(&none).any(|(b, x, z)| top_block(b, x, z) == SAND as u8));
}

#[test]
fn surface_rules_read_altitude() {
    let mut high = SurfaceRule::new(1, 1);
    high.min_y = Some(95);
    let a = ruled(vec![high]);
    let (mut high_stone, mut high_other, mut low_stone, mut low) = (0, 0, 0, 0);
    for (b, x, z) in peak_columns(&a) {
        let (s, t) = (surface_of(b, x, z), top_block(b, x, z));
        if s >= 95 {
            high_stone += (t == 1) as i32;
            high_other += (t != 1) as i32;
        } else if s > 66 {
            low += 1;
            low_stone += (t == 1) as i32;
        }
    }
    // (a few low columns are bare stone anyway: the depth noise leaves them without a surface layer)
    assert!(high_stone > 200 && high_other == 0 && low > 1000 && low_stone * 50 < low, "{high_stone} {high_other} {low_stone} of {low}");
}

#[test]
fn surface_rules_read_slope() {
    let mut steep = SurfaceRule::new(GRAVEL, GRAVEL);
    steep.min_slope = Some(2.0);
    let a = ruled(vec![steep]);
    let (mut agree, mut seen) = (0, 0);
    for c in a.chunks.iter() {
        let h = |x: i32, z: i32| surface_of(&c.3, x as usize, z as usize);
        for x in 1..15i32 {
            for z in 1..15i32 {
                let slope = ((h(x + 1, z) - h(x - 1, z)).abs().max((h(x, z + 1) - h(x, z - 1)).abs()) as f32) / 2.0;
                if c.4[(x | z << 4) as usize] != PEAKS {
                    continue;
                }
                let t = top_block(&c.3, x as usize, z as usize);
                seen += 1;
                if slope >= 2.0 {
                    // (a column the depth noise leaves bare is stone whatever the rule says)
                    assert!(t == GRAVEL as u8 || t == 1, "slope {slope} at {x},{z}: {t}");
                    agree += 1;
                } else {
                    assert_ne!(t, GRAVEL as u8, "slope {slope} at {x},{z}");
                }
            }
        }
    }
    assert!(agree > 100 && seen - agree > 100, "{agree} of {seen} columns are steep");
}

#[test]
fn surface_rules_read_the_depth_under_the_sea() {
    let mut floor = SurfaceRule::new(CLAY, CLAY);
    floor.min_depth = Some(1);
    let a = ruled(vec![floor]);
    let (mut clay, mut wet, mut wrong) = (0, 0, 0);
    for (b, x, z) in peak_columns(&a) {
        let (s, t) = (surface_of(b, x, z), top_block(b, x, z));
        if s <= 62 {
            wet += 1;
            clay += (t == CLAY as u8) as i32;
        } else if t == CLAY as u8 {
            wrong += 1;
        }
    }
    assert!(wet > 20 && clay * 10 > wet * 9 && wrong == 0, "clay {clay} of {wet}, wrong {wrong}");
}

#[test]
fn surface_rules_read_a_noise_threshold() {
    let mut r = SurfaceRule::new(SAND, SAND);
    r.noise = Some(RuleNoise { scale: 48.0, octaves: 2, threshold: 0.0, above: true });
    let a = ruled(vec![r]);
    let (mut sand, mut grass, mut pairs, mut same) = (0, 0, 0, 0);
    for (b, x, z) in peak_columns(&a) {
        let (t, tr) = (top_block(b, x, z), top_block(b, x + 1, z));
        sand += (t == SAND as u8) as i32;
        grass += (t == 2) as i32;
        pairs += 1;
        same += (t == tr) as i32;
    }
    // about half of the land and in patches (neighbours agree far more often than chance)
    assert!(sand > 1000 && grass > 1000, "sand {sand} grass {grass}");
    assert!(same as f64 > pairs as f64 * 0.9, "{same} of {pairs} neighbours agree");
}

#[test]
fn surface_rules_draw_nothing_from_the_generator_random() {
    let one = |rules| {
        let mut cfg = config(WEIGHT, Some(BiomeShaping { ridged: Some(NoiseTerm::new(128.0, 40.0, 3)), ..Default::default() }));
        cfg.band_biomes[0].surface_rules = rules;
        let cfg = checked(cfg);
        big(move || {
            let mut g = generator(&cfg);
            (-6..6).flat_map(|cz| (-6..6).map(move |cx| (cx, cz))).map(|(cx, cz)| g.generate(cx, cz)).map(|r| (r.random_after, r.blocks.len())).collect::<Vec<_>>()
        })
    };
    assert!(one(vec![]) == one(vec![SurfaceRule::new(SAND, 3)]));
}
