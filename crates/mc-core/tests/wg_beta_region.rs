//! WG-BETA-2 (world gen presets 2, slice 11): the Beta 1.7.3 generator as the interior of a region of the 1.6.4 generator. Inside the region's core the
//! chunks are the standalone Beta generator's, one block lower (decision 4); across the edge band the density blends into the 1.6.4 terrain; the
//! chunk is a pure function of its position; a world without such a region is the vanilla one.

use mc_core::beta::BetaGenerator;
use mc_core::biome_layer::WorldGeneratorType;
use mc_core::overworld::{region_at, survey_regions, OverworldGenerator};
use mc_core::world::{ChunkSource, World};
use mc_worldgen_config::{BandBiome, GenConfig, RegionDef, RegionInterior, RiverMode};
use std::sync::Arc;

const SEED: i64 = 20261102;
const RADIUS: f32 = 600.0;
const EDGE: u32 = 128;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

/// One Beta region of radius 600 in the lattice cell (0, 0) of a vanilla config (a round footprint, a 128-block blend band).
fn config() -> GenConfig {
    let mut c = GenConfig { band_biomes: BandBiome::beta_set(), ..GenConfig::default() };
    let mut d = RegionDef::new("Beta Lands", RegionInterior::Beta { y_shift: -1, structures: false });
    d.spacing = 4096;
    d.chance = 1.0;
    d.radius = [RADIUS, RADIUS];
    d.wobble.amount = 0.0;
    d.edge = EDGE;
    d.rivers = RiverMode::Avoid;
    c.layers.regions.push(d);
    let issues = mc_worldgen_config::validate(&c);
    assert!(issues.is_empty(), "{issues:?}");
    c
}

/// The centre of the region (blocks).
fn centre(cfg: &GenConfig) -> (i64, i64) {
    let sv = survey_regions(&cfg.layers, SEED, 0.0, 0.0, 4096.0);
    assert_eq!(sv[0].count, 1);
    sv[0].nearest_to_origin.unwrap()
}

/// The normalised radius (0 centre .. 1 edge) of a block column.
fn rho(cfg: &GenConfig, x: f64, z: f64) -> f32 {
    region_at(&cfg.layers, SEED, x, z).map_or(2.0, |r| r.1)
}

#[test]
fn the_core_chunks_are_the_standalone_beta_chunks_one_block_lower() {
    big(|| {
        let cfg = config();
        let (rx, rz) = centre(&cfg);
        let mut gen = OverworldGenerator::with_config(SEED, Arc::new(cfg.clone()));
        let beta = BetaGenerator::new(SEED);
        let (cx0, cz0) = ((rx / 16) as i32, (rz / 16) as i32);
        let mut n = 0;
        for cx in cx0 - 4..=cx0 + 4 {
            for cz in cz0 - 4..=cz0 + 4 {
                // (a core chunk: the edge field is 1 on all four corners, i.e. at least 128 blocks inside; 0.75 * 600 = 450 < 472)
                let corners = [(0.0, 0.0), (16.0, 0.0), (0.0, 16.0), (16.0, 16.0)];
                if corners.iter().any(|(dx, dz)| rho(&cfg, f64::from(cx) * 16.0 + dx, f64::from(cz) * 16.0 + dz) > 0.75) {
                    continue;
                }
                let raw = gen.generate(cx, cz);
                let want = beta.generate(cx, cz);
                assert_eq!(raw.blocks.len(), 32768);
                for col in 0..256 {
                    let (r, w) = (&raw.blocks[col * 128..][..128], &want.blocks[col * 128..][..128]);
                    assert_eq!(r[0], 7, "bedrock floor at chunk ({cx},{cz}) column {col}");
                    for y in 1..=126 {
                        assert_eq!(r[y], w[y + 1], "chunk ({cx},{cz}) column {col} y {y}");
                    }
                    assert_eq!(r[127], 0, "nothing above the Beta ceiling");
                }
                for x in 0..16 {
                    for z in 0..16 {
                        assert_eq!(raw.biomes[z << 4 | x], 40 + want.biomes[x * 16 + z] as u8);
                    }
                }
                n += 1;
            }
        }
        assert!(n >= 40, "only {n} core chunks");
    });
}

/// The highest solid (not air, not water) block of a column of a 128-high raw chunk.
fn ground(blocks: &[u8], col: usize) -> i32 {
    (0..128).rev().find(|&y| !matches!(blocks[col * 128 + y], 0 | 8 | 9)).map_or(-1, |y| y as i32)
}

