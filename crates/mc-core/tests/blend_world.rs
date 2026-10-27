//! Chunk blending foundations on a real saved world (WG-C1): the frontier taken when a config is activated, the summaries read from
//! the chunks on disk, the distance field, and generation staying exactly as it was.

use std::collections::BTreeSet;

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::blend::{BlendContext, BlendSummary, MAX_BLEND_BLOCKS};
use mc_core::chunk::Chunk;
use mc_core::world::storage::RegionStorage;
use mc_core::world::{ChunkSource, World};
use mc_core::worldgen_ext::WorldGenSetup;
use mc_worldgen_config::preset;

fn big(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap();
}

const SEED: i64 = 12345;

fn world_with(setup: &WorldGenSetup, dir: &std::path::Path) -> World {
    let mut w = World::new(true);
    let mut s = ChunkSource::with_config(SEED, WorldGeneratorType::Default, false, setup.config.clone());
    s.gen_stamp = Some(setup.stamp.clone());
    w.source = Some(Box::new(s));
    w.storage = Some(RegionStorage::new(dir));
    w.seed_unpinned(SEED);
    w
}

fn blocks_hash(c: &Chunk) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for y in 0..256 {
        for x in 0..16 {
            for z in 0..16 {
                h = (h ^ c.get_block(x, y, z) as u64).wrapping_mul(0x100000001b3);
            }
        }
    }
    h
}

fn loaded(w: &World) -> BTreeSet<(i32, i32)> {
    (-12..12).flat_map(|x| (-12..12).map(move |z| (x, z))).filter(|&(x, z)| w.chunk(x, z).is_some()).collect()
}

/// A saved world of vanilla-config chunks around the origin, then a new config published and applied.
struct Fixture {
    _dir: tempfile::TempDir,
    world_dir: std::path::PathBuf,
    setup: WorldGenSetup,
    world: World,
    old_chunks: BTreeSet<(i32, i32)>,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let world_dir = dir.path().join("w");
    let mut setup = WorldGenSetup::create(&world_dir, "vanilla", WorldGeneratorType::Default).unwrap();
    assert!(setup.blend.is_none(), "a new world has no frontier");
    let mut world = world_with(&setup, &world_dir);
    for cx in 0..3 {
        for cz in 0..3 {
            world.load_chunk(cx, cz);
        }
    }
    let old_chunks = loaded(&world);
    assert!(old_chunks.len() >= 9);
    // what Host::publish_worldgen does: the loaded chunks to disk, then the switch
    world.save_all_chunks().unwrap();
    setup.publish(&preset("wild-caves").unwrap()).unwrap();
    setup.apply(&mut world);
    Fixture { _dir: dir, world_dir, setup, world, old_chunks }
}

#[test]
fn activation_records_exactly_the_chunks_that_existed() {
    big(|| {
        let f = fixture();
        let blend = f.setup.blend.as_ref().expect("a frontier for the new version");
        let got: BTreeSet<(i32, i32)> = blend.frontier().chunks().collect();
        assert_eq!(got, f.old_chunks);
        assert_eq!(blend.current_stamp(), Some(&f.setup.stamp));
        assert_eq!(f.world.source.as_ref().unwrap().blend.as_ref().map(|b| b.frontier().chunk_count()), Some(f.old_chunks.len()));
        // it survives a restart (the folder is opened again)
        let reopened = WorldGenSetup::open(&f.world_dir).unwrap().unwrap();
        let again: BTreeSet<(i32, i32)> = reopened.blend.as_ref().unwrap().frontier().chunks().collect();
        assert_eq!(again, f.old_chunks);
    });
}

#[test]
fn summaries_equal_the_values_of_the_real_old_chunks_and_are_cached_on_disk() {
    big(|| {
        let f = fixture();
        let blend = f.setup.blend.clone().unwrap();
        for &(cx, cz) in &f.old_chunks {
            let from_disk = blend.summary(cx, cz).expect("a frontier chunk has a summary");
            let from_memory = BlendSummary::from_chunk(f.world.chunk(cx, cz).unwrap());
            assert_eq!(*from_disk, from_memory, "chunk {cx},{cz}");
            assert_eq!(from_disk.stamp.as_ref(), Some(&mc_core::chunk::GenStamp::new(preset("vanilla").unwrap().content_hash())));
        }
        assert_eq!(blend.chunks_read(), f.old_chunks.len());
        // the values are plausible terrain: a natural overworld has ground in every column, and some water or dry land
        let s = blend.summary(1, 1).unwrap();
        assert!(s.height.iter().all(|&h| h > 0 && h < 200), "{:?}", &s.height[..8]);
        assert!(s.biome.iter().all(|&b| b < 23));
        // a second ask costs no read; a chunk that is not on the frontier has no summary
        let before = blend.chunks_read();
        let _ = blend.summary(1, 1);
        assert_eq!(blend.chunks_read(), before);
        assert!(blend.summary(30, 30).is_none());

        // flushed to worldgen/blend/, a fresh context (a restart) reads them without touching a chunk
        blend.flush().unwrap();
        assert!(f.world_dir.join("worldgen").join("blend").join("r.0.0.bin").is_file());
        let reopened = WorldGenSetup::open(&f.world_dir).unwrap().unwrap().blend.unwrap();
        for &(cx, cz) in &f.old_chunks {
            assert_eq!(reopened.summary(cx, cz).unwrap(), blend.summary(cx, cz).unwrap());
        }
        assert_eq!(reopened.chunks_read(), 0, "all from the side file");
    });
}

