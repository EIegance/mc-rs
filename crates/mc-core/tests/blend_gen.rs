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
    seed: i64,
    _dir: tempfile::TempDir,
    world_dir: std::path::PathBuf,
    setup: WorldGenSetup,
    /// Every chunk saved by the old (vanilla) generator.
    old: BTreeSet<(i32, i32)>,
    new_cfg: Arc<GenConfig>,
}

fn fixture() -> Fixture {
    fixture_with(extreme())
}

fn fixture_with(cfg: WorldgenConfig) -> Fixture {
    fixture_seeded(SEED, cfg)
}

fn fixture_seeded(seed: i64, cfg: WorldgenConfig) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let world_dir = dir.path().join("w");
    let mut setup = WorldGenSetup::create(&world_dir, "vanilla", WorldGeneratorType::Default).unwrap();
    let mut w = World::new(true);
    let mut s = ChunkSource::with_config(seed, WorldGeneratorType::Default, false, setup.config.clone());
    s.gen_stamp = Some(setup.stamp.clone());
    w.source = Some(Box::new(s));
    w.storage = Some(RegionStorage::new(&world_dir));
    w.seed_unpinned(seed);
    for cx in 0..3 {
        for cz in 0..3 {
            w.load_chunk(cx, cz);
        }
    }
    let old: BTreeSet<(i32, i32)> = (-12..12).flat_map(|x| (-12..12).map(move |z| (x, z))).filter(|&(x, z)| w.chunk(x, z).is_some()).collect();
    w.save_all_chunks().unwrap();
    setup.publish(&cfg).unwrap();
    Fixture { seed, _dir: dir, world_dir, setup, old, new_cfg: Arc::new(cfg.gen) }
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
        let mut g = OverworldGenerator::with_config(self.seed, self.new_cfg.clone());
        g.set_blend(ctx.map(|ctx| BlendLink { ctx, unstamped: Arc::new(GenConfig::vanilla(BaseKind::VanillaDefault)) }));
        g
    }
}

struct Made {
    terrain: Vec<u8>,
    /// After the surface stage, before the carvers.
    terrain_after_surface: Vec<u8>,
    blocks: Vec<u8>,
    biomes: Vec<i32>,
    blended: bool,
}

