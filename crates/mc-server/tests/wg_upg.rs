//! WG-UPG: an EXISTING world (saved before any `worldgen/` folder existed) is upgraded to the deep & tall range. The backup equals the
//! original, the existing chunks keep their blocks 0..255 byte for byte, their deep band comes from the deep generator (bedrock layer
//! untouched, jagged underside, floor at -128), their high band is empty, chunks made later blend against the old ones, the void kills at
//! min_y - 64, a second upgrade is refused, and `/worldgen upgrade` does the same from the console.

use mc_core::entity::{Entity, MobKind};
use mc_core::world::World;
use mc_core::worldgen_upgrade as upg;
use mc_server::host::{Host, HostConfig};
use mc_worldgen_config::{WorldBounds, WorldGenStore};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Temp {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("mc-wgupg-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// (population recurses deeply)
fn big(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap();
}

fn config(dir: &Path, worldgen: Option<&str>) -> HostConfig {
    HostConfig {
        seed: 4242,
        generate_structures: false,
        worldgen: worldgen.map(String::from),
        worldgen_bounds: None,
        content_packs: false,
        clock_seed: Some(7),
        ..HostConfig::integrated(dir.join("world"), "wgupg", 0, 0, dir.to_path_buf())
    }
}

fn open(dir: &Path, worldgen: Option<&str>) -> Host {
    match Host::open(config(dir, worldgen), |_, _| {}) {
        Ok(h) => h,
        Err(e) => panic!("the world should open: {e}"),
    }
}

/// Every file of a folder (relative path -> bytes), `session.lock` left out.
fn snapshot(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(dir: &Path, prefix: &str, out: &mut BTreeMap<String, Vec<u8>>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let rel = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
            if e.path().is_dir() {
                walk(&e.path(), &rel, out);
            } else if rel != "session.lock" {
                out.insert(rel, std::fs::read(e.path()).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, "", &mut out);
    out
}

type Blocks = BTreeMap<(i32, i32), Vec<i32>>;

/// Blocks 0..255 of the chunks `-r..=r`, loaded into the host's world.
fn core_blocks(host: &mut Host, r: i32) -> Blocks {
    // (all loaded first: populating a chunk changes the blocks of its neighbours)
    for cx in -r..=r {
        for cz in -r..=r {
            host.server.world.load_chunk(cx, cz);
        }
    }
    let mut out = BTreeMap::new();
    for cx in -r..=r {
        for cz in -r..=r {
            let c = host.server.world.chunk(cx, cz).expect("loaded");
            let mut v = Vec::with_capacity(16 * 16 * 256);
            for y in 0..256 {
                for x in 0..16 {
                    for z in 0..16 {
                        v.push(c.get_block(x, y, z));
                    }
                }
            }
            out.insert((cx, cz), v);
        }
    }
    out
}

/// An old world: made and saved by the vanilla path (no `worldgen/`), closed. The blocks of chunks `-r..=r`.
fn old_world(dir: &Path, r: i32) -> Blocks {
    let mut host = open(dir, None);
    assert!(host.worldgen.is_none());
    let blocks = core_blocks(&mut host, r);
    host.shutdown();
    assert!(!dir.join("world").join("worldgen").exists(), "a world of the old kind");
    blocks
}

fn extreme() -> mc_core::worldgen_ext::WorldgenConfig {
    let mut gen = mc_worldgen_config::preset("more-mountains").unwrap().gen;
    gen.terrain.sea_level = 83;
    gen.terrain.height_sub = -2.0;
    mc_core::worldgen_ext::WorldgenConfig::new("extreme", mc_core::gen_config::BaseKind::VanillaDefault, gen)
}

/// The y one above the highest natural ground block of a column (stone, grass, dirt, sand, gravel, sandstone, snow block, clay).
fn ground(w: &mut World, x: i32, z: i32) -> i32 {
    (0..256).rev().find(|&y| matches!(w.get_block(x, y, z), 1 | 2 | 3 | 12 | 13 | 24 | 80 | 82)).unwrap_or(-1)
}

#[test]
fn an_old_world_is_upgraded_keeps_its_chunks_gets_the_deep_band_and_blends_new_chunks() {
    big(|| {
        let tmp = Temp::new("full");
        let world_dir = tmp.0.join("world");
        let old_blocks = old_world(&tmp.0, 2);
        let before = snapshot(&world_dir);
        assert!(before.keys().any(|k| k.starts_with("region/")));

        // refused while the world is open elsewhere
        upg::touch_session_lock(&world_dir);
        let e = upg::upgrade_world(&world_dir, &upg::UpgradeOptions::default()).unwrap_err();
        assert!(e.contains("open elsewhere"), "{e}");
        assert!(!world_dir.join("worldgen").exists(), "nothing written");
        upg::release_session_lock(&world_dir);

        // the upgrade
        let report = upg::upgrade_world(&world_dir, &upg::UpgradeOptions::default()).expect("upgrades");
        assert_eq!((report.bounds, report.version), (WorldBounds::TALL, 0));
        // backup: a zip next to the world, equal to the original folder
        assert!(report.backup.is_file() && report.backup.parent() == Some(tmp.0.as_path()), "{:?}", report.backup);
        let mut zip = zip::ZipArchive::new(std::fs::File::open(&report.backup).unwrap()).unwrap();
        for (rel, bytes) in &before {
            let mut entry = zip.by_name(&format!("world/{rel}")).unwrap_or_else(|_| panic!("the backup has {rel}"));
            let mut got = Vec::new();
            std::io::Read::read_to_end(&mut entry, &mut got).unwrap();
            assert!(&got == bytes, "{rel} in the backup equals the original");
        }
        // the folder: vanilla config as version 0, no frontier, bounds, the marker; the chunk files are untouched
        let after = snapshot(&world_dir);
        for (rel, bytes) in &before {
            assert!(after.get(rel) == Some(bytes), "{rel} is unchanged by the upgrade");
        }
        let store = WorldGenStore::open(&world_dir).unwrap().expect("the folder");
        assert_eq!((store.versions().len(), store.active_number()), (1, 0));
        assert!(store.load_frontier(0).is_none(), "the vanilla version 0 records no frontier");
        assert_eq!(WorldBounds::load(&world_dir).unwrap(), WorldBounds::TALL);
        assert!(upg::is_upgraded(&world_dir));
        assert!(after.keys().any(|k| k == "worldgen/biome_ids.json"));

        // second upgrade refused
        let e = upg::upgrade_world(&world_dir, &upg::UpgradeOptions::default()).unwrap_err();
        assert!(e.contains("already"), "{e}");

        // reload as a deep & tall world
        let mut host = open(&tmp.0, Some("vanilla"));
        assert_eq!(host.worldgen.as_ref().unwrap().bounds, WorldBounds::TALL);
        assert_eq!(host.server.world.bounds(), WorldBounds::TALL);
        let now = core_blocks(&mut host, 2);
        assert!(now == old_blocks, "blocks 0..255 of the existing chunks are byte-identical");
        let (mut bedrock_m1, mut bedrock_m2, mut columns) = (0, 0, 0);
        for cx in -2..=2 {
            for cz in -2..=2 {
                assert!(host.server.world.chunk(cx, cz).unwrap().gen_stamp.is_none(), "an old chunk keeps being unstamped");
                for x in 0..16 {
                    for z in 0..16 {
                        let (wx, wz) = (cx * 16 + x, cz * 16 + z);
                        let w = &mut host.server.world;
                        assert_eq!(w.get_block(wx, -128, wz), 7, "the floor at -128 ({wx}, {wz})");
                        assert_eq!(w.get_block(wx, 0, wz), 7, "the old bedrock layer is there");
                        columns += 1;
                        bedrock_m1 += (w.get_block(wx, -1, wz) == 7) as i32;
                        bedrock_m2 += (w.get_block(wx, -2, wz) == 7) as i32;
                        for y in (256..512).step_by(7) {
                            assert_eq!(w.get_block(wx, y, wz), 0, "the high band is empty ({wx}, {y}, {wz})");
                        }
                    }
                }
            }
        }
        assert!(bedrock_m1 > 0 && bedrock_m1 < columns, "the underside of the bedrock layer is jagged: {bedrock_m1} of {columns} at y -1");
        assert!(bedrock_m2 < bedrock_m1, "and thins out deeper ({bedrock_m2} at y -2)");
        // the deep band is mostly stone, generated, not saved
        let stone = (0..16).filter(|&x| host.server.world.get_block(x, -60, 3) == 1).count();
        assert!(stone > 6, "stone at y -60 ({stone} of 16)");

        // the void: min_y - 64
        assert_eq!(host.server.world.void_y(), -192.0);
        let w = &mut host.server.world;
        let mut pig = w.new_animal(MobKind::Pig, 8.5, -150.0, 8.5);
        World::set_position_and_angles(&mut pig.base, &mut pig.living, 8.5, -150.0, 8.5, 0.0, 0.0);
        assert!(w.add_entity(Entity::PathMob(Box::new(pig))));
        let id = *w.entity_order.last().unwrap();
        let gone = |w: &World| w.entity_map.get(&id).is_none_or(|e| e.base().removed || matches!(e, Entity::PathMob(m) if m.living.health <= 0.0));
        for _ in 0..8 {
            w.tick_sandbox(vec![(8.5, 64.0, 8.5)]);
        }
        let y = w.entity_map.get(&id).map(|e| e.base().y);
        assert!(!gone(w) && y.is_some_and(|y| y > -192.0 && y < -150.0), "falling below the floor, above the void line (y {y:?})");
        for _ in 0..200 {
            w.tick_sandbox(vec![(8.5, 64.0, 8.5)]);
        }
        assert!(gone(w), "below min_y - 64 the pig is gone");

        // later: another config is activated -> the frontier of the old chunks is taken, new chunks blend against them
        let cfg = extreme();
        host.publish_worldgen(&cfg).expect("published");
        let store = &host.worldgen.as_ref().unwrap().store;
        let frontier = store.load_frontier(store.active_number()).expect("the frontier of the old world");
        assert!(frontier.contains(0, 0) && frontier.contains(-2, 2));
        // the first chunk east of the explored area on the row z = 0
        let ex = (0..20).find(|&x| !frontier.contains(x, 0)).expect("an unexplored chunk");
        assert!(frontier.contains(ex - 1, 0));
        host.shutdown();
        drop(host);

        let seam = |host: &mut Host| -> (i32, bool) {
            host.server.world.load_chunk(ex, 0);
            let blended = host.server.world.chunk(ex, 0).unwrap().gen_blended;
            let w = &mut host.server.world;
            let step = (0..16).map(|z| (ground(w, ex * 16, z) - ground(w, ex * 16 - 1, z)).abs()).max().unwrap();
            (step, blended)
        };
        // control: the same world without its frontier file (nothing to blend with)
        let ctl = Temp::new("full-control");
        copy_dir(&world_dir, &ctl.0.join("world"));
        std::fs::remove_dir_all(ctl.0.join("world").join("worldgen").join("frontier")).unwrap();
        let (plain_step, plain_blended) = seam(&mut open(&ctl.0, Some("vanilla")));
        let (blend_step, blended) = seam(&mut open(&tmp.0, Some("vanilla")));
        eprintln!("seam step at chunk ({ex}, 0): blended {blend_step}, control {plain_step}");
        assert!(blended && !plain_blended, "the chunk next to the old ones is blended, the control's is not");
        assert!(blend_step < plain_step, "the blend softens the seam ({blend_step} vs {plain_step})");
        assert!(blend_step <= 8, "no cliff at the seam: {blend_step}");
    });
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if src.is_dir() {
            copy_dir(&src, &dst);
        } else {
            std::fs::copy(&src, &dst).unwrap();
        }
    }
}

#[test]
fn a_preset_asked_for_with_the_upgrade_is_activated_at_once_so_the_frontier_is_recorded() {
    big(|| {
        let tmp = Temp::new("preset");
        let world_dir = tmp.0.join("world");
        old_world(&tmp.0, 1);
        let opts = upg::UpgradeOptions { preset: "wild-caves".into(), ..Default::default() };
        let report = upg::upgrade_world(&world_dir, &opts).expect("upgrades");
        assert_eq!((report.version, report.preset.as_str()), (1, "wild-caves"));
        let store = WorldGenStore::open(&world_dir).unwrap().unwrap();
        assert_eq!((store.versions().len(), store.active_number()), (2, 1));
        let f = store.load_frontier(1).expect("the frontier was taken at the activation");
        assert!(f.contains(0, 0) && f.contains(1, 1) && f.contains(-1, -1));
        assert!(store.load_frontier(0).is_none());
        // an unknown preset is refused before anything is written
        let tmp2 = Temp::new("preset-bad");
        old_world(&tmp2.0, 0);
        let e = upg::upgrade_world(&tmp2.0.join("world"), &upg::UpgradeOptions { preset: "nope".into(), ..Default::default() }).unwrap_err();
        assert!(e.contains("not known"), "{e}");
        assert!(!tmp2.0.join("world").join("worldgen").exists());
        assert!(std::fs::read_dir(&tmp2.0).unwrap().flatten().all(|e| e.path().extension().is_none_or(|x| x != "zip")), "no backup for a refused upgrade");
    });
}

/// WG-G2: an upgrade that asks for the Deep activates the vanilla config plus `below 0 -> the_deep` right after version 0 (the callers of the game do).
#[test]
fn an_upgrade_with_the_deep_biome_publishes_the_default_rule() {
    big(|| {
        let tmp = Temp::new("deep-biome");
        let world_dir = tmp.0.join("world");
        old_world(&tmp.0, 1);
        let opts = upg::UpgradeOptions { deep_biome: true, ..Default::default() };
        let report = upg::upgrade_world(&world_dir, &opts).expect("upgrades");
        assert_eq!(report.version, 1);
        let store = WorldGenStore::open(&world_dir).unwrap().unwrap();
        assert_eq!((store.versions().len(), store.active_number()), (2, 1));
        let cfg = store.active_config().unwrap();
        assert_eq!(cfg.gen.bands, vec![mc_worldgen_config::BandRule::the_deep()]);
        assert_eq!(cfg.gen.band_biome_named("the_deep").map(|b| b.id), Some(40));
        assert!(store.load_frontier(1).is_some(), "the old chunks' frontier is recorded");
        // the registry names it
        let ids = std::fs::read_to_string(world_dir.join("worldgen").join("biome_ids.json")).unwrap();
        assert!(ids.contains("the_deep"), "{ids}");
        // a preset that has a rule under y 0 already is published as it is
        let tmp2 = Temp::new("deep-biome-tall");
        old_world(&tmp2.0, 0);
        let opts = upg::UpgradeOptions { preset: "tall-mountains".into(), deep_biome: true, ..Default::default() };
        upg::upgrade_world(&tmp2.0.join("world"), &opts).expect("upgrades");
        let store = WorldGenStore::open(&tmp2.0.join("world")).unwrap().unwrap();
        let names: Vec<_> = store.active_config().unwrap().gen.bands.iter().map(|r| r.biome.clone()).collect();
        assert_eq!(names, ["deep_caverns", "frozen_peaks"]);
    });
}

#[test]
fn a_superflat_world_and_a_folder_that_is_not_a_world_are_refused() {
    let tmp = Temp::new("flat");
    let cfg = HostConfig { level_type: "flat".into(), ..config(&tmp.0, None) };
    let mut host = Host::open(cfg, |_, _| {}).expect("opens");
    host.shutdown();
    let e = upg::upgrade_world(&tmp.0.join("world"), &upg::UpgradeOptions::default()).unwrap_err();
    assert!(e.contains("superflat"), "{e}");
    let e = upg::upgrade_world(&tmp.0.join("nothing-here"), &upg::UpgradeOptions::default()).unwrap_err();
    assert!(e.contains("not a world"), "{e}");
}

#[test]
fn the_console_command_asks_first_then_saves_backs_up_upgrades_and_stops() {
    big(|| {
        let tmp = Temp::new("cmd");
        let world_dir = tmp.0.join("world");
        // off: the command says so
        {
            let mut host = open(&tmp.0, None);
            host.server.net().console_lines.clear();
            mc_server::console::run(&mut host.server, "worldgen upgrade confirm", 0);
            let lines = host.server.net().console_lines.clone();
            // (with the extension off the command does not exist at all: the 1.6.4 "Unknown command")
            assert!(lines.iter().any(|l| l.contains("commands.generic.notFound")), "{lines:?}");
            assert!(host.server.net().worldgen_upgrade_request.is_none());
            host.shutdown();
        }
        // on (the extension is switched on for a world that has no folder): the first call only warns
        let mut host = open(&tmp.0, Some("vanilla"));
        assert!(host.worldgen.is_none(), "an old world stays vanilla until it is upgraded");
        let run = |host: &mut Host, line: &str| {
            host.server.net().console_lines.clear();
            mc_server::console::run(&mut host.server, line, 0);
            host.server.net().console_lines.clone()
        };
        let lines = run(&mut host, "worldgen upgrade");
        assert!(lines.iter().any(|l| l.contains("cannot be undone")) && lines.iter().any(|l| l.contains("/worldgen upgrade confirm")), "{lines:?}");
        assert!(host.server.net().worldgen_upgrade_request.is_none(), "nothing happens without the confirmation");
        assert!(!world_dir.join("worldgen").exists());
        assert!(run(&mut host, "worldgen upgrade confirm nope")[0].contains("not a world gen preset"));
        let lines = run(&mut host, "worldgen status");
        assert!(lines[0].contains("vanilla height"), "{lines:?}");
        let _ = run(&mut host, "worldgen upgrade confirm");
        assert!(host.server.net().worldgen_upgrade_request.is_some());
        // the next tick does it and asks the server to stop
        assert!(host.tick(|_| {}), "the server stops after the upgrade");
        assert!(upg::is_upgraded(&world_dir));
        assert_eq!(WorldBounds::load(&world_dir).unwrap(), WorldBounds::TALL);
        assert!(std::fs::read_dir(&tmp.0).unwrap().flatten().any(|e| e.path().extension().is_some_and(|x| x == "zip")), "the backup is next to the world");
        drop(host);
        // the next start is the deep & tall world; the command now reports it and refuses a second upgrade
        let mut host = open(&tmp.0, Some("vanilla"));
        assert_eq!(host.server.world.bounds(), WorldBounds::TALL);
        let lines = run(&mut host, "worldgen status");
        assert!(lines[0].contains("deep & tall"), "{lines:?}");
        let lines = run(&mut host, "worldgen upgrade confirm");
        assert!(lines[0].contains("already"), "{lines:?}");
        assert!(host.server.net().worldgen_upgrade_request.is_none());
    });
}
