//! Item duplication / loss guards of the container click path (docs/decisions/pending/dupe-audit.md): a container that is gone
//! under an open menu leaves the viewer nothing to take, as in vanilla where `breakBlock` drains the shared stacks.

use crate::Server;
use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::{Entity, PlayerEntity};
use mc_core::item::ItemStack;
use mc_net::packets_gen::InventoryMenuClickSlot;
use mc_net::{Out, Packet};

const COAL: i32 = 263;

fn server() -> Server {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.spawn_monsters = false;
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

fn with_player<R>(server: &mut Server, idx: usize, f: impl FnOnce(&mut PlayerEntity) -> R) -> R {
    server.with_net(|net, world| {
        let eid = net.players[idx].eid;
        match world.entity_map.get_mut(&eid) {
            Some(Entity::Player(p)) => f(p),
            _ => panic!("the player is in the world"),
        }
    })
}

/// How many of item `id` the player carries (inventory and cursor).
fn carried(server: &mut Server, idx: usize, id: i32) -> i32 {
    with_player(server, idx, |p| {
        let inv: i32 = p.inventory.items.iter().flatten().chain(p.inventory.armor.iter().flatten()).filter(|s| s.id == id).map(|s| s.size).sum();
        inv + p.inventory.cursor.iter().filter(|s| s.id == id).map(|s| s.size).sum::<i32>()
    })
}

/// A server with one logged-in player and the block `block` (meta `meta`) three blocks east of them.
fn site(block: i32, meta: i32) -> (Server, usize, (i32, i32, i32)) {
    let mut server = server();
    let idx = server.login("dupe");
    for _ in 0..3 {
        server.tick();
    }
    let (px, py, pz) = with_player(&mut server, idx, |p| (p.base.x.floor() as i32, p.base.y.floor() as i32, p.base.z.floor() as i32));
    let at = (px + 3, py, pz);
    let tick = server.net().ticks + 1;
    server.world_edit_at(tick, |w| {
        w.set_block_with_metadata(at.0, at.1, at.2, block, meta, 3);
    });
    server.tick();
    (server, idx, at)
}

/// Opens the menu with `open`, breaks the block, and clicks slot 0 (pick the stack up) in the same tick, before the viewer's own
/// tick closes the window. Returns the coal the player carries afterwards.
fn break_then_click(server: &mut Server, idx: usize, at: (i32, i32, i32), open: impl FnOnce(&mut crate::Net, &mut mc_core::world::World)) -> i32 {
    server.with_net(|net, w| open(net, w));
    server.tick();
    let menu_id = server.net().players[idx].open_id;
    assert!(menu_id > 0, "the menu is open");
    // (the viewer's validity check runs in the entity phase of a tick, the packets of the connections after it: a break in the connection phase,
    // here the closure of `tick_with` that runs before the packets, and the viewer's click in the same phase come before the next check)
    let tick = server.net().ticks + 1;
    server.queue_incoming(idx, tick, raw(&InventoryMenuClickSlot { menuId: menu_id, slot: 0, clickData: 0, interactionId: 1, item: None, action: 0 }));
    server.tick_with(|s| {
        s.world_edit_at(tick, |w| {
            w.set_block_with_metadata(at.0, at.1, at.2, 0, 0, 3);
        });
    });
    carried(server, idx, COAL)
}

#[test]
fn a_furnace_broken_under_an_open_menu_cannot_be_emptied() {
    let (mut server, idx, at) = site(61, 2);
    server.with_net(|_n, w| w.furnace_store(at.0, at.1, at.2, &[Some(ItemStack::new(COAL, 64, 0)), None, None]));
    let got = break_then_click(&mut server, idx, at, |n, w| n.open_furnace(w, idx, at));
    assert_eq!(got, 0, "the scattered coal is not also in the clicker's hands");
}

#[test]
fn a_brewing_stand_broken_under_an_open_menu_cannot_be_emptied() {
    let (mut server, idx, at) = site(117, 0);
    server.with_net(|_n, w| w.brewing_store(at.0, at.1, at.2, &[Some(ItemStack::new(COAL, 20, 0)), None, None, None]));
    let got = break_then_click(&mut server, idx, at, |n, w| n.open_brewing_stand(w, idx, at));
    assert_eq!(got, 0);
}

#[test]
fn a_dispenser_broken_under_an_open_menu_cannot_be_emptied() {
    let (mut server, idx, at) = site(23, 2);
    let mut items = vec![None; 9];
    items[0] = Some(ItemStack::new(COAL, 30, 0));
    server.with_net(|_n, w| w.simple_container_store(at.0, at.1, at.2, &items));
    let got = break_then_click(&mut server, idx, at, |n, w| n.open_dispenser(w, idx, at, false));
    assert_eq!(got, 0);
}

#[test]
fn a_hopper_broken_under_an_open_menu_cannot_be_emptied() {
    let (mut server, idx, at) = site(154, 0);
    let mut items = vec![None; 5];
    items[0] = Some(ItemStack::new(COAL, 30, 0));
    server.with_net(|_n, w| w.simple_container_store(at.0, at.1, at.2, &items));
    let got = break_then_click(&mut server, idx, at, |n, w| n.open_hopper(w, idx, at));
    assert_eq!(got, 0);
}

/// The same click on a container that is still there takes the stack (the guard only empties the menu of a gone container).
#[test]
fn an_intact_furnace_still_gives_its_stack() {
    let (mut server, idx, at) = site(61, 2);
    server.with_net(|_n, w| w.furnace_store(at.0, at.1, at.2, &[Some(ItemStack::new(COAL, 64, 0)), None, None]));
    server.with_net(|n, w| n.open_furnace(w, idx, at));
    server.tick();
    let menu_id = server.net().players[idx].open_id;
    let tick = server.net().ticks + 1;
    server.queue_incoming(idx, tick, raw(&InventoryMenuClickSlot { menuId: menu_id, slot: 0, clickData: 0, interactionId: 1, item: None, action: 0 }));
    server.tick();
    assert_eq!(carried(&mut server, idx, COAL), 64);
}

/// Stone in the world as item entities plus what the player carries.
fn stone_total(server: &mut Server, idx: usize) -> i32 {
    let carried = carried(server, idx, 1);
    let dropped: i32 = server.with_net(|_n, w| w.entity_map.values().filter_map(|e| if let Entity::Item(i) = e { Some(i) } else { None }).filter(|i| i.stack.id == 1).map(|i| i.stack.size).sum());
    carried + dropped
}

/// A new menu opened over an open stonecutter (a modified client sends a block use with a screen open) gives the input back; the cursor stays.
#[test]
fn a_menu_opened_over_a_stonecutter_gives_its_input_back() {
    let mut server = server();
    let idx = server.login("dupe");
    for _ in 0..3 {
        server.tick();
    }
    let (px, py, pz) = with_player(&mut server, idx, |p| (p.base.x.floor() as i32, p.base.y.floor() as i32, p.base.z.floor() as i32));
    let at = (px + 3, py, pz);
    server.with_net(|n, w| n.open_stonecutter(w, idx, at));
    with_player(&mut server, idx, |p| {
        p.open_menu.as_mut().expect("the stonecutter menu").grid[0] = Some(ItemStack::new(1, 5, 0));
        p.inventory.cursor = Some(ItemStack::new(COAL, 3, 0));
    });
    // (no tick after: the furnace menu over a bare spot would be closed by the viewer's check, dropping the cursor)
    server.with_net(|n, w| n.open_furnace(w, idx, at));
    assert_eq!(stone_total(&mut server, idx), 5, "the stonecutter's input did not vanish");
    assert_eq!(with_player(&mut server, idx, |p| p.inventory.cursor.as_ref().map(|s| s.size)), Some(3), "the cursor stays, as in vanilla");
}

/// An anvil menu holding a ready result of 5 sticks (cost 1 level, the player has 5), the cursor 62 sticks; a double-click collect (mode 6) on an
/// empty inventory slot. Returns the cursor size and the result slot size afterwards.
fn collect_over_anvil_result(guards: bool) -> (i32, Option<i32>) {
    const STICK: i32 = 280;
    let mut server = server();
    server.with_net(|_n, w| {
        if guards {
            w.backports = mc_backports::Backports::none().with(mc_backports::Feature::DupeGuards, true);
        }
    });
    let idx = server.login("dupe");
    for _ in 0..3 {
        server.tick();
    }
    let (px, py, pz) = with_player(&mut server, idx, |p| (p.base.x.floor() as i32, p.base.y.floor() as i32, p.base.z.floor() as i32));
    let at = (px + 3, py, pz);
    let tick = server.net().ticks + 1;
    server.world_edit_at(tick, |w| {
        w.set_block_with_metadata(at.0, at.1, at.2, 145, 0, 3);
    });
    server.tick();
    server.with_net(|n, w| n.open_anvil(w, idx, at));
    server.tick();
    with_player(&mut server, idx, |p| {
        p.xp_level = 5;
        p.inventory.cursor = Some(ItemStack::new(STICK, 62, 0));
        let m = p.open_menu.as_mut().expect("the anvil menu");
        m.grid[2] = Some(ItemStack::new(STICK, 5, 0));
        m.anvil.repair_cost = 1;
    });
    let menu_id = server.net().players[idx].open_id;
    let tick = server.net().ticks + 1;
    server.queue_incoming(idx, tick, raw(&InventoryMenuClickSlot { menuId: menu_id, slot: 3, clickData: 0, interactionId: 1, item: None, action: 6 }));
    server.tick();
    with_player(&mut server, idx, |p| (p.inventory.cursor.as_ref().map_or(0, |s| s.size), p.open_menu.as_ref().and_then(|m| m.grid[2].as_ref()).map(|s| s.size)))
}

#[test]
fn a_double_click_collect_leaves_an_anvil_result_alone_with_the_guard() {
    let (cursor, result) = collect_over_anvil_result(true);
    assert_eq!(cursor, 62);
    assert_eq!(result, Some(5));
}

/// Vanilla's loss stays with the guard off: the cursor is topped up by 2 and the other 3 sticks of the result vanish.
#[test]
fn a_double_click_collect_over_an_anvil_result_is_vanilla_with_the_guard_off() {
    let (cursor, result) = collect_over_anvil_result(false);
    assert_eq!(cursor, 64);
    assert_eq!(result, None);
}

/// A panic inside a container click (after the stack went from the furnace to the cursor) still writes the container back: the 64 coal
/// are in the cursor only, not also in the furnace.
#[test]
fn a_panic_in_a_container_click_still_writes_the_container_back() {
    let (mut server, idx, at) = site(61, 2);
    server.with_net(|_n, w| w.furnace_store(at.0, at.1, at.2, &[Some(ItemStack::new(COAL, 64, 0)), None, None]));
    server.with_net(|n, w| n.open_furnace(w, idx, at));
    server.tick();
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        server.with_net(|n, w| {
            n.with_menu_of(w, idx, false, |m| {
                m.click(0, 0, 0);
                panic!("a panic inside the click");
            })
        })
    }));
    assert!(panicked.is_err());
    assert_eq!(with_player(&mut server, idx, |p| p.inventory.cursor.as_ref().map(|s| s.size)), Some(64));
    let left = server.with_net(|_n, w| w.furnace_state(at.0, at.1, at.2).map(|(items, ..)| items[0].clone()));
    assert!(matches!(left, Some(None)), "the furnace's slot is empty: the coal exists once");
}

