//! EXT-SORT-8 on the server (design 14.6): the Hello handshake, an Apply on the player's own window and on an open ender chest, and every
//! reason an Apply is refused, which leaves the state alone.

use super::*;
use crate::Server;
use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::Entity;
use mc_core::inv_sort::assist::{self, Entry, Reason, EMPTY};
use mc_core::item::ItemStack;
use mc_net::packets_gen::InventoryMenuSlotContent;
use mc_net::{In, Out, Packet};

fn server() -> Server {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 16);
    server.net().arbitrary_attr_hashes = true;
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

fn send_channel(server: &mut Server, idx: usize, channel: &str, data: Vec<u8>) {
    let t = server.net().ticks + 1;
    server.queue_incoming(idx, t, raw(&CustomPayload { channel: JString::from(channel), size: data.len() as i32, data: Some(data) }));
    server.tick();
}

fn joined(rust: bool) -> (Server, usize) {
    let mut s = server();
    let idx = s.login("Sorter");
    for _ in 0..3 {
        s.tick();
    }
    if rust {
        send_channel(&mut s, idx, "REGISTER", b"MCRS|Skin\0MCRS|Sort".to_vec());
    }
    (s, idx)
}

fn with_player<R>(s: &mut Server, idx: usize, f: impl FnOnce(&mut mc_core::entity::PlayerEntity) -> R) -> R {
    s.with_net(|net, world| {
        let eid = net.players[idx].eid;
        match world.entity_map.get_mut(&eid) {
            Some(Entity::Player(p)) => f(p),
            _ => panic!("the player is in the world"),
        }
    })
}

fn sent(s: &mut Server, idx: usize) -> usize {
    s.net().players[idx].sent.len()
}

/// The `MCRS|Sort` messages the server sent from `from` on.
fn replies(s: &mut Server, idx: usize, from: usize) -> Vec<ch::ToClient> {
    s.net().players[idx].sent[from..]
        .iter()
        .filter(|p| p.id == 250)
        .filter_map(|p| {
            let mut c = CustomPayload::default();
            c.read(&mut In::new(p.bytes.as_ref().expect("kept"))).unwrap();
            (c.channel.to_string_lossy() == ch::CHANNEL).then(|| ch::decode_to_client(c.data.as_deref().unwrap()).unwrap())
        })
        .collect()
}

fn slot_packets(s: &mut Server, idx: usize, from: usize) -> Vec<i32> {
    s.net().players[idx].sent[from..]
        .iter()
        .filter(|p| p.id == 103)
        .map(|p| {
            let mut c = InventoryMenuSlotContent::default();
            c.read(&mut In::new(p.bytes.as_ref().expect("kept"))).unwrap();
            c
        })
        .filter(|c| c.menuId >= 0)
        .map(|c| c.slot)
        .collect()
}

/// Sends an Apply and ticks; the reply (None: no message at all).
fn apply(s: &mut Server, idx: usize, a: &ch::Apply) -> Option<ch::ToClient> {
    let from = sent(s, idx);
    send_channel(s, idx, ch::CHANNEL, ch::encode_apply(a).unwrap());
    replies(s, idx, from).into_iter().next()
}

fn tick_gap(s: &mut Server) {
    s.tick();
    s.tick();
}

fn stack(id: i32, n: i32) -> Option<ItemStack> {
    Some(ItemStack::new(id, n, 0))
}

/// The main inventory and hotbar of window 0 (slots 9..45) with a few stacks.
fn fill_window0(s: &mut Server, idx: usize) {
    with_player(s, idx, |p| {
        p.inventory.items.iter_mut().for_each(|x| *x = None);
        p.inventory.items[0] = stack(4, 30);
        p.inventory.items[9] = stack(3, 5);
        p.inventory.items[10] = stack(4, 40);
        p.inventory.items[20] = stack(263, 12);
        p.inventory.items[35] = stack(3, 20);
    });
    // (the client has been told the window: the tracked state is the server's)
    s.with_net(|net, w| net.send_player_menu_contents(w, idx));
    s.tick();
}

fn window0_stacks(s: &mut Server, idx: usize) -> Vec<Option<ItemStack>> {
    with_player(s, idx, |p| (9..45).map(|slot| mc_core::menu::slot_of(&p.inventory, &p.menu, slot).cloned()).collect())
}

fn slots0() -> Vec<u8> {
    (9..45).collect()
}

/// An Apply that turns the window-0 section into its `target`.
fn apply_to(s: &mut Server, idx: usize, window: i8, txn: u16, target: &[Option<ItemStack>]) -> ch::Apply {
    let before = window0_stacks(s, idx);
    let slots = slots0();
    ch::Apply { txn, window, before: assist::section_hash(&slots, &before), entries: assist::entries_for(&before, target).expect("a conserving target"), slots }
}

