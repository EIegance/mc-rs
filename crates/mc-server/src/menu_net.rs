//! The menus' packets: `handleInventoryMenuClickSlot` (the click, the confirmation, the full resend when the client was
//! wrong), `handleInventoryMenuConfirm`, `handleCloseInventoryMenu`, opening a crafting table, `isValid`, and what a menu
//! asked of the player (stats, drops). A player has its own menu (id 0) and at most one other open menu.

use crate::handler::with_player;
use crate::Net;
use mc_core::entity::Entity;
use mc_core::item::ItemStack;
use mc_core::menu::{HorseCtx, Menu, MenuEvent, MenuKind, PlayerMenu, TradeCtx};
use mc_core::world::World;
use mc_net::packets::{InventoryMenuContent, OpenInventoryMenu};
use mc_net::packets_gen::{CloseInventoryMenu, InventoryMenuConfirm, InventoryMenuSlotContent, Stat};
use mc_net::NetItem;

pub use mc_core::stats::crafted_stat;

/// `Achievement.id` of the crafting achievements (5242880 + their index).
fn achievement_id(name: &str) -> i32 {
    5242880
        + match name {
            "buildWorkBench" => 2,
            "buildPickaxe" => 3,
            "buildFurnace" => 4,
            "acquireIron" => 5,
            "cookFish" => 10,
            "buildHoe" => 6,
            "makeBread" => 7,
            "bakeCake" => 8,
            "buildBetterPickaxe" => 9,
            "buildSword" => 12,
            "enchantments" => 24,
            "potion" => 21,
            "bookcase" => 26,
            other => panic!("achievement {other}"),
        }
}

fn same(a: Option<&ItemStack>, b: &Option<NetItem>) -> bool {
    match (a, b) {
        (None, None) => true,
        // ItemStack.matches(packet.item, picked): the client's stack is `this`
        (Some(a), Some(b)) => {
            // (the tag read from the packet carries the name it was written under)
            let theirs = b.nbt.as_ref().map(|n| {
                let mut c = n.compound.clone();
                c.name = n.name.clone();
                c
            });
            a.size == b.size && a.id == b.id && a.metadata == b.metadata && World::item_nbt_matches(theirs.as_ref(), a.nbt.as_ref())
        }
        _ => false,
    }
}

/// The block entity under an open container menu is gone (broken, exploded, replaced). Vanilla's `breakBlock` drains the
/// *shared* stacks to size 0 as it scatters them (`stackSize -= n`), so the viewer's open menu sees empty ghosts. The port
/// scatters a clone and removes the block entity, which would leave the menu its last copy to take from (a dupe until the
/// viewer's next tick closes the window): empty the menu's copy as vanilla's drain does.
fn drain_gone(grid: &mut [Option<mc_core::item::ItemStack>]) {
    for s in grid.iter_mut() {
        *s = None;
    }
}

/// The same for a block container (furnace, brewing stand, dispenser, dropper, hopper): `breakBlock` leaves the drained stacks in the
/// block entity's array with size 0, and the open menu's slots hold those objects: a ghost stack keeps its item and has size 0 (it is
/// not null: the viewer's `WindowItems` after a rejected click carries it, `id damage` with count 0).
fn ghost_gone(grid: &mut [Option<mc_core::item::ItemStack>]) {
    for s in grid.iter_mut().flatten() {
        s.size = 0;
    }
}

impl Net {
    /// The network id of the player's current menu.
    pub(crate) fn menu_id(&self, idx: usize) -> i32 {
        self.players[idx].open_id
    }

    /// Runs `f` on the player's current menu and acts on what it asked for, in order.
    pub(crate) fn with_menu<R>(&mut self, world: &mut World, idx: usize, f: impl FnOnce(&mut Menu) -> R) -> R {
        self.with_menu_of(world, idx, false, f)
    }

