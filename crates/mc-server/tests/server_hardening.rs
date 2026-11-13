//! `server-hardening` (ROBUST-HARDEN): a move packet far past what the velocity explains, a block use from far away or in a chunk that is not
//! loaded, and a book of more than 50 pages. With the switch on each is refused; with it off (the core's default) the server is vanilla
//! 1.6.4 and the same packets work as they always did.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::{Entity, PlayerEntity};
use mc_core::item::ItemStack;
use mc_core::nbt::{NamedCompound, Nbt, NbtCompound, NbtList};
use mc_net::{JString, NetItem, Out};
use mc_server::Server;
use std::time::Instant;

fn server(hardening: bool) -> (Server, usize) {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 16);
    server.net().hardening = hardening;
    let idx = server.login("mover");
    // (the client has answered the login teleport)
    server.net().players[idx].teleported = true;
    for _ in 0..3 {
        server.tick();
    }
    (server, idx)
}

fn with_body<R>(server: &mut Server, idx: usize, f: impl FnOnce(&mut PlayerEntity) -> R) -> R {
    let eid = server.net().players[idx].eid;
    match server.world.entity_map.get_mut(&eid) {
        Some(Entity::Player(p)) => f(p),
        _ => panic!("the player is in the overworld"),
    }
}

fn pos(server: &mut Server, idx: usize) -> (f64, f64, f64) {
    with_body(server, idx, |p| (p.base.x, p.base.y, p.base.z))
}

/// `PlayerMovePosition` (11): the feet at (x, y, z).
fn move_packet(x: f64, y: f64, z: f64) -> Vec<u8> {
    let mut pkt = vec![11u8];
    for v in [x, y, y + 1.62, z] {
        pkt.extend_from_slice(&v.to_be_bytes());
    }
    pkt.push(0);
    pkt
}

/// `PlayerUse` (15): a click on `face` of the block at (x, y, z) with a stone in hand.
fn place_packet(x: i32, y: i32, z: i32, face: u8) -> Vec<u8> {
    let mut b = vec![15];
    b.extend(x.to_be_bytes());
    b.push(y as u8);
    b.extend(z.to_be_bytes());
    b.push(face);
    b.extend(1i16.to_be_bytes());
    b.push(1);
    b.extend(0i16.to_be_bytes());
    b.extend((-1i16).to_be_bytes());
    b.extend([8, 8, 8]);
    b
}

fn send(server: &mut Server, idx: usize, bytes: Vec<u8>) {
    let t = server.net().ticks + 1;
    server.queue_incoming(idx, t, bytes);
    server.tick();
}

#[test]
fn a_far_move_is_set_back_and_loads_nothing_with_the_switch_on() {
    let (mut server, idx) = server(true);
    let (x, y, z) = pos(&mut server, idx);
    let far = x + 4000.0;
    let started = Instant::now();
    send(&mut server, idx, move_packet(far, y, z));
    assert!(started.elapsed().as_millis() < 2000, "no sweep over thousands of blocks");
    let (nx, _, nz) = pos(&mut server, idx);
    assert!((nx - x).abs() < 1.0 && (nz - z).abs() < 1.0, "set back: {nx} {nz} (was {x} {z})");
    assert!(!server.world.is_chunk_loaded_at((far as i32) >> 4, (z as i32) >> 4), "no chunk was loaded there");
    assert_eq!(server.net().players.len(), 1, "set back, not kicked");
}

#[test]
fn a_jump_in_one_packet_is_taken_with_the_switch_off_and_set_back_with_it_on() {
    // 30 blocks straight up through air: vanilla's per-axis min(|delta|, |velocity|) is about 0 for a player that is not moving, so it passes
    for (hardening, taken) in [(false, true), (true, false)] {
        let (mut server, idx) = server(hardening);
        let (x, y, z) = pos(&mut server, idx);
        send(&mut server, idx, move_packet(x, y + 30.0, z));
        let (_, ny, _) = pos(&mut server, idx);
        assert_eq!(ny > y + 20.0, taken, "hardening {hardening}: y {ny} (was {y})");
    }
}

#[test]
fn a_walking_step_is_not_too_quick() {
    let (mut server, idx) = server(true);
    let (x, y, z) = pos(&mut server, idx);
    send(&mut server, idx, move_packet(x + 0.2, y, z));
    let (nx, _, _) = pos(&mut server, idx);
    assert!((nx - (x + 0.2)).abs() < 0.01, "an ordinary step is taken: {nx} (was {x})");
}

