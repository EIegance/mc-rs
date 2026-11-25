//! The core behaviour of the content foundation (ST-3): pack round trip, `.mcwg` import, ids and lock, safety limits, the join sync.

use std::collections::BTreeMap;
use std::io::Write;

use mc_content::wire::{self, ClientSession, Message, ServerOffer, ServerSession};
use mc_content::world;
use mc_content::{pack, ContentPack, Meta};
use mc_worldgen_config::pack as wgpack;
use mc_worldgen_config::WorldgenConfig;

fn meta(name: &str) -> Meta {
    Meta { name: name.into(), author: "tester".into(), description: "a pack".into(), version: "1.2".into(), ..Meta::default() }
}

fn entity_json(base: &str) -> Vec<u8> {
    format!("{{\"base\":\"{base}\",\"scale\":1.2}}").into_bytes()
}

/// A pack with world gen, two entities, a loot table, a texture and a file this version does not know.
fn rich_pack() -> ContentPack {
    let cfg = mc_worldgen_config::preset("tall-mountains").expect("a preset");
    let mut extra = BTreeMap::new();
    extra.insert("entities/cave_zombie.json".to_string(), entity_json("zombie"));
    extra.insert("entities/big_pig.json".to_string(), entity_json("pig"));
    extra.insert("loot/chest.json".to_string(), b"{\"pools\":[]}".to_vec());
    extra.insert("spawns.json".to_string(), b"{}".to_vec());
    extra.insert("textures/entity/cave_zombie.png".to_string(), tiny_png(64, 32));
    extra.insert("future/thing.bin".to_string(), vec![1, 2, 3, 4]);
    ContentPack::build(&meta("Deep Mobs"), "test 1", Some(&cfg), extra).expect("builds")
}

fn tiny_png(w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut wr = enc.write_header().unwrap();
    wr.write_image_data(&vec![200u8; (w * h * 4) as usize]).unwrap();
    wr.finish().unwrap();
    out
}

fn simple(name: &str, entities: &[&str]) -> Vec<u8> {
    let mut extra = BTreeMap::new();
    for e in entities {
        extra.insert(format!("entities/{e}.json"), entity_json("zombie"));
    }
    ContentPack::build(&meta(name), "test", None, extra).unwrap().to_bytes().unwrap()
}

#[test]
fn a_pack_round_trips_byte_for_byte_and_builds_deterministically() {
    let a = rich_pack();
    let bytes = a.to_bytes().unwrap();
    assert_eq!(bytes, rich_pack().to_bytes().unwrap(), "the same inputs give the same bytes");
    let back = pack::read(&bytes).unwrap();
    assert_eq!(back.to_bytes().unwrap(), bytes, "read then write is the identity");
    assert_eq!(back.manifest.id, "deep_mobs");
    assert_eq!(back.entries, a.entries);
    let s = back.summary();
    assert!(s.worldgen && s.entities == 2 && s.loot == 1 && s.textures == 1 && s.unknown == 1 && s.spawns, "{s:?}");
    assert!(back.warnings.iter().any(|w| w.contains("future/thing.bin")), "the unknown section is warned about: {:?}", back.warnings);
    assert_eq!(back.entries["future/thing.bin"], vec![1, 2, 3, 4], "and kept");
    assert_eq!(back.to_bytes().unwrap(), pack::read(&back.to_bytes().unwrap()).unwrap().to_bytes().unwrap());
    assert!(back.client_facing());
    let names: Vec<_> = back.provides().into_iter().map(|(k, n)| format!("{k}:{n}")).collect();
    assert_eq!(names, ["entity:big_pig", "entity:cave_zombie", "loot:chest"]);
}

#[test]
fn a_changed_pack_is_noticed_and_a_newer_format_refused() {
    let a = rich_pack();
    let mut entries = a.entries.clone();
    entries.insert("entities/big_pig.json".into(), entity_json("cow"));
    // the same manifest with other entries: the content hash no longer matches
    let tampered = raw_zip(&[("manifest.json", manifest_of(&a)), ("worldgen/config.json", entries["worldgen/config.json"].clone()), ("worldgen/biomes.json", entries["worldgen/biomes.json"].clone()), ("entities/big_pig.json", entity_json("cow"))]);
    let t = pack::read(&tampered).unwrap();
    assert!(t.warnings.iter().any(|w| w.contains("changed after")), "{:?}", t.warnings);
    let newer = raw_zip(&[("manifest.json", b"{\"pack_format\":3}".to_vec())]);
    let err = pack::read(&newer).unwrap_err().to_string();
    assert!(err.contains("newer version"), "{err}");
}

