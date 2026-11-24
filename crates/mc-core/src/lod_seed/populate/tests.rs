//! V2-7: the populated near seed land against a world of its own that generates the same region (the server's way), and the window's edge cases.

use super::*;
use crate::lod_seed::Sampler;
use mc_jvm::JavaRandom;
use mc_lod::select::column_y_range;
use std::collections::BTreeSet;

const LOG: u16 = 17;

/// Population recurses (cascades, the light): the server's thread has a big stack, the tests' threads get one too.
fn big_stack(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap();
}

type Node = std::collections::BTreeMap<i32, mc_lod::Section>;

fn same(a: &Node, b: &Node) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|((ka, sa), (kb, sb))| ka == kb && sa.same_content(sb))
}

fn populated(info: &SeedInfo) -> Sampler {
    let mut s = Sampler::new(info).expect("supported");
    s.populate = true;
    s
}

/// A world of `info` as the server makes it, with the chunks `x0..=x1` x `z0..=z1` loaded row by row (another order than the window's 3 x 3 rings).
fn reference(info: &SeedInfo, x0: i32, x1: i32, z0: i32, z1: i32) -> World {
    let mut source = ChunkSource::with_config(info.seed, crate::biome_layer::WorldGeneratorType::Default, true, info.config.clone());
    source.set_top(info.bounds.max_y);
    let mut w = PopWindow::world(info, Box::new(source));
    for cz in z0..=z1 {
        for cx in x0..=x1 {
            w.load_chunk(cx, cz);
        }
    }
    w
}

/// The level-0 node over the first forest (forest, taiga, jungle, birch forest) the biome source finds near the origin of `seed`.
fn forest_node(info: &SeedInfo) -> (i32, i32) {
    let mut src = ChunkSource::with_config(info.seed, crate::biome_layer::WorldGeneratorType::Default, true, info.config.clone());
    let (bx, bz) = src.generator.biome_source.find_biome(0, 0, 1024, &[4, 5, 21, 27], &JavaRandom::new(info.seed)).unwrap_or((0, 0));
    (bx.div_euclid(32), bz.div_euclid(32))
}

/// "level-0 seed of a node == voxelized populate result of the same world region": on 8 seeds, the blocks of a forest node's level-0 sections are the blocks
/// of a world that generated and populated the region row by row, and the trees stand at the same columns (the logs' columns are the same set).
#[test]
fn populated_level0_node_is_the_populated_world() {
    big_stack(|| {
        let mut report = Vec::new();
        let (mut total_logs, mut total_diff, mut total_cells) = (0usize, 0usize, 0usize);
        for seed in 1..=8i64 {
            let info = SeedInfo::vanilla(seed * 7919);
            let (nx, nz) = forest_node(&info);
            let mut s = populated(&info);
            let node = s.node(0, nx, nz);
            let world = reference(&info, nx * 2 - 3, nx * 2 + 4, nz * 2 - 3, nz * 2 + 4);
            let (mut diff, mut cells) = (0usize, 0usize);
            let (mut seed_logs, mut real_logs) = (BTreeSet::new(), BTreeSet::new());
            for sy in column_y_range(0) {
                for vz in 0..32usize {
                    for vx in 0..32usize {
                        let (bx, bz) = (nx * 32 + vx as i32, nz * 32 + vz as i32);
                        let chunk = world.chunk(bx.div_euclid(16), bz.div_euclid(16)).expect("loaded");
                        for vy in 0..32usize {
                            let by = sy * 32 + vy as i32;
                            let real = if by < 0 { 0 } else { (chunk.get_block(bx & 15, by, bz & 15) as u16) << 4 | chunk.get_metadata(bx & 15, by, bz & 15) as u16 };
                            let real = if real >> 4 == 0 { 0 } else { real };
                            let seed_state = node.get(&sy).map_or(0, |sec| voxel::state(sec.get(vx, vy, vz)));
                            cells += 1;
                            if seed_state != real {
                                diff += 1;
                            }
                            if real >> 4 == LOG {
                                real_logs.insert((bx, bz));
                            }
                            if seed_state >> 4 == LOG {
                                seed_logs.insert((bx, bz));
                            }
                        }
                    }
                }
            }
            report.push(format!("seed {} node ({nx}, {nz}): {} log columns (real {}), {diff} of {cells} cells differ", info.seed, seed_logs.len(), real_logs.len()));
            assert_eq!(seed_logs, real_logs, "the trees stand at other columns: {report:?}");
            total_logs += real_logs.len();
            total_diff += diff;
            total_cells += cells;
        }
        eprintln!("{}", report.join("\n"));
        assert!(total_logs >= 8 * 8, "the forest nodes hold trees: {report:?}");
        assert!(total_diff * 10_000 <= total_cells, "at most 0.01 % of the cells differ: {report:?}");
    });
}

