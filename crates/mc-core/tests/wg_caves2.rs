//! More cave types (world gen project, WG-CAVES2) through the public generators: the deep presets, the surface rules and band biomes of the deep
//! carvers, and what a heavy deep config costs. The carvers themselves are tested in `overworld/extra_carvers.rs`.

use mc_core::deep_gen::{DeepGenerator, ROWS};
use mc_core::overworld::OverworldGenerator;
use mc_worldgen_config::*;
use std::sync::Arc;
#[path = "support/cpu_time.rs"]
mod cpu_time;
use cpu_time::cpu_ns;

const SEED: i64 = 20_261_029;
const AIR: u8 = 0;
const BEDROCK: u8 = 7;

fn deep_with(extra: Vec<ExtraCarver>) -> DeepConfig {
    let mut d = DeepConfig::default();
    d.carvers.extra = extra;
    d
}

fn count(col: &[u8], id: u8) -> usize {
    col.iter().filter(|&&b| b == id).count()
}

#[test]
fn the_three_deep_presets_hollow_the_deep_band_and_keep_its_floor_and_ceiling() {
    let plain = DeepGenerator::new(SEED, &DeepConfig::default(), -128);
    for id in ["deep-cheese-noodles", "deep-crystal-halls", "deep-lava-lakes"] {
        let mut d = DeepConfig::default();
        d.carvers = apply_cave_preset(&d.carvers, id, true).unwrap();
        let g = DeepGenerator::new(SEED, &d, -128);
        let (mut a0, mut a1, mut special) = (0, 0, 0);
        for cx in -2..2 {
            for cz in -2..2 {
                let (p, c) = (plain.column(cx, cz), g.column(cx, cz));
                assert_eq!(c, DeepGenerator::new(SEED, &d, -128).column(cx, cz), "{id}: pure");
                a0 += count(&p, AIR);
                a1 += count(&c, AIR);
                special += count(&c, 13) + count(&c, 49) + count(&c, 89) + count(&c, 87);
                for x in 0..16 {
                    for z in 0..16 {
                        assert_eq!(c[(x * 16 + z) * ROWS], BEDROCK, "{id}: floor");
                        assert_eq!(c[(x * 16 + z) * ROWS + ROWS - 1], p[(x * 16 + z) * ROWS + ROWS - 1], "{id}: the ceiling is the plain one");
                    }
                }
            }
        }
        eprintln!("{id}: air {a0} -> {a1}, rule / shell blocks {special}");
        assert!(a1 > a0 + 5000, "{id} hollows the deep band: {a0} -> {a1}");
        assert!(special > 200, "{id} places its blocks: {special}");
    }
}

#[test]
fn the_deep_carvers_run_even_when_the_vanilla_caves_and_ravines_are_off() {
    let mut d = deep_with(vec![ExtraCarver::new(ExtraKind::Cheese, true)]);
    d.carvers.caves.enabled = false;
    d.carvers.ravines.enabled = false;
    let off = DeepGenerator::new(SEED, &DeepConfig { carvers: CarverConfig { extra: Vec::new(), ..d.carvers.clone() }, ..d.clone() }, -128);
    let on = DeepGenerator::new(SEED, &d, -128);
    let (mut a, mut b) = (0, 0);
    for cx in -3..3 {
        a += count(&off.column(cx, 0), AIR);
        b += count(&on.column(cx, 0), AIR);
    }
    assert!(b > a + 1000, "{a} -> {b}");
}

#[test]
fn a_carver_that_names_a_band_biome_gives_the_chunk_biome_cells_on_the_surface_and_in_the_deep() {
    let mut cfg = GenConfig::default();
    let mut surface = ExtraCarver::new(ExtraKind::Cheese, false);
    surface.band_biome = Some(40);
    cfg.carvers.extra = vec![surface];
    let mut deep = ExtraCarver::new(ExtraKind::Cheese, true);
    deep.band_biome = Some(41);
    cfg.deep.carvers.extra = vec![deep];
    let mut g = OverworldGenerator::with_config(SEED, Arc::new(cfg.clone()));
    let mut seen = (false, false);
    for (cx, cz) in [(0, 0), (3, -2), (-4, 1)] {
        let raw = g.generate(cx, cz);
        let cells = raw.bands.expect("cells");
        assert!(cells.cell_count() > 0);
        for (sy, palette) in cells.sections() {
            for &id in palette.iter().filter(|&&i| i != mc_core::band_cells::NO_CELL) {
                if sy < 0 {
                    assert_eq!(id, 41, "deep cells carry the deep carver's biome");
                    seen.1 = true;
                } else {
                    assert_eq!(id, 40, "surface cells carry the surface carver's biome");
                    seen.0 = true;
                }
            }
        }
    }
    assert!(seen.0 && seen.1, "surface {} deep {}", seen.0, seen.1);
    // a config that names none has no cells at all
    cfg.carvers.extra[0].band_biome = None;
    cfg.deep.carvers.extra[0].band_biome = None;
    let mut g = OverworldGenerator::with_config(SEED, Arc::new(cfg));
    assert!(g.generate(0, 0).bands.is_none());
}

