//! SEEDGEN-LOD S1: the sampler makes what the voxelizer makes of the generator's chunks (tolerance 0), the level-2-and-up heights are `corner_tops`' numbers,
//! and the same node is always the same sections.

use super::*;
use crate::biome_layer::WorldGeneratorType;
use crate::lod_vox::{commit_columns, voxelize_chunk};
use crate::overworld::RawChunk;
use crate::world::World;
use mc_lod::LodStore;
use mc_worldgen_config::{biome, BaseKind};

fn info(seed: i64, config: GenConfig, bounds: WorldBounds) -> SeedInfo {
    SeedInfo::new(seed, Arc::new(config), bounds)
}

fn vanilla(seed: i64) -> SeedInfo {
    info(seed, GenConfig::vanilla(WorldGeneratorType::Default), WorldBounds::VANILLA)
}

/// Rough terrain everywhere, 3x the peaks, a 384 high grid in a world that is 384 high.
fn amplified(seed: i64) -> SeedInfo {
    let mut g = GenConfig::vanilla(BaseKind::VanillaDefault);
    g.terrain.max_height = 384;
    g.terrain.height_scale = 3.0;
    info(seed, g, WorldBounds { min_y: 0, max_y: 384 })
}

/// The tall world: 512 high, a Deep below 0, hills only so the columns are tall.
fn tall(seed: i64) -> SeedInfo {
    let mut g = GenConfig::vanilla(BaseKind::VanillaDefault);
    g.layers.biome_table = vec![(biome::EXTREME_HILLS, 1.0)];
    g.terrain.max_height = 512;
    g.terrain.height_scale = 4.0;
    info(seed, g, WorldBounds::TALL)
}

/// What the voxelizer makes of the chunk the generator's stages 0 and 1 make (no caves, no population), with `populateHeightMap`'s light.
fn reference(i: &SeedInfo, cx: i32, cz: i32) -> ChunkColumn {
    let mut g = OverworldGenerator::with_config(i.seed, i.config.clone());
    g.set_top(i.bounds.max_y);
    let mut blocks = vec![0u8; 256 * g.column_height()];
    let biomes = g.generate_base(cx, cz, &mut blocks, &mut |_, _| {});
    let meta = g.take_meta();
    let _ = g.take_band_cells();
    let mut ids = [0u8; 256];
    for (o, b) in ids.iter_mut().zip(biomes.iter()) {
        *o = *b as u8;
    }
    let raw = RawChunk { blocks, biomes: ids, random_after: None, bands: None, meta };
    let mut chunk = World::chunk_from_raw(&raw, cx, cz, true, false);
    voxelize_chunk(&mut chunk, 0, true, i.stamp())
}

/// The slab of row `sy` of a column (rows outside what the column holds are absent).
fn row(c: &ChunkColumn, sy: i32) -> Option<&[Voxel]> {
    let i = sy.checked_sub(c.min_sy)?;
    c.slabs.get(usize::try_from(i).ok()?)?.as_deref()
}

/// The slab of row `sy` as the sampler lights it: the air above row 0 is at least `SEED_SHADE_SKY`.
fn shaded(sy: i32, slab: &[Voxel]) -> Vec<Voxel> {
    slab.iter()
        .enumerate()
        .map(|(i, &v)| {
            let y = sy * 32 + (i >> 8) as i32;
            if y > 0 && voxel::block_id(v) == 0 && voxel::sky_light(v) < SEED_SHADE_SKY {
                voxel::with_light(v, SEED_SHADE_SKY, voxel::block_light(v))
            } else {
                v
            }
        })
        .collect()
}

fn shade_column(mut c: ChunkColumn) -> ChunkColumn {
    let min_sy = c.min_sy;
    for (i, slab) in c.slabs.iter_mut().enumerate() {
        if let Some(v) = slab {
            *v = shaded(min_sy + i as i32, v).into_boxed_slice();
        }
    }
    c
}

/// The air under an overhang (straight-down light 0) is shaded, not black; the air in the open and the water keep the light they had.
#[test]
fn air_under_an_overhang_keeps_the_shade_floor_and_water_its_falloff() {
    assert_eq!(SAMPLER_VERSION, 9, "F2 (the column planes) after V2-7: the near seed land is the populated chunks (L-d before: the decorator's tall grass)");
    let (mut covered, mut open_air, mut water_dim) = (0, 0, 0);
    for seed in 1..=3i64 {
        let i = tall(seed * 104729);
        let mut s = Sampler::new(&i).unwrap();
        // (hills of 4x the height have overhangs; chunks are scanned until a few are found)
        for (cx, cz) in (-8..8).flat_map(|x| (-8..8).map(move |z| (x, z))) {
            if covered >= 50 && seed > 1 {
                break;
            }
            let c = s.column_with(cx, cz, false);
            for col in 0..256usize {
                let (x, z) = (col & 15, col >> 4);
                // the column top-down: has an opaque block (stone) been passed yet
                let mut under = false;
                for sy in (c.min_sy..=(i.bounds.max_y - 1).div_euclid(32)).rev() {
                    let Some(slab) = row(&c, sy) else { continue };
                    for vy in (0..32usize).rev() {
                        let y = sy * 32 + vy as i32;
                        let v = slab[vy << 8 | z << 4 | x];
                        let id = voxel::block_id(v);
                        if id == 0 {
                            if y == 0 {
                                continue;
                            }
                            assert!(voxel::sky_light(v) >= SEED_SHADE_SKY, "air at ({x},{y},{z}) of chunk ({cx},{cz}) is lit {}", voxel::sky_light(v));
                            if under {
                                covered += 1;
                            } else {
                                assert_eq!(voxel::sky_light(v), 15, "open air stays full");
                                open_air += 1;
                            }
                        } else if id == 9 {
                            if voxel::sky_light(v) < SEED_SHADE_SKY {
                                water_dim += 1;
                            }
                        } else {
                            under = true;
                        }
                    }
                }
            }
        }
    }
    assert!(covered > 0, "the tall hills have overhangs: {covered}");
    assert!(open_air > 0);
    let _ = water_dim; // (deep water stays under the floor: the falloff is the old one, level_zero_equals... compares it)
}

#[test]
fn level_zero_equals_the_voxelized_generated_chunk() {
    let mut rows_checked = 0;
    for (name, make) in [("vanilla", vanilla as fn(i64) -> SeedInfo), ("amplified", amplified), ("tall", tall)] {
        for seed in 1..=8i64 {
            let i = make(seed * 7919);
            let mut s = Sampler::new(&i).expect("supported");
            for (cx, cz) in [(0, 0), (-5, 3), (20, -17)] {
                let mine = s.column_with(cx, cz, false);
                let want = reference(&i, cx, cz);
                for sy in mine.min_sy..=(i.bounds.max_y - 1).div_euclid(32) {
                    if sy < 0 {
                        // the Deep is not made (slice S7)
                        assert!(row(&mine, sy).is_none(), "{name} seed {seed} chunk ({cx},{cz}) row {sy}: the Deep is absent");
                        continue;
                    }
                    let (a, b) = (row(&mine, sy), row(&want, sy));
                    assert_eq!(a.is_some(), b.is_some(), "{name} seed {seed} chunk ({cx},{cz}) row {sy}: present");
                    if let (Some(a), Some(b)) = (a, b) {
                        // (the sampler's one difference: its air keeps the shade floor, the voxelizer's under an overhang is 0)
                        let b = &shaded(sy, b);
                        let bad = a.iter().zip(b).position(|(x, y)| x != y);
                        assert!(bad.is_none(), "{name} seed {seed} chunk ({cx},{cz}) row {sy}: voxel {:?} is {:x?}, the chunk's is {:x?}", bad, bad.map(|i| a[i]), bad.map(|i| b[i]));
                        rows_checked += 1;
                    }
                }
            }
        }
    }
    assert!(rows_checked > 150, "{rows_checked} rows compared");
}

#[test]
fn the_tall_world_has_tall_columns_and_no_deep_rows() {
    let mut highest = 0;
    for seed in 5..9 {
        let i = tall(seed);
        let mut s = Sampler::new(&i).unwrap();
        for cx in (-8..8).step_by(2) {
            for cz in (-8..8).step_by(3) {
                let c = s.column(cx, cz);
                assert_eq!(c.min_sy, -4, "the column starts at the bottom of the world");
                assert!(c.slabs[..4].iter().all(Option::is_none), "no Deep row");
                highest = highest.max(c.slabs.iter().rposition(Option::is_some).map_or(0, |p| p as i32 + c.min_sy));
            }
        }
    }
    assert!(highest >= 3, "hills reach row {highest} (y {}) in a 512 high world", highest * 32);
    let i = tall(5);
    let mut s = Sampler::new(&i).unwrap();
    // a node holds the same rows, none below 0
    let n = s.node(0, 0, 1);
    assert!(n.keys().all(|&sy| sy >= 0) && !n.is_empty());
}

