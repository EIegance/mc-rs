//! ART-MANAGE M5: the uses scan (`art scan`, `mc_serve --art-scan`) and "Prune unreferenced" (`art prune`) (`docs/extensions/custom-art/MANAGE-PLAN.md` section 2b):
//! every kind of reference in a fixture world made in code (painting entities, art items in chests / jukeboxes / hoppers, item frames, dropped items, minecart chests,
//! nested stacks, other dimensions, player files and ender chests), the counts, damaged files, `uses.json` round trip, a running server that reads its loaded chunks
//! and online players from memory and keeps ticking, and prune's safety rules (used, recent, scan too old, fallbacks).

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::custom_art::tag::PaintingTag;
use mc_core::entity::{Entity, ItemEntity};
use mc_core::nbt::{self, Nbt, NbtCompound, NbtList};
use mc_core::region::{MemFile, RegionFile};
use mc_jvm::JString;
use mc_net::art_channel::{self as ch, Code, Kind, Meta, ToClient};
use mc_server::art_net::{ArtConfig, ArtState, Who};
use mc_server::art_scan::{self as scan, FileUses, UseKind, Uses};
use mc_server::art_store::{blob_path, trash_path, write_blob, Row, State, BY_PRUNE};
use mc_server::Server;
use std::path::{Path, PathBuf};

struct Tmp(PathBuf);
impl Tmp {
    fn new(tag: &str) -> Tmp {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("mc-artscan-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Tmp(p)
    }
}
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const NOW: u64 = 1_800_000_000;
const DAY: u64 = 86_400;

/// A valid hash that differs by `n`.
fn h(n: u8) -> String {
    format!("{n:064x}")
}

// ------------------------------------------------------------------------------------------------ NBT and files

fn text(v: &str) -> Nbt {
    Nbt::String(JString::from(v))
}

fn list(items: Vec<NbtCompound>) -> Nbt {
    let mut l = NbtList::new();
    for i in items {
        l.add(Nbt::Compound(i));
    }
    Nbt::List(l)
}

/// An item stack (`id`, count 1) whose tag holds the `CustomArt` of `hash`; `inner` adds to the tag (a nested container).
fn stack(id: i16, hash: &str, inner: Option<Vec<NbtCompound>>) -> NbtCompound {
    let mut art = NbtCompound::new();
    art.put("Hash", text(hash));
    art.put("W", Nbt::Int(1));
    art.put("H", Nbt::Int(1));
    art.put("Title", text("t"));
    let mut tag = NbtCompound::new();
    tag.put("CustomArt", Nbt::Compound(art));
    if let Some(items) = inner {
        tag.put("Items", list(items));
    }
    let mut c = NbtCompound::new();
    c.put("id", Nbt::Short(id));
    c.put("Count", Nbt::Byte(1));
    c.put("Damage", Nbt::Short(0));
    c.put("tag", Nbt::Compound(tag));
    c
}

const PAINTING_ITEM: i16 = 2400;
const DISC_ITEM: i16 = 2402;

fn slotted(mut s: NbtCompound, slot: i8) -> NbtCompound {
    s.put("Slot", Nbt::Byte(slot));
    s
}

fn at(mut c: NbtCompound, x: i32, y: i32, z: i32) -> NbtCompound {
    c.put("x", Nbt::Int(x));
    c.put("y", Nbt::Int(y));
    c.put("z", Nbt::Int(z));
    c
}

fn entity(id: &str, x: f64, y: f64, z: f64) -> NbtCompound {
    let mut c = NbtCompound::new();
    c.put("id", text(id));
    let mut pos = NbtList::new();
    for v in [x, y, z] {
        pos.add(Nbt::Double(v));
    }
    c.put("Pos", Nbt::List(pos));
    c
}

fn tile(id: &str, x: i32, y: i32, z: i32) -> NbtCompound {
    let mut c = NbtCompound::new();
    c.put("id", text(id));
    at(c, x, y, z)
}

fn chunk_root(cx: i32, cz: i32, entities: Vec<NbtCompound>, tiles: Vec<NbtCompound>) -> NbtCompound {
    let mut level = NbtCompound::new();
    level.put("xPos", Nbt::Int(cx));
    level.put("zPos", Nbt::Int(cz));
    level.put("Entities", list(entities));
    level.put("TileEntities", list(tiles));
    let mut root = NbtCompound::new();
    root.put("Level", Nbt::Compound(level));
    root
}

/// An Anvil region file with the chunks `(x, z within the region, root)`.
fn region(chunks: &[(i32, i32, NbtCompound)]) -> Vec<u8> {
    let mut r = RegionFile::open(MemFile::new(Vec::new()), Box::new(|| 0)).expect("a region");
    for (x, z, root) in chunks {
        let bytes = nbt::write_ref(&JString::new(), root).expect("chunk NBT encodes");
        r.write_chunk_nbt(*x, *z, &bytes).expect("the chunk is written");
    }
    r.into_inner().data
}

fn put_region(world: &Path, dim: i32, rx: i32, rz: i32, bytes: &[u8]) {
    let dir = scan::region_dir(world, dim);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("r.{rx}.{rz}.mca")), bytes).unwrap();
}