fn manifest_of(p: &ContentPack) -> Vec<u8> {
    let bytes = p.to_bytes().unwrap();
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut f = z.by_name("manifest.json").unwrap();
    let mut v = Vec::new();
    std::io::Read::read_to_end(&mut f, &mut v).unwrap();
    v
}

fn raw_zip(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, data) in files {
        zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

#[test]
fn a_mcwg_still_imports_as_format_one() {
    let cfg = mc_worldgen_config::preset("tall-mountains").unwrap();
    let old = wgpack::write_pack(&cfg, &wgpack::PackMeta { name: "Old Pack".into(), author: "me".into(), description: "x".into() }, "World Studio 0.5", None).unwrap();
    let p = pack::read(&old).unwrap();
    assert_eq!(p.source_format, 1);
    assert_eq!(p.manifest.name, "Old Pack");
    assert_eq!(p.manifest.id, "old_pack");
    assert_eq!(p.worldgen.as_ref().unwrap().config.content_hash(), cfg.content_hash());
    assert!(p.warnings.iter().any(|w| w.contains(".mcwg")));
    // stored in a world it becomes an .mcsp with the same world gen
    let dir = tempfile::tempdir().unwrap();
    let r = world::add_pack(dir.path(), &old).unwrap();
    assert!(r.file.ends_with(".mcsp") && r.summary.worldgen, "{r:?}");
    let c = world::open(dir.path()).unwrap().unwrap();
    let plan = world::plan_worldgen(&c.packs[0].pack, &mc_worldgen_config::BiomeRegistry::vanilla()).unwrap().unwrap();
    assert_eq!(plan.config.content_hash(), WorldgenConfig::from_json_str(&cfg.pretty_json()).unwrap().content_hash());
    // a library folder lists both kinds
    let lib = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(lib.path().join("worldgen-packs")).unwrap();
    std::fs::write(lib.path().join("worldgen-packs").join("old.mcwg"), &old).unwrap();
    std::fs::create_dir_all(lib.path().join("packs")).unwrap();
    std::fs::write(lib.path().join("packs").join("rich.mcsp"), rich_pack().to_bytes().unwrap()).unwrap();
    std::fs::write(lib.path().join("packs").join("bad.mcsp"), b"junk").unwrap();
    let l = mc_content::library::list(lib.path(), 50);
    assert_eq!(l.entries.iter().map(|e| (e.name.as_str(), e.format)).collect::<Vec<_>>(), [("Deep Mobs", 2), ("Old Pack", 1)]);
    assert_eq!(l.refused.len(), 1);
}

#[test]
fn ids_in_lock_json_are_stable_across_reloads_and_never_reused() {
    let dir = tempfile::tempdir().unwrap();
    let w = dir.path();
    assert!(world::open(w).unwrap().is_none(), "no content folder = no content");
    let a = world::add_pack(w, &simple("Alpha", &["one", "two"])).unwrap();
    let b = world::add_pack(w, &simple("Beta", &["three"])).unwrap();
    assert_eq!((a.file.as_str(), b.file.as_str()), ("10-alpha.mcsp", "20-beta.mcsp"));
    let ids = |c: &world::WorldContent| {
        ["one", "two"].map(|n| c.id_of("entity", "alpha", n).unwrap()).into_iter().chain([c.id_of("entity", "beta", "three").unwrap()]).collect::<Vec<_>>()
    };
    let c1 = world::open(w).unwrap().unwrap();
    assert_eq!(ids(&c1), [1, 2, 3]);
    let text_before = std::fs::read_to_string(world::lock_path(w)).unwrap();
    // a reload changes nothing, not even the file
    let mut c2 = world::open_and_sync(w).unwrap().unwrap();
    assert_eq!(ids(&c2), [1, 2, 3]);
    c2.save().unwrap();
    assert_eq!(std::fs::read_to_string(world::lock_path(w)).unwrap(), text_before);
    // removing a pack keeps its ids reserved; a new pack gets new ones; adding it back restores the old
    let backup = world::remove_pack(w, "20-beta.mcsp").unwrap().unwrap();
    assert!(backup.join("lock.json").is_file());
    let g = world::add_pack(w, &simple("Gamma", &["four"])).unwrap();
    let c3 = world::open(w).unwrap().unwrap();
    assert_eq!(c3.id_of("entity", "gamma", "four"), Some(4), "{g:?}");
    world::add_pack(w, &simple("Beta", &["three"])).unwrap();
    let c4 = world::open(w).unwrap().unwrap();
    assert_eq!(c4.id_of("entity", "beta", "three"), Some(3));
    // replacing a pack by an update keeps its place and ids
    let r = world::add_pack(w, &simple("Alpha", &["one", "two", "five"])).unwrap();
    assert!(r.replaced && r.file == "10-alpha.mcsp");
    let c5 = world::open(w).unwrap().unwrap();
    assert_eq!((c5.id_of("entity", "alpha", "one"), c5.id_of("entity", "alpha", "five")), (Some(1), Some(5)));
    // order and enabled survive a move; the undo restores the lock
    world::set_enabled(w, "10-alpha.mcsp", false).unwrap();
    world::move_pack(w, "10-alpha.mcsp", 5).unwrap();
    let c6 = world::open(w).unwrap().unwrap();
    let order: Vec<_> = c6.lock.packs.iter().map(|p| (p.file.as_str(), p.enabled)).collect();
    assert!(!order.last().unwrap().1);
    assert!(order.last().unwrap().0.ends_with("alpha.mcsp") && order[0].0.starts_with("10-"), "{order:?}");
    assert_eq!(c6.id_of("entity", "alpha", "one"), Some(1));
    world::restore_latest(w).unwrap();
    assert!(world::open(w).unwrap().unwrap().lock.packs[0].file.ends_with("alpha.mcsp"));
}

/// S4: a move of packs that fails half way puts every file back; a move cut short (a crash) leaves `.moving` files that the next open names again.
#[test]
fn a_failed_move_puts_the_packs_back_and_an_interrupted_one_is_recovered_on_open() {
    let dir = tempfile::tempdir().unwrap();
    let w = dir.path();
    world::add_pack(w, &simple("Alpha", &["one"])).unwrap();
    world::add_pack(w, &simple("Beta", &["two"])).unwrap();
    world::add_pack(w, &simple("Gamma", &["three"])).unwrap();
    let packs = world::packs_dir(w);
    let names = || {
        let mut v: Vec<String> = std::fs::read_dir(&packs).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    };
    let before = names();
    assert_eq!(before, ["10-alpha.mcsp", "20-beta.mcsp", "30-gamma.mcsp"]);
    // the second rename of the first loop cannot happen: a folder sits on the temporary name
    std::fs::create_dir_all(packs.join("20-beta.mcsp.moving")).unwrap();
    std::fs::write(packs.join("20-beta.mcsp.moving").join("x"), b"x").unwrap();
    let e = world::move_pack(w, "10-alpha.mcsp", 1).unwrap_err();
    assert!(e.contains("put back"), "{e}");
    let mut after = names();
    after.retain(|n| n != "20-beta.mcsp.moving");
    assert_eq!(after, before, "no pack was left under a temporary name");
    std::fs::remove_dir_all(packs.join("20-beta.mcsp.moving")).unwrap();

    // a crash between the loops: one file under `.moving`, its name free
    std::fs::rename(packs.join("20-beta.mcsp"), packs.join("20-beta.mcsp.moving")).unwrap();
    let c = world::open(w).unwrap().unwrap();
    assert_eq!(c.active().count(), 3, "the pack is back in the world");
    assert_eq!(names(), before);
    // its name taken by another pack: it comes back under the next free number
    std::fs::copy(packs.join("30-gamma.mcsp"), packs.join("30-gamma.mcsp.moving")).unwrap();
    world::open(w).unwrap();
    assert_eq!(names(), ["10-alpha.mcsp", "20-beta.mcsp", "30-gamma.mcsp", "31-gamma.mcsp"]);
}

#[test]
fn unsafe_and_oversized_packs_are_refused() {
    let good = rich_pack();
    let manifest = manifest_of(&good);
    for bad in ["../evil.json", "/abs.json", "a\\b.json", "C:x.json", "a/../../b.json"] {
        let zipped = raw_zip(&[("manifest.json", manifest.clone()), (bad, b"{}".to_vec())]);
        let e = pack::read(&zipped).unwrap_err();
        assert!(matches!(e, pack::PackError::UnsafePath(_)), "{bad}: {e}");
    }
    // an entry past its limit: a loot table over 256 KiB
    let big = vec![b' '; 300 << 10];
    let zipped = raw_zip(&[("manifest.json", manifest.clone()), ("loot/x.json", big)]);
    assert!(matches!(pack::read(&zipped).unwrap_err(), pack::PackError::TooBig(_)));
    // a texture bigger than 256 px, JSON that is not JSON, a PNG that is not
    let e = ContentPack::build(&meta("t"), "t", None, BTreeMap::from([("textures/entity/a.png".to_string(), tiny_png(300, 8))])).unwrap_err();
    assert!(e.to_string().contains("300x8"), "{e}");
    let e = ContentPack::build(&meta("t"), "t", None, BTreeMap::from([("entities/a.json".to_string(), b"nope".to_vec())])).unwrap_err();
    assert!(e.to_string().contains("entities/a.json"), "{e}");
    // too many entries
    let many: Vec<(String, Vec<u8>)> = std::iter::once(("manifest.json".to_string(), manifest)).chain((0..pack::MAX_ENTRIES + 1).map(|i| (format!("x{i}.txt"), vec![0u8]))).collect();
    let many_ref: Vec<(&str, Vec<u8>)> = many.iter().map(|(n, d)| (n.as_str(), d.clone())).collect();
    assert!(matches!(pack::read(&raw_zip(&many_ref)).unwrap_err(), pack::PackError::TooBig(_)));
    // a pack that is not a zip, and the file size check before reading
    assert!(matches!(pack::read(b"not a zip at all").unwrap_err(), pack::PackError::Zip(_)));
    assert!(pack::read(&vec![0u8; (pack::MAX_PACK_BYTES + 1) as usize]).is_err());
    // a world skips a bad file and says so
    let dir = tempfile::tempdir().unwrap();
    world::add_pack(dir.path(), &simple("Ok", &["a"])).unwrap();
    std::fs::write(world::packs_dir(dir.path()).join("30-junk.mcsp"), b"junk").unwrap();
    let c = world::open(dir.path()).unwrap().unwrap();
    assert_eq!(c.packs.len(), 1);
    assert!(c.warnings.iter().any(|w| w.contains("30-junk.mcsp")), "{:?}", c.warnings);
}

#[test]
fn an_offer_with_an_empty_pack_is_refused_instead_of_waited_for() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = ClientSession::new(dir.path().join("cache"));
    let item = wire::OfferItem { sha: [7; 32], size: 0, name: "empty".into() };
    assert!(client.on_offer(vec![item]).unwrap_err().contains("empty"));
}