/// The populated column against the sampler's raw land: the same terrain under it (no tree of the statistics), and it is what the sampler's level-0
/// node is made of.
#[test]
fn populate_switch_changes_only_the_near_levels() {
    big_stack(|| {
        let info = SeedInfo::vanilla(4242);
        let (nx, nz) = forest_node(&info);
        let mut on = populated(&info);
        let mut off = Sampler::new(&info).unwrap();
        // (levels 2 and up never read the window)
        assert!(same(&on.node(2, nx >> 2, nz >> 2), &off.node(2, nx >> 2, nz >> 2)));
        assert!(on.pop_window().is_none(), "a level-2 node made the window");
        let a = on.node(0, nx, nz);
        assert!(on.pop_window().is_some_and(|w| w.len() >= 16), "a level-0 node loads the 4 x 4 chunks round its 2 x 2");
        let b = off.node(0, nx, nz);
        assert!(!same(&a, &b), "the populated node is the raw one");
        // (level 1 is the mip of the populated level 0)
        let (l1, kids) = on.node_with_children(1, nx >> 1, nz >> 1);
        assert!(!l1.is_empty() && kids.len() == 4);
        let mine = kids.iter().find(|(x, z, _)| (*x, *z) == (nx, nz)).expect("the node is a child");
        assert!(same(&mine.2, &a), "the child of the level-1 node is the level-0 node");
    });
}

/// The window never holds more than its cap: it starts again, and a chunk read after a reset is the one a fresh window makes (the same 3 x 3 in the same order).
#[test]
fn window_resets_at_its_cap_and_stays_true() {
    big_stack(|| {
        let info = SeedInfo::vanilla(99);
        let mut w = PopWindow::new(&info);
        w.cap = 9;
        for k in 0..6 {
            let (cx, cz) = (k * 2, 1 - k);
            let a = w.column(cx, cz, 1);
            assert!(w.len() <= 9, "{} chunks", w.len());
            let b = PopWindow::new(&info).column(cx, cz, 1);
            let logs = |c: &ChunkColumn| -> BTreeSet<usize> {
                c.slabs.iter().flatten().flat_map(|s| s.iter().enumerate().filter(|(_, v)| voxel::block_id(**v) == LOG).map(|(i, _)| i & 255)).collect()
            };
            assert_eq!(logs(&a), logs(&b), "chunk ({cx}, {cz}) after a reset");
            assert_eq!(a.min_sy, b.min_sy);
        }
        assert!(w.resets >= 5, "{} resets", w.resets);
    });
}

/// Air never falls below the seed land's shade floor (row 0 aside), and the worlds the sampler serves populate without a panic: tall, Beta 1.7.3, Beta regions.
#[test]
fn shade_floor_and_other_worlds() {
    big_stack(|| {
        let mut infos = vec![SeedInfo::vanilla(5)];
        for id in ["beta-1.7.3", "beta-lands"] {
            infos.push(SeedInfo::preset(5, id).expect(id));
        }
        let mut tall = (*SeedInfo::vanilla(5).config).clone();
        tall.terrain.max_height = 512;
        tall.terrain.height_scale = 2.0;
        infos.push(SeedInfo::new(5, std::sync::Arc::new(tall), mc_worldgen_config::WorldBounds::TALL));
        for info in infos {
            let mut s = populated(&info);
            let col = s.column(3, -2);
            let mut solid = 0usize;
            for (si, slab) in col.slabs.iter().enumerate() {
                let Some(slab) = slab else { continue };
                let y0 = (col.min_sy + si as i32) * SLAB_HEIGHT;
                for (i, v) in slab.iter().enumerate() {
                    if !voxel::is_air(*v) {
                        solid += 1;
                    } else if y0 + (i >> 8) as i32 != 0 {
                        assert!(voxel::sky_light(*v) >= SEED_SHADE_SKY);
                    }
                }
            }
            assert!(solid > 256 * 40, "bounds {:?}: {solid} blocks", info.bounds);
        }
    });
}
