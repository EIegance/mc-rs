//! A stored version is identified by the hash in its NAME (the chunk stamps carry the same one): a key a newer build adds to the config never makes
//! an older world refuse to open (user report 2026-11-13, build 0.7.11: "the file's content hashes to 272c1bcb39b0a419, not the 206971192855eddd
//! in its name"; the cause was `deep.ruins`, added to the hash input of every config with a non-default `deep` section).
//! `tests/data/old_world_nov5/` is the `worldgen/` folder of such a world (versions 0-5, written by builds of Oct 29 - Nov 5).

use mc_worldgen_config::*;
use std::path::Path;

fn fixture_world() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    copy_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/old_world_nov5"), &dir.path().join("worldgen"));
    dir
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let t = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &t);
        } else {
            std::fs::copy(e.path(), t).unwrap();
        }
    }
}

/// A config whose `deep` section is not the default (the case that failed).
fn deep_changed() -> WorldgenConfig {
    let mut c = WorldgenConfig::vanilla();
    c.name = "deep changed".into();
    c.gen.deep.ceiling_depth += 1;
    c
}

#[test]
fn the_users_old_world_opens_and_every_version_loads() {
    let dir = fixture_world();
    let store = WorldGenStore::open(dir.path()).expect("opens").expect("has a worldgen folder");
    assert_eq!(store.active_number(), 5);
    assert_eq!(store.active_stamp().config, "206971192855eddd", "chunks stay stamped with the name's hash");
    store.active_config().expect("the active version (0005) loads");
    let loader = store.config_loader();
    for v in store.versions() {
        let cfg = store.config_for_hash(&v.hash).expect("listed").unwrap_or_else(|e| panic!("version {}: {e}", v.number));
        assert!(cfg.matches_stored_hash(&v.hash), "version {} hashes to its name", v.number);
        assert!(loader.config_for_hash(&v.hash).is_some(), "the detached reader (chunk blending) loads version {} too", v.number);
    }
}

#[test]
fn the_non_default_deep_versions_hash_to_their_names_again() {
    let dir = fixture_world();
    let store = WorldGenStore::open(dir.path()).unwrap().unwrap();
    for v in store.versions().iter().filter(|v| v.number >= 3) {
        let cfg = store.config_for_hash(&v.hash).unwrap().unwrap();
        assert_eq!(cfg.content_hash(), v.hash, "version {}", v.number);
    }
}

#[test]
fn a_version_written_by_this_build_round_trips() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = WorldGenStore::create(dir.path(), &WorldgenConfig::vanilla()).unwrap();
    let mut ruins = deep_changed();
    ruins.gen.deep.ruins = true;
    for cfg in [deep_changed(), ruins] {
        let n = store.publish(&cfg).unwrap();
        let name = store.versions().iter().find(|v| v.number == n).unwrap().hash.clone();
        assert_eq!(name, cfg.content_hash());
    }
    let hash = store.active_version().hash.clone();
    drop(store);
    let again = WorldGenStore::open(dir.path()).unwrap().unwrap();
    assert_eq!(again.active_config().unwrap().content_hash(), hash);
    assert!(again.active_config().unwrap().gen.deep.ruins);
}

/// A config with ruins off hashes as it did before the key existed: the file written before it, and the one written now, are the same version.
#[test]
fn a_version_written_before_the_ruins_key_is_the_same_version() {
    let cfg = deep_changed();
    let mut old: serde_json::Value = serde_json::from_str(&cfg.pretty_json()).unwrap();
    old["deep"].as_object_mut().unwrap().remove("ruins").expect("the current file has the key");
    let dir = tempfile::tempdir().unwrap();
    let mut store = WorldGenStore::create(dir.path(), &WorldgenConfig::vanilla()).unwrap();
    let n = store.add_version(&cfg).unwrap();
    let file = dir.path().join("worldgen/versions").join(format!("{n:04}-{}.json", cfg.content_hash()));
    std::fs::write(&file, serde_json::to_string_pretty(&old).unwrap()).unwrap();
    assert_eq!(store.add_version(&cfg).unwrap(), n, "no duplicate version for the same config");
    drop(store);
    let again = WorldGenStore::open(dir.path()).unwrap().unwrap();
    assert!(again.config_for_hash(&cfg.content_hash()).unwrap().unwrap().matches_stored_hash(&cfg.content_hash()));
}