const IRON_HORSE_ARMOR: i32 = 417;

/// A chest minecart with 30 coal in slot 0 next to the player, its menu open; `guards`: `bp_dupe_guards`.
fn cart_site(guards: bool) -> (Server, usize, u64) {
    let mut server = server();
    server.with_net(|_n, w| {
        if guards {
            w.backports = mc_backports::Backports::none().with(mc_backports::Feature::DupeGuards, true);
        }
    });
    let idx = server.login("dupe");
    for _ in 0..3 {
        server.tick();
    }
    let (px, py, pz) = with_player(&mut server, idx, |p| (p.base.x, p.base.y, p.base.z));
    let cart = server.with_net(|_n, w| w.summon_entity("MinecartChest", px + 2.0, py, pz, &mc_core::nbt::NbtCompound::new())).expect("the cart is summoned");
    server.with_net(|n, w| {
        if let Some(Entity::Minecart(m)) = w.entity_map.get_mut(&cart) {
            m.items[0] = Some(ItemStack::new(COAL, 30, 0));
        }
        n.open_cart_menu(w, idx, cart, false);
    });
    server.tick();
    assert!(server.net().players[idx].open_id > 0, "the cart menu is open");
    (server, idx, cart)
}

/// What a portal leaves of the old cart: flagged removed, items still in it (its copy lives in the other dimension).
fn portal_the_cart_and_click(server: &mut Server, idx: usize, cart: u64) {
    let menu_id = server.net().players[idx].open_id;
    let tick = server.net().ticks + 1;
    server.queue_incoming(idx, tick, raw(&InventoryMenuClickSlot { menuId: menu_id, slot: 0, clickData: 0, interactionId: 1, item: None, action: 0 }));
    server.tick_with(|s| {
        s.with_net(|_n, w| {
            if let Some(Entity::Minecart(m)) = w.entity_map.get_mut(&cart) {
                m.base.removed = true;
            }
        });
    });
}

