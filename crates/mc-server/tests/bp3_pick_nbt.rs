//! BP-3 `bp_pick_nbt`: a creative player's `MCRS|Pick` puts the block entity's data on the stack in the named hotbar slot, and the stack placed
//! again gives the data back (a chest keeps its items). Survival players, a switch that is off, far blocks and the wrong item change nothing.

use mc_backports::Backports;
use mc_core::biome_layer::WorldGeneratorType;
use mc_core::block_entity::BlockEntity;
use mc_core::entity::Entity;
use mc_core::item::ItemStack;
use mc_net::packets::CustomPayload;
use mc_net::{JString, Out, Packet};
use mc_server::Server;

/// The creative slot packet (107) for hotbar slot `slot` holding `id` x1.
fn slot_packet(slot: i16, id: i16) -> Vec<u8> {
    let mut b = vec![107];
    b.extend((36 + slot).to_be_bytes());
    b.extend(id.to_be_bytes());
    b.push(1);
    b.extend(0i16.to_be_bytes());
    b.extend((-1i16).to_be_bytes());
    b
}

/// A click on `face` of the block at (x, y, z) with `id` x1 in hand.
fn use_packet(x: i32, y: i32, z: i32, face: i32, id: i16) -> Vec<u8> {
    let mut b = vec![15];
    b.extend(x.to_be_bytes());
    b.push(y as u8);
    b.extend(z.to_be_bytes());
    b.push(face as u8);
    b.extend(id.to_be_bytes());
    b.push(1);
    b.extend(0i16.to_be_bytes());
    b.extend((-1i16).to_be_bytes());
    b.extend([8, 8, 8]);
    b
}

fn pick_packet(x: i32, y: i32, z: i32, slot: u8) -> Vec<u8> {
    let data = mc_net::pick_channel::encode(&mc_net::pick_channel::Pick { x, y, z, flags: mc_net::pick_channel::FLAG_DATA, slot });
    let p = CustomPayload { channel: JString::from(mc_net::pick_channel::CHANNEL), size: data.len() as i32, data: Some(data) };
    let mut o = Out::new();
    p.write(&mut o).expect("the packet encodes");
    let mut bytes = vec![p.id()];
    bytes.extend_from_slice(&o.buf);
    bytes
}

/// A player at (8.5, 70, 8.5) on a stone floor (y 69) with air around, in `mode`, on a server with `backports`.
fn stage(backports: Backports, mode: i32) -> (Server, usize) {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 0);
    server.net().arbitrary_attr_hashes = true;
    server.set_backports(backports);
    let idx = server.login("builder");
    for _ in 0..3 {
        server.tick();
    }
    let t = server.net().ticks + 1;
    server.world_edit_at(t, |w| {
        for x in 0..32 {
            for z in 0..32 {
                for y in 60..80 {
                    w.set_block_with_metadata(x, y, z, if y < 70 { 1 } else { 0 }, 0, 3);
                }
            }
        }
    });
    let t = server.net().ticks + 1;
    server.teleport_player_at(idx, t, 8.5, 70.0, 8.5, 0.0, 0.0);
    server.net().players[idx].teleported = true;
    let t = server.net().ticks + 1;
    server.set_game_mode_at(idx, t, mode);
    server.tick();
    server.tick();
    (server, idx)
}

fn send(server: &mut Server, idx: usize, bytes: Vec<u8>) {
    let t = server.net().ticks + 1;
    server.queue_incoming(idx, t, bytes);
    server.tick();
}

fn hotbar0(server: &mut Server, idx: usize) -> Option<ItemStack> {
    let eid = server.net().players[idx].eid;
    match server.world.entity_map.get(&eid) {
        Some(Entity::Player(p)) => p.inventory.items[0].clone(),
        _ => panic!("the player"),
    }
}

fn chest_with_items(server: &mut Server, x: i32, y: i32, z: i32) {
    let t = server.net().ticks + 1;
    server.world_edit_at(t, |w| {
        w.set_block_with_metadata(x, y, z, 54, 0, 3);
        w.chest_set_item(x, y, z, 2, ItemStack::new(264, 5, 0));
        w.chest_set_item(x, y, z, 20, ItemStack::new(276, 1, 0));
    });
}

fn items_of(server: &mut Server, x: i32, y: i32, z: i32) -> Vec<(usize, i32, i32)> {
    match server.world.get_block_entity(x, y, z) {
        Some(BlockEntity::Chest(c)) => c.inventory.iter().enumerate().filter_map(|(i, s)| s.as_ref().map(|s| (i, s.id, s.size))).collect(),
        other => panic!("a chest: {other:?}"),
    }
}

