//! The container screens a right-clicked block opens in the sandbox: `CraftingTableScreen`, `ChestScreen`,
//! `FurnaceScreen`, `DispenserScreen`, `HopperScreen` and `EnchantingTableScreen`, over the open container menu of `SandboxPlayer` (mc-core's
//! `PlayerMenu` of that kind: the clicks are its verified `onClickSlot`). `ContainerScreen` is the shared screen
//! object (the `InventoryMenuScreen` subclass); each module holds one screen's slot positions (the menu's
//! constructor), background and labels.

pub mod anvil;
pub mod art_panel;
pub mod beacon;
pub mod brewing_stand;
pub mod chest;
pub mod crafting_table;
pub mod disc_lathe;
pub mod easel;
pub mod dispenser;
pub mod enchanting_table;
pub mod furnace;
pub mod hopper;
pub mod horse;
pub mod ledger_guards;
pub mod stonecutter;
pub mod trade;
pub mod trade_vox;

use crate::container::{Container, ContainerState};
use crate::player::SharedPlayer;
use crate::screen::{render_background, Action, Screen};
use crate::Ctx;
use mc_core::item::ItemStack;
use mc_core::menu::MenuKind;

/// Which screen (and layout) a menu kind uses.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    CraftingTable,
    Chest { rows: usize },
    Furnace,
    Dispenser,
    Hopper,
    Enchant,
    /// `BrewingStandScreen` over `BrewingStandMenu`.
    Brewing,
    /// `VillagerScreen` over `TraderMenu`.
    Trade,
    /// VOX: the 1.14 style trading screen of the Balanced Villager Overhaul (a client the server said Hello to; `trade_vox`).
    TradeVox,
    /// `HorseScreen` over `HorseMenu`: a donkey's or mule's chest, a horse's armour slot.
    Horse { chest: bool, armor: bool },
    /// `AnvilScreen` over `AnvilMenu`.
    Anvil,
    /// `BeaconScreen` over `BeaconMenu` (230 x 219).
    Beacon,
    /// `StonecutterScreen` over `StonecutterMenu` (`bp_stonecutter`).
    Stonecutter,
    /// CUSTOM-ART: the Disc Lathe (window type 14).
    DiscLathe,
    /// CUSTOM-ART: the Easel (window type 13).
    Easel,
}

impl Kind {
    pub fn of(menu: &MenuKind) -> Kind {
        match menu {
            MenuKind::Player => panic!("the player's own menu has its own screen"),
            MenuKind::CraftingTable(..) => Kind::CraftingTable,
            MenuKind::Chest(inv) => Kind::Chest { rows: inv.size / 9 },
            MenuKind::Furnace(..) => Kind::Furnace,
            MenuKind::Dispenser(..) => Kind::Dispenser,
            MenuKind::Hopper(..) => Kind::Hopper,
            MenuKind::Trade(_) => Kind::Trade,
            MenuKind::Enchant(..) => Kind::Enchant,
            MenuKind::Brewing(..) => Kind::Brewing,
            MenuKind::EnderChest(..) => Kind::Chest { rows: 3 },
            MenuKind::Anvil(..) => Kind::Anvil,
            MenuKind::Beacon(..) => Kind::Beacon,
            MenuKind::Stonecutter(..) => Kind::Stonecutter,
            MenuKind::DiscLathe(..) => Kind::DiscLathe,
            MenuKind::Easel(..) => Kind::Easel,
            MenuKind::Horse(c) => Kind::Horse { chest: c.size > 2, armor: c.armor },
            MenuKind::Cart(_, true) => Kind::Hopper,
            MenuKind::Cart(_, false) => Kind::Chest { rows: 3 },
        }
    }

    /// `backgroundWidth`.
    pub fn background_width(self) -> i32 {
        match self {
            Kind::Beacon => beacon::BACKGROUND_WIDTH,
            Kind::Easel => easel::WIDTH,
            Kind::DiscLathe => disc_lathe::WIDTH,
            Kind::TradeVox => trade_vox::WIDTH,
            _ => 176,
        }
    }

    /// `backgroundHeight`.
    pub fn background_height(self) -> i32 {
        match self {
            Kind::Chest { rows } => chest::background_height(rows),
            Kind::Hopper => hopper::BACKGROUND_HEIGHT,
            Kind::Beacon => beacon::BACKGROUND_HEIGHT,
            Kind::Easel => easel::HEIGHT,
            Kind::DiscLathe => disc_lathe::HEIGHT,
            Kind::TradeVox => trade_vox::HEIGHT,
            _ => 166,
        }
    }

    /// The position of menu slot `i` (`slot.x`, `slot.y`).
    pub fn slot_pos(self, i: usize) -> (i32, i32) {
        match self {
            Kind::CraftingTable => crafting_table::slot_pos(i),
            Kind::Chest { rows } => chest::slot_pos(rows, i),
            Kind::Furnace => furnace::slot_pos(i),
            Kind::Dispenser => dispenser::slot_pos(i),
            Kind::Hopper => hopper::slot_pos(i),
            Kind::Enchant => enchanting_table::slot_pos(i),
            Kind::Brewing => brewing_stand::slot_pos(i),
            Kind::Trade => trade::slot_pos(i),
            Kind::TradeVox => trade_vox::slot_pos(i),
            Kind::Horse { chest, .. } => horse::slot_pos(chest, i),
            Kind::Anvil => anvil::slot_pos(i),
            Kind::Beacon => beacon::slot_pos(i),
            Kind::Stonecutter => stonecutter::slot_pos(i),
            Kind::DiscLathe => disc_lathe::slot_pos(i),
            Kind::Easel => easel::slot_pos(i),
        }
    }

    /// The number of slots of the menu.
    pub fn slot_count(self) -> usize {
        match self {
            Kind::CraftingTable => 46,
            Kind::Chest { rows } => rows * 9 + 36,
            Kind::Furnace => 3 + 36,
            Kind::Dispenser => 9 + 36,
            Kind::Hopper => 5 + 36,
            Kind::Enchant => 1 + 36,
            Kind::Brewing => 4 + 36,
            Kind::Trade | Kind::TradeVox => 3 + 36,
            Kind::Horse { chest, .. } => horse::horse_slots(chest) + 36,
            Kind::Anvil => 3 + 36,
            Kind::Beacon => 1 + 36,
            Kind::Stonecutter | Kind::DiscLathe => 2 + 36,
            Kind::Easel => 3 + 36,
        }
    }

    /// The first slot of the player's 27 main slots.
    fn main_start(self) -> usize {
        self.slot_count() - 36
    }

    /// Which inventory a slot belongs to (`slot.inventory`): a crafting table's result, its grid, the container, the
    /// player's.
    pub fn slot_inventory(self, i: usize) -> u8 {
        match self {
            Kind::CraftingTable => match i {
                0 => 0,
                1..=9 => 1,
                _ => 2,
            },
            // the two inputs are the repair inventory, the result its own
            Kind::Anvil => match i {
                0 | 1 => 1,
                2 => 0,
                _ => 2,
            },
            // the input is the cutter's own inventory, the result another
            Kind::Stonecutter => match i {
                0 => 1,
                1 => 0,
                _ => 2,
            },
            _ => u8::from(i >= self.main_start()) + 1,
        }
    }

