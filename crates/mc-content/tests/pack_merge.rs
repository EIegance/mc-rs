//! Studio audit 1115: updating a pack of a world keeps what the update does not define; pack ids of names without ASCII letters.

use std::collections::BTreeMap;

use mc_content::world;
use mc_content::{pack, ContentPack, Meta};
use mc_worldgen_config::WorldgenConfig;

fn meta(name: &str) -> Meta {
    Meta { name: name.into(), author: "tester".into(), description: "a pack".into(), version: "1".into(), ..Meta::default() }
}

/// A pack with loot tables, structures and optional world gen.
fn with_parts(name: &str, loot: &[&str], structures: &[&str], cfg: Option<&WorldgenConfig>) -> Vec<u8> {
    let mut extra = BTreeMap::new();
    for l in loot {
        extra.insert(format!("loot/{l}.json"), b"{\"pools\":[]}".to_vec());
    }
    for s in structures {
        extra.insert(format!("structures/{s}.json"), b"{}".to_vec());
    }
    ContentPack::build(&meta(name), "World Studio test", cfg, extra).unwrap().to_bytes().unwrap()
}

#[test]
fn a_pack_laid_over_the_old_one_keeps_what_it_does_not_define() {
    let dir = tempfile::tempdir().unwrap();
    let w = dir.path();
    let cfg = mc_worldgen_config::preset("tall-mountains").expect("a preset");
    world::add_pack(w, &with_parts("Mine", &["chest", "mob"], &[], Some(&cfg))).unwrap();
    // Tuesday: only one structure, no world gen
    let r = world::add_pack_merging(w, &with_parts("Mine", &[], &["tower"], None), &[]).unwrap();
    assert!(r.replaced && r.backup.is_some(), "an update of the same file, a backup made");
    let c = world::open(w).unwrap().unwrap();
    assert_eq!(c.packs.len(), 1);
    let p = &c.packs[0].pack;
    assert!(p.entries.contains_key("loot/chest.json") && p.entries.contains_key("loot/mob.json"), "the loot stays");
    assert!(p.entries.contains_key("structures/tower.json"));
    assert!(p.worldgen.is_some(), "the world gen part stays when the new pack has none");
    // a section the page loaded from the pack is its own: the loot it dropped is gone, the structures it did not touch stay
    world::add_pack_merging(w, &with_parts("Mine", &["chest"], &[], None), &[pack::Section::Loot]).unwrap();
    let p = world::open(w).unwrap().unwrap().packs[0].pack.clone();
    assert!(p.entries.contains_key("loot/chest.json") && !p.entries.contains_key("loot/mob.json"));
    assert!(p.entries.contains_key("structures/tower.json"));
    // a new id is simply added
    world::add_pack_merging(w, &with_parts("Other", &["x"], &[], None), &[]).unwrap();
    assert_eq!(world::open(w).unwrap().unwrap().packs.len(), 2);
}

#[test]
fn a_merged_world_gen_part_is_not_applied_a_second_time() {
    let dir = tempfile::tempdir().unwrap();
    let w = dir.path();
    let cfg = mc_worldgen_config::preset("tall-mountains").expect("a preset");
    world::add_pack(w, &with_parts("Mine", &["a"], &[], Some(&cfg))).unwrap();
    let mut c = world::open(w).unwrap().unwrap();
    let sha = c.worldgen_pending().unwrap().sha256.clone();
    c.mark_worldgen_applied(Some(&sha));
    c.save().unwrap();
    world::add_pack_merging(w, &with_parts("Mine", &["b"], &[], None), &[]).unwrap();
    let c = world::open(w).unwrap().unwrap();
    assert!(c.worldgen_source().is_some() && c.worldgen_pending().is_none(), "the carried config stays applied");
}

#[test]
fn a_name_without_ascii_letters_still_gets_its_own_pack_id() {
    let a = pack::slugify("\u{41b}\u{443}\u{442}");
    let b = pack::slugify("\u{41c}\u{43e}\u{431}\u{44b}");
    assert_ne!(a, b);
    assert!(pack::valid_pack_id(&a) && pack::valid_pack_id(&b), "{a} {b}");
    assert_eq!(pack::slugify("Villages Plus!"), "villages_plus");
    assert_eq!(pack::slugify("\u{41b}\u{443}\u{442}"), a, "stable");
}
