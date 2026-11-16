//! The user's report (2026-11-04, a dedicated server run through the Server Manager): an existing world made deep & tall, a content pack with a custom
//! Deep (caves, stone mix, a deep band biome) added to its `content/` folder; underground (below the bedrock) it was the default deep, not the pack's.
//! The Deep of chunks that existed before the pack (and before the upgrade) must come from the active pack config; so must fresh chunks.

use mc_content::{ContentPack, Meta};
use mc_core::gen_config::BaseKind;
use mc_core::world::World;
use mc_core::worldgen_ext::WorldgenConfig;
use mc_server::host::{Host, HostConfig};
use mc_worldgen_config::{ExtraCarver, ExtraKind, GenConfig, StoneMix, WorldBounds};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The block the pack's stone mix puts in the Deep (an emerald block: nothing else makes it there).
const MARK: i32 = 133;

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Temp {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("mc-pd-{tag}-{}-{n}", std::process::id()));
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
        worldgen_bounds: None,
        content_packs: true,
        clock_seed: Some(7),
        ..HostConfig::integrated(dir.join("world"), "pd", 0, 0, dir.to_path_buf())
    }
}

/// A Deep nobody mistakes for the default one: big open caverns everywhere and emerald blotches in the stone.
fn pack_config() -> WorldgenConfig {
    let mut gen = GenConfig::vanilla(BaseKind::VanillaDefault);
    let mut cav = ExtraCarver::new(ExtraKind::Caverns, true);
    cav.frequency = 3.0;
    cav.size = 26.0;
    gen.deep.carvers.extra = vec![cav];
    gen.deep.stone_mix = vec![StoneMix::new(MARK, 0.5, 16.0, -126, -12)];
    WorldgenConfig::new("a distinctive deep", BaseKind::VanillaDefault, gen)
}

fn pack_bytes(cfg: &WorldgenConfig) -> Vec<u8> {
    let meta = Meta { name: "gib deep".into(), ..Meta::default() };
    ContentPack::build(&meta, "World Studio test", Some(cfg), BTreeMap::new()).unwrap().to_bytes().unwrap()
}

/// (marker blocks, air blocks) in the Deep of chunk (cx, cz), y -120 ..= -8.
fn deep_counts(w: &mut World, cx: i32, cz: i32) -> (usize, usize) {
    w.load_chunk(cx, cz);
    let (mut mark, mut air) = (0, 0);
    for x in 0..16 {
        for z in 0..16 {
            for y in -120..=-8 {
                match w.get_block(cx * 16 + x, y, cz * 16 + z) {
                    MARK => mark += 1,
                    0 => air += 1,
                    _ => {}
                }
            }
        }
    }
    (mark, air)
}

/// An existing vanilla server world with some chunks, closed; then upgraded to deep & tall the way the Server Manager does it.
fn old_deep_world(tmp: &Path) {
    let mut host = Host::open(config(tmp, false), |_, _| {}).expect("the old world");
    for cx in -2..=2 {
        for cz in -2..=2 {
            host.server.world.load_chunk(cx, cz);
        }
    }
    host.shutdown();
    drop(host);
    let opts = mc_core::worldgen_upgrade::UpgradeOptions { deep_biome: true, ..Default::default() };
    mc_core::worldgen_upgrade::upgrade_world(&tmp.join("world"), &opts).expect("the upgrade");
}

