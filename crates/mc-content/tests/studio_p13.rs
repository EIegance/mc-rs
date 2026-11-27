//! STUDIO-P13 (studio audit 1127, M1 + M3 + S1): an older build reads a pack whose world gen part it cannot read (only that part is lost), an
//! unreadable pack keeps its lock line and stops the world gen switch, and a failed publish takes its pack back out.

use std::collections::BTreeMap;
use std::path::Path;

use mc_content::wire::{self, ClientSession, OfferItem};
use mc_content::world;
use mc_content::{pack, ContentPack, Meta};
use mc_worldgen_config::canonical::sha256_hex;

fn meta(name: &str) -> Meta {
    Meta { name: name.into(), author: "tester".into(), description: "a pack".into(), version: "1".into(), ..Meta::default() }
}

fn entity() -> Vec<u8> {
    br#"{"base":"zombie","scale":1.2}"#.to_vec()
}

fn pack_with(name: &str, preset: Option<&str>) -> ContentPack {
    let cfg = preset.map(|p| mc_worldgen_config::preset(p).expect("a preset"));
    let extra = BTreeMap::from([("entities/cave_zombie.json".to_string(), entity())]);
    ContentPack::build(&meta(name), "test", cfg.as_ref(), extra).unwrap()
}

/// `p` with a key its config does not know (what a newer build writes), the manifest left as it was.
fn with_future_key(p: &ContentPack) -> Vec<u8> {
    let mut p = p.clone();
    let text = String::from_utf8(p.entries["worldgen/config.json"].clone()).unwrap();
    let text = text.replacen('{', "{\n  \"future_key\": 1,", 1);
    p.entries.insert("worldgen/config.json".into(), text.into_bytes());
    p.to_bytes().unwrap()
}

fn tree(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(base, &p, out);
            } else {
                out.insert(p.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/"), std::fs::read(&p).unwrap());
            }
        }
    }
    walk(dir, dir, &mut out);
    out
}

#[test]
fn a_pack_with_an_unknown_world_gen_key_reads_without_its_world_gen() {
    let good = pack_with("Deep Mobs", Some("tall-mountains"));
    let bytes = with_future_key(&good);
    let p = pack::read(&bytes).expect("only the world gen part is lost, not the pack");
    assert!(p.worldgen.is_none() && p.worldgen_unreadable());
    assert!(p.warnings.iter().any(|w| w.contains("world gen part")), "{:?}", p.warnings);
    assert!(p.entries.contains_key("entities/cave_zombie.json"), "the entity is there");
    assert_eq!(p.summary().entities, 1);
    // the raw world gen entries stay, so the pack goes back out as it came in
    assert_eq!(p.to_bytes().unwrap(), bytes);
    // changing the texts keeps the part too
    let again = p.with_meta(&meta("Deep Mobs"), "test").unwrap();
    assert!(again.entries.contains_key("worldgen/config.json") && again.worldgen_unreadable());
    assert_eq!(again.entries["worldgen/config.json"], p.entries["worldgen/config.json"]);
    // laid over by an update that has no world gen: the unreadable part stays
    let update = pack_with("Deep Mobs", None);
    let merged = pack::merge_over(&p, &update, &[]).unwrap();
    assert_eq!(merged.entries["worldgen/config.json"], p.entries["worldgen/config.json"]);
}

fn offer_item(bytes: &[u8], name: &str) -> OfferItem {
    let hex = sha256_hex(bytes);
    let mut sha = [0u8; 32];
    for (i, b) in sha.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap();
    }
    OfferItem { sha, size: bytes.len() as u32, name: name.into() }
}

