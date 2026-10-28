//! WG-QUICK, end to end without a GUI: an EXISTING single-player world (made by the vanilla path, some chunks explored) gets custom world gen at
//! its own height (backup first), a config with Extreme Hills x4 and bigger biomes is applied to the closed folder (the call World Studio's
//! "Apply to this world" makes), and the integrated server opens it: far chunks follow the new weights, the chunk next to the explored area is
//! blended, the explored chunks are byte for byte what they were, and "activate previous" undoes it.

use mc_core::biome_layer::biome;
use mc_core::gen_config::BaseKind;
use mc_core::world::World;
use mc_core::worldgen_ext::WorldgenConfig;
use mc_core::worldgen_upgrade as upg;
use mc_server::host::{Host, HostConfig};
use mc_server::integrated::{IntegratedConfig, IntegratedServer, MemoryPipe};
use mc_worldgen_config::{GenConfig, WorldBounds, WorldGenStore};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Temp {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("mc-wgquick-{tag}-{}-{n}", std::process::id()));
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

fn config(dir: &Path) -> HostConfig {
    HostConfig {
        seed: 4242,
        generate_structures: false,
        worldgen: None,
        worldgen_bounds: None,
        content_packs: false,
        clock_seed: Some(7),
        ..HostConfig::integrated(dir.join("world"), "wgquick", 0, 0, dir.to_path_buf())
    }
}

/// The game's single-player way in: the integrated server, with the extension setting OFF (`worldgen: None`): the folder decides.
fn open_integrated(dir: &Path) -> IntegratedServer {
    IntegratedServer::open(IntegratedConfig::new(config(dir), "McLocal"), MemoryPipe::new()).expect("the world opens")
}

type Blocks = BTreeMap<(i32, i32), Vec<i32>>;

