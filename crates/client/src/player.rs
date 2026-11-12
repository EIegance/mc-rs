//! The player-side state for the GUI (named `SandboxPlayer` since the days of the sandbox): the `PlayerInventory` and the player's own
//! `PlayerMenu` (from mc-core: the menu clicks are the port verified against the original server), the selected hotbar slot, the game
//! mode, and `GameGui`'s tick state (`ticks`, the held item's name timer). There is no player entity here: what vanilla drops with
//! `player.dropItem` is queued here (a server game drops nothing of its own).

use crate::item_render;
use mc_core::inventory::PlayerInventory;
use mc_core::item::ItemStack;
use mc_core::menu::{Menu, MenuEvent, MenuKind, PlayerMenu};
use std::cell::RefCell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::rc::Rc;

/// The container menu a block opened (`player.openMenu`): vanilla's server-side `Menu` over the block's inventory. The
/// sandbox keeps the menu's copy of the container's slots in `menu.grid`; `Game` writes them back to the world after a
/// click and reads them again after each tick (what the menu's listeners and `isValid` do over the network).
pub struct OpenContainer {
    pub menu: PlayerMenu,
    /// Clicks changed `menu.grid`: the game stores it into the block (entity) before the next world tick.
    pub dirty: bool,
    /// The screen closed: the game stores the grid a last time and releases the container (`ChestMenu.close`).
    pub closing: bool,
    /// The block entity is gone or the player too far away (`isValid`): the screen closes.
    pub invalid: bool,
    /// A furnace's `(cookTime, burnTime = fuelTime, fuelTime = totalFuelTime)` as the screen's properties.
    pub furnace: (i32, i32, i32),
    /// `getInventoryName()` of the container (a translation key).
    pub name: String,
    /// The horse of a horse menu as it is now (the screen draws it: `HorseScreen.horse`).
    pub preview: Option<Box<mc_core::entity::Entity>>,
    /// A server game: the window id the server gave (`menu.networkId`) and `nextInteractionId`.
    pub network_id: i32,
    pub counter: i16,
    /// The block the container belongs to, when the sorting extension can tell (EXT-SORT-7; a server game only).
    pub at: Option<crate::inv_sort::remember::BlockAt>,
    /// The container's layout is remembered (the sort button shows a dot; read from the file when the window opens, kept by Ctrl+R).
    pub remembered: bool,
}

impl OpenContainer {
    pub fn new(kind: MenuKind, name: &str) -> Self {
        Self { menu: PlayerMenu::new(kind), dirty: false, closing: false, invalid: false, furnace: (0, 0, 0), name: name.to_string(), preview: None, network_id: 0, counter: 0, at: None, remembered: false }
    }
}

/// What the menus ask of the connection in a server game (the game sends it, in order).
#[derive(Clone, Debug)]
pub enum NetOut {
    /// `InventoryMenuClickSlotPacket(window, slot, clickData, action, result, interactionId)`.
    Click { window: i32, slot: i32, click_data: i32, action: i32, item: Option<ItemStack>, id: i16 },
    /// `CloseInventoryMenuPacket(window)`.
    Close(i32),
    /// `MenuClickButtonPacket(window, button)`.
    Button { window: i32, button: i32 },
    /// `CustomPayloadPacket(channel, data)`.
    Payload { channel: &'static str, data: Vec<u8> },
    /// `SignUpdatePacket(x, y, z, lines)`: `SignEditScreen.removed`.
    SignUpdate { x: i32, y: i32, z: i32, lines: [mc_jvm::JString; 4] },
    /// `CreativeMenuSlotPacket(slot, item)` (`addItemToCreativeMenu`; slot -1 throws the stack).
    Creative { slot: i32, item: Option<ItemStack> },
}

pub struct SandboxPlayer {
    /// A server game: the menus' clicks go out as packets (`net_out`), their drops and level costs are the server's.
    pub net: bool,
    pub net_out: Vec<NetOut>,
    /// The creative screen's `CreativeInventoryListener` is on the player's menu.
    pub creative_listening: bool,
    /// `playerMenu.items`: the slots the menu last told its listeners about (45).
    pub creative_tracked: Vec<Option<ItemStack>>,
    /// `playerMenu.nextInteractionId`.
    pub window0_counter: i16,
    pub inv: PlayerInventory,
    /// The container menu the right-clicked block opened, if any.
    pub open: Option<OpenContainer>,
    /// `player.playerMenu`: the 2x2 crafting grid and its result.
    pub menu: PlayerMenu,
    /// `inventory.selectedSlot`.
    pub selected: usize,
    /// `interactionManager.hasCreativeInventory()` (the sandbox starts in creative).
    pub creative: bool,
    /// Stacks `player.dropItem` was called with, in order.
    pub drops: Vec<ItemStack>,
    /// How many times `player.dropItem(stack)` ran since the game last looked: each one counts the local "items dropped" statistic.
    pub stat_drops: i32,
    /// `player.closeMenu()` ran (the Escape / inventory key of a menu screen): it cleared the cursor (`doCloseMenu`) before the screen's
    /// `removed()`, so that one finds nothing to drop. A screen closed any other way (a portal, a new window) still has the cursor.
    pub close_requested: bool,
    /// A menu screen (container, survival or creative inventory) is open: the screens say so on `init` and `removed`.
    pub menu_screen: bool,
    /// `replaced_by_window` already ran the `removed()` of the screen a window replaced: that screen's own `removed` does nothing.
    pub skip_removed: bool,
    /// Failures of the ported menu logic (shown by the game).
    pub errors: Vec<String>,
    /// `GameGui.ticks`.
    pub gui_ticks: i32,
    /// `GameGui.itemSelectedTimer` and `selectedItem`.
    pub item_selected_timer: i32,
    pub selected_item: Option<ItemStack>,
    /// `GameGui.overlayMessage`, `overlayMessageCooldown` and `overlayMessageTinted` (the jukebox's "Now playing").
    pub overlay_message: String,
    pub overlay_cooldown: i32,
    pub overlay_tinted: bool,
    /// `xpLevel` (the enchanting table's level check); the game keeps it equal to its body's.
    pub xp_level: i32,
    /// Levels the menus took (`player.addXp(-cost)`), which the game applies to its body at the next tick.
    pub pending_levels: i32,
    /// What an open trade menu asked of its villager (`TradeUpdate`, `Trade`, `TradeClosed`), for the game to apply.
    pub trade_events: Vec<MenuEvent>,
    /// The anvils whose result slot was taken from (`AnvilUsed`): the game wears them (`World.anvil_used`).
    pub anvil_used: Vec<(i32, i32, i32)>,
    /// What the beacon screen's Done button sent (`MC|Beacon`, after the payment was taken): the beacon's block and its
    /// chosen primary and secondary effects, for the game to set (`beacon_choose`).
    pub beacon_choices: Vec<(i32, i32, i32, i32, i32)>,
    /// `getStatusEffects()` of the body (id, amplifier, duration), in the order of the effect map: the inventory screens list them.
    pub effects: Vec<(i32, i32, i32, bool)>,
    /// The server's enchanting-rework Config (`MCRS|Ench`, ENCH-6); `None` = vanilla behaviour everywhere (always so without the extension).
    pub ench_cfg: Option<std::sync::Arc<mc_core::ench_ext::EnchConfig>>,
    /// The inventory sorting executor (EXT-SORT-3, not vanilla; idle and never ticked while the extension is off).
    pub sort: crate::inv_sort::Sorter,
}

pub type SharedPlayer = Rc<RefCell<SandboxPlayer>>;

impl SandboxPlayer {
    /// The sandbox's starting hotbar (TNT, pistons, a redstone block, flint and steel, buckets, sand, stone).
    pub fn new() -> Self {
        let mut inv = PlayerInventory::default();
        let stacks = [(46, 64), (33, 64), (29, 64), (152, 64), (259, 1), (326, 1), (327, 1), (12, 64), (1, 64)];
        for (i, (id, n)) in stacks.into_iter().enumerate() {
            inv.items[i] = Some(ItemStack::new(id, n, 0));
        }
        Self {
            net: false,
            net_out: Vec::new(),
            creative_listening: false,
            creative_tracked: vec![None; 45],
            window0_counter: 0,
            inv,
            open: None,
            menu: PlayerMenu::default(),
            selected: 0,
            creative: true,
            drops: Vec::new(),
            stat_drops: 0,
            close_requested: false,
            menu_screen: false,
            skip_removed: false,
            errors: Vec::new(),
            gui_ticks: 0,
            item_selected_timer: 0,
            selected_item: None,
            overlay_message: String::new(),
            overlay_cooldown: 0,
            overlay_tinted: false,
            xp_level: 0,
            pending_levels: 0,
            trade_events: Vec::new(),
            anvil_used: Vec::new(),
            beacon_choices: Vec::new(),
            effects: Vec::new(),
            ench_cfg: None,
            sort: crate::inv_sort::Sorter::default(),
        }
    }

