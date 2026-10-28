//! Custom surface biomes and their placement (world gen project, WG-F1): weighted rows of `BiomeInit`, rare variants and sub-biome rules;
//! the vanilla config places nothing; the server generates, populates and spawns with a custom biome as the column biome.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::biome_source::BiomeSource;
use mc_core::overworld::OverworldGenerator;
use mc_core::world::{ChunkSource, World};
use mc_worldgen_config::{BandBiome, BiomeColors, BiomeKind, BiomePlacement, Climate, GenConfig, RareVariant, SpawnEntry, SubBiomeRule};
use std::collections::HashMap;
use std::sync::Arc;

const SEED: i64 = 20261028;
const CRYSTAL: i32 = 40;
const ISLE: i32 = 41;
const MEADOW: i32 = 42;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

/// A surface biome definition: warm, wet, its own heights, blocks, trees and animals.
fn biome(id: i32, name: &str, base: f32, var: f32, top: i32, filler: i32) -> BandBiome {
    let mut b = BandBiome::frozen_peaks();
    b.name = name.into();
    b.id = id;
    b.title = name.replace('_', " ");
    b.kind = BiomeKind::Forest;
    b.temperature = 0.7;
    b.rainfall = 0.8;
    b.snowy = false;
    b.rainy = true;
    b.top_block = top;
    b.filler_block = filler;
    b.colors = BiomeColors { grass: 0x33CC99, foliage: 0x22AA77, water: 0x3F76E4, sky: 0x78A7FF };
    b.decorator.biome = id;
    b.decorator.kind = BiomeKind::Forest;
    b.decorator.tree_attempts = 4.0;
    b.decorator.grass_attempts = 3.0;
    b.decorator.flower_attempts = 1.0;
    b.spawns.creatures = vec![SpawnEntry::new("Pig", 10, 2, 3), SpawnEntry::new("Chicken", 5, 1, 2)];
    b.spawns.monsters = vec![SpawnEntry::new("Zombie", 10, 2, 2)];
    b.base_height = Some(base);
    b.height_variation = Some(var);
    b
}

fn with_crystal(weight: f64, climate: Climate) -> GenConfig {
    let mut c = GenConfig::default();
    c.band_biomes.push(biome(CRYSTAL, "crystal_forest", 0.35, 0.9, 12, 24));
    c.layers.placements.push(BiomePlacement { biome: CRYSTAL, climate, weight });
    c
}

/// Cells per biome id of a square of noise-biome cells (1 cell = 4 blocks).
fn counts(cfg: &GenConfig, seed: i64, side: i32) -> HashMap<i32, usize> {
    let mut src = BiomeSource::with_gen_config(seed, cfg);
    let mut m = HashMap::new();
    for strip in 0..side / 100 {
        for id in src.get_noise_biomes(-side / 2, -side / 2 + strip * 100, side, 100) {
            *m.entry(id).or_insert(0) += 1;
        }
    }
    m
}

fn share(m: &HashMap<i32, usize>, id: i32) -> f64 {
    let total: usize = m.values().sum();
    m.get(&id).copied().unwrap_or(0) as f64 / total as f64
}

#[test]
fn the_vanilla_config_places_nothing() {
    let cfg = GenConfig::default();
    assert!(!cfg.layers.has_custom_placement());
    let mut a = BiomeSource::with_gen_config(SEED, &cfg);
    let mut b = BiomeSource::new(SEED, WorldGeneratorType::Default);
    for (x, z) in [(0, 0), (-700, 300), (4000, -2500)] {
        assert_eq!(a.get_biomes(x, z, 64, 64), b.get_biomes(x, z, 64, 64));
        assert_eq!(a.get_noise_biomes(x / 4, z / 4, 64, 64), b.get_noise_biomes(x / 4, z / 4, 64, 64));
    }
    // a placement with no weight or a config whose lists are empty draws the same stream as vanilla
    let mut zero = with_crystal(0.0, Climate::Any);
    zero.layers.placements[0].weight = 0.0;
    let mut c = BiomeSource::with_gen_config(SEED, &zero);
    assert_eq!(c.get_noise_biomes(-300, -300, 200, 200), BiomeSource::new(SEED, WorldGeneratorType::Default).get_noise_biomes(-300, -300, 200, 200));
}