    /// [`Net::with_menu`] on the player's own inventory menu (`own`) instead of the open one.
    pub(crate) fn with_menu_of<R>(&mut self, world: &mut World, idx: usize, own: bool, f: impl FnOnce(&mut Menu) -> R) -> R {
        let eid = self.players[idx].eid;
        let mut was_horse = false;
        let (r, events) = with_player(world, eid, |w, p| {
            let creative = p.abilities.creative_mode;
            let menu = match p.open_menu.as_mut() {
                Some(m) if !own => m,
                _ => &mut p.menu,
            };
            // a chest or furnace menu works on the container's slots: read them, put them back after the click
            let chest = if let MenuKind::Chest(inv) = &menu.kind { Some(inv.parts.clone()) } else { None };
            if let Some(parts) = &chest {
                menu.grid = w.chest_contents(parts);
            }
            // a beacon menu works on the beacon's payment slot
            let beacon = if let MenuKind::Beacon(x, y, z) = menu.kind { Some((x, y, z)) } else { None };
            if let Some((x, y, z)) = beacon {
                if let Some((item, ..)) = w.beacon_state(x, y, z) {
                    menu.grid = vec![item];
                }
            }
            // an ender chest menu works on the player's own ender chest inventory
            let ender = matches!(menu.kind, MenuKind::EnderChest(..));
            if ender {
                menu.grid = p.ender_items.clone();
            }
            // a horse menu works on the horse's inventory
            let horse = if let MenuKind::Horse(c) = &menu.kind { Some((c.horse, c.slots())) } else { None };
            let mut horse_live = false;
            if let Some((hid, slots)) = horse {
                match w.horse_inventory(hid) {
                    Some(mut inv) => {
                        inv.truncate(slots);
                        menu.grid = inv;
                        horse_live = true;
                    }
                    // dead or gone: nothing to take (and nothing to write back to)
                    None => drain_gone(&mut menu.grid),
                }
            }
            // a chest or hopper minecart's menu works on the cart's slots
            let cart = if let MenuKind::Cart(id, _) = &menu.kind { Some(*id) } else { None };
            let mut cart_live = false;
            if let Some(cid) = cart {
                match w.cart_inventory(cid) {
                    Some(inv) => {
                        menu.grid = inv;
                        cart_live = true;
                    }
                    None => drain_gone(&mut menu.grid),
                }
            }
            let furnace = if let MenuKind::Furnace(x, y, z) = menu.kind { Some((x, y, z)) } else { None };
            if let Some((x, y, z)) = furnace {
                match w.furnace_state(x, y, z) {
                    Some((items, ..)) => menu.grid = items,
                    None => ghost_gone(&mut menu.grid),
                }
            }
            let brewing = if let MenuKind::Brewing(x, y, z) = menu.kind { Some((x, y, z)) } else { None };
            if let Some((x, y, z)) = brewing {
                match w.brewing_state(x, y, z) {
                    Some((items, _)) => menu.grid = items,
                    None => ghost_gone(&mut menu.grid),
                }
            }
            // a dispenser, dropper or hopper menu likewise
            let simple = match menu.kind {
                MenuKind::Dispenser(x, y, z) | MenuKind::Hopper(x, y, z) => Some((x, y, z)),
                _ => None,
            };
            if let Some((x, y, z)) = simple {
                match w.simple_container_contents(x, y, z) {
                    Some(items) => menu.grid = items,
                    None => ghost_gone(&mut menu.grid),
                }
            }
            w.enchant_prepare(menu);
            // an anvil's result slot asks whether the player has the levels
            menu.anvil.xp_level = p.xp_level;
            let mut m = Menu { inv: &mut p.inventory, menu, creative, events: Vec::new(), world: Some(&mut *w) };
            // (a panic inside the click has moved items between the player's inventory, changed in place, and the menu's copy of the
            // container: the stores below run before it goes on, or the items moved so far exist twice)
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&mut m)));
            let events = m.events;
            if let Some((x, y, z)) = simple {
                let items = menu.grid.clone();
                w.simple_container_store(x, y, z, &items);
            }
            if let Some(parts) = &chest {
                let items = menu.grid.clone();
                w.chest_store(parts, &items);
            }
            if ender {
                p.ender_items = menu.grid.clone();
            }
            if let Some((x, y, z)) = beacon {
                let item = menu.grid[0].clone();
                w.beacon_store(x, y, z, item);
            }
            if let Some(cid) = cart.filter(|_| cart_live) {
                let items = menu.grid.clone();
                w.cart_store_inventory(cid, &items);
            }
            if let Some((x, y, z)) = furnace {
                let items = menu.grid.clone();
                w.furnace_store(x, y, z, &items);
            }
            if let Some((x, y, z)) = brewing {
                let items = menu.grid.clone();
                w.brewing_store(x, y, z, &items);
            }
            if let Some(hid) = horse.filter(|_| horse_live) {
                was_horse = true;
                // (the horse's listener: the leather and armour sounds)
                let items = menu.grid.clone();
                w.horse_store_inventory(hid.0, &items);
            }
            match r {
                Ok(r) => (r, events),
                Err(payload) => std::panic::resume_unwind(payload),
            }
        });
        if was_horse {
            self.drain_entity_events(world);
        }
        let tick = self.ticks;
        for e in events {
            match e {
                MenuEvent::Crafted { item, amount } => {
                    if let Some(s) = crafted_stat(item) {
                        self.send(idx, tick, &Stat { statId: s, value: amount });
                    }
                }
                MenuEvent::Achievement(a) => {
                    let stat = achievement_id(a);
                    self.send(idx, tick, &Stat { statId: stat, value: 1 });
                    self.announce_achievement(world, idx, stat);
                }
                MenuEvent::Drop(stack) => {
                    with_player(world, eid, |w, p| w.player_drop_item(p, stack));
                    self.drain_entity_events(world);
                }
                MenuEvent::UpdateListeners => self.menu_update_listeners(world, idx),
                MenuEvent::TradeUpdate { villager, has_result } => {
                    world.villager_update_offer(villager, has_result);
                    self.drain_entity_events(world);
                }
                MenuEvent::Trade { villager, offer } => {
                    self.bp_stat(world, idx, mc_core::bp_ext::stats::TRADED_WITH_VILLAGER, 1);
                    world.villager_trade(villager, offer);
                    self.drain_entity_events(world);
                    self.vox_trade_refresh(world, idx, villager);
                }
                MenuEvent::TradeClosed { villager } => world.villager_set_customer(villager, None),
                MenuEvent::AnvilUpdate { slots } => {
                    // AnvilMenu.updateListeners() inside onContentsChanged / updateResult: not held back by useItemCooldown
                    let cur: Vec<Option<&ItemStack>> = slots.iter().map(|s| s.as_ref()).collect();
                    self.menu_update_slots(idx, &cur, false, true, true);
                }
                MenuEvent::CutterTake { x, y, z } => {
                    world.cutter_took(x, y, z);
                    self.drain_entity_events(world);
                }
                MenuEvent::AnvilUsed { x, y, z } => {
                    with_player(world, eid, |w, p| w.anvil_used(p, x, y, z));
                    self.drain_entity_events(world);
                }
                MenuEvent::EnchantUpdate { slots, costs } => {
                    // EnchantingTableMenu.updateListeners() inside onContentsChanged: not held back by useItemCooldown
                    let cur: Vec<Option<&ItemStack>> = slots.iter().map(|s| s.as_ref()).collect();
                    self.menu_update_slots(idx, &cur, false, true, true);
                    self.enchant_data(idx, costs);
                }
                MenuEvent::EnchantNotice { code, text } => self.ench_notice(idx, code, &text),
                MenuEvent::AnvilExt { levels, result, quote_line } => self.ench_anvil(idx, levels, result.as_ref(), quote_line),
                MenuEvent::AddLevels(n) => {
                    // `bp_more_stats`: levels paid at the enchanting table are an item enchanted
                    if n < 0 && matches!(&world.entity_map[&eid], Entity::Player(p) if matches!(p.open_menu.as_ref().map(|m| &m.kind), Some(MenuKind::Enchant(..)))) {
                        self.bp_stat(world, idx, mc_core::bp_ext::stats::ENCHANT_ITEM, 1);
                    }
                    with_player(world, eid, |w, p| w.player_add_levels(p, n));
                    // ServerPlayerEntity.addXp: lastSentXp = -1 (the experience packet follows in the player's tick)
                    self.players[idx].last_sent_xp = -1;
                    self.drain_entity_events(world);
                }
                MenuEvent::SmeltXp { item, amount } => {
                    // the experience: whole parts, a fraction by Math.random; orbs at the player
                    let xp = mc_core::world::World::smelting_xp(item);
                    let mut n = amount;
                    if xp == 0.0f32 {
                        n = 0;
                    } else if xp < 1.0f32 {
                        let f = amount as f32 * xp;
                        let mut k = mc_core::math_helper::floor_f(f);
                        if k < mc_core::math_helper::ceil_f(f) && (world.math_random.next_double() as f32) < f - k as f32 {
                            k += 1;
                        }
                        n = k;
                    }
                    // the orbs at the player (y + 0.5, z + 0.5)
                    let (px, py, pz) = match &world.entity_map[&eid] {
                        Entity::Player(p) => (p.base.x, p.base.y, p.base.z),
                        _ => unreachable!(),
                    };
                    while n > 0 {
                        let r = mc_core::entity::XpOrbEntity::round_size(n);
                        n -= r;
                        let o = mc_core::entity::XpOrbEntity::new(px, py + 0.5, pz + 0.5, r, world.entity_randoms);
                        world.add_entity(Entity::XpOrb(o));
                        self.drain_entity_events(world);
                    }
                }
            }
        }
        r
    }

    /// `ServerPlayerEntity.onMenuChanged(menu, items)`: every slot of the current menu, then the cursor.
    pub(crate) fn send_menu_contents(&mut self, world: &World, idx: usize) {
        let tick = self.ticks;
        let id = self.menu_id(idx);
        let (items, cursor) = match &world.entity_map[&self.players[idx].eid] {
            Entity::Player(p) => {
                let m = p.open_menu.as_ref().unwrap_or(&p.menu);
                (
                    (0..m.slots()).map(|s| mc_core::menu::slot_of(&p.inventory, m, s).map(crate::tracker::net_item)).collect::<Vec<_>>(),
                    p.inventory.cursor.as_ref().map(crate::tracker::net_item),
                )
            }
            _ => unreachable!(),
        };
        self.send(idx, tick, &InventoryMenuContent { menuId: id, items: Some(items) });
        self.send(idx, tick, &InventoryMenuSlotContent { menuId: -1, slot: -1, item: cursor });
    }

    /// `PlayerManager.sendPlayerInfo`: `setMenu(player.playerMenu)` - the contents of the inventory menu (window 0) and the cursor stack,
    /// whichever window the player has open.
    pub(crate) fn send_player_menu_contents(&mut self, world: &World, idx: usize) {
        let tick = self.ticks;
        let (items, cursor) = match &world.entity_map[&self.players[idx].eid] {
            Entity::Player(p) => (
                (0..p.menu.slots()).map(|s| mc_core::menu::slot_of(&p.inventory, &p.menu, s).map(crate::tracker::net_item)).collect::<Vec<_>>(),
                p.inventory.cursor.as_ref().map(crate::tracker::net_item),
            ),
            _ => unreachable!(),
        };
        self.send(idx, tick, &InventoryMenuContent { menuId: 0, items: Some(items) });
        self.send(idx, tick, &InventoryMenuSlotContent { menuId: -1, slot: -1, item: cursor });
    }

    /// `handleCreativeMenuSlot(packet)`: a creative player sets a slot of its own menu (1 to 44), or throws a stack (slot < 0, at most
    /// one every 20 ticks within a budget of 200: the dropped item lives 1200 ticks, `resetAge`).
    pub(crate) fn handle_creative_slot(&mut self, world: &mut World, idx: usize, pk: &mc_net::packets_gen::CreativeMenuSlot) {
        let eid = self.players[idx].eid;
        if !matches!(&world.entity_map[&eid], Entity::Player(p) if p.game_mode == 1) {
            return;
        }
        let throw = pk.slot < 0;
        let item = pk.item.as_ref();
        let in_menu = pk.slot >= 1 && pk.slot < 36 + 9;
        // (an item of a newer build, a placeholder, is accepted for a slot move from a Rust client at or above the floor, which sends the raw id of what it holds: a rolled-back
        // server keeps what a creative player moves around; audit 1115 #5. A vanilla client never sends one.)
        let raw_ids = self.players[idx].fb_level >= mc_core::fallback::FLOOR_LEVEL;
        let known = item.is_none_or(|i| {
            i.id >= 0 && i.id < 32000 && (mc_core::item::registered(i.id).is_some() || (in_menu && raw_ids && mc_core::fallback::is_placeholder_item(i.id)))
        });
        let sane = item.is_none_or(|i| i.metadata >= 0 && i.size <= 64 && i.size > 0);
        let mut stack = item.map(|i| {
            let mut s = ItemStack::new(i.id, i.size, i.metadata);
            s.metadata = i.metadata;
            s.nbt = i.nbt.as_ref().map(|n| {
                let mut c = n.compound.clone();
                c.name = n.name.clone();
                c
            });
            s
        });
        // (a stack whose enchantment or attribute tags would throw in the tick that reads them is dropped like one of an unknown id: see `tag_is_safe`)
        let sane = sane && stack.as_ref().is_none_or(mc_core::item_attrs::tag_is_safe);
        // audit 1115 #4: a client that was sent stand-ins moves them in its creative inventory and sends them back: the real stack that slot held (cleared a packet ago) is put
        // back instead of the stand-in (the tag and the damage the stand-in lost come back too)
        let level = self.players[idx].fb_level;
        let subbed = self.fallback_sub_for(idx);
        let back = if subbed { stack.as_ref().and_then(|s| self.players[idx].fb_creative_cleared.iter().position(|o| stands_in(o, s, level))) } else { None };
        if let Some(k) = back {
            stack = Some(self.players[idx].fb_creative_cleared.remove(k));
        }
        if in_menu && known && sane {
            let slot = pk.slot as usize;
            let cleared = subbed && stack.is_none();
            let mut was = None;
            with_player(world, eid, |w, p| {
                if cleared {
                    was = mc_core::menu::slot_of(&p.inventory, &p.menu, slot).cloned();
                }
                let mut m = Menu { inv: &mut p.inventory, menu: &mut p.menu, creative: true, events: Vec::new(), world: Some(&mut *w) };
                m.set_item(slot, stack);
            });
            // (the real stack of a slot a stand-in-holding client cleared, if it has a stand-in: the next packet may set it somewhere else)
            if let Some(o) = was.filter(|o| !matches!(mc_core::fallback::item_for(o.id, o.metadata, level), mc_core::fallback::ItemFor::Same)) {
                let kept = &mut self.players[idx].fb_creative_cleared;
                kept.push(o);
                if kept.len() > 8 {
                    kept.remove(0);
                }
            }
            // playerMenu.setSynced(player, true): window 0's flag (the current menu's when no container is open)
            let sp = &mut self.players[idx];
            if sp.open_id == 0 {
                sp.menu_synced = true;
            } else {
                sp.own_synced = true;
            }
        } else if throw && known && sane && self.players[idx].drop_item_cooldown < 200 {
            self.players[idx].drop_item_cooldown += 20;
            if let Some(s) = stack {
                if let Some(id) = with_player(world, eid, |w, p| w.player_drop_item(p, s)) {
                    // ItemEntity.resetAge()
                    if let Some(Entity::Item(it)) = world.entity_map.get_mut(&id) {
                        it.age = 4800;
                    }
                }
                self.drain_entity_events(world);
            }
        }
    }

    /// `handleInventoryMenuClickSlot(packet)`.
    pub(crate) fn handle_menu_click(&mut self, world: &mut World, idx: usize, pk: &mc_net::packets_gen::InventoryMenuClickSlot) {
        if pk.menuId != self.menu_id(idx) || !self.players[idx].menu_synced {
            return;
        }
        let picked = self.with_menu(world, idx, |m| m.click(pk.slot, pk.clickData, pk.action));
        let tick = self.ticks;
        let id = self.menu_id(idx);
        if same(picked.as_ref(), &pk.item) {
            self.send(idx, tick, &InventoryMenuConfirm { menuId: id, interactionId: pk.interactionId, accepted: true });
            // useItemCooldown: the listener catches up without sending; use(): nothing either
            let eid = self.players[idx].eid;
            let pl = match &world.entity_map[&eid] {
                Entity::Player(p) => p.clone(),
                _ => unreachable!(),
            };
            self.menu_update_player(&pl, idx, false);
            self.furnace_properties(world, idx, &pl, false);
            self.brewing_properties(world, idx, &pl, 0);
            // EnchantingTableMenu.updateListeners (the cooldown holds back the slots only): the three costs
            if let Some(m) = pl.open_menu.as_ref().filter(|m| matches!(m.kind, MenuKind::Enchant(..))) {
                self.enchant_data(idx, m.window_costs());
            }
        } else {
            self.players[idx].transactions.retain(|t| t.0 != id);
            self.players[idx].transactions.push((id, pk.interactionId));
            self.send(idx, tick, &InventoryMenuConfirm { menuId: id, interactionId: pk.interactionId, accepted: false });
            self.players[idx].menu_synced = false;
            self.send_menu_contents(world, idx);
        }
    }

    /// `handleInventoryMenuConfirm(packet)`: the client's answer to a rejection makes the menu usable again.
    pub(crate) fn handle_menu_confirm(&mut self, idx: usize, pk: &InventoryMenuConfirm) {
        let id = self.menu_id(idx);
        let sp = &mut self.players[idx];
        let saved = sp.transactions.iter().find(|t| t.0 == id).map(|t| t.1);
        if saved == Some(pk.interactionId) && pk.menuId == id && !sp.menu_synced {
            sp.menu_synced = true;
        }
    }

    /// `ServerPlayerEntity.doCloseMenu()`: the current menu closes (cursor and grid dropped) and the player's own one is
    /// current again (`handleCloseInventoryMenu` does this whatever id the client names).
    pub(crate) fn handle_menu_close(&mut self, world: &mut World, idx: usize) {
        self.menu_close_effects(world, idx);
        self.players[idx].menu_dim = None;
        self.leave_open_menu(world, idx);
    }

    /// `PlayerEntity.remove()`'s part of `World.removeEntity(player)` / `removeEntityNow(player)` (a player who logs out or changes
    /// dimension): `playerMenu.close(this)` - the cursor and the crafting grid are dropped - and `menu.close(this)` of the open window
    /// (a chest's viewer count goes down), WITHOUT the player's `menu` going back to `playerMenu`: a window that stays open closes
    /// again later (changing dimension keeps the player, whose next tick finds the window invalid).
    pub(crate) fn player_removed_menus(&mut self, world: &mut World, idx: usize) {
        self.with_menu_of(world, idx, true, |m| m.close());
        let eid = self.players[idx].eid;
        if matches!(&world.entity_map[&eid], Entity::Player(p) if p.open_menu.is_some()) {
            self.menu_close_effects(world, idx);
        }
    }

    /// A menu is about to replace the open one without closing it (vanilla: no `onClose`, the old grid's items are lost, the cursor stays).
    /// The stonecutter, easel and disc lathe are new menus whose input and output stacks are the player's items: they are given back
    /// as on a close (the cursor stays); the vanilla menus keep their vanilla loss.
    pub(crate) fn rescue_replaced_menu(&mut self, world: &mut World, idx: usize) {
        let eid = self.players[idx].eid;
        // the rework's table: the lapis of its extra slot is ours (vanilla's loss of the item slot stays): back to the inventory,
        // what does not fit is dropped
        let leftover = with_player(world, eid, |_w, p| {
            let mut lapis = p.open_menu.as_mut().filter(|m| matches!(m.kind, MenuKind::Enchant(..))).and_then(|m| m.lapis.take())?;
            p.inventory.add_item(&mut lapis, false);
            (lapis.size > 0).then_some(lapis)
        });
        if let Some(rest) = leftover {
            with_player(world, eid, |w, p| w.player_drop_item(p, rest));
            self.drain_entity_events(world);
        }
        let owns_items = matches!(&world.entity_map[&eid], Entity::Player(p) if matches!(p.open_menu.as_ref().map(|m| &m.kind), Some(MenuKind::Stonecutter(..) | MenuKind::Easel(..) | MenuKind::DiscLathe(..))));
        if !owns_items {
            return;
        }
        let cursor = with_player(world, eid, |_w, p| p.inventory.cursor.take());
        self.with_menu(world, idx, |m| m.close());
        with_player(world, eid, |_w, p| p.inventory.cursor = cursor);
    }

    /// `menu.close(player)` of the open (or the own) menu: the cursor and the grid dropped, a villager let go, a chest's or an ender
    /// chest's viewer count and its block event, in the container's world.
    fn menu_close_effects(&mut self, world: &mut World, idx: usize) {
        self.with_menu(world, idx, |m| m.close());
        // ChestMenu.close: the chests' onClose
        let eid = self.players[idx].eid;
        let parts = match &world.entity_map[&eid] {
            Entity::Player(p) => match p.open_menu.as_ref().map(|m| &m.kind) {
                Some(MenuKind::Chest(inv)) => Some(inv.parts.clone()),
                _ => None,
            },
            _ => None,
        };
        // (the container's world: the one the window was opened in, when the player has changed dimension since)
        let home = self.players[idx].menu_dim.filter(|&(id, d)| id == self.players[idx].open_id && d != world.dimension).map(|(_, d)| d);
        if let Some(parts) = parts {
            match home {
                Some(d) => self.with_dimension(world, d, |w| w.chest_viewer(&parts, false)),
                None => world.chest_viewer(&parts, false),
            }
        }
        // EnderChestInventory.onClose: the block entity's viewer count (-1) and its block event
        let ender = match &world.entity_map[&eid] {
            Entity::Player(p) => match p.open_menu.as_ref().map(|m| &m.kind) {
                Some(MenuKind::EnderChest(x, y, z)) => Some((*x, *y, *z)),
                _ => None,
            },
            _ => None,
        };
        if let Some((x, y, z)) = ender {
            match home {
                Some(d) => self.with_dimension(world, d, |w| w.ender_chest_viewer(x, y, z, false)),
                None => world.ender_chest_viewer(x, y, z, false),
            }
        }
    }

    /// Brings a chest or furnace menu's copy of the container's slots up to date (before its listener compares them).
    pub(crate) fn refresh_container(world: &mut World, p: &mut mc_core::entity::PlayerEntity) {
        if let Some(m) = p.open_menu.as_mut() {
            if let MenuKind::Chest(inv) = &m.kind {
                let parts = inv.parts.clone();
                m.grid = world.chest_contents(&parts);
            }
            if let MenuKind::EnderChest(..) = m.kind {
                m.grid = p.ender_items.clone();
            }
            if let MenuKind::Beacon(x, y, z) = m.kind {
                if let Some((item, ..)) = world.beacon_state(x, y, z) {
                    m.grid = vec![item];
                }
            }
            if let MenuKind::Horse(c) = &m.kind {
                match world.horse_inventory(c.horse) {
                    Some(mut inv) => {
                        inv.truncate(c.slots());
                        m.grid = inv;
                    }
                    None => drain_gone(&mut m.grid),
                }
            }
            if let MenuKind::Cart(id, _) = m.kind {
                match world.cart_inventory(id) {
                    Some(inv) => m.grid = inv,
                    None => drain_gone(&mut m.grid),
                }
            }
            if let MenuKind::Furnace(x, y, z) = m.kind {
                match world.furnace_state(x, y, z) {
                    Some((items, ..)) => m.grid = items,
                    None => ghost_gone(&mut m.grid),
                }
            }
            if let MenuKind::Dispenser(x, y, z) | MenuKind::Hopper(x, y, z) = m.kind {
                match world.simple_container_contents(x, y, z) {
                    Some(items) => m.grid = items,
                    None => ghost_gone(&mut m.grid),
                }
            }
            if let MenuKind::Brewing(x, y, z) = m.kind {
                match world.brewing_state(x, y, z) {
                    Some((items, _)) => m.grid = items,
                    None => ghost_gone(&mut m.grid),
                }
            }
        }
    }

    /// `BrewingStandMenu.updateListeners`' property: the brew time (0), sent when it differs from the one the menu last
    /// saw (`furnace_props[0]`; `onDataChanged` is not held back by `useItemCooldown`). `mode` 0: that;
    /// 1: `addListener`'s unconditional send as well.
    pub(crate) fn brewing_properties(&mut self, world: &mut World, idx: usize, p: &mc_core::entity::PlayerEntity, mode: i32) {
        let Some(MenuKind::Brewing(x, y, z)) = p.open_menu.as_ref().map(|m| m.kind.clone()) else { return };
        // (a stand that is gone: the menu holds the removed object, with the brew time it had when it left the world)
        let Some(timer) = world.brewing_state(x, y, z).map(|s| s.1).or_else(|| world.gone_brewing(x, y, z)) else { return };
        let tick = self.ticks;
        let id = self.players[idx].open_id;
        if self.players[idx].furnace_props[0] != timer {
            self.send(idx, tick, &mc_net::packets_gen::InventoryMenuData { menuId: id, dataId: 0, value: timer });
        }
        self.players[idx].furnace_props[0] = timer;
        if mode == 1 {
            self.send(idx, tick, &mc_net::packets_gen::InventoryMenuData { menuId: id, dataId: 0, value: timer });
        }
    }

    /// `ServerPlayerEntity.openBrewingStandMenu(stand)`: `OpenInventoryMenu` (type 5, the stand's name, 4 slots), the menu,
    /// `addListener` (the slots and cursor, `updateListeners` with the brew time when it is not 0, then the brew time
    /// again).
    pub(crate) fn open_brewing_stand(&mut self, world: &mut World, idx: usize, pos: (i32, i32, i32)) {
        self.rescue_replaced_menu(world, idx);
        self.bp_stat(world, idx, mc_core::bp_ext::stats::BREWING_STAND, 1);
        // (vanilla replaces the open menu without closing it: no onClose, the old menu's items are lost, the cursor stays;
        // the player's own menu's sync state is the one saved before the first replacement)
        // (getInventoryName / hasCustomName: a custom name of at least one character)
        let (name, custom) = match world.get_block_entity(pos.0, pos.1, pos.2) {
            Some(mc_core::block_entity::BlockEntity::BrewingStand(b)) if b.custom_name.as_ref().is_some_and(|n| !n.to_string().is_empty()) => (b.custom_name.clone().expect("a name"), true),
            _ => (mc_net::JString::from("container.brewing"), false),
        };
        let tick = self.ticks;
        let sp = &mut self.players[idx];
        sp.menu_counter = sp.menu_counter % 100 + 1;
        let id = sp.menu_counter;
        self.send(idx, tick, &OpenInventoryMenu { menuId: id, type_: 5, displayName: name, size: 4, hasCustomName: custom, ownerId: 0 });
        let eid = self.players[idx].eid;
        with_player(world, eid, |w, p| {
            let mut m = PlayerMenu::new(MenuKind::Brewing(pos.0, pos.1, pos.2));
            if let Some((items, _)) = w.brewing_state(pos.0, pos.1, pos.2) {
                m.grid = items;
            }
            p.open_menu = Some(m);
        });
        let sp = &mut self.players[idx];
        if sp.open_id == 0 {
            sp.own_synced = sp.menu_synced;
        }
        sp.menu_synced = true;
        sp.open_id = id;
        sp.open_tracked = vec![None; 40];
        sp.furnace_props = [0; 3];
        self.send_menu_contents(world, idx);
        self.menu_update_listeners(world, idx);
        let p = match &world.entity_map[&eid] {
            Entity::Player(p) => p.clone(),
            _ => unreachable!(),
        };
        // addListener: the contents, updateListeners (the timer when it is not 0), then the timer unconditionally
        self.brewing_properties(world, idx, &p, 1);
    }

    /// `FurnaceMenu.updateListeners`' properties: cook time (0), fuel time (1), total fuel time (2), each sent when it
    /// changed (`onDataChanged` is not held back by `useItemCooldown`). `all` sends the three (`addListener`).
    pub(crate) fn furnace_properties(&mut self, world: &mut World, idx: usize, p: &mc_core::entity::PlayerEntity, all: bool) {
        let Some(MenuKind::Furnace(x, y, z)) = p.open_menu.as_ref().map(|m| m.kind.clone()) else { return };
        // (a furnace that is gone: the menu holds the removed object, with the times it had when it left the world)
        let Some((cook, fuel, total)) = world.furnace_state(x, y, z).map(|s| (s.1, s.2, s.3)).or_else(|| world.gone_furnace(x, y, z)) else { return };
        let tick = self.ticks;
        let id = self.players[idx].open_id;
        let last = self.players[idx].furnace_props;
        for (k, v) in [cook, fuel, total].into_iter().enumerate() {
            if all || last[k] != v {
                self.send(idx, tick, &mc_net::packets_gen::InventoryMenuData { menuId: id, dataId: k as i32, value: v });
            }
        }
        self.players[idx].furnace_props = [cook, fuel, total];
    }

    /// `ServerPlayerEntity.openFurnaceMenu(furnace)`: `OpenInventoryMenu` (type 2), the menu, `addListener` (the slots,
    /// the cursor, then the three properties).
    pub(crate) fn open_furnace(&mut self, world: &mut World, idx: usize, pos: (i32, i32, i32)) {
        self.rescue_replaced_menu(world, idx);
        self.bp_stat(world, idx, mc_core::bp_ext::stats::FURNACE, 1);
        // (getInventoryName / hasCustomName: a custom name of at least one character)
        let (name, custom) = match world.get_block_entity(pos.0, pos.1, pos.2) {
            Some(mc_core::block_entity::BlockEntity::Furnace(f)) if f.custom_name.as_ref().is_some_and(|n| !n.to_string().is_empty()) => (f.custom_name.clone().expect("a name"), true),
            _ => (mc_net::JString::from("container.furnace"), false),
        };
        let tick = self.ticks;
        let sp = &mut self.players[idx];
        sp.menu_counter = sp.menu_counter % 100 + 1;
        let id = sp.menu_counter;
        self.send(idx, tick, &OpenInventoryMenu { menuId: id, type_: 2, displayName: name, size: 3, hasCustomName: custom, ownerId: 0 });
        let eid = self.players[idx].eid;
        with_player(world, eid, |w, p| {
            let mut m = PlayerMenu::new(MenuKind::Furnace(pos.0, pos.1, pos.2));
            if let Some((items, ..)) = w.furnace_state(pos.0, pos.1, pos.2) {
                m.grid = items;
            }
            p.open_menu = Some(m);
        });
        let sp = &mut self.players[idx];
        if sp.open_id == 0 {
            sp.own_synced = sp.menu_synced;
        }
        sp.menu_synced = true;
        sp.open_id = id;
        sp.open_tracked = vec![None; 39];
        // (the new menu's cook / fuel / total fuel time fields start at 0)
        sp.furnace_props = [0; 3];
        self.send_menu_contents(world, idx);
        self.menu_update_listeners(world, idx);
        let p = match &world.entity_map[&eid] {
            Entity::Player(p) => p.clone(),
            _ => unreachable!(),
        };
        // addListener: `updateListeners` (the properties that differ from the menu's 0), then the three unconditionally
        self.furnace_properties(world, idx, &p, false);
        self.furnace_properties(world, idx, &p, true);
    }

    /// `ServerPlayerEntity.openDispenserMenu(dispenser)` (`dropper`: type 10): `OpenInventoryMenu` (the name, 9 slots),
    /// `DispenserMenu`, `addListener`.
    pub(crate) fn open_dispenser(&mut self, world: &mut World, idx: usize, pos: (i32, i32, i32), dropper: bool) {
        self.bp_stat(world, idx, if dropper { mc_core::bp_ext::stats::INSPECT_DROPPER } else { mc_core::bp_ext::stats::INSPECT_DISPENSER }, 1);
        self.open_simple_container(world, idx, pos, if dropper { 10 } else { 3 }, MenuKind::Dispenser(pos.0, pos.1, pos.2), if dropper { "container.dropper" } else { "container.dispenser" }, 9);
    }

    /// `ServerPlayerEntity.openHopperMenu(hopper)`: type 9, five slots.
    pub(crate) fn open_hopper(&mut self, world: &mut World, idx: usize, pos: (i32, i32, i32)) {
        self.bp_stat(world, idx, mc_core::bp_ext::stats::INSPECT_HOPPER, 1);
        self.open_simple_container(world, idx, pos, 9, MenuKind::Hopper(pos.0, pos.1, pos.2), "container.hopper", 5);
    }

    #[allow(clippy::too_many_arguments)]
    fn open_simple_container(&mut self, world: &mut World, idx: usize, pos: (i32, i32, i32), type_: i32, kind: MenuKind, name: &str, size: i32) {
        self.rescue_replaced_menu(world, idx);
        // (a custom name is `hasCustomName` and the displayed name: a dispenser or dropper counts any name, even the empty one,
        // a hopper one of at least one character)
        let (name, custom) = match world.get_block_entity(pos.0, pos.1, pos.2) {
            Some(mc_core::block_entity::BlockEntity::Dispenser(d)) | Some(mc_core::block_entity::BlockEntity::Dropper(d)) if d.custom_name.is_some() => (d.custom_name.clone().expect("a name"), true),
            Some(mc_core::block_entity::BlockEntity::Hopper(h)) if h.custom_name.as_ref().is_some_and(|n| !n.to_string().is_empty()) => (h.custom_name.clone().expect("a name"), true),
            _ => (mc_net::JString::from(name), false),
        };
        // (vanilla replaces the open menu without closing it: no onClose, the old menu's items are lost, the cursor stays;
        // the player's own menu's sync state is the one saved before the first replacement)
        let tick = self.ticks;
        let sp = &mut self.players[idx];
        // incrementSyncId (no other menu is closed first)
        sp.menu_counter = sp.menu_counter % 100 + 1;
        let id = sp.menu_counter;
        self.send(idx, tick, &OpenInventoryMenu { menuId: id, type_, displayName: name, size, hasCustomName: custom, ownerId: 0 });
        let eid = self.players[idx].eid;
        with_player(world, eid, |w, p| {
            let mut m = PlayerMenu::new(kind);
            if let Some(items) = w.simple_container_contents(pos.0, pos.1, pos.2) {
                m.grid = items;
            }
            p.open_menu = Some(m);
        });
        let sp = &mut self.players[idx];
        if sp.open_id == 0 {
            sp.own_synced = sp.menu_synced;
        }
        sp.menu_synced = true;
        sp.open_id = id;
        sp.open_tracked = vec![None; size as usize + 36];
        self.send_menu_contents(world, idx);
        self.menu_update_listeners(world, idx);
    }

    /// `ServerPlayerEntity.openTraderMenu(villager, name)`: the menu is made and listened to (the contents, the cursor),
    /// then `OpenInventoryMenu` (type 6, the villager's custom name - an empty string, but a name nonetheless - and 3
    /// slots), then the villager's offers (made now if it has none) as the `MC|TrList` plugin message.
    pub fn open_trader(&mut self, world: &mut World, idx: usize, villager: u64) {
        self.rescue_replaced_menu(world, idx);
        self.bp_stat(world, idx, mc_core::bp_ext::stats::TALKED_TO_VILLAGER, 1);
        // VOX: a Consul shows its village's Ledger instead of trading (only to a client that has the channel)
        if self.vox_consul_opens(world, idx, villager) {
            return;
        }
        let tick = self.ticks;
        let sp = &mut self.players[idx];
        // incrementSyncId (the open menu is not closed first)
        sp.menu_counter = sp.menu_counter % 100 + 1;
        let id = sp.menu_counter;
        let eid = self.players[idx].eid;
        let name = match world.entity_map.get(&villager) {
            Some(Entity::PathMob(v)) => v.living.custom_name.clone(),
            _ => panic!("a trader that left the world is not ported"),
        };
        with_player(world, eid, |_w, p| {
            p.open_menu = Some(PlayerMenu::new(MenuKind::Trade(TradeCtx { villager, offers: Vec::new(), offer_index: 0, current: None })));
        });
        let sp = &mut self.players[idx];
        if sp.open_id == 0 {
            sp.own_synced = sp.menu_synced;
        }
        sp.menu_synced = true;
        sp.open_id = id;
        sp.open_tracked = vec![None; 39];
        // addListener: onMenuChanged (every slot, the cursor), then updateListeners (each slot not yet tracked)
        self.send_menu_contents(world, idx);
        self.menu_update_listeners(world, idx);
        self.send(idx, tick, &OpenInventoryMenu { menuId: id, type_: 6, displayName: name, size: 3, hasCustomName: true, ownerId: 0 });
        let offers = world.villager_get_offers(villager);
        with_player(world, eid, |_w, p| {
            if let Some(PlayerMenu { kind: MenuKind::Trade(ctx), .. }) = p.open_menu.as_mut() {
                ctx.offers = offers.clone();
            }
        });
        // TradeOffers.serialize
        let mut out = mc_net::Out::new();
        out.int(id);
        out.byte((offers.len() & 0xFF) as i8);
        for o in &offers {
            out.item(&Some(crate::tracker::net_item(&o.primary))).expect("a registered item");
            out.item(&Some(crate::tracker::net_item(&o.result))).expect("a registered item");
            out.boolean(o.secondary.is_some());
            if let Some(s) = &o.secondary {
                out.item(&Some(crate::tracker::net_item(s))).expect("a registered item");
            }
            out.boolean(o.is_disabled());
        }
        let data = out.buf;
        self.send(idx, tick, &mc_net::packets::CustomPayload { channel: mc_net::JString::from("MC|TrList"), size: data.len() as i32, data: Some(data) });
        // VOX: the Offers and Needs of the 1.14 style trading screen (after the vanilla list, which such a client ignores)
        self.vox_trader_opened(world, idx, id, villager, &offers);
    }

    /// `MC|TrSel`: the client selected an offer of an open trader menu.
    pub(crate) fn trade_select(&mut self, world: &mut World, idx: usize, index: i32) {
        let eid = self.players[idx].eid;
        let open = match &world.entity_map[&eid] {
            Entity::Player(p) => matches!(p.open_menu.as_ref().map(|m| &m.kind), Some(MenuKind::Trade(_))),
            _ => false,
        };
        if open {
            self.with_menu(world, idx, |m| m.trade_select(index));
        }
    }

    /// `ServerPlayerEntity.openHorseMenu(horse, inventory)`: any other open menu closes first; `OpenInventoryMenu` (type 11,
    /// the inventory's name - the horse's custom name or its kind's - its size, a custom name and the horse's network id),
    /// `new HorseMenu`, `addListener`.
    pub(crate) fn open_horse_menu(&mut self, world: &mut World, idx: usize, horse: u64) {
        self.rescue_replaced_menu(world, idx);
        if self.players[idx].open_id != 0 {
            self.close_menu(world, idx);
        }
        let tick = self.ticks;
        let sp = &mut self.players[idx];
        sp.menu_counter = sp.menu_counter % 100 + 1;
        let id = sp.menu_counter;
        let (name, items, nid, armor, chest) = match world.entity_map.get(&horse) {
            Some(Entity::PathMob(m)) => {
                let h = m.living.horse.as_ref().expect("a horse");
                // (HorseMenu adds the 15 chest slots for `hasChest()` and reads the inventory's slots 2..16: with 2 only that is an
                // ArrayIndexOutOfBoundsException of vanilla, which kills the server; a dropped chest leaves 17 slots under 2 menu slots)
                assert!(!(h.flag(8) && h.inventory.len() != 17), "a horse menu over a chest flag with a 2-slot inventory (vanilla throws) is not ported");
                // HorseBaseEntity.getName: the custom name, else the kind's (an unknown type is a horse)
                let name = if m.living.custom_name.to_string().is_empty() {
                    match h.htype {
                        1 => "Donkey",
                        2 => "Mule",
                        3 => "Zombie Horse",
                        4 => "Skeleton Horse",
                        _ => "Horse",
                    }
                    .to_string()
                } else {
                    m.living.custom_name.to_string()
                };
                (name, h.inventory.clone(), m.base.network_id, h.can_have_armor(), h.flag(8))
            }
            _ => panic!("a horse that left the world is not ported"),
        };
        let size = items.len();
        self.send(idx, tick, &OpenInventoryMenu { menuId: id, type_: 11, displayName: mc_net::JString::from(name.as_str()), size: size as i32, hasCustomName: true, ownerId: nid });
        let eid = self.players[idx].eid;
        with_player(world, eid, |_w, p| {
            let ctx = HorseCtx { horse, armor, size, chest };
            let mut items = items;
            items.truncate(ctx.slots());
            let mut m = PlayerMenu::new(MenuKind::Horse(ctx));
            m.grid = items;
            p.open_menu = Some(m);
        });
        let sp = &mut self.players[idx];
        if sp.open_id == 0 {
            sp.own_synced = sp.menu_synced;
        }
        sp.menu_synced = true;
        sp.open_id = id;
        sp.open_tracked = vec![None; if chest { size } else { 2 } + 36];
        self.send_menu_contents(world, idx);
        self.menu_update_listeners(world, idx);
    }

    /// `ServerPlayerEntity.openChestMenu(inventory)`: any other open menu closes first; `OpenInventoryMenu` (type 0, the
    /// inventory's name and size), `new ChestMenu` (the chests' `onOpen`), then `addListener`.
    pub(crate) fn open_chest(&mut self, world: &mut World, idx: usize, inv: mc_core::world::chests::ChestInventory) {
        self.rescue_replaced_menu(world, idx);
        self.bp_stat(world, idx, mc_core::bp_ext::stats::OPEN_CHEST, 1);
        if inv.parts.first().is_some_and(|&(cx, cy, cz)| world.get_block(cx, cy, cz) == 146) {
            self.bp_stat(world, idx, mc_core::bp_ext::stats::TRIGGER_TRAPPED_CHEST, 1);
        }
        if self.players[idx].open_id != 0 {
            self.close_menu(world, idx);
        }
        let tick = self.ticks;
        let sp = &mut self.players[idx];
        sp.menu_counter = sp.menu_counter % 100 + 1;
        let id = sp.menu_counter;
        let size = 27 * inv.parts.len() as i32;
        // ChestBlockEntity / DoubleInventory: the first half's custom name, else the second's, else the inventory's own
        let mut names = Vec::new();
        for &(cx, cy, cz) in &inv.parts {
            names.push(match world.get_block_entity(cx, cy, cz) {
                Some(mc_core::block_entity::BlockEntity::Chest(c)) => c.custom_name.clone().filter(|n| !n.to_string().is_empty()),
                _ => None,
            });
        }
        let mut custom = names.iter().any(|n| n.is_some());
        let mut name = names.into_iter().flatten().next().unwrap_or_else(|| mc_net::JString::from(inv.name));
        // (a vanilla client has no `container.barrel` key and would show the raw key: the barrel's English title goes as its name)
        if !custom && inv.name == "container.barrel" && self.players[idx].fb_level < mc_core::fallback::LEGACY_LEVEL {
            (name, custom) = (mc_net::JString::from("Barrel"), true);
        }
        self.send(idx, tick, &OpenInventoryMenu { menuId: id, type_: 0, displayName: name, size, hasCustomName: custom, ownerId: 0 });
        world.chest_viewer(&inv.parts, true);
        // (a trapped chest powers its neighbours at once: a TNT beside it is primed and tracked before the contents go out)
        self.drain_entity_events(world);
        let eid = self.players[idx].eid;
        let parts = inv.parts.clone();
        with_player(world, eid, |w, p| {
            let mut m = PlayerMenu::new(MenuKind::Chest(inv));
            m.grid = w.chest_contents(&parts);
            p.open_menu = Some(m);
        });
        let slots = 27 * parts.len() + 36;
        let sp = &mut self.players[idx];
        if sp.open_id == 0 {
            sp.own_synced = sp.menu_synced;
        }
        sp.menu_synced = true;
        sp.open_id = id;
        sp.open_tracked = vec![None; slots];
        self.send_menu_contents(world, idx);
        self.menu_update_listeners(world, idx);
    }

    /// `ServerPlayerEntity.openChestMenu(cart)` (another open menu closes first) or, for a hopper cart,
    /// `openHopperMinecartMenu(cart)` (type 9, nothing closed): `OpenInventoryMenu` (the cart's custom name or
    /// "container.minecart", its size), the menu, `addListener`.
    pub(crate) fn open_cart_menu(&mut self, world: &mut World, idx: usize, cart: u64, hopper: bool) {
        self.rescue_replaced_menu(world, idx);
        // (the hopper's menu replaces an open one without closing it, as `openEnchantingTableMenu` does: no onClose, the cursor stays)
        if self.players[idx].open_id != 0 && !hopper {
            self.close_menu(world, idx);
        }
        let (name, custom, items) = match world.entity_map.get(&cart) {
            Some(Entity::Minecart(m)) => (m.custom_name.clone(), m.custom_name.is_some(), m.items.clone()),
            _ => panic!("a minecart that left the world is not ported"),
        };
        let tick = self.ticks;
        let sp = &mut self.players[idx];
        sp.menu_counter = sp.menu_counter % 100 + 1;
        let id = sp.menu_counter;
        let size = items.len();
        let name = name.unwrap_or_else(|| "container.minecart".to_string());
        self.send(idx, tick, &OpenInventoryMenu { menuId: id, type_: if hopper { 9 } else { 0 }, displayName: mc_net::JString::from(name.as_str()), size: size as i32, hasCustomName: custom, ownerId: 0 });
        let eid = self.players[idx].eid;
        with_player(world, eid, |_w, p| {
            let mut m = PlayerMenu::new(MenuKind::Cart(cart, hopper));
            m.grid = items;
            p.open_menu = Some(m);
        });
        let sp = &mut self.players[idx];
        if sp.open_id == 0 {
            sp.own_synced = sp.menu_synced;
        }
        sp.menu_synced = true;
        sp.open_id = id;
        sp.open_tracked = vec![None; size + 36];
        self.send_menu_contents(world, idx);
        self.menu_update_listeners(world, idx);
    }

    /// `ServerPlayerEntity.openChestMenu(player.getEnderChestInventory())` with the ender chest at `pos` as its current
    /// block entity: as [`Net::open_chest`] (type 0, "container.enderchest", 27 slots); the chest's `onOpen` is the viewer
    /// count and its block event.
    pub(crate) fn open_ender_chest(&mut self, world: &mut World, idx: usize, pos: (i32, i32, i32)) {
        self.rescue_replaced_menu(world, idx);
        self.bp_stat(world, idx, mc_core::bp_ext::stats::OPEN_ENDER_CHEST, 1);
        if self.players[idx].open_id != 0 {
            self.close_menu(world, idx);
        }
        let tick = self.ticks;
        let sp = &mut self.players[idx];
        sp.menu_counter = sp.menu_counter % 100 + 1;
        let id = sp.menu_counter;
        self.send(idx, tick, &OpenInventoryMenu { menuId: id, type_: 0, displayName: mc_net::JString::from("container.enderchest"), size: 27, hasCustomName: false, ownerId: 0 });
        world.ender_chest_viewer(pos.0, pos.1, pos.2, true);
        let eid = self.players[idx].eid;
        with_player(world, eid, |_w, p| {
            let mut m = PlayerMenu::new(MenuKind::EnderChest(pos.0, pos.1, pos.2));
            m.grid = p.ender_items.clone();
            p.open_menu = Some(m);
        });
        let sp = &mut self.players[idx];
        if sp.open_id == 0 {
            sp.own_synced = sp.menu_synced;
        }
        sp.menu_synced = true;
        sp.open_id = id;
        sp.open_tracked = vec![None; 27 + 36];
        self.send_menu_contents(world, idx);
        self.menu_update_listeners(world, idx);
    }

    fn leave_open_menu(&mut self, world: &mut World, idx: usize) {
        let eid = self.players[idx].eid;
        let was_open = with_player(world, eid, |_w, p| p.open_menu.take().is_some());
        if was_open {
            let sp = &mut self.players[idx];
            sp.open_id = 0;
            sp.menu_synced = sp.own_synced;
        }
    }

    /// `ServerPlayerEntity.closeMenu()`: the client is told, then `doCloseMenu`.
    pub(crate) fn close_menu(&mut self, world: &mut World, idx: usize) {
        let tick = self.ticks;
        let id = self.menu_id(idx);
        self.send(idx, tick, &CloseInventoryMenu { id });
        self.handle_menu_close(world, idx);
    }

    /// `EnchantingTableMenu.updateListeners`' properties: the three costs, each `onDataChanged(menu, id, cost)` (window
    /// property 0..2), sent every time.
    pub(crate) fn enchant_data(&mut self, idx: usize, costs: [i32; 3]) {
        let tick = self.ticks;
        let id = self.players[idx].open_id;
        for (k, v) in costs.into_iter().enumerate() {
            self.send(idx, tick, &mc_net::packets_gen::InventoryMenuData { menuId: id, dataId: k as i32, value: v });
        }
    }

    /// `ServerPlayerEntity.openEnchantingTableMenu(x, y, z, name)`: `OpenInventoryMenu` (type 4, the custom name or "", 9
    /// slots), the menu, `addListener` (the slots and cursor, `updateListeners` with the three costs, then the three
    /// costs again).
    pub fn open_enchant_table(&mut self, world: &mut World, idx: usize, pos: (i32, i32, i32), name: Option<mc_net::JString>) {
        self.rescue_replaced_menu(world, idx);
        self.bp_stat(world, idx, mc_core::bp_ext::stats::ENCHANTING_TABLE, 1);
        // (vanilla replaces the open menu without closing it: no onClose, the old menu's items are lost, the cursor stays;
        // the player's own menu's sync state is the one saved before the first replacement)
        let tick = self.ticks;
        // the rework (ENCH-4): off = no state at all. A client that acknowledged the Config gets the lapis slot; a vanilla one pays
        // from its inventory (`table.vanilla-clients`), is refused, or gets the vanilla table.
        let capable = self.players[idx].ench_capable;
        let mut ext = self.ench_config.clone().map(|cfg| mc_core::menu::EnchExt { cfg, capable });
        if let Some(e) = ext.as_ref().filter(|e| !e.capable) {
            match e.cfg.table_vanilla_clients {
                mc_core::ench_ext::VanillaClients::InventoryLapis => {}
                mc_core::ench_ext::VanillaClients::Vanilla => ext = None,
                mc_core::ench_ext::VanillaClients::Refuse => {
                    // an error, not a hint: said whatever `messages.hints` is
                    self.ench_chat_always(idx, "This server's enchanting table needs the Rust client.");
                    return;
                }
            }
        }
        let lapis_slot = ext.as_ref().is_some_and(|e| e.capable);
        let sp = &mut self.players[idx];
        sp.menu_counter = sp.menu_counter % 100 + 1;
        let id = sp.menu_counter;
        let custom = name.is_some();
        let size = if lapis_slot { 2 } else { 9 };
        self.send(idx, tick, &OpenInventoryMenu { menuId: id, type_: 4, displayName: name.unwrap_or_else(|| mc_net::JString::from("")), size, hasCustomName: custom, ownerId: 0 });
        let eid = self.players[idx].eid;
        let hint = ext.as_ref().filter(|e| !e.capable).map(|e| e.cfg.table_lapis);
        with_player(world, eid, |w, p| {
            let mut m = PlayerMenu::new(MenuKind::Enchant(pos.0, pos.1, pos.2));
            m.ench_ext = ext;
            w.enchant_prepare(&mut m);
            p.open_menu = Some(m);
        });
        let sp = &mut self.players[idx];
        if sp.open_id == 0 {
            sp.own_synced = sp.menu_synced;
        }
        sp.menu_synced = true;
        sp.open_id = id;
        sp.open_tracked = vec![None; 37 + usize::from(lapis_slot)];
        self.send_menu_contents(world, idx);
        self.menu_update_listeners(world, idx);
        self.enchant_data(idx, [0; 3]);
        if let Some([a, b, c]) = hint {
            self.ench_chat(idx, &format!("Enchanting: options cost {a} / {b} / {c} lapis lazuli from your inventory; the green number is the level you need; fewer levels are taken."));
        }
    }

    /// `handleMenuClickButton(packet)`: `menu.onButtonClick(player, buttonId)`, then `menu.updateListeners()`.
    pub(crate) fn handle_menu_click_button(&mut self, world: &mut World, idx: usize, pk: &mc_net::packets_gen::MenuClickButton) {
        if pk.menuId != self.menu_id(idx) || !self.players[idx].menu_synced {
            // (DESYNC-7: the client chose a cut at once; a choice the server drops is answered with the server's, so the button does not stay lit)
            if pk.menuId == self.menu_id(idx) {
                self.cutter_choice_echo(world, idx);
            }
            return;
        }
        let xp = match &world.entity_map[&self.players[idx].eid] {
            Entity::Player(p) => p.xp_level,
            _ => unreachable!(),
        };
        let taken = self.with_menu(world, idx, |m| m.button_click(pk.buttonId, xp));
        if !taken {
            self.cutter_choice_echo(world, idx);
        }
        self.menu_update_listeners(world, idx);
    }

    /// DESYNC-7: the open stonecutter menu's chosen cut (data 0, -1 none) goes to the client, which took its own choice before the server's answer.
    /// Nothing for any other menu.
    fn cutter_choice_echo(&mut self, world: &World, idx: usize) {
        let Some(Entity::Player(p)) = world.entity_map.get(&self.players[idx].eid) else { return };
        let Some(m) = p.open_menu.as_ref().filter(|m| matches!(m.kind, MenuKind::Stonecutter(..))) else { return };
        let (tick, id, value) = (self.ticks, self.players[idx].open_id, m.cutter.selected);
        self.send(idx, tick, &mc_net::packets_gen::InventoryMenuData { menuId: id, dataId: 0, value });
    }

    /// `MC|Beacon`: the two effects the client chose, for a beacon menu: the payment slot gives one item up (`removeItem(1)`),
    /// the beacon takes the effects (`setPrimaryEffect`, `setSecondaryEffect`, `markDirty`). A payload that is not two ints
    /// prints a stack trace and does nothing.
    pub(crate) fn beacon_payload(&mut self, world: &mut World, idx: usize, data: Option<&[u8]>) {
        let eid = self.players[idx].eid;
        let open = match &world.entity_map[&eid] {
            Entity::Player(p) => match p.open_menu.as_ref().map(|m| &m.kind) {
                Some(MenuKind::Beacon(x, y, z)) => Some((*x, *y, *z)),
                _ => None,
            },
            _ => None,
        };
        let Some((x, y, z)) = open else { return };
        let Some(d) = data.filter(|d| d.len() >= 8) else { return };
        let primary = i32::from_be_bytes([d[0], d[1], d[2], d[3]]);
        let secondary = i32::from_be_bytes([d[4], d[5], d[6], d[7]]);
        let mut has = false;
        self.with_menu(world, idx, |m| {
            has = m.beacon_take_payment();
        });
        if has {
            world.beacon_choose(x, y, z, primary, secondary);
            self.drain_entity_events(world);
        }
    }

    /// `MC|BEdit` and `MC|BSign` (`ServerPlayNetworkHandler.handleCustomPayload`): the book the client edited or signed.
    /// The payload is an item (`Packet.readItem`) whose tag must be valid (`BookAndQuillItem.isValid`: "pages" a list of
    /// strings of at most 256 characters; a written book also a "title" string of at most 16 characters and an "author");
    /// the held stack must be a book and quill (an edit also needs the payload's item to be one: its pages are put in the
    /// held stack's tag; a signature needs a written book in the payload: author (the player's name), title and pages are
    /// put, and the held stack becomes a written book). Anything that throws in vanilla (an unreadable item, a missing
    /// tag, a wrong tag type, an empty hand: `printStackTrace`) changes nothing.
    pub(crate) fn book_payload(&mut self, world: &mut World, idx: usize, data: Option<&[u8]>, sign: bool) {
        use mc_core::nbt::Nbt;
        let Some(data) = data else { return };
        let Ok(Some(item)) = mc_net::In::new(data).item() else { return };
        let Some(tag) = item.nbt.as_ref().map(|n| &n.compound) else { return };
        // BookAndQuillItem.isValid
        let Some(Nbt::List(pages)) = tag.get("pages") else { return };
        // `server-hardening`: the vanilla client stops at 50 pages; the server checked only each page's length, so a book of thousands of pages
        // (about 1.7 MB of tag, compressed again at every send of the stack) was valid
        if self.hardening && pages.elements.len() > crate::hardening::MAX_BOOK_PAGES {
            return;
        }
        for e in &pages.elements {
            match e {
                Nbt::String(v) if v.len() <= 256 => {}
                _ => return,
            }
        }
        let mut title = None;
        if sign {
            // WrittenBookItem.isValid
            let Some(Nbt::String(t)) = tag.get("title") else { return };
            if t.len() > 16 || !tag.contains("author") {
                return;
            }
            title = Some(t.clone());
        }
        let pages = pages.clone();
        let author = mc_net::JString::from(self.players[idx].name.as_str());
        let eid = self.players[idx].eid;
        with_player(world, eid, |_w, p| {
            let sel = p.held_idx();
            // (an empty hand: NullPointerException)
            let Some(held) = p.inventory.items[sel].as_mut() else { return };
            if sign {
                if item.id == 387 && held.id == 386 {
                    let nbt = held.nbt.get_or_insert_with(Default::default);
                    nbt.put("author", Nbt::String(author));
                    nbt.put("title", Nbt::String(title.expect("a title")));
                    nbt.put("pages", Nbt::List(pages));
                    held.id = 387;
                }
            } else if item.id == 386 && held.id == 386 {
                held.nbt.get_or_insert_with(Default::default).put("pages", Nbt::List(pages));
            }
        });
    }

    /// `ServerPlayerEntity.openBeaconMenu(beacon)`: `OpenInventoryMenu` (type 7, the beacon's name, 1 slot, a custom name
    /// or not), the menu, `addListener` (the slots and cursor, the changed slots, then the levels and the two effects as
    /// window properties 0..2).
    pub(crate) fn open_beacon(&mut self, world: &mut World, idx: usize, pos: (i32, i32, i32)) {
        self.rescue_replaced_menu(world, idx);
        self.bp_stat(world, idx, mc_core::bp_ext::stats::BEACON, 1);
        // (vanilla replaces the open menu without closing it: no onClose, the old menu's items are lost, the cursor stays;
        // the player's own menu's sync state is the one saved before the first replacement)
        let Some((item, levels, primary, secondary, name)) = world.beacon_state(pos.0, pos.1, pos.2) else { return };
        let tick = self.ticks;
        let sp = &mut self.players[idx];
        sp.menu_counter = sp.menu_counter % 100 + 1;
        let id = sp.menu_counter;
        // BeaconBlockEntity.getInventoryName / hasCustomName: a name of at least one character
        let named = name.as_ref().filter(|n| !n.is_empty());
        let display = named.cloned().unwrap_or_else(|| "container.beacon".to_string());
        self.send(idx, tick, &OpenInventoryMenu { menuId: id, type_: 7, displayName: mc_net::JString::from(display.as_str()), size: 1, hasCustomName: named.is_some(), ownerId: 0 });
        let eid = self.players[idx].eid;
        with_player(world, eid, |_w, p| {
            let mut m = PlayerMenu::new(MenuKind::Beacon(pos.0, pos.1, pos.2));
            m.grid = vec![item];
            p.open_menu = Some(m);
        });
        let sp = &mut self.players[idx];
        if sp.open_id == 0 {
            sp.own_synced = sp.menu_synced;
        }
        sp.menu_synced = true;
        sp.open_id = id;
        sp.open_tracked = vec![None; 37];
        self.send_menu_contents(world, idx);
        self.menu_update_listeners(world, idx);
        for (k, v) in [levels, primary, secondary].into_iter().enumerate() {
            self.send(idx, tick, &mc_net::packets_gen::InventoryMenuData { menuId: id, dataId: k as i32, value: v });
        }
    }

    /// `MC|ItemName`: `AnvilMenu.setItemName(name)` for the name the client typed (`new String(data)` without the invalid
    /// characters; more than 30 characters are ignored; no data is the empty name), if the player's menu is an anvil's.
    pub(crate) fn anvil_item_name(&mut self, world: &mut World, idx: usize, data: Option<&[u8]>) {
        let eid = self.players[idx].eid;
        let open = matches!(&world.entity_map[&eid], Entity::Player(p) if matches!(p.open_menu.as_ref().map(|m| &m.kind), Some(MenuKind::Anvil(..))));
        if !open {
            return;
        }
        let name = match data {
            Some(d) if !d.is_empty() => {
                // `new String(data)`: the JVM's default charset (windows-1252 / UTF-8 by platform); then
                // `SharedConstants.stripInvalidChars`, per UTF-16 character: not the section sign, not below a space, not DEL
                let kept: Vec<u16> = mc_jvm::JString::from_default_charset(d).units().iter().copied().filter(|&c| crate::chat::valid_chat_char(c)).collect();
                if kept.len() > 30 {
                    return;
                }
                mc_jvm::JString(kept).to_string_lossy()
            }
            _ => String::new(),
        };
        self.with_menu(world, idx, |m| m.anvil_set_item_name(&name));
    }

    /// `ServerPlayerEntity.openAnvilMenu(x, y, z)`: `OpenInventoryMenu` (type 8, "Repairing", 9 slots, a custom name), the
    /// menu, `addListener` (the slots and cursor, the changed slots, then the repair cost as window property 0).
    pub fn open_anvil(&mut self, world: &mut World, idx: usize, pos: (i32, i32, i32)) {
        self.rescue_replaced_menu(world, idx);
        self.bp_stat(world, idx, mc_core::bp_ext::stats::ANVIL, 1);
        // (vanilla replaces the open menu without closing it: no onClose, the old menu's items are lost, the cursor stays;
        // the player's own menu's sync state is the one saved before the first replacement)
        let tick = self.ticks;
        let sp = &mut self.players[idx];
        sp.menu_counter = sp.menu_counter % 100 + 1;
        let id = sp.menu_counter;
        self.send(idx, tick, &OpenInventoryMenu { menuId: id, type_: 8, displayName: mc_net::JString::from("Repairing"), size: 9, hasCustomName: true, ownerId: 0 });
        let eid = self.players[idx].eid;
        let ench = self.ench_config.clone();
        let capable = self.players[idx].ench_capable;
        with_player(world, eid, |_w, p| {
            let mut m = PlayerMenu::new(MenuKind::Anvil(pos.0, pos.1, pos.2));
            // the rework (ENCH-5): off = no state at all, the vanilla anvil for everybody
            m.ench_ext = ench.map(|cfg| mc_core::menu::EnchExt { cfg, capable });
            p.open_menu = Some(m);
        });
        let sp = &mut self.players[idx];
        if sp.open_id == 0 {
            sp.own_synced = sp.menu_synced;
        }
        sp.menu_synced = true;
        sp.open_id = id;
        sp.open_tracked = vec![None; 39];
        self.send_menu_contents(world, idx);
        self.menu_update_listeners(world, idx);
        self.send(idx, tick, &mc_net::packets_gen::InventoryMenuData { menuId: id, dataId: 0, value: 0 });
    }

    /// `bp_stonecutter` (`ServerPlayer.openMenu(StonecutterMenu)`): `OpenInventoryMenu` (type 12, "Stonecutter", 2 slots, a custom name), the menu (the
    /// input and the result live in the menu itself), `addListener`.
    pub fn open_stonecutter(&mut self, world: &mut World, idx: usize, pos: (i32, i32, i32)) {
        // (FALLBACKS F3: a client that lacks the window is not sent it: the use does nothing for it)
        if !mc_core::fallback::window_allowed(mc_backports::ids::WINDOW_STONECUTTER, self.players[idx].fb_level) {
            return;
        }
        self.rescue_replaced_menu(world, idx);
        let tick = self.ticks;
        let sp = &mut self.players[idx];
        sp.menu_counter = sp.menu_counter % 100 + 1;
        let id = sp.menu_counter;
        self.send(idx, tick, &OpenInventoryMenu { menuId: id, type_: mc_backports::ids::WINDOW_STONECUTTER as i32, displayName: mc_net::JString::from("Stonecutter"), size: 2, hasCustomName: true, ownerId: 0 });
        let eid = self.players[idx].eid;
        with_player(world, eid, |_w, p| {
            p.open_menu = Some(PlayerMenu::new(MenuKind::Stonecutter(pos.0, pos.1, pos.2)));
        });
        let sp = &mut self.players[idx];
        if sp.open_id == 0 {
            sp.own_synced = sp.menu_synced;
        }
        sp.menu_synced = true;
        sp.open_id = id;
        sp.open_tracked = vec![None; 38];
        self.send_menu_contents(world, idx);
        self.menu_update_listeners(world, idx);
    }

    /// `ServerPlayerEntity.openCraftingTableMenu(x, y, z)`.
    pub(crate) fn open_crafting_table(&mut self, world: &mut World, idx: usize, pos: (i32, i32, i32)) {
        self.rescue_replaced_menu(world, idx);
        self.bp_stat(world, idx, mc_core::bp_ext::stats::CRAFTING_TABLE, 1);
        let tick = self.ticks;
        let sp = &mut self.players[idx];
        // incrementSyncId
        sp.menu_counter = sp.menu_counter % 100 + 1;
        let id = sp.menu_counter;
        self.send(idx, tick, &OpenInventoryMenu { menuId: id, type_: 1, displayName: mc_net::JString::from("Crafting"), size: 9, hasCustomName: true, ownerId: 0 });
        let eid = self.players[idx].eid;
        with_player(world, eid, |_w, p| {
            // (the constructor's onContentsChanged: an empty grid has no result)
            p.open_menu = Some(PlayerMenu::new(MenuKind::CraftingTable(pos.0, pos.1, pos.2)));
        });
        let sp = &mut self.players[idx];
        if sp.open_id == 0 {
            sp.own_synced = sp.menu_synced;
        }
        sp.menu_synced = true;
        sp.open_id = id;
        sp.open_tracked = vec![None; 46];
        // addListener: onMenuChanged (every slot, the cursor), then updateListeners (each slot not yet tracked)
        self.send_menu_contents(world, idx);
        self.menu_update_listeners(world, idx);
    }

    /// `InventoryMenu.isValid(player)` of the open menu, checked every player tick; an invalid menu is closed.
    pub(crate) fn check_open_menu(&self, world: &mut World, p: &MenuViewer) -> bool {
        match p.kind.clone() {
            Some(MenuKind::CraftingTable(x, y, z)) => {
                let (dx, dy, dz) = (p.x - (x as f64 + 0.5), p.y - (y as f64 + 0.5), p.z - (z as f64 + 0.5));
                world.get_block(x, y, z) == 58 && dx * dx + dy * dy + dz * dz <= 64.0
            }
            // TraderMenu.isValid: the villager's customer is the player
            Some(MenuKind::Trade(ctx)) => world.villager_customer(ctx.villager) == Some(p.id),
            // FurnaceBlockEntity.isValid: its block entity is still there, within 8
            Some(MenuKind::Furnace(x, y, z)) => {
                let (dx, dy, dz) = (p.x - (x as f64 + 0.5), p.y - (y as f64 + 0.5), p.z - (z as f64 + 0.5));
                matches!(world.get_block(x, y, z), 61 | 62) && world.has_block_entity_at(x, y, z) && dx * dx + dy * dy + dz * dz <= 64.0
            }
            // DispenserBlockEntity / HopperBlockEntity.isValid: its block entity is still the one there, within 8
            // (an entity replaced by another of the same kind is not told apart: the block must stay)
            Some(MenuKind::Dispenser(x, y, z)) => {
                let (dx, dy, dz) = (p.x - (x as f64 + 0.5), p.y - (y as f64 + 0.5), p.z - (z as f64 + 0.5));
                matches!(world.get_block(x, y, z), 23 | 158) && world.has_block_entity_at(x, y, z) && dx * dx + dy * dy + dz * dz <= 64.0
            }
            // EnchantingTableMenu.isValid: the block is still an enchanting table, within 8
            Some(MenuKind::Enchant(x, y, z)) => {
                let (dx, dy, dz) = (p.x - (x as f64 + 0.5), p.y - (y as f64 + 0.5), p.z - (z as f64 + 0.5));
                world.get_block(x, y, z) == 116 && dx * dx + dy * dy + dz * dz <= 64.0
            }
            // BrewingStandBlockEntity.isValid: its block entity is still there, within 8
            Some(MenuKind::Brewing(x, y, z)) => {
                let (dx, dy, dz) = (p.x - (x as f64 + 0.5), p.y - (y as f64 + 0.5), p.z - (z as f64 + 0.5));
                world.get_block(x, y, z) == 117 && world.has_block_entity_at(x, y, z) && dx * dx + dy * dy + dz * dz <= 64.0
            }
            Some(MenuKind::Hopper(x, y, z)) => {
                let (dx, dy, dz) = (p.x - (x as f64 + 0.5), p.y - (y as f64 + 0.5), p.z - (z as f64 + 0.5));
                world.get_block(x, y, z) == 154 && world.has_block_entity_at(x, y, z) && dx * dx + dy * dy + dz * dz <= 64.0
            }
            // BeaconBlockEntity.isValid: its block entity is still there, within 8
            Some(MenuKind::Beacon(x, y, z)) => {
                let (dx, dy, dz) = (p.x - (x as f64 + 0.5), p.y - (y as f64 + 0.5), p.z - (z as f64 + 0.5));
                world.get_block(x, y, z) == 138 && world.has_block_entity_at(x, y, z) && dx * dx + dy * dy + dz * dz <= 64.0
            }
            // HorseMenu.isValid: the horse is alive and within 8 (a float distance)
            Some(MenuKind::Horse(c)) => match world.entity_map.get(&c.horse) {
                Some(Entity::PathMob(m)) => {
                    let (dx, dy, dz) = ((m.base.x - p.x) as f32, (m.base.y - p.y) as f32, (m.base.z - p.z) as f32);
                    !m.base.removed && m.living.health > 0.0 && mc_core::math_helper::sqrt_f(dx * dx + dy * dy + dz * dz) < 8.0f32
                }
                _ => false,
            },
            // InventoryMinecartEntity.isValid: not removed, within 8 (`squaredDistanceTo(cart)`)
            Some(MenuKind::Cart(id, _)) => match world.entity_map.get(&id) {
                Some(Entity::Minecart(m)) => {
                    let (dx, dy, dz) = (p.x - m.base.x, p.y - m.base.y, p.z - m.base.z);
                    !m.base.removed && dx * dx + dy * dy + dz * dz <= 64.0
                }
                _ => false,
            },
            // CUSTOM-ART: the Easel's menu, while the block is still an easel, within 8
            Some(MenuKind::Easel(x, y, z)) => {
                let (dx, dy, dz) = (p.x - (x as f64 + 0.5), p.y - (y as f64 + 0.5), p.z - (z as f64 + 0.5));
                world.get_block(x, y, z) == mc_core::custom_art::EASEL && dx * dx + dy * dy + dz * dz <= 64.0
            }
            // CUSTOM-ART: the Disc Lathe's menu, while the block is still a lathe, within 8
            Some(MenuKind::DiscLathe(x, y, z)) => {
                let (dx, dy, dz) = (p.x - (x as f64 + 0.5), p.y - (y as f64 + 0.5), p.z - (z as f64 + 0.5));
                world.get_block(x, y, z) == mc_core::custom_art::DISC_LATHE && dx * dx + dy * dy + dz * dz <= 64.0
            }
            // StonecutterMenu.stillValid: the block is still a stonecutter, within 8
            Some(MenuKind::Stonecutter(x, y, z)) => {
                let (dx, dy, dz) = (p.x - (x as f64 + 0.5), p.y - (y as f64 + 0.5), p.z - (z as f64 + 0.5));
                world.get_block(x, y, z) == mc_core::bp_ext::blocks::STONECUTTER && dx * dx + dy * dy + dz * dz <= 64.0
            }
            // AnvilMenu.isValid: the block is still an anvil, within 8
            Some(MenuKind::Anvil(x, y, z)) => {
                let (dx, dy, dz) = (p.x - (x as f64 + 0.5), p.y - (y as f64 + 0.5), p.z - (z as f64 + 0.5));
                world.get_block(x, y, z) == 145 && dx * dx + dy * dy + dz * dz <= 64.0
            }
            // EnderChestInventory.isValid: its block entity is still there, within 8
            Some(MenuKind::EnderChest(x, y, z)) => {
                let (dx, dy, dz) = (p.x - (x as f64 + 0.5), p.y - (y as f64 + 0.5), p.z - (z as f64 + 0.5));
                world.get_block(x, y, z) == 130 && world.has_block_entity_at(x, y, z) && dx * dx + dy * dy + dz * dz <= 64.0
            }
            // ChestBlockEntity.isValid for each chest: its block entity is still the one there, within 8
            Some(MenuKind::Chest(inv)) => inv.parts.iter().all(|&(x, y, z)| {
                let (dx, dy, dz) = (p.x - (x as f64 + 0.5), p.y - (y as f64 + 0.5), p.z - (z as f64 + 0.5));
                matches!(world.get_block(x, y, z), 54 | 146 | 207) && world.has_block_entity_at(x, y, z) && dx * dx + dy * dy + dz * dz <= 64.0
            }),
            _ => true,
        }
    }
}


/// What `check_open_menu` reads of a player: its entity id, position and open menu kind (SRV-TICK-PKG3 finding 8: the tick no longer deep-clones the whole
/// `PlayerEntity`, inventory and all, to ask it).
pub(crate) struct MenuViewer {
    pub id: u64,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub kind: Option<MenuKind>,
}

impl MenuViewer {
    pub(crate) fn of(p: &mc_core::entity::PlayerEntity) -> MenuViewer {
        MenuViewer { id: p.base.id, x: p.base.x, y: p.base.y, z: p.base.z, kind: p.open_menu.as_ref().map(|m| m.kind.clone()) }
    }
}

/// Whether `sent` is what a client of `level` was sent for the server's stack `real` (its stand-in: the same count, the stand-in's id and damage).
fn stands_in(real: &ItemStack, sent: &ItemStack, level: u32) -> bool {
    match mc_core::fallback::item_for(real.id, real.metadata, level) {
        mc_core::fallback::ItemFor::As { id, damage, .. } => sent.id == id && sent.metadata == damage && sent.size == real.size,
        _ => false,
    }
}