    /// The slot's `isItemAllowed`: the result slots refuse (`InventorySlot` allows everything else), a brewing stand's
    /// potion slots take potions and glass bottles and its ingredient slot the potion ingredients.
    pub fn slot_allows(self, i: usize, s: &ItemStack) -> bool {
        match self {
            Kind::CraftingTable => i != 0,
            Kind::Furnace | Kind::Trade | Kind::TradeVox | Kind::Anvil => i != 2,
            Kind::Stonecutter => i != 1,
            Kind::DiscLathe if i < 2 => i == 0 && mc_core::custom_art::lathe_accepts(s),
            Kind::Easel if i < 3 => (i == 0 && s.id == mc_core::custom_art::PAINTING_ITEM) || (i == 1 && s.id == mc_core::custom_art::DYE_ITEM),
            Kind::Beacon if i == 0 => beacon::payment_allowed(s.id),
            Kind::Brewing if i < 3 => s.id == 373 || s.id == 374,
            Kind::Brewing if i == 3 => mc_core::potion::is_potion_ingredient(s.id),
            Kind::Horse { armor, .. } => horse::slot_allows(armor, i, s),
            _ => true,
        }
    }

    /// Whether the screen's overlay draws item icons that the slot tooltip must be drawn over (the stonecutter's cuts, the VOX trade list: playtest 0.7.16, a tooltip under the icons).
    pub fn tooltips_after_overlay(self) -> bool {
        matches!(self, Kind::Stonecutter | Kind::TradeVox)
    }

    /// `slot.isActive()`: a donkey's or mule's armour slot is drawn and clickable but never highlighted.
    pub fn slot_active(self, i: usize) -> bool {
        match self {
            Kind::Horse { armor, .. } => horse::slot_active(armor, i),
            _ => true,
        }
    }
}

/// The player-inventory slots of a menu: 27 main slots from `main_start` at `main_y`, then the hotbar at `hotbar_y`.
pub fn player_part(i: usize, main_start: usize, main_y: i32, hotbar_y: i32) -> (i32, i32) {
    let k = (i - main_start) as i32;
    if k < 27 {
        (8 + k % 9 * 18, main_y + k / 9 * 18)
    } else {
        (8 + (k - 27) * 18, hotbar_y)
    }
}

pub struct ContainerScreen {
    st: ContainerState,
    player: SharedPlayer,
    kind: Kind,
    phrases: enchanting_table::Phrases,
    /// The enchanting screen's book animation.
    book: enchanting_table::BookState,
    /// The trade screen's page and buttons.
    trade: trade::State,
    /// VOX: the 1.14 style trading screen's tab, list position and scrollbar.
    vox: trade_vox::State,
    /// The anvil screen's rename field (made by `init`).
    anvil: Option<anvil::State>,
    /// The beacon screen's buttons and its copy of the beacon.
    beacon: Option<beacon::State>,
    /// The stonecutter screen's list position and scroller.
    cutter: stonecutter::State,
    /// The Disc Lathe screen's title field and buttons (made by `init`).
    lathe: Option<disc_lathe::State>,
    /// The Easel screen's title field, buttons and preview bookkeeping (made by `init`).
    easel: Option<easel::State>,
    /// The enchanting rework's table of an ext-capable client: a second container slot (the lapis, menu slot 37) and the 1.8-style layout.
    lapis: bool,
}

/// A trader's menu shows the modern layout when the server said Hello to this client (the Villager Overhaul is on), else the vanilla 1.6.4 merchant screen.
pub fn trade_kind(kind: Kind, overhaul: bool) -> Kind {
    if kind == Kind::Trade && overhaul {
        Kind::TradeVox
    } else {
        kind
    }
}

impl ContainerScreen {
    /// The screen of the player's open container menu.
    pub fn new(player: SharedPlayer) -> Self {
        let kind = Kind::of(&player.borrow().open.as_ref().expect("an open container menu").menu.kind);
        // VOX: a server that said Hello has the 1.14 style trading screen
        let kind = trade_kind(kind, crate::vox_ui::active());
        let mut st = ContainerState::new();
        st.background_width = kind.background_width();
        st.background_height = kind.background_height();
        // (a trade menu opens on its first offer; the demo may select another before the screen shows)
        let page = match &player.borrow().open.as_ref().map(|o| &o.menu.kind) {
            Some(MenuKind::Trade(ctx)) => ctx.offer_index,
            _ => 0,
        };
        let lapis = kind == Kind::Enchant && player.borrow().open.as_ref().is_some_and(|o| o.menu.lapis_slot());
        Self { st, player, kind, phrases: enchanting_table::Phrases::new(), book: enchanting_table::BookState::new(), trade: trade::State { page, ..Default::default() }, vox: Default::default(), anvil: None, beacon: None, cutter: Default::default(), lathe: None, easel: None, lapis }
    }

    /// VOX-UI menu scenes: the trade screen opens on this tab (`needs`, `village`; anything else: the trades).
    pub fn scene_vox_tab(&mut self, tab: &str) {
        self.vox.tab = match tab {
            "needs" => trade_vox::Tab::Needs,
            "village" => trade_vox::Tab::Village,
            _ => trade_vox::Tab::Trades,
        };
    }

    /// `getInventoryName()` of the container, translated.
    fn title(&self, ctx: &Ctx) -> String {
        let name = self.player.borrow().open.as_ref().map(|o| o.name.clone()).unwrap_or_default();
        ctx.lang.translate(&name)
    }

    /// The anvil menu's listener (`onSlotChanged` for the first slot).
    fn poll_listener(&mut self, ctx: &mut Ctx) {
        if let Some(a) = self.anvil.as_mut() {
            a.poll(ctx, &self.player);
        }
        if let Some(l) = self.lathe.as_mut() {
            l.poll(ctx, &self.player);
        }
        if let Some(e) = self.easel.as_mut() {
            e.poll(ctx, &self.player);
        }
    }

    fn invalid(&self) -> bool {
        self.player.borrow().open.as_ref().is_none_or(|o| o.invalid)
    }
}