/// The level-1 node equals the mips of the level-0 sections that real chunks (the generated chunks, voxelized) make: the chain a Real cache goes through.
#[test]
fn level_one_equals_the_mips_of_the_real_chain() {
    for i in [vanilla(31), amplified(32), tall(33)] {
        let dir = tempfile::tempdir().unwrap();
        let store = LodStore::open(dir.path(), 0).unwrap();
        let (x1, z1) = (-1, 2);
        // (the real chain here is the voxelizer's chunks with the sampler's shade floor on their air: the one difference of the two)
        let cols: Vec<ChunkColumn> = (0..16).map(|k| shade_column(reference(&i, x1 * 4 + (k & 3), z1 * 4 + (k >> 2)))).collect();
        commit_columns(&store, &cols, 1).unwrap();
        let mut s = Sampler::new(&i).unwrap();
        s.freeze = false;
        let mine = s.node(1, x1, z1);
        let mut compared = 0;
        for sy in 0..8 {
            let key = SectionKey::new(0, 1, x1, sy, z1);
            // (a row of real air is stored as known air now; the seed makes no section for it)
            let real = store.get(key).unwrap().filter(|r| !r.is_all_air());
            match (mine.get(&sy), real) {
                (Some(a), Some(b)) => {
                    // (the air of the two differs in its biome, "no data" or known: only the blocks and the light have to agree)
                    let norm = |s: &Section| s.to_dense().into_iter().map(|v| if voxel::is_air(v) { v & 0xFF00_0000 } else { v }).collect::<Vec<_>>();
                    assert_eq!(norm(a), norm(&b), "row {sy}");
                    assert_eq!((a.source, b.source), (Source::Seed, Source::Real));
                    compared += 1;
                }
                (None, None) => {}
                (a, b) => panic!("row {sy}: seed {:?}, real {:?}", a.is_some(), b.is_some()),
            }
        }
        assert!(compared >= 1);
    }
}

#[test]
fn level_two_heights_are_corner_tops() {
    for i in [vanilla(41), amplified(42), tall(43)] {
        let mut s = Sampler::new(&i).unwrap();
        let mut g = OverworldGenerator::with_config(i.seed, i.config.clone());
        g.set_top(i.bounds.max_y);
        for level in [2u8, 3, 5] {
            let (x, z) = (3, -2);
            let hs = s.heights(level, x, z);
            for (vx, vz) in [(0, 0), (1, 0), (5, 9), (31, 31), (17, 3)] {
                let (wx, wz) = sample_block(level, x, vx, z, vz);
                assert_eq!(wx % 4, 0);
                let (ground, surface) = g.corner_tops(wx >> 4, wz >> 4);
                let n = (((wx & 15) / 4) | ((wz & 15) / 4) << 2) as usize;
                assert_eq!(hs[vz as usize * 32 + vx as usize], (ground[n], surface[n]), "L{level} voxel ({vx},{vz})");
            }
        }
    }
}

/// A far node shows the surface: in every column the highest voxel is the one holding the surface height.
#[test]
fn far_nodes_stand_on_their_heights() {
    let i = tall(51);
    let mut s = Sampler::new(&i).unwrap();
    for level in [2u8, 4] {
        let hs = s.heights(level, 1, 1);
        let node = s.node(level, 1, 1);
        assert!(!node.is_empty());
        let mut checked = 0;
        for vz in (0..32).step_by(5) {
            for vx in (0..32).step_by(3) {
                let (_, surface) = hs[vz * 32 + vx];
                let want = (surface as i64) >> level;
                let top = node.iter().flat_map(|(&sy, sec)| (0..32usize).filter(move |&vy| !voxel::is_air(sec.get(vx, vy, vz))).map(move |vy| sy as i64 * 32 + vy as i64)).max();
                assert_eq!(top, Some(want), "L{level} column ({vx},{vz}) surface {surface}");
                checked += 1;
            }
        }
        assert!(checked > 40);
        // (stone is under the surface, all the way down to y 0)
        assert!(node.contains_key(&0));
        assert!(node.keys().all(|&sy| sy >= 0));
    }
}

#[test]
fn the_same_node_is_the_same_sections_in_any_order() {
    let i = vanilla(61);
    let nodes = [(0u8, 2, 3), (1, -2, 0), (2, 0, 0), (3, 1, -1), (5, 0, 0)];
    let mut a = Sampler::new(&i).unwrap();
    let first: Vec<_> = nodes.iter().map(|&(l, x, z)| a.node(l, x, z)).collect();
    let mut b = Sampler::new(&i).unwrap();
    for (k, &(l, x, z)) in nodes.iter().enumerate().rev() {
        let again = b.node(l, x, z);
        assert_eq!(again.len(), first[k].len());
        for (sy, s) in &again {
            let w = &first[k][sy];
            assert_eq!((s.version(), s.source, s.stamp, s.edges()), (w.version(), w.source, w.stamp, w.edges()), "{l},{x},{z} row {sy}");
        }
    }
}

#[test]
fn a_cold_biome_freezes_and_a_warm_one_does_not() {
    let mut g = GenConfig::vanilla(BaseKind::VanillaDefault);
    g.layers.biome_table = vec![(biome::ICE_PLAINS, 1.0)];
    let cold = info(71, g.clone(), WorldBounds::VANILLA);
    let mut warm_cfg = g;
    warm_cfg.layers.biome_table = vec![(biome::PLAINS, 1.0)];
    let warm = info(71, warm_cfg, WorldBounds::VANILLA);
    let (mut snow, mut ice) = (0, 0);
    for (name, i) in [("cold", &cold), ("warm", &warm)] {
        let mut s = Sampler::new(i).unwrap();
        for (cx, cz) in [(0, 0), (4, 4), (-3, 9), (10, -6)] {
            let frozen = s.column(cx, cz);
            let plain = s.column_with(cx, cz, false);
            let (mut n_snow, mut n_ice) = (0, 0);
            for (si, (a, b)) in frozen.slabs.iter().zip(&plain.slabs).enumerate() {
                let (Some(a), Some(b)) = (a, b) else {
                    assert_eq!(a.is_some(), b.is_some(), "{name}: the freeze adds or removes no row");
                    continue;
                };
                for (i, (&fa, &fb)) in a.iter().zip(b.iter()).enumerate() {
                    if fa == fb {
                        continue;
                    }
                    let (id_a, id_b) = (voxel::block_id(fa), voxel::block_id(fb));
                    match (id_a, id_b) {
                        (78, 0) => {
                            n_snow += 1;
                            // a snow layer lies on a block that is there (never on ice, never in the air)
                            let (y, z, x) = (i >> 8, (i >> 4) & 15, i & 15);
                            if y > 0 {
                                let below = voxel::block_id(a[(y - 1) << 8 | z << 4 | x]);
                                assert!(below != 0 && below != 79, "snow on {below}");
                            }
                        }
                        (79, 8) | (79, 9) => n_ice += 1,
                        _ => panic!("{name}: row {si} voxel {i}: {id_b} became {id_a}"),
                    }
                }
            }
            if name == "warm" {
                assert_eq!((n_snow, n_ice), (0, 0), "a warm biome keeps its water and bare ground");
            }
            snow += n_snow;
            ice += n_ice;
        }
    }
    assert!(snow > 500, "snow layers: {snow}");
    let _ = ice;
}

#[test]
fn the_stamp_follows_the_config_the_bounds_and_the_seed() {
    let a = vanilla(1);
    assert_eq!(a.stamp(), vanilla(1).stamp());
    assert_ne!(a.stamp(), vanilla(2).stamp());
    assert_ne!(a.stamp(), amplified(1).stamp());
    let mut b = a.clone();
    b.bounds = WorldBounds::TALL;
    assert_ne!(a.stamp(), b.stamp());
}

/// COMPAT audit 1116 (2): the stamp hashes the default-stripped config text, so it does not move when a config field that holds its default is added
/// (a stripped document, which an older build wrote, reads back with the default filled in and stamps the same), and it is not the Debug text's hash.
#[test]
fn the_stamp_ignores_default_fields_and_is_not_the_debug_hash() {
    let a = vanilla(1);
    let doc = WorldgenConfig::new("x", BaseKind::VanillaDefault, (*a.config).clone());
    let stripped: serde_json::Value = serde_json::from_str(&doc.version_file_json()).unwrap();
    let back = WorldgenConfig::from_value(stripped).expect("a stripped version file reads");
    let b = SeedInfo::new(1, Arc::new(back.gen), a.bounds);
    assert_eq!(a.stamp(), b.stamp());
    let fnv = |text: &str| {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in text.bytes() {
            h = (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01B3);
        }
        (h ^ (h >> 32)) as u32
    };
    let debug = format!("{:?}|{}..{}|{ENGINE_VERSION}|{SAMPLER_VERSION}|{}", a.config, a.bounds.min_y, a.bounds.max_y, a.seed);
    assert_ne!(a.stamp(), fnv(&debug));
    let hashed = format!("{}|{}..{}|{ENGINE_VERSION}|{SAMPLER_VERSION}|{}", doc.hash_input(), a.bounds.min_y, a.bounds.max_y, a.seed);
    assert_eq!(a.stamp(), fnv(&hashed));
}

/// The highest non-air voxel of the column `(vx, vz)` of a node, `(row, y)` as a voxel row index.
fn top_voxel(node: &BTreeMap<i32, Section>, vx: usize, vz: usize) -> Option<Voxel> {
    node.iter().rev().find_map(|(_, sec)| (0..32usize).rev().map(|vy| sec.get(vx, vy, vz)).find(|&v| !voxel::is_air(v)))
}