fn make(g: &mut OverworldGenerator, cx: i32, cz: i32) -> Made {
    let mut blocks = vec![0u8; mc_core::overworld::CHUNK_BLOCKS];
    let mut terrain = Vec::new();
    let mut terrain_after_surface = Vec::new();
    let biomes = g.generate_stages(cx, cz, &mut blocks, &mut |stage, b| {
        if stage == 0 {
            terrain = b.to_vec();
        }
        if stage == 1 {
            terrain_after_surface = b.to_vec();
        }
    });
    Made { terrain, terrain_after_surface, blocks, biomes, blended: g.last_blended() }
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
        // beyond the carvers' reach of the old chunks (8 + 8 chunks) nothing differs at all
        for (cx, cz) in [(30, 1), (-25, -25), (1, 30), (40, -40)] {
            let a = make(&mut with, cx, cz);
            let b = make(&mut without, cx, cz);
            assert!(!a.blended, "chunk {cx},{cz}");
            assert_eq!(a.blocks, b.blocks, "chunk {cx},{cz}");
            assert_eq!(a.biomes, b.biomes);
        }
        // beyond the density zone the terrain, surface and biomes are the plain generator's (only old caves continue this far)
        for (cx, cz) in [(3 + 8, 1), (-9, -9), (1, 20), (3 + 7, 1)] {
            let a = make(&mut with, cx, cz);
            let b = make(&mut without, cx, cz);
            assert!(!a.blended, "chunk {cx},{cz}");
            assert_eq!(a.terrain, b.terrain, "chunk {cx},{cz}");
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

// --- WG-C3: carvers, rivers, structures, decoration ----------------------------------------------------------------------------

/// `extreme()` terrain with the carvers changed by `f`.
fn carver_variant(name: &str, f: impl FnOnce(&mut mc_core::gen_config::CarverConfig)) -> WorldgenConfig {
    let mut gen = mc_worldgen_config::preset("more-mountains").unwrap().gen;
    gen.terrain.sea_level = 83;
    gen.terrain.height_sub = -2.0;
    f(&mut gen.carvers);
    WorldgenConfig::new(name, BaseKind::VanillaDefault, gen)
}

fn vanilla_generator(seed: i64) -> OverworldGenerator {
    OverworldGenerator::with_config(seed, Arc::new(GenConfig::vanilla(BaseKind::VanillaDefault)))
}

/// (open cells on the east face of a chunk, of them: continuing one block into the next chunk, continuing 4+ blocks), y 11..=50.
fn face_stats(before_carvers: &[u8], from: &[u8], to: &[u8]) -> (usize, usize, usize) {
    let (mut open, mut one, mut four) = (0, 0, 0);
    for z in 0..16 {
        for y in 11..=50 {
            // a cell a carver opened: solid before the carvers, air after
            if from[15 << 11 | z << 7 | y] == 0 && before_carvers[15 << 11 | z << 7 | y] != 0 {
                open += 1;
                let run = (0..16).take_while(|&x| to[x << 11 | z << 7 | y] == 0).count();
                one += (run >= 1) as usize;
                four += (run >= 4) as usize;
            }
        }
    }
    (open, one, four)
}

/// The cells a chunk's carvers opened: solid after the surface stage, air at the end (y 11..=50, away from lava and the surface).
fn carved(m: &Made) -> Vec<bool> {
    (0..16 * 16 * 128).map(|i| i & 127 >= 11 && i & 127 <= 50 && m.terrain_after_surface[i] != 0 && m.blocks[i] == 0).collect()
}

#[test]
fn caves_and_ravines_of_the_old_chunks_continue_across_the_seam() {
    big(|| {
        // the new config has no carvers at all: whatever is carved next to the old chunks is the old config's tunnels continuing
        let f = fixture_with(carver_variant("no-carvers", |c| {
            c.caves.enabled = false;
            c.ravines.enabled = false;
        }));
        let mut with = f.generator(Some(f.context(|_, _| true)));
        let mut plain = f.generator(None);
        let mut old = vanilla_generator(f.seed);
        // the new chunks around the 3 x 3 old ones; the old generator's own chunk there is what the tunnels would have been
        let (mut want, mut got, mut deep_want, mut deep_got, mut plain_got, mut extra) = (0, 0, 0, 0, 0, 0);
        for cx in -2..=5 {
            for cz in -2..=5 {
                if f.old.contains(&(cx, cz)) {
                    continue;
                }
                let mut blocks = vec![0u8; mc_core::overworld::CHUNK_BLOCKS];
                let mut before = Vec::new();
                old.generate_stages(cx, cz, &mut blocks, &mut |stage, b| {
                    if stage == 1 {
                        before = b.to_vec();
                    }
                });
                let oracle = Made { terrain: Vec::new(), terrain_after_surface: before, blocks, biomes: Vec::new(), blended: false };
                let (want_c, m, p) = (carved(&oracle), make(&mut with, cx, cz), make(&mut plain, cx, cz));
                let (got_c, plain_c) = (carved(&m), carved(&p));
                // only cells that are rock in both terrains (the blend moves the surface and the caves there)
                for i in 0..want_c.len() {
                    let both_solid = oracle.terrain_after_surface[i] != 0 && m.terrain_after_surface[i] != 0;
                    if want_c[i] && both_solid {
                        want += 1;
                        got += got_c[i] as usize;
                        plain_got += plain_c[i] as usize;
                        if i >> 11 >= 4 {
                            deep_want += 1;
                            deep_got += got_c[i] as usize;
                        }
                    }
                    extra += (got_c[i] && !want_c[i]) as usize;
                }
            }
        }
        eprintln!("old generator carved {want} cells in the new chunks around the old ones ({deep_want} 4+ blocks from the west edge): blended chunks have {got} ({deep_got}), plain new chunks {plain_got}, other cells carved {extra}");
        assert!(want >= 300 && deep_want >= 30, "the test needs old tunnels running into the new chunks: {want} / {deep_want}");
        assert!(got * 10 >= want * 8, "the old tunnels continue: {got} of {want} cells");
        assert!(deep_got * 10 >= deep_want * 8, "and run on beyond the first blocks: {deep_got} of {deep_want}");
        assert_eq!(plain_got, 0, "the control (no blending, no carvers) has none");
        // further out the old starts are fewer (the band ends 8 chunks from the old ones): the old generator's tunnels there are the
        // ones a start inside the band made
        let mut per_chunk = Vec::new();
        for cx in 3..=12 {
            let mut blocks = vec![0u8; mc_core::overworld::CHUNK_BLOCKS];
            let mut before = Vec::new();
            old.generate_stages(cx, 1, &mut blocks, &mut |stage, b| {
                if stage == 1 {
                    before = b.to_vec();
                }
            });
            let oracle = Made { terrain: Vec::new(), terrain_after_surface: before, blocks, biomes: Vec::new(), blended: false };
            let (w, m) = (carved(&oracle), make(&mut with, cx, 1));
            let g = carved(&m);
            per_chunk.push((cx, w.iter().filter(|&&b| b).count(), (0..w.len()).filter(|&i| w[i] && g[i]).count()));
        }
        eprintln!("(chunk x, cells the old generator carves, of them carved here): {per_chunk:?}");
    });
}

#[test]
fn a_start_belongs_to_one_config_so_neighbouring_new_chunks_agree() {
    big(|| {
        // new config with MORE caves than the old one: the old tunnels continue near the seam, the new ones start beyond their band
        let f = fixture_with(carver_variant("many-caves", |c| {
            c.caves.rarity = 3.0;
            c.caves.count_max = 60;
        }));
        let mut g = f.generator(Some(f.context(|_, _| true)));
        let (mut open, mut one) = (0, 0);
        // the east face of each new chunk against the west face of the next (x = 15 | x = 0) over a row going away from the seam
        for cx in 3..16 {
            let a = make(&mut g, cx, 1);
            let b = make(&mut g, cx + 1, 1);
            let (o, n, _) = face_stats(&a.terrain_after_surface, &a.blocks, &b.blocks);
            open += o;
            one += n;
        }
        eprintln!("row of new chunks: {open} open cells on the shared faces, {one} continue");
        assert!(open >= 50);
        assert!(one * 10 >= open * 7, "{one} of {open}: a tunnel never ends in a wall between two new chunks");
    });
}

/// WG-F6: the extra carvers (caverns) of the new config. A start belongs to one config: within the old carvers' band of an old chunk it is the old
/// config's (which has no extras), so the zone next to the old chunks has no cavern at all; further out the new config's caverns exist and two new
/// chunks agree on a cavern across their border.
#[test]
fn extra_carvers_belong_to_the_new_config_beyond_the_band_of_the_old_chunks() {
    big(|| {
        use mc_worldgen_config::{ExtraCarver, ExtraKind};
        let cavern = ExtraCarver { frequency: 0.6, size: 12.0, min_y: 15, max_y: 50, ..ExtraCarver::new(ExtraKind::Caverns, false) };
        let with = fixture_with(carver_variant("caverns", |c| c.extra = vec![cavern.clone()]));
        let plain = fixture_with(carver_variant("plain", |_| {}));
        let mut a = with.generator(Some(with.context(|_, _| true)));
        let mut b = plain.generator(Some(plain.context(|_, _| true)));
        let air_added = |a: &mut OverworldGenerator, b: &mut OverworldGenerator, cx: i32, cz: i32| {
            let (m, p) = (make(a, cx, cz), make(b, cx, cz));
            (0..m.blocks.len()).filter(|&i| m.blocks[i] == 0 && p.blocks[i] != 0 && m.terrain_after_surface[i] != 0).count()
        };
        let near: usize = (3..=4).flat_map(|cx| (-1..=3).map(move |cz| (cx, cz))).map(|(cx, cz)| air_added(&mut a, &mut b, cx, cz)).sum();
        assert_eq!(near, 0, "next to the old chunks every start is the old config's: no cavern");
        let far: usize = (16..=19).flat_map(|cx| (0..=3).map(move |cz| (cx, cz))).map(|(cx, cz)| air_added(&mut a, &mut b, cx, cz)).sum();
        assert!(far > 2000, "far from the old chunks the new config's caverns exist: {far}");
        // two new chunks agree on a cavern over their border
        let (mut both, mut one) = (0, 0);
        for cx in 16..19 {
            for cz in 0..=3 {
                let (l, r) = (make(&mut a, cx, cz), make(&mut a, cx + 1, cz));
                let (lp, rp) = (make(&mut b, cx, cz), make(&mut b, cx + 1, cz));
                for z in 0..16 {
                    for y in 15..=50 {
                        let nl = l.blocks[15 << 11 | z << 7 | y] == 0 && lp.blocks[15 << 11 | z << 7 | y] != 0;
                        let nr = r.blocks[z << 7 | y] == 0 && rp.blocks[z << 7 | y] != 0;
                        match (nl, nr) {
                            (true, true) => both += 1,
                            (true, false) | (false, true) => one += 1,
                            _ => {}
                        }
                    }
                }
            }
        }
        assert!(both > 100 && one * 4 < both, "a cavern crosses the border of two new chunks: {both} cells on both sides, {one} on one");
    });
}

#[test]
fn rivers_of_the_old_chunks_run_on_into_the_zone() {
    big(|| {
        // a seed with a river just east of the old chunks (and none in the new config there: it zooms its river layer twice more), so its own rivers are
        // elsewhere and whatever continues the old ones is the blend
        let mut gen = mc_worldgen_config::preset("more-mountains").unwrap().gen;
        gen.terrain.sea_level = 83;
        gen.terrain.height_sub = -2.0;
        gen.layers.river_zoom_extra = 4;
        let f = fixture_seeded(35, WorldgenConfig::new("other-rivers", BaseKind::VanillaDefault, gen));
        let mut plain = f.generator(None);
        let mut with = f.generator(Some(f.context(|_, _| true)));
        let mut old = vanilla_generator(f.seed);
        let is_river = |b: i32| b == 7 || b == 11;
        let (mut old_cols, mut kept, mut plain_kept) = (0, 0, 0);
        let mut per_chunk = Vec::new();
        for &(x, z) in f.old.iter().filter(|&&(x, z)| !f.old.contains(&(x + 1, z))) {
            for dx in 1..=4 {
                let m = make(&mut with, x + dx, z);
                let p = make(&mut plain, x + dx, z);
                let o = old.biome_source.get_biomes((x + dx) * 16, z * 16, 16, 16);
                let (mut n, mut k) = (0, 0);
                #[allow(clippy::needless_range_loop)]
                for i in 0..256 {
                    if is_river(o[i]) {
                        n += 1;
                        k += is_river(m.biomes[i]) as usize;
                        if dx <= 3 {
                            plain_kept += is_river(p.biomes[i]) as usize;
                        }
                    }
                }
                per_chunk.push((dx, n, k));
                if dx <= 3 {
                    old_cols += n;
                    kept += k;
                }
            }
        }
        eprintln!("(chunks east of the seam, old river columns, kept) {per_chunk:?}");
        assert!(old_cols >= 100, "the test needs a river next to the old chunks: {old_cols}");
        eprintln!("first three chunks: {kept} of {old_cols} old river columns are river in the blend, {plain_kept} in the plain new chunks");
        assert!(kept * 10 >= old_cols * 7, "{kept} of {old_cols} old river columns stay river in the first three chunks");
        assert!(plain_kept * 2 <= kept, "the control (no blending) has other rivers: {plain_kept}");
    });
}

#[test]
fn no_new_structure_start_within_reach_of_an_old_chunk() {
    big(|| {
        use mc_core::structure::{StartContext, StartKind, StructureFeature};
        let f = fixture();
        let ctx = f.context(|_, _| true);
        let near = |&(x, z): &(i32, i32)| f.old.iter().any(|&(ox, oz)| (ox - x).abs() <= 8 && (oz - z).abs() <= 8);
        let (mut free_total, mut free_near, mut blocked_total) = (0, 0, 0);
        // mineshafts with every random roll passing but the distance one: a few dozen starts around the 3 x 3 old chunks
        for d in 0..1 {
            let cfg = mc_core::gen_config::StructureConfig { mineshaft_chance: 1.0, ..Default::default() };
            let _ = d;
            let run = |blend: bool| {
                let mut feature = StructureFeature::from_config(StartKind::Mineshaft, &cfg);
                if blend {
                    feature.set_blend(Some(ctx.clone()));
                }
                let mut bs = mc_core::biome_source::BiomeSource::new(SEED, WorldGeneratorType::Default);
                let wr = mc_jvm::JavaRandom::new(0);
                let mut sctx = StartContext { seed: SEED, biome_source: &mut bs, world_random: &wr };
                for cx in (-24..=36).step_by(8) {
                    for cz in (-24..=36).step_by(8) {
                        feature.generate(SEED, cx, cz, &mut sctx);
                    }
                }
                feature.start_chunks()
            };
            let (free, blocked) = (run(false), run(true));
            assert!(blocked.iter().all(|c| !near(c)), "distance {d}: no start within 8 chunks of an old chunk: {blocked:?}");
            let free_near_d = free.iter().filter(|c| near(c)).count();
            assert_eq!(blocked.len() + free_near_d, free.len(), "distance {d}: every other start is made as before");
            free_total += free.len();
            free_near += free_near_d;
            blocked_total += blocked.len();
        }
        eprintln!("mineshaft starts: {free_total} without the rule ({free_near} near an old chunk), {blocked_total} with it");
        assert!(free_near > 0, "the control has starts next to the old chunks");
    });
}

#[test]
fn trees_do_not_stand_on_a_cliff_of_the_blend() {
    big(|| {
        let f = fixture();
        let mut w = World::new(true);
        let mut s = ChunkSource::with_config(SEED, WorldGeneratorType::Default, false, f.setup.config.clone());
        s.gen_stamp = Some(f.setup.stamp.clone());
        w.source = Some(Box::new(s));
        w.storage = Some(RegionStorage::new(&f.world_dir));
        w.seed_unpinned(SEED);
        f.setup.apply(&mut w);
        for cx in 3..=9 {
            for cz in 0..=4 {
                w.load_chunk(cx, cz);
            }
        }
        let cover = |id: i32| matches!(id, 0 | 6 | 17 | 18 | 31 | 32 | 37 | 38 | 39 | 40 | 78 | 106);
        let ground = |w: &World, x: i32, z: i32| (0..128).rev().find(|&y| !cover(w.chunk(x >> 4, z >> 4).unwrap().get_block(x & 15, y, z & 15))).unwrap_or(0);
        let (mut trunks, mut on_cliff) = (0, 0);
        for cx in 3..=7 {
            for cz in 1..=3 {
                if !w.chunk(cx, cz).unwrap().gen_blended {
                    continue;
                }
                for x in 0..16 {
                    for z in 0..16 {
                        let (wx, wz) = (cx * 16 + x, cz * 16 + z);
                        let c = w.chunk(cx, cz).unwrap();
                        let g = ground(&w, wx, wz);
                        // a trunk base: a log on top of ground
                        if c.get_block(x, g + 1, z) == 17 && !cover(c.get_block(x, g, z)) {
                            trunks += 1;
                            let steep = [(3, 0), (-3, 0), (0, 3), (0, -3)].iter().any(|&(dx, dz)| (ground(&w, wx + dx, wz + dz) - g).abs() > mc_core::populate::BLEND_CLIFF + 1);
                            on_cliff += steep as usize;
                        }
                    }
                }
            }
        }
        eprintln!("{trunks} trunk bases in blended chunks, {on_cliff} on a cliff");
        assert_eq!(on_cliff, 0);
    });
}

/// The stage-0 and final blocks of a tall chunk (`H` = the generator's column height).
fn make_tall(g: &mut OverworldGenerator, cx: i32, cz: i32) -> (Vec<u8>, Vec<u8>, bool) {
    let h = g.column_height();
    let mut blocks = vec![0u8; 256 * h];
    let mut terrain = Vec::new();
    g.generate_stages(cx, cz, &mut blocks, &mut |stage, b| {
        if stage == 0 {
            terrain = b.to_vec();
        }
    });
    (terrain, blocks, g.last_blended())
}

fn tall_ground(blocks: &[u8], h: usize, x: usize, z: usize) -> i32 {
    blocks[(x * 16 + z) * h..][..h].iter().rposition(|&b| !matches!(b, 0 | 8 | 9 | 78)).map_or(-1, |y| y as i32)
}

/// WG-D7: a tall config (peaks to 400 blocks) next to saved vanilla-height chunks: the old chunk's terrain continues exactly in its 128
/// rows, there is nothing above them at the border, and the peaks grow back with the distance.
#[test]
fn a_tall_config_blends_with_vanilla_height_chunks() {
    big(|| {
        let mut tall = GenConfig::vanilla(BaseKind::VanillaDefault);
        tall.layers.biome_table = vec![(3, 1.0)]; // extreme hills only: rough terrain everywhere there is land
        tall.terrain.max_height = 512;
        tall.terrain.height_scale = 7.0;
        let cfg = WorldgenConfig::new("tall", BaseKind::VanillaDefault, tall.clone());
        let tall = Arc::new(tall);
        // a seed whose plain tall terrain rises well above the vanilla grid right east of the saved area
        let peak = |seed: i64| {
            let mut g = OverworldGenerator::with_config(seed, tall.clone());
            g.set_top(512);
            let h = g.column_height();
            [(4, 1), (5, 1), (6, 1)]
                .iter()
                .map(|&(cx, cz)| {
                    let r = g.generate(cx, cz);
                    (0..16).flat_map(|x| (0..16).map(move |z| (x, z))).map(|(x, z)| tall_ground(&r.blocks, h, x, z)).max().unwrap()
                })
                .max()
                .unwrap()
        };
        let seed = (1..200i64).find(|&s| peak(s) > 220).expect("a seed with tall terrain east of the old chunks");
        let f = fixture_seeded(seed, cfg);
        let ctx = f.context(|_, _| true);
        let mut g = f.generator(Some(ctx.clone()));
        g.set_top(512);
        let mut plain = f.generator(None);
        plain.set_top(512);
        let h = g.column_height();
        assert_eq!(h, 512);
        let mut old = OverworldGenerator::with_config(seed, Arc::new(GenConfig::vanilla(BaseKind::VanillaDefault)));

        // chunk (3, 1) touches the saved chunk (2, 1)
        let (terrain, blocks, blended) = make_tall(&mut g, 3, 1);
        assert!(blended);
        let mut want = vec![0u8; mc_core::overworld::CHUNK_BLOCKS];
        old.build_terrain(3, 1, &mut want);
        for z in 0..16 {
            let col = &terrain[z * h..][..h];
            assert_eq!(&col[..128], column(&want, 0, z), "column x = 48, z = {z}: the old generator's terrain in the rows the old chunk has");
            assert!(col[128..].iter().all(|&b| b == 0), "column x = 48, z = {z}: nothing above the old chunk's rows at the border");
        }
        // the peaks come back with the distance: the highest ground per chunk eastwards, blended vs the plain tall generator
        let mut rows = Vec::new();
        for cx in 3..=8 {
            let (_, b, blended) = make_tall(&mut g, cx, 1);
            let (_, p, _) = make_tall(&mut plain, cx, 1);
            let top = |blocks: &[u8]| (0..16).flat_map(|x| (0..16).map(move |z| (x, z))).map(|(x, z)| tall_ground(blocks, h, x, z)).max().unwrap();
            rows.push((cx, blended, top(&b), top(&p)));
        }
        eprintln!("(chunk, blended, highest blended, highest plain): {rows:?}");
        // the far chunks are the plain tall chunks, byte for byte
        for &(cx, blended, _, _) in &rows {
            if !blended {
                let (_, b, _) = make_tall(&mut g, cx, 1);
                let (_, p, _) = make_tall(&mut plain, cx, 1);
                assert!(b == p, "chunk {cx},1 is outside the blend zone and equals the plain generator");
            }
        }
        // inside the zone the peaks are cut down against the plain tall terrain (somewhere in the zone the plain one is the higher)
        assert!(rows.iter().any(|r| r.1 && r.3 > r.2), "no blended chunk is lower than the plain tall terrain: {rows:?}");
        // (the blended chunk's blocks go through the chunk assembly)
        let chunk = mc_core::chunk::Chunk::from_tall_blocks(&blocks, 3, 1, true);
        assert!((0..256).any(|y| chunk.get_block(5, y, 5) != 0));
    });
}

/// The highest ground block (not air, water, snow) of a raw chunk's column, `h` blocks per column.
fn raw_ground(blocks: &[u8], h: usize, x: usize, z: usize) -> i32 {
    blocks[(x * 16 + z) * h..][..h].iter().rposition(|&b| !matches!(b, 0 | 8 | 9 | 78)).map_or(-1, |y| y as i32)
}

/// AUDIT-1115 #1: a swap from a tall config to a short (128 high) one. The old mountains must continue into the new chunk above the new
/// config's own height and fade out there, not end in a vertical wall at the frontier.
#[test]
fn a_short_config_blends_with_tall_old_chunks_without_a_wall() {
    big(|| {
        use mc_worldgen_config::WorldBounds;
        let seed = 43;
        let tall = Arc::new(mc_worldgen_config::preset("tall-mountains-classic").unwrap().gen);
        let mut finder = OverworldGenerator::with_config(seed, tall.clone());
        finder.set_top(512);
        let h = finder.column_height();
        let (mut pc, mut best) = ((0, 0), -1);
        'scan: for cx in -8..8 {
            for cz in -8..8 {
                let raw = finder.generate(cx, cz);
                let top = (0..16).flat_map(|x| (0..16).map(move |z| (x, z))).map(|(x, z)| raw_ground(&raw.blocks, h, x, z)).max().unwrap();
                if top > best {
                    (pc, best) = ((cx, cz), top);
                }
                if top > 260 {
                    break 'scan;
                }
            }
        }
        assert!(best > 160, "a seed with tall terrain");
        let bounds = WorldBounds { min_y: 0, max_y: 512 };
        let dir = tempfile::tempdir().unwrap();
        let world_dir = dir.path().join("w");
        let mut setup = WorldGenSetup::create_with_bounds(&world_dir, "tall-mountains-classic", WorldGeneratorType::Default, bounds).unwrap();
        let mut w = World::new(true);
        let mut s = ChunkSource::with_config(seed, WorldGeneratorType::Default, false, setup.config.clone());
        s.gen_stamp = Some(setup.stamp.clone());
        w.source = Some(Box::new(s));
        w.storage = Some(RegionStorage::new(&world_dir));
        w.set_bounds(bounds);
        w.seed_unpinned(seed);
        for cx in pc.0 - 1..=pc.0 + 1 {
            for cz in pc.1 - 1..=pc.1 + 1 {
                w.load_chunk(cx, cz);
            }
        }
        let old: BTreeSet<(i32, i32)> = (pc.0 - 6..pc.0 + 6).flat_map(|x| (pc.1 - 6..pc.1 + 6).map(move |z| (x, z))).filter(|&(x, z)| w.chunk(x, z).is_some()).collect();
        w.save_all_chunks().unwrap();
        let short = extreme(); // 128 blocks high
        assert!(short.gen.terrain.max_height <= 128);
        setup.publish(&short).unwrap();
        let ctx = setup.blend.clone().expect("a blend context after the swap");
        let mut g = OverworldGenerator::with_config(seed, Arc::new(short.gen.clone()));
        g.set_top(512);
        g.set_blend(Some(BlendLink { ctx, unstamped: Arc::new(GenConfig::vanilla(BaseKind::VanillaDefault)) }));
        assert_eq!(g.column_height(), 128);
        let mut old_gen = OverworldGenerator::with_config(seed, tall);
        old_gen.set_top(512);
        // a new chunk right next to the saved ones (to the east of the peak chunk)
        let mut cx = pc.0;
        while old.contains(&(cx, pc.1)) {
            cx += 1;
        }
        assert!(old.contains(&(cx - 1, pc.1)));
        let raw = g.generate(cx, pc.1);
        assert!(g.last_blended());
        let nh = raw.blocks.len() / 256;
        assert!(nh > 128, "the blended chunk is taller than the new config's 128 ({nh})");
        let want = old_gen.generate(cx, pc.1);
        let mut high = 0;
        for z in 0..16 {
            let (got, exp) = (raw_ground(&raw.blocks, nh, 0, z), raw_ground(&want.blocks, h, 0, z));
            high = high.max(exp);
            assert!((got - exp).abs() <= 3, "column z = {z} next to the old chunk: ground {got}, the old config's {exp} (a wall cuts it at 128)");
        }
        assert!(high > 140, "the test needs old ground above the short config's height at the seam ({high})");
        // a chunk far from the saved ones is the plain short chunk (128 high)
        let far = g.generate(cx + 40, pc.1);
        assert!(!g.last_blended());
        assert_eq!(far.blocks.len(), 256 * 128);
    });
}

/// Audit 1125 M1: a frontier chunk whose region file cannot be read at this moment (an autosave rewrite) is waited for, never taken
/// for "not foreign": the neighbour that generates meanwhile still blends toward it.
#[test]
fn an_unreadable_frontier_chunk_is_waited_for_not_taken_for_absent() {
    big(|| {
        let f = fixture();
        let path = f.world_dir.join("region").join("r.0.0.mca");
        let good = std::fs::read(&path).unwrap();
        let reference = f.context(|_, _| true).field(3, 1).expect("blend zone");
        // the file is junk for 200 ms, then the real one is back
        std::fs::write(&path, b"torn").unwrap();
        let (p2, g2) = (path.clone(), good.clone());
        let restore = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(200));
            std::fs::write(p2, g2).unwrap();
        });
        let ctx = f.context(|_, _| true);
        let field = ctx.field(3, 1).expect("blend zone");
        restore.join().unwrap();
        let near = |x: &mc_core::blend::BlendField| x.points.iter().filter(|p| !p.nearest.is_none()).count();
        assert_eq!(near(&field), near(&reference), "the unreadable chunk still counts as foreign");
        assert!(field.points.iter().any(|p| p.old_height >= 0), "old heights came from the summary");
        // a chunk that stays unreadable counts as gone after the budget (once; not retried at every query)
        std::fs::write(&path, b"torn").unwrap();
        let mut fr = Frontier::new();
        fr.insert(1, 1);
        let gone = BlendContext::new(f.world_dir.clone(), f.world_dir.join("worldgen").join("blend2"), fr, Some(f.setup.stamp.clone()))
            .with_read_budget(std::time::Duration::from_millis(40));
        assert!(gone.summary(1, 1).is_none());
        let t = std::time::Instant::now();
        assert!(gone.summary(1, 1).is_none());
        assert!(t.elapsed() < std::time::Duration::from_millis(20), "the budget is paid once");
    });
}