impl Container for ContainerScreen {
    fn st(&mut self) -> &mut ContainerState {
        &mut self.st
    }
    fn st_ref(&self) -> &ContainerState {
        &self.st
    }
    fn player(&self) -> SharedPlayer {
        self.player.clone()
    }
    fn slot_count(&self) -> usize {
        self.kind.slot_count() + usize::from(self.lapis)
    }
    fn slot_pos(&self, i: usize) -> (i32, i32) {
        if self.lapis {
            return enchanting_table::slot_pos_lapis(i);
        }
        self.kind.slot_pos(i)
    }
    fn slot_item(&self, i: usize) -> Option<ItemStack> {
        self.player.borrow().open_slot(i)
    }
    fn slot_index(&self, i: usize) -> i32 {
        i as i32
    }
    fn slot_allows(&self, i: usize, s: &ItemStack) -> bool {
        // HorseMenu's saddle slot: `&& !this.hasItem()`
        if matches!(self.kind, Kind::Horse { .. }) && i == 0 && self.slot_item(0).is_some() {
            return false;
        }
        // the rework's lapis slot takes lapis lazuli only
        if self.lapis && i == enchanting_table::LAPIS_SLOT {
            return enchanting_table::is_lapis(s);
        }
        self.kind.slot_allows(i, s)
    }
    fn slot_active(&self, i: usize) -> bool {
        self.kind.slot_active(i)
    }
    /// The stonecutter's overlay draws the cuts' icons: the slot tooltip comes after them.
    fn tooltips_after_overlay(&self) -> bool {
        self.kind.tooltips_after_overlay()
    }
    /// `PaymentSlot.getMaxStackSize()`: 1.
    fn slot_max_stack(&self, i: usize) -> i32 {
        if (self.kind == Kind::Beacon || self.kind == Kind::DiscLathe) && i == 0 {
            1
        } else {
            64
        }
    }
    /// `CraftingTableMenu.canRemoveForPickupAll`: not from the result.
    fn menu_can_remove_for_pickup_all(&self, i: usize) -> bool {
        !(self.kind == Kind::CraftingTable && i == 0)
    }
    fn same_inventory(&self, a: usize, b: usize) -> bool {
        // (the lapis slot, after the hotbar, belongs to the table's container with the item slot)
        let inv = |i: usize| if self.lapis && i == enchanting_table::LAPIS_SLOT { self.kind.slot_inventory(0) } else { self.kind.slot_inventory(i) };
        inv(a) == inv(b)
    }

    fn click_slot(&mut self, slot: Option<usize>, id: i32, click_data: i32, action: i32) {
        let id = slot.map_or(id, |s| self.slot_index(s));
        self.player.borrow_mut().click_open_menu(id, click_data, action);
    }

    fn render_menu_background(&mut self, ctx: &mut Ctx, delta: f32, mouse_x: i32, mouse_y: i32) {
        match self.kind {
            Kind::CraftingTable => crafting_table::render_background(ctx, &self.st),
            Kind::Chest { rows } => chest::render_background(ctx, &self.st, rows),
            Kind::Furnace => {
                let props = self.player.borrow().open.as_ref().map_or((0, 0, 0), |o| o.furnace);
                furnace::render_background(ctx, &self.st, props)
            }
            Kind::Dispenser => dispenser::render_background(ctx, &self.st),
            Kind::Hopper => hopper::render_background(ctx, &self.st),
            Kind::Enchant => enchanting_table::render_background(ctx, &self.st, &self.player, &mut self.phrases, &self.book, self.lapis, delta, mouse_x, mouse_y),
            // (the brew time is the stand's window property 0, kept in the first of the furnace fields)
            Kind::Brewing => {
                let timer = self.player.borrow().open.as_ref().map_or(0, |o| o.furnace.0);
                brewing_stand::render_background(ctx, &self.st, timer)
            }
            Kind::Trade => trade::render_background(ctx, &self.st, &self.player, &self.trade),
            Kind::TradeVox => trade_vox::render_background(ctx, &self.st, &self.vox, mouse_x, mouse_y),
            Kind::Horse { chest, armor } => {
                horse::render_background(ctx, &self.st, chest, armor);
                let horse = self.player.borrow().open.as_ref().and_then(|o| o.preview.clone());
                if let Some(h) = horse {
                    horse::render_preview(ctx, &self.st, &h, mouse_x, mouse_y);
                }
            }
            Kind::Anvil => anvil::render_background(ctx, &self.st, &self.player),
            Kind::Beacon => beacon::render_background(ctx, &mut self.st),
            Kind::Stonecutter => stonecutter::render_background(ctx, &self.st, &self.player, &self.cutter, mouse_x, mouse_y),
            Kind::DiscLathe => disc_lathe::render_background(ctx, &self.st, self.lathe.as_ref()),
            Kind::Easel => easel::render_background(ctx, &self.st, &self.player),
        }
    }

    fn render_buttons(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32) {
        if self.kind == Kind::Trade {
            trade::render_buttons(ctx, &self.st, &self.trade, mouse_x, mouse_y);
        }
        if let Some(b) = self.beacon.as_mut() {
            beacon::render_buttons(ctx, b, mouse_x, mouse_y);
        }
        if let Some(l) = self.lathe.as_mut() {
            l.render_buttons(ctx, mouse_x, mouse_y);
        }
        if let Some(e) = self.easel.as_mut() {
            e.render_buttons(ctx, mouse_x, mouse_y);
        }
    }

    /// The anvil's result slot of the rework also lists what the take does (design 6.1): grey lines after the item's own.
    fn render_item_tooltip(&mut self, ctx: &mut Ctx, stack: &ItemStack, x: i32, y: i32) {
        let mut lines = crate::container::item_tooltip_lines(ctx, stack);
        if self.kind == Kind::Anvil && self.st.hovered == Some(2) {
            if let Some(panel) = anvil::open_panel(ctx, &self.player) {
                lines.extend(panel.tooltip.iter().map(|l| format!("\u{a7}7{l}")));
            }
        }
        crate::container::render_tooltip(ctx, &mut self.st, &lines, x, y);
    }

    fn render_overlay(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32) {
        // (the rework's table: the hover of an option (its levels and lapis) and of the empty lapis slot; these are the `enchanting_hints`)
        if self.lapis && crate::ext_options::enchanting_hints() {
            let cursor_free = self.cursor().is_none();
            let mut text = None;
            if let Some(k) = enchanting_table::button_at(&self.st, mouse_x, mouse_y) {
                let (cost, check) = {
                    let p = self.player.borrow();
                    (p.open.as_ref().map_or(0, |o| o.menu.enchant.costs[k as usize]), p.ench_option(k as usize))
                };
                if let (true, Some(c)) = (cost > 0, check) {
                    let lapis = crate::item_render::hover_name(&ItemStack::new(351, 1, 4), &ctx.lang);
                    text = Some(enchanting_table::option_tooltip(&c, &lapis));
                }
            } else if cursor_free && self.st.hovered == Some(enchanting_table::LAPIS_SLOT) && self.slot_item(enchanting_table::LAPIS_SLOT).is_none() {
                text = Some(crate::item_render::hover_name(&ItemStack::new(351, 1, 4), &ctx.lang));
            }
            if let Some(t) = text {
                crate::container::render_tooltip(ctx, &mut self.st, &[t], mouse_x, mouse_y);
            }
        }
        if self.kind == Kind::Trade {
            trade::render_overlay(ctx, &mut self.st, &self.player, &self.trade, mouse_x, mouse_y);
        }
        if self.kind == Kind::TradeVox {
            trade_vox::render_overlay(ctx, &mut self.st, &self.player, &self.vox, mouse_x, mouse_y);
        }
        if self.kind == Kind::Stonecutter {
            stonecutter::render_overlay(ctx, &mut self.st, &self.player, &self.cutter, mouse_x, mouse_y);
        }
        // AnvilScreen.render: after the container, lighting off, the rename field
        if let Some(a) = self.anvil.as_mut() {
            unsafe { render_gl::gl::Disable(render_gl::gl::LIGHTING) };
            a.field.render(ctx);
        }
        if let Some(l) = self.lathe.as_mut() {
            unsafe { render_gl::gl::Disable(render_gl::gl::LIGHTING) };
            l.field.render(ctx);
        }
        if let Some(e) = self.easel.as_mut() {
            unsafe { render_gl::gl::Disable(render_gl::gl::LIGHTING) };
            e.field.render(ctx);
        }
    }

