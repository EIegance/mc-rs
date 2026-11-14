//! The per-world `worldgen/` folder and the biome registry.

use mc_worldgen_config::*;

fn rare() -> WorldgenConfig {
    preset("rare-diamonds").unwrap()
}

#[test]
fn a_world_without_the_folder_opens_as_none() {
    let dir = tempfile::tempdir().unwrap();
    assert!(!WorldGenStore::exists(dir.path()));
    assert!(WorldGenStore::open(dir.path()).unwrap().is_none());
}

#[test]
fn create_writes_version_zero_active_and_reopens_identically() {
    let dir = tempfile::tempdir().unwrap();
    let store = WorldGenStore::create(dir.path(), &rare()).unwrap();
    assert_eq!(store.active_number(), 0);
    assert_eq!(store.active_stamp(), GenStamp { config: rare().content_hash(), engine: ENGINE_VERSION });
    let root = dir.path().join("worldgen");
    for f in ["engine.txt", "active.txt", "biome_ids.json", "history.log"] {
        assert!(root.join(f).is_file(), "{f}");
    }
    assert!(root.join("versions").join(format!("0000-{}.json", rare().content_hash())).is_file());
    let again = WorldGenStore::open(dir.path()).unwrap().unwrap();
    assert_eq!(again.active_config().unwrap(), rare());
    assert_eq!(again.versions(), store.versions());
    // a second create does not overwrite
    assert!(WorldGenStore::create(dir.path(), &WorldgenConfig::vanilla()).is_err());
    assert_eq!(WorldGenStore::open(dir.path()).unwrap().unwrap().active_config().unwrap(), rare());
}

#[test]
fn publishing_adds_a_version_keeps_the_old_one_and_is_idempotent() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = WorldGenStore::create(dir.path(), &rare()).unwrap();
    let old = store.active_stamp();
    let caves = preset("wild-caves").unwrap();
    assert_eq!(store.publish(&caves).unwrap(), 1);
    assert_eq!(store.active_number(), 1);
    assert_ne!(store.active_stamp(), old);
    // the same config again: the same number, no new file
    assert_eq!(store.publish(&caves).unwrap(), 1);
    assert_eq!(store.versions().len(), 2);
    // the old version is still there by its hash
    assert_eq!(store.config_for_hash(&old.config).unwrap().unwrap(), rare());
    assert!(store.config_for_hash("0000000000000000").is_none());
    // undo = activate the previous one
    store.activate(0).unwrap();
    let reopened = WorldGenStore::open(dir.path()).unwrap().unwrap();
    assert_eq!((reopened.active_number(), reopened.active_stamp()), (0, old));
    assert_eq!(reopened.versions().len(), 2);
    assert!(store.activate(7).is_err());
}

#[test]
fn a_renamed_config_with_the_same_numbers_is_the_same_version() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = WorldGenStore::create(dir.path(), &WorldgenConfig::vanilla()).unwrap();
    let mut other = WorldgenConfig::vanilla();
    other.name = "my copy".into();
    assert_eq!(store.add_version(&other).unwrap(), 0);
}

#[test]
fn invalid_configs_are_refused_and_nothing_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = WorldGenStore::create(dir.path(), &WorldgenConfig::vanilla()).unwrap();
    let mut bad = WorldgenConfig::vanilla();
    bad.gen.terrain.octaves[0] = 0;
    assert!(!bad.validate().is_empty(), "the test's bad config is bad");
    assert!(store.publish(&bad).is_err());
    assert_eq!(store.versions().len(), 1);
    let dir2 = tempfile::tempdir().unwrap();
    assert!(WorldGenStore::create(dir2.path(), &bad).is_err());
    assert!(!WorldGenStore::exists(dir2.path()), "a refused create leaves no folder");
}