fn put_player(world: &Path, name: &str, inventory: Vec<NbtCompound>, ender: Vec<NbtCompound>) {
    let mut root = NbtCompound::new();
    root.put("Inventory", list(inventory));
    root.put("EnderItems", list(ender));
    let raw = nbt::write_ref(&JString::new(), &root).unwrap();
    std::fs::create_dir_all(world.join("players")).unwrap();
    std::fs::write(world.join("players").join(format!("{name}.dat")), mc_core::compression::gzip_compress(&raw)).unwrap();
}

/// A world with every kind of reference. Expected (see `finds_every_kind_of_reference`):
/// H1 painting entity + item frame + minecart + nested in a hopper stack + alice's inventory; H2 dropped + chest + jukebox + alice's inventory + her ender chest;
/// H3 minecart + hopper stack + nether dispenser; H4 a chest in another chunk; H5 the End and a custom dimension; H6 bob's inventory.
fn fixture(world: &Path) {
    let painting = {
        let mut p = entity("Painting", 5.5, 70.0, 6.5);
        p.put("TileX", Nbt::Int(5));
        p.put("TileY", Nbt::Int(70));
        p.put("TileZ", Nbt::Int(6));
        let mut art = NbtCompound::new();
        art.put("Hash", text(&h(1)));
        art.put("W", Nbt::Int(2));
        art.put("H", Nbt::Int(1));
        p.put("CustomArt", Nbt::Compound(art));
        p
    };
    let frame = {
        let mut f = entity("ItemFrame", 3.5, 66.0, 9.5);
        f.put("Item", Nbt::Compound(stack(PAINTING_ITEM, &h(1), None)));
        f
    };
    let dropped = {
        let mut d = entity("Item", 7.2, 64.0, 2.9);
        d.put("Item", Nbt::Compound(stack(DISC_ITEM, &h(2), None)));
        d
    };
    let cart = {
        let mut c = entity("MinecartChest", 10.5, 63.0, 10.5);
        c.put("Items", list(vec![slotted(stack(PAINTING_ITEM, &h(1), None), 0), slotted(stack(DISC_ITEM, &h(3), None), 5)]));
        c
    };
    let mut chest = tile("Chest", 3, 64, 4);
    chest.put("Items", list(vec![slotted(stack(DISC_ITEM, &h(2), None), 2)]));
    let mut jukebox = tile("RecordPlayer", 8, 65, 8);
    jukebox.put("RecordItem", Nbt::Compound(stack(DISC_ITEM, &h(2), None)));
    let mut hopper = tile("Hopper", 1, 60, 1);
    // (a stack whose own tag holds more stacks: both count)
    hopper.put("Items", list(vec![slotted(stack(DISC_ITEM, &h(3), Some(vec![stack(PAINTING_ITEM, &h(1), None)])), 0)]));
    // a chunk with no art at all and a chest of something else
    let plain = chunk_root(1, 0, vec![entity("Zombie", 20.0, 64.0, 5.0)], vec![]);
    let overworld = region(&[
        (0, 0, chunk_root(0, 0, vec![painting, frame, dropped, cart], vec![chest, jukebox, hopper])),
        (1, 0, plain),
    ]);
    put_region(world, 0, 0, 0, &overworld);
    let mut far = tile("Chest", -5, 64, -9);
    far.put("Items", list(vec![slotted(stack(PAINTING_ITEM, &h(4), None), 0)]));
    put_region(world, 0, -1, -1, &region(&[(31, 31, chunk_root(-1, -1, vec![], vec![far]))]));
    let mut dispenser = tile("Trap", 40, 64, 50);
    dispenser.put("Items", list(vec![slotted(stack(DISC_ITEM, &h(3), None), 0)]));
    put_region(world, -1, 0, 0, &region(&[(2, 3, chunk_root(2, 3, vec![], vec![dispenser]))]));
    let end_item = {
        let mut d = entity("Item", 1.5, 50.0, 1.5);
        d.put("Item", Nbt::Compound(stack(PAINTING_ITEM, &h(5), None)));
        d
    };
    put_region(world, 1, 0, 0, &region(&[(0, 0, chunk_root(0, 0, vec![end_item.clone()], vec![]))]));
    put_region(world, 7, 0, 0, &region(&[(0, 0, chunk_root(0, 0, vec![end_item], vec![]))]));
    put_player(world, "alice", vec![slotted(stack(PAINTING_ITEM, &h(1), None), 0), slotted(stack(DISC_ITEM, &h(2), None), 1)], vec![slotted(stack(DISC_ITEM, &h(2), None), 3)]);
    put_player(world, "bob", vec![slotted(stack(PAINTING_ITEM, &h(6), None), 0)], vec![]);
}