/// L12: a world that is Beta 1.7.3 everywhere is made: its surface, at every level, with the 11 Beta climate biomes.
#[test]
fn a_beta_world_is_sampled() {
    let mut g = GenConfig::vanilla(BaseKind::VanillaDefault);
    g.beta = Some(mc_worldgen_config::BetaTerrain {});
    g.band_biomes = mc_worldgen_config::BandBiome::beta_set();
    let i = info(1, g, WorldBounds::VANILLA);
    assert!(i.supported() && vanilla(1).supported());
    let mut s = Sampler::new(&i).unwrap();
    for level in [0u8, 1, 3] {
        let n = s.node(level, 2, -1);
        assert!(!n.is_empty() && n.contains_key(&0), "level {level}");
        // every column has a top, and its biome is one of Beta's (ids 40..=50)
        for (vx, vz) in [(0, 0), (7, 13), (31, 31)] {
            let t = top_voxel(&n, vx, vz).unwrap_or_else(|| panic!("level {level}: column ({vx},{vz}) is empty"));
            assert!((40..=50).contains(&voxel::biome(t)), "level {level}: biome {}", voxel::biome(t));
        }
    }
    // (the Beta chunk's surface is 128 blocks tall at the most)
    let n = s.node(0, 0, 0);
    assert!(n.keys().all(|&sy| sy <= 3));
    // the same chunk twice: a pure function
    assert_eq!(s.column(5, 5).slabs, Sampler::new(&i).unwrap().column(5, 5).slabs);
}

/// L12: a world with a Beta region (Wonders, Beta Lands): the region's chunks are Beta's, the rest of the world the 1.6.4 generator's; every level works
/// on both sides of the edge.
#[test]
fn a_world_with_a_beta_region_is_sampled() {
    use mc_worldgen_config::{BandBiome, RegionDef, RegionInterior, RiverMode};
    big(|| {
        let mut c = GenConfig { band_biomes: BandBiome::beta_set(), ..GenConfig::default() };
        let mut d = RegionDef::new("Beta Lands", RegionInterior::Beta { y_shift: -1, structures: false });
        d.spacing = 4096;
        d.chance = 1.0;
        d.radius = [600.0, 600.0];
        d.wobble.amount = 0.0;
        d.edge = 128;
        d.rivers = RiverMode::Avoid;
        c.layers.regions.push(d);
        let seed = 20261102;
        let sv = crate::overworld::survey_regions(&c.layers, seed, 0.0, 0.0, 4096.0);
        let (rx, rz) = sv[0].nearest_to_origin.expect("the region");
        let i = info(seed, c, WorldBounds::VANILLA);
        assert!(i.supported());
        let mut s = Sampler::new(&i).unwrap();
        assert!(s.gen.has_beta_regions());
        let (cx, cz) = ((rx / 16) as i32, (rz / 16) as i32);
        // the region's middle: Beta's biomes at level 0 (a node is 2 x 2 chunks) ...
        let n = s.node(0, cx.div_euclid(2), cz.div_euclid(2));
        assert!(!n.is_empty());
        let t = top_voxel(&n, ((cx & 1) * 16 + 3) as usize, ((cz & 1) * 16 + 3) as usize).expect("a top");
        assert!((40..=50).contains(&voxel::biome(t)), "biome {}", voxel::biome(t));
        // ... and at level 2 (8 x 8 chunks: 4 blocks a voxel)
        let n2 = s.node(2, cx.div_euclid(8), cz.div_euclid(8));
        let (vx, vz) = ((((cx.rem_euclid(8)) * 16 + 3) / 4) as usize, (((cz.rem_euclid(8)) * 16 + 3) / 4) as usize);
        let t2 = top_voxel(&n2, vx, vz).expect("a far top");
        assert!((40..=50).contains(&voxel::biome(t2)), "far biome {}", voxel::biome(t2));
        // far outside the region: the 1.6.4 generator's chunks (no Beta biome), and the same sections as a world without the region would give
        let far = s.node(0, 400, 400);
        assert!(!far.is_empty());
        assert!(top_voxel(&far, 1, 1).is_some_and(|v| voxel::biome(v) < 40));
    });
}

/// L12: every preset the game ships is sampled (nothing is rejected): a level 0, 1 and a far node of each, no panic, a ground row.
#[test]
fn every_shipped_preset_is_sampled() {
    big(|| {
        let ids: Vec<&str> = mc_worldgen_config::preset_ids().chain(mc_worldgen_config::LEGACY_PRESET_IDS).collect();
        assert!(ids.len() > 20);
        for id in ids {
            let cfg = mc_worldgen_config::preset(id).unwrap_or_else(|| panic!("preset {id}"));
            let bounds = if id.contains("tall") || cfg.gen.terrain.max_height > 256 { WorldBounds::TALL } else { WorldBounds::VANILLA };
            let i = info(7, cfg.gen, bounds);
            let mut s = Sampler::new(&i).unwrap_or_else(|| panic!("{id}: the sampler rejects it"));
            for (level, x, z) in [(0u8, 0, 0), (1, 0, 0), (3, -1, 2)] {
                let n = s.node(level, x, z);
                assert!(!n.is_empty(), "{id}: level {level} node is empty");
            }
        }
    });
}

/// LOD world id: the identity stamp of the world's folder rides at the end of the wire form; a world with none is the world of today (same bytes, same key), an
/// older client that reads the new form still gets the seed and the config, and the stamp is part of the cache key of the world but not of the section stamp.
#[test]
fn the_world_id_rides_the_wire_form_and_names_the_world() {
    let plain = vanilla(5);
    assert_eq!(plain.world_id, None);
    let a = vanilla(5).with_world_id(Some(0xAAAA_BBBB_CCCC_DDDD));
    let b = vanilla(5).with_world_id(Some(0x1111_2222_3333_4444));
    let back = SeedInfo::from_wire(&a.to_wire()).expect("decodes");
    assert_eq!(back.world_id, Some(0xAAAA_BBBB_CCCC_DDDD));
    assert_eq!((back.seed, back.stamp()), (5, plain.stamp()), "the stamp of the sections does not change");
    assert_eq!(SeedInfo::from_wire(&plain.to_wire()).unwrap().world_id, None, "no stamp on the wire: none");
    // the key: the same seed and bounds with another stamp is another world; none is the key of before
    assert_ne!(a.world64(), b.world64());
    assert_ne!(a.world64(), plain.world64());
    assert_eq!(SeedInfo::from_wire(&a.to_wire()).unwrap().world64(), a.world64());
    assert_eq!(SeedInfo::from_wire(&plain.to_wire()).unwrap().world64(), fnv64(&format!("{}..{}|{}", plain.bounds.min_y, plain.bounds.max_y, plain.seed)));
    assert_eq!(a.lineage64(), plain.lineage64(), "the config's identity is not the world's");
    // an older client reads the deflated config from byte 24 on and ignores what follows it
    let mut json = Vec::new();
    std::io::Read::read_to_end(&mut flate2::read::ZlibDecoder::new(&a.to_wire()[24..]), &mut json).expect("an older reader copes with the trailer");
    assert!(!json.is_empty());
    // a zero stamp is none; a cut trailer is junk after the config (ignored, no stamp)
    let mut zero = a.to_wire();
    let n = zero.len();
    zero[n - 8..].fill(0);
    assert_eq!(SeedInfo::from_wire(&zero).unwrap().world_id, None);
    let whole = a.to_wire();
    assert_eq!(SeedInfo::from_wire(&whole[..whole.len() - 3]).expect("the config is whole").world_id, None);
}

/// LOD world id: the stamp is made once per world folder and read back; a folder made anew has another.
#[test]
fn the_world_id_file_is_made_once_per_world_folder() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(read_world_id(dir.path()), None);
    let id = read_or_create_world_id(dir.path()).expect("saved");
    assert_ne!(id, 0);
    assert_eq!(read_or_create_world_id(dir.path()), Some(id));
    assert_eq!(read_world_id(dir.path()), Some(id));
    let again = tempfile::tempdir().unwrap();
    assert_ne!(read_or_create_world_id(again.path()), Some(id), "a world made anew");
    // a folder that is not there cannot hold one
    assert_eq!(read_or_create_world_id(&dir.path().join("missing")), None);
    // an unreadable file is made again
    std::fs::write(dir.path().join(WORLD_ID_FILE), "not hex").unwrap();
    assert!(read_or_create_world_id(dir.path()).is_some());
}

/// L4: what a server sends is what a client reads: the same seed, bounds and config (the stamp and a generated chunk agree), for the shipped presets too;
/// bytes that are wrong, truncated or of another engine are refused.
#[test]
fn the_wire_form_round_trips_and_refuses_bad_bytes() {
    big(|| {
        let mut worlds = vec![vanilla(5), amplified(6), tall(7)];
        for id in ["wonders", "beta-1.7.3", "tall-mountains", "volcano"] {
            if let Some(cfg) = mc_worldgen_config::preset(id) {
                worlds.push(info(8, cfg.gen, WorldBounds::TALL));
            }
        }
        for w in worlds {
            let bytes = w.to_wire();
            let back = SeedInfo::from_wire(&bytes).expect("decodes");
            assert_eq!((back.seed, back.bounds), (w.seed, w.bounds));
            assert_eq!(back.stamp(), w.stamp(), "the stamp (a hash of the whole config) is the same");
            assert_eq!(*back.config, *w.config);
            // the world it makes is the same
            let (a, b) = (Sampler::new(&w).unwrap().column(3, -4), Sampler::new(&back).unwrap().column(3, -4));
            assert_eq!(a.slabs, b.slabs);
        }
        let good = vanilla(5).to_wire();
        assert!(SeedInfo::from_wire(&good[..good.len() / 2]).is_none(), "truncated");
        assert!(SeedInfo::from_wire(&good[..10]).is_none());
        assert!(SeedInfo::from_wire(&[]).is_none());
        let mut other_engine = good.clone();
        other_engine[19] ^= 0x7F;
        assert!(SeedInfo::from_wire(&other_engine).is_none(), "another engine version");
        let mut other_sampler = good.clone();
        other_sampler[23] ^= 0x7F;
        // (lod-fix3 M3: the sampler runs on the client, a server one sampler build older or newer still gives the client its seed terrain, stamped with the client's own version)
        let from_older_server = SeedInfo::from_wire(&other_sampler).expect("another sampler version still decodes");
        assert_eq!(from_older_server.stamp(), SeedInfo::from_wire(&good).unwrap().stamp(), "the stamp is the client's own sampler version, not the wire's");
        let mut bad_bounds = good.clone();
        bad_bounds[11] = 7;
        assert!(SeedInfo::from_wire(&bad_bounds).is_none(), "bounds that are not a multiple of 16");
        let mut garbage = good.clone();
        for b in garbage[24..].iter_mut() {
            *b = 0xA5;
        }
        assert!(SeedInfo::from_wire(&garbage).is_none());
    });
}

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