#[test]
fn a_creative_ctrl_pick_of_a_chest_keeps_its_items_through_the_item_and_a_placement() {
    let (mut s, idx) = stage(Backports::all(), 1);
    chest_with_items(&mut s, 10, 70, 10);
    send(&mut s, idx, slot_packet(0, 54));
    send(&mut s, idx, pick_packet(10, 70, 10, 0));
    let held = hotbar0(&mut s, idx).expect("the stack");
    assert_eq!((held.id, held.size), (54, 1));
    let tag = held.nbt.as_ref().and_then(|t| t.get_compound("BlockEntityTag")).expect("the block data on the stack");
    assert_eq!(tag.get_list("Items").map(|l| l.elements.len()), Some(2));
    assert!(held.nbt.as_ref().unwrap().get_compound("display").and_then(|d| d.get_list("Lore")).is_some(), "the (+NBT) line");
    // the client was told the slot
    let sent: Vec<_> = s.net().players[idx].sent.iter().filter(|p| p.id == 103).collect();
    assert!(!sent.is_empty(), "a slot packet went to the client");
    // placed on the floor elsewhere
    send(&mut s, idx, use_packet(12, 69, 12, 1, 54));
    assert_eq!(s.world.get_block(12, 70, 12), 54, "the chest is placed");
    assert_eq!(items_of(&mut s, 12, 70, 12), vec![(2, 264, 5), (20, 276, 1)]);
    // the original keeps its items too
    assert_eq!(items_of(&mut s, 10, 70, 10), vec![(2, 264, 5), (20, 276, 1)]);
}

#[test]
fn nothing_happens_in_survival_with_the_switch_off_out_of_reach_or_for_another_item() {
    // survival
    let (mut s, idx) = stage(Backports::all(), 0);
    chest_with_items(&mut s, 10, 70, 10);
    let eid = s.net().players[idx].eid;
    s.with_net(|_, w| {
        if let Some(Entity::Player(p)) = w.entity_map.get_mut(&eid) {
            p.inventory.items[0] = Some(ItemStack::new(54, 1, 0));
        }
    });
    send(&mut s, idx, pick_packet(10, 70, 10, 0));
    assert!(hotbar0(&mut s, idx).unwrap().nbt.is_none(), "a survival player's pick carries no data");

    // switch off
    let (mut s, idx) = stage(Backports::none(), 1);
    chest_with_items(&mut s, 10, 70, 10);
    send(&mut s, idx, slot_packet(0, 54));
    send(&mut s, idx, pick_packet(10, 70, 10, 0));
    assert!(hotbar0(&mut s, idx).unwrap().nbt.is_none(), "the switch is off");
    // (placed again: a plain chest)
    send(&mut s, idx, use_packet(12, 69, 12, 1, 54));
    assert!(items_of(&mut s, 12, 70, 12).is_empty());

    // out of reach, the wrong item, an empty slot, a block with no data, a cell nobody loaded
    let (mut s, idx) = stage(Backports::all(), 1);
    chest_with_items(&mut s, 30, 70, 30);
    send(&mut s, idx, slot_packet(0, 54));
    send(&mut s, idx, pick_packet(30, 70, 30, 0));
    assert!(hotbar0(&mut s, idx).unwrap().nbt.is_none(), "30 blocks away");
    chest_with_items(&mut s, 10, 70, 10);
    send(&mut s, idx, slot_packet(0, 4));
    send(&mut s, idx, pick_packet(10, 70, 10, 0));
    assert!(hotbar0(&mut s, idx).unwrap().nbt.is_none(), "a cobblestone stack is not the chest's item");
    send(&mut s, idx, pick_packet(10, 70, 10, 5));
    send(&mut s, idx, pick_packet(10, 69, 10, 0));
    send(&mut s, idx, pick_packet(10_000_000, 70, 10_000_000, 0));
    // (a payload of the wrong length)
    let junk = CustomPayload { channel: JString::from(mc_net::pick_channel::CHANNEL), size: 3, data: Some(vec![1, 2, 3]) };
    let mut o = Out::new();
    junk.write(&mut o).expect("the packet encodes");
    let mut bytes = vec![junk.id()];
    bytes.extend_from_slice(&o.buf);
    send(&mut s, idx, bytes);
    assert!(hotbar0(&mut s, idx).unwrap().nbt.is_none());
}

#[test]
fn a_sign_keeps_its_text_and_needs_no_editor() {
    let (mut s, idx) = stage(Backports::all(), 1);
    let t = s.net().ticks + 1;
    s.world_edit_at(t, |w| {
        w.set_block_with_metadata(10, 70, 10, 63, 4, 3);
        if let Some(BlockEntity::Sign { lines, .. }) = w.get_block_entity(10, 70, 10) {
            lines[0] = mc_net::JString::from("Hello");
            lines[2] = mc_net::JString::from("world");
        }
    });
    send(&mut s, idx, slot_packet(0, 323));
    send(&mut s, idx, pick_packet(10, 70, 10, 0));
    let before = s.net().players[idx].sent.len();
    send(&mut s, idx, use_packet(12, 69, 12, 1, 323));
    assert_eq!(s.world.get_block(12, 70, 12), 63);
    match s.world.get_block_entity(12, 70, 12) {
        Some(BlockEntity::Sign { lines, .. }) => assert_eq!((lines[0].to_string(), lines[2].to_string()), ("Hello".to_string(), "world".to_string())),
        other => panic!("a sign: {other:?}"),
    }
    assert!(s.net().players[idx].sent[before..].iter().all(|p| p.id != 133), "no sign editor opens for a sign that has its text");
}