#[test]
fn a_two_pack_world_syncs_to_a_client_and_a_rejoin_downloads_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let w = dir.path().join("world");
    world::add_pack(&w, &rich_pack().to_bytes().unwrap()).unwrap();
    world::add_pack(&w, &simple("Second", &["two"])).unwrap();
    let content = world::open(&w).unwrap().unwrap();
    let offer = std::sync::Arc::new(ServerOffer::from_content(&content).unwrap().unwrap());
    assert_eq!(offer.items.len(), 2);
    let cache = dir.path().join("cache");

    // first join: both packs are downloaded
    let mut server = ServerSession::new(offer.clone());
    let mut client = ClientSession::new(cache.clone());
    let Message::Offer(items) = wire::decode(&offer.offer_payload()).unwrap() else { panic!("an offer") };
    let replies = client.on_offer(items.clone()).unwrap();
    let Message::Need(need) = wire::decode(&replies[0]).unwrap() else { panic!("a need") };
    assert_eq!(need, [0, 1]);
    server.on_need(&need);
    let mut ready = None;
    let mut chunks = 0;
    while server.pending() {
        for payload in server.next_payloads(4) {
            assert!(payload.len() <= wire::MAX_PAYLOAD);
            let Message::Chunk { index, offset, data } = wire::decode(&payload).unwrap() else { panic!("a chunk") };
            chunks += 1;
            if let Some(r) = client.on_chunk(index, offset, &data).unwrap() {
                ready = Some(r);
            }
        }
    }
    assert!(chunks >= 2);
    assert_eq!(wire::decode(&ready.expect("ready after the last chunk")).unwrap(), Message::Ready);
    assert_eq!((client.downloaded, client.from_cache), (2, 0));
    let got = client.packs();
    assert_eq!(got.iter().map(|(_, p)| p.manifest.id.as_str()).collect::<Vec<_>>(), ["deep_mobs", "second"]);

    // rejoin: a new session reads its cache and asks for nothing
    let mut again = ClientSession::new(cache.clone());
    let replies = again.on_offer(items.clone()).unwrap();
    assert_eq!(wire::decode(&replies[0]).unwrap(), Message::Ready);
    assert_eq!((again.downloaded, again.from_cache), (0, 2));
    assert!(again.is_complete() && again.packs().len() == 2);

    // a damaged cache file is a miss, not a wrong pack
    let file = cache.join(format!("{}.mcsp", items[1].sha_hex()));
    std::fs::write(&file, b"damaged").unwrap();
    let mut third = ClientSession::new(cache);
    let replies = third.on_offer(items).unwrap();
    assert_eq!(wire::decode(&replies[0]).unwrap(), Message::Need(vec![1]));
    // a chunk that breaks the hash is refused; one that does not continue the pack is ignored
    assert_eq!(third.on_chunk(1, 5, b"x"), Ok(None));
    let size = offer.items[1].0.size as usize;
    let mut bad = vec![0u8; size];
    bad[0] = 1;
    assert!(third.on_chunk(1, 0, &bad).is_err(), "wrong bytes of the right size");
}