    fn render_labels(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32) {
        let title = self.title(ctx);
        match self.kind {
            Kind::CraftingTable => crafting_table::render_labels(ctx, &self.st),
            Kind::Chest { .. } => chest::render_labels(ctx, &self.st, &title),
            Kind::Furnace | Kind::Dispenser | Kind::Brewing => furnace::render_centered_labels(ctx, &self.st, &title),
            Kind::Hopper => hopper::render_labels(ctx, &self.st, &title),
            Kind::Enchant => {
                // a custom name is shown as it is; the default is translated
                let name = self.player.borrow().open.as_ref().map(|o| o.name.clone()).unwrap_or_default();
                let shown = if name == "container.enchant" { title } else { name };
                enchanting_table::render_labels(ctx, &self.st, &shown)
            }
            Kind::Trade => {
                // VillagerScreen: a custom name as it is, else "entity.Villager.name" translated
                let name = self.player.borrow().open.as_ref().map(|o| o.name.clone()).unwrap_or_default();
                let shown = if name.is_empty() { ctx.lang.translate("entity.Villager.name") } else { name };
                trade::render_labels(ctx, &self.st, &shown)
            }
            // (VOX: the title, the level and the tabs are drawn by the screen's own overlay)
            Kind::TradeVox => {}
            Kind::Anvil => anvil::render_labels(ctx, &self.st, &self.player),
            Kind::Stonecutter => stonecutter::render_labels(ctx, &self.st, &title),
            Kind::DiscLathe => disc_lathe::render_labels(ctx, &title, self.lathe.as_ref(), mouse_x, mouse_y),
            Kind::Easel => easel::render_labels(ctx, &title, self.easel.as_ref()),
            Kind::Beacon => {
                if let Some(b) = self.beacon.as_ref() {
                    beacon::render_labels(ctx, &mut self.st, b, mouse_x, mouse_y);
                }
            }
            // the inventory's name as the server sent it (the horse's custom name, else "Horse" / "Donkey" / "Mule")
            Kind::Horse { .. } => {
                let name = self.player.borrow().open.as_ref().map(|o| o.name.clone()).unwrap_or_default();
                horse::render_labels(ctx, &self.st, &name)
            }
        }
    }
}