#[test]
fn placement_is_deterministic_and_does_not_depend_on_the_window() {
    let mut cfg = with_crystal(3.0, Climate::Any);
    cfg.band_biomes.push(biome(ISLE, "volcano_isle", 0.2, 0.5, 2, 2));
    cfg.band_biomes.push(biome(MEADOW, "meadow", 0.15, 0.2, 2, 3));
    cfg.layers.rare_variants.push(RareVariant { biome: ISLE, odds: 6.0, parents: vec![0], neighbours: vec![], min_size: 1, shore: Some(16) });
    cfg.layers.sub_biomes.push(SubBiomeRule { parent: 1, biome: MEADOW, odds: 2.0 });
    assert!(mc_worldgen_config::validate(&cfg).is_empty(), "{:?}", mc_worldgen_config::validate(&cfg));
    let mut a = BiomeSource::with_gen_config(SEED, &cfg);
    let mut b = BiomeSource::with_gen_config(SEED, &cfg);
    let whole = a.get_biomes(-512, -512, 1024, 1024);
    assert_eq!(whole, b.get_biomes(-512, -512, 1024, 1024), "same config, same seed, same biomes");
    for (x, z, w, h) in [(-33, 17, 16, 16), (100, -400, 64, 3), (-512, -512, 1, 1), (300, 300, 200, 200), (-17, -500, 16, 16)] {
        let part = b.get_biomes(x, z, w, h);
        for j in 0..h {
            for i in 0..w {
                assert_eq!(part[(i + j * w) as usize], whole[((x + 512 + i) + (z + 512 + j) * 1024) as usize], "({x},{z}) {w}x{h} at {i},{j}");
            }
        }
    }
    // another seed is another map
    let mut other = BiomeSource::with_gen_config(SEED + 1, &cfg);
    assert_ne!(other.get_biomes(-512, -512, 1024, 1024), whole);
    let ids: std::collections::BTreeSet<i32> = whole.iter().copied().collect();
    assert!(ids.contains(&CRYSTAL), "{ids:?}");
}

#[test]
fn a_custom_biome_appears_at_about_its_configured_weight() {
    // 7 vanilla rows of weight 1 and the custom one: the custom biome's pick chance is w / (7 + w)
    let side = 4000; // 16 000 x 16 000 blocks
    let base = counts(&GenConfig::default(), SEED, side);
    let land: f64 = base.iter().filter(|(&id, _)| ![0, 7, 10, 11, 14, 15, 16].contains(&id)).map(|(_, &n)| n as f64).sum();
    assert!(base.get(&CRYSTAL).is_none());
    for (weight, climate) in [(1.0, Climate::Temperate), (7.0, Climate::Temperate), (21.0, Climate::Temperate)] {
        let m = counts(&with_crystal(weight, climate), SEED, side);
        let got = m.get(&CRYSTAL).copied().unwrap_or(0) as f64;
        let land_now: f64 = m.iter().filter(|(&id, _)| ![0, 7, 10, 11, 14, 15, 16].contains(&id)).map(|(_, &n)| n as f64).sum();
        // the share of the temperate land the pick fills: 4/5 of the land cells are temperate (1 in 5 is snowy), the cold ones never pick it
        let expect = weight / (7.0 + weight);
        let temperate = land_now * 0.8; // the snowy regions keep about 1/5 (island layers), noisy: see the tolerance
        let ratio = got / temperate / expect;
        println!("weight {weight}: custom {got} of {land_now} land cells, ratio to the expected {ratio:.3} (land vanilla {land})");
        assert!((0.8..1.5).contains(&ratio), "weight {weight}: {ratio}");
    }
}

#[test]
fn a_heavier_row_covers_more_and_a_cold_row_lives_in_the_snow() {
    let side = 2000;
    let light = share(&counts(&with_crystal(1.0, Climate::Temperate), SEED, side), CRYSTAL);
    let heavy = share(&counts(&with_crystal(8.0, Climate::Temperate), SEED, side), CRYSTAL);
    assert!(heavy > light * 3.0, "{light} -> {heavy}");
    // a cold row replaces the ice plains fallback in the snowy regions, and is never picked in the others
    let vanilla = counts(&GenConfig::default(), SEED, side);
    let cold = counts(&with_crystal(20.0, Climate::Cold), SEED, side);
    let ice = |m: &HashMap<i32, usize>| m.get(&12).copied().unwrap_or(0) + m.get(&13).copied().unwrap_or(0);
    assert!(cold.get(&CRYSTAL).copied().unwrap_or(0) > 0, "the cold row is picked");
    assert!(ice(&cold) < ice(&vanilla), "ice plains and mountains give way: {} -> {}", ice(&vanilla), ice(&cold));
    // the taiga of the snowy regions is still kept (a cold row is one more kept biome)
    assert!(cold.get(&5).copied().unwrap_or(0) > 0);
    // the temperate regions are not touched by a cold row: the desert is where it was
    let desert = |m: &HashMap<i32, usize>| m.get(&2).copied().unwrap_or(0) as f64;
    assert!((desert(&cold) / desert(&vanilla) - 1.0).abs() < 0.05, "{} vs {}", desert(&vanilla), desert(&cold));
}