fn core_blocks(w: &mut World, r: i32) -> Blocks {
    for cx in -r..=r {
        for cz in -r..=r {
            w.load_chunk(cx, cz);
        }
    }
    let mut out = BTreeMap::new();
    for cx in -r..=r {
        for cz in -r..=r {
            let c = w.chunk(cx, cz).expect("loaded");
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

/// Extreme Hills picked four times as often and biomes four times as wide (two more zooms).
fn extreme_hills_x4() -> WorldgenConfig {
    let mut gen = GenConfig::vanilla(BaseKind::VanillaDefault);
    for (b, w) in gen.layers.biome_table.iter_mut() {
        if *b == biome::EXTREME_HILLS {
            *w = 4.0;
        }
    }
    gen.layers.zoom_count += 2;
    WorldgenConfig::new("extreme hills x4, big biomes", BaseKind::VanillaDefault, gen)
}

/// The y one above the highest natural ground block of a column.
fn ground(w: &mut World, x: i32, z: i32) -> i32 {
    (0..256).rev().find(|&y| matches!(w.get_block(x, y, z), 1 | 2 | 3 | 12 | 13 | 24 | 80 | 82)).unwrap_or(-1)
}

/// (share of the sample points that are Extreme Hills, biome changes per step along the row) over a far-away grid, from the biome source.
fn biome_stats(w: &mut World) -> (f64, f64) {
    let (mut hills, mut total, mut changes, mut steps) = (0, 0, 0, 0);
    let mut hist = BTreeMap::new();
    for gz in 0..40 {
        let mut last = -1;
        for gx in 0..160 {
            let (x, z) = (400 + gx * 24, 400 + gz * 96);
            let b = w.get_biome(x, z).id;
            *hist.entry(b).or_insert(0) += 1;
            // (the share is of the land: ocean, river and frozen ocean are not what the weights pick)
            let land = !matches!(b, 0 | 7 | 10 | 11 | 24);
            hills += (b == biome::EXTREME_HILLS) as i32;
            total += land as i32;
            if last >= 0 {
                steps += 1;
                changes += (b != last) as i32;
            }
            last = b;
        }
    }
    eprintln!("biomes: {hist:?}");
    (hills as f64 / total as f64, changes as f64 / steps as f64)
}

#[test]
fn an_existing_singleplayer_world_gets_custom_world_gen_a_new_config_and_plays_it() {
    big(|| {
        let tmp = Temp::new("e2e");
        let world_dir = tmp.0.join("world");

        // 1. an existing world, made by the vanilla path (no worldgen folder), some chunks explored, closed
        let mut host = Host::open(config(&tmp.0), |_, _| {}).expect("the old world");
        assert!(host.worldgen.is_none());
        let old_blocks = core_blocks(&mut host.server.world, 2);
        host.shutdown();
        drop(host);
        assert!(!world_dir.join("worldgen").exists());
        let control = Temp::new("e2e-control");
        copy_dir(&world_dir, &control.0.join("world"));

        // 2. enable custom world gen: refused while the world is open elsewhere, then the backup and the folder, bounds stay vanilla
        upg::touch_session_lock(&world_dir);
        let e = upg::enable_worldgen(&world_dir, false).unwrap_err();
        assert!(e.contains("open elsewhere") && !world_dir.join("worldgen").exists(), "{e}");
        upg::release_session_lock(&world_dir);
        assert!(upg::check_apply(&world_dir, false).unwrap_err().contains("enable"), "applying needs the folder first");
        let report = upg::enable_worldgen(&world_dir, false).expect("enabled");
        assert!(report.backup.is_file() && report.backup.parent() == Some(tmp.0.as_path()), "{:?}", report.backup);
        let mut zip = zip::ZipArchive::new(std::fs::File::open(&report.backup).unwrap()).unwrap();
        let region = std::fs::read_dir(world_dir.join("region")).unwrap().flatten().next().expect("a region file").file_name();
        let mut entry = zip.by_name(&format!("world/region/{}", region.to_string_lossy())).expect("the backup has the region file");
        let mut got = Vec::new();
        std::io::Read::read_to_end(&mut entry, &mut got).unwrap();
        assert!(got == std::fs::read(world_dir.join("region").join(&region)).unwrap(), "the backup equals the region file");
        drop(entry);
        let store = WorldGenStore::open(&world_dir).unwrap().expect("the folder");
        assert_eq!((store.versions().len(), store.active_number()), (1, 0));
        assert!(store.load_frontier(0).is_none(), "the vanilla version 0 records no frontier");
        assert_eq!(WorldBounds::load(&world_dir).unwrap(), WorldBounds::VANILLA, "the height stays 0..256");
        assert!(!upg::is_upgraded(&world_dir), "a later deep & tall upgrade stays possible");
        assert!(upg::enable_worldgen(&world_dir, false).unwrap_err().contains("already"));

        // 3. apply a config to the closed folder (what the studio's button calls)
        let applied = upg::apply_config(&world_dir, &extreme_hills_x4(), false).expect("applied");
        assert_eq!((applied.version, applied.previous, applied.unchanged), (1, 0, false), "{applied:?}");
        let again = upg::apply_config(&world_dir, &extreme_hills_x4(), false).unwrap();
        assert!(again.unchanged && again.versions.len() == 2, "the identical config is the same version: {again:?}");
        upg::touch_session_lock(&world_dir);
        assert!(upg::apply_config(&world_dir, &extreme_hills_x4(), false).unwrap_err().contains("open elsewhere"));
        upg::release_session_lock(&world_dir);
        let store = WorldGenStore::open(&world_dir).unwrap().unwrap();
        let frontier = store.load_frontier(1).expect("activating took the frontier of the explored chunks");
        assert!(frontier.contains(0, 0) && frontier.contains(-2, 2));
        let ex = (0..40).find(|&x| !frontier.contains(x, 0)).expect("an unexplored chunk");
        assert!(frontier.contains(ex - 1, 0));
        drop(store);

        // (control for the seam: the same folder without its frontier file)
        let plain = Temp::new("e2e-plain");
        copy_dir(&world_dir, &plain.0.join("world"));
        std::fs::remove_dir_all(plain.0.join("world").join("worldgen").join("frontier")).unwrap();

        // 4. the integrated server opens it with the setting off: the folder decides
        let mut server = open_integrated(&tmp.0);
        let setup = server.host.worldgen.as_ref().expect("the world plays with its worldgen folder");
        assert_eq!(setup.store.active_number(), 1);
        assert_eq!(server.host.server.world.bounds(), WorldBounds::VANILLA);
        // explored chunks: unchanged, still unstamped
        let now = core_blocks(&mut server.host.server.world, 2);
        assert!(now == old_blocks, "the explored chunks are byte-identical");
        assert!(server.host.server.world.chunk(0, 0).unwrap().gen_stamp.is_none(), "an old chunk stays unstamped");
        // far chunks follow the weights and the size
        let (ctl_share, ctl_changes) = {
            let mut c = Host::open(config(&control.0), |_, _| {}).expect("the control");
            let r = biome_stats(&mut c.server.world);
            c.shutdown();
            r
        };
        let (share, changes) = biome_stats(&mut server.host.server.world);
        eprintln!("extreme hills share {share:.3} (vanilla {ctl_share:.3}); biome changes per 24 blocks {changes:.3} (vanilla {ctl_changes:.3})");
        assert!(share > ctl_share * 1.8 && share > 0.2, "Extreme Hills is much more common: {share:.3} vs {ctl_share:.3}");
        assert!(changes < ctl_changes * 0.9, "the biomes are wider: {changes:.3} vs {ctl_changes:.3}");
        // a chunk made far away carries the new stamp and the biome bytes of the new weights
        server.host.server.world.load_chunk(1250, 1250);
        let far = server.host.server.world.chunk(1250, 1250).unwrap().gen_stamp.clone();
        assert_eq!(far.map(|s| s.config), Some(extreme_hills_x4().content_hash()));
        // the chunk next to the explored area is blended; the seam is softer than without the frontier
        let seam = |w: &mut World| -> (i32, bool) {
            w.load_chunk(ex, 0);
            let blended = w.chunk(ex, 0).unwrap().gen_blended;
            let step = (0..16).map(|z| (ground(w, ex * 16, z) - ground(w, ex * 16 - 1, z)).abs()).max().unwrap();
            (step, blended)
        };
        let (blend_step, blended) = seam(&mut server.host.server.world);
        server.shutdown();
        drop(server);
        let mut p = open_integrated(&plain.0);
        let (plain_step, plain_blended) = seam(&mut p.host.server.world);
        p.shutdown();
        eprintln!("seam step at chunk ({ex}, 0): blended {blend_step}; same row without the frontier {plain_step}");
        assert!(blended, "the chunk next to the explored area is blended");
        assert!(!plain_blended, "the control has nothing to blend with");
        assert!(blend_step < plain_step, "the blend softens the seam ({blend_step} vs {plain_step})");
        assert!(blend_step <= 10, "no cliff at the seam: {blend_step}");

        // 5. the undo: activate previous
        let back = upg::activate_version(&world_dir, 0, false).expect("back to version 0");
        assert_eq!((back.version, back.previous), (0, 1));
        let (active, versions) = upg::versions_of(&world_dir).unwrap();
        assert_eq!((active, versions.len()), (0, 2));
    });
}

#[test]
fn a_world_without_the_folder_or_a_superflat_world_is_refused() {
    big(|| {
        let tmp = Temp::new("refuse");
        let cfg = HostConfig { level_type: "flat".into(), ..config(&tmp.0) };
        let mut host = Host::open(cfg, |_, _| {}).expect("opens");
        host.shutdown();
        let world = tmp.0.join("world");
        assert!(upg::enable_worldgen(&world, false).unwrap_err().contains("superflat"));
        assert!(!world.join("worldgen").exists() && std::fs::read_dir(&tmp.0).unwrap().flatten().all(|e| e.path().extension().is_none_or(|x| x != "zip")));
        assert!(upg::enable_worldgen(&tmp.0.join("nothing"), false).unwrap_err().contains("not a world"));
        assert!(upg::apply_config(&tmp.0.join("nothing"), &extreme_hills_x4(), false).is_err());
    });
}

/// Not a check: makes the world the studio screenshot is taken of (`WG_QUICK_OUT=<dir>`; an old world with custom world gen enabled).
#[test]
#[ignore]
fn make_a_world_for_a_screenshot() {
    let Ok(out) = std::env::var("WG_QUICK_OUT") else { return };
    big(move || {
        let dir = PathBuf::from(out);
        let mut host = Host::open(config(&dir), |_, _| {}).expect("the old world");
        core_blocks(&mut host.server.world, 1);
        host.shutdown();
        upg::enable_worldgen(&dir.join("world"), false).expect("enabled");
        upg::apply_config(&dir.join("world"), &extreme_hills_x4(), false).expect("applied");
    });
}