/// A node far from anything the generator reads, at the edge of the world's x range: no panic, plausible rows.
#[test]
fn nodes_far_from_the_origin_and_at_every_level_work() {
    let i = vanilla(81);
    let mut s = Sampler::new(&i).unwrap();
    for level in 0..=MAX_LEVEL.min(7) {
        let n = s.node(level, -3, 100 >> level);
        assert!(n.keys().all(|&sy| sy >= 0));
        assert!(n.contains_key(&0), "level {level}: the lowest row (bedrock) is there");
    }
}

/// lod-fix3 M4: a world with a Beta region cut the canopies of EVERY chunk edge (the neighbours had no forest biome world-wide); only the chunks that are Beta's, wholly
/// or in part, have none now, and the chunk itself plants by the same biome its neighbours read.
#[test]
fn a_beta_region_takes_the_forest_only_from_the_chunks_it_touches() {
    use mc_worldgen_config::{BandBiome, RegionDef, RegionInterior, RiverMode};
    big(|| {
        let mut c = GenConfig { band_biomes: BandBiome::beta_set(), ..GenConfig::default() };
        let mut d = RegionDef::new("Beta Lands", RegionInterior::Beta { y_shift: -1, structures: false });
        d.spacing = 4096;
        d.chance = 1.0;
        d.radius = [600.0, 600.0];
        d.wobble.amount = 0.0;
        d.edge = 128;
        d.rivers = RiverMode::Avoid;
        c.layers.regions.push(d);
        let seed = 20261102;
        let sv = crate::overworld::survey_regions(&c.layers, seed, 0.0, 0.0, 4096.0);
        let (rx, rz) = sv[0].nearest_to_origin.expect("the region");
        let i = info(seed, c, WorldBounds::VANILLA);
        let mut s = forested(&i);
        assert!(s.gen.has_beta_regions());
        // the region's middle: Beta's chunk, no seed forest
        assert_eq!(s.forest_biome((rx / 16) as i32, (rz / 16) as i32), 255);
        // chunks of the 1.6.4 land far from it: a real biome, the biome source's (the same answer the neighbours of a chunk get, whatever side asks)
        let mut real = 0;
        for k in 0..8 {
            let (cx, cz) = (800 + k * 3, 800 - k * 5);
            assert!(!s.gen.beta_touches(cx, cz));
            let b = s.forest_biome(cx, cz);
            assert_eq!(b, s.gen.biome_source.get_biomes(cx * 16 + 8, cz * 16 + 8, 1, 1)[0] as u8);
            real += i32::from(b != 255);
        }
        assert_eq!(real, 8, "the cut was world-wide");
    });
}

// ---- LOD v2 forests (`forest.rs`, docs/extensions/lod/FORESTS.md). The sampler of this crate's unit tests has them off (`Sampler::new`): these switch them on.

fn forested(i: &SeedInfo) -> Sampler {
    let mut s = Sampler::new(i).unwrap();
    s.forests = true;
    s
}

fn is_block(v: Voxel, id: u8) -> bool {
    !voxel::is_air(v) && voxel::block_id(v) as u32 == id as u32
}

fn count_block(node: &BTreeMap<i32, Section>, id: u8) -> usize {
    node.values().map(|sec| (0..mc_lod::SECTION_VOLUME).filter(|&i| is_block(sec.get_index(i), id)).count()).sum()
}

/// Every voxel whose block differs between `on` and `off` is a leaf or a log in what was air (the light under a canopy differs too: not compared).
fn only_trees_differ(on: &BTreeMap<i32, Section>, off: &BTreeMap<i32, Section>, swap_ok: bool) {
    for (sy, a) in on {
        for i in 0..mc_lod::SECTION_VOLUME {
            let (va, vb) = (a.get_index(i), off.get(sy).map_or(voxel::OPEN_AIR, |b| b.get_index(i)));
            if voxel::state(va) != voxel::state(vb) {
                // (L-d: and the tall grass of level 0, in what was air)
                let tree = is_block(va, forest::LEAVES) || is_block(va, forest::LOG) || (is_block(va, 31) && voxel::is_air(vb));
                assert!(tree, "row {sy} voxel {i}: {va:x?} over {vb:x?} is not a tree");
                // (levels 4 and up: a canopy that lies inside its ground voxel is that voxel's own top)
                assert!(swap_ok || voxel::is_air(vb), "row {sy} voxel {i}: a tree replaced {vb:x?}");
            }
        }
    }
    for sy in off.keys() {
        assert!(on.contains_key(sy), "row {sy} vanished with the forests on");
    }
}

/// The first node of `level` around the origin whose forested version holds leaves (the vanilla seed's forests are never far).
fn a_forest_node(i: &SeedInfo, level: u8) -> (i32, i32) {
    let mut s = forested(i);
    // (nodes 256 blocks apart at the fine levels: a forest is a few hundred blocks wide)
    let stride = match level {
        0 => 8,
        1..=3 => 2,
        _ => 1,
    };
    for r in 0..12i32 {
        for x in -r..=r {
            for z in -r..=r {
                if x.abs().max(z.abs()) == r && count_block(&s.node(level, x * stride, z * stride), forest::LEAVES) > 40 {
                    return (x * stride, z * stride);
                }
            }
        }
    }
    panic!("no forest in 24 x 24 nodes of level {level}");
}

#[test]
fn forests_off_is_the_bare_land_and_on_adds_only_trees() {
    let i = vanilla(4242);
    for level in [0u8, 2, 3, 4, 5] {
        let (x, z) = a_forest_node(&i, level);
        // (without the freeze: at level 0 the snow of a cold forest lies on the canopies instead of the ground)
        let (mut a, mut b) = (forested(&i), Sampler::new(&i).unwrap());
        (a.freeze, b.freeze) = (false, false);
        let (on, off) = (a.node(level, x, z), b.node(level, x, z));
        assert_eq!(count_block(&off, forest::LEAVES) + count_block(&off, forest::LOG), 0, "level {level}: the bare land has no trees");
        only_trees_differ(&on, &off, level >= FOREST_STATS_LEVEL);
        if level == 0 {
            assert!(count_block(&on, forest::LOG) > 0, "level 0 has trunks");
        } else {
            assert_eq!(count_block(&on, forest::LOG), 0, "level {level}: canopies only");
        }
        // the same node again, from a fresh sampler and after other nodes: the same sections
        let mut again = forested(&i);
        again.freeze = false;
        let _ = again.node(level, x + 1, z);
        let b = again.node(level, x, z);
        assert_eq!(on.len(), b.len());
        for (sy, s) in &on {
            assert!((0..mc_lod::SECTION_VOLUME).all(|k| s.get_index(k) == b[sy].get_index(k)), "level {level} row {sy} is not deterministic");
        }
    }
}

#[test]
fn level_zero_seed_land_gets_the_decorators_tall_grass_on_grass_only_and_the_same_every_time() {
    // L-d (user 2026-11-21, playtest 0.7.18): the near LOD had bare grass where the real chunks have tufts
    let i = vanilla(4242);
    let (x, z) = a_forest_node(&i, 0);
    let mut s = forested(&i);
    s.freeze = false;
    let (mut grass, mut again) = (0, 0);
    let mut first = Vec::new();
    for (qx, qz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
        let (cx, cz) = (x * 2 + qx, z * 2 + qz);
        let _ = s.column(cx, cz);
        let h = s.height;
        for c in 0..256usize {
            for y in 1..h {
                if s.buf[c * h + y] == 31 {
                    grass += 1;
                    assert_eq!(s.buf[c * h + y - 1], 2, "chunk ({cx},{cz}) column {c}: tall grass on block {}", s.buf[c * h + y - 1]);
                    // (a canopy may stand over it: the try only needs its own cell free)
                    first.push((cx, cz, c, y));
                }
            }
        }
    }
    assert!(grass > 20, "a forest node's chunks hold some tall grass: {grass}");
    // (a fresh sampler, other chunks first: the same plants)
    let mut s2 = forested(&i);
    s2.freeze = false;
    let _ = s2.column(x * 2 + 5, z * 2 + 3);
    let mut second = Vec::new();
    for (qx, qz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
        let (cx, cz) = (x * 2 + qx, z * 2 + qz);
        let _ = s2.column(cx, cz);
        let h = s2.height;
        for c in 0..256usize {
            for y in 1..h {
                if s2.buf[c * h + y] == 31 {
                    again += 1;
                    second.push((cx, cz, c, y));
                }
            }
        }
    }
    assert_eq!((grass, &first), (again, &second));
}