#[test]
fn the_deep_generators_tags_are_the_cells_its_carver_hollows() {
    let mut e = ExtraCarver::new(ExtraKind::Cheese, true);
    e.band_biome = Some(42);
    let d = deep_with(vec![e]);
    let g = DeepGenerator::new(SEED, &d, -128);
    let plain = DeepGenerator::new(SEED, &deep_with(Vec::new()), -128);
    let tags = g.cell_tags(1, 1).expect("tags");
    assert!(tags.count() > 50);
    assert!(plain.cell_tags(1, 1).is_none());
    // the tagged cells hold (at the least) 4 air blocks of the column made with the carver
    let col = g.column(1, 1);
    let mut checked = 0;
    for cy in 0..32i32 {
        for cz in 0..4i32 {
            for cx in 0..4i32 {
                // (the tags count rows from y -128: cell row `cy` is rows cy*4 ..)
                if tags.get(cx * 4, cy * 4, cz * 4) != Some(42) {
                    continue;
                }
                checked += 1;
                let mut air = 0;
                for dy in 0..4 {
                    for dz in 0..4 {
                        for dx in 0..4 {
                            air += usize::from(col[((cx * 4 + dx) as usize * 16 + (cz * 4 + dz) as usize) * ROWS + (cy * 4 + dy) as usize] != 1);
                        }
                    }
                }
                assert!(air >= 4, "cell {cx},{cy},{cz}");
            }
        }
    }
    assert!(checked > 50);
}

/// Everything at once in the deep band: the cost per chunk (budget: `docs/extensions/worldgen/PLAN.md` section 7, 1.5 ms for a deep column with
/// extras; a heavy config may cost several times that). Printed, and a loose limit so that a regression shows.
#[test]
fn a_heavy_deep_config_costs_a_few_milliseconds_per_chunk() {
    let rules = vec![CaveRule::new(13, CaveFace::Floor, 0.4, 1, 126), CaveRule::new(89, CaveFace::Ceiling, 0.05, 1, 126)];
    let mut heavy = Vec::new();
    for kind in [ExtraKind::Cheese, ExtraKind::Noodles, ExtraKind::Sheets, ExtraKind::Tubes, ExtraKind::Rifts, ExtraKind::Geode, ExtraKind::Recipe, ExtraKind::FluidZone] {
        let mut e = ExtraCarver::new(kind, true);
        e.rules = rules.clone();
        e.band_biome = Some(40);
        heavy.push(e);
    }
    let mut d = deep_with(heavy);
    d.stone_mix = vec![StoneMix::new(13, 0.25, 24.0, -120, -20), StoneMix::new(3, 0.15, 40.0, -100, -10)];
    let mut cfg = WorldgenConfig::vanilla();
    cfg.gen.band_biomes.push(BandBiome::frozen_peaks());
    cfg.gen.band_biomes[0].id = 40;
    cfg.gen.band_biomes[0].decorator.biome = 40;
    cfg.gen.deep = d.clone();
    assert!(cfg.validate().is_empty(), "{:?}", cfg.validate());
    let one = |extra: Vec<ExtraCarver>| {
        let g = DeepGenerator::new(SEED, &deep_with(extra), -128);
        let t = cpu_ns();
        let mut n = 0;
        for cx in -3..3 {
            for cz in -3..3 {
                n += count(&g.column(cx, cz), AIR);
            }
        }
        std::hint::black_box(n);
        (cpu_ns() - t) / 1.0e6 / 36.0
    };
    let g = DeepGenerator::new(SEED, &d, -128);
    let t = cpu_ns();
    let mut air = 0;
    for cx in -3..3 {
        for cz in -3..3 {
            air += count(&g.column(cx, cz), AIR);
            std::hint::black_box(g.cell_tags(cx, cz));
        }
    }
    let ms = (cpu_ns() - t) / 1.0e6 / 36.0;
    let base = one(Vec::new());
    eprintln!("heavy deep config (8 new kinds, rules, tags, 2 mixes): {ms:.2} ms per chunk (column + tags); default deep column {base:.2} ms; air {air}");
    for kind in [ExtraKind::Cheese, ExtraKind::Noodles, ExtraKind::Sheets, ExtraKind::Tubes, ExtraKind::Rifts, ExtraKind::Geode, ExtraKind::Recipe] {
        eprintln!("  {:?} alone: {:.2} ms per chunk", kind, one(vec![ExtraCarver::new(kind, true)]));
    }
    assert!(ms < 60.0, "a heavy deep config costs {ms} ms per chunk");
}