#[test]
fn a_y_outside_the_world_is_an_illegal_position_with_the_switch_on() {
    let (mut server, idx) = server(true);
    let (x, y, z) = pos(&mut server, idx);
    assert!(y < 1000.0);
    send(&mut server, idx, move_packet(x, 1.0e15, z));
    assert!(server.net().players.is_empty(), "kicked: Illegal position");
    // (off: vanilla's stance check is all there is, a y of 1e15 is let through)
    let (mut server, idx) = self::server(false);
    let (x, _, z) = pos(&mut server, idx);
    send(&mut server, idx, move_packet(x, 1.0e15, z));
    assert_eq!(server.net().players.len(), 1, "vanilla does not kick it");
}

fn block_updates(server: &mut Server, idx: usize) -> usize {
    server.net().players[idx].sent.iter().filter(|s| s.id == 53).count()
}

#[test]
fn a_far_block_use_loads_no_chunk_with_the_switch_on() {
    let (mut server, idx) = server(true);
    let (x, y, z) = pos(&mut server, idx);
    let (fx, fz) = (x as i32 + 3000, z as i32 + 3000);
    assert!(!server.world.is_chunk_loaded_at(fx >> 4, fz >> 4));
    let before = block_updates(&mut server, idx);
    send(&mut server, idx, place_packet(fx, 64, fz, 1));
    assert!(!server.world.is_chunk_loaded_at(fx >> 4, fz >> 4), "the answer did not load the chunk");
    assert_eq!(block_updates(&mut server, idx), before, "nothing is answered");
    // (a click in reach is answered as ever: the block and its neighbour)
    send(&mut server, idx, place_packet(x as i32, y as i32 - 1, z as i32, 1));
    assert!(block_updates(&mut server, idx) >= before + 2, "answered: the block and its neighbour (and the placed block)");
}

#[test]
fn a_far_block_use_loads_the_chunk_with_the_switch_off_as_in_vanilla() {
    let (mut server, idx) = server(false);
    let (x, _, z) = pos(&mut server, idx);
    let (fx, fz) = (x as i32 + 3000, z as i32 + 3000);
    let before = block_updates(&mut server, idx);
    send(&mut server, idx, place_packet(fx, 64, fz, 1));
    assert!(server.world.is_chunk_loaded_at(fx >> 4, fz >> 4), "vanilla reads the block, which loads the chunk");
    assert_eq!(block_updates(&mut server, idx), before + 2);
}

/// `MC|BEdit` with a book and quill of `pages` pages of "x".
fn book_packet(pages: usize) -> Vec<u8> {
    let mut list = NbtList::new();
    for _ in 0..pages {
        list.add(Nbt::String(JString::from("x")));
    }
    let mut tag = NbtCompound::default();
    tag.put("pages", Nbt::List(list));
    let item = NetItem { id: 386, size: 1, metadata: 0, nbt: Some(NamedCompound { name: JString::from(""), compound: tag }) };
    let mut o = Out::new();
    o.item(&Some(item)).unwrap();
    let channel = "MC|BEdit";
    let mut b = vec![250u8];
    b.extend((channel.len() as u16).to_be_bytes());
    b.extend(channel.encode_utf16().flat_map(|u| u.to_be_bytes()));
    b.extend((o.buf.len() as i16).to_be_bytes());
    b.extend(&o.buf);
    b
}

fn pages_in_hand(server: &mut Server, idx: usize) -> usize {
    with_body(server, idx, |p| {
        let sel = p.held_idx();
        match p.inventory.items[sel].as_ref().and_then(|s| s.nbt.as_ref()).and_then(|n| n.get("pages")) {
            Some(Nbt::List(l)) => l.elements.len(),
            _ => 0,
        }
    })
}

fn give_book(server: &mut Server, idx: usize) {
    with_body(server, idx, |p| {
        let sel = p.held_idx();
        p.inventory.items[sel] = Some(ItemStack::new(386, 1, 0));
    });
}

#[test]
fn a_book_of_more_than_fifty_pages_is_refused_with_the_switch_on() {
    let (mut server, idx) = server(true);
    give_book(&mut server, idx);
    send(&mut server, idx, book_packet(51));
    assert_eq!(pages_in_hand(&mut server, idx), 0, "51 pages: refused");
    send(&mut server, idx, book_packet(3000));
    assert_eq!(pages_in_hand(&mut server, idx), 0, "3000 pages: refused");
    send(&mut server, idx, book_packet(50));
    assert_eq!(pages_in_hand(&mut server, idx), 50, "50 pages: taken");
}

#[test]
fn a_book_of_many_pages_is_taken_with_the_switch_off_as_in_vanilla() {
    let (mut server, idx) = server(false);
    give_book(&mut server, idx);
    send(&mut server, idx, book_packet(51));
    assert_eq!(pages_in_hand(&mut server, idx), 51);
}