#[test]
fn the_deep_of_chunks_that_existed_before_the_pack_comes_from_the_pack() {
    big(|| {
        let tmp = Temp::new("old");
        old_deep_world(&tmp.0);
        let world = tmp.0.join("world");
        mc_content::world::add_pack(&world, &pack_bytes(&pack_config())).unwrap();
        let mut host = Host::open(config(&tmp.0, false), |_, _| {}).expect("the world opens");
        assert_eq!(host.server.world.bounds(), WorldBounds::TALL);
        let setup = host.worldgen.as_ref().expect("worldgen is on");
        assert_eq!(setup.stamp.config, pack_config().content_hash(), "the pack's config is the active one");
        // a fresh chunk far away
        let (fresh_mark, fresh_air) = deep_counts(&mut host.server.world, 900, 900);
        // a chunk that existed before the pack and before the upgrade
        let (old_mark, old_air) = deep_counts(&mut host.server.world, 0, 0);
        eprintln!("fresh: marker {fresh_mark} air {fresh_air}; old: marker {old_mark} air {old_air}");
        assert!(fresh_mark > 1000, "a new chunk has the pack's Deep");
        assert!(old_mark > 1000, "an old chunk's new Deep part has the pack's Deep too (marker blocks: {old_mark})");
        assert!(old_air > 2000, "and its caverns (air: {old_air})");
        // a restart changes nothing: the same Deep again
        host.shutdown();
        drop(host);
        let mut host = Host::open(config(&tmp.0, false), |_, _| {}).expect("the world opens again");
        assert_eq!(deep_counts(&mut host.server.world, 0, 0), (old_mark, old_air));
        assert_eq!(deep_counts(&mut host.server.world, 900, 900), (fresh_mark, fresh_air));
        host.shutdown();
    });
}

/// The pack's vertical biomes (a `below 0` rule and a deep carver that names a band biome) reach the Deep of the old chunks too.
#[test]
fn the_deep_biomes_of_chunks_that_existed_before_the_pack_come_from_the_pack() {
    big(|| {
        let tmp = Temp::new("cells");
        old_deep_world(&tmp.0);
        let world = tmp.0.join("world");
        let mut cfg = pack_config();
        assert!(cfg.gen.ensure_deep_biome(), "the rule below 0 is added");
        let id = cfg.gen.band_biome_named("the_deep").expect("the biome").id;
        mc_content::world::add_pack(&world, &pack_bytes(&cfg)).unwrap();
        let mut host = Host::open(config(&tmp.0, false), |_, _| {}).expect("the world opens");
        let w = &mut host.server.world;
        for (cx, cz) in [(900, 900), (0, 0), (-2, 2)] {
            w.load_chunk(cx, cz);
            let (x, z) = (cx * 16 + 5, cz * 16 + 9);
            assert_eq!(w.band_id_at(x, -60, z), Some(id as u8), "chunk {cx},{cz}: the Deep biome at y -60");
            assert_eq!(w.band_id_at(x, 70, z), None, "and none above the bedrock");
        }
        host.shutdown();
    });
}

/// A pack that changes the surface too (Extreme Hills four times as common and wide), with the distinctive Deep.
fn surface_and_deep_config() -> WorldgenConfig {
    let mut cfg = pack_config();
    for (b, w) in cfg.gen.layers.biome_table.iter_mut() {
        if *b == mc_core::biome_layer::biome::EXTREME_HILLS {
            *w = 4.0;
        }
    }
    cfg.gen.layers.zoom_count += 2;
    WorldgenConfig::new("hills and a deep", BaseKind::VanillaDefault, cfg.gen)
}

