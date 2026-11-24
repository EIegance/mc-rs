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
        // (AUDIT-1115 #7: a new world with a pack has nothing older to blend with: not a problem to report)
        let status = host.worldgen.as_ref().unwrap().store.blend_status();
        assert!(status.is_fine(), "{}", status.line());
        host.save(true);
    }
    let versions = |w: &Path| mc_worldgen_config::WorldGenStore::open(w).unwrap().unwrap().versions().len();
    assert_eq!(versions(&world), 2, "the vanilla first version and the pack's");
    // a restart does not add it again
    let host = open(&tmp.0, true);
    assert_eq!(versions(&world), 2);
    assert_eq!(host.worldgen.as_ref().map(|w| w.stamp.config.clone()), Some(rare));
}

/// AUDIT-1115 #4: removing the pack that won, or updating a pack in something other than its world gen, never makes an older config the active
/// one again at the next start.
#[test]
fn removing_or_updating_a_pack_does_not_reactivate_an_old_world_gen() {
    let tmp = Temp::new("reactivate");
    let world = tmp.0.join("world");
    mc_content::world::add_pack(&world, &pack("Dig", Some("rare-diamonds"))).unwrap();
    let hills = mc_content::world::add_pack(&world, &pack("Hills", Some("more-mountains"))).unwrap().file;
    let hills_hash = mc_worldgen_config::preset("more-mountains").unwrap().content_hash();
    let versions = |w: &Path| mc_worldgen_config::WorldGenStore::open(w).unwrap().unwrap().versions().len();
    let active = |h: &Host| h.worldgen.as_ref().map(|w| w.stamp.config.clone());
    {
        let mut host = open(&tmp.0, true);
        assert_eq!(active(&host), Some(hills_hash.clone()), "the later pack's world gen wins");
        // (b) the same pack again with other entities: its world gen is unchanged and stays what it is
        let meta = Meta { name: "Hills".into(), ..Meta::default() };
        let extra = BTreeMap::from([("entities/y.json".to_string(), b"{}".to_vec())]);
        let cfg = mc_worldgen_config::preset("more-mountains").unwrap();
        let bytes = ContentPack::build(&meta, "test", Some(&cfg), extra).unwrap().to_bytes().unwrap();
        let r = host.publish_content(&bytes).unwrap();
        assert!(r.report.replaced && r.worldgen_applied.is_none(), "{r:?}");
        // (a) the pack that won is removed: nothing changes live, and nothing at the restart either
        host.remove_content(&hills).unwrap();
        assert_eq!(active(&host), Some(hills_hash.clone()));
        host.save(true);
    }
    let host = open(&tmp.0, true);
    assert_eq!(active(&host), Some(hills_hash), "the removed pack's config is still the active one, the first pack's is not taken again");
    assert_eq!(versions(&world), 2, "vanilla and the winning pack's: no third version");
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

/// A pack of `files` entity files of 60000 bytes each that do not compress much (JSON strings of pseudo-random printable characters).
fn big_pack(name: &str, files: usize) -> Vec<u8> {
    let mut x: u64 = 0x9E37_79B9_7F4A_7C15 ^ name.len() as u64;
    let mut extra = BTreeMap::new();
    for f in 0..files {
        let mut pad = String::with_capacity(60_000);
        for _ in 0..59_980 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let c = (b'#' + (x % 88) as u8) as char;
            pad.push(if c == '\\' { 'x' } else { c });
        }
        extra.insert(format!("entities/f{f}.json"), format!("{{\"pad\":\"{pad}\"}}").into_bytes());
    }
    ContentPack::build(&Meta { name: name.into(), ..Meta::default() }, "test", None, extra).unwrap().to_bytes().unwrap()
}

/// ATM-6: a publish that makes the offer too big (over 32 MiB) keeps the previous offer for the clients and says so in the reply.
#[test]
fn a_publish_over_the_offer_limit_keeps_the_previous_offer_and_says_so() {
    let tmp = Temp::new("toobig");
    let world = tmp.0.join("world");
    mc_content::world::add_pack(&world, &pack("First", None)).unwrap();
    let mut host = open(&tmp.0, true);
    assert_eq!(host.server.net().content_offer.as_ref().map(|o| o.items.len()), Some(1));
    mc_content::world::add_pack(&world, &big_pack("Big one", 600)).unwrap();
    let r = host.publish_content(&big_pack("Big two", 600)).unwrap();
    assert!(r.notes.iter().any(|n| n.contains("not offered to clients") && n.contains("at most")), "{:?}", r.notes);
    assert_eq!(host.server.net().content_offer.as_ref().map(|o| o.items.len()), Some(1), "the previous offer stays");
}

