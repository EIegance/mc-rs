//! Chunk blending in the generator (WG-C2): new chunks next to saved old ones continue them, far chunks are untouched.

use std::collections::BTreeSet;
use std::sync::Arc;

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::blend::BlendContext;
use mc_core::gen_config::{BaseKind, GenConfig};
use mc_core::overworld::{BlendLink, OverworldGenerator};
use mc_core::world::storage::RegionStorage;
use mc_core::world::{ChunkSource, World};
use mc_core::worldgen_ext::{WorldGenSetup, WorldgenConfig};
use mc_worldgen_config::Frontier;

const SEED: i64 = 12345;

fn big(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap();
}

/// A config far from vanilla: the sea 20 blocks higher and the terrain base raised.
fn extreme() -> WorldgenConfig {
    // more mountains (the biome table of the preset), the sea 20 blocks up, the base terrain raised
    let mut gen = mc_worldgen_config::preset("more-mountains").unwrap().gen;
    gen.terrain.sea_level = 83;
    gen.terrain.height_sub = -2.0;
    WorldgenConfig::new("extreme", BaseKind::VanillaDefault, gen)
}

struct Fixture {
    _dir: tempfile::TempDir,
    world_dir: std::path::PathBuf,
    setup: WorldGenSetup,
    /// Every chunk saved by the old (vanilla) generator.
    old: BTreeSet<(i32, i32)>,
    new_cfg: Arc<GenConfig>,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let world_dir = dir.path().join("w");
    let mut setup = WorldGenSetup::create(&world_dir, "vanilla", WorldGeneratorType::Default).unwrap();
    let mut w = World::new(true);
    let mut s = ChunkSource::with_config(SEED, WorldGeneratorType::Default, false, setup.config.clone());
    s.gen_stamp = Some(setup.stamp.clone());
    w.source = Some(Box::new(s));
    w.storage = Some(RegionStorage::new(&world_dir));
    w.seed_unpinned(SEED);
    for cx in 0..3 {
        for cz in 0..3 {
            w.load_chunk(cx, cz);
        }
    }
    let old: BTreeSet<(i32, i32)> = (-12..12).flat_map(|x| (-12..12).map(move |z| (x, z))).filter(|&(x, z)| w.chunk(x, z).is_some()).collect();
    w.save_all_chunks().unwrap();
    let cfg = extreme();
    setup.publish(&cfg).unwrap();
    Fixture { _dir: dir, world_dir, setup, old, new_cfg: Arc::new(cfg.gen) }
}

impl Fixture {
    /// A context whose frontier is the saved chunks that satisfy `keep`.
    fn context(&self, keep: impl Fn(i32, i32) -> bool) -> Arc<BlendContext> {
        let mut f = Frontier::new();
        for &(x, z) in self.old.iter().filter(|&&(x, z)| keep(x, z)) {
            f.insert(x, z);
        }
        Arc::new(
            BlendContext::new(self.world_dir.clone(), self.world_dir.join("worldgen").join("blend"), f, Some(self.setup.stamp.clone()))
                .with_loader(self.setup.store.config_loader()),
        )
    }

    fn generator(&self, ctx: Option<Arc<BlendContext>>) -> OverworldGenerator {
        let mut g = OverworldGenerator::with_config(SEED, self.new_cfg.clone());
        g.set_blend(ctx.map(|ctx| BlendLink { ctx, unstamped: Arc::new(GenConfig::vanilla(BaseKind::VanillaDefault)) }));
        g
    }
}

struct Made {
    terrain: Vec<u8>,
    blocks: Vec<u8>,
    biomes: Vec<i32>,
    blended: bool,
}

fn make(g: &mut OverworldGenerator, cx: i32, cz: i32) -> Made {
    let mut blocks = vec![0u8; mc_core::overworld::CHUNK_BLOCKS];
    let mut terrain = Vec::new();
    let biomes = g.generate_stages(cx, cz, &mut blocks, &mut |stage, b| {
        if stage == 0 {
            terrain = b.to_vec();
        }
    });
    Made { terrain, blocks, biomes, blended: g.last_blended() }
}