    /// The rework's check of the open table's option `k` (ENCH-6): its level cost and lapis against what the player has, with the
    /// lapis slot's stack; `None` when the open menu is not the rework's table of an ext-capable client (the vanilla check applies).
    pub fn ench_option(&self, k: usize) -> Option<mc_core::ench_ext::table::OptionCheck> {
        let o = self.open.as_ref()?;
        let e = o.menu.ench_ext.as_ref().filter(|e| e.capable)?;
        let offer = *o.menu.enchant.costs.get(k)?;
        let lapis = o.menu.lapis.as_ref().filter(|s| s.id == 351 && s.metadata == 4).map_or(0, |s| s.size);
        Some(mc_core::ench_ext::table::option_check(&e.cfg, offer, k, self.xp_level, lapis, self.creative))
    }

    /// `inventory.getSelectedItem()`.
    pub fn selected_stack(&self) -> Option<&ItemStack> {
        self.inv.items[self.selected].as_ref()
    }

    pub fn select(&mut self, i: usize) {
        self.selected = i.min(8);
    }

    /// `PlayerInventory.getArmorProtection()` (`ArmorItem.protection` from the tiers' tables).
    pub fn armor_protection(&self) -> i32 {
        const TIERS: [[i32; 4]; 5] = [[1, 3, 2, 1], [2, 5, 4, 1], [2, 6, 5, 2], [3, 8, 6, 3], [2, 5, 3, 1]];
        let mut total = 0;
        for s in self.inv.armor.iter().flatten() {
            if (298..=317).contains(&s.id) {
                let k = (s.id - 298) as usize;
                total += TIERS[k / 4][k % 4];
            }
        }
        total
    }

    /// `GameGui.setOverlayMessage(message, tinted)`: shown for 60 ticks above the hotbar.
    pub fn set_overlay_message(&mut self, message: &str, tinted: bool) {
        self.overlay_message = message.to_string();
        self.overlay_cooldown = 60;
        self.overlay_tinted = tinted;
    }

    /// `GameGui.tick()`: the counter and the held item's name timer.
    pub fn gui_tick(&mut self) {
        if self.overlay_cooldown > 0 {
            self.overlay_cooldown -= 1;
        }
        self.gui_ticks += 1;
        let cur = self.selected_stack().cloned();
        match (&cur, &self.selected_item) {
            (None, _) => self.item_selected_timer = 0,
            (Some(c), Some(p))
                if c.id == p.id
                    && same_tag(c, p)
                    && (c.max_damage() > 0 || c.metadata == p.metadata) =>
            {
                if self.item_selected_timer > 0 {
                    self.item_selected_timer -= 1;
                }
            }
            _ => self.item_selected_timer = 40,
        }
        self.selected_item = cur;
    }

    /// The stack in slot `slot` of the player's menu (0 result, 1-4 grid, 5-8 armour, 9-35 main, 36-44 hotbar).
    pub fn menu_slot(&self, slot: usize) -> Option<&ItemStack> {
        mc_core::menu::slot_of(&self.inv, &self.menu, slot)
    }

    /// The storage of a player-menu slot (for the creative screen, which edits slots directly).
    pub fn menu_slot_mut(&mut self, slot: usize) -> &mut Option<ItemStack> {
        match slot {
            0 => &mut self.menu.result,
            1..=4 => &mut self.menu.grid[slot - 1],
            5..=8 => &mut self.inv.armor[3 - (slot - 5)],
            9..=35 => &mut self.inv.items[slot],
            _ => &mut self.inv.items[slot - 36],
        }
    }

    /// `ClientPlayerInteractionManager.addItemToCreativeMenu(item, slot)` / `dropItemFromCreativeMenu` (slot -1): the packet, in
    /// a server game while the player is in creative mode.
    pub fn creative_send(&mut self, slot: i32, item: Option<ItemStack>) {
        if self.net && self.creative {
            self.net_out.push(NetOut::Creative { slot, item });
        }
    }