fn brief(v: &[Option<ItemStack>]) -> Vec<Option<(i32, i32)>> {
    v.iter().map(|x| x.as_ref().map(|x| (x.id, x.size))).collect()
}

fn counts(v: &[Option<ItemStack>]) -> std::collections::BTreeMap<i32, i32> {
    let mut m = std::collections::BTreeMap::new();
    for s in v.iter().flatten() {
        *m.entry(s.id).or_insert(0) += s.size;
    }
    m
}

/// The section's stacks sorted by item id and merged: what a real sort would aim at.
fn sorted_target(before: &[Option<ItemStack>]) -> Vec<Option<ItemStack>> {
    let mut merged: Vec<ItemStack> = mc_core::inv_sort::merged_multiset(&before.iter().flatten().cloned().collect::<Vec<_>>());
    merged.sort_by_key(|s| s.id);
    let mut t: Vec<Option<ItemStack>> = merged.into_iter().map(Some).collect();
    t.resize(before.len(), None);
    t
}

#[test]
fn a_rust_client_that_registers_is_sent_hello_once_and_a_vanilla_one_nothing() {
    let (mut s, idx) = joined(true);
    let from = 0;
    assert_eq!(replies(&mut s, idx, from), vec![ch::ToClient::Hello { version: ch::VERSION, flags: ch::FLAG_PLAYER }]);
    send_channel(&mut s, idx, "REGISTER", b"MCRS|Sort".to_vec());
    assert_eq!(replies(&mut s, idx, from).len(), 1, "registering twice does not say Hello twice");
    // a vanilla client never registers: no byte of the channel, and an Apply it sends is ignored
    let (mut v, vidx) = joined(false);
    fill_window0(&mut v, vidx);
    let target = sorted_target(&window0_stacks(&mut v, vidx));
    let a = apply_to(&mut v, vidx, 0, 1, &target);
    let before = brief(&window0_stacks(&mut v, vidx));
    assert_eq!(apply(&mut v, vidx, &a), None);
    assert_eq!(replies(&mut v, vidx, 0), vec![]);
    assert_eq!(brief(&window0_stacks(&mut v, vidx)), before, "nothing was changed");
}

#[test]
fn sort_assist_off_sends_nothing_and_changes_nothing() {
    let mut s = server();
    s.net().sort_assist = false;
    let idx = s.login("Sorter");
    for _ in 0..3 {
        s.tick();
    }
    send_channel(&mut s, idx, "REGISTER", b"MCRS|Sort".to_vec());
    assert_eq!(replies(&mut s, idx, 0), vec![]);
    assert!(!s.net().players[idx].sort_registered);
    fill_window0(&mut s, idx);
    let target = sorted_target(&window0_stacks(&mut s, idx));
    let a = apply_to(&mut s, idx, 0, 1, &target);
    let before = brief(&window0_stacks(&mut s, idx));
    assert_eq!(apply(&mut s, idx, &a), None);
    assert_eq!(brief(&window0_stacks(&mut s, idx)), before);
}

#[test]
fn an_apply_on_the_players_window_moves_the_stacks_and_tells_the_player_every_changed_slot() {
    let (mut s, idx) = joined(true);
    fill_window0(&mut s, idx);
    tick_gap(&mut s);
    let before = window0_stacks(&mut s, idx);
    let target = sorted_target(&before);
    let a = apply_to(&mut s, idx, 0, 77, &target);
    let from = sent(&mut s, idx);
    let reply = apply(&mut s, idx, &a);
    assert_eq!(reply, Some(ch::ToClient::Done { txn: 77 }));
    let after = window0_stacks(&mut s, idx);
    for (i, (got, want)) in after.iter().zip(&target).enumerate() {
        let g = got.as_ref().map(|x| (x.id, x.size));
        assert_eq!(g, want.as_ref().map(|x| (x.id, x.size)), "slot {}", 9 + i);
    }
    assert_eq!(counts(&after), counts(&before), "nothing created or lost");
    let changed: Vec<i32> = (0..36).filter(|&i| before[i].as_ref().map(|x| (x.id, x.size)) != after[i].as_ref().map(|x| (x.id, x.size))).map(|i| 9 + i as i32).collect();
    let told = slot_packets(&mut s, idx, from);
    assert_eq!(told, changed, "a 103 for each changed slot, before Done");
    // the 103s come before Done in the byte stream
    let order: Vec<u8> = s.net().players[idx].sent[from..].iter().filter(|p| p.id == 103 || p.id == 250).map(|p| p.id).collect();
    assert_eq!(order.last(), Some(&250));
}