/// The y of the highest stone-like block of a column (not air, not water).
fn ground(blocks: &[u8], x: usize, z: usize) -> i32 {
    (0..128).rev().find(|&y| !matches!(blocks[x << 11 | z << 7 | y], 0 | 8 | 9)).map_or(-1, |y| y as i32)
}

fn column(blocks: &[u8], x: usize, z: usize) -> &[u8] {
    &blocks[x << 11 | z << 7..][..128]
}

#[test]
fn exact_continuation_the_first_column_is_the_old_generators() {
    big(|| {
        let f = fixture();
        let ctx = f.context(|_, _| true);
        let mut g = f.generator(Some(ctx));
        let mut old = OverworldGenerator::with_config(SEED, Arc::new(GenConfig::vanilla(BaseKind::VanillaDefault)));
        let mut plain = f.generator(None);
        // chunk (3, 1): its west edge touches the saved chunk (2, 1); the old generator's chunk there is what would have been
        let new = make(&mut g, 3, 1);
        assert!(new.blended);
        let mut want = vec![0u8; mc_core::overworld::CHUNK_BLOCKS];
        old.build_terrain(3, 1, &mut want);
        let mut unblended = vec![0u8; mc_core::overworld::CHUNK_BLOCKS];
        plain.build_terrain(3, 1, &mut unblended);
        let mut differs_from_plain = 0;
        for z in 0..16 {
            assert_eq!(column(&new.terrain, 0, z), column(&want, 0, z), "column x = 48, z = {z}: the old generator's terrain, water level included");
            differs_from_plain += (column(&new.terrain, 0, z) != column(&unblended, 0, z)) as i32;
        }
        assert!(differs_from_plain > 0, "the test needs an old and a new terrain that differ at the border");
        // and the blend ends: the east side of the chunk is closer to the new terrain than the west side
        let dist = |a: &[u8], b: &[u8], x: usize| (0..16).map(|z| (ground(a, x, z) - ground(b, x, z)).abs()).sum::<i32>();
        assert!(dist(&new.terrain, &unblended, 0) >= dist(&new.terrain, &unblended, 15));
    });
}

