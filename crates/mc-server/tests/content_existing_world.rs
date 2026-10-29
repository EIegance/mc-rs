//! The user's path (bug report 2026-10-28, build 0.6.21): an EXISTING world that was played with the extension off, then World Generation is
//! turned on and a content pack with changed biome weights / biome size (made with the code the World Studio's Export uses) is put into the
//! world's `content/` folder the way the Server Manager's Content tab does; the server starts and the NEW chunks far away must follow the pack,
//! blended at the border with the old land, without the deep & tall upgrade.

use mc_content::{ContentPack, Meta};
use mc_core::biome_layer::biome;
use mc_core::gen_config::BaseKind;
use mc_core::world::World;
use mc_core::worldgen_ext::WorldgenConfig;
use mc_server::host::{Host, HostConfig};
use mc_worldgen_config::{GenConfig, WorldBounds, WorldGenStore};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Temp {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("mc-cew-{tag}-{}-{n}", std::process::id()));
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

/// A dedicated server's host config. `worldgen`: the `worldgen` property (the Server Manager's World Generation switch).
fn config(dir: &Path, worldgen: bool, content_packs: bool) -> HostConfig {
    HostConfig {
        seed: 4242,
        generate_structures: false,
        worldgen: worldgen.then(|| "vanilla".to_string()),
        worldgen_bounds: None,
        content_packs,
        clock_seed: Some(7),
        ..HostConfig::integrated(dir.join("world"), "cew", 0, 0, dir.to_path_buf())
    }
}