/// ST-4: a world whose pack holds a standalone structure makes starts of it (the spawn area of a new world has some), saves them, and a restart
/// reads them back bound to the structure; with the setting off the world has none.
#[test]
fn a_world_with_a_structure_pack_makes_its_starts_and_keeps_them_over_a_restart() {
    use mc_content::structures::{self, Kind, StructureDef};
    use mc_core::schematic::Schematic;
    use mc_core::structure::StartKind;
    let mut def = StructureDef { kind: Kind::Standalone, ..StructureDef::default() };
    def.standalone.spacing = 3;
    def.standalone.separation = 1;
    def.air = structures::Air::Keep;
    let mut s = Schematic::new(3, 3, 3);
    for z in 0..3 {
        for x in 0..3 {
            s.set(x, 0, z, 98, 0);
        }
    }
    let extra = structures::pack_entries("shrine", &def, &s.write()).unwrap();
    let bytes = ContentPack::build(&Meta { name: "Shrines".into(), ..Meta::default() }, "test", None, extra).unwrap().to_bytes().unwrap();
    let cfg = |dir: &Path, on: bool| HostConfig { generate_structures: true, ..config(dir, on) };
    let tmp = Temp::new("structs");
    let world = tmp.0.join("world");
    mc_content::world::add_pack(&world, &bytes).unwrap();
    let count = |h: &Host| h.server.world.source.as_ref().unwrap().structure_starts().iter().filter(|s| s.0 == StartKind::Custom).count();
    let first;
    {
        let mut host = Host::open(cfg(&tmp.0, true), |_, _| {}).unwrap();
        first = count(&host);
        assert!(first > 5, "the spawn area holds many regions of 3 chunks: {first}");
        host.save(true);
    }
    assert!(world.join("data").join("McsCustom.dat").exists(), "the starts are saved");
    let again = Host::open(cfg(&tmp.0, true), |_, _| {}).unwrap();
    assert!(count(&again) >= first, "a restart reads them back");
    drop(again);
    // setting off: the pack is ignored, the saved starts are not read either (the feature does not exist)
    let off = Host::open(cfg(&tmp.0, false), |_, _| {}).unwrap();
    assert_eq!(count(&off), 0);
}