#[test]
fn a_cart_sent_through_a_portal_cannot_be_emptied_with_the_guard() {
    let (mut server, idx, cart) = cart_site(true);
    portal_the_cart_and_click(&mut server, idx, cart);
    assert_eq!(carried(&mut server, idx, COAL), 0);
}

/// Vanilla 1.6.4's dupe stays with the guard off.
#[test]
fn a_cart_sent_through_a_portal_is_vanilla_with_the_guard_off() {
    let (mut server, idx, cart) = cart_site(false);
    portal_the_cart_and_click(&mut server, idx, cart);
    assert_eq!(carried(&mut server, idx, COAL), 30);
}

#[test]
fn an_intact_cart_still_gives_its_stack_with_the_guard() {
    let (mut server, idx, _cart) = cart_site(true);
    click_slot(&mut server, idx, 0);
    assert_eq!(carried(&mut server, idx, COAL), 30);
}

/// A horse with iron horse armour in its armour slot, summoned next to the player, with its menu open.
fn horse_site() -> (Server, usize, u64) {
    let mut server = server();
    let idx = server.login("dupe");
    for _ in 0..3 {
        server.tick();
    }
    let (px, py, pz) = with_player(&mut server, idx, |p| (p.base.x, p.base.y, p.base.z));
    let horse = server
        .with_net(|_n, w| w.summon_entity("EntityHorse", px + 2.0, py, pz, &mc_core::nbt::NbtCompound::new()))
        .expect("the horse is summoned");
    server.with_net(|n, w| {
        w.horse_set_slot(horse, 1, Some(ItemStack::new(IRON_HORSE_ARMOR, 1, 0)));
        n.open_horse_menu(w, idx, horse);
    });
    let probe = |server: &mut Server| {
        server.with_net(|_n, w| match w.entity_map.get(&horse) {
            Some(Entity::PathMob(m)) => format!("health {} y {} removed {} persistent {} can_despawn {}", m.living.health, m.base.y, m.base.removed, m.living.persistent, m.living.can_despawn),
            Some(_) => "another entity".to_string(),
            None => "absent".to_string(),
        })
    };
    let before = probe(&mut server);
    server.tick();
    let after = probe(&mut server);
    eprintln!("horse before the tick: {before}; after: {after}");
    assert!(server.net().players[idx].open_id > 0, "the horse menu is open ({before}; {after})");
    let state = server.with_net(|_n, w| match w.entity_map.get(&horse) {
        Some(Entity::PathMob(m)) => Some((m.living.health, m.base.removed, m.living.horse.as_ref().map(|h| h.inventory.len()))),
        _ => None,
    });
    assert!(matches!(state, Some((h, false, Some(_))) if h > 0.0), "the horse lives: {state:?} ({before}; {after})");
    (server, idx, horse)
}

