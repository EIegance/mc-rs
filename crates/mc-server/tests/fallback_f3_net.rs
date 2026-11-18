//! FALLBACKS F3 through the server: a mixed server with a vanilla client, a legacy Rust client, a full-support client and one that registers late, around new blocks, items and
//! windows. Every packet each one is sent is walked: the vanilla client meets only vanilla ids, the full client the real ones, nobody is kicked.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::{Entity, ItemEntity};
use mc_core::fallback;
use mc_core::item::ItemStack;
use mc_net::packets::{BlockEntityUpdate, CustomPayload, EntityData, InventoryMenuContent, OpenInventoryMenu, RAW_CHUNK_MARKER};
use mc_net::packets_gen::{BlockUpdate, EntityEquipment, InventoryMenuSlotContent};
use mc_net::{In, JString, Out, Packet};
use mc_server::{Sent, Server};
use std::collections::BTreeSet;

const STONECUTTER: i32 = 200;
const GLASS: i32 = 201;
const OBSERVER: i32 = 203;
const BARREL: i32 = 207;
const SONAR: i32 = 240;
const NOT_A_BLOCK: i32 = 3000;

fn server() -> Server {
    mc_core::sonar::set_active(true);
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 16);
    server.net().keep_bytes_up_to = 1 << 20;
    server.net().arbitrary_attr_hashes = true;
    server
}

fn raw(p: &dyn Packet) -> Vec<u8> {
    let mut o = Out::new();
    p.write(&mut o).expect("the packet encodes");
    let mut bytes = vec![p.id()];
    bytes.extend_from_slice(&o.buf);
    bytes
}

fn custom(server: &mut Server, idx: usize, channel: &str, data: Vec<u8>) {
    let pk = CustomPayload { channel: JString::from(channel), size: data.len() as i32, data: Some(data) };
    let t = server.net().ticks + 1;
    server.queue_incoming(idx, t, raw(&pk));
}

/// A Rust client of this level: its `REGISTER` (the Sonar and `MCRS|Ids` listed when `level` knows them) and, from the floor on, the `MCRS|Ids` announcement.
fn register(server: &mut Server, idx: usize, level: u32) {
    let mut channels = vec![mc_net::ext_channel::CHANNEL];
    if level >= fallback::LEGACY_LEVEL {
        // (a client with the VOX blocks registers the channel; `MCRS|Ext` alone is a client from before them, level 0)
        channels.push(mc_net::vox_channel::CHANNEL);
    }
    if level >= fallback::SONAR_LEVEL {
        channels.push(mc_net::sonar_channel::CHANNEL);
    }
    if level >= fallback::FLOOR_LEVEL {
        channels.push(mc_net::ids_channel::CHANNEL);
    }
    custom(server, idx, "REGISTER", mc_net::ench_channel::register_list(&channels));
    if level >= fallback::FLOOR_LEVEL {
        custom(server, idx, mc_net::ids_channel::CHANNEL, mc_net::ids_channel::encode(level));
    }
}

/// Every block id in a chunk's data (51 and the parts of 56).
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

/// What one packet names: block ids and item ids (a window type is checked on its own).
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
            let p: BlockUpdate = read(b);
            into.blocks.insert(p.block);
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

fn walk(server: &mut Server, idx: usize, from: usize) -> Named {
    let mut n = Named::default();
    let sent: Vec<Sent> = server.net().players[idx].sent[from..].to_vec();
    for s in &sent {
        name(s, &mut n);
    }
    n
}

fn known_item(id: i32) -> bool {
    id <= 173 || fallback::is_vanilla_item(id)
}

/// The world: new blocks around the spawn, high above the ground (every one in a section of its own chunk).
fn build(server: &mut Server) -> (i32, i32, i32) {
    server.with_net(|_, w| {
        let (sx, sz) = (w.spawn_point.0, w.spawn_point.2);
        let y = 100;
        for (k, (id, meta)) in [(STONECUTTER, 0), (GLASS, 3), (OBSERVER, 13), (BARREL, 0), (SONAR, 5), (NOT_A_BLOCK, 2), (233, 0)].into_iter().enumerate() {
            w.set_block_with_metadata(sx + k as i32, y, sz + 3, id, meta, 3);
        }
        (sx, y, sz + 3)
    })
}