fn counts(u: &Uses, n: u8) -> [u32; 5] {
    u.files.get(&h(n)).map_or([0; 5], |f| f.counts)
}

// [painting, container, entity, player, ender]

// ------------------------------------------------------------------------------------------------ the scan of files

#[test]
fn finds_every_kind_of_reference_in_every_dimension_and_in_player_files() {
    let tmp = Tmp::new("kinds");
    fixture(&tmp.0);
    let mut calls = 0;
    let u = scan::scan_world(&tmp.0, NOW, &mut |_| calls += 1).expect("the scan runs");
    assert_eq!(counts(&u, 1), [1, 1, 2, 1, 0], "H1: the painting entity, the hopper's nested stack, the frame and the minecart, alice");
    assert_eq!(counts(&u, 2), [0, 2, 1, 1, 1], "H2: chest and jukebox, the dropped item, alice's inventory and ender chest");
    assert_eq!(counts(&u, 3), [0, 2, 1, 0, 0], "H3: the hopper stack and the nether dispenser, the minecart");
    assert_eq!(counts(&u, 4), [0, 1, 0, 0, 0], "H4: a chest in a chunk of another region");
    assert_eq!(counts(&u, 5), [0, 0, 2, 0, 0], "H5: the End and the custom dimension 7");
    assert_eq!(counts(&u, 6), [0, 0, 0, 1, 0], "H6: bob's inventory");
    assert_eq!(u.files.len(), 6);
    assert_eq!(u.count(&h(1)), 5);
    assert_eq!(u.count(&h(2)), 5);
    assert_eq!(u.count(&h(99)), 0, "a hash the scan never met has no uses");
    assert_eq!((u.chunks, u.players, u.unreadable, u.memory_chunks), (6, 2, 0, 0), "{u:?}");
    assert_eq!(u.scanned_at, NOW);
    assert!(calls >= 5, "a progress report at the start and after each of the 5 region files: {calls}");
    // the example places say where
    let ex = &u.files[&h(1)].examples;
    assert_eq!(ex.len(), 5);
    for want in ["overworld 5,70,6", "overworld 3,66,9", "overworld 10,63,10", "overworld 1,60,1", "player alice"] {
        assert!(ex.iter().any(|e| e == want), "{want} in {ex:?}");
    }
    assert!(u.files[&h(2)].examples.iter().any(|e| e == "ender chest of alice"));
    assert!(u.files[&h(3)].examples.iter().any(|e| e == "nether 40,64,50"), "{:?}", u.files[&h(3)].examples);
    assert!(u.files[&h(5)].examples.iter().any(|e| e.starts_with("dim7 ")) && u.files[&h(5)].examples.iter().any(|e| e.starts_with("end ")));
}

#[test]
fn examples_are_capped_but_the_counts_are_not() {
    let tmp = Tmp::new("cap");
    let items: Vec<NbtCompound> = (0..40).map(|i| slotted(stack(PAINTING_ITEM, &h(1), None), i as i8)).collect();
    let mut chest = tile("Chest", 1, 64, 1);
    chest.put("Items", list(items));
    put_region(&tmp.0, 0, 0, 0, &region(&[(0, 0, chunk_root(0, 0, vec![], vec![chest]))]));
    let u = scan::scan_world(&tmp.0, NOW, &mut |_| {}).unwrap();
    assert_eq!(u.count(&h(1)), 40);
    assert_eq!(u.files[&h(1)].examples.len(), scan::EXAMPLES);
}

#[test]
fn damaged_files_are_counted_unreadable_and_the_rest_still_counts() {
    let tmp = Tmp::new("damaged");
    let world = &tmp.0;
    let good = chunk_root(0, 0, vec![], vec![{
        let mut c = tile("Chest", 1, 64, 1);
        c.put("Items", list(vec![stack(PAINTING_ITEM, &h(1), None)]));
        c
    }]);
    let mut bytes = region(&[(0, 0, good.clone()), (1, 0, good.clone()), (2, 0, good)]);
    // chunk 1: its compression type byte is nonsense
    let loc = u32::from_be_bytes(bytes[4..8].try_into().unwrap());
    bytes[(loc >> 8) as usize * 4096 + 4] = 9;
    // chunk 2: its location points past the end of the file
    bytes[8..12].copy_from_slice(&(((10_000u32) << 8) | 1).to_be_bytes());
    put_region(world, 0, 0, 0, &bytes);
    // a region file shorter than its header, an empty one, a player file that is not gzip, one that is
    put_region(world, 0, 5, 5, &[0u8; 100]);
    put_region(world, 0, 6, 6, &[]);
    std::fs::create_dir_all(world.join("players")).unwrap();
    std::fs::write(world.join("players").join("carol.dat"), b"not nbt at all").unwrap();
    put_player(world, "dave", vec![stack(PAINTING_ITEM, &h(2), None)], vec![]);
    let u = scan::scan_world(world, NOW, &mut |_| {}).expect("a damaged world still scans");
    assert_eq!(u.count(&h(1)), 1, "the intact chunk counts");
    assert_eq!(u.count(&h(2)), 1, "the intact player file counts");
    assert_eq!(u.unreadable, 4, "two damaged chunks, the 100-byte region file and the player file that is not NBT (an empty region file is nothing)");
    assert!(scan::scan_world(&world.join("missing"), NOW, &mut |_| {}).is_err());
}