/// ST-5: a world whose pack holds an entity variant summons it, saves it with its tag, and a restart without the pack loads the plain base mob (the
/// tag kept, inert); with the pack back it is the variant again.
#[test]
fn a_summoned_variant_is_saved_and_comes_back_as_the_base_mob_without_its_pack() {
    use mc_content::entities::{self as ce, EntityDef, SpawnRule, SpawnsFile};
    use mc_core::entity::Entity;
    let mut def = EntityDef { name: "Cave Zombie".into(), base: "zombie".into(), scale: 1.5, ..EntityDef::default() };
    def.attributes.health = 2.0;
    let mut extra = ce::pack_entries("cave_zombie", &def, None).unwrap();
    let rules = SpawnsFile { rules: vec![SpawnRule { mob: "cave_zombie".into(), weight: 100, ..SpawnRule::default() }], ..SpawnsFile::default() };
    extra.insert(mc_content::pack::SPAWNS.into(), rules.to_json().into_bytes());
    let bytes = ContentPack::build(&Meta { name: "Deep Mobs".into(), ..Meta::default() }, "test", None, extra).unwrap().to_bytes().unwrap();
    let tmp = Temp::new("variants");
    let world = tmp.0.join("world");
    let report = mc_content::world::add_pack(&world, &bytes).unwrap();
    let variants_in = |h: &Host| -> Vec<(Option<&'static str>, bool, f32)> {
        h.server
            .world
            .entity_map
            .values()
            .filter_map(|e| match e {
                Entity::PathMob(m) if m.living.variant.is_some() => Some((mc_core::world::World::variant_name(&m.living), m.living.variant.as_ref().is_some_and(|t| t.active), m.living.max_health)),
                _ => None,
            })
            .collect()
    };
    {
        let mut host = open(&tmp.0, true);
        assert!(host.server.world.variants.is_some(), "the world has the variant");
        let (sx, sy, sz) = host.server.world.spawn_point;
        host.server.world.summon_variant("deep_mobs:cave_zombie", sx as f64 + 0.5, sy as f64 + 1.0, sz as f64 + 0.5).expect("summoned");
        assert_eq!(variants_in(&host), vec![(Some("Cave Zombie"), true, 40.0)]);
        // (`WorldChunk.shouldSave`: a chunk with a new entity is written once the world time moved on since it was loaded; saved in the very tick it
        // was loaded in, it is not - vanilla's rule, a tick never goes by unnoticed in a running server)
        host.server.world.time += 1;
        host.save(true);
    }
    // a restart with the pack: the same variant, with its numbers
    {
        let host = open(&tmp.0, true);
        assert_eq!(variants_in(&host), vec![(Some("Cave Zombie"), true, 40.0)]);
    }
    // the pack removed: the plain zombie, the tag inert
    mc_content::world::remove_pack(&world, &report.file).unwrap();
    {
        let mut host = open(&tmp.0, true);
        assert!(host.server.world.variants.is_none());
        assert_eq!(variants_in(&host), vec![(None, false, 20.0)]);
        host.save(true);
    }
    // the pack added back: the variant again (the tag was kept)
    mc_content::world::add_pack(&world, &bytes).unwrap();
    let host = open(&tmp.0, true);
    assert_eq!(variants_in(&host), vec![(Some("Cave Zombie"), true, 40.0)]);
    // the setting off: the variant table is not built
    drop(host);
    let off = open(&tmp.0, false);
    assert!(off.server.world.variants.is_none());
}

/// ST-6: loot tables are live. A table that replaces a vanilla one reaches the world at a publish (no restart), and goes away with the pack; the
/// setting off builds none.
#[test]
fn a_live_publish_of_loot_applies_at_once_and_goes_with_the_pack() {
    use mc_content::loot::{self, Entry, LootTable, Num, Pool};
    let tmp = Temp::new("loot");
    let world = tmp.0.join("world");
    mc_content::world::add_pack(&world, &pack("First", None)).unwrap();
    let mut host = open(&tmp.0, true);
    assert!(host.server.world.loot.is_none());
    assert!(host.server.world.loot_table("minecraft:entities/zombie").is_none(), "no pack: the 1.6.4 code");
    let table = LootTable {
        kind: "minecraft:entity".into(),
        replaces: vec!["minecraft:entities/zombie".into()],
        pools: vec![Pool { rolls: Num::Const(1.0), entries: vec![Entry::item("diamond", 1)], ..Pool::default() }],
        ..LootTable::default()
    };
    let extra = loot::pack_entries("rich_zombies", &table).unwrap();
    let bytes = ContentPack::build(&Meta { name: "Rich".into(), ..Meta::default() }, "test", None, extra).unwrap().to_bytes().unwrap();
    let r = host.publish_content(&bytes).unwrap();
    assert!(!r.restart_needed, "loot is live");
    assert!(host.server.world.loot_table("minecraft:entities/zombie").is_some());
    assert!(host.server.world.loot_table("minecraft:entities/pig").is_none(), "only what the pack replaces");
    assert!(host.server.world.loot_lookup("rich:rich_zombies").is_some(), "the full id: pack id and file name");
    assert!(host.server.world.loot_lookup("rich_zombies").is_some(), "a short name that only one table has");
    let file = r.report.file.clone();
    host.remove_content(&file).unwrap();
    assert!(host.server.world.loot_table("minecraft:entities/zombie").is_none());
    // a restart with the pack, and with the setting off
    mc_content::world::add_pack(&world, &bytes).unwrap();
    drop(host);
    assert!(open(&tmp.0, true).server.world.loot_table("minecraft:entities/zombie").is_some());
    assert!(open(&tmp.0, false).server.world.loot_table("minecraft:entities/zombie").is_none());
}