#[test]
fn the_offer_respects_the_cap_and_the_wire_ignores_junk() {
    let dir = tempfile::tempdir().unwrap();
    world::add_pack(dir.path(), &simple("Big", &["a"])).unwrap();
    let mut c = world::open(dir.path()).unwrap().unwrap();
    assert!(ServerOffer::from_content(&c).unwrap().is_some());
    c.packs[0].bytes = std::sync::Arc::new(vec![0u8; (wire::MAX_TOTAL + 1) as usize]);
    assert!(c.active_bytes() > wire::MAX_TOTAL);
    assert!(ServerOffer::from_content(&c).is_err());
    for junk in [&b""[..], &[9, 1], &[1, 9], &[1, 1, 5], &[1, 3, 0, 0, 0, 0, 0, 0xFF, 0xFF]] {
        assert!(wire::decode(junk).is_err(), "{junk:?}");
    }
    assert!(wire::registers(b"MCRS|Skin\0MCRS|Content") && !wire::registers(b"MCRS|Skin"));
}

/// A deep config whose carver scatters a sculpted stamp (a tunnel); the stamp is in this process's library.
fn config_with_a_stamp() -> (WorldgenConfig, String) {
    use mc_worldgen_config::stamps::{register, PathPoint, Shape};
    use mc_worldgen_config::{ExtraCarver, ExtraKind, Stamp, StampRef, StampScatter};
    let pts = vec![PathPoint { x: -30.0, y: 0.0, z: 0.0, radius: 2.5 }, PathPoint { x: 0.0, y: 4.0, z: 6.0, radius: 3.0 }, PathPoint { x: 30.0, y: 0.0, z: -4.0, radius: 2.5 }];
    let sha = register(&Stamp::new(Shape::Path { points: pts }).encode()).expect("a stamp registers");
    let mut cfg = mc_worldgen_config::preset("tall-mountains").expect("a preset");
    let mut carver = ExtraCarver::new(ExtraKind::Stamps, true);
    carver.stamps = vec![StampScatter { spacing: 64, chance: 0.9, ..StampScatter::new(StampRef { name: "tunnel".into(), sha: sha.clone() }) }];
    cfg.gen.deep.carvers.extra = vec![carver];
    (cfg, sha)
}

