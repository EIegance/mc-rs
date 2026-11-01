//! The deep band's generator in a world (world gen project, WG-D8): pristine sections are made from the seed and never stored, a changed one is,
//! the vanilla bedrock layer's top side is untouched, its underside is irregular, the floor lies at the bottom, caves and ores are there.

#[path = "support/cpu_time.rs"]
mod cpu_time;
use cpu_time::cpu_ns;
use mc_core::biome_layer::WorldGeneratorType;
use mc_core::chunk::Chunk;
use mc_core::chunk_bands::Band;
use mc_core::world::storage::RegionStorage;
use mc_core::world::{ChunkSource, World};
use mc_worldgen_config::{DeepConfig, GenConfig, WorldBounds};
use std::sync::Arc;

const SEED: i64 = 4711;
const BEDROCK: i32 = 7;
const STONE: i32 = 1;

/// A 64-block stone plain whose lowest five layers are the vanilla-like bedrock mix (sky light made).
fn flat_chunk(cx: i32, cz: i32) -> Chunk {
    let mut blocks = [0u8; 256];
    for (y, b) in blocks.iter_mut().enumerate().take(64) {
        *b = if y == 0 || (y < 3 && (cx + cz + y as i32) % 2 == 0) { 7 } else { 1 };
    }
    let mut c = Chunk::from_flat_layers(&blocks, &[0u8; 256], cx, cz, true);
    c.populate_height_map(true);
    c
}

fn world_with(deep: DeepConfig, deep_on: bool) -> World {
    let cfg = GenConfig { deep, ..GenConfig::default() };
    let mut w = World::new(true);
    w.source = Some(Box::new(ChunkSource::with_config(SEED, WorldGeneratorType::Default, false, Arc::new(cfg))));
    w.set_bounds(WorldBounds::TALL);
    if deep_on {
        w.enable_deep_generation();
    }
    for cx in -1..=1 {
        for cz in -1..=1 {
            w.insert_chunk(flat_chunk(cx, cz));
        }
    }
    w
}

fn world() -> World {
    world_with(DeepConfig::default(), true)
}

/// Every block of the deep band of chunk (cx, cz), `y` ascending inside `x`, `z`.
fn deep_blocks(w: &mut World, cx: i32, cz: i32) -> Vec<i32> {
    let mut v = Vec::with_capacity(16 * 16 * 128);
    for x in 0..16 {
        for z in 0..16 {
            for y in -128..0 {
                v.push(w.get_block(cx * 16 + x, y, cz * 16 + z));
            }
        }
    }
    v
}

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("mc-wg-d8-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn stored_deep(w: &World, cx: i32, cz: i32) -> Vec<i32> {
    w.chunk(cx, cz).unwrap().ext.as_ref().unwrap().stored_sections(Band::Deep).iter().map(|(sy, _)| *sy).collect()
}

