//! The extension `worldgen` (WG-A4): chunk stamps, the per-world folder, switching the active config.

use std::sync::Arc;

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::chunk::{Chunk, GenStamp};
use mc_core::nbt::Nbt;
use mc_core::world::{ChunkSource, World};
use mc_core::worldgen_ext::{initial_config, WorldGenSetup};
use mc_worldgen_config::{preset, WorldGenStore};

/// Runs a test body on a big stack (population recurses deeply); `World` is not `Send`, so everything stays inside.
fn big(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap();
}

const SEED: i64 = 12345;

fn plain_world() -> World {
    let mut w = World::new(true);
    w.source = Some(Box::new(ChunkSource::new(SEED, WorldGeneratorType::Default, false)));
    w.seed_unpinned(SEED);
    w
}

fn world_with(setup: &WorldGenSetup) -> World {
    let mut w = World::new(true);
    let mut s = ChunkSource::with_config(SEED, WorldGeneratorType::Default, false, setup.config.clone());
    s.gen_stamp = Some(setup.stamp.clone());
    w.source = Some(Box::new(s));
    w.seed_unpinned(SEED);
    w
}

fn load(w: &mut World, radius: i32) {
    for cx in -radius..=radius {
        for cz in -radius..=radius {
            w.load_chunk(cx, cz);
        }
    }
}

/// FNV over every block id and data of the chunk's column space.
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

fn level_nbt(c: &Chunk) -> mc_core::nbt::NbtCompound {
    c.write_nbt(0, true, &[])
}

fn reload(c: &Chunk) -> Chunk {
    let mut ticks = Vec::new();
    Chunk::load_level(level_nbt(c), c.x, c.z, true, &mut ticks).unwrap().unwrap()
}

#[test]
fn an_unstamped_chunk_writes_no_stamp_and_loads_as_none() {
    big(|| {
        let mut w = plain_world();
        w.load_chunk(0, 0);
        let c = w.chunk(0, 0).unwrap();
        assert_eq!(c.gen_stamp, None);
        assert!(!level_nbt(c).contains("MCRS.Gen"), "a vanilla chunk is saved exactly as before");
        assert_eq!(reload(c).gen_stamp, None);
    });
}

#[test]
fn the_vanilla_preset_makes_the_same_blocks_as_no_extension_and_stamps_them() {
    big(|| {
        let dir = tempfile::tempdir().unwrap();
        let setup = WorldGenSetup::create(&dir.path().join("w"), "vanilla", WorldGeneratorType::Default).unwrap();
        assert_eq!(setup.stamp.config, "15e51225ee32624c", "the pinned vanilla hash");
        let (mut a, mut b) = (plain_world(), world_with(&setup));
        load(&mut a, 2);
        load(&mut b, 2);
        for cx in -2..=2 {
            for cz in -2..=2 {
                let (ca, cb) = (a.chunk(cx, cz).unwrap(), b.chunk(cx, cz).unwrap());
                assert_eq!(blocks_hash(ca), blocks_hash(cb), "chunk {cx},{cz}");
                assert_eq!(ca.biomes, cb.biomes);
                assert_eq!((ca.gen_stamp.is_none(), cb.gen_stamp.as_ref()), (true, Some(&setup.stamp)));
            }
        }
    });
}

#[test]
fn the_large_biomes_level_type_with_the_vanilla_preset_is_large_biomes() {
    let c = initial_config("vanilla", WorldGeneratorType::LargeBiomes).unwrap();
    assert_eq!(c.gen, mc_core::gen_config::GenConfig::vanilla(WorldGeneratorType::LargeBiomes));
    assert_ne!(c.content_hash(), initial_config("vanilla", WorldGeneratorType::Default).unwrap().content_hash());
    assert!(initial_config("no-such-preset", WorldGeneratorType::Default).is_err());
}

#[test]
fn a_rare_diamonds_world_stamps_its_chunks_saves_the_stamp_and_keeps_the_config_after_a_restart() {
    big(|| {
        let dir = tempfile::tempdir().unwrap();
        let world_dir = dir.path().join("w");
        let setup = WorldGenSetup::create(&world_dir, "rare-diamonds", WorldGeneratorType::Default).unwrap();
        let rare = preset("rare-diamonds").unwrap();
        assert_eq!(setup.stamp, GenStamp { config: rare.content_hash(), engine: 1 });
        let mut w = world_with(&setup);
        load(&mut w, 1);
        let c = w.chunk(0, 0).unwrap();
        assert_eq!(c.gen_stamp.as_ref(), Some(&setup.stamp));
        // the NBT carries `MCRS.Gen`, and a reload keeps it
        match level_nbt(c).get("MCRS.Gen") {
            Some(Nbt::Compound(g)) => assert_eq!((g.get_string("Config").map(|s| s.to_string()), g.get_int("Engine")), (Some(rare.content_hash()), Some(1))),
            other => panic!("MCRS.Gen: {other:?}"),
        }
        assert_eq!(reload(c).gen_stamp.as_ref(), Some(&setup.stamp));
        let before = blocks_hash(c);

        // "restart": open the folder again; a new world object generates the very same chunk with the same stamp
        let reopened = WorldGenSetup::open(&world_dir).unwrap().expect("the folder is there");
        assert_eq!((reopened.stamp.clone(), reopened.config.as_ref().clone()), (setup.stamp.clone(), setup.config.as_ref().clone()));
        let mut w2 = world_with(&reopened);
        load(&mut w2, 1);
        assert_eq!(blocks_hash(w2.chunk(0, 0).unwrap()), before);
        assert_eq!(w2.chunk(0, 0).unwrap().gen_stamp.as_ref(), Some(&setup.stamp));
    });
}

