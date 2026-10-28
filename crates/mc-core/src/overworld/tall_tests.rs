//! Tests of the tall terrain (WG-D7): the early-out equals the full evaluation, a tall config is the vanilla terrain where it stays low,
//! the noise bound the early-out relies on holds.

use super::*;
use crate::biome_layer::WorldGeneratorType;
use mc_worldgen_config::{biome, BaseKind};
use std::sync::Arc;

/// Only extreme hills (rough terrain everywhere), a tall grid with stretched peaks.
fn hills_config(max_height: i32, scale: f64) -> Arc<GenConfig> {
    let mut g = GenConfig::vanilla(BaseKind::VanillaDefault);
    g.layers.biome_table = vec![(biome::EXTREME_HILLS, 1.0)];
    g.terrain.max_height = max_height;
    g.terrain.height_scale = scale;
    Arc::new(g)
}

fn tall_generator(seed: i64, cfg: Arc<GenConfig>) -> OverworldGenerator {
    let mut g = OverworldGenerator::with_config(seed, cfg);
    g.set_top(512);
    g
}

/// The highest solid (non-air, non-water) y of a column in a raw chunk of column height `h`.
fn top_of(blocks: &[u8], h: usize, x: usize, z: usize) -> i32 {
    let col = &blocks[(x * 16 + z) * h..][..h];
    col.iter().rposition(|&b| b != 0 && b != 9 && b != 8).map_or(-1, |y| y as i32)
}

#[test]
fn noise_bound_holds() {
    // one octave of the gradient noise never reaches NOISE_BOUND (the early-out multiplies it by the octave amplitudes)
    let mut max = 0f64;
    for seed in 0..6i64 {
        let r = JavaRandom::new(seed * 7919 + 1);
        let n = PerlinNoise::new(&r, 1);
        for i in 0..40i32 {
            let v = n.get_region(None, i * 37 - 500, i * 11 - 90, i * 53 - 300, 40, 40, 40, 0.31 + 0.017 * i as f64, 0.52 + 0.011 * i as f64, 0.43);
            for x in v {
                max = max.max(x.abs());
            }
        }
    }
    eprintln!("largest single-octave sample: {max}");
    assert!(max < NOISE_BOUND, "{max}");
}

#[test]
fn early_out_grid_equals_the_full_grid() {
    let (mut with_early, mut full_ones) = (0, 0);
    for (seed, cfg) in [(11i64, hills_config(512, 4.0)), (12, hills_config(512, 1.0)), (13, hills_config(384, 2.5))] {
        let mut g = tall_generator(seed, cfg);
        let rows = rows_for(g.column_height());
        for cx in -3..3 {
            for cz in -3..3 {
                let (full, _) = g.density_grid_rows(cx, cz, rows, false);
                let (eo, cells) = g.density_grid_rows(cx, cz, rows, true);
                for col in 0..25 {
                    let b = col * rows as usize;
                    for k in 0..=cells {
                        assert_eq!(eo[b + k].to_bits(), full[b + k].to_bits(), "seed {seed} chunk {cx},{cz} column {col} row {k}");
                    }
                    // every row from the first skipped cell layer on is air in the full grid, too
                    for k in cells..rows as usize {
                        assert!(full[b + k] <= 0.0, "seed {seed} chunk {cx},{cz} column {col} row {k}: {} (cells {cells})", full[b + k]);
                    }
                }
                if cells + 1 < rows as usize {
                    with_early += 1;
                } else {
                    full_ones += 1;
                }
            }
        }
    }
    eprintln!("chunks with an early-out: {with_early}, evaluated in full: {full_ones}");
    assert!(with_early > 0, "the early-out never fired");
}

#[test]
fn early_out_blocks_equal_the_full_blocks() {
    for (seed, cfg) in [(21i64, hills_config(512, 4.0)), (22, Arc::new(mc_worldgen_config::preset("tall-mountains-classic").unwrap().gen))] {
        let mut g = tall_generator(seed, cfg.clone());
        let h = g.column_height();
        assert_eq!(h, 512);
        for cx in -2..2 {
            for cz in -2..2 {
                let mut a = vec![0u8; 256 * h];
                g.build_terrain(cx, cz, &mut a);
                let full = g.density_grid_rows(cx, cz, rows_for(h), false).0;
                let mut b = vec![0u8; 256 * h];
                g.fill_terrain(&full, &[cfg.terrain.sea_level; 256], &mut b);
                assert!(a == b, "seed {seed} chunk {cx},{cz}");
            }
        }
    }
}