/// Pack-deep bug (2026-11-04): a `.mcsp` dropped the stamps its config names, so on the server the carvers that use them made nothing.
#[test]
fn a_pack_carries_the_stamps_its_config_names_and_a_reader_has_them() {
    let (cfg, sha) = config_with_a_stamp();
    let p = ContentPack::build(&meta("Stamped"), "test", Some(&cfg), BTreeMap::new()).expect("builds");
    let want = mc_worldgen_config::stamps::raw(&sha).expect("in the library");
    assert_eq!(p.entries.get("worldgen/stamps/tunnel.stamp").map(Vec::as_slice), Some(want.as_slice()), "the stamp travels in the pack");
    assert!(!p.warnings.iter().any(|w| w.contains("stamp")), "{:?}", p.warnings);
    let bytes = p.to_bytes().unwrap();
    let back = pack::read(&bytes).expect("reads");
    assert_eq!(back.entries, p.entries);
    assert_eq!(back.to_bytes().unwrap(), bytes, "and the round trip is byte for byte");
    assert!(back.worldgen.is_some());
    // a stamp that is nowhere (not in the library) cannot be packed
    let mut broken = cfg.clone();
    broken.gen.deep.carvers.extra[0].stamps[0].stamp.sha = "ab".repeat(32);
    broken.gen.deep.carvers.extra[0].stamps[0].stamp.name = "ghost".into();
    let err = ContentPack::build(&meta("Ghost"), "test", Some(&broken), BTreeMap::new()).unwrap_err().to_string();
    assert!(err.contains("ghost") && err.contains("library"), "{err}");
}

