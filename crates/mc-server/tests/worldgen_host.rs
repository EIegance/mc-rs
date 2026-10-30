//! The extension `worldgen` (WG-A4) through the server's own entry points: a new world gets its `worldgen/` folder and stamps its chunks,
//! the folder survives a restart, an older world is left alone, the extension off ignores the folder, a damaged folder refuses the world.

use mc_core::gen_config::GenConfig;
use mc_core::worldgen_ext::{server_new_world_preset, WorldgenConfig};
use mc_server::host::{Host, HostConfig};
use mc_worldgen_config::{preset, GenStamp};
use std::path::{Path, PathBuf};

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Temp {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("mc-wghost-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn config(dir: &Path, worldgen: Option<&str>) -> HostConfig {
    HostConfig {
        seed: 4242,
        generate_structures: false,
        worldgen: worldgen.map(String::from),
        worldgen_bounds: None,
        content_packs: false,
        ..HostConfig::integrated(dir.join("world"), "wghost", 0, 0, dir.to_path_buf())
    }
}

fn open(dir: &Path, worldgen: Option<&str>) -> Host {
    match Host::open(config(dir, worldgen), |_, _| {}) {
        Ok(h) => h,
        Err(e) => panic!("the world should open: {e}"),
    }
}

/// The stamp of the chunk (loaded from storage or generated on the way).
fn stamp(host: &mut Host, cx: i32, cz: i32) -> Option<GenStamp> {
    host.server.world.load_chunk(cx, cz);
    host.server.world.chunk(cx, cz).expect("loaded").gen_stamp.clone()
}

fn hash_of(c: &WorldgenConfig) -> String {
    c.content_hash()
}

fn diamond_size(host: &Host) -> i32 {
    host.server.world.source.as_ref().unwrap().config.ores.iter().find(|o| o.block == 56).unwrap().size
}

#[test]
fn a_new_world_gets_the_folder_stamps_its_chunks_and_keeps_its_config_after_a_restart() {
    let tmp = Temp::new("new");
    let rare = hash_of(&preset("rare-diamonds").unwrap());
    let want = GenStamp { config: rare.clone(), engine: 1 };
    {
        let mut host = open(&tmp.0, Some("rare-diamonds"));
        assert_eq!(host.worldgen.as_ref().map(|w| w.stamp.clone()), Some(want.clone()));
        assert!(tmp.0.join("world").join("worldgen").join("active.txt").is_file());
        assert_eq!(stamp(&mut host, 0, 0), Some(want.clone()), "a spawn-area chunk");
        assert_eq!(diamond_size(&host), 4);
        host.save(true);
    }
    // restart (the preset asked for now is ignored: the world has its own)
    let mut host = open(&tmp.0, Some("vanilla"));
    assert_eq!(host.worldgen.as_ref().map(|w| w.stamp.clone()), Some(want.clone()));
    assert_eq!(diamond_size(&host), 4, "still generating with rare-diamonds");
    assert_eq!(stamp(&mut host, 0, 0), Some(want.clone()), "the saved chunk kept its stamp");
    assert_eq!(stamp(&mut host, 150, 150), Some(want.clone()), "a chunk made after the restart");

    // a new active config: new chunks take it, the old ones keep theirs
    let caves = preset("wild-caves").unwrap();
    host.publish_worldgen(&caves).expect("published");
    let caves_stamp = GenStamp { config: hash_of(&caves), engine: 1 };
    assert_eq!(stamp(&mut host, 300, 300), Some(caves_stamp.clone()));
    assert_eq!(stamp(&mut host, 150, 150), Some(want.clone()));
    assert_eq!(stamp(&mut host, 0, 0), Some(want.clone()));
    assert_eq!(diamond_size(&host), 7, "wild-caves has the vanilla ores");
    host.save(true);
    drop(host);

    // and again after a restart: the active version is the new one
    let host = open(&tmp.0, Some("vanilla"));
    assert_eq!(host.worldgen.as_ref().map(|w| w.stamp.clone()), Some(caves_stamp));
    assert_eq!(host.worldgen.as_ref().unwrap().store.versions().len(), 2);
}

#[test]
fn a_world_that_predates_the_extension_is_left_alone() {
    let tmp = Temp::new("old");
    {
        let mut host = open(&tmp.0, None);
        assert!(host.worldgen.is_none());
        assert_eq!(stamp(&mut host, 0, 0), None);
        host.save(true);
    }
    for preset in ["vanilla", "rare-diamonds"] {
        let mut host = open(&tmp.0, Some(preset));
        assert!(host.worldgen.is_none(), "{preset}: an existing world without the folder stays vanilla");
        assert!(!tmp.0.join("world").join("worldgen").exists(), "nothing is written");
        assert_eq!(stamp(&mut host, 0, 0), None);
        assert_eq!(stamp(&mut host, 120, 120), None);
        assert_eq!(*host.server.world.source.as_ref().unwrap().config, GenConfig::default());
        assert!(host.publish_worldgen(&WorldgenConfig::vanilla()).is_err(), "no folder: nothing to publish to");
        host.save(true);
    }
}

#[test]
fn the_extension_off_ignores_the_folder_but_keeps_the_stamps_of_saved_chunks() {
    let tmp = Temp::new("off");
    {
        let mut host = open(&tmp.0, Some("rare-diamonds"));
        assert!(stamp(&mut host, 0, 0).is_some());
        host.save(true);
    }
    let mut host = open(&tmp.0, None);
    assert!(host.worldgen.is_none());
    assert_eq!(diamond_size(&host), 7, "vanilla config");
    assert!(stamp(&mut host, 0, 0).is_some(), "the saved chunk still says what made it");
    assert_eq!(stamp(&mut host, 150, 150), None, "new chunks are unstamped vanilla");
}

#[test]
fn a_damaged_folder_refuses_the_world() {
    let tmp = Temp::new("bad");
    {
        let _host = open(&tmp.0, Some("rare-diamonds"));
    }
    std::fs::write(tmp.0.join("world").join("worldgen").join("active.txt"), "nonsense").unwrap();
    match Host::open(config(&tmp.0, Some("vanilla")), |_, _| {}) {
        Err(e) => assert!(e.contains("active.txt"), "{e}"),
        Ok(_) => panic!("a damaged folder must not fall back to vanilla"),
    }
    // the extension off does not look at it
    assert!(Host::open(config(&tmp.0, None), |_, _| {}).is_ok());
}

#[test]
fn an_unknown_preset_refuses_a_new_world_and_writes_nothing() {
    let tmp = Temp::new("unknown");
    match Host::open(config(&tmp.0, Some("no-such-preset")), |_, _| {}) {
        Err(e) => assert!(e.contains("no-such-preset"), "{e}"),
        Ok(_) => panic!("an unknown preset"),
    }
    assert!(!tmp.0.join("world").join("worldgen").exists());
}

#[test]
fn the_settings_presets_are_the_config_crates_presets() {
    let listed = mc_settings::setting("worldgen-preset").expect("the row");
    let ids: Vec<&str> = match listed.control {
        mc_settings::Control::Choice(list) => list.iter().map(|(id, _)| *id).collect(),
        _ => panic!("a choice"),
    };
    assert_eq!(ids, mc_worldgen_config::preset_ids().collect::<Vec<_>>());
    for (id, title) in match listed.control {
        mc_settings::Control::Choice(list) => list,
        _ => unreachable!(),
    } {
        let info = mc_worldgen_config::PRESETS.iter().find(|p| p.id == *id).unwrap();
        assert_eq!(info.title, *title);
    }
}

#[test]
fn publishing_snapshots_the_frontier_including_chunks_only_in_memory() {
    let tmp = Temp::new("frontier");
    let mut host = open(&tmp.0, Some("rare-diamonds"));
    assert!(host.worldgen.as_ref().unwrap().blend.is_none(), "a new world has no frontier");
    assert!(stamp(&mut host, 0, 0).is_some());
    stamp(&mut host, 150, 150); // loaded now, never saved by the test: publish must write it out
    host.publish_worldgen(&preset("wild-caves").unwrap()).expect("published");
    let blend = host.worldgen.as_ref().unwrap().blend.clone().expect("a frontier for the new version");
    assert!(blend.frontier().contains(0, 0) && blend.frontier().contains(150, 150));
    assert!(host.server.world.source.as_ref().unwrap().blend.is_some());
    // an identical publish changes nothing; a chunk made afterwards is not in the frontier
    host.publish_worldgen(&preset("wild-caves").unwrap()).expect("published again");
    stamp(&mut host, 300, 300);
    assert!(!host.worldgen.as_ref().unwrap().blend.as_ref().unwrap().frontier().contains(300, 300));
    // a chunk next to an old one is blended with it: that reads the old chunk's summary, and a save writes the summaries to worldgen/blend
    stamp(&mut host, 1, 0);
    assert!(host.server.world.chunk(1, 0).unwrap().gen_blended, "next to the old chunk (0, 0)");
    assert!(!host.server.world.chunk(300, 300).unwrap().gen_blended);
    host.save(true);
    assert!(tmp.0.join("world").join("worldgen").join("blend").join("r.0.0.bin").is_file(), "the save flushes the blend summaries");
    drop(host);
    // after a restart the frontier is still there and the chunk source has it
    let host = open(&tmp.0, Some("vanilla"));
    assert!(host.server.world.source.as_ref().unwrap().blend.as_ref().unwrap().frontier().contains(150, 150));
}

/// WG-D2: a new world opts in to taller bounds at creation (`worldgen/bounds.txt`), keeps them after a restart, and its bands survive a
/// save. A vanilla-bounds world writes no bounds file and has no bands.
#[test]
fn a_world_created_tall_keeps_its_bounds_and_bands_across_a_restart() {
    use mc_worldgen_config::WorldBounds;
    let tmp = Temp::new("tall");
    let cfg = |dir: &Path, bounds| HostConfig { worldgen_bounds: bounds, ..config(dir, Some("vanilla")) };
    let (x, z) = (8, 8);
    {
        let mut host = Host::open(cfg(&tmp.0, Some(WorldBounds::TALL)), |_, _| {}).expect("opens");
        assert_eq!(host.worldgen.as_ref().unwrap().bounds, WorldBounds::TALL);
        assert_eq!(host.server.world.bounds(), WorldBounds::TALL);
        let text = std::fs::read_to_string(tmp.0.join("world").join("worldgen").join("bounds.txt")).unwrap();
        assert_eq!(text.replace("\r\n", "\n"), "min_y=-128\nmax_y=512\n");
        let w = &mut host.server.world;
        assert!(w.set_block_with_metadata(x, 400, z, 1, 0, 3) && w.set_block_with_metadata(x, -100, z, 4, 0, 3));
        assert_eq!((w.get_block(x, 400, z), w.get_block(x, -100, z), w.get_block(x, 512, z)), (1, 4, 0));
        host.save(true);
    }
    // restart: the world's own bounds win over whatever the config asks for now
    let mut host = Host::open(cfg(&tmp.0, None), |_, _| {}).expect("reopens");
    assert_eq!(host.server.world.bounds(), WorldBounds::TALL);
    host.server.world.load_chunk(0, 0);
    let w = &mut host.server.world;
    assert_eq!((w.get_block(x, 400, z), w.get_block(x, -100, z)), (1, 4));
    drop(host);

    let tmp = Temp::new("vanilla-bounds");
    let host = Host::open(cfg(&tmp.0, None), |_, _| {}).expect("opens");
    assert_eq!(host.server.world.bounds(), WorldBounds::VANILLA);
    assert!(!tmp.0.join("world").join("worldgen").join("bounds.txt").exists());
}

/// WG-D7: a world created tall with the tall-mountains preset generates peaks above y 255 (the generator serves the world's top), saves them
/// in the high band and reads them back after a restart. Stack: population recurses deeply.
#[test]
fn a_tall_world_with_the_tall_mountains_preset_generates_peaks_and_keeps_them() {
    use mc_worldgen_config::WorldBounds;
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| {
            let tmp = Temp::new("tall-peaks");
            let cfg = |dir: &Path, bounds| HostConfig { seed: 43, worldgen_bounds: bounds, ..config(dir, Some("tall-mountains-classic")) };
            // the chunk (-8, 5) of seed 43 has a peak above 300 (`mc-core/tests/wg_d7_tall.rs`)
            let (cx, cz) = (-8, 5);
            let (heights, blocks) = {
                let mut host = Host::open(cfg(&tmp.0, Some(WorldBounds { min_y: 0, max_y: 512 })), |_, _| {}).expect("opens");
                host.server.world.load_chunk(cx, cz);
                let c = host.server.world.chunk(cx, cz).expect("loaded");
                let heights = c.height_map.clone();
                assert!(heights.iter().any(|&h| h > 300), "no peak above 300: {:?}", heights.iter().max());
                let blocks: Vec<i32> = (0..16).flat_map(|x| (256..400).map(move |y| (x, y))).map(|(x, y)| c.get_block(x, y, 8)).collect();
                assert!(blocks.iter().any(|&b| b != 0));
                host.save(true);
                (heights, blocks)
            };
            let mut host = Host::open(cfg(&tmp.0, None), |_, _| {}).expect("reopens");
            host.server.world.load_chunk(cx, cz);
            assert!(host.server.world.chunk(cx, cz).expect("loaded").height_map == heights, "the heights come back from the record");
            // (through the world: it parses the band the record held as a blob)
            let again: Vec<i32> = (0..16).flat_map(|x| (256..400).map(move |y| (x, y))).map(|(x, y)| host.server.world.get_block(cx * 16 + x, y, cz * 16 + 8)).collect();
            assert!(again == blocks, "the high band comes back from the record");
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn the_height_setting_is_listed_with_the_values_the_server_knows() {
    let listed = mc_settings::setting("worldgen-height").expect("the row");
    let ids: Vec<&str> = match listed.control {
        mc_settings::Control::Choice(list) => list.iter().map(|(id, _)| *id).collect(),
        _ => panic!("a choice"),
    };
    assert_eq!(ids, ["vanilla", "tall"]);
}

#[test]
fn a_new_world_from_a_pack_preset_takes_the_packs_config_and_an_unknown_name_falls_back_to_vanilla() {
    let tmp = Temp::new("pack");
    let rare = preset("rare-diamonds").unwrap();
    let meta = mc_content::pack::Meta { name: "Rare".into(), author: "tester".into(), description: "a pack".into(), version: "1".into(), ..Default::default() };
    let pack = mc_content::pack::ContentPack::build(&meta, "test", Some(&rare), Default::default()).unwrap();
    std::fs::create_dir_all(tmp.0.join("packs")).unwrap();
    mc_content::pack::write_file(&tmp.0.join("packs").join("rare.mcsp"), &pack).unwrap();
    // the setting names the pack by its file name: the new world's config is the pack's (same config hash)
    let (id, err) = server_new_world_preset("rare.mcsp", &tmp.0);
    assert!(err.is_none(), "{err:?}");
    {
        let mut host = open(&tmp.0, Some(&id));
        assert_eq!(host.worldgen.as_ref().map(|w| w.stamp.clone()), Some(GenStamp { config: hash_of(&rare), engine: 1 }));
        assert_eq!(stamp(&mut host, 0, 0), Some(GenStamp { config: hash_of(&rare), engine: 1 }), "a spawn-area chunk");
        assert_eq!(diamond_size(&host), 4, "rare-diamonds' ores");
        host.save(true);
    }
    // a name that is not there: the default (vanilla) and an error line that names it; the world is made, not refused
    let other = Temp::new("pack-unknown");
    let (id, err) = server_new_world_preset("missing.mcsp", &other.0);
    let err = err.expect("an error line");
    assert!(err.contains("missing.mcsp") && err.contains("default preset vanilla"), "{err}");
    let mut host = open(&other.0, Some(&id));
    assert_eq!(diamond_size(&host), 7, "the vanilla ores");
    assert_ne!(stamp(&mut host, 0, 0).map(|s| s.config), Some(hash_of(&rare)));
}