#[test]
fn level_one_and_two_seed_land_keeps_the_tall_grass_as_plant_marks() {
    // LOD-SNOWGRASS: the near seed land beyond the first ring is level 1 (the mip of the level-0 nodes): its tufts are the plant marks of the mip rule
    let i = vanilla(4242);
    let (x, z) = a_forest_node(&i, 1);
    let mut s = forested(&i);
    s.freeze = false;
    let marks = |node: &BTreeMap<i32, Section>| {
        node.values()
            .map(|sec| {
                (0..mc_lod::SECTION_VOLUME)
                    .filter(|&k| {
                        let v = sec.get_index(k);
                        let st = voxel::state(v);
                        (st >> 4 == 2 && st & 3 != 0) || st == 31 << 4 | 1
                    })
                    .count()
            })
            .sum::<usize>()
    };
    let l1 = marks(&s.node(1, x, z));
    assert!(l1 > 10, "level 1 of a forest node holds plant marks: {l1}");
}

#[test]
fn a_level_zero_tree_stands_on_soil_and_carries_its_wood() {
    let i = vanilla(4242);
    let (x, z) = a_forest_node(&i, 0);
    let mut s = forested(&i);
    s.freeze = false;
    let mut trunks = 0;
    for (qx, qz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
        let (cx, cz) = (x * 2 + qx, z * 2 + qz);
        let _ = s.column(cx, cz);
        // (the raw chunk the column was made of is still in the sampler's buffer)
        let h = s.height;
        for c in 0..256usize {
            for y in 1..h {
                if s.buf[c * h + y] == forest::LOG && s.buf[c * h + y - 1] != forest::LOG {
                    trunks += 1;
                    assert!(matches!(s.buf[c * h + y - 1], 2 | 3), "chunk ({cx},{cz}) column {c}: a trunk on block {}", s.buf[c * h + y - 1]);
                }
            }
        }
    }
    assert!(trunks > 0);
}

/// "Statistical forests far integrate to the near look": the share of block columns under leaves at level 0 against the share of voxel columns whose top is
/// leaves at level 2 over the same 128 x 128 blocks (one leaf beats air, so the coarse share is the larger; it must not be smaller or empty).
#[test]
fn the_level_two_canopy_covers_what_the_level_zero_trees_cover() {
    let i = vanilla(4242);
    let (x, z) = a_forest_node(&i, 2);
    let mut s = forested(&i);
    s.freeze = false;
    let far = s.node(2, x, z);
    let far_cover = (0..1024).filter(|&c| top_voxel(&far, c % 32, c / 32).is_some_and(|v| is_block(v, forest::LEAVES))).count() as f32 / 1024.0;
    let (mut under, mut cols) = (0usize, 0usize);
    for nz in 0..4 {
        for nx in 0..4 {
            let near = s.node(0, x * 4 + nx, z * 4 + nz);
            for c in 0..1024 {
                cols += 1;
                under += usize::from(top_voxel(&near, c % 32, c / 32).is_some_and(|v| is_block(v, forest::LEAVES)));
            }
        }
    }
    let near_cover = under as f32 / cols as f32;
    assert!(near_cover > 0.02, "the near forest covers {near_cover}");
    assert!((near_cover - 0.05..=(near_cover * 4.0).min(1.0)).contains(&far_cover), "level 2 covers {far_cover}, level 0 {near_cover}");
}

#[test]
fn far_leaf_voxels_keep_a_fill_quartile_and_a_type() {
    let i = vanilla(4242);
    for level in [2u8, 4] {
        let (x, z) = a_forest_node(&i, level);
        let node = forested(&i).node(level, x, z);
        let (mut thin, mut leaves) = (0, 0);
        for sec in node.values() {
            for k in 0..mc_lod::SECTION_VOLUME {
                let v = sec.get_index(k);
                if is_block(v, forest::LEAVES) {
                    let fill = mc_lod::mip::leaf_fill(v, level);
                    assert!(fill > 0.0 && fill <= 1.0);
                    thin += usize::from(fill < 1.0);
                    leaves += 1;
                }
            }
        }
        assert!(leaves > 0, "level {level}: leaves");
        if level < FOREST_STATS_LEVEL {
            assert!(thin > 0, "level {level}: a canopy that does not fill its voxels says so (LK-3 quartile)");
        } else {
            // (levels 4 and up: the cover is the chance of a leaf voxel, the voxel itself is whole)
            assert_eq!(thin, 0, "level {level}: whole leaf voxels");
        }
    }
}

/// A hostile server's config (octave count 10^8, which the generator would allocate 200 GB for) is refused before any generator is built.
#[test]
fn a_wire_config_the_generator_would_refuse_is_not_decoded() {
    let mut g = GenConfig::vanilla(WorldGeneratorType::Default);
    g.terrain.octaves[0] = 100_000_000;
    let bytes = info(5, g, WorldBounds::VANILLA).to_wire();
    assert!(SeedInfo::from_wire(&bytes).is_none(), "octaves 10^8 is refused, no seed terrain");
    assert!(SeedInfo::from_wire(&vanilla(5).to_wire()).is_some(), "the vanilla config still decodes");
}

/// The snow of a cold forest sits on its canopies as thin layers at level 0; the level-1 mip has no snow cube on leaves (the renderer whitens the leaf top).
#[test]
fn level_one_has_no_snow_cube_on_leaves() {
    let i = vanilla(4242);
    let mut s = forested(&i);
    let (mut checked, mut on_leaves) = (0usize, 0usize);
    let mut under: BTreeMap<String, usize> = BTreeMap::new();
    for x in 0..16 {
        for z in -8..8 {
            let node = s.node(1, x, z);
            if count_block(&node, 78) < 20 || count_block(&node, forest::LEAVES) < 40 {
                continue;
            }
            checked += 1;
            for sec in node.values() {
                for vy in 1..32usize {
                    for vz in 0..32usize {
                        for vx in 0..32usize {
                            if !is_block(sec.get(vx, vy, vz), 78) {
                                continue;
                            }
                            let b = sec.get(vx, vy - 1, vz);
                            let what = if voxel::is_air(b) { "air".to_string() } else { format!("id{}", voxel::block_id(b)) };
                            on_leaves += usize::from(is_block(b, forest::LEAVES));
                            *under.entry(what).or_default() += 1;
                        }
                    }
                }
            }
        }
    }
    assert!(checked > 0, "no cold forest node found");
    // (the child sections' borders are the only places a snow layer may still stand on leaves: the group below is in another child; the rest is ground snow)
    let total: usize = under.values().sum();
    assert!(total > 100 && on_leaves * 50 < total, "snow on leaves {on_leaves} of {total}; what the level-1 snow voxels stand on: {under:?}");
}

/// LOD load-in: the freeze reads the climate of the biome at the block (`World::biome_at`, a band biome's cell), as the population does: a warm column biome
/// (extreme hills, 0.2) snows on its cold band (a frozen peak above a height) and nowhere below it; with no band rule it snows nowhere.
#[test]
fn a_cold_band_freezes_at_its_height_and_a_warm_column_stays_bare_below_it() {
    let hills = |above: Option<i32>| {
        let mut g = GenConfig::vanilla(BaseKind::VanillaDefault);
        g.layers.biome_table = vec![(biome::EXTREME_HILLS, 1.0)];
        g.layers.placements.clear();
        if let Some(a) = above {
            g.band_biomes.push(mc_worldgen_config::BandBiome::frozen_peaks());
            let mut rule = mc_worldgen_config::BandRule::frozen_peaks();
            rule.above = Some(a);
            rule.where_surface_above = None;
            g.bands.push(rule);
        }
        info(81, g, WorldBounds::VANILLA)
    };
    // (chunks whose middle column is hills: the world's land is sparse)
    let land: Vec<(i32, i32)> = {
        let mut s = Sampler::new(&hills(None)).unwrap();
        let mut v = Vec::new();
        'scan: for cz in -16..16 {
            for cx in -16..16 {
                let (ids, _) = s.raw(cx, cz);
                if i32::from(ids[8 << 4 | 8]) == biome::EXTREME_HILLS {
                    v.push((cx, cz));
                    if v.len() == 8 {
                        break 'scan;
                    }
                }
            }
        }
        v
    };
    assert_eq!(land.len(), 8, "hills land near the origin");
    // (the highest non-snow block of the sample, the snow layers and how many lie under `above`, the solid blocks at or over it)
    let sample = |i: &SeedInfo, above: i32| {
        let mut s = Sampler::new(i).unwrap();
        let (mut snow, mut low, mut tops, mut max_y, mut with_cells) = (0usize, 0usize, 0usize, 0i32, 0usize);
        for &(cx, cz) in &land {
            let c = s.column(cx, cz);
            with_cells += usize::from(s.cells.is_some());
            for (si, slab) in c.slabs.iter().enumerate() {
                let Some(v) = slab else { continue };
                for (i, &vox) in v.iter().enumerate() {
                    let y = (c.min_sy + si as i32) * 32 + (i >> 8) as i32;
                    if voxel::block_id(vox) == 78 {
                        snow += 1;
                        low += usize::from(y < above);
                    } else if voxel::block_id(vox) != 0 && !voxel::is_air(vox) {
                        max_y = max_y.max(y);
                        tops += usize::from(y >= above);
                    }
                }
            }
        }
        (snow, low, tops, max_y, with_cells)
    };
    let (warm, _, _, max_y, _) = sample(&hills(None), 0);
    assert_eq!(warm, 0, "extreme hills at 0.2 never snow without a band");
    // (the band starts a few blocks under the highest ground of the sample: only the peaks are cold)
    let above = max_y - 6;
    let (banded, low, tops, _, with_cells) = sample(&hills(Some(above)), above);
    assert!(tops > 20, "the test land reaches the band: {tops} blocks at y >= {above} (highest {max_y})");
    assert!(banded > 0, "the cold band snows: {banded} (chunks with band cells: {with_cells} of 8, band from y {above})");
    assert_eq!(low, 0, "nothing snows below the band (y < {above})");
}