impl Screen for ContainerScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.st.init(width, height);
        self.player.borrow_mut().menu_screen = true;
        if self.kind == Kind::Anvil {
            // (the field is made again, and the menu's `addListener` reports the first slot)
            self.anvil = Some(anvil::State::new(ctx, &self.st, &self.player));
        }
        if self.kind == Kind::DiscLathe {
            // (a resize keeps the typed title; the first `init` is the screen opening: the lathe starts fresh)
            let old = self.lathe.take();
            if old.is_none() {
                crate::custom_disc::lathe_opened();
            }
            self.lathe = Some(disc_lathe::State::new(ctx, &self.st, old));
        }
        if self.kind == Kind::Easel {
            // (a resize keeps the typed title; the first `init` is the screen opening: the Easel starts fresh)
            let old = self.easel.take();
            if old.is_none() {
                crate::custom_painting::easel_opened();
            }
            self.easel = Some(easel::State::new(ctx, &self.st, old));
        }
        if self.kind == Kind::Beacon {
            // the client's beacon keeps its levels and effects over a resize; the buttons are made again
            let (levels, primary, secondary) = self.player.borrow().open.as_ref().map_or((0, 0, 0), |o| o.furnace);
            let b = self.beacon.get_or_insert_with(|| beacon::State::new(levels, primary, secondary));
            b.buttons.clear();
            b.init(&self.st);
        }
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, delta: f32) {
        self.poll_listener(ctx);
        if self.kind == Kind::Stonecutter {
            // handleMouse: the wheel and a held scroller move the list (the creative screen reads the mouse the same way)
            let n = stonecutter::offers(&self.player).0.len();
            self.cutter.sync(n);
            for d in std::mem::take(&mut ctx.wheel) {
                self.cutter.wheel(d, n);
            }
            if !ctx.ui_mouse_down {
                self.cutter.scrolling = false;
            }
            self.cutter.drag(mouse_y - self.st.y, n);
        }
        if self.kind == Kind::TradeVox {
            // (the wheel and a held scrollbar move the offers' list)
            trade_vox::drive(ctx, &self.st, &mut self.vox, mouse_y);
        }
        if let Some(e) = self.easel.as_mut() {
            // (the Easel: the wheel zooms and a held press on the preview pans the crop)
            e.drive(ctx, mouse_x, mouse_y);
        }
        render_background(ctx, self.st.width, self.st.height);
        self.render_container(ctx, mouse_x, mouse_y, delta);
    }

    fn tick(&mut self, ctx: &mut Ctx) {
        if self.kind == Kind::Enchant {
            let costs = self.player.borrow().open.as_ref().map_or([0; 3], |o| o.menu.enchant.costs);
            let slot0 = self.player.borrow().open_slot(0);
            self.book.tick(slot0, costs);
        }
        if self.kind == Kind::Trade {
            trade::tick(&self.player, &mut self.trade);
        }
        if let Some(b) = self.beacon.as_mut() {
            b.tick(&self.st, beacon::has_payment(&self.player));
        }
        self.poll_listener(ctx);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        if let Some(b) = self.beacon.as_mut() {
            // Screen.mouseClicked: the buttons first (a left click)
            if button == 0 {
                let click = b.click(&self.st, beacon::has_payment(&self.player), mouse_x, mouse_y);
                if click.is_some() {
                    // `Screen.mouseClicked`: a button that took the click plays the GUI click first
                    crate::sound::click();
                }
                match click {
                    Some(beacon::Click::Close) => return Action::Close,
                    Some(beacon::Click::Confirm(primary, secondary)) => {
                        self.player.borrow_mut().beacon_confirm(primary, secondary);
                        return Action::Close;
                    }
                    Some(beacon::Click::Handled) | None => {}
                }
            }
        }
        // (ART-MANAGE M3: the "My Art" button of the Disc Lathe and the Easel opens the player's list)
        if let (Some(l), 0) = (self.lathe.as_mut(), button) {
            if l.click(ctx, &self.player, mouse_x, mouse_y) {
                return if l.take_open_my_art() { Action::Open(Box::new(crate::my_art_screen::MyArtScreen::new())) } else { Action::None };
            }
        }
        if let (Some(e), 0) = (self.easel.as_mut(), button) {
            if e.click(ctx, &self.player, mouse_x, mouse_y) {
                return if e.take_open_my_art() { Action::Open(Box::new(crate::my_art_screen::MyArtScreen::new())) } else { Action::None };
            }
        }
        if self.kind == Kind::Stonecutter && button == 0 {
            // StonecutterScreen.mouseClicked: a cell chooses its cut (the click sound, then clickMenuButton and the packet); the scroller's track grabs it
            let (px, py) = (mouse_x - self.st.x, mouse_y - self.st.y);
            let n = stonecutter::offers(&self.player).0.len();
            self.cutter.scrolling = false;
            if let Some(i) = stonecutter::cell_at(px, py, self.cutter.start, n) {
                crate::sound::click();
                self.player.borrow_mut().click_open_menu_button(i as i32);
            } else if stonecutter::on_track(px, py) {
                self.cutter.scrolling = true;
            }
        }
        if self.kind == Kind::TradeVox && button == 0 && trade_vox::click(&self.st, &mut self.vox, &self.player, mouse_x, mouse_y) {
            return Action::None;
        }
        if self.kind == Kind::Trade && button == 0 {
            // Screen.mouseClicked: the buttons first; buttonClicked changes the page and sends MC|TrSel
            if let Some(b) = trade::button_at(&self.st, &self.trade, mouse_x, mouse_y) {
                crate::sound::click();
                self.trade.page += if b == 1 { 1 } else { -1 };
                self.player.borrow_mut().trade_select(self.trade.page);
            }
        }
        self.container_mouse_clicked(ctx, mouse_x, mouse_y, button);
        if let Some(a) = self.anvil.as_mut() {
            a.field.mouse_clicked(ctx, mouse_x, mouse_y, button);
        }
        if self.kind == Kind::Enchant {
            // EnchantingTableScreen.mouseClicked: a click in a button is the menu's onButtonClick (clickMenuButton)
            if let Some(k) = enchanting_table::button_at(&self.st, mouse_x, mouse_y) {
                self.player.borrow_mut().click_open_menu_button(k);
            }
        }
        if self.invalid() {
            Action::Close
        } else {
            Action::None
        }
    }

    fn mouse_released(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) {
        if let Some(l) = self.lathe.as_mut() {
            l.released();
        }
        self.container_mouse_released(ctx, mouse_x, mouse_y, button);
        self.poll_listener(ctx);
    }

    fn mouse_dragged(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) {
        if let Some(l) = self.lathe.as_mut() {
            l.dragged(mouse_x);
        }
        self.container_mouse_dragged(ctx, mouse_x, mouse_y, button);
    }

    /// The container screens do not pause the game (`shouldPauseGame()` of `InventoryMenuScreen`).
    fn pauses_game(&self) -> bool {
        false
    }

    /// Escape or the inventory key closes; so does a menu that is no longer valid (the block is gone: `isValid`).
    fn key_pressed(&mut self, ctx: &mut Ctx, chr: char, key: i32) -> Action {
        // AnvilScreen.keyPressed: the rename field takes the key, else the container does
        if let Some(a) = self.anvil.as_mut() {
            if a.field.key_pressed(ctx, chr, key) {
                a.send_rename(ctx, &self.player);
                return if self.invalid() { Action::Close } else { Action::None };
            }
        }
        // (the Disc Lathe's title field takes the keys it uses; the inventory key still closes when the field is not focused)
        if let Some(l) = self.lathe.as_mut() {
            if l.field.is_focused() && l.field.key_pressed(ctx, chr, key) {
                return if self.invalid() { Action::Close } else { Action::None };
            }
        }
        if let Some(e) = self.easel.as_mut() {
            if e.field.is_focused() && e.field.key_pressed(ctx, chr, key) {
                return if self.invalid() { Action::Close } else { Action::None };
            }
        }
        if self.container_key_pressed(ctx, key) || self.invalid() {
            Action::Close
        } else {
            Action::None
        }
    }

    /// `Keyboard.enableRepeatEvents(true)` (the anvil's rename field).
    fn repeat_events(&self) -> bool {
        self.kind == Kind::Anvil || self.kind == Kind::DiscLathe || self.kind == Kind::Easel
    }

    fn script_sort(&mut self, ctx: &mut Ctx, what: &str) {
        self.container_script_sort(ctx, what);
    }

    fn script_click(&mut self, slot: i32, button: i32, mode: i32) {
        if slot == -999 {
            self.click_slot(None, -999, button, mode);
        } else {
            self.click_slot(Some(slot as usize), slot, button, mode);
        }
    }

    /// `--do screen:enchant:N` / `screen:beacon:P,S`: the enchanting table's button N (`clickMenuButton`), the beacon's Done with the
    /// effects P and S (`MC|Beacon`): the clicks of the live checks of the integrated server.
    fn script_screen(&mut self, _ctx: &mut Ctx, what: &str) -> Option<Action> {
        if let (Kind::Enchant, Some(n)) = (self.kind, what.strip_prefix("enchant:")) {
            self.player.borrow_mut().click_open_menu_button(n.parse().unwrap_or(0));
            return Some(Action::None);
        }
        if let (Kind::Stonecutter, Some(n)) = (self.kind, what.strip_prefix("cut:")) {
            self.player.borrow_mut().click_open_menu_button(n.parse().unwrap_or(0));
            return Some(Action::None);
        }
        if let (Kind::Beacon, Some(e)) = (self.kind, what.strip_prefix("beacon:")) {
            let (p, s) = e.split_once(',').unwrap_or((e, "0"));
            self.player.borrow_mut().beacon_confirm(p.parse().unwrap_or(0), s.parse().unwrap_or(0));
            return Some(Action::Close);
        }
        eprintln!("[client] screen:{what}: this screen has no such step");
        Some(Action::None)
    }

    fn script_page(&mut self, page: i32) {
        if self.kind == Kind::Trade {
            self.trade.page = page;
            self.player.borrow_mut().trade_select(page);
        }
    }

    /// `removed()` after `player.closeMenu()`.
    fn removed(&mut self) {
        if self.kind == Kind::TradeVox {
            crate::vox_ui::clear_trade();
        }
        if self.kind == Kind::DiscLathe {
            crate::custom_disc::lathe_closed();
        }
        self.player.borrow_mut().close_open_menu();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_overhaul_has_the_modern_trading_screen_and_off_the_vanilla_one() {
        assert!(trade_kind(Kind::Trade, true) == Kind::TradeVox);
        assert!(trade_kind(Kind::Trade, false) == Kind::Trade, "overhaul off: vanilla's merchant screen");
        assert!(trade_kind(Kind::Furnace, true) == Kind::Furnace, "other menus are never changed");
        assert!(trade_kind(Kind::TradeVox, false) == Kind::TradeVox);
    }

    /// The slot tooltip is drawn after the screen's overlay (the stonecutter's cut icons) only where the overlay draws icons; every vanilla screen
    /// keeps the original's order.
    #[test]
    fn only_the_stonecutter_and_the_vox_trade_screen_draw_the_slot_tooltip_after_the_overlay() {
        assert!(Kind::Stonecutter.tooltips_after_overlay());
        // (VOX-UI, playtest 0.7.16: the trade list's icons covered a slot's tooltip)
        assert!(Kind::TradeVox.tooltips_after_overlay());
        for kind in [Kind::CraftingTable, Kind::Chest { rows: 3 }, Kind::Furnace, Kind::Dispenser, Kind::Hopper, Kind::Enchant, Kind::Brewing, Kind::Trade, Kind::Anvil, Kind::Beacon] {
            assert!(!kind.tooltips_after_overlay());
        }
    }

    /// Every slot position of vanilla's menu constructors, in slot-id order (the same loops as the Java).
    fn vanilla(kind: Kind) -> Vec<(i32, i32)> {
        let mut v = Vec::new();
        match kind {
            Kind::CraftingTable => {
                v.push((124, 35));
                for r in 0..3 {
                    for c in 0..3 {
                        v.push((30 + c * 18, 17 + r * 18));
                    }
                }
                for r in 0..3 {
                    for c in 0..9 {
                        v.push((8 + c * 18, 84 + r * 18));
                    }
                }
                for c in 0..9 {
                    v.push((8 + c * 18, 142));
                }
            }
            // (VOX: the 1.14 style trading screen's layout is its own module's)
            Kind::TradeVox => {
                for i in 0..3 + 36 {
                    v.push(super::trade_vox::slot_pos(i));
                }
            }
            Kind::Chest { rows } => {
                let off = (rows as i32 - 4) * 18;
                for r in 0..rows as i32 {
                    for c in 0..9 {
                        v.push((8 + c * 18, 18 + r * 18));
                    }
                }
                for r in 0..3 {
                    for c in 0..9 {
                        v.push((8 + c * 18, 103 + r * 18 + off));
                    }
                }
                for c in 0..9 {
                    v.push((8 + c * 18, 161 + off));
                }
            }
            Kind::Trade => {
                v.extend([(36, 53), (62, 53), (120, 53)]);
                for r in 0..3 {
                    for c in 0..9 {
                        v.push((8 + c * 18, 84 + r * 18));
                    }
                }
                for c in 0..9 {
                    v.push((8 + c * 18, 142));
                }
            }
            Kind::Brewing => {
                v.extend([(56, 46), (79, 53), (102, 46), (79, 17)]);
                for r in 0..3 {
                    for c in 0..9 {
                        v.push((8 + c * 18, 84 + r * 18));
                    }
                }
                for c in 0..9 {
                    v.push((8 + c * 18, 142));
                }
            }
            Kind::Anvil => {
                v.extend([(27, 47), (76, 47), (134, 47)]);
                for r in 0..3 {
                    for c in 0..9 {
                        v.push((8 + c * 18, 84 + r * 18));
                    }
                }
                for c in 0..9 {
                    v.push((8 + c * 18, 142));
                }
            }
            Kind::Beacon => {
                // BeaconMenu: the payment slot (136, 110), the inventory from (36, 137), the hotbar 58 lower
                v.push((136, 110));
                for r in 0..3 {
                    for c in 0..9 {
                        v.push((36 + c * 18, 137 + r * 18));
                    }
                }
                for c in 0..9 {
                    v.push((36 + c * 18, 58 + 137));
                }
            }
            Kind::Easel => {
                for i in 0..3 + 36 {
                    v.push(super::easel::slot_pos(i));
                }
            }
            Kind::Stonecutter | Kind::DiscLathe => {
                // StonecutterMenu: the input (20, 33), the result (143, 33), the inventory from (8, 84), the hotbar at 142
                // (CUSTOM-ART's Disc Lathe: the input (27, 47) and the written disc (134, 47) on the anvil's panel)
                if kind == Kind::DiscLathe {
                    v.extend([(27, 47), (134, 47)]);
                } else {
                    v.extend([(20, 33), (143, 33)]);
                }
                for r in 0..3 {
                    for c in 0..9 {
                        v.push((8 + c * 18, 84 + r * 18));
                    }
                }
                for c in 0..9 {
                    v.push((8 + c * 18, 142));
                }
            }
            Kind::Horse { chest, .. } => {
                // HorseMenu: the saddle (8, 18), the armour (8, 36), 3 x 5 chest slots at (80 + 18c, 18 + 18r), the player's
                // inventory at 102 + 18r + (3 - 4) * 18 and the hotbar at 160 - 18
                v.extend([(8, 18), (8, 36)]);
                if chest {
                    for r in 0..3 {
                        for c in 0..5 {
                            v.push((80 + c * 18, 18 + r * 18));
                        }
                    }
                }
                for r in 0..3 {
                    for c in 0..9 {
                        v.push((8 + c * 18, 102 + r * 18 - 18));
                    }
                }
                for c in 0..9 {
                    v.push((8 + c * 18, 160 - 18));
                }
            }
            Kind::Enchant => {
                v.push((25, 47));
                for r in 0..3 {
                    for c in 0..9 {
                        v.push((8 + c * 18, 84 + r * 18));
                    }
                }
                for c in 0..9 {
                    v.push((8 + c * 18, 142));
                }
            }
            Kind::Furnace | Kind::Dispenser | Kind::Hopper => {
                match kind {
                    Kind::Furnace => v.extend([(56, 17), (56, 53), (116, 35)]),
                    Kind::Dispenser => {
                        for r in 0..3 {
                            for c in 0..3 {
                                v.push((62 + c * 18, 17 + r * 18));
                            }
                        }
                    }
                    _ => {
                        for i in 0..5 {
                            v.push((44 + i * 18, 20));
                        }
                    }
                }
                let (main_y, hot_y) = if kind == Kind::Hopper { (51, 58 + 51) } else { (84, 142) };
                for r in 0..3 {
                    for c in 0..9 {
                        v.push((8 + c * 18, main_y + r * 18));
                    }
                }
                for c in 0..9 {
                    v.push((8 + c * 18, hot_y));
                }
            }
        }
        v
    }

    #[test]
    fn slot_layouts_match_the_menu_constructors() {
        for kind in [Kind::CraftingTable, Kind::Chest { rows: 3 }, Kind::Chest { rows: 6 }, Kind::Furnace, Kind::Dispenser, Kind::Hopper, Kind::Enchant, Kind::Brewing, Kind::Trade, Kind::Horse { chest: false, armor: true }, Kind::Horse { chest: true, armor: false }, Kind::Anvil, Kind::Beacon, Kind::Stonecutter] {
            let want = vanilla(kind);
            assert_eq!(want.len(), kind.slot_count(), "{kind:?}");
            for (i, w) in want.iter().enumerate() {
                assert_eq!(kind.slot_pos(i), *w, "{kind:?} slot {i}");
            }
        }
    }

    /// The menu's slot count and the mc-core menu agree with the screens (the slot ids sent to `onClickSlot`).
    #[test]
    fn slot_counts_match_mc_core() {
        use mc_core::menu::PlayerMenu;
        let chest = |n: usize| MenuKind::Chest(mc_core::world::chests::ChestInventory { parts: vec![(0, 0, 0); n], name: "container.chest", size: 27 * n });
        let odd_chest = |size: usize| MenuKind::Chest(mc_core::world::chests::ChestInventory { parts: vec![(0, 0, 0); size.div_ceil(27)], name: "container.chestDouble", size });
        let cases = [
            (MenuKind::CraftingTable(0, 0, 0), Kind::CraftingTable),
            (chest(1), Kind::Chest { rows: 3 }),
            (chest(2), Kind::Chest { rows: 6 }),
            // (a server that opens a chest window of another size: `ChestMenu` has `size / 9` rows)
            (odd_chest(9), Kind::Chest { rows: 1 }),
            (odd_chest(36), Kind::Chest { rows: 4 }),
            (odd_chest(45), Kind::Chest { rows: 5 }),
            (MenuKind::Furnace(0, 0, 0), Kind::Furnace),
            (MenuKind::Dispenser(0, 0, 0), Kind::Dispenser),
            (MenuKind::Hopper(0, 0, 0), Kind::Hopper),
            (MenuKind::Enchant(0, 0, 0), Kind::Enchant),
            (MenuKind::Brewing(0, 0, 0), Kind::Brewing),
            (MenuKind::Trade(mc_core::menu::TradeCtx { villager: 0, offers: Vec::new(), offer_index: 0, current: None }), Kind::Trade),
            (MenuKind::Horse(mc_core::menu::HorseCtx { horse: 0, armor: true, size: 2, chest: false }), Kind::Horse { chest: false, armor: true }),
            (MenuKind::Horse(mc_core::menu::HorseCtx { horse: 0, armor: false, size: 17, chest: true }), Kind::Horse { chest: true, armor: false }),
            (MenuKind::Anvil(0, 0, 0), Kind::Anvil),
            (MenuKind::Beacon(0, 0, 0), Kind::Beacon),
            (MenuKind::Stonecutter(0, 0, 0), Kind::Stonecutter),
            (MenuKind::DiscLathe(0, 0, 0), Kind::DiscLathe),
            (MenuKind::Easel(0, 0, 0), Kind::Easel),
        ];
        for (mk, kind) in cases {
            assert_eq!(Kind::of(&mk), kind);
            assert_eq!(PlayerMenu::new(mk).slots(), kind.slot_count(), "{kind:?}");
        }
    }

    /// A click at a slot's pixel position hits that slot (and only it).
    #[test]
    fn a_point_in_a_slot_maps_to_its_id() {
        for kind in [Kind::CraftingTable, Kind::Chest { rows: 3 }, Kind::Chest { rows: 6 }, Kind::Furnace, Kind::Dispenser, Kind::Hopper, Kind::Enchant, Kind::Brewing, Kind::Trade, Kind::Horse { chest: false, armor: true }, Kind::Horse { chest: true, armor: false }, Kind::Anvil, Kind::Beacon, Kind::Stonecutter, Kind::Easel] {
            let mut st = ContainerState::new();
            st.background_width = kind.background_width();
            st.background_height = kind.background_height();
            st.init(320, 240);
            for i in 0..kind.slot_count() {
                let (sx, sy) = kind.slot_pos(i);
                let (mx, my) = (st.x + sx + 8, st.y + sy + 8);
                let hit: Vec<usize> = (0..kind.slot_count())
                    .filter(|&k| {
                        let (kx, ky) = kind.slot_pos(k);
                        st.is_mouse_in_region(kx, ky, 16, 16, mx, my)
                    })
                    .collect();
                assert_eq!(hit, vec![i], "{kind:?} slot {i}");
            }
        }
    }

    /// The horse screen over the real menu: the saddle slot takes one saddle, the armour slot a horse armour of a horse only
    /// (and is not active on a donkey), a click at a slot's pixel position moves the stack by the slot's menu id.
    #[test]
    fn horse_slots_follow_the_menu() {
        use crate::player::{OpenContainer, SandboxPlayer};
        use mc_core::menu::HorseCtx;
        use std::{cell::RefCell, rc::Rc};
        let saddle = ItemStack::new(329, 1, 0);
        let armour = ItemStack::new(419, 1, 0);
        for (armor, size) in [(true, 2usize), (false, 17)] {
            let kind = Kind::Horse { chest: size > 2, armor };
            let mut p = SandboxPlayer::new();
            p.creative = false;
            p.inv.items[0] = Some(saddle.clone());
            p.inv.items[1] = Some(armour.clone());
            p.inv.items[2] = Some(saddle.clone());
            p.open = Some(OpenContainer::new(MenuKind::Horse(HorseCtx { horse: 0, armor, size, chest: size > 2 }), "Horse"));
            let player = Rc::new(RefCell::new(p));
            let mut screen = ContainerScreen::new(player.clone());
            screen.st.init(320, 240);
            let (px, py) = (screen.st.x, screen.st.y);
            // the slot under a point of the panel is the one the menu is clicked with
            let hotbar = |k: usize| kind.slot_count() - 9 + k;
            let at = |slot: usize| {
                let (sx, sy) = kind.slot_pos(slot);
                screen.slot_at(px + sx + 4, py + sy + 4)
            };
            assert_eq!(at(0), Some(0));
            assert_eq!(at(hotbar(8)), Some(hotbar(8)));
            // slot 1 is drawn and hit, but only a horse's is active
            assert_eq!(at(1), Some(1));
            assert_eq!(kind.slot_active(1), armor);
            assert!(kind.slot_active(0) && kind.slot_active(5));
            // the hotbar's saddle goes into the saddle slot; a second saddle is refused (`!hasItem()`)
            player.borrow_mut().click_open_menu(hotbar(0) as i32, 0, 1);
            assert_eq!(player.borrow().open_slot(0).map(|s| s.id), Some(329));
            assert!(!screen.slot_allows(0, &saddle));
            player.borrow_mut().click_open_menu(hotbar(2) as i32, 0, 1);
            assert_eq!(player.borrow().open_slot(0).map(|s| s.id), Some(329));
            // (it stays in the hotbar of a horse; a donkey's `quickMoveItem` puts it in the chest)
            assert_eq!(player.borrow().open_slot(hotbar(2)).map(|s| s.id), if size > 2 { None } else { Some(329) });
            assert_eq!(player.borrow().open_slot(2).map(|s| s.id), if size > 2 { Some(329) } else { None });
            // the armour: a horse takes it into its armour slot, a donkey's goes to the chest (its slot 1 stays empty)
            player.borrow_mut().click_open_menu(hotbar(1) as i32, 0, 1);
            assert_eq!(player.borrow().open_slot(1).map(|s| s.id), armor.then_some(419));
            assert!(player.borrow().open_slot(hotbar(1)).is_none());
            assert_eq!((2..size).any(|k| player.borrow().open_slot(k).is_some_and(|s| s.id == 419)), !armor);
            assert_eq!(screen.slot_allows(1, &armour), armor);
            assert!(!screen.slot_allows(1, &saddle));
        }
    }

    /// ENCH-6: the rework's table of an ext-capable client has the lapis slot after the hotbar (menu slot 37, at (35, 47)), the item slot
    /// moved to (15, 47); a shift-click sends lapis there and the item to the item slot; a click on an option is sent only when the player
    /// has the levels it costs AND its lapis (the same two numbers the server checks), else it is the disabled state.
    #[test]
    fn the_rework_table_has_a_lapis_slot_and_checks_levels_and_lapis() {
        use crate::player::{NetOut, OpenContainer, SandboxPlayer};
        use mc_core::ench_ext::{table, EnchConfig};
        use mc_core::menu::EnchExt;
        use std::{cell::RefCell, rc::Rc};
        let cfg = std::sync::Arc::new(EnchConfig::default());
        let mut p = SandboxPlayer::new();
        p.creative = false;
        p.net = true;
        p.inv.items[0] = Some(ItemStack::new(351, 5, 4));
        p.inv.items[1] = Some(ItemStack::new(276, 1, 0));
        p.inv.items[2] = Some(ItemStack::new(1, 1, 0));
        let mut o = OpenContainer::new(MenuKind::Enchant(0, 0, 0), "container.enchant");
        o.menu.client = true;
        o.menu.ench_ext = Some(EnchExt { cfg: cfg.clone(), capable: true });
        o.menu.enchant.costs = [5, 15, 30];
        p.open = Some(o);
        let player = Rc::new(RefCell::new(p));
        let mut screen = ContainerScreen::new(player.clone());
        screen.st.init(320, 240);
        assert!(screen.lapis);
        assert_eq!(screen.slot_count(), 38);
        let (px, py) = (screen.st.x, screen.st.y);
        assert_eq!(screen.slot_at(px + 35 + 4, py + 47 + 4), Some(37));
        assert_eq!(screen.slot_at(px + 15 + 4, py + 47 + 4), Some(0));
        assert_eq!(screen.slot_at(px + 33, py + 47 + 4), None, "between the two frames");
        assert_eq!(screen.slot_at(px + 8 + 4, py + 142 + 4), Some(28), "the hotbar is where it was");
        // the lapis slot takes lapis only and is part of the table's container
        assert!(screen.slot_allows(37, &ItemStack::new(351, 1, 4)) && !screen.slot_allows(37, &ItemStack::new(1, 1, 0)));
        assert!(screen.same_inventory(0, 37) && !screen.same_inventory(37, 28));
        // shift-click: the lapis goes to the lapis slot, the sword to the item slot
        player.borrow_mut().click_open_menu(28, 0, 1);
        player.borrow_mut().click_open_menu(29, 0, 1);
        assert_eq!(player.borrow().open_slot(37).map(|s| (s.id, s.size)), Some((351, 5)));
        assert_eq!(player.borrow().open_slot(0).map(|s| s.id), Some(276));
        // the options: option 0 asks table_cost(5) levels and 1 lapis, option 2 asks table_cost(30) levels and 3; each needs its
        // offer's level held (level 5 / level 30), though only the cost is taken
        let (c0, c2) = (table::table_cost(&cfg, 5), table::table_cost(&cfg, 30));
        assert!(c2 > c0);
        let buttons = |p: &SandboxPlayer| p.net_out.iter().filter(|n| matches!(n, NetOut::Button { .. })).count();
        let mut pl = player.borrow_mut();
        pl.xp_level = c2;
        assert_eq!(pl.ench_option(2).map(|c| (c.levels, c.required, c.levels_ok())), Some((c2, 30, false)), "level 30 offer: cost {c2}, needs 30");
        pl.xp_level = 5;
        assert_eq!(pl.ench_option(0).map(|c| (c.levels, c.lapis, c.ok())), Some((c0, 1, true)));
        assert_eq!(pl.ench_option(2).map(|c| (c.levels, c.lapis, c.levels_ok(), c.lapis_ok())), Some((c2, 3, false, true)));
        pl.click_open_menu_button(2);
        assert_eq!(buttons(&pl), 0, "not enough levels: not sent");
        pl.click_open_menu_button(0);
        assert_eq!(buttons(&pl), 1);
        // without its lapis an option is disabled however many levels the player has
        pl.xp_level = 50;
        pl.open.as_mut().unwrap().menu.lapis = Some(ItemStack::new(351, 2, 4));
        assert_eq!(pl.ench_option(2).map(|c| (c.levels_ok(), c.lapis_ok())), Some((true, false)));
        pl.click_open_menu_button(2);
        assert_eq!(buttons(&pl), 1, "not enough lapis: not sent");
        pl.click_open_menu_button(1);
        assert_eq!(buttons(&pl), 2);
        // creative players pay neither
        pl.creative = true;
        pl.open.as_mut().unwrap().menu.lapis = None;
        assert_eq!(pl.ench_option(2).map(|c| c.ok()), Some(true));
        // a vanilla-like table (no rework state) is the vanilla check
        pl.open.as_mut().unwrap().menu.ench_ext = None;
        assert!(pl.ench_option(0).is_none());
    }

    #[test]
    fn inventories_and_result_slots() {
        let stone = ItemStack::new(1, 1, 0);
        assert!(!Kind::CraftingTable.slot_allows(0, &stone));
        assert!(!Kind::Furnace.slot_allows(2, &stone));
        assert!(Kind::Furnace.slot_allows(1, &stone));
        // the brewing stand: potions and bottles in the potion slots, ingredients in the ingredient slot
        assert!(!Kind::Brewing.slot_allows(0, &stone) && Kind::Brewing.slot_allows(0, &ItemStack::new(373, 1, 0)) && Kind::Brewing.slot_allows(2, &ItemStack::new(374, 1, 0)));
        assert!(Kind::Brewing.slot_allows(3, &ItemStack::new(372, 1, 0)) && !Kind::Brewing.slot_allows(3, &stone) && Kind::Brewing.slot_allows(4, &stone));
        assert_ne!(Kind::CraftingTable.slot_inventory(0), Kind::CraftingTable.slot_inventory(1));
        assert_eq!(Kind::Hopper.slot_inventory(4), Kind::Hopper.slot_inventory(0));
        assert_ne!(Kind::Hopper.slot_inventory(5), Kind::Hopper.slot_inventory(4));
        // the trade menu: the result slot refuses items, the payments and the result are one inventory
        assert!(!Kind::Trade.slot_allows(2, &stone) && Kind::Trade.slot_allows(0, &stone) && Kind::Trade.slot_allows(1, &stone));
        assert_eq!(Kind::Trade.slot_inventory(2), Kind::Trade.slot_inventory(0));
        assert_ne!(Kind::Trade.slot_inventory(3), Kind::Trade.slot_inventory(2));
        // the anvil: the result refuses items, the two inputs are one inventory and the result another
        assert!(!Kind::Anvil.slot_allows(2, &stone) && Kind::Anvil.slot_allows(0, &stone) && Kind::Anvil.slot_allows(1, &stone));
        assert_eq!(Kind::Anvil.slot_inventory(0), Kind::Anvil.slot_inventory(1));
        assert_ne!(Kind::Anvil.slot_inventory(2), Kind::Anvil.slot_inventory(1));
        assert_ne!(Kind::Anvil.slot_inventory(3), Kind::Anvil.slot_inventory(1));
        // the beacon's payment slot: emerald, diamond, gold, iron only
        assert!(!Kind::Beacon.slot_allows(0, &stone) && Kind::Beacon.slot_allows(0, &ItemStack::new(388, 1, 0)) && Kind::Beacon.slot_allows(1, &stone));
    }
}