#[test]
fn a_world_with_nothing_scans_to_nothing_and_level_dat_player_counts_without_player_files() {
    let tmp = Tmp::new("empty");
    let u = scan::scan_world(&tmp.0, NOW, &mut |_| {}).unwrap();
    assert_eq!((u.files.len(), u.chunks, u.players, u.unreadable), (0, 0, 0, 0));
    // a single-player world: the player in level.dat
    let mut player = NbtCompound::new();
    player.put("Inventory", list(vec![stack(DISC_ITEM, &h(7), None)]));
    let mut data = NbtCompound::new();
    data.put("Player", Nbt::Compound(player));
    let mut root = NbtCompound::new();
    root.put("Data", Nbt::Compound(data));
    std::fs::write(tmp.0.join("level.dat"), mc_core::compression::gzip_compress(&nbt::write_ref(&JString::new(), &root).unwrap())).unwrap();
    let u = scan::scan_world(&tmp.0, NOW, &mut |_| {}).unwrap();
    assert_eq!(counts(&u, 7), [0, 0, 0, 1, 0]);
    assert_eq!(u.players, 1);
    // with a player file level.dat's copy is not counted again
    put_player(&tmp.0, "steve", vec![stack(DISC_ITEM, &h(7), None)], vec![]);
    let u = scan::scan_world(&tmp.0, NOW, &mut |_| {}).unwrap();
    assert_eq!(counts(&u, 7), [0, 0, 0, 1, 0]);
}

#[test]
fn uses_json_round_trips_and_a_bad_file_reads_as_no_scan() {
    let tmp = Tmp::new("json");
    fixture(&tmp.0);
    let mut u = scan::scan_world(&tmp.0, NOW, &mut |_| {}).unwrap();
    u.duration_ms = 1234;
    let dir = tmp.0.join("custom_art");
    u.save(&dir).unwrap();
    assert!(!dir.join("uses.json.tmp").exists(), "written by a rename");
    let back = Uses::load(&dir).expect("it reads back");
    assert_eq!(back, u);
    // the file names the kinds and the examples
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join("uses.json")).unwrap()).unwrap();
    assert_eq!(v["version"], 1);
    assert_eq!(v["files"][h(2)]["total"], 5);
    assert_eq!(v["files"][h(2)]["enders"], 1);
    assert!(v["files"][h(2)].get("paintings").is_none(), "a kind with no uses is not written");
    // a file of a newer version, junk, and no file are all "no scan"
    std::fs::write(dir.join("uses.json"), br#"{"version":2,"scanned_at":1,"files":{}}"#).unwrap();
    assert!(Uses::load(&dir).is_none());
    std::fs::write(dir.join("uses.json"), b"{{{").unwrap();
    assert!(Uses::load(&dir).is_none());
    std::fs::remove_file(dir.join("uses.json")).unwrap();
    assert!(Uses::load(&dir).is_none());
    // hashes that are not hashes are dropped on reading
    let junk = serde_json::json!({"version": 1, "scanned_at": 5, "files": {"abc": {"total": 1}, h(3): {"total": 2, "containers": 2}}});
    let r = Uses::from_json(&junk).unwrap();
    assert_eq!(r.files.len(), 1);
    assert_eq!(r.files[&h(3)], FileUses { counts: [0, 2, 0, 0, 0], examples: vec![] });
    assert_eq!(UseKind::ALL.map(UseKind::key), ["paintings", "containers", "entities", "players", "enders"]);
}

// ------------------------------------------------------------------------------------------------ prune

fn art_state(dir: &Path) -> ArtState {
    let mut a = ArtState::open(dir.join("custom_art"), ArtConfig::default()).expect("the store opens");
    a.clock = Some(NOW);
    a
}

fn add(a: &mut ArtState, n: u8, created: u64, owner: &str, meta: Meta) -> String {
    let hash = h(n);
    let dir = a.store().unwrap().dir().to_path_buf();
    write_blob(&dir, &hash, meta.kind(), &[n; 10]).unwrap();
    a.store_mut().unwrap().add(Row::new(hash.clone(), meta, owner, created, 10, format!("art {n}"))).unwrap();
    hash
}

