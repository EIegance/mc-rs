//! The extension `content-packs` (ST-3) through the server's own entry points: a world without a `content/` folder (or with the setting off) is
//! untouched, a world with packs offers them to joining clients and takes over the world gen part once, a live publish applies at once.

use mc_content::{ContentPack, Meta};
use mc_server::host::{Host, HostConfig};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Temp {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("mc-content-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn config(dir: &Path, content_packs: bool) -> HostConfig {
    HostConfig { seed: 4242, generate_structures: false, worldgen: None, worldgen_bounds: None, content_packs, ..HostConfig::integrated(dir.join("world"), "content", 0, 0, dir.to_path_buf()) }
}

fn open(dir: &Path, content_packs: bool) -> Host {
    Host::open(config(dir, content_packs), |_, _| {}).unwrap_or_else(|e| panic!("the world should open: {e}"))
}

fn pack(name: &str, preset: Option<&str>) -> Vec<u8> {
    let cfg = preset.map(|p| mc_worldgen_config::preset(p).unwrap());
    let meta = Meta { name: name.into(), ..Meta::default() };
    let extra = BTreeMap::from([("entities/x.json".to_string(), b"{}".to_vec())]);
    ContentPack::build(&meta, "test", cfg.as_ref(), extra).unwrap().to_bytes().unwrap()
}

#[test]
fn a_world_without_a_content_folder_or_with_the_setting_off_is_untouched() {
    let tmp = Temp::new("off");
    let world = tmp.0.join("world");
    {
        let mut host = open(&tmp.0, true);
        assert!(host.content.is_none() && host.server.net().content_offer.is_none());
        assert!(host.worldgen.is_none(), "no pack, no worldgen folder");
        host.save(true);
    }
    assert!(!world.join("content").exists() && !world.join("worldgen").exists(), "nothing was written");
    // a content folder, setting off: not read, lock not written
    mc_content::world::add_pack(&world, &pack("Dig", Some("rare-diamonds"))).unwrap();
    let before = std::fs::read_to_string(world.join("content").join("lock.json")).unwrap();
    let mut host = open(&tmp.0, false);
    assert!(host.content.is_none() && host.server.net().content_offer.is_none() && host.worldgen.is_none());
    assert_eq!(std::fs::read_to_string(world.join("content").join("lock.json")).unwrap(), before);
    assert!(!world.join("worldgen").exists());
}

#[test]
fn a_world_with_packs_offers_them_and_takes_over_the_world_gen_once() {
    let tmp = Temp::new("on");
    let world = tmp.0.join("world");
    mc_content::world::add_pack(&world, &pack("Dig", Some("rare-diamonds"))).unwrap();
    mc_content::world::add_pack(&world, &pack("Second", None)).unwrap();
    let rare = mc_worldgen_config::preset("rare-diamonds").unwrap().content_hash();
    {
        let mut host = open(&tmp.0, true);
        let offer = host.server.net().content_offer.clone().expect("an offer");
        assert_eq!(offer.items.len(), 2);
        assert_eq!(host.worldgen.as_ref().map(|w| w.stamp.config.clone()), Some(rare.clone()), "the pack's world gen is the world's config");
        let lock = mc_content::world::open(&world).unwrap().unwrap().lock;
        assert!(lock.applied_worldgen.is_some());
        host.save(true);
    }
    let versions = |w: &Path| mc_worldgen_config::WorldGenStore::open(w).unwrap().unwrap().versions().len();
    assert_eq!(versions(&world), 2, "the vanilla first version and the pack's");
    // a restart does not add it again
    let host = open(&tmp.0, true);
    assert_eq!(versions(&world), 2);
    assert_eq!(host.worldgen.as_ref().map(|w| w.stamp.config.clone()), Some(rare));
}

#[test]
fn a_live_publish_stores_the_pack_applies_the_world_gen_and_offers_it() {
    let tmp = Temp::new("live");
    let world = tmp.0.join("world");
    mc_content::world::add_pack(&world, &pack("First", None)).unwrap();
    let mut host = open(&tmp.0, true);
    assert_eq!(host.server.net().content_offer.as_ref().map(|o| o.items.len()), Some(1));
    assert!(host.worldgen.is_none());
    // no worldgen folder: the pack is stored and offered, the world gen part waits with a note
    let r = host.publish_content(&pack("Dig", Some("rare-diamonds"))).unwrap();
    assert_eq!(r.report.file, "20-dig.mcsp");
    assert!(r.worldgen_applied.is_none() && r.notes.iter().any(|n| n.contains("no worldgen folder")), "{r:?}");
    assert_eq!(host.server.net().content_offer.as_ref().map(|o| o.items.len()), Some(2));
    // remove it again
    let notes = host.remove_content("20-dig.mcsp").unwrap();
    assert!(notes.iter().any(|n| n.contains("safe")));
    assert_eq!(host.server.net().content_offer.as_ref().map(|o| o.items.len()), Some(1));
    assert!(host.remove_content("../x").is_err());
}