#[test]
fn the_world_top_caps_the_column_and_vanilla_config_stays_128() {
    let mut g = OverworldGenerator::with_config(5, hills_config(512, 4.0));
    assert_eq!(g.column_height(), 256, "a vanilla-bounds world stops at 256");
    g.set_top(512);
    assert_eq!(g.column_height(), 512);
    g.set_top(320);
    assert_eq!(g.column_height(), 320);
    let mut v = OverworldGenerator::new(5, WorldGeneratorType::Default);
    v.set_top(512);
    assert_eq!(v.column_height(), 128);
    assert_eq!(v.generate(0, 0).blocks.len(), CHUNK_BLOCKS);
}

/// A tall config whose terrain stays under the vanilla grid is the vanilla chunk, block for block (the surface Random stream of a tall
/// column is the vanilla one).
#[test]
fn low_terrain_of_a_tall_config_is_the_vanilla_chunk() {
    let mut tall = GenConfig::vanilla(BaseKind::VanillaDefault);
    tall.terrain.max_height = 512;
    let mut t = tall_generator(31, Arc::new(tall));
    let mut v = OverworldGenerator::new(31, WorldGeneratorType::Default);
    let mut compared = 0;
    for cx in -8..8 {
        for cz in -8..8 {
            let a = v.generate(cx, cz);
            let b = t.generate(cx, cz);
            assert_eq!(b.blocks.len(), 256 * 512);
            let low = (0..16).all(|x| (0..16).all(|z| top_of(&a.blocks, 128, x, z) < 96 && top_of(&b.blocks, 512, x, z) < 96));
            if !low {
                continue;
            }
            compared += 1;
            assert_eq!(a.biomes, b.biomes);
            for x in 0..16 {
                for z in 0..16 {
                    let va = &a.blocks[(x * 16 + z) * 128..][..128];
                    let vb = &b.blocks[(x * 16 + z) * 512..][..512];
                    assert!(va == &vb[..128], "chunk {cx},{cz} column {x},{z}");
                    assert!(vb[128..].iter().all(|&id| id == 0), "chunk {cx},{cz} column {x},{z}: blocks above 128");
                }
            }
        }
    }
    assert!(compared > 10, "only {compared} low chunks");
}

#[test]
fn tall_peaks_rise_above_255_and_snow_lies_on_them() {
    let cfg = Arc::new(mc_worldgen_config::preset("tall-mountains-classic").unwrap().gen);
    let snow = cfg.surface.snow_line;
    let mut g = tall_generator(43, cfg);
    let h = g.column_height();
    let (mut highest, mut snowy, mut bare, mut tall_chunks) = (0, 0, 0, 0);
    for cx in -8..8 {
        for cz in -8..8 {
            let r = g.generate(cx, cz);
            let mut any = false;
            for x in 0..16 {
                for z in 0..16 {
                    let col = &r.blocks[(x * 16 + z) * h..][..h];
                    let top = col.iter().rposition(|&b| b != 0 && b != 9).unwrap_or(0);
                    if col[top] == block::SNOW_LAYER {
                        // a snow layer lies on a solid block at or above the snow line
                        assert!(top as i32 > snow, "snow layer at {top} below the snow line {snow}");
                        assert!(col[top - 1] != block::AIR && col[top - 1] != block::WATER);
                        snowy += 1;
                    } else if top as i32 >= snow {
                        // (a cave or ravine can open the surface: stone there stays bare)
                        bare += 1;
                    }
                    if top as i32 > 255 {
                        any = true;
                    }
                    highest = highest.max(top);
                }
            }
            tall_chunks += any as i32;
        }
    }
    eprintln!("highest block {highest}, chunks with blocks above 255: {tall_chunks}, snow layers {snowy}");
    eprintln!("columns at or above the snow line without snow: {bare}");
    assert!(highest > 300, "{highest}");
    assert!(snowy > 0 && bare * 5 < snowy, "snow {snowy}, bare {bare}");
}

