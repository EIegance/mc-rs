//! FALLBACKS F6 (`docs/extensions/fallbacks/SPEC.md`): the rollback, end to end. A world saved by the NEW build holds every non-vanilla block, item and block entity
//! (the 20 block ids and 23 item ids of `fallback::BLOCKS` / `ITEMS`, the Sonar's tile entity, a barrel's `Chest`), chests, a player
//! inventory and dropped items full of new items, a Custom Painting, a villager's `Vox` record, an entity and a tile entity no build here knows, pending ticks of new
//! blocks. Then an OLDER build (`fallback::set_older_build`: the registries lack all of those ids, the Sonar tile entity and the Custom Painting; no VOX) loads it, ticks
//! it with water, explosions and a walking villager beside the unknown blocks, serves a vanilla and a full-support client, and saves. The NEW build then loads it
//! again: everything the first save held is byte-identical. One test function: the older-build mask and the world rows are process-wide.
//! (Zlib region files only; zstd is a later package.)

use mc_core::block_entity::{BlockEntity, ChestBlockEntity};
use mc_core::chunk::{KeptBlockEntity, TickEntry};
use mc_core::custom_art::tag::PaintingTag;
use mc_core::entity::{Entity, HangingEntity, HangingKind, ItemEntity};
use mc_core::fallback;
use mc_core::item::ItemStack;
use mc_core::nbt::{self, Nbt, NbtCompound};
use mc_core::world::World;
use mc_jvm::JString;
use mc_net::packets::{BlockEntityUpdate, CustomPayload, EntityData, InventoryMenuContent, OpenInventoryMenu, RAW_CHUNK_MARKER};
use mc_net::packets_gen::{BlockUpdate, EntityEquipment, InventoryMenuSlotContent};
use mc_net::{In, Out, Packet};
use mc_server::host::{Host, HostConfig};
use mc_server::{Sent, Server};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