fn click_slot(server: &mut Server, idx: usize, slot: i32) {
    let menu_id = server.net().players[idx].open_id;
    let tick = server.net().ticks + 1;
    server.queue_incoming(idx, tick, raw(&InventoryMenuClickSlot { menuId: menu_id, slot, clickData: 0, interactionId: 1, item: None, action: 0 }));
    server.tick();
}

#[test]
fn a_horse_killed_under_an_open_menu_cannot_be_emptied() {
    let (mut server, idx, horse) = horse_site();
    // (the horse dies in the connection phase, dead but not yet removed, `die` having dropped its stacks; the viewer's click comes before the
    // next validity check)
    let menu_id = server.net().players[idx].open_id;
    let tick = server.net().ticks + 1;
    server.queue_incoming(idx, tick, raw(&InventoryMenuClickSlot { menuId: menu_id, slot: 1, clickData: 0, interactionId: 1, item: None, action: 0 }));
    server.tick_with(|s| {
        s.with_net(|_n, w| {
            if let Some(Entity::PathMob(m)) = w.entity_map.get_mut(&horse) {
                m.living.health = 0.0;
            }
        });
    });
    assert_eq!(carried(&mut server, idx, IRON_HORSE_ARMOR), 0, "the dropped armour is not also in the clicker's hands");
}

#[test]
fn a_living_horse_still_gives_its_armour() {
    let (mut server, idx, _horse) = horse_site();
    click_slot(&mut server, idx, 1);
    assert_eq!(carried(&mut server, idx, IRON_HORSE_ARMOR), 1);
}

/// A horse that is gone from the world (despawned, unloaded) under an open menu: the click must not panic (a panic in the click skips
/// the write-back and kicks the player) and gives nothing.
#[test]
fn a_horse_gone_under_an_open_menu_gives_nothing() {
    let (mut server, idx, horse) = horse_site();
    server.with_net(|_n, w| {
        w.entity_map.remove(&horse);
    });
    click_slot(&mut server, idx, 1);
    assert_eq!(carried(&mut server, idx, IRON_HORSE_ARMOR), 0);
    assert!(server.net().players.len() > idx, "the player is still connected");
}
