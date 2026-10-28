//! Tall terrain through the whole pipeline (world gen project, WG-D7): a world with a high band generates, populates and saves peaks above
//! y 255; a world with vanilla bounds or a vanilla config is the vanilla world.

#[allow(dead_code)]
#[path = "../examples/worldgen_bench.rs"]
mod bench;

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::block;
use mc_core::overworld::OverworldGenerator;
use mc_core::world::{ChunkSource, World};
use mc_worldgen_config::WorldBounds;
use std::sync::Arc;

const SEED: i64 = 43;
/// Block 78.
const SNOW_LAYER: i32 = 78;

/// (population recurses deeply)
fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

fn tall_config() -> Arc<mc_worldgen_config::GenConfig> {
    Arc::new(mc_worldgen_config::preset("tall-mountains-classic").unwrap().gen)
}

fn world_with(cfg: Arc<mc_worldgen_config::GenConfig>, bounds: WorldBounds, structures: bool) -> World {
    let mut w = World::new(true);
    w.source = Some(Box::new(ChunkSource::with_config(SEED, WorldGeneratorType::Default, structures, cfg)));
    w.set_bounds(bounds);
    w.seed_unpinned(SEED);
    w
}

/// The first chunk (in a spiral-ish scan) whose raw terrain reaches above `y`.
fn peak_chunk(y: i32) -> (i32, i32) {
    let mut g = OverworldGenerator::with_config(SEED, tall_config());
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

/// The y one above the highest opaque block of a column, as `populateHeightMap` computes it (0 for none).
fn height_of(w: &World, cx: i32, cz: i32, x: i32, z: i32) -> i32 {
    let c = w.chunk(cx, cz).unwrap();
    (0..512).rev().find(|&y| block::opacity(c.get_block(x, y, z)) != 0).map_or(0, |y| y + 1)
}

#[test]
fn a_tall_world_generates_populates_and_keeps_its_heights() {
    big(|| {
        let (pcx, pcz) = peak_chunk(300);
        let mut w = world_with(tall_config(), WorldBounds { min_y: 0, max_y: 512 }, true);
        for cx in pcx - 1..=pcx + 1 {
            for cz in pcz - 1..=pcz + 1 {
                w.load_chunk(cx, cz);
            }
        }
        let c = w.chunk(pcx, pcz).expect("loaded");
        assert!(c.ext.is_some(), "the chunk of a world with a high band has bands");
        assert!(c.terrain_populated);
        // the peak is in the high band and the height map knows it
        let max_h = c.height_map.iter().copied().max().unwrap();
        assert!(max_h > 300, "highest column {max_h}");
        assert!(c.ext.as_ref().unwrap().has_content(), "the high band holds blocks");
        // every column's height map equals the highest opaque block (population changed some columns: trees on the peaks)
        for x in 0..16 {
            for z in 0..16 {
                assert_eq!(c.height_map[(z << 4 | x) as usize], height_of(&w, pcx, pcz, x, z), "column {x},{z}");
            }
        }
        // snow lies above the snow line
        let snow = (330..512).filter(|&y| (0..16).any(|x| (0..16).any(|z| c.get_block(x, y, z) == SNOW_LAYER))).count();
        assert!(snow > 0, "no snow above y 330");
        // the saved record reads back with the same blocks above 255
        let root = w.saved_chunk_root(pcx, pcz);
        let mut ticks = Vec::new();
        let back = mc_core::chunk::Chunk::load_level(root.get_compound("Level").unwrap().clone(), pcx, pcz, true, &mut ticks).unwrap().unwrap();
        let mut back = back;
        back.adopt_bounds(WorldBounds { min_y: 0, max_y: 512 });
        back.ensure_all_bands(true).unwrap();
        for y in [256, 300, 330, 400, 511] {
            for x in 0..16 {
                for z in 0..16 {
                    assert_eq!(back.get_block(x, y, z), c.get_block(x, y, z), "{x},{y},{z}");
                }
            }
        }
        assert_eq!(back.height_map, c.height_map);
    });
}

#[test]
fn a_tall_preset_in_a_vanilla_bounds_world_stops_at_256() {
    big(|| {
        let mut w = world_with(tall_config(), WorldBounds::VANILLA, false);
        let (pcx, pcz) = peak_chunk(200);
        for cx in pcx - 1..=pcx + 1 {
            for cz in pcz - 1..=pcz + 1 {
                w.load_chunk(cx, cz);
            }
        }
        let c = w.chunk(pcx, pcz).unwrap();
        assert!(c.ext.is_none());
        assert!(c.height_map.iter().all(|&h| h <= 256));
        assert!(c.height_map.iter().copied().max().unwrap() > 150);
    });
}

/// A tall world with a vanilla config is the vanilla world: the same chunks, hash for hash (the bands exist and stay empty).
#[test]
fn a_vanilla_config_in_a_tall_world_is_the_vanilla_world() {
    big(|| {
        let cfg = Arc::new(mc_worldgen_config::GenConfig::vanilla(mc_worldgen_config::BaseKind::VanillaDefault));
        let hash = |bounds: WorldBounds| {
            let mut w = world_with(cfg.clone(), bounds, true);
            for cx in -3..=3 {
                for cz in -3..=3 {
                    w.load_chunk(cx, cz);
                }
            }
            bench::chunk_hash(&w)
        };
        let vanilla = hash(WorldBounds::VANILLA);
        assert_eq!(vanilla, hash(WorldBounds { min_y: 0, max_y: 512 }));
        assert_eq!(vanilla, hash(WorldBounds::TALL));
    });
}

/// Trees grow on the peaks of a tall world (the 256 limit of the tree features is the world's top), and not above the vanilla limit in a
/// vanilla-bounds world.
#[test]
fn trees_grow_on_tall_peaks() {
    use mc_core::chunk::Chunk;
    use mc_jvm::JavaRandom;
    let try_tree = |bounds: WorldBounds, y: i32| {
        let mut w = World::new(true);
        w.set_bounds(bounds);
        w.insert_chunk(Chunk::empty(0, 0));
        assert!(w.set_block_with_metadata(8, y - 1, 8, 2, 0, 3));
        let r = JavaRandom::new(5);
        let grew = mc_core::tree::TreeFeature::oak().place(&mut w, &r, 8, y, 8);
        let logs = (y..y + 12).filter(|&yy| w.get_block(8, yy, 8) == 17).count();
        (grew, logs)
    };
    let (grew, logs) = try_tree(WorldBounds { min_y: 0, max_y: 512 }, 300);
    assert!(grew && logs >= 4, "grew {grew}, logs {logs}");
    // the top of the world still limits it
    let (grew, _) = try_tree(WorldBounds { min_y: 0, max_y: 512 }, 508);
    assert!(!grew);
    // a vanilla-bounds world: the plain 256 rule
    let (grew, _) = try_tree(WorldBounds::VANILLA, 250);
    assert!(!grew);
    let (grew, logs) = try_tree(WorldBounds::VANILLA, 100);
    assert!(grew && logs >= 4);
}