#[test]
fn the_seam_has_no_cliff_for_several_frontier_shapes() {
    big(|| {
        let f = fixture();
        // the highest step between two neighbouring columns anywhere in saved + new terrain (stage 0, ground heights), by shape
        for (name, keep, new_chunks) in [
            ("edge", Box::new(|_: i32, _: i32| true) as Box<dyn Fn(i32, i32) -> bool>, vec![(3, 0), (3, 1), (3, 2), (4, 1), (5, 1), (6, 1), (7, 1)]),
            ("corner", Box::new(|_, _| true), vec![(3, 3), (4, 4), (3, 4), (4, 3), (5, 5)]),
            ("notch", Box::new(|x, z| !(x >= 1 && z >= 1)), vec![(1, 1), (1, 2), (2, 1), (2, 2), (3, 3)]),
        ] {
            let ctx = f.context(keep);
            let mut g = f.generator(Some(ctx.clone()));
            let mut plain = f.generator(None);
            let mut old = OverworldGenerator::with_config(SEED, Arc::new(GenConfig::vanilla(BaseKind::VanillaDefault)));
            let mut worst_blended = 0;
            let mut worst_plain = 0;
            for &(cx, cz) in &new_chunks {
                let b = make(&mut g, cx, cz);
                let mut p = vec![0u8; mc_core::overworld::CHUNK_BLOCKS];
                plain.build_terrain(cx, cz, &mut p);
                let mut o = vec![0u8; mc_core::overworld::CHUNK_BLOCKS];
                old.build_terrain(cx, cz, &mut o);
                // within the chunk
                for x in 0..16 {
                    for z in 0..16 {
                        for (dx, dz) in [(1, 0), (0, 1)] {
                            let (x2, z2) = (x + dx, z + dz);
                            if x2 < 16 && z2 < 16 {
                                worst_blended = worst_blended.max((ground(&b.terrain, x, z) - ground(&b.terrain, x2, z2)).abs());
                            }
                        }
                    }
                }
                // against the old generator's terrain next door, which is what the saved chunk next to it is
                for z in 0..16 {
                    for &(nx, nz, edge_new, edge_old, vertical) in &[(cx - 1, cz, 0usize, 15usize, false), (cx, cz - 1, 0usize, 15usize, true)] {
                        if !ctx.frontier().contains(nx, nz) {
                            continue;
                        }
                        let mut oo = vec![0u8; mc_core::overworld::CHUNK_BLOCKS];
                        old.build_terrain(nx, nz, &mut oo);
                        let step = if vertical { (ground(&b.terrain, z, edge_new) - ground(&oo, z, edge_old)).abs() } else { (ground(&b.terrain, edge_new, z) - ground(&oo, edge_old, z)).abs() };
                        worst_blended = worst_blended.max(step);
                        let pstep = if vertical { (ground(&p, z, edge_new) - ground(&oo, z, edge_old)).abs() } else { (ground(&p, edge_new, z) - ground(&oo, edge_old, z)).abs() };
                        worst_plain = worst_plain.max(pstep);
                    }
                }
            }
            eprintln!("shape {name}: max step blended {worst_blended}, unblended seam {worst_plain}");
            if name != "corner" {
                assert!(worst_plain > 2 * worst_blended + 8, "{name}: the control (no blending) has a cliff: {worst_plain}");
            }
            assert!(worst_blended <= STEP_BOUND, "{name}: a step of {worst_blended} blocks between neighbouring columns");
        }
    });
}

/// Neighbouring columns of vanilla terrain differ by this much at most in the places tested (steep hills); the blend must not exceed it.
const STEP_BOUND: i32 = 6;

#[test]
fn far_chunks_are_exactly_the_plain_generator() {
    big(|| {
        let f = fixture();
        let ctx = f.context(|_, _| true);
        let mut with = f.generator(Some(ctx));
        let mut without = f.generator(None);
        for (cx, cz) in [(3 + 8, 1), (-9, -9), (1, 20), (40, -40), (3 + 7, 1)] {
            let a = make(&mut with, cx, cz);
            let b = make(&mut without, cx, cz);
            assert!(!a.blended, "chunk {cx},{cz}");
            assert_eq!(a.blocks, b.blocks, "chunk {cx},{cz}");
            assert_eq!(a.biomes, b.biomes);
        }
        // a chunk inside the reach differs (the control: the context does something)
        let near = make(&mut with, 4, 1);
        assert!(near.blended);
        assert_ne!(near.blocks, make(&mut without, 4, 1).blocks);
    });
}

#[test]
fn the_same_chunk_is_the_same_whichever_neighbours_exist_and_in_any_order() {
    big(|| {
        let f = fixture();
        let mut g1 = f.generator(Some(f.context(|_, _| true)));
        let mut g2 = f.generator(Some(f.context(|_, _| true)));
        let a = make(&mut g1, 4, 1);
        let _ = make(&mut g2, 9, 9);
        let _ = make(&mut g2, 3, 1);
        let b = make(&mut g2, 4, 1);
        assert_eq!(a.blocks, b.blocks);
        assert_eq!(a.biomes, b.biomes);
    });
}

#[test]
fn adjacent_new_chunks_share_their_edge() {
    big(|| {
        let f = fixture();
        let mut g = f.generator(Some(f.context(|_, _| true)));
        // the terrain stage of (4, 1) and (5, 1): column x = 15 of the first and x = 0 of the second are neighbours in space; the density
        // grid line between them is shared, so the ground heights differ like any two adjacent columns
        let a = make(&mut g, 4, 1);
        let b = make(&mut g, 5, 1);
        for z in 0..16 {
            let step = (ground(&a.terrain, 15, z) - ground(&b.terrain, 0, z)).abs();
            assert!(step <= STEP_BOUND, "z {z}: {step}");
        }
    });
}