/// Chunk blending with a pack added to a deep & tall world (user 2026-11-04: "chunk blending isn't working on my latest content pack"): adding the
/// pack makes a new config version with a frontier of the chunks that exist, the border chunks blend, and a lost frontier is reported and re-taken.
#[test]
fn a_pack_added_to_a_deep_world_blends_new_chunks_into_the_old_ones_and_a_lost_frontier_is_named() {
    big(|| {
        let tmp = Temp::new("blend");
        old_deep_world(&tmp.0);
        let world = tmp.0.join("world");
        let cfg = surface_and_deep_config();
        mc_content::world::add_pack(&world, &pack_bytes(&cfg)).unwrap();
        let mut host = Host::open(config(&tmp.0, false), |_, _| {}).expect("the world opens");
        let setup = host.worldgen.as_ref().expect("worldgen is on");
        assert_eq!(setup.stamp.config, cfg.content_hash());
        assert!(setup.blend.is_some(), "the active version has a frontier, so the generator blends");
        let status = mc_content::world::blend_status(&world).expect("a worldgen folder");
        let n = match status.state {
            mc_worldgen_config::BlendState::On { chunks } => chunks,
            other => panic!("{other:?}"),
        };
        assert!(n >= 25, "the explored chunks are on the frontier: {n}");
        // the border chunk blends; a far one is plain pack terrain; both are stamped with the pack
        host.server.world.load_chunk(3, 0);
        let c = host.server.world.chunk(3, 0).unwrap();
        assert!(c.gen_blended && c.gen_stamp.as_ref().map(|s| s.config.clone()) == Some(cfg.content_hash()), "the border chunk is blended");
        host.server.world.load_chunk(900, 900);
        assert!(!host.server.world.chunk(900, 900).unwrap().gen_blended);
        host.shutdown();
        drop(host);

        // the frontier file is lost: the next start says so (status) and blends nothing; the re-take brings it back
        let store = mc_worldgen_config::WorldGenStore::open(&world).unwrap().unwrap();
        std::fs::remove_file(store.frontier_path(store.active_number())).unwrap();
        drop(store);
        let off = mc_content::world::blend_status(&world).unwrap();
        assert_eq!(off.state, mc_worldgen_config::BlendState::NoFrontier);
        assert!(off.line().contains("off (no frontier for version"), "{}", off.line());
        let text = mc_content::world::retake_frontier(&world).unwrap();
        assert!(text.starts_with("Blending: on ("), "{text}");
        let mut host = Host::open(config(&tmp.0, false), |_, _| {}).expect("the world opens again");
        assert!(host.worldgen.as_ref().unwrap().blend.is_some());
        host.server.world.load_chunk(-3, 0);
        assert!(host.server.world.chunk(-3, 0).unwrap().gen_blended);
        host.shutdown();
    });
}

/// The Server Manager's upgrade (deep biome on) on a world that already runs a pack must not put the level type's vanilla config in its place.
#[test]
fn the_deep_and_tall_upgrade_keeps_the_pack_a_world_already_runs() {
    big(|| {
        let tmp = Temp::new("keep");
        let world = tmp.0.join("world");
        {
            let mut host = Host::open(config(&tmp.0, false), |_, _| {}).expect("the old world");
            host.server.world.load_chunk(0, 0);
            host.shutdown();
        }
        mc_content::world::add_pack(&world, &pack_bytes(&pack_config())).unwrap();
        Host::open(config(&tmp.0, false), |_, _| {}).expect("the first start applies the pack").shutdown();
        let opts = mc_core::worldgen_upgrade::UpgradeOptions { deep_biome: true, ..Default::default() };
        mc_core::worldgen_upgrade::upgrade_world(&world, &opts).expect("the upgrade");
        let mut host = Host::open(config(&tmp.0, false), |_, _| {}).expect("the deep world opens");
        assert_eq!(host.worldgen.as_ref().map(|w| w.stamp.config.clone()), Some(pack_config().content_hash()), "the pack is still the active config");
        let (mark, air) = deep_counts(&mut host.server.world, 0, 0);
        assert!(mark > 100 && air > 2000, "marker {mark}, air {air}");
        host.shutdown();
    });
}

/// The other order: the pack first (the world is still vanilla height), the deep & tall upgrade after. The old chunks were made by the pack's version,
/// so their Deep is the pack's too.
#[test]
fn a_pack_first_and_the_upgrade_after_gives_the_pack_s_deep() {
    big(|| {
        let tmp = Temp::new("order");
        let world = tmp.0.join("world");
        {
            let mut host = Host::open(config(&tmp.0, false), |_, _| {}).expect("the old world");
            host.server.world.load_chunk(0, 0);
            host.shutdown();
        }
        mc_content::world::add_pack(&world, &pack_bytes(&pack_config())).unwrap();
        {
            // the first start with the pack turns custom world gen on at the world's height and applies the pack
            let mut host = Host::open(config(&tmp.0, false), |_, _| {}).expect("the world opens");
            assert_eq!(host.worldgen.as_ref().map(|w| w.stamp.config.clone()), Some(pack_config().content_hash()));
            host.server.world.load_chunk(1, 1);
            host.shutdown();
        }
        mc_core::worldgen_upgrade::upgrade_world(&world, &mc_core::worldgen_upgrade::UpgradeOptions::default()).expect("the upgrade");
        let mut host = Host::open(config(&tmp.0, false), |_, _| {}).expect("the deep world opens");
        assert_eq!(host.server.world.bounds(), WorldBounds::TALL);
        let (mark, air) = deep_counts(&mut host.server.world, 0, 0);
        assert!(mark > 100 && air > 2000, "marker {mark}, air {air}");
        let (mark, air) = deep_counts(&mut host.server.world, 1, 1);
        assert!(mark > 100 && air > 2000, "marker {mark}, air {air}");
        host.shutdown();
    });
}