fn uses_with(a: &mut ArtState, scanned_at: u64, used: &[u8], unreadable: u64) {
    let mut u = Uses { scanned_at, unreadable, ..Uses::default() };
    for n in used {
        u.record(&h(*n), UseKind::Container, || "overworld 1,1,1".into());
    }
    a.set_uses(u).unwrap();
}

const P: Meta = Meta::Painting { w: 1, h: 1, px: 16 };
const D: Meta = Meta::Disc { seconds: 30, signal: 3 };

#[test]
fn prune_moves_only_old_unused_live_files_to_the_trash() {
    let tmp = Tmp::new("prune");
    let mut a = art_state(&tmp.0);
    let used = add(&mut a, 1, NOW - 30 * DAY, "alice", P);
    let old_unused = add(&mut a, 2, NOW - 10 * DAY, "alice", P);
    let old_disc = add(&mut a, 3, NOW - 9 * DAY, "bob", D);
    let three_days = add(&mut a, 4, NOW - 3 * DAY, "alice", P);
    let fallback_image = add(&mut a, 6, NOW - 20 * DAY, "alice", P);
    let stand_in = add(&mut a, 7, NOW - 20 * DAY, "alice", P);
    let trashed = add(&mut a, 8, NOW - 20 * DAY, "alice", P);
    a.store_mut().unwrap().trash(&trashed, "alice", NOW - DAY).unwrap();
    // file 2 shows file 7 instead when it is removed; file 6 is the painting fallback
    a.store_mut().unwrap().set_instead(&old_unused, Some(stand_in.clone())).unwrap();
    a.command(&["fallback".into(), "painting".into(), "image".into(), fallback_image.clone()], &|_| false).unwrap();
    // (a scan one day old at most: this one is 8 days old, so prune refuses until it is fresh)
    uses_with(&mut a, NOW - 8 * DAY, &[1], 0);
    let err = a.prune_plan(7).unwrap_err();
    assert!(err.contains("hours old"), "{err}");
    uses_with(&mut a, NOW - 100, &[1], 0);
    let plan = a.prune_plan(7).expect("a fresh scan");
    let names: Vec<&str> = plan.candidates.iter().map(|c| c.hash.as_str()).collect();
    assert_eq!(names, [old_unused.as_str(), old_disc.as_str()], "oldest first; nothing used, recent, a fallback, a stand-in or already trashed: {plan:?}");
    assert_eq!((plan.used, plan.recent, plan.protected, plan.grace_days), (1, 1, 2, 7));
    assert_eq!(plan.bytes(), 20);
    // a shorter grace takes the 3-day-old file too, and a grace of 0 is a day at least
    assert_eq!(a.prune_plan(1).unwrap().candidates.len(), 3);
    assert_eq!(a.prune_plan(0).unwrap().grace_days, 1);
    // nothing moved so far
    assert!(a.store().unwrap().rows().filter(|r| r.state == State::Removed).count() == 1);
    assert_eq!(a.prune(&plan).unwrap(), 2);
    let dir = a.store().unwrap().dir().to_path_buf();
    for (hash, kind) in [(&old_unused, Kind::Painting), (&old_disc, Kind::Disc)] {
        let r = a.store().unwrap().row(hash).unwrap();
        assert_eq!((r.state, r.removed_by.as_deref(), r.removed_at), (State::Removed, Some(BY_PRUNE), Some(NOW)));
        assert!(trash_path(&dir, hash, kind).unwrap().exists() && !blob_path(&dir, hash, kind).unwrap().exists(), "the blob moved to the trash");
    }
    for keep in [&used, &three_days, &fallback_image, &stand_in] {
        assert_eq!(a.store().unwrap().row(keep).unwrap().state, State::Live, "{keep}");
    }
    // the owners can bring a pruned file back (My Art), another player cannot
    let alice = Who { conn: 1, name: "alice", op: false };
    let mallory = Who { conn: 2, name: "mallory", op: false };
    let hash = ch::unhex(&old_unused).unwrap();
    assert_eq!(a.restore_mine(&mallory, &hash).0, Code::NotAllowed);
    let list = a.my_list(&alice);
    let rows: Vec<_> = list.iter().flat_map(|m| if let ToClient::MyList { rows, .. } = m { rows.clone() } else { vec![] }).collect();
    assert!(rows.iter().any(|r| r.hash == hash && r.trashed), "the pruned file is in alice's list as trashed");
    assert_eq!(a.restore_mine(&alice, &hash).0, Code::Ok);
    assert_eq!(a.store().unwrap().row(&old_unused).unwrap().state, State::Live);
    // a second prune has nothing left (the restored file is 10 days old but the scan is unchanged: it is a candidate again)
    let again = a.prune_plan(7).unwrap();
    assert_eq!(again.candidates.len(), 1);
}

