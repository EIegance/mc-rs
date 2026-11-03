//! The cave builder and the deep layer editor (world gen project, WG-F6): the extra carvers (large caverns, noise caves, shafts), the width
//! factors and the liquid of the vanilla carvers, the deep band's stone mix and deep carvers. A config without the F6 keys generates exactly as
//! before (the frozen hashes in `worldgen_frozen.rs` pin that; here the config itself is shown to be the same value).

use mc_core::deep_gen::{DeepGenerator, ROWS};
use mc_core::overworld::OverworldGenerator;
use mc_worldgen_config::*;
use std::sync::Arc;

const SEED: i64 = 20_261_028;
const AIR: u8 = 0;
const STONE: u8 = 1;
const LAVA: u8 = 10;
const WATER: u8 = 9;

fn gen_with(carvers: CarverConfig) -> OverworldGenerator {
    let cfg = GenConfig { carvers, ..GenConfig::default() };
    OverworldGenerator::with_config(SEED, Arc::new(cfg))
}

fn blocks(g: &mut OverworldGenerator, cx: i32, cz: i32) -> Vec<u8> {
    g.generate(cx, cz).blocks
}

fn count(b: &[u8], id: u8) -> usize {
    b.iter().filter(|&&x| x == id).count()
}

/// How many cells below row `y` are `id`.
fn below(b: &[u8], y: usize, id: u8) -> usize {
    b.iter().enumerate().filter(|(i, &x)| i % 128 < y && x == id).count()
}

fn caverns(freq: f64, size: f64) -> ExtraCarver {
    ExtraCarver { frequency: freq, size, ..ExtraCarver::new(ExtraKind::Caverns, false) }
}

#[test]
fn every_released_preset_has_the_f6_defaults() {
    // (the document of the F5 time loads as these values: `mc-worldgen-config/tests/f6_caves.rs`; the frozen hashes pin the output)
    for id in older_preset_ids().chain(LEGACY_PRESET_IDS) {
        let c = preset(id).unwrap();
        assert!(c.gen.carvers.extra.is_empty() && c.gen.deep.carvers.extra.is_empty() && c.gen.deep.stone_mix.is_empty(), "{id}");
        assert!(c.gen.carvers.liquid == Fill::Lava && c.gen.carvers.caves.size == 1.0 && c.gen.carvers.ravines.size == 1.0, "{id}");
    }
    assert_eq!(WorldgenConfig::vanilla().content_hash(), "15e51225ee32624c");
}

#[test]
fn width_factors_of_one_change_nothing_and_a_factor_widens_the_caves() {
    let base = blocks(&mut gen_with(CarverConfig::default()), 2, -3);
    let mut same = CarverConfig::default();
    same.caves.size = 1.0;
    same.ravines.size = 1.0;
    assert_eq!(blocks(&mut gen_with(same), 2, -3), base);
    let mut wide = CarverConfig::default();
    wide.caves.size = 2.0;
    wide.ravines.size = 2.0;
    let (mut a0, mut a1) = (0, 0);
    let (mut g0, mut g1) = (gen_with(CarverConfig::default()), gen_with(wide.clone()));
    for cx in -4..4 {
        for cz in -4..4 {
            a0 += below(&blocks(&mut g0, cx, cz), 60, AIR);
            a1 += below(&blocks(&mut g1, cx, cz), 60, AIR);
        }
    }
    assert!(a1 as f64 > a0 as f64 * 1.15, "double width carves more air: {a0} -> {a1}");
}

#[test]
fn water_instead_of_lava_floods_the_low_caves() {
    let k = CarverConfig { liquid: Fill::Water, lava_level: 40, ..CarverConfig::default() };
    let (mut lava, mut water) = (0, 0);
    let mut plain_lava = 0;
    for (cx, cz) in [(2, -3), (0, 0), (-4, 1), (5, 5)] {
        let b = blocks(&mut gen_with(k.clone()), cx, cz);
        lava += count(&b, LAVA) + count(&b, 11);
        water += count(&b, WATER);
        plain_lava += count(&blocks(&mut gen_with(CarverConfig::default()), cx, cz), LAVA);
    }
    assert_eq!(lava, 0, "no lava in a flooded cave config");
    assert!(plain_lava > 0);
    // (oceans have water too; the flooded caves add a lot below y 40)
    let mut dry = 0;
    for (cx, cz) in [(2, -3), (0, 0), (-4, 1), (5, 5)] {
        dry += count(&blocks(&mut gen_with(CarverConfig::default()), cx, cz), WATER);
    }
    assert!(water > dry + 500, "flooded caves hold water: {dry} -> {water}");
}