/// A `.mcwg` (which always carried its stamps) converts to an `.mcsp` that keeps them.
#[test]
fn a_mcwg_with_stamps_converts_to_a_pack_that_keeps_them() {
    let (cfg, sha) = config_with_a_stamp();
    let mcwg = wgpack::write_pack(&cfg, &wgpack::PackMeta { name: "Stamped".into(), author: "t".into(), description: String::new() }, "test", None).expect("a .mcwg");
    let p = pack::read(&mcwg).expect("reads");
    assert_eq!(p.source_format, 1);
    assert!(p.entries.contains_key("worldgen/stamps/tunnel.stamp"));
    assert!(mc_worldgen_config::stamps::lookup(&sha).is_some());
}

/// Audit 1115 #7: a session limited to twice the packs stops serving a client that asks for every pack again after each download.
#[test]
fn a_limited_session_stops_serving_a_client_that_keeps_asking() {
    let data = std::sync::Arc::new(vec![5u8; 100_000]);
    let item = wire::OfferItem { sha: [1; 32], size: data.len() as u32, name: "big".into() };
    let offer = std::sync::Arc::new(ServerOffer { items: vec![(item, data)] });
    let sent = |limited: bool| {
        let mut s = ServerSession::new(offer.clone());
        if limited {
            s.limit_to_twice_the_packs();
        }
        for _ in 0..50 {
            s.on_need(&[0]);
            while s.pending() {
                if s.next_payloads(4).is_empty() {
                    break;
                }
            }
        }
        s.sent_bytes
    };
    assert_eq!(sent(false), 50 * 100_000, "unlimited: the pack again and again");
    assert!((200_000..=200_000 + 100_000).contains(&sent(true)), "limited: about twice the pack, got {}", sent(true));
}

/// ATM-6: the admin publishes while a client downloads. A `Need` of the old offer reaches the server after the swap and is served against the new
/// indices; the client must ignore what it did not ask for, not drop its session.
#[test]
fn a_late_need_of_the_old_offer_does_not_break_the_download_of_the_new_one() {
    let dir = tempfile::tempdir().unwrap();
    let w = dir.path().join("world");
    world::add_pack(&w, &rich_pack().to_bytes().unwrap()).unwrap();
    world::add_pack(&w, &simple("Second", &["two"])).unwrap();
    let content = world::open(&w).unwrap().unwrap();
    let offer = std::sync::Arc::new(ServerOffer::from_content(&content).unwrap().unwrap());
    let cache = dir.path().join("cache");
    // the client already holds pack 0 (an earlier join)
    let Message::Offer(items) = wire::decode(&offer.offer_payload()).unwrap() else { panic!("an offer") };
    std::fs::create_dir_all(&cache).unwrap();
    std::fs::write(cache.join(format!("{}.mcsp", items[0].sha_hex())), offer.items[0].1.as_slice()).unwrap();
    let mut client = ClientSession::new(cache);
    let replies = client.on_offer(items).unwrap();
    assert_eq!(wire::decode(&replies[0]).unwrap(), Message::Need(vec![1]));
    // the server's new session got the late `Need [0, 1]` of the old offer first, then this client's `Need [1]`
    let mut server = ServerSession::new(offer);
    server.on_need(&[0, 1]);
    // (a chunk of the late request is already out: the new need restarts that pack)
    let first = server.next_payloads(1);
    server.on_need(&[1]);
    let mut ready = None;
    let mut all = first;
    while server.pending() {
        all.extend(server.next_payloads(4));
    }
    for payload in all {
        let Message::Chunk { index, offset, data } = wire::decode(&payload).unwrap() else { panic!("a chunk") };
        if let Some(r) = client.on_chunk(index, offset, &data).expect("no chunk is an error") {
            ready = Some(r);
        }
    }
    assert_eq!(wire::decode(&ready.expect("ready")).unwrap(), Message::Ready);
    assert!(client.is_complete());
}

