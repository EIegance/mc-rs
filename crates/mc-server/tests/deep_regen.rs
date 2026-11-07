//! DEEP-MCA-REGEN (user 2026-11-06, first Deep expedition): chunks deleted from the region files with an outside tool (MCA Selector) are made again
//! by the game when they load, and the made-again chunks must have the Deep below the bedrock like any new chunk, while the Deep of the chunks
//! around them stays as it was.

use mc_content::{ContentPack, Meta};
use mc_core::gen_config::BaseKind;
use mc_core::world::World;
use mc_core::worldgen_ext::WorldgenConfig;
use mc_server::host::{Host, HostConfig};
use mc_worldgen_config::{ExtraCarver, ExtraKind, GenConfig, StoneMix, WorldBounds};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Temp {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("mc-dr-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn big(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap();
}

fn config(dir: &Path, worldgen: bool) -> HostConfig {
    HostConfig {
        seed: 4242,
        generate_structures: false,
        worldgen: worldgen.then(|| "vanilla".to_string()),
        worldgen_bounds: worldgen.then_some(WorldBounds::TALL),
        content_packs: true,
        clock_seed: Some(7),
        ..HostConfig::integrated(dir.join("world"), "dr", 0, 0, dir.to_path_buf())
    }
}

/// (solid blocks, all blocks) of the Deep of chunk (cx, cz), y -120 ..= -8.
fn deep_solid(w: &mut World, cx: i32, cz: i32) -> usize {
    w.load_chunk(cx, cz);
    let mut solid = 0;
    for x in 0..16 {
        for z in 0..16 {
            for y in -120..=-8 {
                if w.get_block(cx * 16 + x, y, cz * 16 + z) != 0 {
                    solid += 1;
                }
            }
        }
    }
    solid
}

/// What MCA Selector's "delete chunks" does to a region file: the chunk's location and timestamp entries are zeroed.
fn delete_chunk(world: &Path, cx: i32, cz: i32) {
    let path = world.join("region").join(format!("r.{}.{}.mca", cx >> 5, cz >> 5));
    let mut bytes = std::fs::read(&path).expect("the region file");
    let i = ((cx & 31) + (cz & 31) * 32) as usize * 4;
    assert!(bytes[i..i + 4] != [0; 4], "the chunk {cx},{cz} was saved");
    bytes[i..i + 4].fill(0);
    bytes[4096 + i..4096 + i + 4].fill(0);
    std::fs::write(&path, bytes).unwrap();
}

fn run(tag: &str, old_world: bool, whole_region: bool) {
    let tmp = Temp::new(tag);
    let world = tmp.0.join("world");
    let cfg = |dir: &Path| config(dir, !old_world);
    {
        let mut host = Host::open(cfg(&tmp.0), |_, _| {}).expect("the world");
        for cx in -2..=2 {
            for cz in -2..=2 {
                host.server.world.load_chunk(cx, cz);
            }
        }
        host.shutdown();
    }
    if old_world {
        let opts = mc_core::worldgen_upgrade::UpgradeOptions { deep_biome: true, ..Default::default() };
        mc_core::worldgen_upgrade::upgrade_world(&world, &opts).expect("the upgrade");
    }
    // the world as it is (a deep & tall world; the old one after its upgrade)
    let mut before = Vec::new();
    {
        let mut host = Host::open(config(&tmp.0, true), |_, _| {}).expect("the world opens");
        assert_eq!(host.server.world.bounds(), WorldBounds::TALL);
        for cx in -2..=2 {
            for cz in -2..=2 {
                before.push(deep_solid(&mut host.server.world, cx, cz));
            }
        }
        // (the chunks are saved: the deep band of a chunk nobody dug in costs nothing on disk)
        host.shutdown();
    }
    eprintln!("{tag}: deep solid blocks per chunk before: {before:?}");
    assert!(before.iter().all(|&n| n > 10_000), "every chunk has a Deep: {before:?}");
    // (MCA Selector removes a region file that is left without chunks)
    let gone: Vec<(i32, i32)> = if whole_region { (0..=2).flat_map(|x| (0..=2).map(move |z| (x, z))).collect() } else { vec![(0, 0), (1, 1), (-1, -2), (-2, 2)] };
    if whole_region {
        std::fs::remove_file(world.join("region").join("r.0.0.mca")).expect("the region file");
    } else {
        for &(cx, cz) in &gone {
            delete_chunk(&world, cx, cz);
        }
    }
    let mut host = Host::open(config(&tmp.0, true), |_, _| {}).expect("the world opens after the deletion");
    for cx in -2..=2 {
        for cz in -2..=2 {
            let now = deep_solid(&mut host.server.world, cx, cz);
            let was = before[((cx + 2) * 5 + (cz + 2)) as usize];
            if gone.contains(&(cx, cz)) {
                assert!(now > 10_000, "{tag}: the regenerated chunk {cx},{cz} has a Deep ({now} solid blocks; before {was})");
                let cell = host.server.world.chunk(cx, cz).and_then(|c| c.biome3d.as_ref()).and_then(|b| b.get(8, -20, 8));
                assert!(cell.is_some(), "{tag}: the regenerated chunk {cx},{cz} has the vertical biome of the Deep");
                assert_eq!(now, was, "{tag}: and the same Deep the chunk had (the Deep is a function of the seed and the config)");
            } else {
                assert_eq!(now, was, "{tag}: the Deep of the untouched chunk {cx},{cz} is unchanged");
            }
        }
    }
    host.shutdown();
    // and saved again: the regenerated chunks load with the same Deep next time
    let mut host = Host::open(config(&tmp.0, true), |_, _| {}).expect("the world opens once more");
    for cx in -2..=2 {
        for cz in -2..=2 {
            assert_eq!(deep_solid(&mut host.server.world, cx, cz), before[((cx + 2) * 5 + (cz + 2)) as usize], "{tag}: chunk {cx},{cz} after a second restart");
        }
    }
    host.shutdown();
}

#[test]
fn chunks_deleted_from_a_deep_world_come_back_with_the_deep() {
    big(|| run("deep", false, false));
}

#[test]
fn a_deleted_region_file_comes_back_with_the_deep() {
    big(|| run("region", false, true));
}

#[test]
fn chunks_deleted_from_an_upgraded_world_come_back_with_the_deep() {
    big(|| run("upgraded", true, false));
}

/// The block the pack's stone mix puts in the Deep (an emerald block: nothing else makes it there).
const MARK: i32 = 133;

/// A Deep nobody mistakes for the default one: big open caverns everywhere and emerald blotches in the stone.
fn pack_bytes() -> Vec<u8> {
    let mut gen = GenConfig::vanilla(BaseKind::VanillaDefault);
    let mut cav = ExtraCarver::new(ExtraKind::Caverns, true);
    cav.frequency = 3.0;
    cav.size = 26.0;
    gen.deep.carvers.extra = vec![cav];
    gen.deep.stone_mix = vec![StoneMix::new(MARK, 0.5, 16.0, -126, -12)];
    let cfg = WorldgenConfig::new("a distinctive deep", BaseKind::VanillaDefault, gen);
    let meta = Meta { name: "gib deep".into(), ..Meta::default() };
    ContentPack::build(&meta, "World Studio test", Some(&cfg), BTreeMap::new()).unwrap().to_bytes().unwrap()
}

fn marks(w: &mut World, cx: i32, cz: i32) -> usize {
    w.load_chunk(cx, cz);
    let mut n = 0;
    for x in 0..16 {
        for z in 0..16 {
            for y in -120..=-8 {
                n += usize::from(w.get_block(cx * 16 + x, y, cz * 16 + z) == MARK);
            }
        }
    }
    n
}

/// The user's world: made deep & tall after it existed, a content pack with its own Deep added, chunks of both kinds (before and after the pack)
/// on disk; then chunks deleted, the ones of the old land and the ones the pack made.
#[test]
fn chunks_deleted_from_a_world_with_a_pack_come_back_with_the_packs_deep() {
    big(|| {
        let tmp = Temp::new("pack");
        let world = tmp.0.join("world");
        {
            let mut host = Host::open(config(&tmp.0, false), |_, _| {}).expect("the old world");
            for cx in -2..=2 {
                for cz in -2..=2 {
                    host.server.world.load_chunk(cx, cz);
                }
            }
            host.shutdown();
        }
        let opts = mc_core::worldgen_upgrade::UpgradeOptions { deep_biome: true, ..Default::default() };
        mc_core::worldgen_upgrade::upgrade_world(&world, &opts).expect("the upgrade");
        mc_content::world::add_pack(&world, &pack_bytes()).unwrap();
        let open = || Host::open(HostConfig { worldgen: None, ..config(&tmp.0, false) }, |_, _| {}).expect("the world opens");
        let mut before = Vec::new();
        {
            let mut host = open();
            // (new chunks of the pack's, next to the old land)
            for cx in -4..=4 {
                for cz in -4..=4 {
                    before.push(((cx, cz), marks(&mut host.server.world, cx, cz)));
                }
            }
            host.shutdown();
        }
        eprintln!("pack: marker blocks before: {before:?}");
        assert!(before.iter().all(|(_, n)| *n > 100), "every chunk has the pack's Deep: {before:?}");
        let gone = [(0, 0), (1, 1), (-3, -3), (4, -4), (-2, 2)];
        for &(cx, cz) in &gone {
            delete_chunk(&world, cx, cz);
        }
        let mut host = open();
        for &((cx, cz), was) in &before {
            let now = marks(&mut host.server.world, cx, cz);
            if gone.contains(&(cx, cz)) {
                assert!(now > 100, "the regenerated chunk {cx},{cz} has the pack's Deep ({now} marker blocks; before {was})");
            } else {
                assert_eq!(now, was, "the untouched chunk {cx},{cz} keeps its Deep");
            }
        }
        host.shutdown();
    });
}