#[test]
fn a_client_with_one_good_and_one_unreadable_pack_is_ready_and_uses_the_good_one() {
    let dir = tempfile::tempdir().unwrap();
    let good = pack_with("Good", None).to_bytes().unwrap();
    let junk = b"this is not a zip file at all".to_vec();
    let mut client = ClientSession::new(dir.path().join("cache"));
    let replies = client.on_offer(vec![offer_item(&good, "good"), offer_item(&junk, "junk")]).unwrap();
    assert!(matches!(wire::decode(&replies[0]).unwrap(), wire::Message::Need(_)));
    assert!(client.on_chunk(0, 0, &good).unwrap().is_none());
    let ready = client.on_chunk(1, 0, &junk).expect("an unreadable pack does not drop the download").expect("ready after the last pack");
    assert_eq!(wire::decode(&ready).unwrap(), wire::Message::Ready);
    assert!(client.ready_sent && client.is_complete());
    assert_eq!(client.packs().len(), 1);
    assert_eq!(client.notes.len(), 1, "{:?}", client.notes);
    // the one with only a future key in its world gen reads (without that part) and counts as a pack
    let future = with_future_key(&pack_with("Future", Some("tall-mountains")));
    let mut c2 = ClientSession::new(dir.path().join("cache2"));
    c2.on_offer(vec![offer_item(&future, "future")]).unwrap();
    assert!(c2.on_chunk(0, 0, &future).unwrap().is_some());
    assert_eq!(c2.packs().len(), 1);
    assert!(c2.packs()[0].1.entries.contains_key("entities/cave_zombie.json"));
    assert!(c2.notes.is_empty());
}

#[test]
fn every_preset_pack_holds_no_default_key_and_reads_back_equal() {
    for id in mc_worldgen_config::preset_ids() {
        let cfg = mc_worldgen_config::preset(id).unwrap();
        let built = ContentPack::build(&meta("Preset pack"), "test", Some(&cfg), BTreeMap::new()).unwrap_or_else(|e| panic!("{id}: {e}"));
        let back = pack::read(&built.to_bytes().unwrap()).unwrap();
        let part = back.worldgen.as_ref().unwrap_or_else(|| panic!("{id}: the world gen part reads: {:?}", back.warnings));
        assert_eq!(part.config, cfg, "{id}");
        assert!(!back.warnings.iter().any(|w| w.contains("hash")), "{id}: {:?}", back.warnings);
        // what the config holds at its default is not written (an older build need not know the key)
        let text = String::from_utf8(built.entries["worldgen/config.json"].clone()).unwrap();
        assert_eq!(text, cfg.version_file_json(), "{id}");
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        if cfg.gen.deep == mc_worldgen_config::DeepConfig::default() {
            assert!(v.get("deep").is_none(), "{id}: the default deep section is written");
        }
    }
}

// ----------------------------------------------------------------------------------------------------------------------------- M3

#[test]
fn an_unreadable_pack_keeps_its_lock_line_and_no_older_world_gen_takes_over() {
    let dir = tempfile::tempdir().unwrap();
    let w = dir.path();
    world::add_pack(w, &pack_with("Alpha", Some("tall-mountains")).to_bytes().unwrap()).unwrap();
    let b_bytes = pack_with("Beta", Some("more-mountains")).to_bytes().unwrap();
    let b = world::add_pack(w, &b_bytes).unwrap();
    assert!(world::open(w).unwrap().unwrap().worldgen_pending().is_some(), "Beta is the pending world gen");

    // Beta's file is truncated (a rollback, a damaged file)
    let b_path = world::packs_dir(w).join(&b.file);
    std::fs::write(&b_path, &b_bytes[..b_bytes.len() / 2]).unwrap();
    let mut c = world::open(w).unwrap().unwrap();
    assert_eq!(c.packs.len(), 1, "only Alpha reads");
    assert!(c.worldgen_pending().is_none(), "Alpha's older config must not take over by the gap");
    assert!(c.warnings.iter().any(|m| m.contains("not switched")), "{:?}", c.warnings);
    c.save().unwrap();
    let lock = mc_content::lock::Lock::parse(&std::fs::read_to_string(world::lock_path(w)).unwrap()).unwrap();
    assert_eq!(lock.packs.len(), 2, "Beta's line stays");
    let rec = lock.record(&b.file).unwrap();
    assert!(rec.unreadable.is_some() && rec.enabled && rec.id == "beta");
    assert_eq!(rec.sha256, b.sha256);

    // the file is whole again: the line is clean and Beta is the pending world gen as before
    std::fs::write(&b_path, &b_bytes).unwrap();
    let c = world::open(w).unwrap().unwrap();
    assert_eq!(c.packs.len(), 2);
    assert!(c.lock.record(&b.file).unwrap().unreadable.is_none());
    assert_eq!(c.worldgen_pending().unwrap().file, b.file);
}