#[test]
fn an_apply_sorts_an_open_ender_chest_and_the_player_part_together() {
    let (mut s, idx) = joined(true);
    with_player(&mut s, idx, |p| {
        p.ender_items = vec![None; 27];
        p.ender_items[3] = stack(4, 20);
        p.ender_items[20] = stack(4, 50);
        p.ender_items[5] = stack(264, 3);
        p.inventory.items.iter_mut().for_each(|x| *x = None);
        p.inventory.items[12] = stack(4, 10);
    });
    // (an ender chest block a step from the player: the window closes at once without one)
    let (px, py, pz) = with_player(&mut s, idx, |p| (p.base.x.floor() as i32, p.base.y.floor() as i32, p.base.z.floor() as i32));
    let pos = (px + 2, py, pz);
    let t = s.net().ticks + 1;
    s.world_edit_at(t, |w| {
        w.set_block_with_metadata(pos.0, pos.1, pos.2, 130, 2, 3);
    });
    s.tick();
    s.with_net(|net, w| net.open_ender_chest(w, idx, pos));
    s.tick();
    tick_gap(&mut s);
    let window = s.net().players[idx].open_id;
    assert!(window > 0);
    // the section: the chest's 27 slots and the player's main inventory (slots 27..54): every cobblestone into the chest, merged
    let slots: Vec<u8> = (0..54).collect();
    let stacks = |s: &mut Server| -> Vec<Option<ItemStack>> {
        with_player(s, idx, |p| {
            let m = p.open_menu.as_ref().unwrap();
            (0..54).map(|slot| mc_core::menu::slot_of(&p.inventory, m, slot).cloned()).collect()
        })
    };
    let before = stacks(&mut s);
    let mut target: Vec<Option<ItemStack>> = vec![None; 54];
    target[0] = stack(264, 3);
    target[1] = stack(4, 64);
    target[2] = stack(4, 16);
    let e = assist::entries_for(&before, &target).expect("conserving");
    let a = ch::Apply { txn: 5, window: window as i8, before: assist::section_hash(&slots, &before), slots: slots.clone(), entries: e };
    assert_eq!(apply(&mut s, idx, &a), Some(ch::ToClient::Done { txn: 5 }));
    let after = stacks(&mut s);
    assert_eq!(after.iter().map(|x| x.as_ref().map(|x| (x.id, x.size))).collect::<Vec<_>>(), target.iter().map(|x| x.as_ref().map(|x| (x.id, x.size))).collect::<Vec<_>>());
    let ender = with_player(&mut s, idx, |p| p.ender_items.iter().map(|x| x.as_ref().map(|x| (x.id, x.size))).collect::<Vec<_>>());
    assert_eq!(ender[..3], [Some((264, 3)), Some((4, 64)), Some((4, 16))], "the ender chest's own contents changed");
    // a slot of the player's crafting area or armour (not in this menu's player part) cannot be named, nor one past the window
    tick_gap(&mut s);
    let bad = ch::Apply { txn: 6, window: window as i8, before: 0, slots: vec![99], entries: vec![Entry { src: EMPTY, count: 0 }] };
    assert_eq!(apply(&mut s, idx, &bad), Some(ch::ToClient::Refused { txn: 6, reason: Reason::NotAllowed as u8 }));
    // the window closes: an Apply of the old window is stale
    tick_gap(&mut s);
    s.with_net(|net, w| net.close_menu(w, idx));
    s.tick();
    tick_gap(&mut s);
    let stale = ch::Apply { txn: 7, window: window as i8, before: 0, slots: vec![], entries: vec![] };
    assert_eq!(apply(&mut s, idx, &stale), Some(ch::ToClient::Refused { txn: 7, reason: Reason::Stale as u8 }));
}