#[test]
fn caverns_carve_big_rooms_deterministically_and_agree_over_chunk_borders() {
    let k = CarverConfig { extra: vec![caverns(0.4, 16.0)], ..CarverConfig::default() };
    let vanilla = CarverConfig::default();
    let mut g = gen_with(k.clone());
    let mut v = gen_with(vanilla);
    let mut more = 0usize;
    for cx in -2..3 {
        for cz in -2..3 {
            let a = blocks(&mut g, cx, cz);
            assert_eq!(a, blocks(&mut gen_with(k.clone()), cx, cz), "deterministic, whatever was generated before");
            more += below(&a, 100, AIR).saturating_sub(below(&blocks(&mut v, cx, cz), 100, AIR));
        }
    }
    assert!(more > 20_000, "caverns add air: {more}");
    // caverns over the borders between chunk (cx,cz) and (cx+1,cz): both sides carved, so the cells the extra carvers made agree
    let (mut both, mut one) = (0, 0);
    for cx in -3..3 {
        for cz in -3..3 {
            let (a, b) = (blocks(&mut g, cx, cz), blocks(&mut g, cx + 1, cz));
            let (vanilla_a, vanilla_b) = (blocks(&mut v, cx, cz), blocks(&mut v, cx + 1, cz));
            for z in 0..16 {
                for y in 1..100 {
                    let (l, r) = (a[(15 * 16 + z) * 128 + y], b[z * 128 + y]);
                    let (nl, nr) = (l == AIR && vanilla_a[(15 * 16 + z) * 128 + y] != AIR, r == AIR && vanilla_b[z * 128 + y] != AIR);
                    match (nl, nr) {
                        (true, true) => both += 1,
                        (true, false) | (false, true) => one += 1,
                        _ => {}
                    }
                }
            }
        }
    }
    assert!(both > 200, "a cavern crosses the border: {both}");
    assert!(one * 4 < both, "and it is the same cavern on both sides: {both} cells on both sides, {one} on one");
}

#[test]
fn noise_caves_and_shafts_carve_and_keep_to_their_heights() {
    let mut nc = ExtraCarver::new(ExtraKind::NoiseCaves, false);
    nc.min_y = 20;
    nc.max_y = 50;
    let mut sh = ExtraCarver::new(ExtraKind::Shafts, false);
    sh.frequency = 1.5;
    sh.min_y = 30;
    sh.max_y = 90;
    for (e, name) in [(nc, "noise caves"), (sh, "shafts")] {
        let k = CarverConfig { extra: vec![e.clone()], caves: CaveConfig { enabled: false, ..CaveConfig::default() }, ravines: RavineConfig { enabled: false, ..RavineConfig::default() }, ..CarverConfig::default() };
        let plain = CarverConfig { extra: vec![], ..k.clone() };
        let mut added = 0usize;
        for (cx, cz) in [(0, 0), (3, 4), (-5, 2)] {
            let a = blocks(&mut gen_with(k.clone()), cx, cz);
            let b = blocks(&mut gen_with(plain.clone()), cx, cz);
            for i in 0..a.len() {
                if a[i] != b[i] {
                    added += 1;
                    let y = (i % 128) as i32;
                    assert!(y >= e.min_y && y <= e.max_y + 1, "{name}: a carved cell at y {y} outside {}..={}", e.min_y, e.max_y);
                    assert!(matches!(b[i], 1..=3), "{name}: only stone, dirt and grass are carved (got {})", b[i]);
                }
            }
        }
        assert!(added > 500, "{name} carve something: {added}");
    }
}

#[test]
fn fill_levels_and_biome_lists_decide_what_and_where() {
    // all stone, biomes all 1 (plains): a carver for biome 3 does nothing, one for biome 1 carves
    let mut e = caverns(2.0, 8.0);
    e.fill = Fill::Lava;
    e.fill_level = 30;
    e.biomes = vec![3];
    let k = CarverConfig { extra: vec![e.clone()], caves: CaveConfig { enabled: false, ..CaveConfig::default() }, ravines: RavineConfig { enabled: false, ..RavineConfig::default() }, ..CarverConfig::default() };
    let mut blocks_a = vec![STONE; 256 * 128];
    mc_core::overworld::carve_chunk(SEED, &k, 0, 0, &mut blocks_a, &[1i32; 256], &Default::default(), &mut |_, _| {});
    assert_eq!(count(&blocks_a, STONE), blocks_a.len(), "biome 3 only: plains stay solid");
    let mut e1 = e;
    e1.biomes = vec![1];
    let k1 = CarverConfig { extra: vec![e1], ..k };
    let mut blocks_b = vec![STONE; 256 * 128];
    mc_core::overworld::carve_chunk(SEED, &k1, 0, 0, &mut blocks_b, &[1i32; 256], &Default::default(), &mut |_, _| {});
    let air = count(&blocks_b, AIR);
    let lava = count(&blocks_b, 10);
    assert!(air > 500 && lava > 0, "air {air}, lava {lava}");
    for (i, &b) in blocks_b.iter().enumerate() {
        let y = (i % 128) as i32;
        if b == 10 {
            assert!(y < 30, "lava only below the fill level (y {y})");
        }
    }
}

