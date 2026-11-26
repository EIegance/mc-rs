//! SEEDGEN-LOD S1/S4: the workers fill the cache from the seed under a thread budget, a changed ask drops the queue, real data wins, the frame thread does
//! nothing but queue swaps.

use super::*;
use crate::biome_layer::WorldGeneratorType;
use crate::lod_ingest::LodIngest;
use crate::lod_vox::{commit_columns, voxelize_chunk};
use crate::overworld::{OverworldGenerator, RawChunk};
use crate::world::World;
use mc_lod::voxel;
use mc_lod::{SectionKey, Source};
use mc_worldgen_config::{GenConfig, WorldBounds};

fn info(seed: i64) -> SeedInfo {
    SeedInfo::new(seed, Arc::new(GenConfig::vanilla(WorldGeneratorType::Default)), WorldBounds::VANILLA)
}

fn ingest() -> (tempfile::TempDir, LodIngest) {
    let d = tempfile::tempdir().unwrap();
    let i = LodIngest::open(d.path(), 0, mc_lod::DEFAULT_TOP_LEVEL).unwrap();
    (d, i)
}

fn wait_idle(s: &SeedSource) {
    let t0 = Instant::now();
    while !s.idle() {
        assert!(t0.elapsed() < Duration::from_secs(120), "the source did not finish: {:?}", s.stats());
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The generated chunk (terrain and surface only) of a vanilla world, as a real chunk the client would hold.
fn real_chunk(seed: i64, cx: i32, cz: i32) -> mc_core_chunk::Chunk {
    let mut g = OverworldGenerator::new(seed, WorldGeneratorType::Default);
    let mut blocks = vec![0u8; 256 * 128];
    let biomes = g.generate_base(cx, cz, &mut blocks, &mut |_, _| {});
    let mut ids = [0u8; 256];
    for (o, b) in ids.iter_mut().zip(biomes.iter()) {
        *o = *b as u8;
    }
    let raw = RawChunk { blocks, biomes: ids, random_after: None, bands: None, meta: None };
    World::chunk_from_raw(&raw, cx, cz, true, false)
}

use crate::chunk as mc_core_chunk;

#[test]
fn the_setting_scales_with_the_cores() {
    // Auto = cores / 4, at least 1, at most 6 (user 2026-11-11)
    for (logical, want) in [(1, 1), (2, 1), (4, 1), (8, 2), (12, 3), (16, 4), (24, 6), (64, 6)] {
        assert_eq!(thread_count(0, logical), want, "{logical} cores");
    }
    assert_eq!(thread_count(3, 64), 3);
    assert_eq!(thread_count(16, 2), 16);
    assert_eq!(thread_count(99, 2), 16);
}

#[test]
fn the_env_override_caps_the_workers() {
    assert_eq!(thread_count_env(0, 16, None), 4);
    assert_eq!(thread_count_env(0, 16, Some("2")), 2);
    assert_eq!(thread_count_env(5, 16, Some(" 2 ")), 2);
    assert_eq!(thread_count_env(0, 16, Some("0")), 1);
    assert_eq!(thread_count_env(0, 16, Some("99")), 16);
    assert_eq!(thread_count_env(3, 16, Some("garbage")), 3);
}

/// V2-7: a source started with `lod_seed_populate` off stores the near levels under the near-statistics stamp and the far ones under the plain one; a source
/// of the other setting then finds the near nodes stale (made again) and the far ones current (skipped).
#[test]
fn the_populate_setting_restamps_only_the_near_levels() {
    let (_d, ing) = ingest();
    let i = info(5);
    let stamp = i.stamp();
    let nodes: Vec<Node> = vec![(0, 0, 0), (1, 0, 0), (2, 0, 0)];
    let src = SeedSource::start_with(i.clone(), ing.seed_sink(), 1, Duration::ZERO, false).unwrap();
    assert!(!src.populates());
    src.want(&nodes);
    wait_idle(&src);
    for &(l, x, z) in &nodes {
        let m = ing.store().meta(SectionKey::new(0, l, x, 0, z)).unwrap();
        let want = if l <= 1 { stamp ^ crate::lod_seed::NEAR_STATS_STAMP } else { stamp };
        assert_eq!((m.source, m.stamp), (Source::Seed, want), "L{l}");
    }
    drop(src);
    let src = SeedSource::start_with(i, ing.seed_sink(), 1, Duration::ZERO, true).unwrap();
    src.want(&nodes);
    wait_idle(&src);
    let st = src.stats();
    assert_eq!((st.made, st.skipped), (2, 1), "the two near nodes are made again, the far one is current");
    for &(l, x, z) in &nodes {
        assert_eq!(ing.store().meta(SectionKey::new(0, l, x, 0, z)).unwrap().stamp, stamp, "L{l}");
    }
}

#[test]
fn the_workers_fill_the_cache_and_answer_the_nodes() {
    let (_d, ing) = ingest();
    let i = info(5);
    let stamp = i.stamp();
    let src = SeedSource::start(i, ing.seed_sink(), 2, Duration::ZERO).unwrap();
    let nodes: Vec<Node> = vec![(1, 0, 0), (0, 0, 0), (0, 1, 0), (2, 0, 0), (3, -1, -1), (5, 0, 0)];
    src.want(&nodes);
    wait_idle(&src);
    let st = src.stats();
    assert_eq!((st.made, st.skipped), (6, 0));
    let mut done = ing.take_remote_done();
    done.sort_unstable();
    let mut want: Vec<_> = nodes.iter().map(|&(l, x, z)| (0i8, l, x, z)).collect();
    want.sort_unstable();
    assert_eq!(done, want, "every node is answered");
    for &(l, x, z) in &nodes {
        let k = SectionKey::new(0, l, x, 0, z);
        let m = ing.store().meta(k).unwrap_or_else(|| panic!("L{l} {x},{z} has its bedrock row"));
        assert_eq!((m.source, m.stamp), (Source::Seed, stamp));
    }
    // asking again costs a look, no generating
    src.want(&nodes);
    wait_idle(&src);
    let st = src.stats();
    assert_eq!((st.made, st.skipped), (6, 6));
    assert!(st.gen_ns > 0);
    // the cache's change notes reach the draw side
    assert!(!ing.take_changed().is_empty());
}

#[test]
fn no_more_workers_than_the_budget() {
    for threads in [1usize, 3] {
        let (_d, ing) = ingest();
        let src = SeedSource::start(info(6), ing.seed_sink(), threads, Duration::ZERO).unwrap();
        let nodes: Vec<Node> = (0..4).flat_map(|x| (0..3).map(move |z| (1u8, x, z))).collect();
        src.want(&nodes);
        wait_idle(&src);
        let st = src.stats();
        assert_eq!(st.made, 12);
        assert!(st.peak_running >= 1 && st.peak_running <= threads, "{threads} workers, peak {}", st.peak_running);
        assert_eq!(st.threads, threads);
        let names: Vec<String> = ing.worker_threads();
        assert!(names.iter().all(|n| !n.starts_with("lod-seed")), "seed workers never touch the ingest's own pools: {names:?}");
    }
}

#[test]
fn moving_on_drops_the_queue() {
    let (_d, ing) = ingest();
    let src = SeedSource::start(info(7), ing.seed_sink(), 1, Duration::ZERO).unwrap();
    src.set_paused(true);
    let far: Vec<Node> = (0..200).map(|x| (1u8, 100 + x, 100)).collect();
    src.want(&far);
    assert_eq!(src.stats().queued, 200);
    assert!(src.is_known((1, 150, 100)));
    // the view moved: only these are wanted now
    src.want(&[(1, 0, 0), (1, 1, 0)]);
    assert_eq!(src.stats().queued, 2);
    assert!(!src.is_known((1, 150, 100)));
    src.set_paused(false);
    wait_idle(&src);
    assert_eq!(src.stats().made, 2, "only the nodes of the last ask were made");
    assert!(ing.store().meta(SectionKey::new(0, 1, 100, 0, 100)).is_none());
}

#[test]
fn nothing_is_made_while_paused() {
    let (_d, ing) = ingest();
    let src = SeedSource::start(info(8), ing.seed_sink(), 1, Duration::from_millis(400)).unwrap();
    src.want(&[(0, 0, 0)]);
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(src.stats().made, 0, "the join pause holds the first moments back");
    wait_idle(&src);
    assert_eq!(src.stats().made, 1);
    src.pause_for(Duration::from_millis(300));
    src.want(&[(0, 5, 5)]);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(src.stats().made, 1);
    wait_idle(&src);
    assert_eq!(src.stats().made, 2);
}

#[test]
fn the_frame_thread_only_swaps_a_queue() {
    let (_d, ing) = ingest();
    let src = SeedSource::start(info(9), ing.seed_sink(), 1, Duration::from_secs(3600)).unwrap();
    let nodes: Vec<Node> = (0..2000).map(|x| (2u8, x, 0)).collect();
    let t0 = Instant::now();
    for _ in 0..20 {
        src.want(&nodes);
        let _ = src.stats();
    }
    assert!(t0.elapsed() < Duration::from_millis(500), "20 asks of 2000 nodes took {:?}", t0.elapsed());
    // (dropping while paused and loaded ends the worker quickly)
    let t1 = Instant::now();
    drop(src);
    assert!(t1.elapsed() < Duration::from_secs(2));
}

#[test]
fn a_beta_world_has_a_source_now() {
    // (L12: the sampler makes every world type; it used to reject the Beta 1.7.3 terrain)
    let (_d, ing) = ingest();
    let mut g = GenConfig::vanilla(WorldGeneratorType::Default);
    g.beta = Some(mc_worldgen_config::BetaTerrain {});
    g.band_biomes = mc_worldgen_config::BandBiome::beta_set();
    let src = SeedSource::start(SeedInfo::new(1, Arc::new(g), WorldBounds::VANILLA), ing.seed_sink(), 1, Duration::ZERO);
    assert!(src.is_some());
}

/// Real chunks the cache holds are never replaced by seed voxels; the open air of a part with real data is filled, and the section is Mixed.
#[test]
fn real_data_wins_over_the_seed() {
    let (_d, ing) = ingest();
    let i = info(10);
    let sampler_stamp = i.stamp();
    // a real chunk (0, 0), with a block the generator never makes at the surface (gold) on one column, so the test can tell real from seed
    let mut real = real_chunk(10, 0, 0);
    let y = (0..255).rev().find(|&y| real.get_block(3, y, 3) != 0).unwrap();
    real.set_block(3, y, 3, 41, 0, true);
    let col = voxelize_chunk(&mut real, 0, true, 777);
    commit_columns(ing.store(), std::slice::from_ref(&col), 1).unwrap();
    let key = SectionKey::new(0, 0, 0, y >> 5, 0);
    let before = ing.store().get(key).unwrap().unwrap();
    assert_eq!(before.source, Source::Real);
    assert_eq!(voxel::block_id(before.get(3, (y & 31) as usize, 3)), 41);

    let src = SeedSource::start(i, ing.seed_sink(), 1, Duration::ZERO).unwrap();
    src.want(&[(0, 0, 0), (1, 0, 0)]);
    wait_idle(&src);
    let after = ing.store().get(key).unwrap().unwrap();
    // chunk (0,0) is the quarter x 0..16, z 0..16 of the section: untouched
    for yy in 0..32 {
        for z in 0..16 {
            for x in 0..16 {
                assert_eq!(after.get(x, yy, z), before.get(x, yy, z), "real voxel ({x},{yy},{z})");
            }
        }
    }
    // the other quarters of the lowest row came from the seed: the bedrock layer is there, and the section is Mixed
    let bottom = ing.store().get(SectionKey::new(0, 0, 0, 0, 0)).unwrap().unwrap();
    assert_eq!(bottom.source, Source::Mixed);
    assert!((0..32).all(|z| (0..32).all(|x| !voxel::is_air(bottom.get(x, 0, z)))));
    // a node next door is made whole, from the seed
    src.want(&[(0, 1, 0)]);
    wait_idle(&src);
    let seed_only = ing.store().get(SectionKey::new(0, 0, 1, 0, 0)).unwrap().unwrap();
    assert_eq!((seed_only.source, seed_only.stamp), (Source::Seed, sampler_stamp));
    // and a real chunk arriving over a seed section replaces only its quarter and keeps the rest
    let mut c2 = voxelize_chunk(&mut real_chunk(10, 2, 0), 0, true, 888);
    c2.stamp = 888;
    commit_columns(ing.store(), &[c2], 1).unwrap();
    let merged = ing.store().get(SectionKey::new(0, 0, 1, 0, 0)).unwrap().unwrap();
    assert_eq!(merged.source, Source::Mixed, "a section with real and seed parts is Mixed");
    assert!((0..32).all(|z| (0..32).all(|x| !voxel::is_air(merged.get(x, 0, z)))));
    // the mips above kept the seed's terrain where the real children have none (the level-1 node over (0,0) was made from the seed first)
    let l1 = ing.store().get(SectionKey::new(0, 1, 0, 0, 0)).unwrap().unwrap();
    assert!((0..32).all(|z| (0..32).all(|x| !voxel::is_air(l1.get(x, 0, z)))), "the level-1 bedrock layer has no hole");
}

#[test]
fn a_new_stamp_purges_the_old_seed_sections() {
    let (_d, ing) = ingest();
    let a = info(11);
    let src = SeedSource::start(a.clone(), ing.seed_sink(), 1, Duration::ZERO).unwrap();
    src.want(&[(2, 0, 0)]);
    wait_idle(&src);
    drop(src);
    let k = SectionKey::new(0, 2, 0, 0, 0);
    assert_eq!(ing.store().meta(k).unwrap().stamp, a.stamp());
    // another seed: the sections of the first are stale
    let b = info(12);
    assert_ne!(a.stamp(), b.stamp());
    let src = SeedSource::start(b, ing.seed_sink(), 1, Duration::from_secs(3600)).unwrap();
    let t0 = Instant::now();
    while ing.store().meta(k).is_some() {
        assert!(t0.elapsed() < Duration::from_secs(10), "the stale node was not purged");
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(src);
}

/// WG-PERF-A: a level-1 node was made from its four level-0 children; the ones in the queue are put with it (no second generation: no level-0 node is made
/// for them), the others are made as before, and every ask is answered once.
#[test]
fn a_level_one_node_puts_the_level_zero_children_the_view_waits_for() {
    let (_d, ing) = ingest();
    let i = info(11);
    let stamp = i.stamp();
    let src = SeedSource::start(i.clone(), ing.seed_sink(), 1, Duration::ZERO).unwrap();
    src.set_paused(true);
    // (the children of L1 (0, 0) are L0 (0..1, 0..1); L0 (2, 0) is not one of them)
    let nodes: Vec<Node> = vec![(1, 0, 0), (0, 0, 0), (0, 1, 0), (0, 0, 1), (0, 1, 1), (0, 2, 0)];
    src.want(&nodes);
    src.set_paused(false);
    wait_idle(&src);
    let st = src.stats();
    assert_eq!((st.made, st.skipped), (6, 0));
    assert_eq!((st.by_level[1].0, st.by_level[0].0), (1, 1), "one level-1 node, and only L0 (2, 0) was made on its own");
    let mut done = ing.take_remote_done();
    done.sort_unstable();
    let mut want: Vec<_> = nodes.iter().map(|&(l, x, z)| (0i8, l, x, z)).collect();
    want.sort_unstable();
    assert_eq!(done, want, "every ask is answered");
    let mut fresh = Sampler::new(&i).unwrap();
    for (kx, kz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
        let key = SectionKey::new(0, 0, kx, 0, kz);
        let m = ing.store().meta(key).unwrap_or_else(|| panic!("child ({kx},{kz}) is stored"));
        assert_eq!((m.source, m.stamp), (Source::Seed, stamp));
        let got = ing.store().get(key).unwrap().unwrap();
        assert_eq!(got.to_dense(), fresh.node(0, kx, kz)[&0].to_dense(), "child ({kx},{kz}) holds what its own node would");
    }
    // a child nobody asked for is not stored
    src.want(&[(1, 5, 5)]);
    wait_idle(&src);
    assert!(ing.store().meta(SectionKey::new(0, 0, 10, 0, 10)).is_none());
}

/// LOD-ORDER (user 2026-11-25, "quick land, then details"): one populating source makes a near node first as the quick statistical land (its own stamp), then the
/// populated version replaces it; the quick land never replaces a cached populated node; the far levels have one making.
#[test]
fn a_populating_source_makes_the_quick_near_land_first_and_the_populated_version_after() {
    let (_d, ing) = ingest();
    let i = info(5);
    let stamp = i.stamp();
    let quick_stamp = stamp ^ crate::lod_seed::NEAR_STATS_STAMP;
    let src = SeedSource::start_with(i, ing.seed_sink(), 1, Duration::ZERO, true).unwrap();
    assert!(src.populates());
    let stamp_of = |l: u8, x: i32, z: i32| ing.store().meta(SectionKey::new(0, l, x, 0, z)).map(|m| m.stamp);
    src.want_modes(&[((0, 0, 0), true), ((1, 0, 0), true), ((2, 0, 0), true)]);
    wait_idle(&src);
    assert_eq!((stamp_of(0, 0, 0), stamp_of(1, 0, 0)), (Some(quick_stamp), Some(quick_stamp)), "the near nodes are the quick land");
    assert_eq!(stamp_of(2, 0, 0), Some(stamp), "level 2 has one making");
    assert_eq!(src.stats().made, 3);
    // the populated pass replaces the quick land
    src.want_modes(&[((0, 0, 0), false), ((1, 0, 0), false)]);
    wait_idle(&src);
    assert_eq!((stamp_of(0, 0, 0), stamp_of(1, 0, 0)), (Some(stamp), Some(stamp)), "the populated version replaced it");
    // a quick ask over a populated node is answered without making anything or going back
    let made = src.stats().made;
    ing.take_remote_done();
    src.want_modes(&[((0, 0, 0), true), ((1, 0, 0), true)]);
    wait_idle(&src);
    assert_eq!(src.stats().made, made, "nothing was made");
    assert_eq!((stamp_of(0, 0, 0), stamp_of(1, 0, 0)), (Some(stamp), Some(stamp)), "the cache keeps the populated version");
    assert_eq!(ing.take_remote_done().len(), 2, "both are answered");
}
