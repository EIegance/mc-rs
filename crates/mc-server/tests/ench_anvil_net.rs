//! ENCH-5 through the real packet path (queued packets 102 / 250 / `MC|ItemName` -> `handle_incoming` -> the logs of what the server sent): the
//! rework's anvil for an ext-capable client and for a vanilla one (window property 0 is the real cost, the result slot is re-sent to a
//! vanilla client even when unchanged, the quote as a chat line, a refusal as a Notice or a chat line), a take that consumes exactly the
//! quote (levels and diamonds), costs above 39 levels, and the extension off (no extension byte, vanilla's "Too Expensive").

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::ench_ext::EnchConfig;
use mc_core::enchant::{add_enchantment, add_stored_enchantment};
use mc_core::entity::{Entity, PlayerEntity};
use mc_core::item::ItemStack;
use mc_net::ench_channel as ch;
use mc_net::packets::CustomPayload;
use mc_net::packets_gen::{ChatMessage, InventoryMenuClickSlot, InventoryMenuConfirm, InventoryMenuData, InventoryMenuSlotContent};
use mc_net::{In, JString, Out, Packet};
use mc_server::Server;
use std::sync::Arc;

const PICKAXE: i32 = 278;
const DIAMOND: i32 = 264;
const EFFICIENCY: i32 = 32;
const UNBREAKING: i32 = 34;
const FORTUNE: i32 = 35;

thread_local! {
    static SITE: std::cell::Cell<Option<(i32, i32, i32)>> = const { std::cell::Cell::new(None) };
}

/// The config of a server that talks (`messages.hints=true`): chat quotes, refusal texts and Notice packets are sent only then.
fn hinted() -> EnchConfig {
    EnchConfig { messages_hints: true, ..EnchConfig::default() }
}

