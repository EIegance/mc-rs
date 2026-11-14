//! CUSTOM-ART discs (A5 / A6) through the server's packet path: the Disc Lathe's window (type 14), a Blank Disc put in, `WriteDisc` over `MCRS|Art` making the
//! Custom Disc in the output (title, author, seconds, signal), the refusals; a Custom Disc in a jukebox: `PlayDisc` to the registered players within 64 blocks
//! at 0 ms, a player who comes near later joins mid-song (the time since the start), the eject stops it for everyone told, and a jukebox insert with Custom Art
//! off sends nothing extra.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::custom_art::{self, tag::DiscTag, BLANK_DISC, CUSTOM_DISC, DISC_LATHE, WINDOW_DISC_LATHE};
use mc_core::entity::{Entity, PlayerEntity};
use mc_core::item::ItemStack;
use mc_core::menu::MenuKind;
use mc_net::art_channel::{self as ch, Code, Meta, PlayDisc, ToClient, ToServer};
use mc_net::packets::{CustomPayload, OpenInventoryMenu};
use mc_net::packets_gen::{InventoryMenuClickSlot, InventoryMenuConfirm};
use mc_net::{In, JString, Out, Packet};
use mc_server::art_net::{ArtConfig, ArtState};
use mc_server::art_store::{Row, State};
use mc_server::Server;

use mc_core::custom_art::tag::DiscLook;

/// The look the tests write.
const LOOK: DiscLook = DiscLook { pattern: 2, color_a: 14, color_b: 6 };