fn give(server: &mut Server, idx: usize) {
    server.with_net(|net, w| {
        let eid = net.players[idx].eid;
        if let Some(Entity::Player(p)) = w.entity_map.get_mut(&eid) {
            for (k, id) in [STONECUTTER, 2400, NOT_A_BLOCK, GLASS, 1].into_iter().enumerate() {
                p.inventory.items[k] = Some(ItemStack::new(id, 3, 0));
            }
            p.inventory.cursor = Some(ItemStack::new(2401, 1, 0));
        }
        let _ = &net;
    });
}

#[test]
fn a_mixed_server_sends_each_client_the_ids_it_knows() {
    let mut server = server();
    let (bx, by, bz) = build(&mut server);
    let vanilla = server.login("vanilla");
    let legacy = server.login("legacy");
    let full = server.login("full");
    let late = server.login("late");
    // the full and the legacy client register at the login; the late one after the first chunks went out
    register(&mut server, legacy, fallback::LEGACY_LEVEL);
    register(&mut server, full, fallback::FLOOR_LEVEL);
    for _ in 0..4 {
        server.tick();
    }
    let late_from = server.net().players[late].sent.len();
    register(&mut server, late, fallback::FLOOR_LEVEL);
    for _ in 0..40 {
        server.tick();
    }
    for idx in [vanilla, legacy, full, late] {
        give(&mut server, idx);
    }
    // a placed block (53), three together (52), a dropped item next to everybody (23 + 40), the new windows used by everybody
    server.with_net(|_, w| {
        w.set_block_with_metadata(bx, by + 1, bz, GLASS, 0, 3);
        for k in 0..3 {
            w.set_block_with_metadata(bx + k, by + 2, bz, if k == 1 { OBSERVER } else { STONECUTTER }, 5, 3);
        }
        let (sx, sz) = (w.spawn_point.0 as f64, w.spawn_point.2 as f64);
        w.add_entity(Entity::Item(ItemEntity::new(sx + 0.5, 90.0, sz + 0.5, ItemStack::new(GLASS, 4, 0))));
    });
    for idx in [vanilla, legacy, full, late] {
        server.with_net(|net, w| net.open_stonecutter(w, idx, (bx, by, bz)));
    }
    for _ in 0..30 {
        server.tick();
    }

    // the vanilla client: nothing it does not know, in any packet, from its first
    let n = walk(&mut server, vanilla, 0);
    assert!(n.blocks.iter().all(|b| *b <= 173), "a vanilla client was sent block ids {:?}", n.blocks);
    assert!(n.items.iter().all(|i| known_item(*i)), "a vanilla client was sent item ids {:?}", n.items);
    assert!(n.windows.iter().all(|w| !(12..=14).contains(w)), "a vanilla client was opened a window {:?}", n.windows);
    assert!(!n.tiles.contains("Sonar"), "{:?}", n.tiles);
    // ... and the stand-ins are there: the chunks with the new blocks, stone bricks, the placeholder as bedrock, the inventory
    for (block, to) in [(STONECUTTER, 98), (GLASS, 20), (OBSERVER, 23), (BARREL, 54), (SONAR, 25)] {
        assert!(!n.blocks.contains(&block) && n.blocks.contains(&to), "{block} -> {to}");
    }
    assert!(n.blocks.contains(&7), "the placeholder block is bedrock");
    assert!(n.items.contains(&321) && n.items.contains(&2256) && n.items.contains(&98), "the inventory holds the stand-in items {:?}", n.items);
    assert_eq!(server.net().players.len(), 4, "never a kick");
    let open = server.with_net(|net, w| match w.entity_map.get(&net.players[vanilla].eid) {
        Some(Entity::Player(p)) => p.open_menu.is_some(),
        _ => panic!("the player is in the world"),
    });
    assert!(!open, "the stonecutter does nothing for a client that lacks it");

    // the legacy Rust client: its ids (200..233) as they are; the Sonar (240) and what it never heard of as stand-ins
    let n = walk(&mut server, legacy, 0);
    assert!(n.blocks.contains(&STONECUTTER) && n.blocks.contains(&GLASS) && n.blocks.contains(&OBSERVER) && n.blocks.contains(&BARREL));
    assert!(!n.blocks.contains(&SONAR) && !n.blocks.contains(&NOT_A_BLOCK), "{:?}", n.blocks);
    assert!(n.windows.contains(&12), "the stonecutter opens");
    assert!(n.items.contains(&2400) && n.items.contains(&2401));

    // the full client: every real id, the placeholder too (it draws it), the Sonar
    let n = walk(&mut server, full, 0);
    for b in [STONECUTTER, GLASS, OBSERVER, BARREL, SONAR, NOT_A_BLOCK] {
        assert!(n.blocks.contains(&b), "block {b} in {:?}", n.blocks);
    }
    assert!(n.items.contains(&NOT_A_BLOCK) && n.items.contains(&2400) && n.windows.contains(&12));

    // the client that registered late is sent the chunks again with the real ids
    let n = walk(&mut server, late, late_from);
    assert!(n.blocks.contains(&STONECUTTER) && n.blocks.contains(&SONAR) && n.blocks.contains(&NOT_A_BLOCK), "the chunks were sent again: {:?}", n.blocks);
    assert_eq!(server.net().players[late].fb_level, fallback::FLOOR_LEVEL);
    assert_eq!(server.net().players[legacy].fb_level, fallback::LEGACY_LEVEL);
    assert_eq!(server.net().players[vanilla].fb_level, fallback::VANILLA_LEVEL);
}