    /// `playerMenu.updateListeners()` with the creative screen's listener: every slot of the player's menu that is not what the menu
    /// last told is sent (`onSlotChanged` -> `addItemToCreativeMenu`), and remembered.
    pub fn creative_update_listeners(&mut self) {
        if !self.net || !self.creative_listening {
            return;
        }
        for k in 0..45 {
            let cur = self.menu_slot(k).cloned();
            let same = match (&self.creative_tracked[k], &cur) {
                (None, None) => true,
                (Some(a), Some(b)) => a.size == b.size && a.id == b.id && a.metadata == b.metadata && same_tag(a, b),
                _ => false,
            };
            if !same {
                self.creative_tracked[k] = cur.clone();
                self.creative_send(k as i32, cur);
            }
        }
    }

    /// `playerMenu.addListener(listener)` (the creative screen opens): the listener is told the slots at once.
    pub fn creative_attach(&mut self) {
        self.creative_listening = true;
        self.creative_update_listeners();
    }

    /// `playerMenu.removeListener(listener)` (the creative screen closes).
    pub fn creative_detach(&mut self) {
        self.creative_listening = false;
    }

    /// `player.playerMenu.onClickSlot(id, clickData, action, player)` (the ported server-side menu), its drops queued.
    pub fn click_player_menu(&mut self, id: i32, click_data: i32, action: i32) {
        self.click_player_menu_with(id, click_data, action, true);
    }

    /// [`SandboxPlayer::click_player_menu`]; `send` false is the creative screen's click on its own menu: no
    /// `InventoryMenuClickSlotPacket` (it tells the server with `CreativeMenuSlotPacket`s instead).
    pub fn click_player_menu_with(&mut self, id: i32, click_data: i32, action: i32, send: bool) {
        let creative = self.creative;
        let result = catch_unwind(AssertUnwindSafe(|| {
            let mut m = Menu { inv: &mut self.inv, menu: &mut self.menu, creative, events: Vec::new(), world: None };
            let item = m.click(id, click_data, action);
            (item, m.events)
        }));
        match result {
            Ok((item, events)) => {
                self.take_events(events);
                if self.net && send {
                    // ClientPlayerInteractionManager.clickSlot: `nextInteractionId`, the local click, then the packet with its result
                    self.window0_counter = self.window0_counter.wrapping_add(1);
                    let counter = self.window0_counter;
                    self.net_out.push(NetOut::Click { window: 0, slot: id, click_data, action, item, id: counter });
                }
            }
            Err(p) => self.errors.push(panic_text(p)),
        }
    }

    /// Scripted runs (`resync`): see `Game::script_resync`; the transaction id used.
    pub fn script_resync(&mut self) -> i16 {
        let (window, id) = match self.open.as_mut() {
            Some(o) => {
                o.counter = o.counter.wrapping_add(1);
                (o.network_id, o.counter)
            }
            None => {
                self.window0_counter = self.window0_counter.wrapping_add(1);
                (0, self.window0_counter)
            }
        };
        self.net_out.push(NetOut::Click { window, slot: -1, click_data: 0, action: 0, item: Some(ItemStack::new(1, 1, 0)), id });
        id
    }

    /// `LocalClientPlayerEntity.closeMenu` in a server game: the close packet of the window the player has open (the menu
    /// itself is closed by the screen's `removed`). `doCloseMenu` clears the cursor first: `removed` then has none to drop.
    pub fn net_close(&mut self) {
        self.close_requested = true;
        if self.net {
            let window = self.open.as_ref().map_or(0, |o| o.network_id);
            self.net_out.push(NetOut::Close(window));
        }
    }

    /// `player.closeMenu()` from a menu screen: the client clears its cursor (`setCursorItem(null)`) and the server
    /// closes the player's menu (`PlayerMenu.close`: its cursor and the crafting grid are dropped). In the survival
    /// screen the server's cursor is the client's, so it is dropped; the creative screen's cursor exists only on the
    /// client and is lost. The screen's own `removed()` is this method: the client's `PlayerMenu.close` drops the grid again
    /// (counting the statistic once per stack, the survival screen only: the creative screen's menu has no grid), and a cursor
    /// that `closeMenu` did not clear (a portal, another window) counts one.
    pub fn close_menu(&mut self) {
        let requested = std::mem::take(&mut self.close_requested);
        self.menu_screen = false;
        if std::mem::take(&mut self.skip_removed) {
            return;
        }
        let had_cursor = self.inv.cursor.as_ref().is_some_and(|c| c.size > 0);
        if self.creative {
            self.inv.cursor = None;
        }
        let creative = self.creative;
        let mut m = Menu { inv: &mut self.inv, menu: &mut self.menu, creative, events: Vec::new(), world: None };
        m.close();
        let events = m.events;
        // (the client's `closeMenu` does not run `Menu.close`: what the close drops is the server's)
        let grid = if creative { 0 } else { events.iter().filter(|e| matches!(e, MenuEvent::Drop(_))).count() as i32 - i32::from(had_cursor) };
        let counted = self.stat_drops + i32::from(had_cursor && !requested) + grid.max(0);
        self.take_events(events);
        self.stat_drops = counted;
    }

    /// `handleInventoryMenuSlotContent` (packet 103): window -1 is the cursor; a hotbar slot of window 0 pops when the stack grew; else the
    /// slot of the menu the player has open (`menuId == player.menu.networkId`). With the creative screen on an item tab `player.menu` is
    /// the screen's own menu, so a window 0 slot outside the hotbar is not set.
    pub fn slot_content(&mut self, window: i32, slot: i32, item: Option<ItemStack>) {
        self.sort.observe(crate::inv_sort::Obs::Slot { window, slot });
        if window == -1 {
            self.inv.cursor = item;
        } else if window == 0 && (36..45).contains(&slot) {
            // a bigger stack in the hotbar pops
            let old = self.menu_slot(slot as usize).map(|s| s.size);
            if item.as_ref().is_some_and(|n| old.is_none_or(|o| o < n.size)) {
                self.inv.pop[(slot - 36) as usize] = 5;
            }
            *self.menu_slot_mut(slot as usize) = item;
        } else {
            // (`menuId == player.menu.networkId`: the open container's, else the player's own)
            let hidden = self.creative_listening && crate::creative::tab_hides_player_menu();
            match self.open.as_mut() {
                Some(o) if o.network_id == window && slot >= 0 => {
                    if let Some(dst) = mc_core::menu::slot_of_mut(&mut self.inv, &mut o.menu, slot as usize) {
                        *dst = item;
                    }
                }
                Some(_) => {}
                None if window == 0 && (0..45).contains(&slot) && !hidden => *self.menu_slot_mut(slot as usize) = item,
                None => {}
            }
        }
    }