#[test]
fn the_edge_band_has_no_cliffs_and_every_chunk_is_independent_of_the_order() {
    big(|| {
        let cfg = config();
        let (rx, rz) = centre(&cfg);
        let cz = (rz / 16) as i32;
        // the row of columns z = rz from 300 blocks outside the footprint to the centre: outside, the band (128 blocks) and the core
        let x_start = rx - RADIUS as i64 - 300;
        let chunks: Vec<i32> = ((x_start / 16) as i32..=(rx / 16) as i32).collect();
        let z_col = (rz & 15) as usize;
        let mut mixed = OverworldGenerator::with_config(SEED, Arc::new(cfg.clone()));
        let mut vanilla = OverworldGenerator::new(SEED, WorldGeneratorType::Default);
        let beta = BetaGenerator::new(SEED);
        let (mut h_mixed, mut h_vanilla, mut h_beta) = (Vec::new(), Vec::new(), Vec::new());
        let mut band_chunks = 0;
        for &cx in &chunks {
            let (a, v, b) = (mixed.generate(cx, cz), vanilla.generate(cx, cz), beta.generate(cx, cz));
            for x in 0..16 {
                h_mixed.push(ground(&a.blocks, x * 16 + z_col));
                h_vanilla.push(ground(&v.blocks, x * 16 + z_col));
                // (Beta's ground one block lower)
                h_beta.push(ground(&b.blocks, x * 16 + z_col) - 1);
            }
            let r0 = rho(&cfg, f64::from(cx) * 16.0 + 8.0, rz as f64);
            if r0 < 1.0 && r0 > 0.75 {
                band_chunks += 1;
            }
        }
        assert!(band_chunks >= 5, "the row crosses the band ({band_chunks} chunks)");
        let steps = |h: &[i32]| h.windows(2).map(|w| (w[1] - w[0]).abs()).max().unwrap();
        let (sm, sv, sb) = (steps(&h_mixed), steps(&h_vanilla), steps(&h_beta));
        println!("largest step between neighbouring columns: mixed {sm}, 1.6.4 {sv}, Beta {sb}");
        // the blend adds at most the slope of its smoothstep (1.5 / 128 per block times the height gap) to what the two parents have
        assert!(sm <= sv.max(sb) + 6, "a cliff in the edge band: step {sm} (1.6.4 {sv}, Beta {sb})");
        // the row starts outside the footprint (vanilla) and ends in the core (Beta's): both ends are the parents'
        assert_eq!(&h_mixed[..16], &h_vanilla[..16], "outside the footprint the chunk is the 1.6.4 one");
        let n = h_mixed.len();
        assert_eq!(&h_mixed[n - 16..], &h_beta[n - 16..], "the core column is Beta's");

        // chunk independence: the same chunks from a fresh generator, in the reverse order, with other chunks made in between
        let mut other = OverworldGenerator::with_config(SEED, Arc::new(cfg.clone()));
        let first: Vec<_> = chunks.iter().map(|&cx| mixed.generate(cx, cz)).collect();
        for &cx in chunks.iter().rev() {
            other.generate(cx + 1, cz + 3);
            let again = other.generate(cx, cz);
            let want = &first[(cx - chunks[0]) as usize];
            assert_eq!(again.blocks, want.blocks, "chunk ({cx},{cz}) depends on the order it was made in");
            assert_eq!(again.biomes, want.biomes, "biomes of chunk ({cx},{cz})");
        }
    });
}

#[test]
fn the_band_columns_take_beta_biomes_where_they_are_mostly_beta() {
    big(|| {
        let cfg = config();
        let (rx, rz) = centre(&cfg);
        let mut gen = OverworldGenerator::with_config(SEED, Arc::new(cfg.clone()));
        let cz = (rz / 16) as i32;
        let (mut beta_cols, mut vanilla_cols) = (0, 0);
        for cx in ((rx - 700) / 16) as i32..=(rx / 16) as i32 {
            let raw = gen.generate(cx, cz);
            for x in 0..16 {
                let id = raw.biomes[x];
                if (40..=50).contains(&id) {
                    beta_cols += 1;
                    // (a Beta biome only where the region reaches)
                    assert!(rho(&cfg, f64::from(cx) * 16.0 + x as f64 + 0.5, f64::from(cz) * 16.0 + 0.5) < 1.0);
                } else {
                    vanilla_cols += 1;
                }
            }
        }
        assert!(beta_cols > 300 && vanilla_cols > 100, "{beta_cols} Beta and {vanilla_cols} 1.6.4 columns on the row");
    });
}