#[test]
fn every_refusal_changes_nothing() {
    let (mut s, idx) = joined(true);
    fill_window0(&mut s, idx);
    let before = window0_stacks(&mut s, idx);
    let target = sorted_target(&before);
    let good = apply_to(&mut s, idx, 0, 1, &target);
    let slots = slots0();
    let refuse = |s: &mut Server, a: ch::Apply, reason: Reason, what: &str| {
        tick_gap(s);
        let txn = a.txn;
        assert_eq!(apply(s, idx, &a), Some(ch::ToClient::Refused { txn, reason: reason as u8 }), "{what}");
        assert_eq!(window0_stacks(s, idx).iter().map(|x| x.as_ref().map(|x| (x.id, x.size))).collect::<Vec<_>>(), before.iter().map(|x| x.as_ref().map(|x| (x.id, x.size))).collect::<Vec<_>>(), "{what}: the window changed");
    };
    refuse(&mut s, ch::Apply { before: good.before ^ 1, txn: 2, ..good.clone() }, Reason::Stale, "a stale hash");
    refuse(&mut s, ch::Apply { window: 3, txn: 3, ..good.clone() }, Reason::Stale, "another window");
    // a crafting-grid slot (1) and an armour slot (5) are not the player's main part
    for (n, slot) in [(4u16, 1u8), (5, 5), (6, 0), (7, 45), (8, 255)] {
        let mut sl = slots.clone();
        sl[0] = slot;
        let mut e = good.entries.clone();
        e[0] = Entry { src: EMPTY, count: 0 };
        refuse(&mut s, ch::Apply { slots: sl, entries: e, txn: n, ..good.clone() }, Reason::NotAllowed, &format!("slot {slot}"));
    }
    let mut dup = slots.clone();
    dup[1] = dup[0];
    refuse(&mut s, ch::Apply { slots: dup, txn: 9, ..good.clone() }, Reason::NotAllowed, "a slot named twice");
    // a duplicated stack: two slots copy one source
    let mut e = good.entries.clone();
    let src = e.iter().find(|x| x.src != EMPTY).map(|x| x.src).unwrap();
    let free = e.iter().position(|x| x.src == EMPTY).unwrap();
    e[free] = Entry { src, count: 1 };
    refuse(&mut s, ch::Apply { entries: e, txn: 10, ..good.clone() }, Reason::NotConserved, "a duplicated stack");
    // an overcount
    let mut e = good.entries.clone();
    let i = e.iter().position(|x| x.src != EMPTY).unwrap();
    e[i].count = 65;
    refuse(&mut s, ch::Apply { entries: e, txn: 11, ..good.clone() }, Reason::NotConserved, "over 64");
    // a lost stack
    let mut e = good.entries.clone();
    e[i] = Entry { src: EMPTY, count: 0 };
    refuse(&mut s, ch::Apply { entries: e, txn: 12, ..good.clone() }, Reason::NotConserved, "a lost stack");
    // a short list of entries and a source that is empty
    refuse(&mut s, ch::Apply { window: 0, slots: slots[..3].to_vec(), entries: good.entries[..3].to_vec(), txn: 13, before: assist::section_hash(&slots[..3], &before[..3]) }, Reason::NotConserved, "a partial section that loses items");
    // the cursor holds a stack
    with_player(&mut s, idx, |p| p.inventory.cursor = stack(1, 1));
    refuse(&mut s, ch::Apply { txn: 14, ..good.clone() }, Reason::Unsynced, "the cursor");
    with_player(&mut s, idx, |p| p.inventory.cursor = None);
    // the window is not synced (a refused click is waiting for the client's answer)
    s.net().players[idx].menu_synced = false;
    refuse(&mut s, ch::Apply { txn: 15, ..good.clone() }, Reason::Unsynced, "unsynced");
    s.net().players[idx].menu_synced = true;
    // and the good one still works afterwards
    tick_gap(&mut s);
    assert_eq!(apply(&mut s, idx, &ch::Apply { txn: 16, ..good }), Some(ch::ToClient::Done { txn: 16 }));
}

#[test]
fn two_applys_in_two_ticks_are_busy() {
    let (mut s, idx) = joined(true);
    fill_window0(&mut s, idx);
    tick_gap(&mut s);
    let target = sorted_target(&window0_stacks(&mut s, idx));
    let a = apply_to(&mut s, idx, 0, 1, &target);
    assert_eq!(apply(&mut s, idx, &a), Some(ch::ToClient::Done { txn: 1 }));
    let again = apply_to(&mut s, idx, 0, 2, &target);
    assert_eq!(apply(&mut s, idx, &again), Some(ch::ToClient::Refused { txn: 2, reason: Reason::Busy as u8 }), "the next tick");
    tick_gap(&mut s);
    assert_eq!(apply(&mut s, idx, &ch::Apply { txn: 3, ..again }), Some(ch::ToClient::Done { txn: 3 }), "two ticks later it is fine");
}

#[test]
fn garbage_on_the_channel_is_ignored() {
    let (mut s, idx) = joined(true);
    let from = sent(&mut s, idx);
    send_channel(&mut s, idx, ch::CHANNEL, vec![]);
    send_channel(&mut s, idx, ch::CHANNEL, vec![1, 2, 3]);
    send_channel(&mut s, idx, ch::CHANNEL, vec![9; 40]);
    send_channel(&mut s, idx, ch::CHANNEL, vec![ch::MSG_APPLY; 2000]);
    assert_eq!(replies(&mut s, idx, from), vec![]);
}