struct Temp(PathBuf);
impl Temp {
    fn new() -> Temp {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("mc-f6-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Clears the older-build mask however the test ends.
struct Older;
impl Older {
    fn on() -> Older {
        fallback::set_older_build(true);
        Older
    }
}
impl Drop for Older {
    fn drop(&mut self) {
        fallback::set_older_build(false);
    }
}

/// An id no build knows (a placeholder in both), another below 256, and the item ids no build knows.
const FUTURE_BLOCK: i32 = 3000;
const FUTURE_BLOCK_2: i32 = 255;
const FUTURE_ITEM: i32 = 30000;
const REDSTONE: i32 = 331;

const PLATFORM_Y: i32 = 70;
const Y: i32 = PLATFORM_Y + 1;

fn config(dir: &Path, older: bool) -> HostConfig {
    HostConfig {
        seed: 4242,
        generate_structures: false,
        level_type: "flat".into(),
        spawn_animals: false,
        monsters: false,
        clock_seed: Some(7),
        // (the older build has no VOX)
        villagers: (!older).then(|| std::sync::Arc::new(mc_core::vox_ext::VoxConfig::default())),
        ..HostConfig::integrated(dir.join("world"), "f6", 1, 0, dir.to_path_buf())
    }
}

fn bytes(c: &NbtCompound) -> Vec<u8> {
    nbt::write_ref(&JString::new(), c).expect("encodes")
}

fn stack(id: i32, size: i32, damage: i32, tagged: bool) -> ItemStack {
    let mut s = ItemStack::new(id, size, damage);
    if tagged {
        let mut tag = NbtCompound::new();
        tag.put("Future", Nbt::String(JString::from("kept")));
        tag.put("Level", Nbt::Int(7));
        s.nbt = Some(tag);
    }
    s
}

fn stack_bytes(s: &ItemStack) -> Vec<u8> {
    let mut c = NbtCompound::new();
    s.write_nbt(&mut c);
    bytes(&c)
}

/// (x, y, z, id, meta) of every new block placed: the 20 ids of the table in two rows, an id nobody knows twice.
fn layout() -> Vec<(i32, i32, i32, i32, i32)> {
    let mut v = Vec::new();
    for (i, r) in fallback::BLOCKS.iter().enumerate() {
        let (x, z) = if i < 10 { (2 + i as i32, 2) } else { (2 + (i as i32 - 10), 5) };
        v.push((x, Y, z, r.id, (i as i32 * 3) % 6));
    }
    v.push((13, Y, 2, FUTURE_BLOCK, 2));
    v.push((13, Y, 5, FUTURE_BLOCK_2, 3));
    v
}

fn at(id: i32) -> (i32, i32, i32) {
    let (x, y, z, ..) = *layout().iter().find(|c| c.3 == id).expect("placed");
    (x, y, z)
}

const CHEST: (i32, i32, i32) = (14, Y, 9);

/// A world with the new build's content: placed, saved by the caller.
fn build_world(host: &mut Host) {
    let w = &mut host.server.world;
    w.load_chunk(0, 0);
    for x in 0..16 {
        for z in 0..16 {
            w.set_block_with_metadata(x, PLATFORM_Y, z, 3, 0, 2);
        }
    }
    for (x, y, z, id, meta) in layout() {
        w.set_block_with_metadata(x, y, z, id, meta, 2);
    }
    w.set_block_with_metadata(CHEST.0, CHEST.1, CHEST.2, 54, 2, 2);
    // (the platform is dirt: the wither rose of the new build must find its soil; a real older build has no code that pops it)
    // block entities: a barrel's chest, the Sonar's own kind, a chest of a vanilla block with new items, a tile entity nobody knows
    let mut barrel = ChestBlockEntity::default();
    barrel.inventory[0] = Some(stack(2400, 1, 0, true));
    barrel.inventory[1] = Some(stack(207, 5, 0, false));
    barrel.inventory[2] = Some(stack(FUTURE_BLOCK, 2, 4, true));
    barrel.inventory[3] = Some(stack(1, 3, 0, false));
    barrel.inventory[4] = Some(stack(FUTURE_ITEM, 64, 9, true));
    let mut chest = ChestBlockEntity::default();
    chest.inventory[0] = Some(stack(200, 3, 0, false));
    chest.inventory[1] = Some(stack(2401, 1, 0, true));
    chest.inventory[2] = Some(stack(FUTURE_BLOCK, 7, 1, false));
    chest.inventory[26] = Some(stack(2402, 1, 0, true));
    let sonar = BlockEntity::Sonar(mc_core::sonar::SonarBlockEntity { fuel: Some(ItemStack::new(REDSTONE, 12, 0)), burn: 50, reping: 20 });
    {
        let c = w.chunk_mut(0, 0).expect("loaded");
        let (b, s) = (at(207), at(240));
        c.add_block_entity(BlockEntity::Chest(barrel), b.0, b.1, b.2).expect("stored");
        c.add_block_entity(sonar, s.0, s.1, s.2).expect("stored");
        c.add_block_entity(BlockEntity::Chest(chest), CHEST.0, CHEST.1, CHEST.2).expect("stored");
        let f = at(FUTURE_BLOCK);
        let mut future = NbtCompound::new();
        future.put("id", Nbt::String(JString::from("FutureTile")));
        future.put("x", Nbt::Int(f.0));
        future.put("y", Nbt::Int(f.1));
        future.put("z", Nbt::Int(f.2));
        future.put("Data", Nbt::Int(77));
        c.kept_block_entities.push(KeptBlockEntity { x: f.0, y: f.1, z: f.2, nbt: future });
    }
    // pending ticks of new blocks (far in the future: they must wait, in either build)
    for id in [203, 240, FUTURE_BLOCK] {
        let p = at(id);
        let time = w.time + 100_000;
        w.add_scheduled_tick(TickEntry { block: id, x: p.0, y: p.1, z: p.2, time, priority: 0 });
    }
    // dropped items of new ids, resting on the platform away from the explosion of the older build's session
    for (k, s) in [stack(2400, 2, 0, true), stack(207, 4, 0, false), stack(FUTURE_ITEM, 9, 3, true)].into_iter().enumerate() {
        assert!(w.add_entity(Entity::Item(ItemEntity::new(11.5 + k as f64 * 0.5, f64::from(Y), 13.5, s))));
    }
    // a Custom Painting
    let mut h = HangingEntity::bare(true, 11);
    h.kind = HangingKind::CustomPainting {
        art: PaintingTag { hash: "0123456789abcdef".repeat(4), w: 2, h: 1, title: "Future".into(), author: "builder".into(), clear: false },
    };
    h.dir = 2;
    h.block_x = 8;
    h.block_y = Y + 3;
    h.block_z = 15;
    h.base.set_position(8.5, f64::from(Y + 3), 15.9);
    let saved = mc_core::entity_nbt::write_entity(&Entity::Hanging(h)).expect("saved");
    let painting = w.read_entity(&saved).expect("a Custom Painting reads in the new build");
    assert!(w.add_entity(painting));
    // a villager with a VOX record, one with a record of a (made-up) profession
    let mut m = w.new_villager(0, 14.5, f64::from(Y), 14.5);
    World::set_position_and_angles(&mut m.base, &mut m.living, 14.5, f64::from(Y), 14.5, 0.0, 0.0);
    let mut vox = mc_core::vox_ext::VoxVillager::fresh(3);
    vox.prof = mc_core::vox_ext::Prof::Armorer;
    vox.level = 3;
    vox.inventory = vec![ItemStack::new(297, 5, 0), ItemStack::new(391, 2, 0)];
    let mut saved = mc_core::entity_nbt::write_entity(&Entity::PathMob(m)).expect("saved");
    saved.put("Vox", Nbt::Compound(mc_core::world::vox::nbt::vox_to_nbt(&vox)));
    let villager = w.read_entity(&saved).expect("loads");
    assert!(w.add_entity(villager));
    // an entity no build here knows
    let mut future = NbtCompound::new();
    future.put("id", Nbt::String(JString::from("FutureMob")));
    future.put("Health", Nbt::Short(9));
    future.put("Mood", Nbt::String(JString::from("curious")));
    w.foreign_entities.entry((0, 0)).or_default().push(future);
}

/// Everything the new build stored that must come back byte for byte.
#[derive(Debug, PartialEq, Default)]
struct Snap {
    cells: BTreeMap<(i32, i32, i32), (i32, i32)>,
    tiles: BTreeMap<(i32, i32, i32), Vec<u8>>,
    ticks: BTreeSet<(i32, i32, i32, i32)>,
    items: Vec<Vec<u8>>,
    painting: Vec<Vec<u8>>,
    vox: Vec<Vec<u8>>,
    foreign: Vec<Vec<u8>>,
    players: BTreeMap<String, Vec<u8>>,
    file: String,
}

fn snap(host: &mut Host, players: &[&str]) -> Snap {
    let mut s = Snap::default();
    let w = &mut host.server.world;
    w.load_chunk(0, 0);
    for (x, y, z, ..) in layout() {
        s.cells.insert((x, y, z), (w.get_block(x, y, z), w.get_block_metadata(x, y, z)));
    }
    let level = w.chunk(0, 0).expect("loaded").write_nbt(0, true, &[]);
    if let Some(Nbt::List(l)) = level.get("TileEntities") {
        for e in &l.elements {
            if let Nbt::Compound(c) = e {
                s.tiles.insert((c.get_int("x").unwrap(), c.get_int("y").unwrap(), c.get_int("z").unwrap()), bytes(c));
            }
        }
    }
    s.ticks = w.scheduled_ticks().filter(|t| t.block > 173).map(|t| (t.block, t.x, t.y, t.z)).collect();
    for e in w.entity_map.values() {
        match e {
            Entity::Item(i) if i.stack.id > 173 => s.items.push(stack_bytes(&i.stack)),
            Entity::Hanging(h) if matches!(h.kind, HangingKind::CustomPainting { .. }) => s.painting.push(bytes(&mc_core::entity_nbt::write_entity(e).expect("saved"))),
            Entity::PathMob(_) => {
                if let Some(c) = mc_core::entity_nbt::write_entity(e).expect("saved").get_compound("Vox") {
                    s.vox.push(bytes(c));
                }
            }
            _ => {}
        }
    }
    s.items.sort();
    s.foreign = w.foreign_entities.get(&(0, 0)).into_iter().flatten().map(bytes).collect();
    s.foreign.sort();
    for name in players {
        let Ok(b) = std::fs::read(host.dir.join("players").join(format!("{name}.dat"))) else { continue };
        let root = nbt::read_compressed(&b).expect("a player file");
        let mut only = NbtCompound::new();
        only.put("Inventory", root.compound.get("Inventory").expect("inventory").clone());
        s.players.insert((*name).to_string(), bytes(&only));
    }
    s.file = std::fs::read_to_string(fallback::world_file::path(&host.dir)).unwrap_or_default();
    s
}

// ---------------------------------------------------------------------------------------------------------------- the clients

fn raw(p: &dyn Packet) -> Vec<u8> {
    let mut o = Out::new();
    p.write(&mut o).expect("the packet encodes");
    let mut bytes = vec![p.id()];
    bytes.extend_from_slice(&o.buf);
    bytes
}

fn custom(server: &mut Server, idx: usize, channel: &str, data: Vec<u8>) {
    let pk = CustomPayload { channel: mc_net::JString::from(channel), size: data.len() as i32, data: Some(data) };
    let t = server.net().ticks + 1;
    server.queue_incoming(idx, t, raw(&pk));
}

/// A client of the new build: its `REGISTER` and the `MCRS|Ids` announcement.
fn register_full(server: &mut Server, idx: usize) {
    let channels = vec![mc_net::ext_channel::CHANNEL, mc_net::sonar_channel::CHANNEL, mc_net::ids_channel::CHANNEL];
    custom(server, idx, "REGISTER", mc_net::ench_channel::register_list(&channels));
    custom(server, idx, mc_net::ids_channel::CHANNEL, mc_net::ids_channel::encode(fallback::FLOOR_LEVEL));
}

fn ids_of(data: &[u8], sections: u16, upper: u16, sky: bool) -> BTreeSet<i32> {
    let n = sections.count_ones() as usize;
    let add_base = n * (4096 + 2048 + 2048 + if sky { 2048 } else { 0 });
    let (mut out, mut a) = (BTreeSet::new(), 0usize);
    for k in 0..n {
        let s = (0..16).filter(|s| sections >> s & 1 != 0).nth(k).expect("a section");
        let has_add = upper >> s & 1 != 0;
        let add_at = add_base + a * 2048;
        if has_add {
            a += 1;
        }
        for i in 0..4096 {
            let hi = if has_add { i32::from(data[add_at + i / 2] >> ((i & 1) * 4) & 15) } else { 0 };
            out.insert(i32::from(data[k * 4096 + i]) | hi << 8);
        }
    }
    out
}

fn inflated(c: &[u8], cap: usize) -> Vec<u8> {
    if c.first() == Some(&RAW_CHUNK_MARKER) {
        return c[1..].to_vec();
    }
    let mut buf = vec![0u8; cap];
    let n = mc_core::compression::inflate_once(c, &mut buf).expect("inflates");
    buf.truncate(n);
    buf
}

fn read<P: Packet + Default>(b: &[u8]) -> P {
    let mut p = P::default();
    p.read(&mut In::new(b)).expect("decodes");
    p
}

/// What the packets of one client name: block ids, item ids, window types, tile entity kinds.
#[derive(Default, Debug)]
struct Named {
    blocks: BTreeSet<i32>,
    items: BTreeSet<i32>,
    windows: BTreeSet<i32>,
    tiles: BTreeSet<String>,
}

fn name(s: &Sent, into: &mut Named) {
    let b = s.bytes.as_deref().expect("kept");
    let item = |into: &mut Named, i: &Option<mc_net::NetItem>| {
        if let Some(i) = i {
            into.items.insert(i.id);
        }
    };
    match s.id {
        51 => {
            let sections = u16::from_be_bytes([b[9], b[10]]);
            let upper = u16::from_be_bytes([b[11], b[12]]);
            let size = i32::from_be_bytes(b[13..17].try_into().unwrap()) as usize;
            let (n7, n8) = (sections.count_ones() as usize, upper.count_ones() as usize);
            let data = inflated(&b[17..17 + size], n7 * 10240 + n8 * 2048 + 256);
            let sky = data.len() >= n7 * 10240 + n8 * 2048;
            into.blocks.extend(ids_of(&data, sections, upper, sky));
        }
        56 => {
            let n = i16::from_be_bytes([b[0], b[1]]) as usize;
            let size = i32::from_be_bytes(b[2..6].try_into().unwrap()) as usize;
            let light = b[6] != 0;
            let data = inflated(&b[7..7 + size], 196_864 * n);
            let meta = &b[7 + size..];
            let mut off = 0;
            for k in 0..n {
                let m = &meta[k * 12..k * 12 + 12];
                let (secs, up) = (u16::from_be_bytes([m[8], m[9]]), u16::from_be_bytes([m[10], m[11]]));
                let (c7, c8) = (secs.count_ones() as usize, up.count_ones() as usize);
                let len = 8192 * c7 + 256 + 2048 * c8 + if light { 2048 * c7 } else { 0 };
                into.blocks.extend(ids_of(&data[off..off + len], secs, up, light));
                off += len;
            }
        }
        53 => {
            into.blocks.insert(read::<BlockUpdate>(b).block);
        }
        52 => {
            let count = u16::from_be_bytes([b[8], b[9]]) as usize;
            for k in 0..count {
                let v = u16::from_be_bytes([b[14 + k * 4 + 2], b[14 + k * 4 + 3]]);
                into.blocks.insert(i32::from(v >> 4));
            }
        }
        103 => item(into, &read::<InventoryMenuSlotContent>(b).item),
        104 => read::<InventoryMenuContent>(b).items.iter().flatten().for_each(|i| item(into, i)),
        5 => item(into, &read::<EntityEquipment>(b).item),
        40 => {
            for e in read::<EntityData>(b).dataEntries.iter().flatten().flatten() {
                if let Some(mc_net::packets::SyncedValue::Item(i)) = &e.value {
                    item(into, i);
                }
            }
        }
        100 => {
            into.windows.insert(read::<OpenInventoryMenu>(b).type_);
        }
        132 => {
            if let Some(n) = read::<BlockEntityUpdate>(b).nbt {
                if let Some(id) = n.compound.get_string("id") {
                    into.tiles.insert(id.to_string());
                }
            }
        }
        _ => {}
    }
}

fn walk(server: &mut Server, idx: usize) -> Named {
    let mut n = Named::default();
    let sent: Vec<Sent> = server.net().players[idx].sent.clone();
    for s in &sent {
        name(s, &mut n);
    }
    n
}

fn known_item(id: i32) -> bool {
    id <= 173 || fallback::is_vanilla_item(id)
}

/// The players of the new build's session: each holds new items in the inventory (saved with the world).
fn give(host: &mut Host, idx: usize) {
    host.server.with_net(|net, w| {
        let eid = net.players[idx].eid;
        if let Some(Entity::Player(p)) = w.entity_map.get_mut(&eid) {
            // (the platform is far from a flat world's spawn: the players stand on it, so the world's chunks around it are the ones they are sent)
            World::set_position_and_angles(&mut p.base, &mut p.living, 7.5, f64::from(Y), 8.5, 0.0, 0.0);
            p.inventory.items[0] = Some(stack(2400, 3, 0, true));
            p.inventory.items[1] = Some(stack(200, 3, 0, false));
            p.inventory.items[2] = Some(stack(FUTURE_BLOCK, 2, 5, true));
            p.inventory.items[3] = Some(stack(240, 1, 0, false));
            p.inventory.items[4] = Some(stack(1, 8, 0, false));
            p.inventory.items[20] = Some(stack(FUTURE_ITEM, 64, 2, true));
        }
    });
}

fn finish(host: &mut Host) {
    host.save(true);
    host.wait_chunk_io();
}

#[test]
fn a_world_of_the_new_build_survives_an_older_build_and_comes_back_whole() {
    let tmp = Temp::new();
    const PLAYERS: [&str; 2] = ["vanilla", "full"];

    // 1. the new build writes the world: every non-vanilla id placed, the players holding new items
    {
        let mut host = Host::open(config(&tmp.0, false), |_, _| {}).expect("a new world");
        build_world(&mut host);
        for name in PLAYERS {
            let idx = host.server.login(name);
            give(&mut host, idx);
        }
        for _ in 0..3 {
            host.tick(|_| {});
        }
        host.server.save_players();
        finish(&mut host);
    }
    // (the baseline: what a plain new-build reload holds; the setup itself must be all there)
    let first = {
        let mut host = Host::open(config(&tmp.0, false), |_, _| {}).expect("reloads");
        let s = snap(&mut host, &PLAYERS);
        assert_eq!(s.cells.len(), layout().len());
        for (x, y, z, id, meta) in layout() {
            assert_eq!(s.cells[&(x, y, z)], (id, meta), "block {id} survives a plain reload");
        }
        for id in [207, 240, FUTURE_BLOCK] {
            assert!(s.tiles.contains_key(&at(id)), "the tile entity of block {id} is stored");
        }
        assert!(s.tiles.contains_key(&CHEST), "the chest with new items");
        assert_eq!((s.ticks.len(), s.items.len(), s.painting.len(), s.vox.len(), s.foreign.len(), s.players.len()), (3, 3, 1, 1, 1, 2), "{s:?}");
        assert!(s.file.contains("\"observer\"") && s.file.contains("\"custom_disc\""), "the world file declares the rows: {}", s.file);
        s
    };

    // 2. the OLDER build: it lacks all those ids; no panic, no loss, the right ids for the right clients
    let second = {
        let _older = Older::on();
        let mut host = Host::open(config(&tmp.0, true), |_, _| {}).expect("an older build opens the world");
        for r in &fallback::BLOCKS {
            assert!(fallback::is_placeholder_block(r.id), "the older build lacks block {}: the client draws it as the unknown block", r.id);
        }
        for r in &fallback::ITEMS {
            assert!(fallback::is_placeholder_item(r.id), "and item {}", r.id);
        }
        assert!(fallback::world_row(207).is_some() && fallback::world_item_row(2400).is_some(), "the world file's rows stand in for the ids it lacks");
        host.server.net().net_mode = false;
        host.server.net().arbitrary_attr_hashes = true;
        host.server.net().keep_bytes_up_to = 1 << 20;
        let vanilla = host.server.login("vanilla");
        let full = host.server.login("full");
        register_full(&mut host.server, full);
        // water running beside the unknown blocks, a blast among them, a villager walking into them
        {
            let w = &mut host.server.world;
            w.load_chunk(0, 0);
            w.set_block_with_metadata(6, Y, 3, 8, 0, 3);
            w.schedule_tick(6, Y, 3, 8, 1, 0);
            let mut m = w.new_villager(0, 5.5, f64::from(Y), 3.5);
            World::set_position_and_angles(&mut m.base, &mut m.living, 5.5, f64::from(Y), 3.5, 0.0, 0.0);
            assert!(w.add_entity(Entity::PathMob(m)));
            w.explode(None, 6.5, f64::from(Y) + 1.0, 3.5, 4.0);
            let painting_is_foreign = w.foreign_entities.get(&(0, 0)).is_some_and(|f| f.iter().any(|c| c.get_string("id").is_some_and(|i| i.to_string() == "Painting")));
            assert!(painting_is_foreign, "the Custom Painting is an entity this build cannot make: kept raw");
            assert!(!w.entity_map.values().any(|e| matches!(e, Entity::Hanging(h) if matches!(h.kind, HangingKind::CustomPainting { .. }))));
        }
        for t in 0..400 {
            host.tick(|_| {});
            if t == 200 {
                host.server.world.explode(None, 4.5, f64::from(Y) + 1.0, 4.0, 3.0);
            }
        }
        assert_eq!(host.server.net().players.len(), 2, "nobody was kicked");
        // the vanilla client met only what it knows; the full client the real ids (placeholders it draws as the unknown block)
        let v = walk(&mut host.server, vanilla);
        let spawn = host.server.world.spawn_point;
        let full_blocks = walk(&mut host.server, full).blocks;
        let kinds: BTreeSet<u8> = host.server.net().players[vanilla].sent.iter().map(|s| s.id).collect();
        assert!(v.blocks.contains(&3), "spawn {spawn:?}; vanilla blocks {:?}; full blocks {full_blocks:?}; vanilla packet ids {kinds:?}", v.blocks);
        assert!(v.blocks.iter().all(|b| *b <= 173), "a vanilla client was sent block ids {:?}", v.blocks);
        assert!(v.items.iter().all(|i| known_item(*i)), "a vanilla client was sent item ids {:?}", v.items);
        assert!(v.windows.iter().all(|w| !(12..=14).contains(w)), "{:?}", v.windows);
        assert!(!v.tiles.contains("Sonar"), "{:?}", v.tiles);
        for (id, to) in [(200, 98), (203, 23), (207, 54), (240, 25)] {
            assert!(v.blocks.contains(&to), "the stand-in of block {id} ({to}) reached the vanilla client: {:?}", v.blocks);
        }
        assert!(v.blocks.contains(&7), "the placeholder of an id nobody knows is bedrock for it");
        let f = walk(&mut host.server, full);
        for id in [200, 207, 233, 240, FUTURE_BLOCK] {
            assert!(f.blocks.contains(&id), "the full client is sent block {id} as it is: {:?}", f.blocks);
        }
        assert!(f.items.contains(&2400) && f.items.contains(&FUTURE_BLOCK) && f.items.contains(&FUTURE_ITEM), "{:?}", f.items);
        // the clients leave (saved), the world is saved
        for _ in 0..2 {
            let t = host.server.net().ticks;
            host.server.lost_connection(0, t);
        }
        finish(&mut host);
        assert!(host.server.world.chunk(0, 0).is_some());
        snap(&mut host, &PLAYERS)
    };
    // the older build's own view equals what was stored (the painting is raw there, the rest is as it was)
    assert_eq!(second.cells, first.cells, "no new block was lost or changed in the older build");
    assert_eq!(second.tiles, first.tiles, "no tile entity was lost");
    assert_eq!(second.ticks, first.ticks, "the pending ticks wait");
    assert_eq!(second.items, first.items, "no dropped item was lost");
    assert_eq!(second.vox, first.vox, "the Vox record is kept raw");
    assert_eq!(second.players, first.players, "the inventories are unchanged");
    assert_eq!(second.file, first.file, "the world file still declares every row");
    assert!(second.painting.is_empty() && first.foreign.iter().all(|f| second.foreign.contains(f)), "the foreign entity is kept");
    assert!(second.foreign.len() >= 2, "the Custom Painting is a raw entity there");

    // 3. the new build again: nothing lost
    let third = {
        let mut host = Host::open(config(&tmp.0, false), |_, _| {}).expect("the new build opens the world again");
        for r in &fallback::BLOCKS {
            assert!(!fallback::is_placeholder_block(r.id));
        }
        assert!(fallback::world_row(207).is_none(), "its own table again");
        snap(&mut host, &PLAYERS)
    };
    assert_eq!(third.cells, first.cells, "blocks");
    assert_eq!(third.tiles, first.tiles, "tile entities");
    assert_eq!(third.ticks, first.ticks, "pending ticks");
    assert_eq!(third.items, first.items, "dropped items");
    assert_eq!(third.painting, first.painting, "the Custom Painting is a real entity again, byte-equal");
    assert_eq!(third.vox, first.vox, "the Vox record");
    assert_eq!(third.foreign, first.foreign, "the unknown entity");
    assert_eq!(third.players, first.players, "the inventories");
    assert_eq!(third.file, first.file, "the world file");
}
