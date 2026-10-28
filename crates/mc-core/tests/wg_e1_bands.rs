//! Vertical biomes on the server (world gen project, WG-E1): band rules per 4x4x4 cell, cells stored only where they differ, save/load,
//! `World::biome_at`, snow and decoration by the band biome, weather; vanilla chunks have no cells.

use mc_core::band_cells::{self, BiomeCells, NO_CELL};
use mc_core::biome_layer::WorldGeneratorType;
use mc_core::chunk::Chunk;
use mc_core::overworld::OverworldGenerator;
use mc_core::world::{ChunkSource, World};
use mc_worldgen_config::{BandRule, GenConfig, WorldBounds};
use std::sync::Arc;

const SEED: i64 = 43;
const HILLS: u8 = 3;
const PLAINS: u8 = 1;
const DEEP: u8 = 40;
const PEAKS: u8 = 41;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

fn tall() -> Arc<GenConfig> {
    Arc::new(mc_worldgen_config::preset("tall-mountains").unwrap().gen)
}

fn world_with(cfg: Arc<GenConfig>, bounds: WorldBounds) -> World {
    let mut w = World::new(true);
    w.source = Some(Box::new(ChunkSource::with_config(SEED, WorldGeneratorType::Default, false, cfg)));
    w.set_bounds(bounds);
    w.seed_unpinned(SEED);
    w
}

/// The first chunk whose raw terrain reaches above `y` (the same peaks with or without bands: bands change surface blocks, not the terrain).
fn peak_chunk(y: i32) -> (i32, i32) {
    let mut g = OverworldGenerator::with_config(SEED, tall());
    g.set_top(512);
    let h = g.column_height();
    for cx in -8..8 {
        for cz in -8..8 {
            let raw = g.generate(cx, cz);
            let top = raw.blocks.chunks(h).map(|col| col.iter().rposition(|&b| b != 0).unwrap_or(0)).max().unwrap_or(0);
            if top as i32 > y {
                return (cx, cz);
            }
        }
    }
    panic!("no chunk above {y}");
}

#[test]
fn rules_are_evaluated_per_cell() {
    let cfg = tall();
    let mut columns = [HILLS; 256];
    let mut surface = [250i32; 256];
    // the centre columns of cell (1, 0) are plains; those of cell (2, 0) are low hills
    for z in 0..4 {
        for x in 4..8 {
            columns[z << 4 | x] = PLAINS;
        }
        for x in 8..12 {
            surface[z << 4 | x] = 120;
        }
    }
    let cells = band_cells::evaluate(&cfg, &columns, &surface, 512).expect("cells");
    // below 0: every column, every cell; the cell 0..3 is not
    for cx in 0..4 {
        assert_eq!(cells.get(cx * 4, -4, 0), Some(DEEP));
        assert_eq!(cells.get(cx * 4 + 3, -128, 3), Some(DEEP));
        assert_eq!(cells.get(cx * 4, 0, 0), None, "0..3 is not entirely below 0");
    }
    // frozen peaks: hills with a high surface, cells from y 200 up
    assert_eq!(cells.get(0, 200, 0), Some(PEAKS));
    assert_eq!(cells.get(3, 203, 3), Some(PEAKS), "the whole cell");
    assert_eq!(cells.get(0, 511, 0), Some(PEAKS));
    assert_eq!(cells.get(0, 199, 0), None, "the cell 196..199 starts under 200");
    assert_eq!(cells.get(4, 300, 0), None, "plains are not a parent");
    assert_eq!(cells.get(8, 300, 0), None, "the surface of that column is under 200");
    assert_eq!(cells.get(12, 300, 0), Some(PEAKS));
    // a world top below the band: no cell above it
    let low = band_cells::evaluate(&cfg, &columns, &surface, 256).unwrap();
    assert_eq!(low.get(0, 252, 0), Some(PEAKS));
    assert_eq!(low.sections().map(|(sy, _)| sy).max(), Some(15));
}

#[test]
fn the_first_matching_rule_wins_and_unnamed_rules_are_skipped() {
    let mut cfg = (*tall()).clone();
    // a rule for the same cells, listed first
    let mut other = mc_worldgen_config::BandBiome::frozen_peaks();
    other.name = "glass_peaks".into();
    other.id = 50;
    other.decorator.biome = 50;
    cfg.band_biomes.push(other);
    cfg.bands.insert(0, BandRule { biome: "glass_peaks".into(), below: None, above: Some(300), where_surface_above: None, parents: vec![] });
    cfg.bands.push(BandRule { biome: "nobody".into(), below: Some(500), above: None, where_surface_above: None, parents: vec![] });
    let cells = band_cells::evaluate(&cfg, &[HILLS; 256], &[250; 256], 512).unwrap();
    assert_eq!(cells.get(0, 300, 0), Some(50));
    assert_eq!(cells.get(0, 296, 0), Some(PEAKS));
    assert_eq!(cells.get(0, 100, 0), None);
    // a config without rules makes no cells
    assert!(band_cells::evaluate(&GenConfig::default(), &[HILLS; 256], &[250; 256], 512).is_none());
}