#[test]
fn a_new_active_config_stamps_new_chunks_and_old_chunks_keep_theirs() {
    big(|| {
        let dir = tempfile::tempdir().unwrap();
        let world_dir = dir.path().join("w");
        let mut setup = WorldGenSetup::create(&world_dir, "vanilla", WorldGeneratorType::Default).unwrap();
        let first = setup.stamp.clone();
        let mut w = world_with(&setup);
        w.load_chunk(0, 0);
        let old_hash = blocks_hash(w.chunk(0, 0).unwrap());

        // publish a config with wild caves + no structures and apply it to the running world
        setup.publish(&preset("wild-caves").unwrap()).unwrap();
        assert_ne!(setup.stamp, first);
        setup.apply(&mut w);
        w.load_chunk(20, 20);
        w.load_chunk(0, 0);
        assert_eq!(w.chunk(0, 0).unwrap().gen_stamp.as_ref(), Some(&first), "an existing chunk is not regenerated nor restamped");
        assert_eq!(blocks_hash(w.chunk(0, 0).unwrap()), old_hash);
        assert_eq!(w.chunk(20, 20).unwrap().gen_stamp.as_ref(), Some(&setup.stamp));
        // the new chunk really is made by the new config: a fresh vanilla world differs there
        let mut v = plain_world();
        v.load_chunk(20, 20);
        let mut caves_only = world_with(&setup);
        caves_only.load_chunk(20, 20);
        assert_eq!(blocks_hash(w.chunk(20, 20).unwrap()), blocks_hash(caves_only.chunk(20, 20).unwrap()), "switching mid-run = starting with the config");
        assert_ne!(blocks_hash(w.chunk(20, 20).unwrap()), blocks_hash(v.chunk(20, 20).unwrap()), "wild caves differ from vanilla");

        // the folder remembers both versions and the active one across a restart
        let reopened = WorldGenStore::open(&world_dir).unwrap().unwrap();
        assert_eq!(reopened.versions().len(), 2);
        assert_eq!(reopened.active_stamp(), setup.stamp);
        // undo: activating version 0 makes the next new chunks vanilla again
        let mut reopened = reopened;
        reopened.activate(0).unwrap();
        assert_eq!(WorldGenSetup::open(&world_dir).unwrap().unwrap().stamp, first);
    });
}

#[test]
fn a_damaged_folder_refuses_instead_of_generating_vanilla() {
    let dir = tempfile::tempdir().unwrap();
    let world_dir = dir.path().join("w");
    WorldGenSetup::create(&world_dir, "vanilla", WorldGeneratorType::Default).unwrap();
    std::fs::write(world_dir.join("worldgen").join("active.txt"), "garbage").unwrap();
    assert!(WorldGenSetup::open(&world_dir).is_err());
    assert!(WorldGenSetup::open(&dir.path().join("none")).unwrap().is_none(), "no folder = vanilla");
}

#[test]
fn applying_to_a_world_without_a_source_or_to_the_nether_does_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let setup = WorldGenSetup::create(&dir.path().join("w"), "rare-diamonds", WorldGeneratorType::Default).unwrap();
    let mut empty = World::new(true);
    setup.apply(&mut empty);
    assert!(empty.source.is_none());
    let mut nether = World::new(false);
    nether.source = Some(Box::new(ChunkSource::new_nether(SEED)));
    setup.apply(&mut nether);
    let s = nether.source.as_ref().unwrap();
    assert!(s.gen_stamp.is_none() && s.nether.is_some());
    let _ = Arc::strong_count(&setup.config);
}