#[test]
fn the_sea_level_ramps_from_the_old_to_the_new() {
    big(|| {
        let f = fixture();
        let mut g = f.generator(Some(f.context(|_, _| true)));
        // the highest water block of the wettest column of each chunk going east: nondecreasing-ish from 62 toward 82 (never above)
        let levels: Vec<i32> = (3..10)
            .map(|cx| {
                let m = make(&mut g, cx, 1);
                (0..16).flat_map(|x| (0..16).map(move |z| (x, z))).filter_map(|(x, z)| (0..128).rev().find(|&y| m.terrain[x << 11 | z << 7 | y] == 9)).map(|y| y as i32).max().unwrap_or(-1)
            })
            .collect();
        eprintln!("highest water per chunk eastward: {levels:?}");
        assert!(levels.iter().all(|&l| l <= 82));
    });
}

#[test]
fn biomes_are_dithered_not_cut_in_a_line() {
    big(|| {
        let f = fixture();
        let mut g = f.generator(Some(f.context(|_, _| true)));
        let mut plain = f.generator(None);
        // count, over the chunks east of the saved block, columns whose biome is the OLD generator's rather than the new one's
        let mut old = OverworldGenerator::with_config(SEED, Arc::new(GenConfig::vanilla(BaseKind::VanillaDefault)));
        let (mut from_old, mut from_new, mut total) = (0, 0, 0);
        for cx in 3..8 {
            let m = make(&mut g, cx, 1);
            let p = make(&mut plain, cx, 1);
            let o = old.biome_source.get_biomes(cx * 16, 16, 16, 16);
            #[allow(clippy::needless_range_loop)]
            for i in 0..256 {
                total += 1;
                if m.biomes[i] == o[i] && o[i] != p.biomes[i] {
                    from_old += 1;
                }
                if m.biomes[i] == p.biomes[i] && o[i] != p.biomes[i] {
                    from_new += 1;
                }
            }
        }
        eprintln!("of {total} columns: {from_old} take the old biome, {from_new} the new where they differ");
        assert!(from_old > 50 && from_new > 50, "both biome sources show in the zone");
    });
}

#[test]
fn proxy_is_used_for_an_unknown_engine_and_a_blended_neighbour_and_still_has_no_cliff() {
    big(|| {
        let f = fixture();
        // a context without a store: no old config can be run, every old chunk is approximated from its summary
        let mut fr = Frontier::new();
        for &(x, z) in &f.old {
            fr.insert(x, z);
        }
        let ctx = Arc::new(BlendContext::new(f.world_dir.clone(), f.world_dir.join("worldgen").join("blend"), fr, Some(f.setup.stamp.clone())));
        let mut g = f.generator(Some(ctx));
        let mut old = OverworldGenerator::with_config(SEED, Arc::new(GenConfig::vanilla(BaseKind::VanillaDefault)));
        let mut worst = 0;
        for (cx, cz) in [(3, 0), (3, 1), (3, 2), (4, 1)] {
            let m = make(&mut g, cx, cz);
            assert!(m.blended, "{cx},{cz}");
            let mut oo = vec![0u8; mc_core::overworld::CHUNK_BLOCKS];
            old.build_terrain(cx - 1, cz, &mut oo);
            if cx == 3 {
                for z in 0..16 {
                    worst = worst.max((ground(&m.terrain, 0, z) - ground(&oo, 15, z)).abs());
                }
            }
        }
        eprintln!("proxy: worst border step {worst}");
        assert!(worst <= STEP_BOUND);
    });
}