#[test]
fn prune_refuses_without_a_scan_with_an_old_one_or_one_that_missed_something() {
    let tmp = Tmp::new("refuse");
    let mut a = art_state(&tmp.0);
    add(&mut a, 1, NOW - 30 * DAY, "alice", P);
    assert!(a.prune_plan(7).unwrap_err().contains("no scan"));
    uses_with(&mut a, NOW - DAY - 10, &[], 0);
    assert!(a.prune_plan(7).unwrap_err().contains("run art scan again"));
    uses_with(&mut a, NOW - 10, &[], 2);
    assert!(a.prune_plan(7).unwrap_err().contains("could not read 2"));
    uses_with(&mut a, NOW - 10, &[], 0);
    assert_eq!(a.prune_plan(7).unwrap().candidates.len(), 1);
    // the commands say the same, and Custom Art off says so
    let r = a.command(&["prune".into(), "confirm".into(), "soon".into()], &|_| false);
    assert!(r.unwrap_err().starts_with("Usage: art"));
    assert!(ArtState::disabled().prune_plan(7).is_err());
}

#[test]
fn art_prune_lists_first_and_moves_only_with_confirm() {
    let tmp = Tmp::new("cmd");
    let mut a = art_state(&tmp.0);
    let h1 = add(&mut a, 1, NOW - 30 * DAY, "alice", P);
    add(&mut a, 2, NOW - 30 * DAY, "bob", D);
    uses_with(&mut a, NOW - 5, &[2], 0);
    let run = |a: &mut ArtState, words: &[&str]| a.command(&words.iter().map(|s| s.to_string()).collect::<Vec<_>>(), &|_| false);
    let out = run(&mut a, &["prune"]).unwrap();
    assert!(!out.changed);
    assert_eq!(out.lines.len(), 3, "{:?}", out.lines);
    assert_eq!(out.lines[0], format!("[art] prune_file hash={h1} kind=painting bytes=10 created={} owners=alice title=art 1", NOW - 30 * DAY));
    assert_eq!(out.lines[1], "[art] prune files=1 bytes=10 grace_days=7 used=1 recent=0 protected=0");
    assert!(out.lines[2].contains("Run 'art prune confirm'"));
    assert_eq!(a.store().unwrap().row(&h1).unwrap().state, State::Live, "the dry run moved nothing");
    let out = run(&mut a, &["prune", "14", "confirm"]).unwrap();
    assert_eq!(out.lines, ["[art] pruned files=1 bytes=10"]);
    assert!(out.changed);
    assert_eq!(a.store().unwrap().row(&h1).unwrap().state, State::Removed);
    let out = run(&mut a, &["prune", "confirm"]).unwrap();
    assert_eq!(out.lines, ["[art] pruned files=0 bytes=0"]);
    assert!(!out.changed);
    // art info and art list show the count once a scan exists
    let info = run(&mut a, &["info", &h(2)]).unwrap().lines;
    assert!(info[0].contains(" uses=1 title=art 2"), "{}", info[0]);
    let info = run(&mut a, &["info", &h1]).unwrap().lines;
    assert!(info[0].contains(" uses=0 title=art 1"), "{}", info[0]);
    let list = run(&mut a, &["list", "bob"]).unwrap().lines;
    assert!(list[1].contains(" uses=1 "), "{list:?}");
}

#[test]
fn the_my_art_list_carries_the_use_count_once_a_scan_knows_it() {
    let tmp = Tmp::new("mine");
    let mut a = art_state(&tmp.0);
    let h1 = add(&mut a, 1, NOW - DAY, "alice", P);
    let alice = Who { conn: 1, name: "alice", op: false };
    let uses = |a: &ArtState| -> Vec<u32> { a.my_list(&alice).iter().flat_map(|m| if let ToClient::MyList { rows, .. } = m { rows.iter().map(|r| r.uses).collect() } else { vec![] }).collect() };
    assert_eq!(uses(&a), [ch::USES_UNKNOWN], "no scan: unknown");
    assert_eq!(a.uses_of(&h1), None);
    let mut u = Uses { scanned_at: NOW, ..Uses::default() };
    u.record(&h1, UseKind::Painting, || "overworld 1,2,3".into());
    u.record(&h1, UseKind::Entity, || "overworld 4,5,6".into());
    a.set_uses(u).unwrap();
    assert_eq!(uses(&a), [2]);
    // a new file after the scan reads 0 (a scan knows everything it could read; prune's age rule protects new files)
    add(&mut a, 2, NOW, "alice", P);
    assert_eq!(a.uses_of(&h(2)), Some(0));
    // it is read again when the world opens
    let b = art_state(&tmp.0);
    assert_eq!(b.uses_of(&h1), Some(2));
}

// ------------------------------------------------------------------------------------------------ a running server