#[test]
fn a_rare_variant_and_a_sub_biome_rule_hold_in_the_whole_stack() {
    let mut cfg = GenConfig::default();
    cfg.band_biomes.push(biome(ISLE, "volcano_isle", 0.2, 0.5, 2, 2));
    cfg.band_biomes.push(biome(MEADOW, "meadow", 0.15, 0.2, 2, 3));
    // an island of this biome inside open ocean (like the mushroom island, 3x3 cells of ocean round it) with its own shore
    cfg.layers.rare_variants.push(RareVariant { biome: ISLE, odds: 10.0, parents: vec![0], neighbours: vec![], min_size: 1, shore: Some(MEADOW) });
    // plains with a 1-in-3 sub-biome
    cfg.band_biomes.push(biome(43, "hill_meadow", 0.4, 0.6, 2, 3));
    cfg.layers.sub_biomes.push(SubBiomeRule { parent: 1, biome: 43, odds: 3.0 });
    assert!(mc_worldgen_config::validate(&cfg).is_empty(), "{:?}", mc_worldgen_config::validate(&cfg));
    let side = 4000;
    let m = counts(&cfg, SEED, side);
    let vanilla = counts(&GenConfig::default(), SEED, side);
    println!("isle {:?} shore {:?} hill_meadow {:?} plains {:?} (vanilla plains {:?})", m.get(&ISLE), m.get(&MEADOW), m.get(&43), m.get(&1), vanilla.get(&1));
    assert!(m.get(&ISLE).copied().unwrap_or(0) > 50, "islands appear");
    assert!(m.get(&MEADOW).copied().unwrap_or(0) > 20, "they have their shore (rivers do not overwrite the island)");
    assert!(m.get(&43).copied().unwrap_or(0) > 100, "the sub-biome appears");
    // the sub-biome comes out of the plains
    assert!(m.get(&1).copied().unwrap_or(0) < vanilla.get(&1).copied().unwrap_or(0));
    // every island is far from plain land: no cell of the island within 1 cell... (its square of ocean was at least 3 layer cells)
    let mut src = BiomeSource::with_gen_config(SEED, &cfg);
    let (x0, z0, n) = (-1000, -1000, 2000);
    let g = src.get_noise_biomes(x0, z0, n, n);
    let at = |x: i32, z: i32| g[(x + z * n) as usize];
    let mut checked = 0;
    for z in 8..n - 8 {
        for x in 8..n - 8 {
            if at(x, z) == ISLE {
                checked += 1;
                // within 8 cells (32 blocks) only ocean, the island, its shore or the beach/river ring: never a hill biome
                for dz in -8..=8 {
                    for dx in -8..=8 {
                        let id = at(x + dx, z + dz);
                        assert!([0, ISLE, MEADOW, 16, 7].contains(&id), "biome {id} {dx},{dz} from an island cell");
                    }
                }
            }
        }
    }
    assert!(checked > 0);
}