/// Builds Nov 12-13 named such configs by the hash that still held `deep.ruins: false`; worlds made with them keep opening, silently.
#[test]
fn a_version_named_by_the_short_lived_ruins_form_still_matches() {
    let cfg = deep_changed();
    let Ok(mut input) = serde_json::from_str::<serde_json::Value>(&cfg.hash_input()) else { panic!("hash input is JSON") };
    input["deep"].as_object_mut().unwrap().insert("ruins".into(), false.into());
    let legacy = canonical::sha256_hex(canonical::canonical(&input).as_bytes())[..16].to_string();
    assert_ne!(legacy, cfg.content_hash());
    assert!(cfg.matches_stored_hash(&legacy));
    assert!(cfg.matches_stored_hash(&cfg.content_hash()));
    assert!(!cfg.matches_stored_hash("0123456789abcdef"));
}

/// A file that hashes to neither form (a hand edit) is used as it is with a note in the log; the server does not stop. It is never "repaired"
/// away by reading it: only adding the identical config again rewrites it.
#[test]
fn a_hand_edited_version_opens_with_a_warning() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = deep_changed();
    let mut store = WorldGenStore::create(dir.path(), &cfg).unwrap();
    let name = store.active_version().hash.clone();
    let file = dir.path().join("worldgen/versions").join(format!("0000-{name}.json"));
    let mut edited = cfg.clone();
    edited.gen.carvers.caves.rarity += 1.0;
    std::fs::write(&file, edited.pretty_json()).unwrap();
    let again = WorldGenStore::open(dir.path()).unwrap().expect("opens");
    assert_eq!(again.active_stamp().config, name);
    let loaded = again.active_config().unwrap();
    assert_eq!(loaded.gen.carvers.caves.rarity, edited.gen.carvers.caves.rarity, "the file is used as it is");
    assert!(!loaded.matches_stored_hash(&name));
    // publishing the config the name stands for writes the file again (the version is immutable: the config in hand is what the file should hold)
    store.add_version(&cfg).unwrap();
    assert!(WorldGenStore::open(dir.path()).unwrap().unwrap().active_config().unwrap().matches_stored_hash(&name));
}

/// What a content pack's world gen part does to an old world: its config becomes a new active version next to the old ones.
#[test]
fn a_content_pack_config_published_onto_the_old_world_loads_after_a_restart() {
    let dir = fixture_world();
    let mut store = WorldGenStore::open(dir.path()).unwrap().unwrap();
    let mut pack = WorldgenConfig::vanilla();
    pack.name = "gib".into();
    pack.gen.layers.zoom_count += 1;
    let n = store.publish(&pack).unwrap();
    assert_eq!(n, 6);
    drop(store);
    let again = WorldGenStore::open(dir.path()).unwrap().unwrap();
    assert_eq!(again.active_number(), 6);
    assert_eq!(again.active_config().unwrap().content_hash(), pack.content_hash());
    for v in again.versions() {
        again.config_for_hash(&v.hash).unwrap().unwrap();
    }
}

/// AUDIT-1115 #3: a version named in the short-lived `deep.ruins: false` hash form is the same config as today's: publishing it again keeps its
/// number (a duplicate would make a new frontier and every chunk since the last switch "foreign" to an identical generator).
#[test]
fn a_window_form_version_published_again_keeps_its_number() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = deep_changed();
    let name = WorldGenStore::create(dir.path(), &cfg).unwrap().active_version().hash.clone();
    let Ok(mut input) = serde_json::from_str::<serde_json::Value>(&cfg.hash_input()) else { panic!("hash input is JSON") };
    input["deep"].as_object_mut().unwrap().insert("ruins".into(), false.into());
    let legacy = canonical::sha256_hex(canonical::canonical(&input).as_bytes())[..16].to_string();
    let versions = dir.path().join("worldgen/versions");
    std::fs::rename(versions.join(format!("0000-{name}.json")), versions.join(format!("0000-{legacy}.json"))).unwrap();
    std::fs::write(dir.path().join("worldgen/active.txt"), format!("0000-{legacy}\n")).unwrap();
    let mut store = WorldGenStore::open(dir.path()).unwrap().expect("opens");
    assert_eq!(store.active_version().hash, legacy);
    assert_eq!(store.add_version(&cfg).unwrap(), 0, "the same config: the same version");
    assert_eq!(store.publish(&cfg).unwrap(), 0);
    assert_eq!(store.versions().len(), 1, "no duplicate version");
    assert_eq!(store.active_stamp().config, legacy);
}