// ------------------------------------------------------------------------------------------------------------------------------ PACK-AUTO-FRONTIER

fn named_pack_bytes(name: &str, cfg: &WorldgenConfig) -> Vec<u8> {
    let meta = Meta { name: name.into(), ..Meta::default() };
    ContentPack::build(&meta, "World Studio test", Some(cfg), BTreeMap::new()).unwrap().to_bytes().unwrap()
}

/// Another pack config: a much hillier surface than `surface_and_deep_config`.
fn other_config() -> WorldgenConfig {
    let mut cfg = surface_and_deep_config();
    cfg.gen.layers.zoom_count += 1;
    WorldgenConfig::new("hillier", BaseKind::VanillaDefault, cfg.gen)
}

fn blend_chunks(world: &Path) -> usize {
    match mc_content::world::blend_status(world).expect("a worldgen folder").state {
        mc_worldgen_config::BlendState::On { chunks } => chunks,
        other => panic!("blending should be on: {other:?}"),
    }
}

/// Open the world, explore a square of chunks around (ox, 0), close it.
fn explore(tmp: &Path, ox: i32) {
    let mut host = Host::open(config(tmp, false), |_, _| {}).expect("the world opens");
    for cx in ox - 2..=ox + 2 {
        for cz in -2..=2 {
            host.server.world.load_chunk(cx, cz);
        }
    }
    host.shutdown();
}

/// The user's wish (2026-11-14): change packs over time and have it all blend, with no manual "re-take the frontier". Each start with a changed
/// pack takes the frontier of the new version from the chunks the world has by then: A (first pack) -> B (later pack wins) -> B disabled, A again.
#[test]
fn swapping_packs_over_time_takes_a_frontier_at_every_start() {
    big(|| {
        let tmp = Temp::new("swap");
        old_deep_world(&tmp.0);
        let world = tmp.0.join("world");
        let (cfg_a, cfg_b) = (surface_and_deep_config(), other_config());
        assert_ne!(cfg_a.content_hash(), cfg_b.content_hash());

        // pack A at the start: new version, frontier = the old world, new chunks beside it blend
        let a = mc_content::world::add_pack(&world, &named_pack_bytes("pack a", &cfg_a)).unwrap();
        let mut host = Host::open(config(&tmp.0, false), |_, _| {}).expect("the world opens with pack A");
        assert_eq!(host.worldgen.as_ref().unwrap().stamp.config, cfg_a.content_hash());
        let n_a = blend_chunks(&world);
        assert!(n_a >= 25, "{n_a}");
        host.server.world.load_chunk(3, 0);
        assert!(host.server.world.chunk(3, 0).unwrap().gen_blended, "the chunk next to the old terrain blends");
        host.shutdown();
        drop(host);

        // the player explores on: more chunks exist now (all made by A)
        explore(&tmp.0, 12);

        // pack B joins; the later pack wins. The frontier of B holds everything that exists now, including A's chunks
        let b = mc_content::world::add_pack(&world, &named_pack_bytes("pack b", &cfg_b)).unwrap();
        let mut host = Host::open(config(&tmp.0, false), |_, _| {}).expect("the world opens with pack B");
        assert_eq!(host.worldgen.as_ref().unwrap().stamp.config, cfg_b.content_hash());
        let n_b = blend_chunks(&world);
        assert!(n_b > n_a, "B's frontier has A's chunks too: {n_b} > {n_a}");
        assert!(host.worldgen.as_ref().unwrap().blend.is_some());
        host.server.world.load_chunk(15, 0);
        let c = host.server.world.chunk(15, 0).unwrap();
        assert!(c.gen_blended && c.gen_stamp.as_ref().map(|s| s.config.clone()) == Some(cfg_b.content_hash()), "next to A's chunks B blends");
        host.shutdown();
        drop(host);
        explore(&tmp.0, -12);

        // B is disabled: A is the world gen source again (the same version as before), with a NEW frontier of what exists now
        mc_content::world::set_enabled(&world, &b.file, false).unwrap();
        let mut host = Host::open(config(&tmp.0, false), |_, _| {}).expect("the world opens with pack A again");
        assert_eq!(host.worldgen.as_ref().unwrap().stamp.config, cfg_a.content_hash());
        let n_a2 = blend_chunks(&world);
        assert!(n_a2 > n_b, "A's second frontier has everything that exists now: {n_a2} > {n_b}");
        assert!(host.worldgen.as_ref().unwrap().blend.is_some());
        host.server.world.load_chunk(-15, 0);
        assert!(host.server.world.chunk(-15, 0).unwrap().gen_blended, "next to the chunks made while B was active");
        host.shutdown();
        drop(host);
        let _ = a;

        // a restart with nothing changed keeps the frontier of that start (no new snapshot, no change)
        let mut host = Host::open(config(&tmp.0, false), |_, _| {}).expect("the world opens again");
        assert_eq!(blend_chunks(&world), n_a2);
        host.shutdown();
    });
}