#[test]
fn the_server_generates_populates_and_spawns_with_a_custom_column_biome() {
    big(|| {
        let mut cfg = with_crystal(400.0, Climate::Any);
        cfg.layers.biome_table = vec![(CRYSTAL, 1.0), (1, 1.0)];
        cfg.layers.placements.clear();
        cfg.layers.placements.push(BiomePlacement { biome: 41, climate: Climate::Any, weight: 0.0 });
        cfg.band_biomes.push(biome(41, "unused", 0.1, 0.3, 2, 3));
        assert!(mc_worldgen_config::validate(&cfg).is_empty(), "{:?}", mc_worldgen_config::validate(&cfg));
        let cfg = Arc::new(cfg);
        let mut w = World::new(true);
        w.source = Some(Box::new(ChunkSource::with_config(SEED, WorldGeneratorType::Default, false, cfg.clone())));
        w.seed_unpinned(SEED);
        let mut found = None;
        for cx in -12..12 {
            for cz in -12..12 {
                if found.is_none() && w.get_biome(cx * 16 + 8, cz * 16 + 8).id == CRYSTAL {
                    found = Some((cx, cz));
                }
            }
        }
        let (cx, cz) = found.expect("a chunk of the custom biome");
        for dx in -1..=1 {
            for dz in -1..=1 {
                w.load_chunk(cx + dx, cz + dz);
            }
        }
        // the lookups resolve the id to the definition
        let b = w.get_biome(cx * 16 + 8, cz * 16 + 8);
        assert_eq!((b.id, b.name), (CRYSTAL, "crystal forest"));
        assert!((b.base_height, b.height_variation) == (0.35, 0.9) && b.temperature == 0.7 && b.surface_block == 12 && b.subsurface_block == 24);
        // its surface blocks: sand over sandstone on dry land of the biome's own columns
        let (mut sand, mut dry) = (0, 0);
        for x in 0..16 {
            for z in 0..16 {
                let (wx, wz) = (cx * 16 + x, cz * 16 + z);
                if w.get_biome(wx, wz).id != CRYSTAL {
                    continue;
                }
                let y = w.get_surface_height(wx, wz);
                if w.get_block(wx, y, wz) == 0 && w.get_block(wx, y - 1, wz) != 9 && w.get_block(wx, y - 1, wz) != 8 {
                    dry += 1;
                    if matches!(w.get_block(wx, y - 1, wz), 12 | 18 | 17 | 78) {
                        sand += 1;
                    }
                }
            }
        }
        assert!(dry > 0 && sand * 2 >= dry, "sand tops the biome: {sand} of {dry}");
        // (the population ran for the chunks above: the decorator and the animal list of the definition, no panic on an id the vanilla tables
        // do not know)
    });
}

#[test]
fn custom_heights_shape_the_terrain_and_the_same_config_makes_the_same_chunk() {
    big(|| {
        let tall = |h: f32| {
            let mut c = with_crystal(400.0, Climate::Any);
            c.layers.biome_table = vec![(CRYSTAL, 1.0)];
            c.layers.placements.clear();
            c.band_biomes[0].base_height = Some(h);
            c.band_biomes[0].height_variation = Some(0.2);
            Arc::new(c)
        };
        let top = |cfg: Arc<GenConfig>| {
            let mut g = OverworldGenerator::with_config(SEED, cfg);
            let raw = g.generate(10, -3);
            let h = raw.blocks.len() / 256;
            let mut total = 0usize;
            for col in raw.blocks.chunks(h) {
                total += col.iter().rposition(|&b| b != 0 && b != 9 && b != 8).unwrap_or(0);
            }
            (total / 256, raw.biomes[0], raw.blocks)
        };
        let (low, id, blocks) = top(tall(0.05));
        let (high, _, _) = top(tall(1.4));
        assert_eq!(id, CRYSTAL as u8);
        assert!(high > low + 20, "a higher base height raises the land: {low} -> {high}");
        // deterministic
        assert_eq!(top(tall(0.05)).2, blocks);
    });
}

#[test]
fn a_client_resolves_the_ids_the_server_defined() {
    let _lock = mc_core::client_bands::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let def = biome(CRYSTAL, "crystal_forest", 0.35, 0.9, 12, 24);
    let b = mc_core::biome::Biome::custom(&def);
    mc_core::client_bands::set(vec![(CRYSTAL as u8, mc_core::client_bands::ClientBand { biome: b, grass: 0x33CC99, foliage: 0x22AA77, water: 0x3F76E4, sky: 0 })]);
    assert_eq!(mc_core::client_bands::biome_of(CRYSTAL as u8).name, "crystal forest");
    assert_eq!(mc_core::client_bands::biome_of(4).name, "Forest");
    assert_eq!(mc_core::client_bands::biome_of(200).name, "Plains", "an id nobody defined is plains, as in vanilla");
    // a client world: its chunk bytes
    let mut w = World::new(false);
    w.insert_chunk(mc_core::chunk::Chunk::empty(0, 0));
    w.chunk_mut(0, 0).unwrap().biomes[0] = CRYSTAL as u8;
    assert_eq!(w.get_biome(0, 0).id, CRYSTAL);
    mc_core::client_bands::clear();
    assert_eq!(w.get_biome(0, 0).name, "Plains");
}
