//! The sandbox's player-side state for the GUI: the `PlayerInventory` and the player's own `PlayerMenu` (from mc-core:
//! the menu clicks are the port verified against the original server), the selected hotbar slot, the game mode, and
//! `GameGui`'s tick state (`ticks`, the held item's name timer). There is no player entity: what vanilla drops with
//! `player.dropItem` is queued here and thrown from the camera by the game.

use crate::item_render;
use mc_core::inventory::PlayerInventory;
use mc_core::item::ItemStack;
use mc_core::menu::{Menu, MenuEvent, PlayerMenu};
use mc_core::world::World;
use std::cell::RefCell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::rc::Rc;

/// What using the held item does in the sandbox (the sandbox's placing and tool rules, see `Game::use_item`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Stack {
    Block { id: i32, meta: i32 },
    FlintAndSteel,
    WaterBucket,
    LavaBucket,
}

/// Items that place a block (`ReedItem`, `RedstoneItem`, the repeater and comparator items, ...).
fn placed_block(item: i32) -> Option<i32> {
    Some(match item {
        331 => 55,
        356 => 93,
        404 => 149,
        338 => 83,
        _ => return None,
    })
}

impl Stack {
    /// The sandbox action of a stack, None when the sandbox cannot use it.
    pub fn of(s: &ItemStack) -> Option<Stack> {
        match s.id {
            259 => Some(Stack::FlintAndSteel),
            326 => Some(Stack::WaterBucket),
            327 => Some(Stack::LavaBucket),
            id if id < 256 && World::can_place_id(id) => Some(Stack::Block { id, meta: s.metadata }),
            id => placed_block(id).filter(|&b| World::can_place_id(b)).map(|b| Stack::Block { id: b, meta: 0 }),
        }
    }
}

pub struct SandboxPlayer {
    pub inv: PlayerInventory,
    /// `player.playerMenu`: the 2x2 crafting grid and its result.
    pub menu: PlayerMenu,
    /// `inventory.selectedSlot`.
    pub selected: usize,
    /// `interactionManager.hasCreativeInventory()` (the sandbox starts in creative).
    pub creative: bool,
    /// Stacks `player.dropItem` was called with, in order.
    pub drops: Vec<ItemStack>,
    /// Failures of the ported menu logic (shown by the game).
    pub errors: Vec<String>,
    /// `GameGui.ticks`.
    pub gui_ticks: i32,
    /// `GameGui.itemSelectedTimer` and `selectedItem`.
    pub item_selected_timer: i32,
    pub selected_item: Option<ItemStack>,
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
            inv,
            menu: PlayerMenu::default(),
            selected: 0,
            creative: true,
            drops: Vec::new(),
            errors: Vec::new(),
            gui_ticks: 0,
            item_selected_timer: 0,
            selected_item: None,
        }
    }

    /// `inventory.getSelectedItem()`.
    pub fn selected_stack(&self) -> Option<&ItemStack> {
        self.inv.items[self.selected].as_ref()
    }

    /// What the held item does in the sandbox.
    pub fn current(&self) -> Option<Stack> {
        self.selected_stack().and_then(Stack::of)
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

    /// `GameGui.tick()`: the counter and the held item's name timer.
    pub fn gui_tick(&mut self) {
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

    /// `player.playerMenu.onClickSlot(id, clickData, action, player)` (the ported server-side menu), its drops queued.
    pub fn click_player_menu(&mut self, id: i32, click_data: i32, action: i32) {
        let creative = self.creative;
        let result = catch_unwind(AssertUnwindSafe(|| {
            let mut m = Menu { inv: &mut self.inv, menu: &mut self.menu, creative, events: Vec::new() };
            m.click(id, click_data, action);
            m.events
        }));
        match result {
            Ok(events) => self.take_events(events),
            Err(p) => self.errors.push(panic_text(p)),
        }
    }

    /// `player.closeMenu()` from a menu screen: the client clears its cursor (`setCursorItem(null)`) and the server
    /// closes the player's menu (`PlayerMenu.close`: its cursor and the crafting grid are dropped). In the survival
    /// screen the server's cursor is the client's, so it is dropped; the creative screen's cursor exists only on the
    /// client and is lost.
    pub fn close_menu(&mut self) {
        if self.creative {
            self.inv.cursor = None;
        }
        let creative = self.creative;
        let mut m = Menu { inv: &mut self.inv, menu: &mut self.menu, creative, events: Vec::new() };
        m.close();
        let events = m.events;
        self.take_events(events);
    }

    fn take_events(&mut self, events: Vec<MenuEvent>) {
        for e in events {
            if let MenuEvent::Drop(s) = e {
                self.drops.push(s);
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