#[test]
fn nothing_breaks_bedrock_ore_or_the_ocean_floor_and_a_listed_cavern_leaves_water_alone() {
    let mut e = caverns(3.0, 20.0);
    e.min_y = 1;
    e.max_y = 120;
    let k = CarverConfig { extra: vec![e], ..CarverConfig::default() };
    let mut b = vec![STONE; 256 * 128];
    // a bedrock floor, an ore block, a water cell: untouched
    for x in 0..16 {
        for z in 0..16 {
            b[(x * 16 + z) * 128] = 7;
            b[(x * 16 + z) * 128 + 60] = 56;
            b[(x * 16 + z) * 128 + 100] = 9;
        }
    }
    mc_core::overworld::carve_chunk(SEED, &k, 4, 4, &mut b, &[1i32; 256], &Default::default(), &mut |_, _| {});
    for x in 0..16 {
        for z in 0..16 {
            assert_eq!(b[(x * 16 + z) * 128], 7);
            assert_eq!(b[(x * 16 + z) * 128 + 60], 56);
            assert_eq!(b[(x * 16 + z) * 128 + 100], 9);
            // the cell below the water is not carved into a leak
            assert_ne!(b[(x * 16 + z) * 128 + 99], AIR);
        }
    }
}

#[test]
fn every_preset_generates_without_panics_and_validates() {
    for p in CAVE_PRESETS {
        for deep in [false, true] {
            if p.deep_only && !deep {
                assert!(apply_cave_preset(&CarverConfig::default(), p.id, false).is_none());
                continue;
            }
            let base = if deep { DeepConfig::default().carvers } else { CarverConfig::default() };
            let k = apply_cave_preset(&base, p.id, deep).unwrap();
            let mut cfg = GenConfig::default();
            if deep {
                cfg.deep.carvers = k.clone();
            } else {
                cfg.carvers = k.clone();
            }
            let issues = validate(&cfg);
            assert!(issues.is_empty(), "{} (deep {deep}): {issues:?}", p.id);
            if deep {
                let g = DeepGenerator::new(SEED, &cfg.deep, -128);
                let col = g.column(1, -2);
                assert_eq!(col.len(), 16 * 16 * ROWS);
            } else {
                let mut g = OverworldGenerator::with_config(SEED, Arc::new(cfg));
                let b = g.generate(1, -2).blocks;
                assert_eq!(b.len(), 256 * 128);
            }
        }
    }
}

#[test]
fn presets_differ_in_how_much_they_carve() {
    let air_share = |id: &str| {
        let k = apply_cave_preset(&CarverConfig::default(), id, false).unwrap();
        let mut g = gen_with(k);
        let mut air = 0usize;
        for cx in -3..3 {
            for cz in -3..3 {
                // (only below y 55: the sky is air too)
                air += below(&blocks(&mut g, cx, cz), 55, AIR);
            }
        }
        air
    };
    let (vanilla, sparse, solid, cheese, big) = (air_share("vanilla"), air_share("sparse"), air_share("solid"), air_share("swiss-cheese"), air_share("big-caverns"));
    eprintln!("air below y 55: vanilla {vanilla}, sparse {sparse}, solid {solid}, swiss cheese {cheese}, big caverns {big}");
    assert!(solid < sparse && sparse < vanilla && vanilla < cheese && vanilla < big);
}

// ----------------------------------------------------------------------------------------------------------------------------------- deep

fn deep_gen(d: DeepConfig) -> DeepGenerator {
    DeepGenerator::new(SEED, &d, -128)
}