    /// `handleInventoryMenuContent` (packet 104): the window's every slot. Window 0 sets the player's menu; the open container's id sets
    /// its menu (the container part and the player's slots under it).
    pub fn net_items(&mut self, window: i32, items: Vec<Option<ItemStack>>) {
        self.sort.observe(crate::inv_sort::Obs::Items { window });
        if window == 0 {
            for (i, it) in items.into_iter().enumerate().take(45) {
                *self.menu_slot_mut(i) = it;
            }
        } else if let Some(o) = self.open.as_mut().filter(|o| o.network_id == window) {
            for (i, it) in items.into_iter().enumerate() {
                if let Some(dst) = mc_core::menu::slot_of_mut(&mut self.inv, &mut o.menu, i) {
                    *dst = it;
                }
            }
        }
    }

    /// `handleInventoryMenuConfirm` (packet 106): the executor is told; true when the client must answer (a refused click of the open window
    /// or of window 0 is answered with the same confirmation, accepted: the server is unsynced until then).
    pub fn net_confirm(&mut self, window: i32, id: i16, accepted: bool) -> bool {
        self.sort.observe(crate::inv_sort::Obs::Confirm { window, id, accepted });
        let current = self.open.as_ref().map_or(0, |o| o.network_id);
        !accepted && (window == 0 || window == current)
    }

    /// `handleCloseInventoryMenu` -> `doCloseMenu`: the cursor is gone.
    pub fn net_window_closed(&mut self) {
        self.sort.observe(crate::inv_sort::Obs::Closed);
        self.inv.cursor = None;
    }

    /// The executor's tick (EXT-SORT-3): in the client tick, before the clicks of the tick are sent. Does nothing while no sort runs.
    pub fn sort_tick(&mut self) {
        if !self.sort.busy() {
            return;
        }
        let mut sorter = std::mem::take(&mut self.sort);
        sorter.tick(self);
        self.sort = sorter;
    }

    /// The screen is closing: a sort in progress finishes its current chain first (design 8.4).
    pub fn sort_before_close(&mut self) {
        if !self.sort.busy() {
            return;
        }
        let mut sorter = std::mem::take(&mut self.sort);
        sorter.close_requested(self);
        self.sort = sorter;
    }

    /// `openMenu.onClickSlot(id, clickData, action, player)` of the open container menu (a no-op without one).
    pub fn click_open_menu(&mut self, id: i32, click_data: i32, action: i32) {
        let creative = self.creative;
        let xp = self.xp_level;
        let Some(open) = self.open.as_mut() else { return };
        // (`AnvilMenu.canPickUp` reads the player's level)
        open.menu.anvil.xp_level = xp;
        let inv = &mut self.inv;
        let result = catch_unwind(AssertUnwindSafe(|| {
            let mut m = Menu { inv, menu: &mut open.menu, creative, events: Vec::new(), world: None };
            let item = m.click(id, click_data, action);
            (item, m.events)
        }));
        open.dirty = true;
        match result {
            Ok((item, events)) => {
                open.counter = open.counter.wrapping_add(1);
                let (window, counter) = (open.network_id, open.counter);
                self.take_events(events);
                if self.net {
                    self.net_out.push(NetOut::Click { window, slot: id, click_data, action, item, id: counter });
                }
            }
            Err(p) => self.errors.push(panic_text(p)),
        }
    }

    /// `removed()` of a container screen: the menu's close (the cursor and a crafting table's grid are dropped); the game releases
    /// the container on its next tick. A client counts the cursor's drop only when `closeMenu` did not clear it first, and the
    /// grids of the container menus not at all (`!world.isMultiplayer`).
    pub fn close_open_menu(&mut self) {
        let requested = std::mem::take(&mut self.close_requested);
        self.menu_screen = false;
        if std::mem::take(&mut self.skip_removed) {
            return;
        }
        let creative = self.creative;
        let had_cursor = self.inv.cursor.as_ref().is_some_and(|c| c.size > 0);
        let Some(open) = self.open.as_mut() else { return };
        let mut m = Menu { inv: &mut self.inv, menu: &mut open.menu, creative, events: Vec::new(), world: None };
        m.close();
        let events = m.events;
        open.closing = true;
        open.dirty = true;
        let counted = self.stat_drops + i32::from(had_cursor && !requested);
        self.take_events(events);
        self.stat_drops = counted;
    }

    /// `handleOpenInventoryMenu` while a menu screen is open: `Minecraft.openScreen` runs the old screen's `removed()` (its menu's close,
    /// which drops the cursor stack on the client: a statistic, no item) before the new one shows. The old screen's own `removed` is
    /// then skipped, so the window the packet opened is not closed with it.
    pub fn replaced_by_window(&mut self) {
        self.sort.observe(crate::inv_sort::Obs::Opened);
        if !self.menu_screen {
            return;
        }
        if self.open.as_ref().is_some_and(|o| !o.closing) {
            self.close_open_menu();
        } else {
            self.close_menu();
        }
        self.skip_removed = true;
    }

    /// The stack in slot `slot` of the open container menu.
    pub fn open_slot(&self, slot: usize) -> Option<ItemStack> {
        let o = self.open.as_ref()?;
        mc_core::menu::slot_of(&self.inv, &o.menu, slot).cloned()
    }

    /// DESYNC-7: the server's chosen cut of the open stonecutter (window data 0, `-1` none), sent when it refused or dropped the client's own choice.
    pub fn net_cutter_choice(&mut self, window: i32, value: i32) {
        let (creative, xp) = (self.creative, self.xp_level);
        let Some(open) = self.open.as_mut().filter(|o| o.network_id == window && matches!(o.menu.kind, MenuKind::Stonecutter(..))) else { return };
        if value < 0 {
            open.menu.cutter.selected = -1;
            open.menu.grid[1] = None;
        } else {
            let mut m = Menu { inv: &mut self.inv, menu: &mut open.menu, creative, events: Vec::new(), world: None };
            m.button_click(value, xp);
        }
        open.dirty = true;
    }