/// How many blocks of `id` the Deep of chunk (cx, cz) holds, y -120 ..= -8.
fn deep_block_count(w: &mut World, cx: i32, cz: i32, id: i32) -> usize {
    w.load_chunk(cx, cz);
    let mut n = 0;
    for x in 0..16 {
        for z in 0..16 {
            for y in -120..=-8 {
                n += (w.get_block(cx * 16 + x, y, cz * 16 + z) == id) as usize;
            }
        }
    }
    n
}

/// AUDIT-1115 #5a: the Deep of an old (unstamped) chunk is pinned to the config that was active when the chunk was first loaded, saved with the
/// chunk; a later pack swap does not re-roll it under the old world. New chunks use the new pack's Deep.
#[test]
fn a_pack_swap_leaves_the_deep_of_an_old_chunk_as_it_was() {
    big(|| {
        let tmp = Temp::new("pin");
        old_deep_world(&tmp.0);
        let world = tmp.0.join("world");
        mc_content::world::add_pack(&world, &named_pack_bytes("pack a", &pack_config())).unwrap();
        let mut host = Host::open(config(&tmp.0, false), |_, _| {}).expect("the world opens with pack A");
        assert_eq!(host.worldgen.as_ref().unwrap().stamp.config, pack_config().content_hash());
        let a = deep_counts(&mut host.server.world, 0, 0);
        assert!(a.0 > 1000 && a.1 > 2000, "pack A's Deep (emerald, caverns): {a:?}");
        assert_eq!(host.server.world.chunk(0, 0).unwrap().deep_cfg.as_deref(), Some(pack_config().content_hash().as_str()), "pinned at the first load");
        host.shutdown();
        drop(host);

        // pack B: another Deep (diamond blocks, no caverns); the later pack wins
        let mut gen = GenConfig::vanilla(BaseKind::VanillaDefault);
        gen.deep.stone_mix = vec![StoneMix::new(57, 0.5, 16.0, -126, -12)];
        let cfg_b = WorldgenConfig::new("another deep", BaseKind::VanillaDefault, gen);
        mc_content::world::add_pack(&world, &named_pack_bytes("pack b", &cfg_b)).unwrap();
        let mut host = Host::open(config(&tmp.0, false), |_, _| {}).expect("the world opens with pack B");
        assert_eq!(host.worldgen.as_ref().unwrap().stamp.config, cfg_b.content_hash());
        assert_eq!(deep_counts(&mut host.server.world, 0, 0), a, "the old chunk's Deep is still pack A's");
        assert_eq!(deep_block_count(&mut host.server.world, 0, 0, 57), 0);
        // a new chunk has pack B's
        let fresh = (deep_counts(&mut host.server.world, 900, 900), deep_block_count(&mut host.server.world, 900, 900, 57));
        assert_eq!(fresh.0 .0, 0, "no emerald in a new chunk");
        assert!(fresh.1 > 1000, "pack B's diamond blocks in a new chunk: {}", fresh.1);
        host.shutdown();
    });
}