/// WG-PERF-A: every preset the game ships (the blend / river / coast / region ones too, which used to take the whole density grid per sampled chunk): the
/// far heights a node gets (one density column per sampled voxel, the chunks visited in sorted order) are the numbers `corner_tops` gives, for several seeds
/// and levels. The Beta regions' chunks are made whole and are not compared here.
#[test]
fn far_heights_equal_the_grid_on_every_preset() {
    big(|| {
        let ids: Vec<&str> = mc_worldgen_config::preset_ids().chain(mc_worldgen_config::LEGACY_PRESET_IDS).collect();
        for id in ids {
            let cfg = mc_worldgen_config::preset(id).unwrap_or_else(|| panic!("preset {id}"));
            if cfg.gen.beta.is_some() {
                continue;
            }
            let bounds = if id.contains("tall") || cfg.gen.terrain.max_height > 256 { WorldBounds::TALL } else { WorldBounds::VANILLA };
            for (seed, level, x, z) in [(7i64, 3u8, 0, 0), (7, 5, -1, 2), (31337, 4, 1, -1)] {
                let i = info(seed, cfg.gen.clone(), bounds);
                let mut s = Sampler::new(&i).unwrap_or_else(|| panic!("{id}: the sampler rejects it"));
                let got = s.sample_cols(level, x, z);
                let mut g = OverworldGenerator::with_config(seed, i.config.clone());
                g.set_top(bounds.max_y);
                for n in (0..1024usize).step_by(25) {
                    let (wx, wz) = sample_block(level, x, (n % 32) as i32, z, (n / 32) as i32);
                    if g.beta_touches(wx >> 4, wz >> 4) {
                        continue;
                    }
                    let (ground, surface) = g.corner_tops(wx >> 4, wz >> 4);
                    let at = (((wx & 15) / 4) | ((wz & 15) / 4) << 2) as usize;
                    assert_eq!((got[n].0, got[n].1), (ground[at], surface[at]), "{id} seed {seed} L{level} ({x},{z}) voxel {n}");
                    // (the block biome read from the density column's window is the layers' own)
                    let want = g.biome_source.get_biomes(wx, wz, 1, 1)[0];
                    assert_eq!(got[n].2.unwrap_or(want), want, "{id} seed {seed} L{level} ({x},{z}) voxel {n}: biome");
                }
            }
        }
    });
}

fn same_sections(a: &BTreeMap<i32, Section>, b: &BTreeMap<i32, Section>) -> bool {
    a.keys().eq(b.keys()) && a.values().zip(b.values()).all(|(x, y)| x.key == y.key && x.to_dense() == y.to_dense())
}

/// WG-PERF-A: a level-1 node is made from its four level-0 children; `node_with_children` hands them over exactly as `node(0, ..)` makes them, and the 16 chunks
/// are generated once (the children used to be generated again when the view asked for them).
#[test]
fn a_level_one_node_hands_over_its_children_and_makes_each_chunk_once() {
    big(|| {
        let i = vanilla(61);
        let mut s = Sampler::new(&i).unwrap();
        let (l1, kids) = s.node_with_children(1, -1, 2);
        assert_eq!(s.stats.chunks, 16, "4 children x 4 chunks, nothing twice");
        assert_eq!(kids.len(), 4);
        let mut fresh = Sampler::new(&i).unwrap();
        assert!(same_sections(&l1, &fresh.node(1, -1, 2)), "the level-1 node is the one node() makes");
        for (kx, kz, k) in &kids {
            assert!(same_sections(k, &fresh.node(0, *kx, *kz)), "child ({kx},{kz}) is node(0, ..)");
        }
        let mut cs: Vec<(i32, i32)> = kids.iter().map(|k| (k.0, k.1)).collect();
        cs.sort_unstable();
        assert_eq!(cs, vec![(-2, 4), (-2, 5), (-1, 4), (-1, 5)]);
        // (the other levels have no children)
        assert!(s.node_with_children(2, 0, 0).1.is_empty());
        assert!(s.node_with_children(0, 0, 0).1.is_empty());
    });
}

/// WG-PERF-A: the block biome read from a noise-biome window (the Voronoi step over its four cells) is what the layer stack gives for the block, negative
/// coordinates included; a window without the cells gives nothing.
#[test]
fn the_block_biome_read_from_a_noise_window_is_the_layers() {
    let mut src = crate::biome_source::BiomeSource::new(77, WorldGeneratorType::Default);
    for k in 0..600i32 {
        let (x, z) = (k * 37 - 11000 + (k % 7) * 3, (k * 53) % 9000 - 4500 + (k % 5));
        let (ox, oz) = (x >> 2, z >> 2);
        let win = src.get_noise_biomes(ox - 2, oz - 2, 6, 6);
        let got = src.block_biome_in(&win, ox - 2, oz - 2, 6, x, z).expect("the vanilla layers end in the Voronoi step");
        assert_eq!(got, src.get_biomes(x, z, 1, 1)[0], "block ({x}, {z})");
    }
    assert!(src.block_biome_in(&[1, 2, 3], 0, 0, 3, 0, 0).is_none());
}

/// WG-PERF-A: a vanilla world reads every far column's biome from the density column's window (none is left for the layers), and a node's biomes are the layers'.
#[test]
fn far_nodes_take_their_biomes_from_the_density_windows() {
    big(|| {
        let i = vanilla(63);
        let mut s = Sampler::new(&i).unwrap();
        let cols = s.sample_cols(4, 2, -3);
        assert!(cols.iter().all(|c| c.2.is_some()));
        let mut g = OverworldGenerator::with_config(63, i.config.clone());
        for n in (0..1024usize).step_by(7) {
            let (wx, wz) = sample_block(4, 2, (n % 32) as i32, -3, (n / 32) as i32);
            assert_eq!(cols[n].2, Some(g.biome_source.get_biomes(wx, wz, 1, 1)[0]), "voxel {n}");
        }
    });
}

use super::stamped_world_for_tests as stamped_world;

/// The chunks the stamp tests compare (a spread: the stamps are 64 apart).
const STAMP_CHUNKS: [(i32, i32); 9] = [(0, 0), (-3, 2), (3, -3), (6, 6), (-6, -6), (1, 5), (-5, 1), (4, 0), (0, -4)];

/// A server that published a stamp sends it with the generator message: a client whose library is empty gets it from `from_wire`, then its seed sections equal the
/// chunks the server makes (the stamps shape the ground); without the stamp the sampler refuses to run instead of making terrain without the peaks.
#[test]
fn a_stamp_on_the_wire_makes_the_clients_seed_terrain_equal_the_servers_chunks() {
    let (server_info, sha) = stamped_world(4711, 11);
    let wire = server_info.to_wire();
    let wanted: Vec<ChunkColumn> = STAMP_CHUNKS.iter().map(|&(cx, cz)| reference(&server_info, cx, cz)).collect();

    // the client: no stamp in its library
    mc_worldgen_config::stamps::forget(&sha);
    let without: Vec<ChunkColumn> = STAMP_CHUNKS.iter().map(|&(cx, cz)| reference(&server_info, cx, cz)).collect();
    assert!(wanted.iter().zip(&without).any(|(a, b)| a.slabs != b.slabs), "the stamp shapes some of the chunks (else the test proves nothing)");
    assert_eq!(server_info.missing_stamps().len(), 1);
    assert!(Sampler::new(&server_info).is_none(), "no sampler while the stamp is missing");
    assert!(!server_info.supported());

    let client = SeedInfo::from_wire(&wire).expect("decodes");
    assert!(client.missing_stamps().is_empty(), "the wire form brought the stamp");
    assert_eq!(client.stamp(), server_info.stamp());
    assert_eq!(*client.config, *server_info.config);
    let mut s = Sampler::new(&client).expect("every stamp is here");
    for (&(cx, cz), want) in STAMP_CHUNKS.iter().zip(&wanted) {
        let mine = s.column_with(cx, cz, false);
        for sy in mine.min_sy.max(0)..=(client.bounds.max_y - 1).div_euclid(32) {
            let (a, b) = (row(&mine, sy), row(want, sy));
            assert_eq!(a.is_some(), b.is_some(), "chunk ({cx},{cz}) row {sy}: present");
            if let (Some(a), Some(b)) = (a, b) {
                assert!(a == &shaded(sy, b)[..], "chunk ({cx},{cz}) row {sy} differs from the server's chunk");
            }
        }
    }
}