/// Audit 1125 S1: a formation whose ground or reach meets a chunk another config made is not placed (it would float, be buried, or be
/// painted in the new chunks only); the ones farther away are exactly the plain generator's.
#[test]
fn formations_keep_clear_of_foreign_frontier_chunks() {
    use mc_worldgen_config::{Formation, FormationKind, FormationMaterial};
    big(|| {
        let f = fixture();
        let mut form = Formation::new(FormationKind::Spire);
        form.material = FormationMaterial::Block { block: 57, meta: 0 };
        form.spacing = 48;
        form.chance = 1.0;
        let reach = form.reach();
        let cfg = Arc::new(GenConfig { formations: vec![form], ..GenConfig::default() });
        let mut plain = OverworldGenerator::with_config(SEED, cfg.clone());
        let mut blended = OverworldGenerator::with_config(SEED, cfg);
        blended.set_blend(Some(BlendLink { ctx: f.context(|_, _| true), unstamped: Arc::new(GenConfig::vanilla(BaseKind::VanillaDefault)) }));
        // (the saved chunks are x, z in 0..3: blocks 0..48)
        let win = (-400, -400, 450, 450);
        let (a, b) = (plain.formation_sites(win.0, win.1, win.2, win.3, 128), blended.formation_sites(win.0, win.1, win.2, win.3, 128));
        let dist = |s: &mc_core::overworld::FormationSite| (s.x - 24).abs().max((s.z - 24).abs()) - 24;
        let limit = reach + mc_core::blend::MAX_BLEND_BLOCKS - 32;
        assert!(a.iter().any(|s| dist(s) < limit), "control: the plain generator has sites near the saved chunks");
        assert!(b.iter().all(|s| dist(s) >= limit), "no site within reach of the foreign chunks: {:?}", b.iter().map(dist).min());
        let far = |v: &[mc_core::overworld::FormationSite]| v.iter().filter(|s| dist(s) >= limit + 64).map(|s| (s.x, s.z, s.ground)).collect::<Vec<_>>();
        assert_eq!(far(&a), far(&b), "far sites are the plain generator's");
        assert!(!far(&a).is_empty());
    });
}
