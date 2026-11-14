//! BP-14 through the packet path: a right-click on a stonecutter opens window type 12 (2 slots), packet 108 chooses a cut, packet 102 puts stone in and
//! takes the result out (the server's menu is the authority: one input per cut, the cut sound goes out), a shift-click takes the whole stack's worth, and
//! the window closes when the block is gone.

use mc_backports::ids::WINDOW_STONECUTTER;
use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::{Entity, PlayerEntity};
use mc_core::item::ItemStack;
use mc_core::menu::MenuKind;
use mc_net::packets::OpenInventoryMenu;
use mc_net::packets_gen::{InventoryMenuClickSlot, InventoryMenuConfirm, MenuClickButton, SoundEvent};
use mc_net::{In, Out, Packet};
use mc_server::Server;

fn server() -> Server {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 16);
    server.net().keep_bytes_up_to = 1 << 20;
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

/// A click (mode 0 or, with `shift`, 1) on menu slot `slot`; a refusal (the test sends no picked stack) is answered, as a client does.
fn click(server: &mut Server, idx: usize, slot: i32, shift: bool) {
    let menu_id = server.net().players[idx].open_id;
    let from = sent(server, idx);
    send_raw(server, idx, raw(&InventoryMenuClickSlot { menuId: menu_id, slot, clickData: 0, interactionId: 1, item: None, action: i32::from(shift) }));
    let rejected = since(server, idx, from).iter().any(|(id, b)| *id == 106 && !parse::<InventoryMenuConfirm>(b).accepted);
    if rejected {
        send_raw(server, idx, raw(&InventoryMenuConfirm { menuId: menu_id, interactionId: 1, accepted: true }));
    }
}

fn button(server: &mut Server, idx: usize, id: i32) {
    let menu_id = server.net().players[idx].open_id;
    send_raw(server, idx, raw(&MenuClickButton { menuId: menu_id, buttonId: id }));
}

fn join(server: &mut Server) -> (usize, (i32, i32, i32)) {
    let idx = server.login("cutter");
    // (a Rust client of this build: the windows of this game open for it)
    { let p = &mut server.net().players[idx]; (p.fb_announced, p.fb_level) = (Some(mc_core::fallback::FLOOR_LEVEL), mc_core::fallback::FLOOR_LEVEL); }
    for _ in 0..3 {
        server.tick();
    }
    let (px, py, pz) = with_player(server, idx, |p| (p.base.x.floor() as i32, p.base.y.floor() as i32, p.base.z.floor() as i32));
    let at = (px + 3, py, pz);
    let tick = server.net().ticks + 1;
    server.world_edit_at(tick, |w| {
        w.set_block_with_metadata(at.0, at.1, at.2, 200, 0, 3);
    });
    server.tick();
    (idx, at)
}

fn open(server: &mut Server, idx: usize, at: (i32, i32, i32)) -> Vec<(u8, Vec<u8>)> {
    let from = sent(server, idx);
    server.with_net(|net, w| net.open_stonecutter(w, idx, at));
    server.tick();
    since(server, idx, from)
}

fn grid(server: &mut Server, idx: usize, slot: usize) -> Option<(i32, i32, i32)> {
    with_player(server, idx, |p| p.open_menu.as_ref().and_then(|m| m.grid[slot].as_ref()).map(|s| (s.id, s.size, s.metadata)))
}

fn cursor(server: &mut Server, idx: usize) -> Option<(i32, i32)> {
    with_player(server, idx, |p| p.inventory.cursor.as_ref().map(|s| (s.id, s.size)))
}

#[test]
fn the_window_opens_as_type_12_with_two_slots_and_the_server_cuts() {
    let mut server = server();
    let (idx, at) = join(&mut server);
    with_player(&mut server, idx, |p| {
        p.abilities.creative_mode = false;
        p.inventory.items[0] = Some(ItemStack::new(1, 5, 0));
    });
    let packets = open(&mut server, idx, at);
    let open_pk = packets.iter().find(|(id, _)| *id == 100).map(|(_, b)| parse::<OpenInventoryMenu>(b)).expect("an open-window packet");
    assert_eq!((open_pk.type_, open_pk.size, open_pk.displayName.to_string_lossy().as_str()), (i32::from(WINDOW_STONECUTTER), 2, "Stonecutter"));
    assert!(matches!(with_player(&mut server, idx, |p| p.open_menu.as_ref().map(|m| m.kind.clone())), Some(MenuKind::Stonecutter(x, y, z)) if (x, y, z) == at));
    // the hotbar's first slot is menu slot 29: pick the stone up, put it in the input
    click(&mut server, idx, 29, false);
    click(&mut server, idx, 0, false);
    assert_eq!(grid(&mut server, idx, 0), Some((1, 5, 0)));
    assert_eq!(grid(&mut server, idx, 1), None, "no cut chosen yet");
    // packet 108: cut 0 of stone is the stone slab, two of them
    button(&mut server, idx, 0);
    assert_eq!(grid(&mut server, idx, 1), Some((44, 2, 0)));
    // a cut that does not exist is refused and changes nothing
    button(&mut server, idx, 99);
    assert_eq!(grid(&mut server, idx, 1), Some((44, 2, 0)));
    // the take: one stone, two slabs on the cursor, the sound out
    let from = sent(&mut server, idx);
    click(&mut server, idx, 1, false);
    assert_eq!(cursor(&mut server, idx), Some((44, 2)));
    assert_eq!(grid(&mut server, idx, 0), Some((1, 4, 0)));
    assert_eq!(grid(&mut server, idx, 1), Some((44, 2, 0)), "the cut stays chosen");
    let sounds: Vec<String> = since(&mut server, idx, from).iter().filter(|(id, _)| *id == 62).map(|(_, b)| parse::<SoundEvent>(b).name.to_string_lossy()).collect();
    assert!(sounds.iter().any(|n| n == "bp.stonecutter.cut"), "{sounds:?}");
    // the shift-click takes the rest (4 stone -> 8 slabs; the cursor's 2 stay)
    click(&mut server, idx, 1, true);
    assert_eq!(grid(&mut server, idx, 0), None);
    assert_eq!(grid(&mut server, idx, 1), None);
    let slabs = with_player(&mut server, idx, |p| p.inventory.items.iter().flatten().filter(|s| s.id == 44).map(|s| s.size).sum::<i32>());
    assert_eq!(slabs, 8);
    assert_eq!(cursor(&mut server, idx), Some((44, 2)));
}

#[test]
fn the_window_closes_when_the_block_goes_and_gives_the_input_back() {
    let mut server = server();
    let (idx, at) = join(&mut server);
    with_player(&mut server, idx, |p| {
        p.abilities.creative_mode = false;
        p.inventory.items[0] = Some(ItemStack::new(4, 7, 0));
    });
    open(&mut server, idx, at);
    click(&mut server, idx, 29, false);
    click(&mut server, idx, 0, false);
    assert_eq!(grid(&mut server, idx, 0), Some((4, 7, 0)));
    let tick = server.net().ticks + 1;
    server.world_edit_at(tick, |w| {
        w.set_block_with_metadata(at.0, at.1, at.2, 0, 0, 3);
    });
    for _ in 0..3 {
        server.tick();
    }
    assert!(with_player(&mut server, idx, |p| p.open_menu.is_none()), "an invalid menu is closed");
    assert_eq!(server.net().players[idx].open_id, 0);
}