    /// `menu.onButtonClick(player, id)` of the open enchanting table (the screen's `clickMenuButton`).
    pub fn click_open_menu_button(&mut self, id: i32) {
        let creative = self.creative;
        let xp = self.xp_level;
        let ench = usize::try_from(id).ok().and_then(|k| self.ench_option(k));
        let Some(open) = self.open.as_mut() else { return };
        if matches!(open.menu.kind, MenuKind::Stonecutter(..)) {
            // `StonecutterMenu.clickMenuButton` on the client (`bp_stonecutter`): the menu chooses the cut at once, so its result shows without waiting
            // for the server; a choice the menu accepts goes to the server (packet 108), which decides what the slot really holds
            let accepted = {
                let mut m = Menu { inv: &mut self.inv, menu: &mut open.menu, creative, events: Vec::new(), world: None };
                m.button_click(id, xp)
            };
            open.dirty = true;
            let window = open.network_id;
            if self.net && accepted {
                self.net_out.push(NetOut::Button { window, button: id });
            }
            return;
        }
        if self.net {
            // EnchantingTableMenu.onButtonClick on a client (`world.isMultiplayer`): the check only, the server enchants
            let cost = open.menu.enchant.costs.get(id as usize).copied().unwrap_or(0);
            if let Some(check) = ench {
                // (the rework: the level cost and the lapis of the option, the same numbers the server checks)
                if cost > 0 && open.menu.grid.first().is_some_and(|g| g.is_some()) && check.ok() {
                    self.net_out.push(NetOut::Button { window: open.network_id, button: id });
                }
                return;
            }
            if cost > 0 && open.menu.grid.first().is_some_and(|g| g.is_some()) && (xp >= cost || creative) {
                self.net_out.push(NetOut::Button { window: open.network_id, button: id });
            }
            return;
        }
        let inv = &mut self.inv;
        let result = catch_unwind(AssertUnwindSafe(|| {
            let mut m = Menu { inv, menu: &mut open.menu, creative, events: Vec::new(), world: None };
            let accepted = m.button_click(id, xp);
            (accepted, m.events)
        }));
        open.dirty = true;
        let window = open.network_id;
        match result {
            Ok((accepted, events)) => {
                self.take_events(events);
                // EnchantingTableScreen.mouseClicked: only a button the menu accepted is sent
                if self.net && accepted {
                    self.net_out.push(NetOut::Button { window, button: id });
                }
            }
            Err(p) => self.errors.push(panic_text(p)),
        }
    }

    /// `MC|ItemName` (the anvil screen's rename field): `handleCustomPayload` cuts the name to its valid characters, ignores one
    /// of more than 30 and gives it to the open anvil menu (`AnvilMenu.setItemName`); the empty name resets the rename. (Vanilla
    /// also runs `setItemName` on the client's own copy of the menu with the uncut text: the sandbox has the one menu.)
    pub fn anvil_item_name(&mut self, name: &str) {
        let creative = self.creative;
        let xp = self.xp_level;
        let Some(open) = self.open.as_mut() else { return };
        if !matches!(open.menu.kind, MenuKind::Anvil(..)) {
            return;
        }
        // (a server game: the raw text goes to the menu and the server, which cuts it itself: `sendRenameUpdates`)
        let name: String = if self.net { name.to_string() } else { name.chars().filter(|&c| c != '\u{a7}' && c >= ' ').collect() };
        if self.net {
            // (`var1.getBytes()`: the JVM's default charset, which the server's `new String(data)` reads back)
            self.net_out.push(NetOut::Payload { channel: "MC|ItemName", data: mc_jvm::JString::to_default_charset(&name) });
        } else if name.encode_utf16().count() > 30 {
            return;
        }
        open.menu.anvil.xp_level = xp;
        let inv = &mut self.inv;
        let result = catch_unwind(AssertUnwindSafe(|| {
            let mut m = Menu { inv, menu: &mut open.menu, creative, events: Vec::new(), world: None };
            m.anvil_set_item_name(&name);
            m.events
        }));
        open.dirty = true;
        match result {
            Ok(events) => self.take_events(events),
            Err(p) => self.errors.push(panic_text(p)),
        }
    }

    /// `MC|Beacon` (the beacon screen's Done button): the payment slot gives one item up, and the game then sets the effects
    /// on the beacon (`BeaconBlockEntity.setPrimaryEffect`, `setSecondaryEffect`).
    pub fn beacon_confirm(&mut self, primary: i32, secondary: i32) {
        let creative = self.creative;
        if self.net {
            // BeaconScreen.buttonClicked: the two effects, the server takes the payment
            let mut data = primary.to_be_bytes().to_vec();
            data.extend_from_slice(&secondary.to_be_bytes());
            self.net_out.push(NetOut::Payload { channel: "MC|Beacon", data });
            return;
        }
        let Some(open) = self.open.as_mut() else { return };
        let MenuKind::Beacon(x, y, z) = open.menu.kind else { return };
        let inv = &mut self.inv;
        let result = catch_unwind(AssertUnwindSafe(|| {
            let mut m = Menu { inv, menu: &mut open.menu, creative, events: Vec::new(), world: None };
            let had = m.beacon_take_payment();
            (had, m.events)
        }));
        open.dirty = true;
        match result {
            Ok((had, events)) => {
                if had {
                    self.beacon_choices.push((x, y, z, primary, secondary));
                }
                self.take_events(events)
            }
            Err(p) => self.errors.push(panic_text(p)),
        }
    }

    /// `MC|TrSel` (the trade screen's page buttons): `TraderMenu.setRecipeIndex(index)` on the open menu.
    pub fn trade_select(&mut self, index: i32) {
        let creative = self.creative;
        if self.net {
            self.net_out.push(NetOut::Payload { channel: "MC|TrSel", data: index.to_be_bytes().to_vec() });
        }
        let Some(open) = self.open.as_mut() else { return };
        let inv = &mut self.inv;
        let result = catch_unwind(AssertUnwindSafe(|| {
            let mut m = Menu { inv, menu: &mut open.menu, creative, events: Vec::new(), world: None };
            m.trade_select(index);
            m.events
        }));
        open.dirty = true;
        match result {
            Ok(events) => self.take_events(events),
            Err(p) => self.errors.push(panic_text(p)),
        }
    }