#[test]
fn pristine_sections_are_made_from_the_seed_and_not_stored() {
    let dir = temp_dir("pristine");
    let before = {
        let mut w = world();
        let b = deep_blocks(&mut w, 0, 0);
        assert!(b.iter().filter(|&&x| x == STONE).count() > 10_000, "the deep band is mostly stone");
        assert_eq!(stored_deep(&w, 0, 0), Vec::<i32>::new(), "reading, lighting and loading the band marks nothing as changed");
        w.storage = Some(RegionStorage::new(&dir));
        w.save_all_chunks().unwrap();
        let level = RegionStorage::new(&dir).read(0, 0).unwrap().get_compound("Level").unwrap().clone();
        assert!(!level.contains("MCRS.Deep"), "an untouched deep band costs 0 bytes");
        b
    };
    // a new world with the same seed makes the same band; with another seed it differs
    let mut w = World::new(true);
    w.source = Some(Box::new(ChunkSource::with_config(SEED, WorldGeneratorType::Default, false, Arc::new(GenConfig::default()))));
    w.set_bounds(WorldBounds::TALL);
    w.enable_deep_generation();
    w.storage = Some(RegionStorage::new(&dir));
    w.load_chunk(0, 0);
    assert_eq!(deep_blocks(&mut w, 0, 0), before);
    let mut other = World::new(true);
    other.source = Some(Box::new(ChunkSource::with_config(SEED + 1, WorldGeneratorType::Default, false, Arc::new(GenConfig::default()))));
    other.set_bounds(WorldBounds::TALL);
    other.enable_deep_generation();
    other.insert_chunk(flat_chunk(0, 0));
    assert_ne!(deep_blocks(&mut other, 0, 0), before);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_changed_section_is_stored_and_survives_a_save_and_load() {
    let dir = temp_dir("dirty");
    let (before, after) = {
        let mut w = world();
        let before = deep_blocks(&mut w, 0, 0);
        // dig a cell and place a block in another section
        let dug = (3, -40, 4);
        let placed = (9, -100, 2);
        assert!(w.set_block_with_metadata(dug.0, dug.1, dug.2, 0, 0, 2));
        assert!(w.set_block_with_metadata(placed.0, placed.1, placed.2, 57, 0, 2));
        assert_eq!(stored_deep(&w, 0, 0), vec![-7, -3], "only the two touched sections are stored");
        w.storage = Some(RegionStorage::new(&dir));
        w.save_all_chunks().unwrap();
        let level = RegionStorage::new(&dir).read(0, 0).unwrap().get_compound("Level").unwrap().clone();
        assert!(level.contains("MCRS.Deep"));
        (before, deep_blocks(&mut w, 0, 0))
    };
    assert_ne!(before, after);
    let mut w = World::new(true);
    w.source = Some(Box::new(ChunkSource::with_config(SEED, WorldGeneratorType::Default, false, Arc::new(GenConfig::default()))));
    w.set_bounds(WorldBounds::TALL);
    w.enable_deep_generation();
    w.storage = Some(RegionStorage::new(&dir));
    w.load_chunk(0, 0);
    assert_eq!(deep_blocks(&mut w, 0, 0), after, "the dug and the placed cell are there, everything else is generated again");
    assert_eq!(w.get_block(3, -40, 4), 0);
    assert_eq!(w.get_block(9, -100, 2), 57);
    assert_eq!(stored_deep(&w, 0, 0), vec![-7, -3]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_bedrock_layer_keeps_its_top_side_and_gets_an_irregular_underside() {
    let mut plain = world_with(DeepConfig::default(), false);
    let mut deep = world();
    let (mut reaches, mut flat_under) = ([0usize; 4], true);
    for cx in -1..=1 {
        for cz in -1..=1 {
            for x in 0..16 {
                for z in 0..16 {
                    let (wx, wz) = (cx * 16 + x, cz * 16 + z);
                    for y in 0..8 {
                        assert_eq!(deep.get_block(wx, y, wz), plain.get_block(wx, y, wz), "y {y} at {wx},{wz} is the core band's and unchanged");
                    }
                    assert_eq!(deep.get_block(wx, 0, wz), BEDROCK);
                    let under = (1..=4).take_while(|&k| deep.get_block(wx, -k, wz) == BEDROCK).count();
                    assert!(under <= 2, "the underside reaches 2 blocks down at most (got {under})");
                    reaches[under] += 1;
                    flat_under &= under == 0;
                    assert_eq!(plain.get_block(wx, -1, wz), 0, "with the deep generator off there is nothing below");
                }
            }
        }
    }
    assert!(!flat_under && reaches[0] > 50 && reaches[1] > 50 && reaches[2] > 50, "the underside is irregular: {reaches:?}");
}

#[test]
fn the_second_bedrock_floor_lies_at_the_bottom() {
    let mut w = world();
    for cx in -1..=1 {
        for cz in -1..=1 {
            for x in 0..16 {
                for z in 0..16 {
                    let (wx, wz) = (cx * 16 + x, cz * 16 + z);
                    assert_eq!(w.get_block(wx, -128, wz), BEDROCK);
                    assert_ne!(w.get_block(wx, -122, wz), BEDROCK, "the floor is at most 5 thick");
                    assert_eq!(w.get_block(wx, -129, wz), 0, "below the bounds");
                }
            }
        }
    }
}

#[test]
fn caves_ores_and_lava_are_in_the_world() {
    let mut w = world();
    let (mut air, mut lava, mut ore) = (0, 0, 0);
    for cx in -1..=1 {
        for cz in -1..=1 {
            for b in deep_blocks(&mut w, cx, cz) {
                match b {
                    0 => air += 1,
                    10 | 11 => lava += 1,
                    14 | 15 | 16 | 21 | 56 | 73 => ore += 1,
                    _ => {}
                }
            }
        }
    }
    assert!(air > 1000 && lava > 0 && ore > 100, "air {air}, lava {lava}, ore {ore}");
}

#[test]
fn a_config_can_turn_the_deep_layer_off_or_change_it() {
    let mut off = world_with(DeepConfig { enabled: false, ..DeepConfig::default() }, true);
    assert_eq!(off.get_block(5, -50, 5), 0);
    assert_eq!(off.get_block(5, -128, 5), 0);
    let mut calm = world_with(DeepConfig { ores: Vec::new(), lava_lake_chance: 0.0, ..DeepConfig::default() }, true);
    let mut normal = world();
    assert_ne!(deep_blocks(&mut calm, 0, 0), deep_blocks(&mut normal, 0, 0));
    // the vanilla-bounds world has no deep band at all
    let mut v = World::new(true);
    v.insert_chunk(flat_chunk(0, 0));
    assert_eq!(v.get_block(5, -50, 5), 0);
}

#[test]
fn a_world_without_a_chunk_source_or_a_column_does_not_crash() {
    // (a client world has no source: the band stays air; an unloaded column reads as outside the world)
    let mut w = World::new(true);
    w.set_bounds(WorldBounds::TALL);
    w.enable_deep_generation();
    w.insert_chunk(flat_chunk(0, 0));
    assert_eq!(w.get_block(5, -50, 5), 0);
    assert!(w.make_band_readable(0, 0, Band::Deep));
    assert!(!w.make_band_readable(9, 9, Band::Deep));
}

#[test]
fn extreme_deep_numbers_make_chunks_without_a_panic() {
    use mc_worldgen_config::{OreDist, OreSpec};
    type Edit = Box<dyn Fn(&mut DeepConfig)>;
    let edits: Vec<Edit> = vec![
        Box::new(|d| d.carvers.range = 16),
        Box::new(|d| d.carvers.range = 2),
        Box::new(|d| {
            d.carvers.caves.y_span = 128;
            d.carvers.caves.y_off = 128;
            d.carvers.max_y = 127;
            d.carvers.lava_level = 127;
        }),
        Box::new(|d| {
            d.carvers.ravines.y_min = 127;
            d.carvers.ravines.rarity = 1.0;
            d.carvers.caves.rarity = 1.0;
            d.carvers.caves.count_max = 1000;
        }),
        Box::new(|d| d.lava_lake_radius = 2),
        Box::new(|d| {
            d.lava_lake_chance = 1.0;
            d.lava_lake_radius = 12;
            d.lava_lake_max_y = -1;
        }),
        Box::new(|d| {
            d.lava_lake_chance = 1.0;
            d.lava_lake_max_y = -120;
        }),
        Box::new(|d| d.floor_thickness = 16),
        Box::new(|d| {
            d.ceiling_depth = 3;
            d.ceiling_scale = 64.0;
        }),
        Box::new(|d| {
            d.ores = vec![
                OreSpec { block: 56, size: 64, count: 1000.0, min_y: -128, max_y: 0, dist: OreDist::Linear, curve: None, exposure: None },
                OreSpec { block: 1, size: 1, count: 5.0, min_y: 0, max_y: 128, dist: OreDist::Triangular, curve: None, exposure: None },
                OreSpec { block: 21, size: 5, count: 5.0, min_y: -128, max_y: -127, dist: OreDist::Linear, curve: None, exposure: None },
            ]
        }),
    ];
    for (i, edit) in edits.iter().enumerate() {
        let mut cfg = DeepConfig::default();
        edit(&mut cfg);
        let report = mc_worldgen_config::validate(&GenConfig { deep: cfg.clone(), ..GenConfig::default() });
        assert!(report.is_empty(), "edit {i} must be a valid config: {report:?}");
        for bottom in [-128, -16] {
            let g = mc_core::deep_gen::DeepGenerator::new(i as i64, &cfg, bottom);
            for (cx, cz) in [(0, 0), (-1, 7), (1000, -1000)] {
                let s = g.sections(cx, cz, true);
                assert_eq!(s.len() as i32, -bottom / 16, "edit {i}");
            }
        }
    }
}

#[test]
fn deep_band_generation_cost_through_the_world() {
    // gen + light of the 9 columns around the origin, read through the world; the figure goes to the decision file
    let mut w = world();
    let t = cpu_ns();
    let mut n = 0;
    for cx in -1..=1 {
        for cz in -1..=1 {
            assert!(w.make_band_readable(cx, cz, Band::Deep));
            n += 1;
        }
    }
    let ms = (cpu_ns() - t) / 1.0e6 / n as f64;
    let (sections, ns) = w.band_load.deep_made;
    eprintln!("deep band ready (generate + light) {ms:.2} ms per column; generator alone {:.2} ms per column ({sections} sections)", ns as f64 / 1e6 / n as f64);
    assert!(ms < 200.0);
}

#[test]
fn the_generator_makes_a_chunk_in_a_few_milliseconds() {
    // (a loose bound: the real figure is in the decision file; this catches an accidental O(n^2))
    let g = mc_core::deep_gen::DeepGenerator::new(SEED, &DeepConfig::default(), -128);
    let t = cpu_ns();
    let n = 8;
    for i in 0..n {
        let _ = g.sections(i * 3, -i, true);
    }
    let ms = (cpu_ns() - t) / 1.0e6 / n as f64;
    eprintln!("deep band generation: {ms:.2} ms per chunk");
    assert!(ms < 500.0, "{ms} ms per chunk");
}