fn server(cfg: Option<EnchConfig>) -> Server {
    SITE.with(|c| c.set(None));
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    world.live_seed = Some(0x5EED_1234);
    let mut server = Server::new(world, 3, 20, 16);
    server.net().arbitrary_attr_hashes = true;
    server.net().keep_bytes_up_to = 1 << 20;
    server.net().ench_config = cfg.map(Arc::new);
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

fn send_channel(server: &mut Server, idx: usize, channel: &str, data: Vec<u8>) {
    send_raw(server, idx, raw(&CustomPayload { channel: JString::from(channel), size: data.len() as i32, data: Some(data) }));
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

fn ench_messages(packets: &[(u8, Vec<u8>)]) -> Vec<ch::Message> {
    packets
        .iter()
        .filter(|(id, _)| *id == 250)
        .filter_map(|(_, b)| {
            let p: CustomPayload = parse(b);
            (p.channel.to_string_lossy() == ch::CHANNEL).then(|| ch::decode(p.data.as_deref().unwrap()).expect("a well-formed message"))
        })
        .collect()
}

fn chats(packets: &[(u8, Vec<u8>)]) -> Vec<String> {
    packets.iter().filter(|(id, _)| *id == 3).map(|(_, b)| parse::<ChatMessage>(b).message.to_string_lossy().replace("\\u003e", ">")).collect()
}

/// The values of window property 0 sent, in order.
fn prop0(packets: &[(u8, Vec<u8>)]) -> Vec<i32> {
    packets.iter().filter(|(id, _)| *id == 105).map(|(_, b)| parse::<InventoryMenuData>(b)).filter(|d| d.dataId == 0).map(|d| d.value).collect()
}

/// The slot-2 updates of the open window: the item (id, size, damage) or None.
fn slot2(packets: &[(u8, Vec<u8>)]) -> Vec<Option<(i32, i32, i32)>> {
    packets
        .iter()
        .filter(|(id, _)| *id == 103)
        .map(|(_, b)| parse::<InventoryMenuSlotContent>(b))
        .filter(|p| p.menuId > 0 && p.slot == 2)
        .map(|p| p.item.map(|i| (i.id, i.size, i.metadata)))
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

fn name(server: &mut Server, idx: usize, text: &str) {
    send_channel(server, idx, "MC|ItemName", text.as_bytes().to_vec());
}

fn join(server: &mut Server, who: &str, rust: bool) -> (usize, (i32, i32, i32)) {
    let idx = server.login(who);
    for _ in 0..3 {
        server.tick();
    }
    if rust {
        send_channel(server, idx, ch::REGISTER, ch::register_list(&["MCRS|Skin", ch::CHANNEL]));
        send_channel(server, idx, ch::CHANNEL, ch::encode_ack());
    }
    let site = match SITE.with(|c| c.get()) {
        Some(t) => {
            let tick = server.net().ticks + 1;
            server.teleport_player_at(idx, tick, f64::from(t.0) - 1.5, f64::from(t.1), f64::from(t.2) + 0.5, 0.0, 0.0);
            server.tick();
            t
        }
        None => {
            let (px, py, pz) = with_player(server, idx, |p| (p.base.x.floor() as i32, p.base.y.floor() as i32, p.base.z.floor() as i32));
            let t = (px + 3, py, pz);
            let tick = server.net().ticks + 1;
            server.world_edit_at(tick, |w| {
                w.set_block_with_metadata(t.0, t.1, t.2, 145, 0, 3);
            });
            server.tick();
            SITE.with(|c| c.set(Some(t)));
            t
        }
    };
    (idx, site)
}

fn open(server: &mut Server, idx: usize, pos: (i32, i32, i32)) {
    server.with_net(|net, w| net.open_anvil(w, idx, pos));
    server.tick();
}

fn give(server: &mut Server, idx: usize, slot: usize, stack: ItemStack) {
    with_player(server, idx, |p| p.inventory.items[slot] = Some(stack));
}

fn set_level(server: &mut Server, idx: usize, xp: i32) {
    with_player(server, idx, |p| p.xp_level = xp);
}

fn level(server: &mut Server, idx: usize) -> i32 {
    with_player(server, idx, |p| p.xp_level)
}

fn heavy(damage: i32) -> ItemStack {
    let mut s = ItemStack::new(PICKAXE, 1, damage);
    for (e, l) in [(EFFICIENCY, 5), (UNBREAKING, 3), (FORTUNE, 3)] {
        add_enchantment(&mut s, e, l);
    }
    s
}

/// Hotbar 0 (menu slot 30) into the anvil's left slot, hotbar 1 (menu slot 31) into the right one.
fn place(server: &mut Server, idx: usize) {
    click(server, idx, 30);
    click(server, idx, 0);
    click(server, idx, 31);
    click(server, idx, 1);
}

fn slot_size(server: &mut Server, idx: usize, slot: usize) -> Option<i32> {
    with_player(server, idx, |p| p.open_menu.as_ref().and_then(|m| m.grid[slot].as_ref()).map(|s| s.size))
}

fn cursor(server: &mut Server, idx: usize) -> Option<ItemStack> {
    with_player(server, idx, |p| p.inventory.cursor.clone())
}

#[test]
fn a_capable_client_gets_the_real_cost_and_the_take_consumes_exactly_the_quote() {
    let mut server = server(Some(hinted()));
    let (idx, anvil) = join(&mut server, "rust", true);
    assert!(server.net().players[idx].ench_capable);
    give(&mut server, idx, 0, heavy(1561));
    give(&mut server, idx, 1, ItemStack::new(DIAMOND, 64, 0));
    set_level(&mut server, idx, 30);
    open(&mut server, idx, anvil);
    let from = sent(&mut server, idx);
    place(&mut server, idx);
    let packets = since(&mut server, idx, from);
    assert_eq!(prop0(&packets).last(), Some(&4), "design 4.6: the first full repair of a heavy pickaxe costs 4 levels");
    assert!(chats(&packets).is_empty() && ench_messages(&packets).is_empty(), "a capable client gets no chat quote");
    // a recomputation that changes nothing sends no result again to a capable client
    let from = sent(&mut server, idx);
    name(&mut server, idx, "");
    assert!(slot2(&since(&mut server, idx, from)).is_empty());
    // the take: 4 levels, 7 of the 64 diamonds
    click(&mut server, idx, 2);
    let taken = cursor(&mut server, idx).expect("the repaired pickaxe is on the cursor");
    assert_eq!((taken.id, taken.metadata), (PICKAXE, 0));
    assert_eq!(level(&mut server, idx), 26);
    assert_eq!(slot_size(&mut server, idx, 1), Some(57));
    assert!(slot_size(&mut server, idx, 0).is_none());
}

#[test]
fn a_vanilla_client_is_resent_the_result_and_told_the_quote_in_chat() {
    let mut server = server(Some(hinted()));
    let (idx, anvil) = join(&mut server, "vanilla", false);
    assert!(!server.net().players[idx].ench_capable);
    give(&mut server, idx, 0, heavy(1561));
    give(&mut server, idx, 1, ItemStack::new(DIAMOND, 64, 0));
    set_level(&mut server, idx, 30);
    open(&mut server, idx, anvil);
    let from = sent(&mut server, idx);
    place(&mut server, idx);
    let packets = since(&mut server, idx, from);
    assert_eq!(prop0(&packets).last(), Some(&4));
    assert_eq!(slot2(&packets).last(), Some(&Some((PICKAXE, 1, 0))), "the repaired pickaxe is in the result slot");
    let lines = chats(&packets);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("Anvil: 7 x Diamond -> +100 % durability, 4 levels"), "{}", lines[0]);
    assert!(!lines[0].contains("Too Expensive"));
    // the vanilla client recomputes a vanilla result on every input change: the server sends the result slot even when it is unchanged
    let from = sent(&mut server, idx);
    name(&mut server, idx, "");
    let packets = since(&mut server, idx, from);
    assert_eq!(slot2(&packets), vec![Some((PICKAXE, 1, 0))]);
    assert_eq!(prop0(&packets), vec![4]);
    assert!(chats(&packets).is_empty(), "an unchanged quote is not repeated");
    // it can take it: the same consumption
    click(&mut server, idx, 2);
    assert_eq!(level(&mut server, idx), 26);
    assert_eq!(slot_size(&mut server, idx, 1), Some(57));
}

#[test]
fn costs_above_39_levels_are_offered_and_payable_with_a_chat_note_for_vanilla_clients() {
    let mut server = server(Some(hinted()));
    let (idx, anvil) = join(&mut server, "vanilla", false);
    let mut tool = ItemStack::new(PICKAXE, 1, 0);
    for (e, l) in [(EFFICIENCY, 5), (UNBREAKING, 3)] {
        add_enchantment(&mut tool, e, l);
    }
    mc_core::anvil::set_repair_cost(&mut tool, 61);
    let mut book = ItemStack::new(403, 1, 0);
    add_stored_enchantment(&mut book, FORTUNE, 3);
    give(&mut server, idx, 0, tool);
    give(&mut server, idx, 1, book);
    set_level(&mut server, idx, 100);
    open(&mut server, idx, anvil);
    let from = sent(&mut server, idx);
    place(&mut server, idx);
    let packets = since(&mut server, idx, from);
    let cost = *prop0(&packets).last().expect("the cost is sent");
    assert!(cost >= 40, "{cost}");
    assert_eq!(slot2(&packets).last().map(|s| s.is_some()), Some(true));
    assert!(chats(&packets).iter().any(|l| l.contains("Too Expensive") && l.contains("still works")), "{:?}", chats(&packets));
    click(&mut server, idx, 2);
    assert!(cursor(&mut server, idx).is_some());
    assert_eq!(level(&mut server, idx), 100 - cost);
}

#[test]
fn a_book_on_an_exceptional_item_is_refused_with_a_notice_or_a_chat_line() {
    for rust in [true, false] {
        let mut server = server(Some(hinted()));
        let (idx, anvil) = join(&mut server, "p", rust);
        let mut ex = ItemStack::new(PICKAXE, 1, 0);
        add_enchantment(&mut ex, EFFICIENCY, 6);
        let mut book = ItemStack::new(403, 1, 0);
        add_stored_enchantment(&mut book, UNBREAKING, 1);
        give(&mut server, idx, 0, ex);
        give(&mut server, idx, 1, book);
        set_level(&mut server, idx, 100);
        open(&mut server, idx, anvil);
        let from = sent(&mut server, idx);
        place(&mut server, idx);
        let packets = since(&mut server, idx, from);
        let text = "Enchanted books cannot be applied to exceptional items";
        if rust {
            let msgs = ench_messages(&packets);
            assert_eq!(msgs.len(), 1, "told once: {msgs:?}");
            assert!(matches!(&msgs[0], ch::Message::Notice { code, text: t } if *code == mc_core::ench_ext::notice::BOOK && t == text), "{msgs:?}");
            assert!(chats(&packets).is_empty());
        } else {
            assert!(ench_messages(&packets).is_empty());
            assert_eq!(chats(&packets).iter().filter(|l| l.contains(text)).count(), 1, "{:?}", chats(&packets));
        }
        assert!(with_player(&mut server, idx, |p| p.open_menu.as_ref().unwrap().grid[2].is_none()));
    }
}

#[test]
fn the_extension_off_is_vanilla_too_expensive_and_sends_nothing_extra() {
    let mut server = server(None);
    let (idx, anvil) = join(&mut server, "p", true);
    let mut tool = ItemStack::new(PICKAXE, 1, 0);
    for (e, l) in [(EFFICIENCY, 5), (UNBREAKING, 3)] {
        add_enchantment(&mut tool, e, l);
    }
    mc_core::anvil::set_repair_cost(&mut tool, 61);
    let mut book = ItemStack::new(403, 1, 0);
    add_stored_enchantment(&mut book, FORTUNE, 3);
    give(&mut server, idx, 0, tool);
    give(&mut server, idx, 1, book);
    set_level(&mut server, idx, 100);
    open(&mut server, idx, anvil);
    let from = sent(&mut server, idx);
    place(&mut server, idx);
    let packets = since(&mut server, idx, from);
    assert!(with_player(&mut server, idx, |p| p.open_menu.as_ref().unwrap().grid[2].is_none()), "vanilla: 40 levels or more is refused");
    assert!(prop0(&packets).is_empty(), "vanilla's server sends the cost only when the window opens");
    assert!(chats(&packets).is_empty() && ench_messages(&packets).is_empty());
    assert!(slot2(&packets).is_empty());
}

#[test]
fn chat_quotes_are_at_most_one_a_second_and_can_be_switched_off() {
    let cfg = EnchConfig { anvil_vanilla_chat_quotes: false, ..hinted() };
    let mut server = server(Some(cfg));
    let (idx, anvil) = join(&mut server, "vanilla", false);
    give(&mut server, idx, 0, heavy(1561));
    give(&mut server, idx, 1, ItemStack::new(DIAMOND, 64, 0));
    set_level(&mut server, idx, 30);
    open(&mut server, idx, anvil);
    let from = sent(&mut server, idx);
    place(&mut server, idx);
    assert!(chats(&since(&mut server, idx, from)).is_empty(), "anvil.vanilla-chat-quotes=false");
    assert_eq!(prop0(&since(&mut server, idx, from)).last(), Some(&4), "the property and the result are still sent");
}

/// `messages.hints=false` (the default): the server says nothing on the anvil, to either kind of client. The cost property and the result
/// slot are still sent (the screens need them); only the chat quotes, the refusal texts and the Notice packets stay away.
#[test]
fn with_messages_off_the_anvil_says_nothing() {
    assert!(!EnchConfig::default().messages_hints);
    for rust in [true, false] {
        // a refused book, and a quote of a repair
        let mut server = default_server();
        let (idx, anvil) = join(&mut server, "p", rust);
        let mut ex = ItemStack::new(PICKAXE, 1, 0);
        add_enchantment(&mut ex, EFFICIENCY, 6);
        let mut book = ItemStack::new(403, 1, 0);
        add_stored_enchantment(&mut book, UNBREAKING, 1);
        give(&mut server, idx, 0, ex);
        give(&mut server, idx, 1, book);
        set_level(&mut server, idx, 100);
        open(&mut server, idx, anvil);
        let from = sent(&mut server, idx);
        place(&mut server, idx);
        let packets = since(&mut server, idx, from);
        assert!(chats(&packets).is_empty() && ench_messages(&packets).is_empty(), "rust {rust}: a refusal is silent");
        assert!(with_player(&mut server, idx, |p| p.open_menu.as_ref().unwrap().grid[2].is_none()));

        let mut server = default_server();
        let (idx, anvil) = join(&mut server, "p", rust);
        give(&mut server, idx, 0, heavy(1561));
        give(&mut server, idx, 1, ItemStack::new(DIAMOND, 64, 0));
        set_level(&mut server, idx, 30);
        open(&mut server, idx, anvil);
        let from = sent(&mut server, idx);
        place(&mut server, idx);
        let packets = since(&mut server, idx, from);
        assert!(chats(&packets).is_empty() && ench_messages(&packets).is_empty(), "rust {rust}: a quote is silent");
        assert_eq!(prop0(&packets).last(), Some(&4), "the cost property is still sent");
    }
}

fn default_server() -> Server {
    server(Some(EnchConfig::default()))
}

#[test]
fn a_quote_held_back_by_the_one_a_second_limit_is_sent_after_the_window() {
    // E4 (ENCH-FIX-1122): the newest quote must not be lost when it changes inside the 20-tick window
    let mut server = server(Some(hinted()));
    let (idx, anvil) = join(&mut server, "vanilla", false);
    give(&mut server, idx, 0, heavy(1561));
    give(&mut server, idx, 1, ItemStack::new(DIAMOND, 64, 0));
    set_level(&mut server, idx, 30);
    open(&mut server, idx, anvil);
    let from = sent(&mut server, idx);
    place(&mut server, idx);
    assert_eq!(chats(&since(&mut server, idx, from)).len(), 1);
    // the diamonds go back to the cursor (no quote) and into the slot again (the same quote is news again) within the window
    click(&mut server, idx, 1);
    click(&mut server, idx, 1);
    assert_eq!(chats(&since(&mut server, idx, from)).len(), 1, "inside the window: held back");
    for _ in 0..25 {
        server.tick();
    }
    let lines = chats(&since(&mut server, idx, from));
    assert_eq!(lines.len(), 2, "the held line is sent after the window: {lines:?}");
    assert!(lines[1].contains("7 x Diamond"), "{}", lines[1]);
    // nothing more is sent later
    for _ in 0..30 {
        server.tick();
    }
    assert_eq!(chats(&since(&mut server, idx, from)).len(), 2);
}