/// A message of a server that sends no stamps (an older one) and a library that gets the stamp later (the pack arriving): the sampler waits, then runs, and the
/// stamp of the sections is the same before and after (they are only made once the stamp is here, so none is stored short).
#[test]
fn a_stamp_that_arrives_later_is_waited_for() {
    let (server_info, sha) = stamped_world(4712, 12);
    let raw = mc_worldgen_config::stamps::raw(&sha).expect("registered").to_vec();
    // (the older server's form: the message made while the sender's library did not have the stamp: no stamp section)
    mc_worldgen_config::stamps::forget(&sha);
    let old_wire = server_info.to_wire();
    assert!(!old_wire.windows(4).any(|w| w == WIRE_STAMPS), "nothing to send for a stamp the sender does not have");
    let client = SeedInfo::from_wire(&old_wire).expect("decodes");
    assert_eq!(client.missing_stamps().len(), 1);
    assert!(Sampler::new(&client).is_none());
    let before = client.stamp();
    mc_worldgen_config::stamps::register(&raw).unwrap();
    assert!(client.missing_stamps().is_empty());
    assert!(Sampler::new(&client).is_some(), "the stamp arrived: the sampler runs");
    assert_eq!(client.stamp(), before);
    // a world with no stamps is untouched
    let plain = SeedInfo::vanilla(4712);
    assert!(plain.missing_stamps().is_empty());
    assert!(Sampler::new(&plain).is_some());
    assert_eq!(plain.stamp(), SeedInfo::from_wire(&plain.to_wire()).unwrap().stamp());
}

/// An older client reads the deflated config and ignores what follows (the stamp section and the world id); a damaged stamp section is none.
#[test]
fn the_stamp_section_does_not_hurt_an_older_reader_and_junk_is_ignored() {
    let (i, sha) = stamped_world(4713, 13);
    let i = i.with_world_id(Some(0x1234_5678_9ABC_DEF0));
    let wire = i.to_wire();
    assert!(wire.windows(4).any(|w| w == WIRE_STAMPS), "the stamp is in it");
    let mut json = Vec::new();
    std::io::Read::read_to_end(&mut flate2::read::ZlibDecoder::new(&wire[24..]), &mut json).expect("an older reader copes");
    assert!(serde_json::from_slice::<GenConfig>(&json).is_ok());
    assert_eq!(SeedInfo::from_wire(&wire).unwrap().world_id, Some(0x1234_5678_9ABC_DEF0), "the world id still comes after the stamps");
    // a section whose length lies, or one that is cut: the config is still read
    let at = wire.len() - 12;
    let mut lie = wire.clone();
    lie[at - 8..at - 4].copy_from_slice(&u32::MAX.to_be_bytes());
    assert!(SeedInfo::from_wire(&lie).is_some());
    assert!(SeedInfo::from_wire(&wire[..wire.len() - 5]).is_some());
    // a section that holds garbage for a stamp registers nothing
    mc_worldgen_config::stamps::forget(&sha);
    let mut junk = wire.clone();
    let start = at - 8 - (u32::from_be_bytes(wire[at - 8..at - 4].try_into().unwrap()) as usize);
    for b in &mut junk[start + 4..at - 8] {
        *b ^= 0x5A;
    }
    let back = SeedInfo::from_wire(&junk).expect("the config is whole");
    assert_eq!(back.missing_stamps().len(), 1, "a damaged stamp is not registered");
}

/// WG-PERF-C #9: `column_with` starts each column's light run at its highest block (the rows above are open air at full light, as the slabs are filled); the
/// slabs are the ones the walk over every row makes, on flat, tall and band-celled worlds, with forests and the freeze on and off.
#[test]
fn the_light_run_from_the_highest_block_equals_the_walk_over_every_row() {
    big(|| {
        let mut worlds: Vec<(String, SeedInfo)> = vec![("vanilla".into(), vanilla(5)), ("amplified".into(), amplified(6)), ("tall".into(), tall(7))];
        for id in ["volcanoes-tall", "jagged-peaks-tall", "cenote-jungle", "wonders-tall"] {
            let cfg = mc_worldgen_config::preset(id).unwrap_or_else(|| panic!("preset {id}"));
            if cfg.gen.beta.is_none() {
                let bounds = if cfg.gen.terrain.max_height > 256 { WorldBounds::TALL } else { WorldBounds::VANILLA };
                worlds.push((id.into(), info(11, cfg.gen.clone(), bounds)));
            }
        }
        let mut compared = 0;
        for (name, i) in &worlds {
            let (mut fast, mut slow) = (Sampler::new(i).unwrap(), Sampler::new(i).unwrap());
            slow.scan_all_rows = true;
            for (forests, freeze) in [(false, false), (true, true)] {
                (fast.forests, slow.forests, fast.freeze, slow.freeze) = (forests, forests, freeze, freeze);
                for (cx, cz) in [(0, 0), (-5, 3), (20, -17), (3, 40)] {
                    assert!(fast.column_with(cx, cz, freeze) == slow.column_with(cx, cz, freeze), "{name} forests {forests} chunk ({cx},{cz})");
                    compared += 1;
                }
            }
        }
        assert!(compared >= 24);
    });
}

/// F2 A/B bench (env `MC_F2_BENCH`; a VM-only measurement, the report comes back as the failure text): the seed node of levels 3, 4 and 5 as it was (voxels only,
/// one biome window a column) against the plane path (voxels + planes) and the plane path with the shared biome tiles, the same nodes in turn on three samplers.
#[test]
fn f2_bench_ab() {
    if std::env::var_os("MC_F2_BENCH").is_none() {
        return;
    }
    big(|| {
        let i = vanilla(4242);
        let mut rep = String::new();
        let make = |columns: bool, tiles: bool| {
            let mut s = planed(&i, true);
            s.populate = false;
            s.columns = columns;
            s.tile_biomes = tiles;
            let _ = s.node(2, 7, 7);
            s
        };
        let (mut old, mut planes, mut new) = (make(false, false), make(true, false), make(true, true));
        for level in [3u8, 4, 5] {
            let n = 8;
            let mut t = [0.0f64; 4];
            for k in 0..n {
                let (x, z) = (11 + 3 * k, -9 + 2 * k);
                for (slot, s) in [&mut old, &mut planes, &mut new].into_iter().enumerate() {
                    let t0 = std::time::Instant::now();
                    let _ = s.node(level, x, z);
                    t[slot] += t0.elapsed().as_secs_f64() * 1000.0;
                }
            }
            let m = |v: f64| v / n as f64;
            rep += &format!("L{level}: today {:.2} ms | planes {:.2} ms | planes + tiles {:.2} ms (x{:.2} faster than today)\n", m(t[0]), m(t[1]), m(t[2]), t[0] / t[2]);
        }
        panic!("\nF2 BENCH\n{rep}");
    });
}

/// F2: the shared biome tiles give the windows a column asked for alone: the same heights, biomes and sections, on every kind of world.
#[test]
fn tiled_biome_windows_give_the_same_far_columns() {
    big(|| {
        let mut worlds: Vec<(String, SeedInfo)> = vec![("vanilla".into(), vanilla(8)), ("amplified".into(), amplified(9)), ("tall".into(), tall(10))];
        for id in ["volcanoes-tall", "cenote-jungle", "wonders-tall"] {
            let cfg = mc_worldgen_config::preset(id).unwrap_or_else(|| panic!("preset {id}"));
            let bounds = if cfg.gen.terrain.max_height > 256 { WorldBounds::TALL } else { WorldBounds::VANILLA };
            worlds.push((id.into(), info(12, cfg.gen.clone(), bounds)));
        }
        for (name, i) in &worlds {
            let (mut alone, mut tiled) = (planed(i, true), planed(i, true));
            alone.tile_biomes = false;
            for (level, x, z) in [(2u8, 3, -2), (3, -4, 1), (4, 1, 1), (5, 0, -1)] {
                assert_eq!(alone.sample_cols(level, x, z), tiled.sample_cols(level, x, z), "{name} L{level} ({x},{z})");
                assert!(same_sections(&alone.node(level, x, z), &tiled.node(level, x, z)), "{name} L{level} ({x},{z}): the sections");
            }
        }
    });
}

// ---- LOD F2: the column planes (`columns.rs`).

fn planed(i: &SeedInfo, forests: bool) -> Sampler {
    let mut s = Sampler::new(i).unwrap();
    s.forests = forests;
    s.columns = true;
    s
}

/// The highest block of a column of the node `(level, x, z)` by its plane, per kind: `(ground top, highest top)` in absolute blocks.
fn plane_tops(node: &BTreeMap<i32, Section>, level: u8, vx: usize, vz: usize) -> Option<(i64, i64)> {
    use mc_lod::colplane::{kind_of, Kind};
    let span = 32i64 << level;
    let (mut ground, mut any) = (None, None::<i64>);
    for (&sy, sec) in node {
        let Some(plane) = sec.columns() else { continue };
        for s in plane.column(vx, vz) {
            let t = sy as i64 * span + s.top as i64;
            any = Some(any.map_or(t, |a| a.max(t)));
            if kind_of(s.state, class_table()) == Some(Kind::Solid) {
                ground = Some(ground.map_or(t, |a: i64| a.max(t)));
            }
        }
    }
    Some((ground?, any?))
}