/// The carvers of a tall config reach into the peaks (carved cells above y 200), and no snow layer is left floating over a carved block.
#[test]
fn caves_and_ravines_reach_up_into_tall_peaks() {
    let cfg = Arc::new(mc_worldgen_config::preset("tall-mountains-classic").unwrap().gen);
    let mut g = tall_generator(43, cfg);
    let h = g.column_height();
    let (mut high_carved, mut floating) = (0usize, 0usize);
    for cx in -8..8 {
        for cz in -8..8 {
            let mut surface = Vec::new();
            let mut blocks = vec![0u8; 256 * h];
            g.generate_stages(cx, cz, &mut blocks, &mut |stage, b| {
                if stage == 1 {
                    surface = b.to_vec();
                }
            });
            for col in 0..256 {
                let (a, b) = (&surface[col * h..][..h], &blocks[col * h..][..h]);
                for y in 200..h {
                    high_carved += (a[y] != 0 && b[y] == 0 && a[y] != block::SNOW_LAYER) as usize;
                }
                for y in 1..h {
                    floating += (b[y] == block::SNOW_LAYER && b[y - 1] == 0) as usize;
                }
            }
        }
    }
    eprintln!("cells carved above y 200: {high_carved}, floating snow layers: {floating}");
    assert!(high_carved > 100, "{high_carved}");
    assert_eq!(floating, 0);
}

fn chunk_bytes(c: &crate::chunk::Chunk) -> Vec<u8> {
    let root = c.write_nbt(0, true, &[]);
    crate::nbt::write_ref(&mc_jvm::JString::new(), &root).unwrap()
}

/// The assembly of a raw chunk: the tall layout with 128 rows is the vanilla chunk; a tall raw chunk has a high band, the height map of
/// its highest opaque blocks and full sky light above them.
#[test]
fn a_tall_raw_chunk_becomes_a_chunk_with_bands_heights_and_light() {
    use crate::chunk::Chunk;
    use crate::world::World;
    let mut v = OverworldGenerator::new(7, WorldGeneratorType::Default);
    for (cx, cz) in [(0, 0), (3, -2)] {
        let raw = v.generate(cx, cz);
        assert_eq!(chunk_bytes(&Chunk::from_blocks(&raw.blocks, cx, cz, true)), chunk_bytes(&Chunk::from_tall_blocks(&raw.blocks, cx, cz, true)));
    }

    let mut g = tall_generator(43, Arc::new(mc_worldgen_config::preset("tall-mountains-classic").unwrap().gen));
    let h = g.column_height();
    let mut checked = 0;
    for cx in -8..8 {
        for cz in -8..8 {
            let raw = g.generate(cx, cz);
            if (0..256).map(|i| top_of(&raw.blocks, h, i / 16, i % 16)).max().unwrap() < 280 {
                continue;
            }
            let c = World::chunk_from_raw(&raw, cx, cz, true, false);
            assert!(c.ext.is_some());
            assert!(c.ext.as_ref().unwrap().has_content());
            for x in 0..16usize {
                for z in 0..16usize {
                    let col = &raw.blocks[(x * 16 + z) * h..][..h];
                    let opaque = col.iter().rposition(|&b| crate::block::opacity(b as i32) != 0).map_or(0, |y| y as i32 + 1);
                    assert_eq!(c.height_map[z << 4 | x], opaque, "chunk {cx},{cz} column {x},{z}");
                    for y in 0..h as i32 {
                        assert_eq!(c.get_block(x as i32, y, z as i32), col[y as usize] as i32);
                    }
                    // sky light is full from the height map up, in every section that exists
                    for y in opaque..h as i32 {
                        if let Some(s) = c.section_at(y) {
                            assert_eq!(s.get_sky_light(x as i32, y & 15, z as i32), 15, "chunk {cx},{cz} at {x},{y},{z}");
                        }
                    }
                }
            }
            checked += 1;
        }
    }
    assert!(checked > 0);
}