#[test]
fn the_field_of_a_new_chunk_next_to_the_old_ones() {
    big(|| {
        let f = fixture();
        let blend = f.setup.blend.clone().unwrap();
        // chunk (3, 1) is directly east of the old 3 x 3 block (x 0..=2): its west column x = 48 is 1 block from x = 47
        let field = blend.field(3, 1).expect("old chunks next to it");
        for iz in 0..5 {
            let p = field.points[5 * iz];
            assert_eq!(p.nearest.distance, 1.0);
            assert_eq!(p.nearest.column.0, 47);
            let s = blend.summary(p.nearest.chunk.0, p.nearest.chunk.1).unwrap();
            let i = ((p.nearest.column.1 & 15) * 16 + 15) as usize;
            assert_eq!((p.old_height, p.old_water, p.old_biome), (s.height[i], s.water[i], s.biome[i]));
        }
        assert_eq!(field.min_distance(), 1.0);
        // far away: nothing, and not one chunk is read for it
        let reads = blend.chunks_read();
        assert!(blend.field(100, 100).is_none());
        assert!(blend.field(3 + (MAX_BLEND_BLOCKS / 16) + 3, 1).is_none());
        assert_eq!(blend.chunks_read(), reads);
        // a chunk of the frontier itself is never blended
        assert!(blend.field(1, 1).is_none());
    });
}

#[test]
fn chunks_with_the_same_stamp_are_not_foreign() {
    big(|| {
        let f = fixture();
        let old = f.setup.blend.clone().unwrap();
        // the same frontier, but the chunks being made now carry the old chunks' own stamp (a re-activated version)
        let same = BlendContext::new(
            f.world_dir.clone(),
            f.world_dir.join("worldgen").join("blend"),
            old.frontier().clone(),
            Some(mc_core::chunk::GenStamp::new(preset("vanilla").unwrap().content_hash())),
        );
        assert!(same.field(3, 1).is_none(), "the same generator continues seamlessly: nothing to blend");
        assert!(old.field(3, 1).is_some());
    });
}

#[test]
fn generation_is_unchanged_with_a_blend_context_present() {
    big(|| {
        let f = fixture();
        let dir = tempfile::tempdir().unwrap();
        // the same chunk, made by a source with the context (f.world) and one without
        let mut with = f.world;
        assert!(with.source.as_ref().unwrap().blend.is_some());
        with.load_chunk(30, 1);
        let mut without = World::new(true);
        let mut s = ChunkSource::with_config(SEED, WorldGeneratorType::Default, false, f.setup.config.clone());
        s.gen_stamp = Some(f.setup.stamp.clone());
        without.source = Some(Box::new(s));
        without.storage = Some(RegionStorage::new(dir.path()));
        without.seed_unpinned(SEED);
        without.load_chunk(30, 1);
        assert_eq!(blocks_hash(with.chunk(30, 1).unwrap()), blocks_hash(without.chunk(30, 1).unwrap()));
    });
}

#[test]
fn a_world_with_nothing_on_disk_has_no_context_and_an_empty_world_publishes_fine() {
    big(|| {
        let dir = tempfile::tempdir().unwrap();
        let world_dir = dir.path().join("w");
        let mut setup = WorldGenSetup::create(&world_dir, "vanilla", WorldGeneratorType::Default).unwrap();
        setup.publish(&preset("wild-caves").unwrap()).unwrap();
        assert!(setup.blend.is_none(), "no chunk existed: no frontier, zero cost");
        let mut w = World::new(true);
        setup.apply(&mut w); // no source: nothing happens
        let mut w = world_with(&setup, &world_dir);
        setup.apply(&mut w);
        assert!(w.source.as_ref().unwrap().blend.is_none());
    });
}