/// STRUCTURES-1 (ruins are worldgen options, 2026-11-15): `structures.surface_ruins` at its default (off) changes no fingerprint and is written
/// to no version file (a build from before the key opens the world: the types refuse unknown keys); a config that enables it has its own
/// version, and the flags round-trip through the store.
#[test]
fn the_surface_ruins_flag_is_invisible_while_off_and_round_trips_when_on() {
    let plain = WorldgenConfig::vanilla();
    assert!(!plain.gen.structures.surface_ruins && !plain.gen.deep.ruins, "default off: a plain world has no ruins");
    assert!(!plain.hash_input().contains("surface_ruins"), "the default is left out of the fingerprint");
    assert!(!plain.version_file_json().contains("surface_ruins"), "and out of the version file");
    assert!(!deep_changed().version_file_json().contains("ruins"), "a changed deep section does not write the off flag either");
    let mut on = plain.clone();
    on.name = "with ruins".into();
    on.gen.structures.surface_ruins = true;
    on.gen.deep.ruins = true;
    assert_ne!(on.content_hash(), plain.content_hash());
    assert!(on.version_file_json().contains("\"surface_ruins\": true"));
    let dir = tempfile::tempdir().unwrap();
    let mut store = WorldGenStore::create(dir.path(), &plain).unwrap();
    let plain_hash = store.active_version().hash.clone();
    assert_eq!(plain_hash, plain.content_hash());
    store.publish(&on).unwrap();
    let hash = store.active_version().hash.clone();
    drop(store);
    let again = WorldGenStore::open(dir.path()).unwrap().unwrap();
    let cfg = again.active_config().unwrap();
    assert!(cfg.gen.structures.surface_ruins && cfg.gen.deep.ruins);
    assert_eq!(cfg.content_hash(), hash);
    assert!(cfg.matches_stored_hash(&hash));
    // an old version file without the key loads with the ruins off
    let old = plain.version_file_json();
    assert!(!WorldgenConfig::from_json_str(&old).unwrap().gen.structures.surface_ruins);
}

/// COMPAT audit 1116 (7): a version file without `deep` or `carvers.builder` keys is completed from today's `Default`, and the hash strips do not cover
/// that completion. Changing one of these defaults would change the Deep (or the caves) of every old world while its hash stays the same: such a change
/// must come with a new engine version and a deliberate edit of the pinned text here.
#[test]
fn the_default_deep_and_cave_builder_are_pinned() {
    let g = GenConfig::default();
    // (the deep section holds its own carvers, so the first text covers them too)
    assert_eq!(serde_json::to_string(&g.deep).unwrap(), "{\"enabled\":true,\"ceiling_depth\":2,\"ceiling_scale\":4.0,\"floor_thickness\":5,\"carvers\":{\"range\":6,\"caves\":{\"enabled\":true,\"count_max\":40,\"rarity\":4,\"y_span\":110,\"y_off\":8,\"room_chance\":4,\"extra_tunnels\":4,\"size\":1.0},\"ravines\":{\"enabled\":true,\"rarity\":30,\"y_span\":40,\"y_off\":8,\"y_min\":12,\"height_ratio\":3.0,\"size\":1.0},\"lava_level\":20,\"max_y\":118,\"liquid\":\"lava\",\"extra\":[]},\"ores\":[{\"block\":13,\"size\":32,\"count\":8,\"min_y\":-128,\"max_y\":-4,\"dist\":\"linear\"},{\"block\":16,\"size\":16,\"count\":14,\"min_y\":-100,\"max_y\":-8,\"dist\":\"linear\"},{\"block\":15,\"size\":9,\"count\":16,\"min_y\":-128,\"max_y\":-16,\"dist\":\"linear\"},{\"block\":14,\"size\":9,\"count\":6,\"min_y\":-128,\"max_y\":-32,\"dist\":\"linear\"},{\"block\":73,\"size\":8,\"count\":10,\"min_y\":-120,\"max_y\":-40,\"dist\":\"linear\"},{\"block\":56,\"size\":8,\"count\":4,\"min_y\":-124,\"max_y\":-60,\"dist\":\"linear\"},{\"block\":21,\"size\":7,\"count\":2,\"min_y\":-90,\"max_y\":30,\"dist\":\"triangular\"}],\"lava_lake_chance\":6,\"lava_lake_max_y\":-104,\"lava_lake_radius\":6,\"stone_mix\":[],\"ruins\":false}");
    assert_eq!(serde_json::to_string(&g.carvers).unwrap(), "{\"range\":8,\"caves\":{\"enabled\":true,\"count_max\":40,\"rarity\":15,\"y_span\":120,\"y_off\":8,\"room_chance\":4,\"extra_tunnels\":4,\"size\":1.0},\"ravines\":{\"enabled\":true,\"rarity\":50,\"y_span\":40,\"y_off\":8,\"y_min\":20,\"height_ratio\":3.0,\"size\":1.0},\"lava_level\":10,\"max_y\":120,\"liquid\":\"lava\",\"extra\":[]}");
}
