//! The `worldgen/` folder under a crash, a full disk, and a build older or newer than the one that wrote it.

use mc_worldgen_config::*;

fn rare() -> WorldgenConfig {
    preset("rare-diamonds").unwrap()
}

fn tmp_files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            out.extend(tmp_files(&p));
        } else if p.extension().is_some_and(|x| x == "tmp") {
            out.push(p);
        }
    }
    out
}

#[test]
fn every_file_of_the_folder_is_written_through_a_temp_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = WorldGenStore::create(dir.path(), &rare()).unwrap();
    store.publish(&preset("wild-caves").unwrap()).unwrap();
    assert!(tmp_files(dir.path()).is_empty(), "{:?}", tmp_files(dir.path()));
    // a leftover temp file of a crashed write is not a version and does not stop the world from opening
    let versions = dir.path().join("worldgen").join("versions");
    std::fs::write(versions.join("0002-0123456789abcdef.tmp"), "{ \"for").unwrap();
    let again = WorldGenStore::open(dir.path()).unwrap().unwrap();
    assert_eq!(again.versions().len(), 2);
}

#[test]
fn a_damaged_version_file_is_written_again_instead_of_handed_out() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = WorldGenStore::create(dir.path(), &rare()).unwrap();
    let caves = preset("wild-caves").unwrap();
    let n = store.add_version(&caves).unwrap();
    let file = dir.path().join("worldgen").join("versions").join(format!("{n:04}-{}.json", caves.content_hash()));
    let text = std::fs::read_to_string(&file).unwrap();
    // a write that died half way (the version is not the active one, so the world still opens)
    std::fs::write(&file, &text[..text.len() / 2]).unwrap();
    let mut store = WorldGenStore::open(dir.path()).unwrap().unwrap();
    assert!(store.config_for_hash(&caves.content_hash()).unwrap().is_err());
    // publishing the same config again repairs the file and then activates it; the world opens
    assert_eq!(store.publish(&caves).unwrap(), n);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
    let reopened = WorldGenStore::open(dir.path()).unwrap().unwrap();
    assert_eq!(reopened.active_config().unwrap(), caves);
    assert_eq!(reopened.versions().len(), 2);
}

#[test]
fn a_stored_version_the_validator_would_refuse_today_still_opens_and_a_newer_format_is_named() {
    let dir = tempfile::tempdir().unwrap();
    WorldGenStore::create(dir.path(), &WorldgenConfig::vanilla()).unwrap();
    let root = dir.path().join("worldgen");
    // a version an older build accepted and this one would not (stands for a limit a newer build narrowed)
    let mut old = WorldgenConfig::vanilla();
    old.gen.terrain.octaves[0] = 0;
    assert!(!old.validate().is_empty());
    let stem = format!("0001-{}", old.content_hash());
    let file = root.join("versions").join(format!("{stem}.json"));
    std::fs::write(&file, old.pretty_json()).unwrap();
    std::fs::write(root.join("active.txt"), format!("{stem}\n")).unwrap();
    let store = WorldGenStore::open(dir.path()).unwrap().expect("the world opens");
    assert_eq!(store.active_config().unwrap(), old);
    assert_eq!(store.config_loader().config_for_hash(&old.content_hash()), Some(old.clone()));
    // a version written by a newer format is refused with a message that says so
    let mut value: serde_json::Value = serde_json::from_str(&old.pretty_json()).unwrap();
    value["format"] = serde_json::Value::from(FORMAT_VERSION + 1000);
    std::fs::write(&file, serde_json::to_string_pretty(&value).unwrap()).unwrap();
    let err = WorldGenStore::open(dir.path()).unwrap_err();
    assert!(err.0.contains("newer version of the game"), "{err}");
}
