//! CUSTOM-ART paintings (A3 / A4) through the server's packet path: the Easel's window (type 13), a Painting and dye put in, `WritePainting` over `MCRS|Art` making
//! the Custom Painting in the output (title, author, size, hash) and charging the materials, the refusals, a creative player; a Custom Painting placed on a wall is
//! told to the players near it as `AddCustomPainting` (the art's hash, size and facing), and breaks into the item with its art.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::custom_art::{self, tag::PaintingTag, CUSTOM_PAINTING, DYE_ITEM, EASEL, PAINTING_ITEM, WINDOW_EASEL};
use mc_core::entity::{Entity, HangingKind, PlayerEntity};
use mc_core::item::ItemStack;
use mc_core::menu::MenuKind;
use mc_net::art_channel::{self as ch, AddPainting, Code, Meta, ToClient, ToServer};
use mc_net::packets::{CustomPayload, OpenInventoryMenu};
use mc_net::packets_gen::{InventoryMenuClickSlot, InventoryMenuConfirm};
use mc_net::{In, JString, Out, Packet};
use mc_server::art_net::{ArtConfig, ArtState};
use mc_server::art_store::{Row, State};
use mc_server::Server;

struct Tmp(std::path::PathBuf);
impl Tmp {
    fn new(tag: &str) -> Tmp {
        let p = std::env::temp_dir().join(format!("mc_ca_easel_{}_{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        Tmp(p)
    }
}
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn server(art: Option<&Tmp>) -> Server {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 16);
    server.net().keep_bytes_up_to = 1 << 20;
    server.net().arbitrary_attr_hashes = true;
    if let Some(t) = art {
        server.net().art = ArtState::open(&t.0, ArtConfig::default()).unwrap();
    }
    server
}

fn raw(p: &dyn Packet) -> Vec<u8> {
    let mut o = Out::new();
    p.write(&mut o).expect("the packet encodes");
    let mut bytes = vec![p.id()];
    bytes.extend_from_slice(&o.buf);
    bytes
}

fn send_raw(server: &mut Server, idx: usize, bytes: Vec<u8>) {
    let t = server.net().ticks + 1;
    server.queue_incoming(idx, t, bytes);
    server.tick();
}

fn payload(server: &mut Server, idx: usize, channel: &str, data: Vec<u8>) {
    send_raw(server, idx, raw(&CustomPayload { channel: JString::from(channel), size: data.len() as i32, data: Some(data) }));
}

fn register(server: &mut Server, idx: usize) {
    payload(server, idx, "REGISTER", ch::register_payload());
}

fn with_player<R>(server: &mut Server, idx: usize, f: impl FnOnce(&mut PlayerEntity) -> R) -> R {
    server.with_net(|net, world| {
        let eid = net.players[idx].eid;
        match world.entity_map.get_mut(&eid) {
            Some(Entity::Player(p)) => f(p),
            _ => panic!("the player is in the world"),
        }
    })
}

fn sent(server: &mut Server, idx: usize) -> usize {
    server.net().players[idx].sent.len()
}

fn since(server: &mut Server, idx: usize, from: usize) -> Vec<(u8, Vec<u8>)> {
    server.net().players[idx].sent[from..].iter().map(|s| (s.id, s.bytes.clone().expect("kept"))).collect()
}

fn parse<P: Packet + Default>(body: &[u8]) -> P {
    let mut p = P::default();
    p.read(&mut In::new(body)).expect("a well-formed packet");
    p
}

/// The `MCRS|Art` messages among the packets.
fn art_msgs(packets: &[(u8, Vec<u8>)]) -> Vec<ToClient> {
    packets
        .iter()
        .filter(|(id, _)| *id == 250)
        .map(|(_, b)| parse::<CustomPayload>(b))
        .filter(|p| p.channel.to_string_lossy() == ch::CHANNEL)
        .map(|p| ToClient::decode(p.data.as_deref().unwrap()).unwrap())
        .collect()
}

fn click(server: &mut Server, idx: usize, slot: i32) {
    let menu_id = server.net().players[idx].open_id;
    let from = sent(server, idx);
    send_raw(server, idx, raw(&InventoryMenuClickSlot { menuId: menu_id, slot, clickData: 0, interactionId: 1, item: None, action: 0 }));
    let rejected = since(server, idx, from).iter().any(|(id, b)| *id == 106 && !parse::<InventoryMenuConfirm>(b).accepted);
    if rejected {
        send_raw(server, idx, raw(&InventoryMenuConfirm { menuId: menu_id, interactionId: 1, accepted: true }));
    }
}

fn feet(server: &mut Server, idx: usize) -> (i32, i32, i32) {
    with_player(server, idx, |p| (p.base.x.floor() as i32, p.base.y.floor() as i32, p.base.z.floor() as i32))
}

fn join(server: &mut Server, name: &str) -> usize {
    let idx = server.login(name);
    // (a Rust client of this build: the windows of this game open for it)
    { let p = &mut server.net().players[idx]; (p.fb_announced, p.fb_level) = (Some(mc_core::fallback::FLOOR_LEVEL), mc_core::fallback::FLOOR_LEVEL); }
    for _ in 0..3 {
        server.tick();
    }
    idx
}

fn place(server: &mut Server, at: (i32, i32, i32), id: i32) {
    let tick = server.net().ticks + 1;
    server.world_edit_at(tick, |w| {
        w.set_block_with_metadata(at.0, at.1, at.2, id, 0, 3);
    });
    server.tick();
}

const HASH: [u8; 32] = [0xab; 32];

/// A stored painting of `w` x `h` blocks (the row is what the Easel reads; the bytes are not looked at).
fn store_painting(server: &mut Server, hash: [u8; 32], w: u8, h: u8, state: State) {
    let mut row = Row::new(ch::hex(&hash), Meta::Painting { w, h, px: 16 }, "someone", 0, 10, "Stored title".into());
    // (every player of these tests owns it: the Easel only writes files its player owns or co-owns)
    row.owners.extend(["painter", "maker", "plain", "unregistered", "closer", "viewer"].map(String::from));
    row.state = state;
    server.net().art.store_mut().unwrap().add(row).unwrap();
}

fn grid(server: &mut Server, idx: usize, slot: usize) -> Option<ItemStack> {
    with_player(server, idx, |p| p.open_menu.as_ref().and_then(|m| m.grid[slot].clone()))
}

fn write(server: &mut Server, idx: usize, hash: [u8; 32], size: (u8, u8), title: &str) -> Vec<ToClient> {
    write_clear(server, idx, hash, size, false, title)
}

fn write_clear(server: &mut Server, idx: usize, hash: [u8; 32], size: (u8, u8), clear: bool, title: &str) -> Vec<ToClient> {
    let window = server.net().players[idx].open_id as u8;
    let from = sent(server, idx);
    payload(server, idx, ch::CHANNEL, ToServer::WritePainting { window, hash, w: size.0, h: size.1, clear, title: title.into() }.encode().unwrap());
    art_msgs(&since(server, idx, from))
}

/// Opens an easel at a block next to the player, with `paintings` Paintings and `dye` dye in the first two hotbar slots (survival).
fn easel_open(server: &mut Server, idx: usize, paintings: i32, dye: i32, creative: bool) -> (i32, i32, i32) {
    let (x, y, z) = feet(server, idx);
    let at = (x + 2, y, z);
    place(server, at, EASEL);
    register(server, idx);
    with_player(server, idx, |p| {
        p.abilities.creative_mode = creative;
        p.inventory.items[0] = (paintings > 0).then(|| ItemStack::new(PAINTING_ITEM, paintings, 0));
        p.inventory.items[1] = (dye > 0).then(|| ItemStack::new(DYE_ITEM, dye, 1));
    });
    server.with_net(|net, w| net.open_easel(w, idx, at));
    server.tick();
    at
}

#[test]
fn the_easel_writes_a_stored_picture_into_a_custom_painting_and_charges_a_painting_and_dye() {
    let t = Tmp::new("easel");
    let mut server = server(Some(&t));
    let idx = join(&mut server, "painter");
    let (x, y, z) = feet(&mut server, idx);
    let at = (x + 2, y, z);
    place(&mut server, at, EASEL);
    register(&mut server, idx);
    with_player(&mut server, idx, |p| {
        p.abilities.creative_mode = false;
        p.inventory.items[0] = Some(ItemStack::new(PAINTING_ITEM, 2, 0));
        p.inventory.items[1] = Some(ItemStack::new(DYE_ITEM, 2, 1));
    });
    let from = sent(&mut server, idx);
    server.with_net(|net, w| net.open_easel(w, idx, at));
    server.tick();
    let open = since(&mut server, idx, from).iter().find(|(id, _)| *id == 100).map(|(_, b)| parse::<OpenInventoryMenu>(b)).expect("an open-window packet");
    assert_eq!((open.type_, open.size, open.displayName.to_string_lossy().as_str()), (i32::from(WINDOW_EASEL), 3, "Easel"));
    assert!(matches!(with_player(&mut server, idx, |p| p.open_menu.as_ref().map(|m| m.kind.clone())), Some(MenuKind::Easel(..))));
    // nothing in yet, a hash the store does not have, a window that is not the open one: refused, nothing changes
    let r = write(&mut server, idx, HASH, (2, 1), "x");
    assert_eq!(r, vec![ToClient::Result { hash: HASH, code: Code::Invalid, offset: 0 }]);
    store_painting(&mut server, HASH, 2, 1, State::Live);
    let window = server.net().players[idx].open_id as u8;
    payload(&mut server, idx, ch::CHANNEL, ToServer::WritePainting { window: window.wrapping_add(1), hash: HASH, w: 2, h: 1, clear: false, title: "x".into() }.encode().unwrap());
    assert!(grid(&mut server, idx, 2).is_none());
    // the Painting (menu slot 30) and the dye (31) go into their slots
    click(&mut server, idx, 30);
    click(&mut server, idx, 0);
    click(&mut server, idx, 31);
    click(&mut server, idx, 1);
    assert_eq!(grid(&mut server, idx, 0).map(|s| (s.id, s.size)), Some((PAINTING_ITEM, 2)));
    assert_eq!(grid(&mut server, idx, 1).map(|s| (s.id, s.size)), Some((DYE_ITEM, 2)));
    // a size that is not the stored picture's: refused
    let r = write(&mut server, idx, HASH, (4, 3), "x");
    assert_eq!(r, vec![ToClient::Result { hash: HASH, code: Code::Invalid, offset: 0 }]);
    assert!(grid(&mut server, idx, 2).is_none());
    // the write: one Painting and one dye (2 x 1 blocks) used, the Custom Painting in the output with the title, the author and the size; the slot is sent
    let from = sent(&mut server, idx);
    let r = write(&mut server, idx, HASH, (2, 1), "Sunset \u{a7}cover");
    assert!(r.is_empty(), "{r:?}");
    assert_eq!(grid(&mut server, idx, 0).map(|s| s.size), Some(1));
    assert_eq!(grid(&mut server, idx, 1).map(|s| s.size), Some(1));
    let out = grid(&mut server, idx, 2).expect("the written painting");
    assert_eq!(out.id, CUSTOM_PAINTING);
    assert_eq!(PaintingTag::from_stack(&out), Some(PaintingTag { hash: ch::hex(&HASH), w: 2, h: 1, title: "Sunset cover".into(), author: "painter".into(), clear: false }));
    assert!(since(&mut server, idx, from).iter().any(|(id, _)| *id == 103), "the output slot is sent");
    // the output is full: refused, nothing used
    let r = write(&mut server, idx, HASH, (2, 1), "");
    assert_eq!(r, vec![ToClient::Result { hash: HASH, code: Code::Invalid, offset: 0 }]);
    assert_eq!(grid(&mut server, idx, 0).map(|s| s.size), Some(1));
    // take it; a 4 x 3 painting needs two dye and there is one: refused; a removed one and a pending one say why
    click(&mut server, idx, 2);
    click(&mut server, idx, 32);
    store_painting(&mut server, [3; 32], 4, 3, State::Live);
    let r = write(&mut server, idx, [3; 32], (4, 3), "");
    assert_eq!(r, vec![ToClient::Result { hash: [3; 32], code: Code::Invalid, offset: 0 }]);
    store_painting(&mut server, [4; 32], 1, 1, State::Removed);
    assert_eq!(write(&mut server, idx, [4; 32], (1, 1), ""), vec![ToClient::Result { hash: [4; 32], code: Code::NotAllowed, offset: 0 }]);
    store_painting(&mut server, [5; 32], 1, 1, State::Pending);
    assert_eq!(write(&mut server, idx, [5; 32], (1, 1), ""), vec![ToClient::Result { hash: [5; 32], code: Code::Pending, offset: 0 }]);
    // a disc is not a painting
    let mut disc = Row::new(ch::hex(&[6; 32]), Meta::Disc { seconds: 3, signal: 1 }, "x", 0, 1, String::new());
    disc.owners.push("painter".into());
    server.net().art.store_mut().unwrap().add(disc).unwrap();
    // a painting somebody else owns is refused (ART-MANAGE: the writer must own or co-own the file), however well it fits
    server.net().art.store_mut().unwrap().add(Row::new(ch::hex(&[7; 32]), Meta::Painting { w: 1, h: 1, px: 16 }, "stranger", 0, 10, String::new())).unwrap();
    assert_eq!(write(&mut server, idx, [7; 32], (1, 1), ""), vec![ToClient::Result { hash: [7; 32], code: Code::NotAllowed, offset: 0 }]);

    assert_eq!(write(&mut server, idx, [6; 32], (1, 1), ""), vec![ToClient::Result { hash: [6; 32], code: Code::Invalid, offset: 0 }]);
    // an empty title takes the stored one
    assert!(write(&mut server, idx, HASH, (2, 1), "").is_empty());
    assert_eq!(PaintingTag::from_stack(&grid(&mut server, idx, 2).unwrap()).unwrap().title, "Stored title");
    assert!(grid(&mut server, idx, 0).is_none() && grid(&mut server, idx, 1).is_none(), "the last Painting and dye are used up");
}

#[test]
fn a_creative_player_needs_no_materials() {
    let t = Tmp::new("creative");
    let mut server = server(Some(&t));
    let idx = join(&mut server, "maker");
    easel_open(&mut server, idx, 0, 0, true);
    store_painting(&mut server, HASH, 4, 4, State::Live);
    let r = write(&mut server, idx, HASH, (4, 4), "Big");
    assert!(r.is_empty(), "{r:?}");
    assert_eq!(PaintingTag::from_stack(&grid(&mut server, idx, 2).unwrap()).map(|t| (t.w, t.h, t.title)), Some((4, 4, "Big".to_string())));
    // survival with nothing in: refused
    let survival = Tmp::new("survival");
    let mut server = self::server(Some(&survival));
    let idx = join(&mut server, "maker");
    easel_open(&mut server, idx, 0, 0, false);
    store_painting(&mut server, HASH, 1, 1, State::Live);
    assert_eq!(write(&mut server, idx, HASH, (1, 1), ""), vec![ToClient::Result { hash: HASH, code: Code::Invalid, offset: 0 }]);
    assert!(grid(&mut server, idx, 2).is_none());
}

#[test]
fn a_player_who_did_not_register_or_a_server_without_custom_art_writes_nothing() {
    let mut server = server(None);
    let idx = join(&mut server, "plain");
    easel_open(&mut server, idx, 1, 1, true);
    let r = write(&mut server, idx, HASH, (1, 1), "x");
    assert!(r.is_empty());
    assert!(grid(&mut server, idx, 2).is_none());
    // registered but not listing the channel: no store either way
    let t = Tmp::new("unreg");
    let mut server = self::server(Some(&t));
    let idx = join(&mut server, "unregistered");
    let (x, y, z) = feet(&mut server, idx);
    let at = (x + 2, y, z);
    place(&mut server, at, EASEL);
    with_player(&mut server, idx, |p| p.abilities.creative_mode = true);
    server.with_net(|net, w| net.open_easel(w, idx, at));
    server.tick();
    store_painting(&mut server, HASH, 1, 1, State::Live);
    let window = server.net().players[idx].open_id as u8;
    payload(&mut server, idx, ch::CHANNEL, ToServer::WritePainting { window, hash: HASH, w: 1, h: 1, clear: false, title: String::new() }.encode().unwrap());
    assert!(grid(&mut server, idx, 2).is_none());
}

#[test]
fn closing_the_easel_gives_the_inputs_and_the_written_painting_back() {
    let t = Tmp::new("close");
    let mut server = server(Some(&t));
    let idx = join(&mut server, "closer");
    easel_open(&mut server, idx, 1, 1, false);
    click(&mut server, idx, 30);
    click(&mut server, idx, 0);
    click(&mut server, idx, 31);
    click(&mut server, idx, 1);
    store_painting(&mut server, HASH, 1, 1, State::Live);
    assert!(write(&mut server, idx, HASH, (1, 1), "").is_empty());
    assert!(grid(&mut server, idx, 2).is_some());
    server.with_net(|net, w| {
        let eid = net.players[idx].eid;
        mc_server::handler::with_player(w, eid, |_w, p| {
            let mut m = mc_core::menu::Menu { inv: &mut p.inventory, menu: p.open_menu.as_mut().unwrap(), creative: false, events: Vec::new(), world: None };
            m.close();
            // (the Painting and the dye were both used by the write: only the written painting is left to give back)
            let ids: Vec<i32> = m.events.iter().filter_map(|e| if let mc_core::menu::MenuEvent::Drop(s) = e { Some(s.id) } else { None }).collect();
            assert_eq!(ids, vec![CUSTOM_PAINTING]);
        })
    });
}

/// A stone wall at z = `z0` (x - 6..=x + 6, y .. y + 8) to hang paintings on.
fn wall(server: &mut Server, x: i32, y: i32, z0: i32) {
    let tick = server.net().ticks + 1;
    server.world_edit_at(tick, |w| {
        for dx in -6..=6 {
            for dy in 0..8 {
                w.set_block_with_metadata(x + dx, y + dy, z0, 1, 0, 3);
                // (clear air in front: the painting hangs there)
                w.set_block_with_metadata(x + dx, y + dy, z0 - 1, 0, 0, 3);
            }
        }
    });
    server.tick();
}

#[test]
fn a_custom_painting_on_a_wall_is_told_to_the_players_near_with_its_art_and_breaks_into_the_item() {
    let t = Tmp::new("wall");
    let mut server = server(Some(&t));
    let a = join(&mut server, "viewer");
    register(&mut server, a);
    let (x, y, z) = feet(&mut server, a);
    let z0 = z + 4;
    wall(&mut server, x, y, z0);
    let art = PaintingTag { hash: ch::hex(&HASH), w: 3, h: 2, title: "Sunset".into(), author: "me".into(), clear: false };
    let from = sent(&mut server, a);
    // the Custom Painting is used on the wall's face towards the player (north face, 2), like a click
    let tick = server.net().ticks + 1;
    let eid = server.net().players[a].eid;
    let mut placed = None;
    server.world_edit_at(tick, |w| {
        placed = Some(mc_server::handler::with_player(w, eid, |w, p| {
            let mut stack = art.to_stack();
            let ok = w.block_item_use_on(p, &mut stack, x, y + 2, z0, 2, 0.5, 0.5, 0.0);
            (ok, stack.size)
        }));
    });
    assert_eq!(placed, Some((true, 0)), "placed, the item used");
    for _ in 0..3 {
        server.tick();
    }
    let adds: Vec<AddPainting> = art_msgs(&since(&mut server, a, from)).into_iter().filter_map(|m| if let ToClient::AddCustomPainting(p) = m { Some(p) } else { None }).collect();
    assert_eq!(adds.len(), 1, "{adds:?}");
    let p = &adds[0];
    assert_eq!((p.x, p.y, p.z, p.facing, p.w, p.h, p.hash), (x, y + 2, z0, 2, 3, 2, HASH));
    let hanging_id = server.with_net(|_, w| w.entity_map.values().find_map(|e| if let Entity::Hanging(h) = e { Some((h.base.network_id, matches!(h.kind, HangingKind::CustomPainting { .. }))) } else { None }));
    assert_eq!(hanging_id, Some((p.id, true)), "the message names the entity's network id");
    // the wall goes: at the next check the painting breaks, the clients are told it is removed, and the item with its art drops
    let from = sent(&mut server, a);
    let tick = server.net().ticks + 1;
    server.world_edit_at(tick, |w| {
        for dx in -6..=6 {
            for dy in 0..8 {
                w.set_block_with_metadata(x + dx, y + dy, z0, 0, 0, 3);
            }
        }
    });
    for _ in 0..110 {
        server.tick();
    }
    let packets = since(&mut server, a, from);
    assert!(packets.iter().any(|(id, _)| *id == 29), "RemoveEntities");
    let dropped = server.with_net(|_, w| w.entity_map.values().filter_map(|e| if let Entity::Item(i) = e { Some(i.stack.clone()) } else { None }).collect::<Vec<_>>());
    assert!(dropped.iter().any(|s| PaintingTag::from_stack(s).as_ref() == Some(&art_of(&art))), "the item comes back with its art: {dropped:?}");
    // and the tag is what the Easel made
    assert!(custom_art::size_allowed(art.w, art.h));
}

fn art_of(t: &PaintingTag) -> PaintingTag {
    t.clone()
}

/// EASEL-SHAPES: the new sizes and the transparent flag go through the write, the Custom Painting item, the world and the spawn message.
#[test]
fn a_transparent_three_by_three_goes_from_the_easel_to_the_wall_and_the_clients_with_its_flag() {
    let t = Tmp::new("clear");
    let mut server = server(Some(&t));
    let a = join(&mut server, "maker");
    register(&mut server, a);
    easel_open(&mut server, a, 0, 0, true);
    store_painting(&mut server, HASH, 3, 3, State::Live);
    // a size that is allowed and stored, with the flag; and the flag defaults to opaque
    let r = write_clear(&mut server, a, HASH, (3, 3), true, "Ghost");
    assert!(r.is_empty(), "{r:?}");
    let out = grid(&mut server, a, 2).expect("the written painting");
    let tag = PaintingTag::from_stack(&out).expect("a tag");
    assert_eq!((tag.w, tag.h, tag.clear, tag.title.as_str()), (3, 3, true, "Ghost"));
    // the stack hangs on a wall: 3 x 3 centred on the clicked block
    let (x, y, z) = feet(&mut server, a);
    let z0 = z + 4;
    wall(&mut server, x, y, z0);
    let from = sent(&mut server, a);
    let tick = server.net().ticks + 1;
    let eid = server.net().players[a].eid;
    let mut placed = None;
    server.world_edit_at(tick, |w| {
        placed = Some(mc_server::handler::with_player(w, eid, |w, p| {
            let mut stack = out.clone();
            let ok = w.block_item_use_on(p, &mut stack, x, y + 3, z0, 2, 0.5, 0.5, 0.0);
            (ok, stack.size)
        }));
    });
    assert_eq!(placed, Some((true, 0)), "placed, the item used");
    for _ in 0..3 {
        server.tick();
    }
    let adds: Vec<AddPainting> = art_msgs(&since(&mut server, a, from)).into_iter().filter_map(|m| if let ToClient::AddCustomPainting(p) = m { Some(p) } else { None }).collect();
    assert_eq!(adds.len(), 1, "{adds:?}");
    assert_eq!((adds[0].w, adds[0].h, adds[0].clear), (3, 3, true), "the spawn message carries the size and the flag");
}
