//! SAVE-AUDIT 1115 (4): a version file holds a key that was added after the floor build only when the config really sets it, so a rollback
//! still opens the world (the types refuse unknown keys). Files written before this change (every key listed) still read.

use mc_worldgen_config::*;

const ADDED: [&str; 3] = ["max_height", "height_scale", "snow_line"];

#[test]
fn a_version_file_leaves_out_added_keys_that_hold_their_default_and_reads_back_the_same() {
    let cfg = WorldgenConfig::vanilla();
    let text = cfg.version_file_json();
    for k in ADDED {
        assert!(!text.contains(k), "{k} is left out of a version file that does not use it");
    }
    assert!(!text.contains("\"deep\""), "the default deep section is left out");
    assert_eq!(WorldgenConfig::from_json_str(&text).unwrap(), cfg);
    // the whole document (what older builds wrote) still reads, to the same config
    assert!(cfg.pretty_json().contains("max_height"));
    assert_eq!(WorldgenConfig::from_json_str(&cfg.pretty_json()).unwrap(), cfg);
}

#[test]
fn a_key_with_a_non_default_value_is_written() {
    let tall = preset("tall-mountains").unwrap();
    assert!(tall.gen.terrain.max_height != 128, "the preset uses the key");
    let text = tall.version_file_json();
    assert!(text.contains("max_height"));
    assert_eq!(WorldgenConfig::from_json_str(&text).unwrap(), tall);
    assert_eq!(WorldgenConfig::from_json_str(&text).unwrap().content_hash(), tall.content_hash());
}

#[test]
fn every_preset_round_trips_through_its_version_file_and_the_store_writes_that_form() {
    for id in preset_ids() {
        let cfg = preset(id).unwrap();
        assert_eq!(WorldgenConfig::from_json_str(&cfg.version_file_json()).unwrap(), cfg, "{id}");
    }
    let dir = tempfile::tempdir().unwrap();
    let cfg = WorldgenConfig::vanilla();
    let store = WorldGenStore::create(dir.path(), &cfg).unwrap();
    let file = dir.path().join("worldgen").join("versions").join(format!("0000-{}.json", cfg.content_hash()));
    let text = std::fs::read_to_string(file).unwrap();
    assert!(!text.contains("snow_line"), "the stored file has no key the config does not set");
    assert_eq!(store.active_config().unwrap(), cfg);
}