    fn take_events(&mut self, events: Vec<MenuEvent>) {
        for e in events {
            match e {
                MenuEvent::Drop(s) => {
                    self.stat_drops += 1;
                    self.drops.push(s);
                }
                MenuEvent::TradeUpdate { .. } | MenuEvent::Trade { .. } | MenuEvent::TradeClosed { .. } => self.trade_events.push(e),
                MenuEvent::AnvilUsed { x, y, z } => self.anvil_used.push((x, y, z)),
                MenuEvent::AddLevels(n) => {
                    self.pending_levels += n;
                    self.xp_level = (self.xp_level + n).max(0);
                }
                _ => {}
            }
        }
    }

    /// The hover name of the selected stack (`GameGui`'s tool highlight).
    pub fn selected_name(&self, lang: &crate::lang::Lang) -> Option<String> {
        self.selected_item.as_ref().map(|s| item_render::hover_name(s, lang))
    }
}

impl Default for SandboxPlayer {
    fn default() -> Self {
        Self::new()
    }
}

/// `ItemStack.matchesNbt(a, b)` for the stacks the GUI holds (only enchanted books carry tags).
pub fn same_tag(a: &ItemStack, b: &ItemStack) -> bool {
    match (&a.nbt, &b.nbt) {
        (None, None) => true,
        (Some(_), Some(_)) => item_render::book_enchantment(a) == item_render::book_enchantment(b),
        _ => false,
    }
}

pub fn panic_text(p: Box<dyn std::any::Any + Send>) -> String {
    let s = if let Some(s) = p.downcast_ref::<&str>() {
        s.to_string()
    } else if let Some(s) = p.downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown failure".to_string()
    };
    s.chars().take(160).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A server game: a click runs on the client's own copy of the menu and goes out as a packet with the item it returned and
    /// the next interaction id of that menu; the player's own menu and an open container count separately; the close names the
    /// open window.
    #[test]
    fn clicks_go_out_with_their_interaction_ids() {
        let mut p = SandboxPlayer::new();
        p.creative = false;
        p.net = true;
        p.inv = PlayerInventory::default();
        p.inv.items[0] = Some(ItemStack::new(4, 10, 0));
        p.click_player_menu(36, 0, 0);
        p.click_player_menu(9, 0, 0);
        let mut o = OpenContainer::new(MenuKind::CraftingTable(0, 0, 0), "container.crafting");
        o.network_id = 7;
        p.open = Some(o);
        p.click_open_menu(10, 0, 0);
        p.net_close();
        let out: Vec<String> = p
            .net_out
            .iter()
            .map(|o| match o {
                NetOut::Click { window, slot, action, item, id, .. } => format!("click w{window} s{slot} m{action} #{id} {:?}", item.as_ref().map(|s| (s.id, s.size))),
                NetOut::Close(w) => format!("close w{w}"),
                other => format!("{other:?}"),
            })
            .collect();
        // (`onClickSlot` returns the stack of the clicked slot as it was: what the packet carries)
        assert_eq!(out, ["click w0 s36 m0 #1 Some((4, 10))", "click w0 s9 m0 #2 None", "click w7 s10 m0 #1 Some((4, 10))", "close w7"]);
        // the local copy did what the clicks do: the stack went to slot 9, and the click in the open window picked it up again
        assert_eq!(p.inv.cursor.as_ref().map(|s| s.size), Some(10));
    }

    /// A server game's enchanting table menu does not work out the costs itself (the server sends them).
    #[test]
    fn a_client_menu_leaves_the_enchanting_costs_to_the_server() {
        let mut p = SandboxPlayer::new();
        p.creative = false;
        p.net = true;
        p.inv = PlayerInventory::default();
        p.inv.items[0] = Some(ItemStack::new(276, 1, 0));
        let mut o = OpenContainer::new(MenuKind::Enchant(0, 0, 0), "container.enchant");
        o.menu.client = true;
        p.open = Some(o);
        // shift click the sword (hotbar slot 0, slot 28 of the window) into the table: no costs of its own
        p.click_open_menu(28, 0, 1);
        assert!(p.open.as_ref().unwrap().menu.grid[0].is_some());
        assert_eq!(p.open.as_ref().unwrap().menu.enchant.costs, [0, 0, 0]);
        // the server's costs arrive: a button the check accepts goes out, one it refuses does not
        p.open.as_mut().unwrap().menu.enchant.costs = [5, 0, 0];
        p.xp_level = 6;
        p.click_open_menu_button(0);
        p.click_open_menu_button(1);
        let buttons: Vec<i32> = p.net_out.iter().filter_map(|o| if let NetOut::Button { button, .. } = o { Some(*button) } else { None }).collect();
        assert_eq!(buttons, [0]);
    }

    /// `AnvilScreen.sendRenameUpdates`: `MC|ItemName` carries `text.getBytes()`, the JVM's default charset (windows-1252 on Windows),
    /// which the server's `new String(data)` reads back; UTF-8 bytes for "Cafe" with an accent came out as two characters.
    #[test]
    fn the_rename_payload_is_the_default_charset_of_the_text() {
        let mut p = SandboxPlayer::new();
        p.net = true;
        p.open = Some(OpenContainer::new(MenuKind::Anvil(0, 0, 0), "container.repair"));
        p.anvil_item_name("Caf\u{e9}");
        let data = match p.net_out.last() {
            Some(NetOut::Payload { channel: "MC|ItemName", data }) => data.clone(),
            other => panic!("{other:?}"),
        };
        let back = mc_jvm::JString::from_default_charset(&data);
        assert_eq!(back.to_string_lossy(), "Caf\u{e9}");
    }

    /// An enchanting table menu: a sword shift-clicked into the slot gets costs, a button click enchants it and takes the
    /// levels (applied to the body by the game later), the costs are gone afterwards.
    #[test]
    fn enchanting_table_menu_button() {
        let mut p = SandboxPlayer::new();
        p.creative = false;
        p.xp_level = 30;
        p.inv.items[0] = Some(ItemStack::new(276, 1, 0));
        let mut o = OpenContainer::new(MenuKind::Enchant(0, 0, 0), "container.enchant");
        o.menu.enchant.random = Some(mc_jvm::JavaRandom::new(5));
        o.menu.enchant.bookshelves = 15;
        p.open = Some(o);
        p.click_open_menu(28, 0, 1);
        let costs = p.open.as_ref().unwrap().menu.enchant.costs;
        assert!(costs[0] > 0 && costs[2] >= 30, "{costs:?}");
        assert_eq!(p.open_slot(0).map(|s| s.id), Some(276));
        p.click_open_menu_button(1);
        assert!(p.open_slot(0).unwrap().nbt.as_ref().is_some_and(|t| t.contains("ench")));
        assert_eq!(p.xp_level, 30 - costs[1]);
        assert_eq!(p.pending_levels, -costs[1]);
        assert_eq!(p.open.as_ref().unwrap().menu.enchant.costs, [0, 0, 0]);
        assert!(p.errors.is_empty(), "{:?}", p.errors);
    }