#[test]
fn cells_are_stored_only_where_they_differ() {
    let cfg = tall();
    // peaks on every column: the deep sections (-8..-1) and 12..31 hold cells, 0..11 do not exist
    let cells = band_cells::evaluate(&cfg, &[HILLS; 256], &[300; 256], 512).unwrap();
    let sections: Vec<i32> = cells.sections().map(|(sy, _)| sy).collect();
    let expected: Vec<i32> = (-8..0).chain(12..32).collect();
    assert_eq!(sections, expected);
    // the section holding y 192..207 has the lower 2 of 4 cell layers empty
    let (_, palette) = cells.sections().find(|(sy, _)| *sy == 12).unwrap();
    assert!(palette[..32].iter().all(|&c| c == NO_CELL) && palette[32..].iter().all(|&c| c == PEAKS));
    // low plains: only the deep sections
    let low = band_cells::evaluate(&cfg, &[PLAINS; 256], &[70; 256], 512).unwrap();
    assert_eq!(low.sections().map(|(sy, _)| sy).collect::<Vec<_>>(), (-8..0).collect::<Vec<_>>());
    // clearing the last cell of a section drops the section
    let mut c = BiomeCells::new();
    c.set(5, 70, 9, 41);
    assert_eq!(c.cell_count(), 1);
    c.set(5, 70, 9, NO_CELL);
    assert!(c.is_empty() && c.sections().next().is_none());
    // a world keeps the cells inside its bounds
    let mut b = band_cells::evaluate(&cfg, &[HILLS; 256], &[300; 256], 512).unwrap();
    b.retain_bounds(0, 256);
    assert_eq!(b.sections().map(|(sy, _)| sy).collect::<Vec<_>>(), (12..16).collect::<Vec<_>>());
}

#[test]
fn cells_save_and_load_and_a_chunk_without_cells_saves_nothing_extra() {
    let cfg = tall();
    let cells = band_cells::evaluate(&cfg, &[HILLS; 256], &[300; 256], 512).unwrap();
    let list = cells.to_nbt();
    assert_eq!(BiomeCells::from_nbt(&list).unwrap(), cells);

    let mut c = Chunk::empty(3, -2);
    let plain = c.write_nbt(0, true, &[]);
    assert!(plain.get(band_cells::CELLS_KEY).is_none(), "no cells, no tag: the record is what it was");
    c.biome3d = Some(Box::new(cells.clone()));
    let with = c.write_nbt(0, true, &[]);
    assert!(with.get(band_cells::CELLS_KEY).is_some());
    let mut ticks = Vec::new();
    let back = Chunk::load_level(with.clone(), 3, -2, true, &mut ticks).unwrap().unwrap();
    assert_eq!(back.biome3d.as_deref(), Some(&cells));
    // loading the plain record gives no cells
    let back = Chunk::load_level(plain, 3, -2, true, &mut ticks).unwrap().unwrap();
    assert!(back.biome3d.is_none());

    // damaged entries are skipped, not fatal (the cell then reads as the column's biome)
    let mut damaged = with;
    let mut bad = mc_core::nbt::NbtList::new();
    let mut e = mc_core::nbt::NbtCompound::new();
    e.put("Y", mc_core::nbt::Nbt::Int(12));
    e.put("Cells", mc_core::nbt::Nbt::ByteArray(vec![41; 63]));
    bad.add(mc_core::nbt::Nbt::Compound(e));
    damaged.put(band_cells::CELLS_KEY, mc_core::nbt::Nbt::List(bad));
    let back = Chunk::load_level(damaged, 3, -2, true, &mut ticks).unwrap().unwrap();
    assert!(back.biome3d.is_none());

    // a chunk takes the bounds of its world: cells outside them go
    let mut c = Chunk::empty(0, 0);
    c.biome3d = Some(Box::new(cells));
    c.adopt_bounds(WorldBounds::VANILLA);
    assert_eq!(c.biome3d.as_ref().unwrap().sections().map(|(sy, _)| sy).collect::<Vec<_>>(), (12..16).collect::<Vec<_>>());
    c.adopt_bounds(WorldBounds { min_y: 0, max_y: 128 });
    assert!(c.biome3d.is_none());
}