fn explore(w: &mut World, r: i32) {
    for cx in -r..=r {
        for cz in -r..=r {
            w.load_chunk(cx, cz);
        }
    }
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

/// Extreme Hills picked four times as often and biomes four times as wide (two more zooms): "biome rarity and biome size".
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

/// The pack the Studio's Export writes (`content_ui::build_pack` is `ContentPack::build` with the draft's config).
fn studio_pack(cfg: &WorldgenConfig) -> Vec<u8> {
    let meta = Meta { name: "Hills".into(), ..Meta::default() };
    ContentPack::build(&meta, "World Studio test", Some(cfg), BTreeMap::new()).unwrap().to_bytes().unwrap()
}

/// (share of the land sample points that are Extreme Hills, biome changes per step) over a far-away grid, from the biome source.
fn biome_stats(w: &mut World) -> (f64, f64) {
    let (mut hills, mut total, mut changes, mut steps) = (0, 0, 0, 0);
    for gz in 0..40 {
        let mut last = -1;
        for gx in 0..160 {
            let b = w.get_biome(400 + gx * 24, 400 + gz * 96).id;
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
    (hills as f64 / total as f64, changes as f64 / steps as f64)
}

/// An existing vanilla world (no worldgen folder, no content folder), some chunks explored, closed.
fn old_world(tmp: &Path) {
    let mut host = Host::open(config(tmp, false, false), |_, _| {}).expect("the old world");
    assert!(host.worldgen.is_none());
    explore(&mut host.server.world, 2);
    host.shutdown();
    assert!(!tmp.join("world").join("worldgen").exists());
}

fn zips(dir: &Path) -> usize {
    std::fs::read_dir(dir).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "zip")).count()
}

#[test]
fn an_existing_server_world_with_world_gen_on_and_a_biome_pack_generates_new_chunks_with_the_pack() {
    big(|| {
        let tmp = Temp::new("server");
        let world = tmp.0.join("world");
        old_world(&tmp.0);
        let control = Temp::new("server-control");
        copy_dir(&world, &control.0.join("world"));

        // the Content tab: the pack goes into the stopped world's content folder (an existing world, no worldgen folder)
        mc_content::world::add_pack(&world, &studio_pack(&extreme_hills_x4())).unwrap();

        // the server starts with `worldgen=true` and content packs on (the default)
        let mut host = Host::open(config(&tmp.0, true, true), |_, _| {}).expect("the world opens");
        let setup = host.worldgen.as_ref().expect("an existing world got custom world gen at its own height, no deep & tall upgrade needed");
        assert_eq!(setup.stamp.config, extreme_hills_x4().content_hash(), "the pack's config is the active one");
        assert_eq!(host.server.world.bounds(), WorldBounds::VANILLA);
        assert_eq!(WorldBounds::load(&world).unwrap(), WorldBounds::VANILLA, "the height stays 0..256");
        assert_eq!(zips(&tmp.0), 1, "a backup of the world was made first");
        let store = WorldGenStore::open(&world).unwrap().unwrap();
        assert_eq!(store.versions().len(), 2, "the vanilla version 0 and the pack's");
        let frontier = store.load_frontier(1).expect("the explored chunks are the frontier of the pack's version");
        assert!(frontier.contains(0, 0) && frontier.contains(-2, 2));
        let ex = (0..40).find(|&x| !frontier.contains(x, 0)).expect("an unexplored chunk");
        drop(store);

        // far away: the biomes follow the pack, the vanilla copy of the world does not
        let (share, changes) = biome_stats(&mut host.server.world);
        let (ctl_share, ctl_changes) = {
            let mut c = Host::open(config(&control.0, false, false), |_, _| {}).expect("the control");
            let r = biome_stats(&mut c.server.world);
            c.shutdown();
            r
        };
        eprintln!("extreme hills share {share:.3} (vanilla {ctl_share:.3}); biome changes {changes:.3} (vanilla {ctl_changes:.3})");
        assert!(share > ctl_share * 1.8 && share > 0.2, "Extreme Hills is much more common: {share:.3} vs {ctl_share:.3}");
        assert!(changes < ctl_changes * 0.9, "the biomes are wider: {changes:.3} vs {ctl_changes:.3}");
        // a NEW chunk far away carries the pack's stamp; the one next to the explored area is blended; the explored ones stay unstamped
        host.server.world.load_chunk(1250, 1250);
        assert_eq!(host.server.world.chunk(1250, 1250).unwrap().gen_stamp.clone().map(|s| s.config), Some(extreme_hills_x4().content_hash()));
        host.server.world.load_chunk(ex, 0);
        assert!(host.server.world.chunk(ex, 0).unwrap().gen_blended, "blended at the border with the old land");
        host.server.world.load_chunk(0, 0);
        assert!(host.server.world.chunk(0, 0).unwrap().gen_stamp.is_none(), "an old chunk stays as it was");
        host.shutdown();
        drop(host);

        // a restart takes nothing over again and makes no second backup
        let host = Host::open(config(&tmp.0, true, true), |_, _| {}).expect("the world opens again");
        assert_eq!(host.worldgen.as_ref().map(|w| w.stamp.config.clone()), Some(extreme_hills_x4().content_hash()));
        assert_eq!(WorldGenStore::open(&world).unwrap().unwrap().versions().len(), 2);
        assert_eq!(zips(&tmp.0), 1);
    });
}

/// The pack alone (the World Generation switch is off) is enough: a pack's world gen part switches custom world gen on for its world.
#[test]
fn a_pack_with_a_world_gen_part_turns_world_gen_on_for_an_existing_world_but_the_switch_for_content_off_does_not() {
    big(|| {
        let tmp = Temp::new("packonly");
        let world = tmp.0.join("world");
        old_world(&tmp.0);
        mc_content::world::add_pack(&world, &studio_pack(&extreme_hills_x4())).unwrap();
        // content-packs=false and worldgen off: nothing is read, nothing written
        let mut off = Host::open(config(&tmp.0, false, false), |_, _| {}).unwrap();
        assert!(off.worldgen.is_none());
        off.shutdown();
        assert!(!world.join("worldgen").exists() && zips(&tmp.0) == 0);
        // content-packs=true, worldgen off
        let host = Host::open(config(&tmp.0, false, true), |_, _| {}).unwrap();
        assert_eq!(host.worldgen.as_ref().map(|w| w.stamp.config.clone()), Some(extreme_hills_x4().content_hash()));
    });
}

/// World Generation on and no pack: an old world stays as it is (the documented WG-A4 rule; `/worldgen upgrade` is its way in); a pack added later
/// (the Content tab) is taken over at the next start, which also gives the world its folder.
#[test]
fn world_gen_on_without_a_pack_leaves_the_old_world_and_a_later_pack_applies_at_the_next_start() {
    big(|| {
        let tmp = Temp::new("later");
        let world = tmp.0.join("world");
        old_world(&tmp.0);
        let mut host = Host::open(config(&tmp.0, true, true), |_, _| {}).unwrap();
        assert!(host.worldgen.is_none() && !world.join("worldgen").exists());
        host.shutdown();
        drop(host);
        mc_content::world::add_pack(&world, &studio_pack(&extreme_hills_x4())).unwrap();
        let host = Host::open(config(&tmp.0, true, true), |_, _| {}).unwrap();
        assert_eq!(host.worldgen.as_ref().map(|w| w.stamp.config.clone()), Some(extreme_hills_x4().content_hash()));
    });
}

/// A superflat world cannot take custom world gen: the server starts as it always did (vanilla), no crash, no folder, no backup.
#[test]
fn a_superflat_world_stays_vanilla_with_a_pack() {
    big(|| {
        let tmp = Temp::new("flat");
        let world = tmp.0.join("world");
        let flat = |wg, cp| HostConfig { level_type: "flat".into(), ..config(&tmp.0, wg, cp) };
        let mut host = Host::open(flat(false, false), |_, _| {}).unwrap();
        host.shutdown();
        drop(host);
        mc_content::world::add_pack(&world, &studio_pack(&extreme_hills_x4())).unwrap();
        let mut host = Host::open(flat(true, true), |_, _| {}).unwrap();
        assert!(host.worldgen.is_none());
        host.shutdown();
        assert!(!world.join("worldgen").exists() && zips(&tmp.0) == 0);
    });
}

/// Single-player (Edit World > Content Packs, or the Studio's Apply on a world without the folder): the integrated server takes the pack's world
/// gen over at the world's next open, the same way, with the setting off.
#[test]
fn an_existing_singleplayer_world_takes_a_pack_s_world_gen_over_when_it_opens() {
    big(|| {
        let tmp = Temp::new("sp");
        let world = tmp.0.join("world");
        old_world(&tmp.0);
        mc_content::world::add_pack(&world, &studio_pack(&extreme_hills_x4())).unwrap();
        let mut host = Host::open_integrated(config(&tmp.0, false, true), |_, _| {}).expect("the world opens");
        assert_eq!(host.worldgen.as_ref().map(|w| w.stamp.config.clone()), Some(extreme_hills_x4().content_hash()));
        assert_eq!(zips(&tmp.0), 1, "a backup was made first");
        host.server.world.load_chunk(1250, 1250);
        assert_eq!(host.server.world.chunk(1250, 1250).unwrap().gen_stamp.clone().map(|s| s.config), Some(extreme_hills_x4().content_hash()));
        host.shutdown();
    });
}