    /// `bp_stonecutter`: a client of a server predicts the chosen cut at once (the result slot shows it) and sends the choice (packet 108) only when the menu
    /// accepted it; a click that takes the result runs the same menu code, so the prediction equals the server's.
    #[test]
    fn the_stonecutter_menu_predicts_the_cut_sends_the_choice_and_takes_the_result() {
        let mut p = SandboxPlayer::new();
        p.creative = false;
        p.net = true;
        let mut o = OpenContainer::new(MenuKind::Stonecutter(0, 0, 0), "Stonecutter");
        o.network_id = 3;
        o.menu.grid[0] = Some(ItemStack::new(1, 4, 0));
        p.open = Some(o);
        let buttons = |p: &SandboxPlayer| -> Vec<i32> { p.net_out.iter().filter_map(|o| if let NetOut::Button { button, .. } = o { Some(*button) } else { None }).collect() };
        p.click_open_menu_button(0);
        assert_eq!(p.open_slot(1).map(|s| (s.id, s.size, s.metadata)), Some((44, 2, 0)), "stone -> 2 slabs, shown before the server answers");
        p.click_open_menu_button(9);
        p.click_open_menu_button(-1);
        assert_eq!(buttons(&p), [0], "a cut that is not in the list is not sent");
        assert_eq!(p.open_slot(1).map(|s| s.size), Some(2));
        // taking the result (menu slot 1) is the menu's click: 1 stone paid, the cursor holds the slabs
        p.click_open_menu(1, 0, 0);
        assert_eq!(p.inv.cursor.as_ref().map(|c| (c.id, c.size)), Some((44, 2)));
        assert_eq!(p.open_slot(0).map(|s| s.size), Some(3));
        assert_eq!(p.open_slot(1).map(|s| (s.id, s.size)), Some((44, 2)));
        assert!(p.errors.is_empty(), "{:?}", p.errors);
    }

    /// DESYNC-7: the server answers a dropped choice with its own (menu data 0): the client's lit button and result follow it, `-1` is none.
    #[test]
    fn the_servers_chosen_cut_replaces_the_clients_own() {
        let mut p = SandboxPlayer::new();
        p.creative = false;
        p.net = true;
        let mut o = OpenContainer::new(MenuKind::Stonecutter(0, 0, 0), "Stonecutter");
        o.network_id = 3;
        o.menu.grid[0] = Some(ItemStack::new(1, 4, 0));
        p.open = Some(o);
        p.click_open_menu_button(0);
        assert_eq!(p.open.as_ref().unwrap().menu.cutter.selected, 0);
        // another window's data and a stray index change nothing
        p.net_cutter_choice(9, -1);
        p.net_cutter_choice(3, 99);
        assert_eq!(p.open.as_ref().unwrap().menu.cutter.selected, 0);
        p.net_cutter_choice(3, -1);
        assert_eq!(p.open.as_ref().unwrap().menu.cutter.selected, -1);
        assert!(p.open_slot(1).is_none(), "no cut chosen, no result");
        p.net_cutter_choice(3, 0);
        assert_eq!(p.open_slot(1).map(|s| (s.id, s.size)), Some((44, 2)));
    }

    /// `bp_stonecutter`: a shift-click on a cuttable stack of the player's inventory moves it into the input slot on the client too (prediction), from the
    /// hotbar and from the main slots; a stack with no cuts stays on the inventory side.
    #[test]
    fn shift_clicking_inventory_stacks_into_the_stonecutter_input() {
        let mut p = SandboxPlayer::new();
        p.creative = false;
        p.net = true;
        let mut o = OpenContainer::new(MenuKind::Stonecutter(0, 0, 0), "Stonecutter");
        o.network_id = 3;
        p.open = Some(o);
        p.inv.items[0] = Some(ItemStack::new(1, 12, 0));
        p.inv.items[9] = Some(ItemStack::new(4, 5, 0));
        p.inv.items[1] = Some(ItemStack::new(5, 5, 0));
        // hotbar slot 0 is menu slot 29
        p.click_open_menu(29, 0, 1);
        assert_eq!(p.open_slot(0).map(|s| (s.id, s.size)), Some((1, 12)));
        assert!(p.inv.items[0].is_none());
        // a main slot (inventory slot 9 = menu slot 2) with other cobblestone: the input holds stone, so the cobblestone stays where it moves to (the hotbar)
        p.click_open_menu(2, 0, 1);
        assert_eq!(p.open_slot(0).map(|s| (s.id, s.size)), Some((1, 12)));
        assert_eq!(p.inv.items.iter().flatten().filter(|s| s.id == 4).map(|s| s.size).sum::<i32>(), 5);
        // planks have no cuts: they move along the inventory, not into the input
        p.click_open_menu(30, 0, 1);
        assert_eq!(p.open_slot(0).map(|s| s.id), Some(1));
        assert!(p.errors.is_empty(), "{:?}", p.errors);
    }

    /// `player.dropItem(stack)` of a click outside the menu runs on the client too: the "items dropped" statistic counts it.
    #[test]
    fn a_click_outside_the_menu_counts_a_drop() {
        let mut p = SandboxPlayer::new();
        p.creative = false;
        p.inv.items[0] = Some(ItemStack::new(5, 4, 0));
        p.open = Some(OpenContainer::new(MenuKind::CraftingTable(0, 0, 0), "container.crafting"));
        p.click_open_menu(37, 0, 0);
        assert_eq!(p.stat_drops, 0);
        // a left click outside the window (-999) throws the whole cursor stack
        p.click_open_menu(-999, 0, 0);
        assert_eq!(p.stat_drops, 1);
        assert_eq!(p.drops.iter().map(|s| s.size).sum::<i32>(), 4);
    }