#[test]
fn a_pack_file_is_a_new_world_preset_and_applies_to_a_world_with_remapped_ids() {
    use mc_worldgen_config::pack::{plan_import, read_pack_file, write_pack_file, PackMeta};
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("tall.mcwg");
    let meta = PackMeta { name: "Tall".into(), ..PackMeta::default() };
    write_pack_file(&file, &preset("tall-mountains").unwrap(), &meta, "test", None).unwrap();

    // a new world from the pack: the preset id names the file; the pack's own ids go into the registry
    let id = format!("pack:{}", file.display());
    let cfg = initial_config(&id, WorldGeneratorType::Default).unwrap();
    assert_eq!(cfg.content_hash(), preset("tall-mountains").unwrap().content_hash());
    let created = WorldGenSetup::create(&dir.path().join("w1"), &id, WorldGeneratorType::Default).unwrap();
    assert_eq!(created.store.registry().id("deep_caverns"), Some(40));
    assert_eq!(created.store.registry().id("frozen_peaks"), Some(41));
    assert!(initial_config("pack:/no/such/file.mcwg", WorldGeneratorType::Default).unwrap_err().contains("no/such"));

    // a pack dropped into <game dir>/worldgen-packs shows up as a preset (a broken file does not)
    assert!(mc_core::worldgen_ext::pack_presets(dir.path()).is_empty());
    let folder = dir.path().join(mc_core::worldgen_ext::PACK_FOLDER);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::copy(&file, folder.join("tall.mcwg")).unwrap();
    std::fs::write(folder.join("broken.mcwg"), b"not a zip").unwrap();
    let found = mc_core::worldgen_ext::pack_presets(dir.path());
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].title, "Tall");
    let from_list = initial_config(&found[0].id, WorldGeneratorType::Default).unwrap();
    assert_eq!(from_list.content_hash(), cfg.content_hash());

    // an existing world that already uses id 40 for another biome: the pack's ids are mapped by name, then applied as a new version
    let w2 = dir.path().join("w2");
    let mut other = WorldGenSetup::create(&w2, "vanilla", WorldGeneratorType::Default).unwrap();
    assert_eq!(other.store.register_biome("something").unwrap(), 40);
    let pack = read_pack_file(&file).unwrap();
    let plan = plan_import(&pack, other.store.registry()).unwrap();
    other.publish(&plan.config).unwrap();
    let reopened = WorldGenSetup::open(&w2).unwrap().unwrap();
    let reg = reopened.store.registry();
    assert_eq!((reg.id("something"), reg.id("frozen_peaks"), reg.id("deep_caverns")), (Some(40), Some(41), Some(42)));
    assert_eq!(reopened.config.band_biome_named("deep_caverns").unwrap().id, 42);
    assert_eq!(reopened.config.band_biome_named("deep_caverns").unwrap().decorator.biome, 42);
}

#[test]
fn a_server_preset_names_a_pack_of_its_packs_folder_or_falls_back_to_vanilla() {
    use mc_content::pack::{write_file, ContentPack, Meta};
    use mc_core::worldgen_ext::{resolve_server_preset, server_new_world_preset};
    use mc_worldgen_config::pack::{write_pack_file, PackMeta};
    use std::collections::BTreeMap;
    let server = tempfile::tempdir().unwrap();
    let folder = server.path().join("packs");
    std::fs::create_dir_all(&folder).unwrap();
    let cfg = preset("tall-mountains").unwrap();
    let meta = Meta { name: "Tall".into(), author: "tester".into(), description: "a pack".into(), version: "1".into(), ..Meta::default() };
    // an .mcsp (ST-3) and an .mcwg (WG-F5) with the same world gen config, a broken file and a pack with no world gen part
    write_file(&folder.join("tall.mcsp"), &ContentPack::build(&meta, "test", Some(&cfg), BTreeMap::new()).unwrap()).unwrap();
    write_pack_file(&folder.join("tall-old.mcwg"), &cfg, &PackMeta { name: "Tall old".into(), ..PackMeta::default() }, "test", None).unwrap();
    std::fs::write(folder.join("broken.mcsp"), b"junk").unwrap();
    write_file(&folder.join("plain.mcsp"), &ContentPack::build(&meta, "test", None, BTreeMap::new()).unwrap()).unwrap();

    // a built-in preset is itself
    assert_eq!(resolve_server_preset("rare-diamonds", server.path()).unwrap(), "rare-diamonds");
    assert_eq!(server_new_world_preset("vanilla", server.path()), ("vanilla".to_string(), None));
    // a file name of packs/ (either format), or a path to one: a pack id that gives the pack's own config
    for (value, file) in [("tall.mcsp", folder.join("tall.mcsp")), ("tall-old.mcwg", folder.join("tall-old.mcwg")), ("packs/tall.mcsp", server.path().join("packs/tall.mcsp"))] {
        let id = resolve_server_preset(value, server.path()).unwrap();
        assert_eq!(id, format!("pack:{}", file.display()), "{value}");
        assert_eq!(initial_config(&id, WorldGeneratorType::Default).unwrap().content_hash(), cfg.content_hash(), "{value}");
        let (id, none) = server_new_world_preset(value, server.path());
        assert!(none.is_none() && id.starts_with("pack:"), "{value}");
    }
    // unknown names: the default and an error line that names the value
    for (value, want) in [("nope.mcsp", "nope.mcsp"), ("no-such-preset", "no-such-preset"), ("broken.mcsp", "not a good pack"), ("plain.mcsp", "no world gen part")] {
        let (id, err) = server_new_world_preset(value, server.path());
        let err = err.unwrap_or_else(|| panic!("{value} should be refused"));
        assert_eq!(id, "vanilla", "{value}");
        assert!(err.contains(want) && err.contains("default preset vanilla"), "{value}: {err}");
    }
}