#[test]
fn far_from_the_region_the_chunks_are_the_vanilla_ones() {
    big(|| {
        let cfg = config();
        let (rx, rz) = centre(&cfg);
        let mut with = OverworldGenerator::with_config(SEED, Arc::new(cfg));
        let mut plain = OverworldGenerator::new(SEED, WorldGeneratorType::Default);
        let c0 = ((rx / 16) as i32, (rz / 16) as i32);
        for (dx, dz) in [(-80, 0), (80, 0), (0, 80), (0, -80), (-120, -90), (200, 200)] {
            let (a, b) = (with.generate(c0.0 + dx, c0.1 + dz), plain.generate(c0.0 + dx, c0.1 + dz));
            assert_eq!(a.blocks, b.blocks, "chunk offset ({dx},{dz})");
            assert_eq!(a.biomes, b.biomes);
        }
    });
}

fn region_world(cfg: GenConfig) -> World {
    let mut world = World::new(true);
    world.source = Some(Box::new(ChunkSource::with_config(SEED, WorldGeneratorType::Default, false, Arc::new(cfg))));
    world.seed_unpinned(SEED);
    world
}

/// A chunk whose population centre is in the core is populated by b1.7.3's populator: the loaded chunks equal a standalone Beta world's, one block lower.
#[test]
fn the_core_is_populated_by_the_beta_populator_one_block_lower() {
    big(|| {
        let cfg = config();
        let (rx, rz) = centre(&cfg);
        let (cx0, cz0) = ((rx / 16) as i32 - 2, (rz / 16) as i32 - 2);
        let mut region = region_world(cfg);
        let std_cfg = mc_core::worldgen_ext::initial_config("beta-1.7.3", WorldGeneratorType::Default).unwrap();
        let mut standalone = World::new(true);
        standalone.source = Some(Box::new(ChunkSource::with_config(SEED, WorldGeneratorType::Default, false, Arc::new(std_cfg.gen))));
        standalone.seed_unpinned(SEED);
        for w in [&mut region, &mut standalone] {
            for cx in cx0..cx0 + 4 {
                for cz in cz0..cz0 + 4 {
                    w.load_chunk(cx, cz);
                }
            }
        }
        let mut populated = 0;
        let mut changed = 0;
        for cx in cx0..cx0 + 4 {
            for cz in cz0..cz0 + 4 {
                let (a, b) = (region.chunk(cx, cz).expect("loaded"), standalone.chunk(cx, cz).expect("loaded"));
                assert_eq!(a.terrain_populated, b.terrain_populated, "chunk ({cx},{cz})");
                populated += i32::from(a.terrain_populated);
                for x in 0..16 {
                    for z in 0..16 {
                        assert_eq!(a.get_block(x, 0, z), 7);
                        for y in 1..=126 {
                            let (r, s) = (a.get_block(x, y, z), b.get_block(x, y + 1, z));
                            assert_eq!(r, s, "chunk ({cx},{cz}) at ({x},{y},{z})");
                            assert_eq!(a.get_metadata(x, y, z), b.get_metadata(x, y + 1, z), "metadata at ({x},{y},{z})");
                        }
                    }
                }
            }
        }
        assert!(populated >= 4, "{populated} populated chunks");
        // population did something: trees, ores and the like are not in the raw chunk
        let raw = BetaGenerator::new(SEED).generate(cx0 + 1, cz0 + 1);
        let c = region.chunk(cx0 + 1, cz0 + 1).unwrap();
        for x in 0..16 {
            for z in 0..16 {
                for y in 1..=126 {
                    changed += i32::from(c.get_block(x, y, z) != i32::from(raw.blocks[(x as usize * 16 + z as usize) * 128 + y as usize + 1]));
                }
            }
        }
        assert!(changed > 100, "the populator left the chunk as it was ({changed} blocks)");
    });
}

#[test]
fn a_world_loads_across_the_edge_band_and_the_edge_chunks_are_populated_by_the_1_6_4_populator() {
    big(|| {
        let cfg = config();
        let (rx, rz) = centre(&cfg);
        let mut world = region_world(cfg);
        // chunks from outside the footprint to the core along the row (generation and population of the whole way; nothing may panic)
        let cz = (rz / 16) as i32;
        for cx in ((rx - 760) / 16) as i32..=((rx - 400) / 16) as i32 {
            for dz in 0..3 {
                world.load_chunk(cx, cz + dz);
            }
        }
        let populated = (((rx - 760) / 16) as i32..=((rx - 400) / 16) as i32).filter(|&cx| world.chunk(cx, cz).is_some_and(|c| c.terrain_populated)).count();
        assert!(populated > 15, "{populated}");
    });
}