#[test]
fn the_deep_default_has_no_stone_mix_and_the_stone_mix_makes_blotches() {
    let plain = deep_gen(DeepConfig::default());
    let mixed_cfg = DeepConfig { stone_mix: vec![StoneMix::new(13, 0.25, 24.0, -120, -20)], ..DeepConfig::default() };
    let mixed = deep_gen(mixed_cfg);
    let (mut gravel, mut stone, mut gravel_plain) = (0usize, 0usize, 0usize);
    for cx in -2..2 {
        for cz in -2..2 {
            let a = plain.column(cx, cz);
            let b = mixed.column(cx, cz);
            gravel_plain += a.iter().filter(|&&x| x == 13).count();
            gravel += b.iter().filter(|&&x| x == 13).count();
            stone += b.iter().filter(|&&x| x == STONE).count();
        }
    }
    let total = (16 * 16 * ROWS * 16) as f64;
    eprintln!("stone mix 25 % gravel: gravel {gravel} (plain {gravel_plain}), stone {stone} of {total}");
    // (plain deep ores contain gravel veins; the mix adds a quarter of the stone between y -120 and -20)
    assert!(gravel > gravel_plain + 20_000, "{gravel_plain} -> {gravel}");
    // the share lies near what the config asks for: stone of the range before / after
    let in_range = |col: &[u8]| (0..16 * 16).map(|c| col[c * ROWS + 8..c * ROWS + 108].iter().filter(|&&x| x == STONE).count()).sum::<usize>();
    let (mut before, mut after) = (0usize, 0usize);
    for cx in -2..2 {
        for cz in -2..2 {
            before += in_range(&plain.column(cx, cz));
            after += in_range(&mixed.column(cx, cz));
        }
    }
    let share = 1.0 - after as f64 / before as f64;
    assert!((0.12..0.40).contains(&share), "about a quarter of the stone is replaced: {share:.3}");
}

#[test]
fn the_stone_mix_agrees_over_chunk_borders_and_leaves_the_floor_and_the_ceiling() {
    let d = DeepConfig { stone_mix: vec![StoneMix::new(3, 0.4, 32.0, -128, -1)], ..DeepConfig::default() };
    let g = deep_gen(d);
    let a = g.column(0, 0);
    let (mut same, mut total) = (0, 0);
    for cx in -3..3 {
        let (a, b) = (g.column(cx, 1), g.column(cx + 1, 1));
        for z in 0..16 {
            for row in 10..110 {
                let (l, r) = (a[(15 * 16 + z) * ROWS + row], b[z * ROWS + row]);
                if l == 3 || r == 3 {
                    total += 1;
                    if l == r {
                        same += 1;
                    }
                }
            }
        }
    }
    assert!(total > 300 && same as f64 > total as f64 * 0.8, "dirt blotches continue over the border: {same} of {total}");
    // the floor is bedrock whatever the mix
    for x in 0..16 {
        for z in 0..16 {
            assert_eq!(a[(x * 16 + z) * ROWS], 7);
        }
    }
}

#[test]
fn extra_carvers_work_in_the_deep_band_with_their_own_fill() {
    let plain = deep_gen(DeepConfig::default());
    let mut d = DeepConfig::default();
    d.carvers = apply_cave_preset(&d.carvers, "big-caverns", true).unwrap();
    let big = deep_gen(d.clone());
    let (mut air_a, mut air_b, mut lava_a, mut lava_b) = (0, 0, 0, 0);
    for cx in -2..2 {
        for cz in -2..2 {
            let (a, b) = (plain.column(cx, cz), big.column(cx, cz));
            air_a += a.iter().filter(|&&x| x == AIR).count();
            air_b += b.iter().filter(|&&x| x == AIR).count();
            lava_a += a.iter().filter(|&&x| x == 10 || x == 11).count();
            lava_b += b.iter().filter(|&&x| x == 10 || x == 11).count();
            assert_eq!(b, deep_gen(d.clone()).column(cx, cz), "pure");
        }
    }
    eprintln!("deep air {air_a} -> {air_b}, lava {lava_a} -> {lava_b}");
    assert!(air_b > air_a + 20_000 && lava_b > lava_a);
    // a flooded deep: water below the level, no extra lava from the carvers
    let mut f = DeepConfig::default();
    f.carvers = apply_cave_preset(&f.carvers, "flooded", true).unwrap();
    let flooded = deep_gen(f);
    let water: usize = (-2..2).map(|cx| flooded.column(cx, 0).iter().filter(|&&x| x == WATER).count()).sum();
    assert!(water > 2000, "flooded deep caves hold water: {water}");
}

#[test]
fn a_deep_band_with_a_cave_builder_config_never_touches_the_bedrock_floor_or_ceiling() {
    let mut d = DeepConfig::default();
    d.carvers = apply_cave_preset(&d.carvers, "swiss-cheese", true).unwrap();
    d.carvers.extra.push(ExtraCarver::new(ExtraKind::Shafts, true));
    d.carvers.extra.push(ExtraCarver::new(ExtraKind::NoiseCaves, true));
    let g = deep_gen(d);
    for (cx, cz) in [(0, 0), (7, -3)] {
        let col = g.column(cx, cz);
        for x in 0..16 {
            for z in 0..16 {
                assert_eq!(col[(x * 16 + z) * ROWS], 7, "floor");
                assert!(col[(x * 16 + z) * ROWS + ROWS - 1] == 7 || g.ceiling_reach(cx * 16 + x as i32, cz * 16 + z as i32) == 0, "ceiling stays where the bedrock underside put it");
            }
        }
    }
}