    /// The player's own menu closed with a stack on the cursor: nothing is counted (`closeMenu` cleared the cursor before `removed()`).
    #[test]
    fn closing_the_inventory_with_a_cursor_stack_counts_no_drop() {
        let mut p = SandboxPlayer::new();
        p.creative = false;
        p.inv.items[0] = Some(ItemStack::new(5, 4, 0));
        // the first hotbar slot of the player's menu is slot 36: pick the stack up
        p.click_player_menu(36, 0, 0);
        assert!(p.inv.cursor.is_some());
        p.net_close();
        p.close_menu();
        assert_eq!(p.stat_drops, 0);
        assert_eq!(p.drops.iter().map(|s| s.size).sum::<i32>(), 4, "the close still drops it for the sandbox's own accounting");
    }

    /// Packet 103 for window 0 while the creative screen shows an item tab: the hotbar slots are set, the others are not (`var3`).
    #[test]
    fn creative_item_tabs_ignore_window_zero_slots_outside_the_hotbar() {
        let mut p = SandboxPlayer::new();
        p.creative = true;
        p.creative_listening = true;
        crate::creative::set_selected_tab(0);
        p.slot_content(0, 10, Some(ItemStack::new(5, 3, 0)));
        assert!(p.menu_slot(10).is_none(), "an item tab ignores it");
        p.slot_content(0, 40, Some(ItemStack::new(5, 3, 0)));
        assert_eq!(p.menu_slot(40).map(|s| s.size), Some(3), "the hotbar is set");
        crate::creative::set_selected_tab(11);
        p.slot_content(0, 10, Some(ItemStack::new(5, 3, 0)));
        assert_eq!(p.menu_slot(10).map(|s| s.size), Some(3), "the inventory tab takes it");
        crate::creative::set_selected_tab(0);
        p.creative_listening = false;
        p.slot_content(0, 11, Some(ItemStack::new(5, 2, 0)));
        assert_eq!(p.menu_slot(11).map(|s| s.size), Some(2), "without the creative screen it is set");
    }

    /// A screen that closes without `closeMenu` (a portal, a new window) still has the cursor: `Container.onContainerClosed` ->
    /// `dropItem` counts the statistic once (the client player's `spawnItem` does nothing: no item, `drops` is only the sandbox's own).
    /// The survival inventory's `PlayerMenu.close` counts each crafting grid stack as well; the creative screen's menu has no grid.
    #[test]
    fn a_screen_closed_without_close_menu_counts_the_cursor_drop() {
        let mut p = SandboxPlayer::new();
        p.creative = false;
        p.inv.items[0] = Some(ItemStack::new(5, 4, 0));
        p.inv.items[1] = Some(ItemStack::new(4, 2, 0));
        p.click_player_menu(36, 0, 0);
        p.click_player_menu(1, 1, 0); // one plank into the grid
        p.click_player_menu(37, 0, 0); // swap: the cobblestone is on the cursor, the planks stay
        assert!(p.inv.cursor.is_some());
        p.close_menu();
        assert_eq!(p.stat_drops, 2, "the cursor and the one grid stack");
        assert!(p.inv.cursor.is_none());
        // Escape on the same state counts the grid stack only
        let mut q = SandboxPlayer::new();
        q.creative = false;
        q.inv.items[0] = Some(ItemStack::new(5, 4, 0));
        q.click_player_menu(36, 0, 0);
        q.click_player_menu(1, 1, 0);
        q.net_close();
        q.close_menu();
        assert_eq!(q.stat_drops, 1, "the grid stack only");
        // a creative screen: the cursor only
        let mut c = SandboxPlayer::new();
        c.inv.cursor = Some(ItemStack::new(5, 4, 0));
        c.close_menu();
        assert_eq!(c.stat_drops, 1);
    }

    /// `handleOpenInventoryMenu` over an open menu screen: the old screen's `removed()` runs first (the statistic), its own call is skipped.
    #[test]
    fn a_window_over_a_menu_screen_closes_the_old_one_once() {
        let mut p = SandboxPlayer::new();
        p.creative = false;
        p.open = Some(OpenContainer::new(MenuKind::CraftingTable(0, 0, 0), "container.crafting"));
        p.menu_screen = true;
        p.inv.cursor = Some(ItemStack::new(5, 4, 0));
        p.replaced_by_window();
        assert_eq!(p.stat_drops, 1);
        assert!(p.inv.cursor.is_none());
        p.open = Some(OpenContainer::new(MenuKind::CraftingTable(0, 0, 0), "container.crafting"));
        p.close_open_menu(); // the old screen's removed(): nothing
        assert_eq!(p.stat_drops, 1);
        assert!(!p.open.as_ref().unwrap().closing, "the new window stays open");
        // without a menu screen nothing happens
        let mut q = SandboxPlayer::new();
        q.inv.cursor = Some(ItemStack::new(5, 4, 0));
        q.replaced_by_window();
        assert_eq!((q.stat_drops, q.inv.cursor.is_some()), (0, true));
    }

    /// A crafting table menu: clicks move stacks between the hotbar and the 3x3 grid (the table menu's slot ids), the
    /// result follows the grid, and closing drops the cursor stack and what is left in the grid.
    #[test]
    fn crafting_table_menu_clicks_and_close() {
        let mut p = SandboxPlayer::new();
        p.creative = false;
        p.inv.items[0] = Some(ItemStack::new(5, 4, 0)); // planks
        p.open = Some(OpenContainer::new(MenuKind::CraftingTable(0, 0, 0), "container.crafting"));
        // pick the planks up from the first hotbar slot (id 37), put one into grid slot 1 and one below it (slot 4)
        p.click_open_menu(37, 0, 0);
        p.click_open_menu(1, 1, 0);
        // one plank alone: a wooden button
        assert_eq!(p.open_slot(0).map(|s| s.id), Some(143));
        p.click_open_menu(4, 1, 0);
        assert_eq!(p.open_slot(1).map(|s| (s.id, s.size)), Some((5, 1)));
        assert_eq!(p.open_slot(4).map(|s| (s.id, s.size)), Some((5, 1)));
        // planks over planks: 4 sticks
        assert_eq!(p.open_slot(0).map(|s| (s.id, s.size)), Some((280, 4)));
        p.net_close();
        p.close_open_menu();
        // the cursor's 2 planks and the grid's 2 are dropped
        assert_eq!(p.drops.iter().map(|s| s.size).sum::<i32>(), 4);
        // (the client's closeMenu runs no Menu.close: the drops of the close are not counted in the "items dropped" statistic)
        assert_eq!(p.stat_drops, 0);
        assert!(p.open.as_ref().unwrap().closing);
        assert!(p.errors.is_empty(), "{:?}", p.errors);
    }
}
