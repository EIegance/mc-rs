//! ENCH-4 through the real packet path (queued packets 102 / 108 / 250 -> `handle_incoming` -> the logs of what the server sent): the
//! `MCRS|Ench` handshake (REGISTER -> Config -> Ack), the table window of an ext-capable client (2 slots announced, 38 contents, lapis slot 37,
//! offer levels as properties), of a vanilla client (9, 37, the needed level as property, a chat line, lapis from the inventory), the click
//! outcomes (levels and lapis only on success, a Notice or a chat line on a refusal), the three `table.vanilla-clients` policies, and
//! the switch off (not one extension byte, the vanilla window for everybody).

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::ench_ext::table::{table_cost, table_required};
use mc_core::ench_ext::{EnchConfig, VanillaClients};
use mc_core::entity::{Entity, PlayerEntity};
use mc_core::item::ItemStack;
use mc_net::ench_channel as ch;
use mc_net::packets::{CustomPayload, InventoryMenuContent, OpenInventoryMenu};
use mc_net::packets_gen::{ChatMessage, InventoryMenuClickSlot, InventoryMenuConfirm, InventoryMenuData, InventoryMenuSlotContent, MenuClickButton};
use mc_net::{In, JString, Out, Packet};
use mc_server::Server;
use std::sync::Arc;

thread_local! {
    static SITE: std::cell::Cell<Option<(i32, i32, i32)>> = const { std::cell::Cell::new(None) };
}

/// The config of a server that talks (`messages.hints=true`): chat lines and Notice packets are sent only then.
fn hinted() -> EnchConfig {
    EnchConfig { messages_hints: true, ..EnchConfig::default() }
}