#[test]
fn a_full_support_client_is_on_the_fast_path_and_its_bytes_are_the_encoder_s() {
    let mut server = server();
    let vanilla = server.login("a");
    let full = server.login("b");
    register(&mut server, full, fallback::sub_ceiling());
    for _ in 0..40 {
        server.tick();
    }
    let level = server.net().players[full].fb_level;
    assert!(level >= fallback::sub_ceiling(), "a full-support client substitutes nothing: {level} against {}", fallback::sub_ceiling());
    assert!(server.net().players[vanilla].fb_level < fallback::sub_ceiling());
    // a world of vanilla ids: both clients are sent the same block ids in their chunks (nothing to substitute, nothing invented)
    let (a, b) = (walk(&mut server, vanilla, 0), walk(&mut server, full, 0));
    assert!(!a.blocks.is_empty() && a.blocks == b.blocks, "{:?} against {:?}", a.blocks, b.blocks);
}

#[test]
fn a_late_registration_sends_the_stand_in_blocks_again_as_block_changes() {
    let mut server = server();
    let idx = server.login("late");
    for _ in 0..3 {
        server.tick();
    }
    let (px, py, pz) = server.with_net(|net, w| match w.entity_map.get(&net.players[idx].eid) {
        Some(Entity::Player(p)) => (p.base.x.floor() as i32, p.base.y.floor() as i32, p.base.z.floor() as i32),
        _ => panic!("the player is in the world"),
    });
    let at = (px + 2, py, pz + 2);
    server.with_net(|_, w| {
        w.set_block_with_metadata(at.0, at.1, at.2, STONECUTTER, 0, 3);
        w.set_block_with_metadata(at.0 + 1, at.1, at.2, SONAR, 0, 3);
    });
    for _ in 0..2 {
        server.tick();
    }
    let from = server.net().players[idx].sent.len();
    register(&mut server, idx, fallback::FLOOR_LEVEL);
    server.tick();
    let pending = server.net().players[idx].pending_chunks.len();
    let held = server.net().chunk_map.holders.len();
    let level = server.net().players[idx].fb_level;
    let n = walk(&mut server, idx, from);
    assert!(level == fallback::FLOOR_LEVEL, "level {level}");
    assert!(n.blocks.contains(&STONECUTTER) && n.blocks.contains(&SONAR), "blocks {:?} (pending {pending}, held {held})", n.blocks);
}