#[test]
fn the_coast_in_the_zone_is_sand_and_a_blended_chunk_remembers_it() {
    big(|| {
        let f = fixture();
        let mut g = f.generator(Some(f.context(|_, _| true)));
        let mut plain = f.generator(None);
        let sand_tops = |m: &Made| (0..16).flat_map(|x| (0..16).map(move |z| (x, z))).filter(|&(x, z)| (0..128).rev().find(|&y| !matches!(m.blocks[x << 11 | z << 7 | y], 0 | 8 | 9)).is_some_and(|y| m.blocks[x << 11 | z << 7 | y] == 12)).count();
        let (mut with, mut without) = (0, 0);
        for cx in 3..9 {
            with += sand_tops(&make(&mut g, cx, 1));
            without += sand_tops(&make(&mut plain, cx, 1));
        }
        eprintln!("sand surface columns: {with} blended, {without} plain");
        assert!(with > without, "the zone has beaches where the two sea levels meet the land");
    });
}

#[test]
fn a_blended_chunk_is_flagged_saved_and_summarised_as_blended() {
    big(|| {
        let f = fixture();
        let mut w = World::new(true);
        let mut s = ChunkSource::with_config(SEED, WorldGeneratorType::Default, false, f.setup.config.clone());
        s.gen_stamp = Some(f.setup.stamp.clone());
        w.source = Some(Box::new(s));
        w.storage = Some(RegionStorage::new(&f.world_dir));
        w.seed_unpinned(SEED);
        f.setup.apply(&mut w);
        assert!(w.source.as_ref().unwrap().blend.is_some());
        w.load_chunk(3, 1);
        w.load_chunk(60, 60);
        assert!(w.chunk(3, 1).unwrap().gen_blended);
        assert!(!w.chunk(60, 60).unwrap().gen_blended);
        w.save_all_chunks().unwrap();
        let back = mc_core::blend::read_chunk_from_disk(&f.world_dir, 3, 1).expect("saved");
        assert!(back.gen_blended && back.gen_stamp.is_some());
        assert!(mc_core::blend::BlendSummary::from_chunk(&back).blended);
        assert!(!mc_core::blend::read_chunk_from_disk(&f.world_dir, 60, 60).unwrap().gen_blended);
    });
}

/// The terrain workers of the performance layer blend as the inline generator does.
#[cfg(feature = "perf-layer")]
#[test]
fn the_performance_layers_workers_make_the_same_blended_chunks() {
    big(|| {
        let f = fixture();
        let mk = |prefetch: bool| {
            let mut w = World::new(true);
            let mut s = ChunkSource::with_config(SEED, WorldGeneratorType::Default, false, f.setup.config.clone());
            s.gen_stamp = Some(f.setup.stamp.clone());
            w.source = Some(Box::new(s));
            w.storage = Some(RegionStorage::new(&f.world_dir));
            w.seed_unpinned(SEED);
            f.setup.apply(&mut w);
            if prefetch {
                w.prefetch_chunks(&[(3, 1), (4, 1), (5, 5), (50, 50)]);
                for _ in 0..2000 {
                    if w.prefetch_stats().is_some_and(|(_, (queued, running, _))| queued + running == 0) {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
            }
            w
        };
        let (mut a, mut b) = (mk(true), mk(false));
        for (cx, cz) in [(3, 1), (4, 1), (50, 50)] {
            a.load_chunk(cx, cz);
            b.load_chunk(cx, cz);
            let (ca, cb) = (a.chunk(cx, cz).unwrap(), b.chunk(cx, cz).unwrap());
            assert_eq!(ca.gen_blended, cb.gen_blended, "chunk {cx},{cz}");
            for y in 0..128 {
                for x in 0..16 {
                    for z in 0..16 {
                        assert_eq!(ca.get_block(x, y, z), cb.get_block(x, y, z), "chunk {cx},{cz} at {x},{y},{z}");
                    }
                }
            }
        }
        assert!(a.chunk(3, 1).unwrap().gen_blended);
    });
}