#[test]
fn a_vanilla_world_has_no_cells_and_biome_at_is_the_column_biome() {
    big(|| {
        let mut w = world_with(Arc::new(GenConfig::default()), WorldBounds::VANILLA);
        for cx in -1..=1 {
            for cz in -1..=1 {
                w.load_chunk(cx, cz);
            }
        }
        for cx in -1..=1 {
            for cz in -1..=1 {
                assert!(w.chunk(cx, cz).unwrap().biome3d.is_none());
            }
        }
        for (x, y, z) in [(0, 70, 0), (5, 10, -9), (17, 200, 3)] {
            assert_eq!(w.biome_at(x, y, z), w.get_biome(x, z));
        }
        assert!(w.band_id_at(0, 70, 0).is_none());
    });
}

#[test]
fn peaks_get_the_frozen_band_biome_its_surface_snow_and_no_plants() {
    big(|| {
        let (pcx, pcz) = peak_chunk(300);
        let mut w = world_with(tall(), WorldBounds { min_y: -128, max_y: 512 });
        for cx in pcx - 2..=pcx + 2 {
            for cz in pcz - 2..=pcz + 2 {
                w.load_chunk(cx, cz);
            }
        }
        let c = w.chunk(pcx, pcz).unwrap().clone();
        let cells = c.biome3d.as_deref().expect("the peak chunk has cells");
        // the deep cells exist in this world, the high ones where the terrain is high
        assert!(cells.sections().any(|(sy, _)| sy < 0) && cells.sections().any(|(sy, _)| sy >= 12));
        // a column whose surface is high
        let (hx, hz) = (0..16).flat_map(|x| (0..16).map(move |z| (x, z))).max_by_key(|&(x, z)| c.height_map[(z << 4 | x) as usize]).unwrap();
        let top = c.height_map[(hz << 4 | hx) as usize];
        assert!(top > 300, "{top}");
        let (wx, wz) = (pcx * 16 + hx, pcz * 16 + hz);
        let peaks = w.biome_at(wx, top, wz);
        assert_eq!((peaks.id, peaks.name), (41, "Frozen Peaks"));
        assert!(peaks.is_snowy() && peaks.temperature <= 0.15 && !peaks.is_rainy());
        // under 200 the same column is the column biome, deep down it is the Deep Caverns
        assert_eq!(w.biome_at(wx, 120, wz), w.get_biome(wx, wz));
        assert_ne!(w.biome_at(wx, 120, wz).id, 41);
        let deep = w.biome_at(wx, -20, wz);
        assert_eq!((deep.id, deep.name), (40, "Deep Caverns"));
        assert_eq!(w.biome_at(wx, 30, wz), w.get_biome(wx, wz));

        // the surface rules of the band: bare stone under the snow, no grass and no plants in any band cell
        let mut snow = 0;
        for x in 0..16 {
            for z in 0..16 {
                for y in 200..512 {
                    if cells.get(x, y, z).is_none() {
                        continue;
                    }
                    let b = c.get_block(x, y, z);
                    assert!(!matches!(b, 2 | 3 | 17 | 18 | 31 | 37 | 38 | 39 | 40 | 81 | 83), "block {b} at {x},{y},{z} in the Frozen Peaks");
                    if b == 78 {
                        snow += 1;
                    }
                }
            }
        }
        assert!(snow > 20, "snow layers on the peaks: {snow}");
        // the top block of the high column is snow on stone, not grass
        let above = c.get_block(hx, top - 1, hz);
        let under = c.get_block(hx, top - 2, hz);
        assert!(above == 78 || above == 1, "top block {above}");
        assert!(under == 1 || under == 78, "under {under}");

        // saved and loaded again: the same cells
        let root = w.saved_chunk_root(pcx, pcz);
        let mut ticks = Vec::new();
        let back = Chunk::load_level(root.get_compound("Level").unwrap().clone(), pcx, pcz, true, &mut ticks).unwrap().unwrap();
        assert_eq!(back.biome3d, c.biome3d);
    });
}

#[test]
fn a_world_with_vanilla_bounds_keeps_only_the_cells_inside() {
    big(|| {
        let (pcx, pcz) = peak_chunk(200);
        let mut w = world_with(tall(), WorldBounds::VANILLA);
        w.load_chunk(pcx, pcz);
        let c = w.chunk(pcx, pcz).unwrap();
        // (the Deep Caverns rule has nothing to do in a world that ends at y 0)
        if let Some(cells) = c.biome3d.as_deref() {
            assert!(cells.sections().all(|(sy, _)| (0..16).contains(&sy)));
        }
        assert_eq!(w.biome_at(pcx * 16 + 3, -20, pcz * 16 + 3), w.get_biome(pcx * 16 + 3, pcz * 16 + 3));
    });
}