/// Audit 1124 S3: the pack cache of the client has a byte cap; the least recently used files go first and the packs of the offer being joined stay.
#[test]
fn the_client_pack_cache_is_capped_and_evicts_the_oldest_files_first() {
    let dir = tempfile::tempdir().unwrap();
    let w = dir.path().join("world");
    world::add_pack(&w, &simple("Fresh", &["one"])).unwrap();
    let content = world::open(&w).unwrap().unwrap();
    let offer = std::sync::Arc::new(ServerOffer::from_content(&content).unwrap().unwrap());
    let cache = dir.path().join("cache");
    std::fs::create_dir_all(&cache).unwrap();
    // five old files of 1000 bytes (the oldest first) and a stray tmp of an interrupted write
    let old: Vec<_> = (0..5).map(|i| cache.join(format!("{:064x}.mcsp", i + 1))).collect();
    for (i, p) in old.iter().enumerate() {
        std::fs::write(p, vec![0u8; 1000]).unwrap();
        let f = std::fs::OpenOptions::new().write(true).open(p).unwrap();
        f.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000 + i as u64)).unwrap();
    }
    std::fs::write(cache.join("junk.tmp"), b"x").unwrap();
    let Message::Offer(items) = wire::decode(&offer.offer_payload()).unwrap() else { panic!("an offer") };
    let size = u64::from(items[0].size);
    let mut client = ClientSession::new(cache.clone());
    client.cache_cap = size + 2500; // the new pack and room for two old files
    let replies = client.on_offer(items.clone()).unwrap();
    let Message::Need(need) = wire::decode(&replies[0]).unwrap() else { panic!("a need") };
    let mut server = ServerSession::new(offer.clone());
    server.on_need(&need);
    while server.pending() {
        for payload in server.next_payloads(4) {
            let Message::Chunk { index, offset, data } = wire::decode(&payload).unwrap() else { panic!("a chunk") };
            client.on_chunk(index, offset, &data).unwrap();
        }
    }
    assert!(client.is_complete());
    let left: Vec<bool> = old.iter().map(|p| p.exists()).collect();
    assert_eq!(left, [false, false, false, true, true], "the oldest went first");
    let fresh = cache.join(format!("{}.mcsp", items[0].sha_hex()));
    assert!(fresh.exists(), "the pack just joined stays");
    assert!(!cache.join("junk.tmp").exists());
    // the offer being joined stays even when it alone is over the cap
    wire::evict_cache(&cache, 0, std::slice::from_ref(&fresh));
    assert!(fresh.exists());
    assert!(!old[4].exists());
}

/// Audit leftovers 1125 (S3 of 1124): a server that offers over and over is read only so often; a join and a few publishes are never held back, and the
/// window frees the slots again.
#[test]
fn the_client_reads_only_so_many_offers_a_minute() {
    use mc_content::wire::{OfferLimiter, MAX_OFFERS_PER_WINDOW, OFFER_WINDOW};
    use std::time::{Duration, Instant};
    let t0 = Instant::now();
    let mut l = OfferLimiter::default();
    for i in 0..MAX_OFFERS_PER_WINDOW {
        assert!(l.allow(t0 + Duration::from_millis(i as u64 * 10)), "offer {i} (a join and its live publishes) is read");
    }
    assert!(!l.allow(t0 + Duration::from_secs(1)), "the next one in the same minute is ignored");
    assert!(!l.allow(t0 + OFFER_WINDOW - Duration::from_millis(1)), "still inside the window of the first");
    assert!(l.allow(t0 + OFFER_WINDOW), "the first one has left the window");
    assert!(l.allow(t0 + OFFER_WINDOW + Duration::from_millis(100)), "and so have the ones after it");
    // a clock that went backwards never panics
    let _ = l.allow(t0);
}