/// What the generator's terrain stage and surface rules leave at the column of world block `(wx, wz)`: the top of the highest block that is not air or water, and the top of
/// the highest block that is not air (the sea surface over an ocean).
fn real_tops(g: &mut OverworldGenerator, cache: &mut HashMap<(i32, i32), Vec<u8>>, wx: i32, wz: i32) -> (i64, i64) {
    let h = g.column_height();
    let blocks = cache.entry((wx >> 4, wz >> 4)).or_insert_with(|| {
        let mut b = vec![0u8; 256 * h];
        g.generate_base(wx >> 4, wz >> 4, &mut b, &mut |_, _| {});
        b
    });
    let col = (((wx & 15) * 16 + (wz & 15)) as usize) * h;
    let top_of = |f: &dyn Fn(u8) -> bool| (0..h).rev().find(|&y| f(blocks[col + y])).map_or(0, |y| y as i64 + 1);
    (top_of(&|b| b != 0 && b != 8 && b != 9), top_of(&|b| b != 0))
}

/// F2: the plane's ground is the generator's top block (and its water the sea surface), at every level of the column planes, on seeds of every kind of land, the
/// presets with their own terrain, an amplified and a tall world.
#[test]
fn column_planes_stand_on_the_generators_top_block() {
    big(|| {
        let mut worlds: Vec<(String, SeedInfo)> = vec![
            ("vanilla 1".into(), vanilla(1)),
            ("vanilla 20261126".into(), vanilla(20261126)),
            ("vanilla -77".into(), vanilla(-77)),
            ("amplified".into(), amplified(6)),
            ("tall".into(), tall(7)),
        ];
        for id in ["volcanoes-tall", "jagged-peaks-tall", "cenote-jungle", "wonders-tall"] {
            let cfg = mc_worldgen_config::preset(id).unwrap_or_else(|| panic!("preset {id}"));
            if cfg.gen.beta.is_none() {
                let bounds = if cfg.gen.terrain.max_height > 256 { WorldBounds::TALL } else { WorldBounds::VANILLA };
                worlds.push((id.into(), info(11, cfg.gen.clone(), bounds)));
            }
        }
        assert!(worlds.len() >= 8, "{} worlds", worlds.len());
        let (mut compared, mut exact, mut biomes, mut water, mut leaves) = (0, 0usize, std::collections::BTreeSet::new(), 0, 0);
        for (name, i) in &worlds {
            let mut s = planed(i, true);
            let mut g = OverworldGenerator::with_config(i.seed, i.config.clone());
            g.set_top(i.bounds.max_y);
            let mut cache = HashMap::new();
            for (level, x, z) in [(3u8, 0, 0), (4, -1, 2), (5, 1, -1), (3, 5, 3)] {
                let node = s.node(level, x, z);
                for n in (0..1024usize).step_by(53) {
                    let (vx, vz) = (n % 32, n / 32);
                    let (wx, wz) = sample_block(level, x, vx as i32, z, vz as i32);
                    if g.beta_touches(wx >> 4, wz >> 4) {
                        continue;
                    }
                    let (solid, any) = real_tops(&mut g, &mut cache, wx, wz);
                    let (ground, top) = plane_tops(&node, level, vx, vz).unwrap_or_else(|| panic!("{name} L{level} ({x},{z}) column {n}: no plane"));
                    // (the plane's ground is the terrain stage's top, `corner_tops`' number: the real chunk shows it, but for the rare column whose surface rule opens the top
                    // block - the surface noise of 1.6.4's `genTerrainBlocks` at or under 0 puts air where the stone's top was - which is one block lower there)
                    let (grid, _) = g.corner_tops(wx >> 4, wz >> 4);
                    let want = grid[(((wx & 15) / 4) | ((wz & 15) / 4) << 2) as usize] as i64 + 1;
                    assert_eq!(ground, want, "{name} L{level} ({x},{z}) column {n}: the terrain stage's top");
                    assert!(solid == ground || solid + 1 == ground, "{name} L{level} ({x},{z}) column {n}: the ground {ground}, the real chunk's {solid}");
                    exact += (solid == ground) as usize;
                    // (the water over it up to the sea; leaves, ice and snow only add to what stands on the ground)
                    if any > solid {
                        assert!(top >= any, "{name} L{level} ({x},{z}) column {n}: the water surface {any}, the plane's top {top}");
                        water += 1;
                    }
                    if top > ground.max(any) {
                        leaves += 1;
                    }
                    biomes.insert(voxel::biome(top_voxel(&node, vx, vz).unwrap()));
                    compared += 1;
                }
            }
        }
        assert!(compared >= 300, "{compared} columns compared");
        assert!(exact * 100 >= compared * 90, "{exact} of {compared} columns equal the real chunk's top block");
        assert!(biomes.len() >= 4, "only the biomes {biomes:?}");
        assert!(water > 0 && leaves > 0, "water {water}, leaves {leaves}");
    });
}

/// F2: the plane is an addition: the voxels and the fill plane are the ones the sampler made before, and the plane's highest top is in the voxels' highest row.
#[test]
fn column_planes_leave_the_voxels_as_they_were_and_agree_with_their_top() {
    big(|| {
        for i in [vanilla(41), amplified(42), tall(43)] {
            for forests in [false, true] {
                let (mut on, mut off) = (planed(&i, forests), planed(&i, forests));
                off.columns = false;
                for (level, x, z) in [(3u8, 2, -1), (4, 0, 0), (5, -2, 1), (7, 0, 0)] {
                    let (a, b) = (on.node(level, x, z), off.node(level, x, z));
                    assert_eq!(a.keys().collect::<Vec<_>>(), b.keys().collect::<Vec<_>>(), "L{level}: the rows");
                    for (sy, sec) in &a {
                        let was = &b[sy];
                        assert_eq!(sec.to_dense(), was.to_dense(), "L{level} row {sy}: the voxels");
                        assert_eq!(sec.fill(), was.fill(), "L{level} row {sy}: the fill plane");
                        assert!(was.columns().is_none());
                    }
                    let size = 1i64 << level;
                    for n in (0..1024usize).step_by(7) {
                        let (vx, vz) = (n % 32, n / 32);
                        let voxel_row = a.iter().filter_map(|(&sy, sec)| (0..32usize).rev().find(|&vy| !voxel::is_air(sec.get(vx, vy, vz))).map(|vy| sy as i64 * 32 + vy as i64)).max();
                        let plane_row = plane_tops(&a, level, vx, vz).map(|(_, top)| (top - 1).div_euclid(size));
                        assert_eq!(plane_row, voxel_row, "L{level} ({x},{z}) column {n} (forests {forests})");
                    }
                }
            }
        }
    });
}

/// F2: with the forests on the canopy is a leaves segment of its own over the ground, with the leaf state; off, none.
#[test]
fn a_forest_gets_leaf_segments_over_its_ground() {
    use mc_lod::colplane::{kind_of, Kind};
    big(|| {
        let i = vanilla(4242);
        for level in [3u8, 4, 5] {
            let (x, z) = a_forest_node(&i, level);
            let (on, off) = (planed(&i, true).node(level, x, z), planed(&i, false).node(level, x, z));
            let leaf_segments = |node: &BTreeMap<i32, Section>| {
                let mut n = 0;
                for sec in node.values() {
                    let plane = sec.columns().expect("a plane");
                    for c in 0..1024 {
                        let col = plane.column_at(c);
                        for (k, seg) in col.iter().enumerate() {
                            if kind_of(seg.state, class_table()) == Some(Kind::Leaves) {
                                assert_eq!(seg.state >> 4, forest::LEAVES as u16, "L{level}: a leaves segment's block");
                                let below = col.get(k + 1).expect("ground under the canopy");
                                assert!(seg.bottom >= below.top - 1 && seg.top > seg.bottom, "L{level}: the canopy stands on the ground: {seg:?} over {below:?}");
                                n += 1;
                            }
                        }
                    }
                }
                n
            };
            assert!(leaf_segments(&on) > 20, "L{level}: leaf segments with the forests on");
            assert_eq!(leaf_segments(&off), 0, "L{level}: none with them off");
        }
    });
}

/// F2: the same node is the same plane (a version a cache can compare), and the plane is part of the section's version.
#[test]
fn column_planes_are_deterministic_and_part_of_the_version() {
    big(|| {
        let i = vanilla(99);
        let (a, b) = (planed(&i, true).node(4, 3, 3), planed(&i, true).node(4, 3, 3));
        let mut off = planed(&i, true);
        off.columns = false;
        let c = off.node(4, 3, 3);
        assert!(same_sections(&a, &b));
        for (sy, sec) in &a {
            assert_eq!(sec.version(), b[sy].version());
            assert_ne!(sec.version(), c[sy].version(), "the plane changes the version");
        }
    });
}

/// F2: every shipped preset makes planes (ground in every sampled column of a non-Beta world).
#[test]
fn every_shipped_preset_makes_column_planes() {
    big(|| {
        let ids: Vec<&str> = mc_worldgen_config::preset_ids().chain(mc_worldgen_config::LEGACY_PRESET_IDS).collect();
        for id in ids {
            let cfg = mc_worldgen_config::preset(id).unwrap_or_else(|| panic!("preset {id}"));
            let bounds = if cfg.gen.terrain.max_height > 256 { WorldBounds::TALL } else { WorldBounds::VANILLA };
            let mut s = planed(&info(5, cfg.gen.clone(), bounds), true);
            for level in [3u8, 5] {
                let node = s.node(level, 0, 1);
                assert!(!node.is_empty(), "{id} L{level}");
                for n in (0..1024usize).step_by(97) {
                    assert!(plane_tops(&node, level, n % 32, n / 32).is_some(), "{id} L{level} column {n}");
                }
            }
        }
    });
}