#[test]
fn a_pack_whose_world_gen_part_does_not_read_blocks_the_switch_too() {
    let dir = tempfile::tempdir().unwrap();
    let w = dir.path();
    world::add_pack(w, &pack_with("Alpha", Some("tall-mountains")).to_bytes().unwrap()).unwrap();
    let future = with_future_key(&pack_with("Beta", Some("more-mountains")));
    world::add_pack(w, &future).unwrap();
    let c = world::open(w).unwrap().unwrap();
    assert_eq!(c.packs.len(), 2, "Beta reads, without its world gen");
    assert!(c.worldgen_blocked() && c.worldgen_pending().is_none());
}

#[test]
fn adding_a_pack_with_the_id_of_an_unreadable_one_replaces_its_file() {
    let dir = tempfile::tempdir().unwrap();
    let w = dir.path();
    world::add_pack(w, &pack_with("Alpha", None).to_bytes().unwrap()).unwrap();
    let b_bytes = pack_with("Beta", None).to_bytes().unwrap();
    let b = world::add_pack(w, &b_bytes).unwrap();
    std::fs::write(world::packs_dir(w).join(&b.file), &b_bytes[..20]).unwrap();
    world::open_and_sync(w).unwrap();
    let again = world::add_pack(w, &pack_with("Beta", None).to_bytes().unwrap()).unwrap();
    assert_eq!(again.file, b.file, "the same file, not a second one");
    assert!(again.replaced);
    let c = world::open(w).unwrap().unwrap();
    assert_eq!(c.packs.len(), 2);
    assert!(c.unreadable.is_empty());
    assert_eq!(std::fs::read_dir(world::packs_dir(w)).unwrap().count(), 2);
}

// ----------------------------------------------------------------------------------------------------------------------------- S1

#[test]
fn undoing_an_add_puts_the_packs_folder_and_the_lock_back_byte_for_byte() {
    let dir = tempfile::tempdir().unwrap();
    let w = dir.path();
    world::add_pack(w, &pack_with("Alpha", Some("tall-mountains")).to_bytes().unwrap()).unwrap();
    let before = tree(&world::folder(w).join("packs"));
    let lock_before = std::fs::read(world::lock_path(w)).unwrap();
    // a new pack
    let r = world::add_pack(w, &pack_with("Beta", None).to_bytes().unwrap()).unwrap();
    world::undo_add(w, &r).unwrap();
    assert_eq!(tree(&world::folder(w).join("packs")), before);
    assert_eq!(std::fs::read(world::lock_path(w)).unwrap(), lock_before);
    // an update of Alpha
    let r = world::add_pack(w, &pack_with("Alpha", None).to_bytes().unwrap()).unwrap();
    assert!(r.replaced);
    world::undo_add(w, &r).unwrap();
    assert_eq!(tree(&world::folder(w).join("packs")), before);
    assert_eq!(std::fs::read(world::lock_path(w)).unwrap(), lock_before);
    // the first pack of a world with no packs: back to none
    let empty = tempfile::tempdir().unwrap();
    let r = world::add_pack(empty.path(), &pack_with("Alpha", None).to_bytes().unwrap()).unwrap();
    assert!(r.backup.is_none());
    world::undo_add(empty.path(), &r).unwrap();
    assert!(tree(&world::folder(empty.path()).join("packs")).is_empty());
    assert!(!world::lock_path(empty.path()).exists());
}