#[test]
fn a_damaged_folder_is_an_error_not_vanilla() {
    let dir = tempfile::tempdir().unwrap();
    WorldGenStore::create(dir.path(), &rare()).unwrap();
    let root = dir.path().join("worldgen");
    // a hand-edited version file no longer hashes to its name
    let file = root.join("versions").join(format!("0000-{}.json", rare().content_hash()));
    let text = std::fs::read_to_string(&file).unwrap();
    let mut edited = rare();
    edited.gen.carvers.caves.rarity += 1.0;
    std::fs::write(&file, edited.pretty_json()).unwrap();
    // (it is used as it is, with a note in the log: it must not stop the server; see tests/version_hash.rs)
    assert!(WorldGenStore::open(dir.path()).unwrap().is_some());
    std::fs::write(&file, text).unwrap();
    assert!(WorldGenStore::open(dir.path()).unwrap().is_some());
    // engine newer than this game
    std::fs::write(root.join("engine.txt"), "99\n").unwrap();
    assert!(WorldGenStore::open(dir.path()).unwrap_err().0.contains("newer"));
    std::fs::write(root.join("engine.txt"), "1\n").unwrap();
    // the active pointer names a missing version
    std::fs::write(root.join("active.txt"), "0005-0123456789abcdef\n").unwrap();
    assert!(WorldGenStore::open(dir.path()).is_err());
    std::fs::remove_file(root.join("active.txt")).unwrap();
    assert!(WorldGenStore::open(dir.path()).is_err());
}

#[test]
fn the_registry_round_trips_and_keeps_vanilla_ids_fixed() {
    let v = BiomeRegistry::vanilla();
    assert_eq!(v.len(), 23);
    assert_eq!((v.id("ocean"), v.id("jungle_hills"), v.name(12)), (Some(0), Some(22), Some("ice_plains")));
    assert_eq!(BiomeRegistry::from_json(&v.to_json()).unwrap(), v);
    let mut r = v.clone();
    assert_eq!(r.register("crystal_forest").unwrap(), 40);
    assert_eq!(r.register("crystal_forest").unwrap(), 40, "registering again gives the same id");
    assert_eq!(r.register("mesa").unwrap(), 41);
    assert_eq!(r.custom_ids().into_iter().collect::<Vec<_>>(), vec![40, 41]);
    let back = BiomeRegistry::from_json(&r.to_json()).unwrap();
    assert_eq!(back, r);
    assert!(r.register("Bad Name").is_err());
    assert!(r.register("").is_err());
}

#[test]
fn the_registry_refuses_a_file_that_moves_a_vanilla_id() {
    let good = BiomeRegistry::vanilla().to_json();
    assert!(BiomeRegistry::from_json(&good.replace("\"ocean\": 0", "\"ocean\": 30")).is_err());
    assert!(BiomeRegistry::from_json(&good.replace("\"ocean\": 0,", "")).is_err(), "a vanilla biome missing");
    assert!(BiomeRegistry::from_json(&good.replace("\"format\": 1", "\"format\": 2")).is_err());
    assert!(BiomeRegistry::from_json("not json").is_err());
    let dup = good.replace("\"plains\": 1", "\"plains\": 0");
    assert!(BiomeRegistry::from_json(&dup).is_err());
    let low = good.replace("\"ocean\": 0,", "\"ocean\": 0,\n    \"mesa\": 30,");
    assert!(BiomeRegistry::from_json(&low).is_err(), "custom ids start at 40");
    let ok = good.replace("\"ocean\": 0,", "\"ocean\": 0,\n    \"mesa\": 77,");
    assert_eq!(BiomeRegistry::from_json(&ok).unwrap().id("mesa"), Some(77));
}

#[test]
fn custom_biomes_in_the_registry_persist_with_the_store() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = WorldGenStore::create(dir.path(), &WorldgenConfig::vanilla()).unwrap();
    assert_eq!(store.register_biome("mesa").unwrap(), 40);
    let reopened = WorldGenStore::open(dir.path()).unwrap().unwrap();
    assert_eq!(reopened.registry().id("mesa"), Some(40));
    assert_eq!(reopened.registry().custom_ids().len(), 1);
}