fn server(world: &Path, art: bool) -> Server {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut w = started.world;
    w.spawn_animals = false;
    w.do_mob_spawning = false;
    let mut server = Server::new(w, 3, 20, 16);
    server.net().player_dir = Some(world.join("players"));
    if art {
        server.net().art = art_state(world);
    }
    server
}

fn console(server: &mut Server, line: &str) -> Vec<String> {
    server.net().console_lines.clear();
    let t = server.net().ticks;
    mc_server::console::run(server, line, t);
    server.net().console_lines.clone()
}

#[test]
fn art_scan_says_so_with_custom_art_off_and_without_a_world_folder() {
    let tmp = Tmp::new("off");
    let mut s = server(&tmp.0, false);
    assert!(console(&mut s, "art scan")[0].contains("commands.generic.notFound"));
    let mut s = server(&tmp.0, true);
    s.net().player_dir = None;
    assert!(console(&mut s, "art scan")[0].contains("no world folder"));
    assert!(s.net().art_scan.is_none());
}

#[test]
fn a_running_server_reads_loaded_chunks_and_online_players_from_memory_and_keeps_ticking() {
    let tmp = Tmp::new("live");
    let world = tmp.0.join("world");
    let mut s = server(&world, true);
    // a player online with art in the inventory and the ender chest
    let idx = s.login("alice");
    for _ in 0..3 {
        s.tick();
    }
    let tag = |n: u8| PaintingTag { hash: h(n), w: 1, h: 1, title: "t".into(), author: "a".into(), clear: false };
    s.with_net(|net, world| {
        let eid = net.players[idx].eid;
        let Some(Entity::Player(p)) = world.entity_map.get_mut(&eid) else { panic!("alice is in the world") };
        p.inventory.items[0] = Some(tag(1).to_stack());
        p.ender_items[0] = Some(tag(2).to_stack());
    });
    // the memory side: a chest and a dropped item in the spawn chunk
    let spawn = s.with_net(|_, world| {
        let (sx, _, sz) = world.spawn_point;
        let y = world.get_surface_height(sx, sz) + 3;
        world.set_block_with_metadata(sx, y, sz, 54, 0, 3);
        world.chest_set_item(sx, y, sz, 0, tag(3).to_stack());
        world.add_entity(Entity::Item(ItemEntity::new(sx as f64 + 0.5, y as f64 + 2.0, sz as f64 + 0.5, tag(4).to_stack())));
        (sx, y, sz)
    });
    // the files: stale copies of what memory holds (they must NOT count), and a big offline world (256 + 256 chunks) that must
    let (loaded, one) = s.with_net(|_, world| {
        let keys = world.loaded_chunk_keys();
        (keys.len(), keys[0])
    });
    let mut stale_chest = tile("Chest", one.0 * 16 + 1, 64, one.1 * 16 + 1);
    stale_chest.put("Items", list(vec![stack(PAINTING_ITEM, &h(7), None)]));
    put_region(&world, 0, one.0 >> 5, one.1 >> 5, &region(&[(one.0 & 31, one.1 & 31, chunk_root(one.0, one.1, vec![], vec![stale_chest]))]));
    let big: Vec<(i32, i32, NbtCompound)> = (0..256)
        .map(|i| {
            let (x, z) = (i % 16, i / 16);
            let mut c = tile("Chest", x, 64, z);
            c.put("Items", list(vec![stack(PAINTING_ITEM, &h(8), None)]));
            (x, z, chunk_root(x, z, vec![], vec![c]))
        })
        .collect();
    put_region(&world, 0, 200, 200, &region(&big));
    put_region(&world, 1, 3, 3, &region(&big));
    put_player(&world, "alice", vec![stack(PAINTING_ITEM, &h(9), None)], vec![]); // alice's file lags: online players are read from memory
    put_player(&world, "bob", vec![stack(PAINTING_ITEM, &h(10), None)], vec![]); // bob is offline: his file counts

    let out = console(&mut s, "art scan");
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(out[0].starts_with("[art] scan started regions=3 loaded_chunks=") && out[0].ends_with("players=1"), "{}", out[0]);
    assert!(console(&mut s, "art scan")[0].starts_with("A scan is already running"));
    let needed = loaded.div_ceil(scan::CHUNKS_PER_TICK);
    assert!(needed >= 2, "the test world has enough loaded chunks to need several ticks: {loaded}");

    // tick until it is over: the world must keep ticking (one chunk budget per tick) and never stall
    let mut lines = Vec::new();
    let (mut ticks, mut slowest) = (0usize, std::time::Duration::ZERO);
    let t0 = s.net().ticks;
    while s.net().art_scan.is_some() {
        let t = std::time::Instant::now();
        s.tick();
        slowest = slowest.max(t.elapsed());
        ticks += 1;
        lines.append(&mut s.net().console_lines);
        assert!(ticks < 5000, "the scan never finished");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(s.net().ticks - t0, ticks as i32, "every tick ran");
    assert!(ticks >= needed, "the loaded chunks are read a few a tick, not all at once: {ticks} ticks for {loaded} chunks");
    assert!(slowest < std::time::Duration::from_millis(1500), "no tick stalled: {slowest:?}");
    let done = lines.iter().find(|l| l.starts_with("[art] scan done")).unwrap_or_else(|| panic!("a done line in {lines:?}"));
    assert!(done.contains("unreadable=0"), "{done}");
    assert!(lines.iter().any(|l| l == "[art] saved"));

    let u = s.net().art.uses().expect("the result is kept").clone();
    assert_eq!(counts(&u, 1), [0, 0, 0, 1, 0], "alice's inventory, from memory");
    assert_eq!(counts(&u, 2), [0, 0, 0, 0, 1], "alice's ender chest, from memory");
    assert_eq!(counts(&u, 3), [0, 1, 0, 0, 0], "the chest, from memory: {spawn:?}");
    assert_eq!(counts(&u, 4), [0, 0, 1, 0, 0], "the dropped item, from memory");
    assert_eq!(u.count(&h(7)), 0, "the stale copy of a loaded chunk on disk is not counted");
    assert_eq!(u.count(&h(9)), 0, "alice's lagging file is not counted: she is online");
    assert_eq!(u.count(&h(10)), 1, "bob's file is");
    assert_eq!(u.count(&h(8)), 512, "the offline regions, from the files");
    assert!(u.memory_chunks > 0 && u.memory_chunks as usize <= loaded && u.chunks >= u.memory_chunks + 512, "{u:?}");
    assert_eq!(u.players, 2, "alice from memory, bob from his file");
    // uses.json is what the Server Manager reads
    let on_disk = Uses::load(&world.join("custom_art")).expect("uses.json was written");
    assert_eq!(on_disk.count(&h(8)), 512);
    // and a second scan can start now
    assert!(console(&mut s, "art scan")[0].starts_with("[art] scan started"));
}

#[test]
fn a_scan_that_outlives_the_server_ends_quietly() {
    let tmp = Tmp::new("drop");
    fixture(&tmp.0.join("world"));
    let mut s = server(&tmp.0.join("world"), true);
    console(&mut s, "art scan");
    assert!(s.net().art_scan.is_some());
    // the server goes away before the memory side is handed over: the worker thread must not hang or panic the process
    drop(s);
    std::thread::sleep(std::time::Duration::from_millis(50));
}

// ------------------------------------------------------------------------------------------------ audit 1115: the deep / tall bands

/// A band blob as a chunk writes it (MCRS.Deep / MCRS.High): a zlib NBT with its own TileEntities and Entities.
fn band_blob(entities: Vec<NbtCompound>, tiles: Vec<NbtCompound>) -> Vec<u8> {
    let mut root = NbtCompound::new();
    root.put("Sections", list(vec![]));
    root.put("TileEntities", list(tiles));
    root.put("Entities", list(entities));
    let bytes = nbt::write_ref(&JString::from(""), &root).unwrap();
    mc_core::compression::zlib_compress(&bytes)
}

fn with_bands(deep: Vec<u8>, high: Option<Vec<u8>>) -> NbtCompound {
    let mut level = NbtCompound::new();
    level.put("MCRS.Deep", Nbt::ByteArray(deep));
    if let Some(h) = high {
        level.put("MCRS.High", Nbt::ByteArray(h));
    }
    let mut root = NbtCompound::new();
    root.put("Level", Nbt::Compound(level));
    root
}

#[test]
fn art_in_the_deep_and_tall_bands_counts_and_a_broken_blob_is_unreadable() {
    let mut chest = tile("Chest", 4, -10, 4);
    chest.put("Items", list(vec![slotted(stack(PAINTING_ITEM, &h(7), None), 0)]));
    let mut painting = entity("Painting", 8.0, 300.0, 8.0);
    let mut art = NbtCompound::new();
    art.put("Hash", text(&h(8)));
    painting.put("CustomArt", Nbt::Compound(art));
    let root = with_bands(band_blob(vec![], vec![chest]), Some(band_blob(vec![painting], vec![])));
    let mut u = Uses::default();
    scan::scan_chunk_root(&root, 0, 0, 0, &mut u);
    assert_eq!(u.count(&h(7)), 1, "the chest at y -10");
    assert_eq!(u.count(&h(8)), 1, "the painting at y 300");
    assert_eq!(u.unreadable, 0);
    // a blob that does not inflate is counted, so a prune refuses
    let mut u2 = Uses::default();
    scan::scan_chunk_root(&with_bands(vec![1, 2, 3, 4], None), 0, 0, 0, &mut u2);
    assert_eq!(u2.unreadable, 1);
}