fn server(cfg: Option<EnchConfig>) -> Server {
    SITE.with(|c| c.set(None));
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    // (live play: the table menu's own Random is made from the world, as the oracle's pinned one is not available here)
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

/// The client's REGISTER listing both Rust channels (what `net_client` sends).
fn register(server: &mut Server, idx: usize) {
    send_channel(server, idx, ch::REGISTER, ch::register_list(&["MCRS|Skin", ch::CHANNEL]));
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

/// A table with 15 bookshelves around it (a ring of radius 2, two high, air between) a few blocks from the player.
fn build_table(server: &mut Server, idx: usize) -> (i32, i32, i32) {
    let (px, py, pz) = with_player(server, idx, |p| (p.base.x.floor() as i32, p.base.y.floor() as i32, p.base.z.floor() as i32));
    let (tx, ty, tz) = (px + 4, py, pz);
    let t = server.net().ticks + 1;
    server.world_edit_at(t, |w| {
        for dx in -2i32..=2 {
            for dz in -2i32..=2 {
                for dy in 0..=2 {
                    let ring = dx.abs() == 2 || dz.abs() == 2;
                    let id = if dy == 2 {
                        0
                    } else if ring {
                        47
                    } else if dx == 0 && dz == 0 && dy == 0 {
                        116
                    } else {
                        0
                    };
                    w.set_block_with_metadata(tx + dx, ty + dy, tz + dz, id, 0, 3);
                }
            }
        }
    });
    server.tick();
    (tx, ty, tz)
}

fn open_table(server: &mut Server, idx: usize, pos: (i32, i32, i32)) {
    server.with_net(|net, w| net.open_enchant_table(w, idx, pos, None));
    server.tick();
}

fn sent(server: &mut Server, idx: usize) -> usize {
    server.net().players[idx].sent.len()
}

/// The packets sent to a player from `from` on: (id, body).
fn since(server: &mut Server, idx: usize, from: usize) -> Vec<(u8, Vec<u8>)> {
    server.net().players[idx].sent[from..].iter().map(|s| (s.id, s.bytes.clone().expect("kept"))).collect()
}

fn parse<P: Packet + Default>(body: &[u8]) -> P {
    let mut p = P::default();
    p.read(&mut In::new(body)).expect("a well-formed packet");
    p
}

/// The `MCRS|Ench` messages among the packets.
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
    packets.iter().filter(|(id, _)| *id == 3).map(|(_, b)| parse::<ChatMessage>(b).message.to_string_lossy()).collect()
}

fn opens(packets: &[(u8, Vec<u8>)]) -> Vec<OpenInventoryMenu> {
    packets.iter().filter(|(id, _)| *id == 100).map(|(_, b)| parse::<OpenInventoryMenu>(b)).collect()
}

/// The last value of each of the window properties 0..2.
fn properties(packets: &[(u8, Vec<u8>)]) -> [i32; 3] {
    let mut out = [-1; 3];
    for (_, b) in packets.iter().filter(|(id, _)| *id == 105) {
        let d: InventoryMenuData = parse(b);
        out[d.dataId as usize] = d.value;
    }
    out
}

fn contents(packets: &[(u8, Vec<u8>)]) -> Vec<usize> {
    packets.iter().filter(|(id, _)| *id == 104).map(|(_, b)| parse::<InventoryMenuContent>(b).items.map_or(0, |i| i.len())).collect()
}

fn slot_updates(packets: &[(u8, Vec<u8>)]) -> Vec<(i32, Option<(i32, i32)>)> {
    packets
        .iter()
        .filter(|(id, _)| *id == 103)
        .map(|(_, b)| parse::<InventoryMenuSlotContent>(b))
        .filter(|p| p.menuId > 0)
        .map(|p| (p.slot, p.item.map(|i| (i.id, i.size))))
        .collect()
}

/// A window click. The real client predicts the outcome and sends it with the click; this helper cannot, so the server rejects the click
/// (Packet106 not accepted), re-sends the window and ignores clicks until the client confirms: answer that like a client does.
fn click(server: &mut Server, idx: usize, slot: i32, data: i32, action: i32) {
    let menu_id = server.net().players[idx].open_id;
    let from = sent(server, idx);
    send_raw(server, idx, raw(&InventoryMenuClickSlot { menuId: menu_id, slot, clickData: data, interactionId: 1, item: None, action }));
    let rejected = since(server, idx, from).iter().any(|(id, b)| *id == 106 && !parse::<InventoryMenuConfirm>(b).accepted);
    if rejected {
        send_raw(server, idx, raw(&InventoryMenuConfirm { menuId: menu_id, interactionId: 1, accepted: true }));
    }
}

fn button(server: &mut Server, idx: usize, id: i32) {
    let menu_id = server.net().players[idx].open_id;
    send_raw(server, idx, raw(&MenuClickButton { menuId: menu_id, buttonId: id }));
}

/// Joins a player, builds the site and (rust: true) completes the handshake. Returns the index and the table.
fn join(server: &mut Server, name: &str, rust: bool) -> (usize, (i32, i32, i32)) {
    let idx = server.login(name);
    for _ in 0..3 {
        server.tick();
    }
    if rust {
        register(server, idx);
        send_channel(server, idx, ch::CHANNEL, ch::encode_ack());
    }
    // (one table for all the players of a test: a second site next to the first would overwrite its bookshelves; the others stand
    // by the first table, within the 8 blocks `EnchantingTableMenu.isValid` allows)
    let table = match SITE.with(|c| c.get()) {
        Some(t) => {
            let tick = server.net().ticks + 1;
            server.teleport_player_at(idx, tick, f64::from(t.0) - 1.5, f64::from(t.1), f64::from(t.2) + 0.5, 0.0, 0.0);
            server.tick();
            t
        }
        None => {
            let t = build_table(server, idx);
            SITE.with(|c| c.set(Some(t)));
            t
        }
    };
    (idx, table)
}

fn give(server: &mut Server, idx: usize, slot: usize, stack: ItemStack, xp: i32) {
    with_player(server, idx, |p| {
        p.inventory.items[slot] = Some(stack);
        p.xp_level = xp;
    });
}

fn lapis(n: i32) -> ItemStack {
    ItemStack::new(351, n, 4)
}

fn inv_lapis(server: &mut Server, idx: usize) -> i32 {
    with_player(server, idx, |p| p.inventory.items.iter().flatten().filter(|s| s.id == 351 && s.metadata == 4).map(|s| s.size).sum())
}

fn level(server: &mut Server, idx: usize) -> i32 {
    with_player(server, idx, |p| p.xp_level)
}

/// Pickaxe from hotbar slot 0 (menu slot 28) into the table's item slot.
fn place_pickaxe(server: &mut Server, idx: usize) {
    click(server, idx, 28, 0, 0);
    click(server, idx, 0, 0, 0);
}

fn table_item_enchanted(server: &mut Server, idx: usize) -> bool {
    with_player(server, idx, |p| p.open_menu.as_ref().and_then(|m| m.grid[0].as_ref()).is_some_and(|s| s.nbt.as_ref().is_some_and(|t| t.contains("ench"))))
}

#[test]
fn the_handshake_sends_the_config_once_and_only_an_ack_makes_a_client_capable() {
    let mut server = server(Some(EnchConfig::default()));
    let (rust, _) = join(&mut server, "rust", false);
    let from = sent(&mut server, rust);
    register(&mut server, rust);
    let msgs = ench_messages(&since(&mut server, rust, from));
    assert_eq!(msgs, vec![ch::Message::Config { text: EnchConfig::default().to_text() }]);
    assert!(EnchConfig::parse(&EnchConfig::default().to_text()).is_ok());
    // a second REGISTER is not answered again
    let from = sent(&mut server, rust);
    register(&mut server, rust);
    assert!(ench_messages(&since(&mut server, rust, from)).is_empty());
    assert!(!server.net().players[rust].ench_capable, "registered is not capable");
    // an Ack of a version the server does not know, junk, and a Notice sent to the server change nothing
    send_channel(&mut server, rust, ch::CHANNEL, vec![9, ch::KIND_ACK]);
    send_channel(&mut server, rust, ch::CHANNEL, vec![1, 2, 3, 4, 5, 6]);
    send_channel(&mut server, rust, ch::CHANNEL, ch::encode_notice(1, "hello").unwrap());
    send_channel(&mut server, rust, ch::CHANNEL, vec![ch::VERSION; ch::MAX_PAYLOAD + 1]);
    assert!(!server.net().players[rust].ench_capable);
    send_channel(&mut server, rust, ch::CHANNEL, ch::encode_ack());
    assert!(server.net().players[rust].ench_capable);
    // a player that never registered cannot become capable with an Ack alone
    let (plain, _) = join(&mut server, "plain", false);
    send_channel(&mut server, plain, ch::CHANNEL, ch::encode_ack());
    assert!(!server.net().players[plain].ench_capable && !server.net().players[plain].ench_registered);
    // one REGISTER listing other channels first
    let (other, _) = join(&mut server, "other", false);
    let from = sent(&mut server, other);
    send_channel(&mut server, other, ch::REGISTER, b"MC|Foo\0MCRS|Ench".to_vec());
    assert_eq!(ench_messages(&since(&mut server, other, from)).len(), 1);
}

#[test]
fn off_sends_no_extension_byte_and_the_table_is_vanilla_for_everybody() {
    let mut server = server(None);
    let (rust, table) = join(&mut server, "rust", true);
    let from = sent(&mut server, rust);
    register(&mut server, rust);
    send_channel(&mut server, rust, ch::CHANNEL, ch::encode_ack());
    assert!(ench_messages(&since(&mut server, rust, from)).is_empty(), "a server with the switch off ignores the REGISTER entry");
    assert!(!server.net().players[rust].ench_registered && !server.net().players[rust].ench_capable);
    give(&mut server, rust, 0, ItemStack::new(278, 1, 0), 30);
    let from = sent(&mut server, rust);
    open_table(&mut server, rust, table);
    let packets = since(&mut server, rust, from);
    assert_eq!(opens(&packets).iter().map(|o| o.size).collect::<Vec<_>>(), vec![9]);
    assert_eq!(contents(&packets), vec![37]);
    assert!(chats(&packets).is_empty());
    place_pickaxe(&mut server, rust);
    let props = properties(&since(&mut server, rust, from));
    assert_eq!(props[2], 30, "the property is the offer level");
    // vanilla rules: level 30 needs 30 levels and takes 30; no lapis anywhere
    let before = level(&mut server, rust);
    assert_eq!(before, 30);
    button(&mut server, rust, 2);
    assert!(table_item_enchanted(&mut server, rust));
    assert_eq!(level(&mut server, rust), 0);
    assert!(server.net().players[rust].sent.iter().all(|s| s.id != 250 || {
        let p: CustomPayload = parse(s.bytes.as_ref().unwrap());
        p.channel.to_string_lossy() != ch::CHANNEL
    }));
}

#[test]
fn a_capable_client_gets_two_slots_the_lapis_slot_and_offer_levels() {
    let mut server = server(Some(EnchConfig::default()));
    let (rust, table) = join(&mut server, "rust", true);
    assert!(server.net().players[rust].ench_capable);
    give(&mut server, rust, 0, ItemStack::new(278, 1, 0), 30);
    give(&mut server, rust, 1, lapis(5), 30);
    let from = sent(&mut server, rust);
    open_table(&mut server, rust, table);
    let packets = since(&mut server, rust, from);
    assert_eq!(opens(&packets).iter().map(|o| o.size).collect::<Vec<_>>(), vec![2], "Packet100 announces the 2 container slots");
    assert_eq!(contents(&packets), vec![38], "[0] item, [1..=36] inventory, [37] lapis");
    assert!(chats(&packets).is_empty(), "no chat line for a capable client");
    // shift-click the lapis (menu slot 29 = hotbar... inventory item 1 is menu slot 29): it goes to slot 37
    click(&mut server, rust, 29, 0, 1);
    assert!(with_player(&mut server, rust, |p| p.inventory.items[1].is_none()), "the inventory slot is emptied");
    assert_eq!(with_player(&mut server, rust, |p| p.open_menu.as_ref().unwrap().lapis.as_ref().map(|s| s.size)), Some(5));
    place_pickaxe(&mut server, rust);
    let props = properties(&since(&mut server, rust, from));
    assert!(props.iter().all(|&p| p > 0), "{props:?}");
    assert_eq!(props[2], 30, "a capable client is told the offer level (it derives the cost from the Config)");
    // the click: 10 levels and 3 lapis
    let from = sent(&mut server, rust);
    button(&mut server, rust, 2);
    assert!(table_item_enchanted(&mut server, rust));
    assert_eq!(level(&mut server, rust), 20, "level 30 needs level 30 held and takes 10");
    let packets = since(&mut server, rust, from);
    assert!(slot_updates(&packets).contains(&(37, Some((351, 2)))), "{:?}", slot_updates(&packets));
    assert!(ench_messages(&packets).is_empty() && chats(&packets).is_empty());
}

#[test]
fn a_refusal_is_a_notice_for_a_capable_client_and_a_chat_line_for_a_vanilla_one() {
    let mut server = server(Some(hinted()));
    let (rust, table) = join(&mut server, "rust", true);
    let (van, _) = join(&mut server, "van", false);
    for idx in [rust, van] {
        give(&mut server, idx, 0, ItemStack::new(278, 1, 0), 30);
        give(&mut server, idx, 1, lapis(2), 30);
        open_table(&mut server, idx, table);
    }
    click(&mut server, rust, 29, 0, 1); // 2 lapis into slot 37
    place_pickaxe(&mut server, rust);
    place_pickaxe(&mut server, van);
    for idx in [rust, van] {
        let from = sent(&mut server, idx);
        button(&mut server, idx, 2);
        let packets = since(&mut server, idx, from);
        assert!(!table_item_enchanted(&mut server, idx), "player {idx}: refused");
        assert_eq!(level(&mut server, idx), 30, "player {idx}: nothing taken");
        assert_eq!(with_player(&mut server, idx, |p| {
            let lapis_slot = p.open_menu.as_ref().unwrap().lapis.as_ref().map_or(0, |s| s.size);
            lapis_slot + p.inventory.items.iter().flatten().filter(|s| s.id == 351).map(|s| s.size).sum::<i32>()
        }), 2, "player {idx}: both lapis are still there");
        let text = "Not enough lapis lazuli: this option needs 3.";
        if idx == rust {
            assert_eq!(ench_messages(&packets), vec![ch::Message::Notice { code: ch::NOTICE_LAPIS, text: text.into() }]);
            assert!(chats(&packets).is_empty());
        } else {
            assert!(ench_messages(&packets).is_empty());
            let lines = chats(&packets);
            assert_eq!(lines.len(), 1, "{lines:?}");
            assert!(lines[0].contains(text), "{lines:?}");
        }
    }
}

#[test]
fn a_vanilla_client_gets_the_level_cost_a_chat_line_and_pays_lapis_from_its_inventory() {
    let mut server = server(Some(hinted()));
    let (van, table) = join(&mut server, "van", false);
    give(&mut server, van, 0, ItemStack::new(278, 1, 0), 30);
    give(&mut server, van, 1, lapis(1), 30);
    give(&mut server, van, 20, lapis(4), 30);
    let from = sent(&mut server, van);
    open_table(&mut server, van, table);
    let packets = since(&mut server, van, from);
    assert_eq!(opens(&packets).iter().map(|o| o.size).collect::<Vec<_>>(), vec![9]);
    assert_eq!(contents(&packets), vec![37], "the vanilla layout");
    let lines = chats(&packets);
    assert_eq!(lines.len(), 1);
    assert!(lines[0].contains("Enchanting: options cost 1 / 2 / 3 lapis lazuli from your inventory; the green number is the level you need; fewer levels are taken."), "{lines:?}");
    place_pickaxe(&mut server, van);
    let props = properties(&since(&mut server, van, from));
    let offers = with_player(&mut server, van, |p| p.open_menu.as_ref().unwrap().enchant.costs);
    let cfg = EnchConfig::default();
    assert_eq!(props, offers.map(|o| table_required(&cfg, o)), "the property is the level the offer needs (its own level)");
    assert_eq!(props[2], 30);
    assert_eq!(table_cost(&cfg, 30), 10);
    let from = sent(&mut server, van);
    button(&mut server, van, 2);
    assert!(table_item_enchanted(&mut server, van));
    assert_eq!(level(&mut server, van), 20, "needs 30, takes 10 levels");
    assert_eq!(inv_lapis(&mut server, van), 2, "3 of 5 lapis, the first slot first");
    let updates = slot_updates(&since(&mut server, van, from));
    assert!(updates.contains(&(29, None)), "the inventory slot that held 1 lapis is emptied on the client: {updates:?}");
    assert!(updates.contains(&(12, Some((351, 2)))), "inventory slot 20 (menu slot 12) keeps 2: {updates:?}");
}

#[test]
fn the_vanilla_client_policies_refuse_and_vanilla() {
    // refuse: no window for a vanilla client, one chat line; a capable client still gets it
    let cfg = EnchConfig { table_vanilla_clients: VanillaClients::Refuse, ..hinted() };
    let mut server = server(Some(cfg));
    let (van, table) = join(&mut server, "van", false);
    let (rust, _) = join(&mut server, "rust", true);
    let from = sent(&mut server, van);
    open_table(&mut server, van, table);
    let packets = since(&mut server, van, from);
    assert!(opens(&packets).is_empty());
    assert_eq!(chats(&packets).len(), 1);
    assert!(with_player(&mut server, van, |p| p.open_menu.is_none()));
    let from = sent(&mut server, rust);
    open_table(&mut server, rust, table);
    assert_eq!(opens(&since(&mut server, rust, from)).len(), 1);

    // vanilla: the vanilla table for a vanilla client (1 slot, the offer level, 30 levels), the lapis slot for a capable one
    let cfg = EnchConfig { table_vanilla_clients: VanillaClients::Vanilla, ..Default::default() };
    let mut server = server_with(cfg);
    let (van, table) = join(&mut server, "van", false);
    let (rust, _) = join(&mut server, "rust", true);
    give(&mut server, van, 0, ItemStack::new(278, 1, 0), 30);
    let from = sent(&mut server, van);
    open_table(&mut server, van, table);
    let packets = since(&mut server, van, from);
    assert_eq!((opens(&packets)[0].size, contents(&packets)[0]), (9, 37));
    assert!(chats(&packets).is_empty());
    place_pickaxe(&mut server, van);
    assert_eq!(properties(&since(&mut server, van, from))[2], 30);
    button(&mut server, van, 2);
    assert!(table_item_enchanted(&mut server, van));
    assert_eq!(level(&mut server, van), 0, "the vanilla rule: 30 levels");
    let from = sent(&mut server, rust);
    open_table(&mut server, rust, table);
    assert_eq!(opens(&since(&mut server, rust, from))[0].size, 2);
}

fn server_with(cfg: EnchConfig) -> Server {
    server(Some(cfg))
}

#[test]
fn a_book_gets_no_offers_at_the_extended_table() {
    let mut server = server(Some(EnchConfig::default()));
    let (van, table) = join(&mut server, "van", false);
    give(&mut server, van, 0, ItemStack::new(340, 1, 0), 30);
    give(&mut server, van, 1, lapis(9), 30);
    open_table(&mut server, van, table);
    let from = sent(&mut server, van);
    place_pickaxe(&mut server, van); // (the "pickaxe" slot holds the book)
    let props = properties(&since(&mut server, van, from));
    assert!(props == [0, 0, 0] || props == [-1, -1, -1], "{props:?}");
    button(&mut server, van, 2);
    assert_eq!(level(&mut server, van), 30);
    assert_eq!(inv_lapis(&mut server, van), 9);
    assert!(with_player(&mut server, van, |p| p.open_menu.as_ref().unwrap().grid[0].as_ref().is_some_and(|s| s.id == 340 && s.nbt.is_none())));
}

/// `messages.hints=false` (the default): no chat line and no Notice at the table, whatever the client (the vanilla client's lapis hint, the
/// refusal of a short option, the `refuse` policy's line). The refusal itself still happens.
#[test]
fn with_messages_off_the_table_says_nothing() {
    let cfg = EnchConfig { table_vanilla_clients: VanillaClients::Refuse, ..Default::default() };
    let mut server = server_with(cfg);
    let (van, table) = join(&mut server, "van", false);
    let from = sent(&mut server, van);
    open_table(&mut server, van, table);
    let packets = since(&mut server, van, from);
    // (ENCH-FIX-1122 E3: the refusal is an error, said even with the hints off)
    assert!(opens(&packets).is_empty() && chats(&packets).len() == 1, "refused, with the one line saying why");

    let mut server = server_with(EnchConfig::default());
    let (rust, table) = join(&mut server, "rust", true);
    let (van, _) = join(&mut server, "van", false);
    for idx in [rust, van] {
        give(&mut server, idx, 0, ItemStack::new(278, 1, 0), 30);
        give(&mut server, idx, 1, lapis(2), 30);
        let from = sent(&mut server, idx);
        open_table(&mut server, idx, table);
        assert!(chats(&since(&mut server, idx, from)).is_empty(), "player {idx}: no lapis hint");
    }
    click(&mut server, rust, 29, 0, 1);
    place_pickaxe(&mut server, rust);
    place_pickaxe(&mut server, van);
    for idx in [rust, van] {
        let from = sent(&mut server, idx);
        button(&mut server, idx, 2);
        let packets = since(&mut server, idx, from);
        assert!(!table_item_enchanted(&mut server, idx), "player {idx}: refused");
        assert!(chats(&packets).is_empty() && ench_messages(&packets).is_empty(), "player {idx}: silently");
    }
}

#[test]
fn refuse_tells_a_vanilla_client_why_even_with_hints_off() {
    // E3 (ENCH-FIX-1122)
    let cfg = EnchConfig { table_vanilla_clients: VanillaClients::Refuse, ..EnchConfig::default() };
    assert!(!cfg.messages_hints);
    let mut server = server(Some(cfg));
    let (van, table) = join(&mut server, "van", false);
    let from = sent(&mut server, van);
    open_table(&mut server, van, table);
    let packets = since(&mut server, van, from);
    assert!(opens(&packets).is_empty());
    assert_eq!(chats(&packets).len(), 1, "the refusal is said");
}

#[test]
fn replacing_the_table_window_returns_the_lapis_of_the_extra_slot() {
    // E5 (ENCH-FIX-1122)
    let mut server = server(Some(EnchConfig::default()));
    let (rust, table) = join(&mut server, "rust", true);
    open_table(&mut server, rust, table);
    with_player(&mut server, rust, |p| p.open_menu.as_mut().unwrap().lapis = Some(lapis(5)));
    assert_eq!(inv_lapis(&mut server, rust), 0);
    // a second window replaces the first one without closing it
    open_table(&mut server, rust, table);
    assert_eq!(inv_lapis(&mut server, rust), 5, "the lapis is back in the inventory");
    assert!(with_player(&mut server, rust, |p| p.open_menu.as_ref().unwrap().lapis.is_none()));
}