/// A banded world on plain terrain with its cells set by hand: weather and snow ask the cell at the height they care about.
#[test]
fn snow_and_rain_follow_the_band_biome_at_the_precipitation_height() {
    big(|| {
        let mut w = world_with(tall(), WorldBounds::VANILLA);
        for cx in -2..=2 {
            for cz in -2..=2 {
                w.load_chunk(cx, cz);
            }
        }
        // a dry column of land in the middle: air on top, solid ground under it, open to the sky
        let mut spot = None;
        'find: for x in -16..16 {
            for z in -16..16 {
                let top = w.get_precipitation_height(x, z);
                let b = w.get_biome(x, z);
                if top > 64 && top < 180 && b.is_rainy() && !b.is_snowy() && b.temperature > 0.15 && w.get_block(x, top, z) == 0 {
                    let below = w.get_block(x, top - 1, z);
                    if matches!(below, 1 | 2 | 3 | 12) && w.has_sky_access(x, top, z) {
                        spot = Some((x, top, z));
                        break 'find;
                    }
                }
            }
        }
        let (x, top, z) = spot.expect("a land column");
        w.weather.rain = 1.0;
        w.weather.prev_rain = 1.0;
        assert!(w.is_raining());
        // the column biome: rain, no snow
        assert!(w.is_raining_at(x, top, z));
        assert!(!w.can_snow_fall(x, top, z));
        assert!(!w.can_freeze(x, top - 1, z, false));
        // the same cell turned into the Frozen Peaks (the world's config defines id 41): snow, no rain
        let (cx, cz) = (x >> 4, z >> 4);
        w.chunk_mut(cx, cz).unwrap().biome3d.get_or_insert_with(Default::default).set(x & 15, top, z & 15, PEAKS);
        assert_eq!(w.biome_at(x, top, z).id, 41);
        assert!(!w.is_raining_at(x, top, z), "snowy biomes do not rain");
        assert!(w.can_snow_fall(x, top, z), "the cell is cold: a snow layer can fall");
        // another height of the same column is still the column biome
        assert_eq!(w.biome_at(x, top - 8, z), w.get_biome(x, z));
        // an id the config does not define reads as the column biome
        w.chunk_mut(cx, cz).unwrap().biome3d.as_mut().unwrap().set(x & 15, top, z & 15, 99);
        assert_eq!(w.biome_at(x, top, z), w.get_biome(x, z));
        assert!(w.is_raining_at(x, top, z));
    });
}

/// Decoration chooses by the biome at the feature's y: the same terrain, the Frozen Peaks band with grass and trees allowed or not.
#[test]
fn decoration_in_a_band_follows_the_bands_own_counts() {
    big(|| {
        let (pcx, pcz) = peak_chunk(300);
        let count = |trees: i32, grass: i32| {
            let mut cfg = (*tall()).clone();
            let b = cfg.band_biomes.iter_mut().find(|b| b.id == 41).unwrap();
            // a grassy band: grass on dirt, forest trees where the counts allow them
            b.top_block = 2;
            b.filler_block = 3;
            b.kind = mc_worldgen_config::BiomeKind::Forest;
            b.decorator.kind = mc_worldgen_config::BiomeKind::Forest;
            b.decorator.tree_attempts = trees as f64;
            b.decorator.grass_attempts = grass as f64;
            let mut w = world_with(Arc::new(cfg), WorldBounds { min_y: 0, max_y: 512 });
            for cx in pcx - 2..=pcx + 2 {
                for cz in pcz - 2..=pcz + 2 {
                    w.load_chunk(cx, cz);
                }
            }
            let (mut grass_blocks, mut logs, mut plants) = (0, 0, 0);
            for cx in pcx - 1..=pcx + 1 {
                for cz in pcz - 1..=pcz + 1 {
                    let c = w.chunk(cx, cz).unwrap();
                    let Some(cells) = c.biome3d.as_deref() else { continue };
                    for x in 0..16 {
                        for z in 0..16 {
                            for y in 200..512 {
                                if cells.get(x, y, z).is_none() {
                                    continue;
                                }
                                match c.get_block(x, y, z) {
                                    2 => grass_blocks += 1,
                                    17 | 18 => logs += 1,
                                    31 => plants += 1,
                                    _ => {}
                                }
                            }
                        }
                    }
                }
            }
            (grass_blocks, logs, plants)
        };
        let (g0, l0, _) = count(0, 0);
        assert!(g0 > 0, "the band's top block is grass now");
        // (the number of attempts is the column biome's; the band decides per attempt, at the place the attempt was drawn. A plant is tried 128
        // times within 8 blocks of it, so a few plants spill over a band's edge: only trees are compared)
        assert_eq!(l0, 0, "no trees where the band's tree count is 0");
        let (g1, l1, _p1) = count(4, 8);
        assert!(g1 > 0 && l1 > 20, "trees {l1} where the band allows them");
    });
}