struct Tmp(std::path::PathBuf);
impl Tmp {
    fn new(tag: &str) -> Tmp {
        let p = std::env::temp_dir().join(format!("mc_ca_disc_{}_{tag}", std::process::id()));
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

/// A stored disc of 3 s (the row is what the lathe reads; the bytes are not looked at).
fn store_disc(server: &mut Server, hash: [u8; 32], state: State) {
    let mut row = Row::new(ch::hex(&hash), Meta::Disc { seconds: 3, signal: 1 }, "someone", 0, 10, "Stored title".into());
    // (every player of these tests owns it: the lathe only writes files its player owns or co-owns)
    row.owners.extend(["lathe", "plain", "near", "late", "walker", "vanilla"].map(String::from));
    row.state = state;
    server.net().art.store_mut().unwrap().add(row).unwrap();
}

fn grid(server: &mut Server, idx: usize, slot: usize) -> Option<ItemStack> {
    with_player(server, idx, |p| p.open_menu.as_ref().and_then(|m| m.grid[slot].clone()))
}

fn write(server: &mut Server, idx: usize, hash: [u8; 32], title: &str) -> Vec<ToClient> {
    let window = server.net().players[idx].open_id as u8;
    let from = sent(server, idx);
    payload(server, idx, ch::CHANNEL, ToServer::WriteDisc { window, hash, signal: 5, look: LOOK, title: title.into() }.encode().unwrap());
    art_msgs(&since(server, idx, from))
}

#[test]
fn the_disc_lathe_writes_a_blank_disc_into_a_custom_disc() {
    let t = Tmp::new("lathe");
    let mut server = server(Some(&t));
    let idx = join(&mut server, "lathe");
    let (x, y, z) = feet(&mut server, idx);
    let at = (x + 2, y, z);
    place(&mut server, at, DISC_LATHE);
    register(&mut server, idx);
    with_player(&mut server, idx, |p| {
        p.abilities.creative_mode = false;
        p.inventory.items[0] = Some(ItemStack::new(BLANK_DISC, 3, 0));
    });
    let from = sent(&mut server, idx);
    server.with_net(|net, w| net.open_disc_lathe(w, idx, at));
    server.tick();
    let packets = since(&mut server, idx, from);
    let open = packets.iter().find(|(id, _)| *id == 100).map(|(_, b)| parse::<OpenInventoryMenu>(b)).expect("an open-window packet");
    assert_eq!((open.type_, open.size, open.displayName.to_string_lossy().as_str()), (i32::from(WINDOW_DISC_LATHE), 2, "Disc Lathe"));
    assert!(matches!(with_player(&mut server, idx, |p| p.open_menu.as_ref().map(|m| m.kind.clone())), Some(MenuKind::DiscLathe(..))));
    // the hotbar's first slot is menu slot 29: three blank discs; the input takes one (it holds one disc)
    click(&mut server, idx, 29);
    click(&mut server, idx, 0);
    assert_eq!(grid(&mut server, idx, 0).map(|s| (s.id, s.size)), Some((BLANK_DISC, 1)));
    // the output takes nothing; the two left go back to the hotbar
    click(&mut server, idx, 1);
    assert!(grid(&mut server, idx, 1).is_none());
    click(&mut server, idx, 29);
    // a hash the store does not have: refused, nothing changes
    let r = write(&mut server, idx, [1; 32], "x");
    assert_eq!(r, vec![ToClient::Result { hash: [1; 32], code: Code::Invalid, offset: 0 }]);
    assert!(grid(&mut server, idx, 1).is_none());
    store_disc(&mut server, HASH, State::Live);
    // a window that is not the open one: refused
    let window = server.net().players[idx].open_id as u8;
    payload(&mut server, idx, ch::CHANNEL, ToServer::WriteDisc { window: window.wrapping_add(1), hash: HASH, signal: 5, look: LOOK, title: "x".into() }.encode().unwrap());
    assert!(grid(&mut server, idx, 1).is_none());
    // the write: one blank disc used, the Custom Disc in the output with the title, the author, the store's length and the signal; the slot is sent
    let from = sent(&mut server, idx);
    let r = write(&mut server, idx, HASH, "Night \u{a7}cSong");
    assert!(r.is_empty(), "{r:?}");
    assert!(grid(&mut server, idx, 0).is_none());
    let out = grid(&mut server, idx, 1).expect("the written disc");
    assert_eq!(out.id, CUSTOM_DISC);
    let tag = DiscTag::from_stack(&out).expect("its tag");
    assert_eq!(tag, DiscTag { hash: ch::hex(&HASH), title: "Night cSong".into(), author: "lathe".into(), seconds: 3, signal: 5, look: LOOK });
    assert_eq!(custom_art::jukebox_signal(&out), 5);
    // (DISC-LOOK-VANILLA: the look is stored with its version, so a later look change can tell this disc from the older five-pattern ones)
    assert_eq!(out.nbt.as_ref().and_then(|t| t.get_compound(custom_art::tag::KEY)).and_then(|c| c.get_int("LookV")), Some(custom_art::tag::LOOK_VERSION));
    assert!(since(&mut server, idx, from).iter().any(|(id, _)| *id == 103), "the output slot is sent");
    // another blank disc in (the rest back); the output is full: refused
    click(&mut server, idx, 29);
    click(&mut server, idx, 0);
    click(&mut server, idx, 29);
    assert_eq!(grid(&mut server, idx, 0).map(|s| s.size), Some(1));
    let r = write(&mut server, idx, HASH, "");
    assert_eq!(r, vec![ToClient::Result { hash: HASH, code: Code::Invalid, offset: 0 }]);
    // the written disc taken out to hotbar slot 2; a write with an empty title takes the stored title
    click(&mut server, idx, 1);
    click(&mut server, idx, 30);
    assert!(write(&mut server, idx, HASH, "").is_empty());
    assert_eq!(DiscTag::from_stack(&grid(&mut server, idx, 1).unwrap()).unwrap().title, "Stored title");
    // a removed disc is not written
    store_disc(&mut server, [2; 32], State::Removed);
    click(&mut server, idx, 1);
    click(&mut server, idx, 31);
    click(&mut server, idx, 29);
    click(&mut server, idx, 0);
    assert_eq!(grid(&mut server, idx, 0).map(|s| s.id), Some(BLANK_DISC));
    let r = write(&mut server, idx, [2; 32], "");
    assert_eq!(r, vec![ToClient::Result { hash: [2; 32], code: Code::NotAllowed, offset: 0 }]);
    // closing gives the input back (dropped at the player, as a crafting grid's)
    server.with_net(|net, w| {
        let eid = net.players[idx].eid;
        mc_server::handler::with_player(w, eid, |_w, p| {
            let mut m = mc_core::menu::Menu { inv: &mut p.inventory, menu: p.open_menu.as_mut().unwrap(), creative: false, events: Vec::new(), world: None };
            m.close();
            assert!(m.events.iter().any(|e| matches!(e, mc_core::menu::MenuEvent::Drop(s) if s.id == BLANK_DISC)));
        })
    });
}

#[test]
fn a_player_who_did_not_register_or_a_server_without_custom_art_writes_nothing() {
    let mut server = server(None);
    let idx = join(&mut server, "plain");
    let (x, y, z) = feet(&mut server, idx);
    let at = (x + 2, y, z);
    place(&mut server, at, DISC_LATHE);
    register(&mut server, idx);
    with_player(&mut server, idx, |p| p.inventory.items[0] = Some(ItemStack::new(BLANK_DISC, 1, 0)));
    server.with_net(|net, w| net.open_disc_lathe(w, idx, at));
    server.tick();
    click(&mut server, idx, 29);
    click(&mut server, idx, 0);
    let r = write(&mut server, idx, HASH, "x");
    assert!(r.is_empty());
    assert!(grid(&mut server, idx, 1).is_none());
}

/// A Custom Disc of `seconds` s in the hand of `idx`, put into the jukebox at `at` the way a click does (`World::jukebox_insert`).
fn insert(server: &mut Server, at: (i32, i32, i32), seconds: i32) {
    let tick = server.net().ticks + 1;
    server.world_edit_at(tick, |w| {
        let st = DiscTag { hash: ch::hex(&HASH), title: "Night".into(), author: "a".into(), seconds, signal: 2, look: Default::default() }.to_stack();
        assert!(w.jukebox_insert(at.0, at.1, at.2, &st));
    });
}

fn eject(server: &mut Server, at: (i32, i32, i32)) {
    let tick = server.net().ticks + 1;
    server.world_edit_at(tick, |w| {
        // (JukeboxBlock.use with a record in it: `removeRecord`, event 1005 with data 0)
        assert!(w.get_block_metadata(at.0, at.1, at.2) == 1);
        w.set_block_with_metadata(at.0, at.1, at.2, 0, 0, 3);
    });
}

#[test]
fn a_custom_disc_plays_for_players_near_and_one_who_arrives_later_joins_mid_song() {
    let t = Tmp::new("play");
    let mut server = server(Some(&t));
    let a = join(&mut server, "near");
    let b = join(&mut server, "late");
    let c = join(&mut server, "vanilla");
    register(&mut server, a);
    register(&mut server, b);
    let (x, y, z) = feet(&mut server, a);
    let at = (x + 2, y, z);
    place(&mut server, at, 84);
    // b far away (100 blocks), c near but without the channel
    let tick = server.net().ticks + 1;
    server.teleport_player_at(b, tick, x as f64 + 100.5, y as f64 + 20.0, z as f64 + 0.5, 0.0, 0.0);
    server.tick();
    let (fa, fb, fc) = (sent(&mut server, a), sent(&mut server, b), sent(&mut server, c));
    insert(&mut server, at, 30);
    server.tick();
    let got_a = art_msgs(&since(&mut server, a, fa));
    assert_eq!(got_a, vec![ToClient::PlayDisc(PlayDisc { x: at.0, y: at.1, z: at.2, hash: HASH, seconds: 30, at_ms: 0, title: "Night".into() })]);
    // (the vanilla event is there too: the record's id)
    assert!(since(&mut server, a, fa).iter().any(|(id, _)| *id == 61));
    assert!(art_msgs(&since(&mut server, b, fb)).is_empty(), "too far");
    assert!(art_msgs(&since(&mut server, c, fc)).is_empty(), "not registered");
    // 3 s later b comes near: it joins 3 s in (within the check's period)
    for _ in 0..60 {
        server.tick();
    }
    let fb = sent(&mut server, b);
    let tick = server.net().ticks + 1;
    server.teleport_player_at(b, tick, x as f64 + 0.5, y as f64, z as f64 + 3.5, 0.0, 0.0);
    for _ in 0..12 {
        server.tick();
    }
    let got_b = art_msgs(&since(&mut server, b, fb));
    assert_eq!(got_b.len(), 1, "{got_b:?}");
    let ToClient::PlayDisc(p) = &got_b[0] else { panic!("PlayDisc") };
    assert_eq!((p.hash, p.seconds, (p.x, p.y, p.z)), (HASH, 30, at));
    assert!((3000..=3800).contains(&p.at_ms), "mid-song: {} ms", p.at_ms);
    // nobody is told twice
    let (fa, fb) = (sent(&mut server, a), sent(&mut server, b));
    for _ in 0..30 {
        server.tick();
    }
    assert!(art_msgs(&since(&mut server, a, fa)).is_empty());
    assert!(art_msgs(&since(&mut server, b, fb)).is_empty());
    // the jukebox is broken: both are told it stopped
    eject(&mut server, at);
    server.tick();
    let stop = ToClient::StopDisc { x: at.0, y: at.1, z: at.2 };
    assert!(art_msgs(&since(&mut server, a, fa)).contains(&stop));
    assert!(art_msgs(&since(&mut server, b, fb)).contains(&stop));
    assert!(server.net().discs.playing.is_empty());
}

#[test]
fn a_player_who_leaves_the_range_and_returns_rejoins_mid_song() {
    let t = Tmp::new("return");
    let mut server = server(Some(&t));
    let a = join(&mut server, "walker");
    register(&mut server, a);
    let (x, y, z) = feet(&mut server, a);
    let at = (x + 2, y, z);
    place(&mut server, at, 84);
    insert(&mut server, at, 60);
    server.tick();
    // away: beyond the leave range it is told the disc stopped (its client drops the stream)
    for _ in 0..40 {
        server.tick();
    }
    let fa = sent(&mut server, a);
    let tick = server.net().ticks + 1;
    server.teleport_player_at(a, tick, x as f64 + 100.5, y as f64, z as f64 + 0.5, 0.0, 0.0);
    for _ in 0..12 {
        server.tick();
    }
    let stop = ToClient::StopDisc { x: at.0, y: at.1, z: at.2 };
    assert!(art_msgs(&since(&mut server, a, fa)).contains(&stop), "told it stopped for it");
    assert_eq!(server.net().discs.playing.len(), 1, "the disc itself goes on");
    // 5 s later it comes back: told again, from the current position
    for _ in 0..100 {
        server.tick();
    }
    let fa = sent(&mut server, a);
    let tick = server.net().ticks + 1;
    server.teleport_player_at(a, tick, x as f64 + 0.5, y as f64, z as f64 + 3.5, 0.0, 0.0);
    for _ in 0..12 {
        server.tick();
    }
    let got = art_msgs(&since(&mut server, a, fa));
    let plays: Vec<_> = got.iter().filter_map(|m| if let ToClient::PlayDisc(p) = m { Some(p.clone()) } else { None }).collect();
    assert_eq!(plays.len(), 1, "{got:?}");
    assert!((7000..=8500).contains(&plays[0].at_ms), "rejoins mid-song: {} ms", plays[0].at_ms);
}

#[test]
fn a_disc_that_ended_is_not_joined_and_a_vanilla_record_or_custom_art_off_sends_nothing() {
    let t = Tmp::new("ended");
    let mut server = server(Some(&t));
    let a = join(&mut server, "near");
    register(&mut server, a);
    let (x, y, z) = feet(&mut server, a);
    let at = (x + 2, y, z);
    place(&mut server, at, 84);
    insert(&mut server, at, 1);
    server.tick();
    assert_eq!(server.net().discs.playing.len(), 1);
    // 1 s of song and the grace: over, forgotten without a stop
    for _ in 0..80 {
        server.tick();
    }
    assert!(server.net().discs.playing.is_empty());
    // a vanilla record: no art message
    let fa = sent(&mut server, a);
    place(&mut server, (x - 2, y, z), 84);
    let tick = server.net().ticks + 1;
    server.world_edit_at(tick, |w| {
        assert!(w.jukebox_insert(x - 2, y, z, &ItemStack::new(2257, 1, 0)));
    });
    server.tick();
    assert!(art_msgs(&since(&mut server, a, fa)).is_empty());
    // Custom Art off: a custom disc goes in (the vanilla path), nothing else is sent
    let mut off = self::server(None);
    let a = join(&mut off, "off");
    register(&mut off, a);
    let (x, y, z) = feet(&mut off, a);
    place(&mut off, (x + 2, y, z), 84);
    let fa = sent(&mut off, a);
    insert(&mut off, (x + 2, y, z), 30);
    off.tick();
    let msgs = art_msgs(&since(&mut off, a, fa));
    assert!(msgs.is_empty(), "{msgs:?}");
    assert!(off.net().discs.playing.is_empty());
}
