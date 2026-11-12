//! `CreativeInventoryScreen` and its `CreativePlayerMenu`: the twelve tabs (`CreativeModeTab.ALL`, their item lists
//! from the original's registries in `item_gui_table.rs`), the search tab, the scroll bar, the hotbar row, the
//! creative click rules (`clickSlot`), and the survival-inventory tab over the player's own menu with the bin slot.
//! The player model of the inventory tab is not drawn (the Rust renderer has no player model yet).
//!
//! Vanilla's `selectedTab` and the 45-slot `INVENTORY` are static: they survive closing the screen (kept here in a
//! thread-local, the client is single-threaded).

use crate::container::{self, Container, ContainerState};
use crate::gui;
use crate::inventory_screen::{player_slot_allows, player_slot_inventory, player_slot_max_stack, EMPTY_ARMOR};
use crate::item_gui_table::{TABS, SEARCH};
use crate::item_render::{self, lighting, RESCALE_NORMAL};
use crate::player::{same_tag, SharedPlayer};
use crate::screen::{render_background, Action, Screen};
use crate::widgets::TextField;
use crate::Ctx;
use mc_core::item::ItemStack;
use render_gl::gl;
use std::cell::{Cell, RefCell};

const SEARCH_TAB: i32 = 5;
const INVENTORY_TAB: i32 = 11;

thread_local! {
    /// `CreativeInventoryScreen.selectedTab` (static, `BUILDING_BLOCKS` at start).
    static SELECTED_TAB: Cell<i32> = const { Cell::new(0) };
    /// `CreativeInventoryScreen.INVENTORY` (static `SimpleInventory("tmp", true, 45)`).
    static INVENTORY: RefCell<Vec<Option<ItemStack>>> = RefCell::new(vec![None; 45]);
}

/// Sets the static `selectedTab` (the tab the next creative screen opens at).
pub fn set_selected_tab(tab: i32) {
    SELECTED_TAB.with(|t| t.set(tab.clamp(0, 11)));
}

fn selected_tab() -> i32 {
    SELECTED_TAB.with(|t| t.get())
}

/// `handleInventoryMenuSlotContent`'s `var3`: the creative screen is open on a tab other than the inventory tab (its menu is not the player's
/// own, so a slot of window 0 is not for it).
pub fn tab_hides_player_menu() -> bool {
    selected_tab() != INVENTORY_TAB
}

fn inv_get(k: usize) -> Option<ItemStack> {
    INVENTORY.with(|i| i.borrow()[k].clone())
}

fn inv_set(k: usize, s: Option<ItemStack>) {
    INVENTORY.with(|i| i.borrow_mut()[k] = s);
}

/// The slots of the menu: the item tabs' (`INVENTORY` 0..45, then the hotbar) or the inventory tab's
/// (`CreativeInventorySlot`s over the player's menu slots, then the bin).
#[derive(Clone, Copy, PartialEq, Debug)]
enum Slot {
    Inv(usize),
    Hotbar(usize),
    Player(usize),
    Bin,
}

/// `CreativeModeTab.getColumn()` / `isTopRow()`.
fn column(tab: i32) -> i32 {
    tab % 6
}

fn top_row(tab: i32) -> bool {
    tab < 6
}

/// The creative tab an item belongs to (`getCreativeModeTab()`; for an enchanted book with one enchantment, the
/// first tab with its category), as the tab lists show it.
fn tab_of(stack: &ItemStack) -> Option<i32> {
    let ench = item_render::book_enchantment(stack);
    TABS.iter().find(|t| t.id != SEARCH_TAB && tab_entries(t.id).iter().any(|e| e.0 == stack.id && (stack.id != mc_core::item::ENCHANTED_BOOK || e.2 == ench))).map(|t| t.id)
}

/// The entries of a tab (`TABS`, `SEARCH` for the search tab) with what the backports add to the creative inventory.
fn tab_entries(tab: i32) -> Vec<crate::item_gui_table::Entry> {
    let base: &[crate::item_gui_table::Entry] = if tab == SEARCH_TAB { &SEARCH } else { TABS[tab as usize].items };
    crate::backport::with_extras(tab, base)
}

/// `search()`'s list: every item of the search tab, in creative order, that has a tooltip line containing `text` (any case). The sorting
/// editor's item picker lists the same items.
pub fn search_items(text: &str, advanced: bool, lang: &crate::lang::Lang) -> Vec<ItemStack> {
    let text = text.to_lowercase();
    tab_entries(SEARCH_TAB).iter().map(item_render::stack_of).filter(|s| item_render::tooltip(s, advanced, lang).iter().any(|l| l.to_lowercase().contains(&text))).collect()
}

pub struct CreativeScreen {
    st: ContainerState,
    player: SharedPlayer,
    /// `CreativePlayerMenu.items`.
    items: Vec<ItemStack>,
    slots: Vec<Slot>,
    /// `CreativeInventoryScreen.slots`: the item tabs' slots while the inventory tab shows.
    saved_slots: Option<Vec<Slot>>,
    scroll_position: f32,
    has_scroll_bar: bool,
    is_mouse_button_down: bool,
    search: TextField,
    /// `PlayerInventoryScreen.hasStatusEffect`.
    has_effects: bool,
    scrolling: bool,
    /// The creative menu's own click-drag state (`InventoryMenu.clickDragStage` / mode / slots).
    drag_stage: i32,
    drag_mode: i32,
    drag_slots: Vec<usize>,
    /// `minecraft.player` for the model of the inventory tab (`SurvivalInventoryScreen.renderEntity`), refreshed after every tick.
    preview: Option<Box<mc_core::entity::PlayerEntity>>,
}

impl CreativeScreen {
    pub fn new(player: SharedPlayer) -> Self {
        let mut st = ContainerState::new();
        st.background_height = 136;
        st.background_width = 195;
        let mut slots: Vec<Slot> = (0..45).map(Slot::Inv).collect();
        slots.extend((0..9).map(Slot::Hotbar));
        let mut s = Self {
            st,
            player,
            items: Vec::new(),
            slots,
            saved_slots: None,
            scroll_position: 0.0,
            has_scroll_bar: false,
            is_mouse_button_down: false,
            search: TextField::new(0, 0, 0, 0),
            scrolling: false,
            has_effects: false,
            drag_stage: 0,
            drag_mode: 0,
            drag_slots: Vec::new(),
            preview: None,
        };
        s.scroll_items(0.0);
        s
    }

    /// The body the inventory tab's model is drawn from (None: no model).
    pub fn with_preview(mut self, body: Option<Box<mc_core::entity::PlayerEntity>>) -> Self {
        self.preview = body;
        self
    }

    /// `CreativePlayerMenu.scrollItems(position)`.
    fn scroll_items(&mut self, position: f32) {
        let rows = self.items.len() as i32 / 9 - 5 + 1;
        let mut first = ((position * rows as f32) as f64 + 0.5) as i32;
        if first < 0 {
            first = 0;
        }
        for row in 0..5 {
            for col in 0..9 {
                let k = col + (row + first) * 9;
                let v = if k >= 0 && (k as usize) < self.items.len() { Some(self.items[k as usize].clone()) } else { None };
                inv_set((col + row * 9) as usize, v);
            }
        }
    }

    /// `isMaxTabsReached()`.
    fn is_max_tabs_reached(&self) -> bool {
        self.items.len() > 45
    }

    /// `hasScrollbar()`.
    fn has_scrollbar(&self) -> bool {
        let t = selected_tab();
        t != INVENTORY_TAB && TABS[t as usize].scrollbar && self.is_max_tabs_reached()
    }

    /// `setSelectedTab(tab)`.
    fn set_selected_tab(&mut self, ctx: &mut Ctx, tab: i32) {
        let old = selected_tab();
        SELECTED_TAB.with(|t| t.set(tab));
        self.st.dragged_slots.clear();
        self.items = tab_entries(tab).iter().map(item_render::stack_of).collect();
        if tab == INVENTORY_TAB {
            if self.saved_slots.is_none() {
                self.saved_slots = Some(self.slots.clone());
            }
            let mut v: Vec<Slot> = (0..45).map(Slot::Player).collect();
            v.push(Slot::Bin);
            self.slots = v;
        } else if old == INVENTORY_TAB {
            if let Some(s) = self.saved_slots.take() {
                self.slots = s;
            }
        }
        if tab == SEARCH_TAB {
            self.search.visible = true;
            self.search.focus_unlocked = false;
            self.search.set_focused(true);
            self.search.set_text(&ctx.font, "");
            self.do_search(ctx);
        } else {
            self.search.visible = false;
            self.search.focus_unlocked = true;
            self.search.set_focused(false);
        }
        self.scroll_position = 0.0;
        self.scroll_items(0.0);
    }

    /// `search()`: every item with a tab and every enchantment's books, kept when a tooltip line contains the text.
    fn do_search(&mut self, ctx: &Ctx) {
        self.items = search_items(&self.search.text(), ctx.options.advanced_item_tooltips, &ctx.lang);
        self.scroll_position = 0.0;
        self.scroll_items(0.0);
    }

    /// The tab's position relative to the panel (`isMouseOverTab` / `renderTabTooltipIfHovered`).
    fn tab_origin(&self, tab: i32) -> (i32, i32) {
        let col = column(tab);
        let mut x = 28 * col;
        let mut y = 0;
        if col == 5 {
            x = self.st.background_width - 28 + 2;
        } else if col > 0 {
            x += col;
        }
        if top_row(tab) {
            y -= 32;
        } else {
            y += self.st.background_height;
        }
        (x, y)
    }

    /// `isMouseOverTab(tab, x, z)`.
    fn is_mouse_over_tab(&self, tab: i32, x: i32, z: i32) -> bool {
        let (tx, ty) = self.tab_origin(tab);
        x >= tx && x <= tx + 28 && z >= ty && z <= ty + 32
    }

    /// `renderTabTooltipIfHovered(tab, mouseX, mouseY)`.
    fn render_tab_tooltip_if_hovered(&mut self, ctx: &mut Ctx, tab: i32, mouse_x: i32, mouse_y: i32) -> bool {
        let (tx, ty) = self.tab_origin(tab);
        if self.st.is_mouse_in_region(tx + 3, ty + 3, 23, 27, mouse_x, mouse_y) {
            let name = ctx.lang.translate(&format!("itemGroup.{}", TABS[tab as usize].name));
            container::render_tooltip(ctx, &mut self.st, &[name], mouse_x, mouse_y);
            true
        } else {
            false
        }
    }

    /// `renderTabIcon(tab)`.
    fn render_tab_icon(&mut self, ctx: &mut Ctx, tab: i32) {
        let selected = tab == selected_tab();
        let top = top_row(tab);
        let col = column(tab);
        let u = col * 28;
        let mut v = 0;
        let mut x = self.st.x + 28 * col;
        let mut y = self.st.y;
        let h = 32;
        if selected {
            v += 32;
        }
        if col == 5 {
            x = self.st.x + self.st.background_width - 28;
        } else if col > 0 {
            x += col;
        }
        if top {
            y -= 28;
        } else {
            v += 64;
            y += self.st.background_height - 4;
        }
        unsafe { gl::Disable(gl::LIGHTING) };
        gui::draw_texture(&mut ctx.tess, self.st.draw_offset, x, y, u, v, 28, h);
        self.st.draw_offset = 100.0;
        self.st.items.z_offset = 100.0;
        x += 6;
        y += 8 + if top { 1 } else { -1 };
        unsafe {
            gl::Enable(gl::LIGHTING);
            gl::Enable(RESCALE_NORMAL);
        }
        let icon = ItemStack::new(TABS[tab as usize].icon, 1, 0);
        self.st.items.render_gui_item_with_glint(ctx, Some(&icon), x, y);
        self.st.items.render_gui_item_decoration(ctx, Some(&icon), x, y, None);
        unsafe { gl::Disable(gl::LIGHTING) };
        self.st.items.z_offset = 0.0;
        self.st.draw_offset = 0.0;
    }

    fn slot_stack(&self, s: Slot) -> Option<ItemStack> {
        match s {
            Slot::Inv(k) => inv_get(k),
            Slot::Hotbar(k) => self.player.borrow().inv.items[k].clone(),
            Slot::Player(k) => self.player.borrow().menu_slot(k).cloned(),
            Slot::Bin => inv_get(0),
        }
    }

    fn set_slot_stack(&mut self, s: Slot, v: Option<ItemStack>) {
        match s {
            Slot::Inv(k) => inv_set(k, v),
            Slot::Hotbar(k) => self.player.borrow_mut().inv.items[k] = v,
            Slot::Player(k) => *self.player.borrow_mut().menu_slot_mut(k) = v,
            Slot::Bin => inv_set(0, v),
        }
    }

    /// `slot.removeItem(amount)` (`Inventory.removeStack`).
    fn remove_item(&mut self, s: Slot, amount: i32) -> Option<ItemStack> {
        let mut cur = self.slot_stack(s)?;
        if cur.size <= amount {
            self.set_slot_stack(s, None);
            Some(cur)
        } else {
            let mut part = cur.copy();
            part.size = amount;
            cur.size -= amount;
            self.set_slot_stack(s, Some(cur));
            Some(part)
        }
    }

    /// `player.dropItem(stack)` (the client's own: no item, but the statistic counts a stack that is not empty).
    fn drop(&mut self, s: ItemStack) {
        let mut p = self.player.borrow_mut();
        if s.size != 0 {
            p.stat_drops += 1;
        }
        p.drops.push(s);
    }

    fn set_cursor(&mut self, c: Option<ItemStack>) {
        self.player.borrow_mut().inv.cursor = c;
    }

    /// `InventoryMenu.onClickSlot(id, clickData, action, player)` of the creative menu (the hotbar slots and the
    /// drags): `quickMoveItem` clears a hotbar slot, `canClickDragInto` and `canRemoveForPickupAll` take the slots
    /// below y 90 only.
    fn menu_click(&mut self, id: i32, click_data: i32, action: i32) {
        let n = self.slots.len() as i32;
        let get = |me: &Self, i: i32| me.slots.get(i as usize).copied();
        if action == 5 {
            let before = self.drag_stage;
            self.drag_stage = click_data & 3;
            if (before != 1 || self.drag_stage != 2) && before != self.drag_stage || self.cursor().is_none() {
                self.drop_dragging();
            } else if self.drag_stage == 0 {
                self.drag_mode = click_data >> 2 & 3;
                if self.drag_mode == 0 || self.drag_mode == 1 {
                    self.drag_stage = 1;
                    self.drag_slots.clear();
                } else {
                    self.drop_dragging();
                }
            } else if self.drag_stage == 1 {
                // slots.get(id) throws for -999 in the original; the screen never sends it at this stage
                let i = id as usize;
                let cur = self.cursor().unwrap();
                if i < self.slots.len()
                    && container::can_click_drag_into(self.slot_item(i).as_ref(), Some(&cur), true)
                    && self.slot_allows(i, &cur)
                    && cur.size > self.drag_slots.len() as i32
                    && self.menu_can_click_drag_into(i)
                    && !self.drag_slots.contains(&i)
                {
                    self.drag_slots.push(i);
                }
            } else if self.drag_stage == 2 {
                if !self.drag_slots.is_empty() {
                    let cur = self.cursor().unwrap();
                    let template = cur.copy();
                    let mut left = cur.size;
                    for &i in &self.drag_slots.clone() {
                        if container::can_click_drag_into(self.slot_item(i).as_ref(), Some(&cur), true)
                            && self.slot_allows(i, &cur)
                            && cur.size >= self.drag_slots.len() as i32
                            && self.menu_can_click_drag_into(i)
                        {
                            let mut s = template.copy();
                            let have = self.slot_item(i).map_or(0, |x| x.size);
                            container::update_click_drag_stack_size(self.drag_slots.len(), self.drag_mode, &mut s, have);
                            if s.size > s.max_size() {
                                s.size = s.max_size();
                            }
                            if s.size > self.slot_max_stack(i) {
                                s.size = self.slot_max_stack(i);
                            }
                            left -= s.size - have;
                            self.set_slot_stack(self.slots[i], Some(s));
                        }
                    }
                    let mut rest = template;
                    rest.size = left;
                    self.set_cursor(if rest.size <= 0 { None } else { Some(rest) });
                }
                self.drop_dragging();
            } else {
                self.drop_dragging();
            }
        } else if self.drag_stage != 0 {
            self.drop_dragging();
        } else if (action == 0 || action == 1) && (click_data == 0 || click_data == 1) {
            if id == -999 {
                if let Some(mut c) = self.cursor() {
                    if click_data == 0 {
                        self.drop(c);
                        self.set_cursor(None);
                    } else {
                        let one = ItemStack { size: 1, ..c.copy() };
                        c.size -= 1;
                        self.drop(one);
                        self.set_cursor(if c.size == 0 { None } else { Some(c) });
                    }
                }
            } else if action == 1 {
                if id < 0 {
                    return;
                }
                // quickMoveItem: a hotbar slot is cleared and nothing is returned
                if id >= n - 9 && id < n {
                    if let Some(s) = get(self, id) {
                        if self.slot_stack(s).is_some() {
                            self.set_slot_stack(s, None);
                        }
                    }
                }
            } else {
                if id < 0 {
                    return;
                }
                let Some(s) = get(self, id) else { return };
                let i = id as usize;
                let slot_item = self.slot_stack(s);
                let cursor = self.cursor();
                match (slot_item, cursor) {
                    (None, Some(mut c)) => {
                        if self.slot_allows(i, &c) {
                            let mut k = if click_data == 0 { c.size } else { 1 };
                            if k > self.slot_max_stack(i) {
                                k = self.slot_max_stack(i);
                            }
                            if c.size >= k {
                                let part = ItemStack { size: k, ..c.copy() };
                                c.size -= k;
                                self.set_slot_stack(s, Some(part));
                            }
                            self.set_cursor(if c.size == 0 { None } else { Some(c) });
                        }
                    }
                    (None, None) => {}
                    (Some(item), None) => {
                        let k = if click_data == 0 { item.size } else { (item.size + 1) / 2 };
                        let taken = self.remove_item(s, k);
                        self.set_cursor(taken);
                    }
                    (Some(mut item), Some(mut c)) => {
                        if self.slot_allows(i, &c) {
                            if item.id == c.id && item.metadata == c.metadata && same_tag(&item, &c) {
                                let mut k = if click_data == 0 { c.size } else { 1 };
                                if k > self.slot_max_stack(i) - item.size {
                                    k = self.slot_max_stack(i) - item.size;
                                }
                                if k > c.max_size() - item.size {
                                    k = c.max_size() - item.size;
                                }
                                c.size -= k;
                                item.size += k;
                                self.set_cursor(if c.size == 0 { None } else { Some(c) });
                                self.set_slot_stack(s, Some(item));
                            } else if c.size <= self.slot_max_stack(i) {
                                self.set_slot_stack(s, Some(c));
                                self.set_cursor(Some(item));
                            }
                        }
                    }
                }
            }
        } else if action == 2 && (0..9).contains(&click_data) {
            let Some(s) = get(self, id) else { return };
            let i = id as usize;
            let other = self.player.borrow().inv.items[click_data as usize].clone();
            let player_inv = matches!(s, Slot::Hotbar(_));
            let mut ok = other.is_none() || player_inv && self.slot_allows(i, other.as_ref().unwrap());
            let mut empty = -1;
            if !ok {
                empty = self.player.borrow().inv.empty_slot();
                ok |= empty > -1;
            }
            let item = self.slot_stack(s);
            if let (Some(it), true) = (item.clone(), ok) {
                self.player.borrow_mut().inv.items[click_data as usize] = Some(it.copy());
                let allowed = other.as_ref().is_some_and(|o| self.slot_allows(i, o));
                if let (true, Some(mut o)) = (!player_inv || !allowed, other.clone()) {
                    if empty > -1 {
                        let creative = self.player.borrow().creative;
                        self.player.borrow_mut().inv.add_item(&mut o, creative);
                        self.remove_item(s, it.size);
                        self.set_slot_stack(s, None);
                    }
                } else {
                    self.remove_item(s, it.size);
                    self.set_slot_stack(s, other);
                }
            } else if item.is_none() && other.as_ref().is_some_and(|o| self.slot_allows(i, o)) {
                self.player.borrow_mut().inv.items[click_data as usize] = None;
                self.set_slot_stack(s, other);
            }
        } else if action == 3 && self.player.borrow().creative && self.cursor().is_none() && id >= 0 {
            if let Some(s) = get(self, id) {
                if let Some(mut c) = self.slot_stack(s) {
                    c.size = c.max_size();
                    self.set_cursor(Some(c));
                }
            }
        } else if action == 4 && self.cursor().is_none() && id >= 0 {
            if let Some(s) = get(self, id) {
                if let Some(item) = self.slot_stack(s) {
                    let k = if click_data == 0 { 1 } else { item.size };
                    if let Some(d) = self.remove_item(s, k) {
                        self.drop(d);
                    }
                }
            }
        } else if action == 6 && id >= 0 {
            let s = get(self, id);
            if let Some(mut c) = self.cursor() {
                if s.is_none_or(|s| self.slot_stack(s).is_none()) {
                    let (start, step) = if click_data == 0 { (0i32, 1i32) } else { (n - 1, -1) };
                    for pass in 0..2 {
                        let mut k = start;
                        while k >= 0 && k < n && c.size < c.max_size() {
                            let i = k as usize;
                            if let Some(it) = self.slot_item(i) {
                                if container::can_click_drag_into(Some(&it), Some(&c), true)
                                    && self.menu_can_remove_for_pickup_all(i)
                                    && (pass != 0 || it.size != it.max_size())
                                {
                                    let take = (c.max_size() - c.size).min(it.size);
                                    let got = self.remove_item(self.slots[i], take);
                                    c.size += take;
                                    if got.is_none_or(|g| g.size <= 0) {
                                        self.set_slot_stack(self.slots[i], None);
                                    }
                                }
                            }
                            k += step;
                        }
                    }
                    self.set_cursor(Some(c));
                }
            }
        }
    }

    fn drop_dragging(&mut self) {
        self.drag_stage = 0;
        self.drag_slots.clear();
    }
}

impl Container for CreativeScreen {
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
        self.slots.len()
    }
    fn slot_pos(&self, i: usize) -> (i32, i32) {
        match self.slots[i] {
            Slot::Inv(k) => (9 + (k % 9) as i32 * 18, 18 + (k / 9) as i32 * 18),
            Slot::Hotbar(k) => (9 + k as i32 * 18, 112),
            Slot::Player(k) => match k {
                0..=4 => (-2000, -2000),
                5..=8 => {
                    let j = k as i32 - 5;
                    (9 + j / 2 * 54, 6 + j % 2 * 27)
                }
                _ => {
                    let j = k as i32 - 9;
                    (9 + j % 9 * 18, if k >= 36 { 112 } else { 54 + j / 9 * 18 })
                }
            },
            Slot::Bin => (173, 112),
        }
    }
    fn slot_item(&self, i: usize) -> Option<ItemStack> {
        self.slot_stack(self.slots[i])
    }
    /// `slot.index`: the menu's slot number for the item tabs; the inventory tab's slots are added to the list
    /// directly and keep index 0.
    fn slot_index(&self, i: usize) -> i32 {
        if selected_tab() == INVENTORY_TAB && self.slots.len() == 46 { 0 } else { i as i32 }
    }
    fn slot_texture(&self, i: usize) -> Option<&'static str> {
        match self.slots[i] {
            Slot::Player(k) if (5..=8).contains(&k) => Some(EMPTY_ARMOR[k - 5]),
            _ => None,
        }
    }
    fn slot_max_stack(&self, i: usize) -> i32 {
        match self.slots[i] {
            Slot::Player(k) => player_slot_max_stack(k),
            _ => 64,
        }
    }
    fn slot_allows(&self, i: usize, s: &ItemStack) -> bool {
        match self.slots[i] {
            Slot::Player(k) => player_slot_allows(k, s),
            _ => true,
        }
    }
    /// `CreativePlayerMenu.canClickDragInto(slot)`: player-inventory slots, or below y 90 and left of x 163.
    fn menu_can_click_drag_into(&self, i: usize) -> bool {
        let (x, y) = self.slot_pos(i);
        match self.slots[i] {
            Slot::Hotbar(_) => true,
            Slot::Player(k) if player_slot_inventory(k) == 2 => true,
            _ => y > 90 && x <= 162,
        }
    }
    /// `CreativePlayerMenu.canRemoveForPickupAll(item, slot)`: `slot.y > 90`.
    fn menu_can_remove_for_pickup_all(&self, i: usize) -> bool {
        self.slot_pos(i).1 > 90
    }
    fn same_inventory(&self, a: usize, b: usize) -> bool {
        let inv = |s: Slot| match s {
            Slot::Inv(_) | Slot::Bin => 10,
            Slot::Hotbar(_) => 2,
            Slot::Player(k) => player_slot_inventory(k),
        };
        inv(self.slots[a]) == inv(self.slots[b])
    }

    /// MOUSETWEAKS: the creative screen's clicks are not window clicks (decision 5 of its plan).
    fn mt_allowed(&self) -> bool {
        false
    }

    /// The player's own slots are only on the Inventory tab.
    fn sort_allowed(&self) -> bool {
        selected_tab() == INVENTORY_TAB
    }

    /// The creative screen has no sort buttons (its Inventory tab is sorted by the key or the middle click).
    fn sort_buttons_shown(&self) -> bool {
        false
    }

    /// `CreativeInventoryScreen.clickSlot(actualSlot, slot, clickData, actionType)`.
    fn click_slot(&mut self, slot: Option<usize>, id: i32, click_data: i32, action: i32) {
        self.scrolling = true;
        let shift = action == 1;
        let action = if id == -999 && action == 0 { 4 } else { action };
        let tab = selected_tab();
        let actual = slot.map(|i| self.slots[i]);
        if actual.is_none() && tab != INVENTORY_TAB && action != 5 {
            if let Some(mut c) = self.cursor() {
                if click_data == 0 {
                    self.drop(c.copy());
                    self.player.borrow_mut().creative_send(-1, Some(c.copy()));
                    self.set_cursor(None);
                } else if click_data == 1 {
                    let one = ItemStack { size: 1, ..c.copy() };
                    c.size -= 1;
                    self.drop(one.copy());
                    self.player.borrow_mut().creative_send(-1, Some(one));
                    self.set_cursor(if c.size == 0 { None } else { Some(c) });
                }
            }
        } else if actual == Some(Slot::Bin) && shift {
            // addItemToCreativeMenu(null, i) for every slot of the player's menu: with a server the packets are all there is (its
            // answer empties the slots); the sandbox has no server
            let mut p = self.player.borrow_mut();
            for k in 0..45 {
                if p.net {
                    p.creative_send(k as i32, None);
                } else {
                    *p.menu_slot_mut(k) = None;
                }
            }
        } else if tab == INVENTORY_TAB {
            if actual == Some(Slot::Bin) {
                self.set_cursor(None);
            } else if action == 4 && actual.is_some() && self.slot_item(slot.unwrap()).is_some() {
                let s = actual.unwrap();
                let item = self.slot_stack(s).unwrap();
                let k = if click_data == 0 { 1 } else { item.max_size() };
                if let Some(d) = self.remove_item(s, k) {
                    self.drop(d.copy());
                    self.player.borrow_mut().creative_send(-1, Some(d));
                }
            } else if action == 4 && self.cursor().is_some() {
                let c = self.cursor().unwrap();
                self.drop(c.copy());
                self.player.borrow_mut().creative_send(-1, Some(c));
                self.set_cursor(None);
            } else {
                let target = match actual {
                    Some(Slot::Player(k)) => k as i32,
                    _ => id,
                };
                // (`playerMenu.onClickSlot` then `updateListeners()`: the changed slots go out as creative slots, not as a click)
                let mut p = self.player.borrow_mut();
                p.click_player_menu_with(target, click_data, action, false);
                p.creative_update_listeners();
            }
        } else if action != 5 && matches!(actual, Some(Slot::Inv(_))) {
            let s = actual.unwrap();
            let cursor = self.cursor();
            let item = self.slot_stack(s);
            if action == 2 {
                if let Some(it) = item {
                    if (0..9).contains(&click_data) {
                        let mut c = it.copy();
                        c.size = c.max_size();
                        self.player.borrow_mut().inv.items[click_data as usize] = Some(c);
                        self.player.borrow_mut().creative_update_listeners();
                    }
                }
                return;
            }
            if action == 3 {
                if cursor.is_none() {
                    if let Some(it) = item {
                        let mut c = it.copy();
                        c.size = c.max_size();
                        self.set_cursor(Some(c));
                    }
                }
                return;
            }
            if action == 4 {
                if let Some(it) = item {
                    let mut d = it.copy();
                    d.size = if click_data == 0 { 1 } else { d.max_size() };
                    self.drop(d.copy());
                    self.player.borrow_mut().creative_send(-1, Some(d));
                }
                return;
            }
            match (cursor, item) {
                (Some(mut c), Some(it)) if c.id == it.id && c.metadata == it.metadata => {
                    if click_data == 0 {
                        if shift {
                            c.size = c.max_size();
                        } else if c.size < c.max_size() {
                            c.size += 1;
                        }
                        self.set_cursor(Some(c));
                    } else if c.size <= 1 {
                        self.set_cursor(None);
                    } else {
                        c.size -= 1;
                        self.set_cursor(Some(c));
                    }
                }
                (None, Some(it)) => {
                    let mut c = it.copy();
                    if shift {
                        c.size = c.max_size();
                    }
                    self.set_cursor(Some(c));
                }
                _ => self.set_cursor(None),
            }
        } else {
            let target = slot.map_or(id, |i| i as i32);
            self.menu_click(target, click_data, action);
            // the hotbar is synced to the server (`addItemToCreativeMenu`; the sandbox has no server): all nine slots at the end of
            // a drag, else the slot clicked (index - 54 + 9 + 36: an item list slot gives a negative number, which the server
            // takes for a throw)
            if click_data & 3 == 2 {
                for k in 0..9 {
                    let item = self.slot_stack(self.slots[45 + k]);
                    self.player.borrow_mut().creative_send(36 + k as i32, item);
                }
            } else if let Some(i) = slot {
                let item = self.slot_stack(self.slots[i]);
                let n = self.slots.len() as i32;
                self.player.borrow_mut().creative_send(i as i32 - n + 9 + 36, item);
            }
        }
    }

    /// `renderMenuBackground(tickDelta, mouseX, mouseY)`.
    fn render_menu_background(&mut self, ctx: &mut Ctx, _delta: f32, mouse_x: i32, mouse_y: i32) {
        unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
        lighting::turn_on_gui();
        let sel = selected_tab();
        for tab in 0..12 {
            ctx.bind("textures/gui/container/creative_inventory/tabs.png");
            if tab != sel {
                self.render_tab_icon(ctx, tab);
            }
        }
        ctx.bind(&format!("textures/gui/container/creative_inventory/tab_{}", TABS[sel as usize].texture));
        let (x, y) = (self.st.x, self.st.y);
        gui::draw_texture(&mut ctx.tess, self.st.draw_offset, x, y, 0, 0, self.st.background_width, self.st.background_height);
        self.search.render(ctx);
        unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
        let sx = x + 175;
        let sy0 = y + 18;
        let sy1 = sy0 + 112;
        ctx.bind("textures/gui/container/creative_inventory/tabs.png");
        if TABS[sel as usize].scrollbar {
            let u = 232 + if self.has_scrollbar() { 0 } else { 12 };
            let knob = ((sy1 - sy0 - 17) as f32 * self.scroll_position) as i32;
            gui::draw_texture(&mut ctx.tess, self.st.draw_offset, sx, sy0 + knob, u, 0, 12, 15);
        }
        self.render_tab_icon(ctx, sel);
        // `renderEntity(x + 43, y + 45, 20, x + 43 - mouseX, y + 45 - 30 - mouseY, player)` on the inventory tab
        if sel == INVENTORY_TAB {
            if let Some(b) = self.preview.as_ref() {
                let mut b = b.clone();
                b.inventory = self.player.borrow().inv.clone();
                let e = mc_core::entity::Entity::Player(b);
                crate::entity_render::set_camera_entity(true);
                crate::container_screens::horse::draw_entity(ctx, &e, x + 43, y + 45, 20.0, (x + 43 - mouse_x) as f32, (y + 45 - 30 - mouse_y) as f32);
                crate::entity_render::set_camera_entity(false);
            }
        }
    }

    /// `renderLabels`: the tab's name.
    fn render_labels(&mut self, ctx: &mut Ctx, _mouse_x: i32, _mouse_y: i32) {
        let tab = &TABS[selected_tab() as usize];
        if tab.tooltips {
            let t = ctx.lang.translate(&format!("itemGroup.{}", tab.name));
            ctx.font.draw(&mut ctx.res, &mut ctx.tess, &t, 8, 6, 4210752, false);
        }
    }

    /// `renderTooltip(ItemStack, x, y)`: in the search tab with the item's tab as the second line.
    fn render_item_tooltip(&mut self, ctx: &mut Ctx, stack: &ItemStack, x: i32, y: i32) {
        if selected_tab() == SEARCH_TAB {
            let mut lines = item_render::tooltip(stack, ctx.options.advanced_item_tooltips, &ctx.lang);
            if let Some(t) = tab_of(stack) {
                let name = ctx.lang.translate(&format!("itemGroup.{}", TABS[t as usize].name));
                lines.insert(1, format!("\u{a7}l\u{a7}9{name}"));
            }
            let rarity = item_render::rarity(stack);
            for (i, l) in lines.iter_mut().enumerate() {
                *l = if i == 0 { format!("\u{a7}{:x}{l}", rarity) } else { format!("\u{a7}7{l}") };
            }
            container::render_tooltip(ctx, &mut self.st, &lines, x, y);
        } else {
            let lines = container::item_tooltip_lines(ctx, stack);
            container::render_tooltip(ctx, &mut self.st, &lines, x, y);
        }
    }
}

impl Screen for CreativeScreen {
    fn wants_preview(&self) -> bool {
        true
    }

    fn set_preview(&mut self, body: Option<Box<mc_core::entity::PlayerEntity>>) {
        self.preview = body;
    }

    /// `init()`: the panel, the search field, the selected tab again.
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.st.init(width, height);
        // PlayerInventoryScreen.init: with status effects the panel moves right
        self.has_effects = crate::inventory_screen::shift_for_effects(&mut self.st, &self.player.borrow().effects);
        let mut f = TextField::new(self.st.x + 82, self.st.y + 6, 89, 9);
        f.set_max_length(15);
        f.has_border = false;
        f.visible = false;
        f.editable_color = 16777215;
        self.search = f;
        let tab = selected_tab();
        SELECTED_TAB.with(|t| t.set(-1));
        self.set_selected_tab(ctx, tab);
        self.player.borrow_mut().menu_screen = true;
        self.player.borrow_mut().creative_attach();
    }

    fn repeat_events(&self) -> bool {
        true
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

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, delta: f32) {
        // handleMouse: the wheel scrolls the list
        for d in std::mem::take(&mut ctx.wheel) {
            if self.has_scrollbar() {
                let rows = self.items.len() as i32 / 9 - 5 + 1;
                let d = d.signum();
                self.scroll_position = (self.scroll_position as f64 - d as f64 / rows as f64) as f32;
                self.scroll_position = self.scroll_position.clamp(0.0, 1.0);
                self.scroll_items(self.scroll_position);
            }
        }
        let down = ctx.ui_mouse_down;
        let (x0, y0) = (self.st.x + 175, self.st.y + 18);
        let (x1, y1) = (x0 + 14, y0 + 112);
        if !self.is_mouse_button_down && down && mouse_x >= x0 && mouse_y >= y0 && mouse_x < x1 && mouse_y < y1 {
            self.has_scroll_bar = self.has_scrollbar();
        }
        if !down {
            self.has_scroll_bar = false;
        }
        self.is_mouse_button_down = down;
        if self.has_scroll_bar {
            self.scroll_position = ((mouse_y - y0) as f32 - 7.5) / ((y1 - y0) as f32 - 15.0);
            self.scroll_position = self.scroll_position.clamp(0.0, 1.0);
            self.scroll_items(self.scroll_position);
        }
        render_background(ctx, self.st.width, self.st.height);
        self.render_container(ctx, mouse_x, mouse_y, delta);
        if self.has_effects {
            let effects = self.player.borrow().effects.clone();
            crate::inventory_screen::draw_status_effects(ctx, &self.st, &effects);
        }
        for tab in 0..12 {
            if self.render_tab_tooltip_if_hovered(ctx, tab, mouse_x, mouse_y) {
                break;
            }
        }
        if selected_tab() == INVENTORY_TAB && self.st.is_mouse_in_region(173, 112, 16, 16, mouse_x, mouse_y) {
            let t = ctx.lang.translate("inventory.binSlot");
            container::render_tooltip(ctx, &mut self.st, &[t], mouse_x, mouse_y);
        }
        unsafe {
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
            gl::Disable(gl::LIGHTING);
        }
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        if button == 0 {
            let (rx, ry) = (mouse_x - self.st.x, mouse_y - self.st.y);
            if (0..12).any(|t| self.is_mouse_over_tab(t, rx, ry)) {
                return Action::None;
            }
        }
        self.container_mouse_clicked(ctx, mouse_x, mouse_y, button);
        Action::None
    }

    fn mouse_released(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) {
        if button == 0 {
            let (rx, ry) = (mouse_x - self.st.x, mouse_y - self.st.y);
            if let Some(t) = (0..12).find(|&t| self.is_mouse_over_tab(t, rx, ry)) {
                self.set_selected_tab(ctx, t);
                return;
            }
        }
        self.container_mouse_released(ctx, mouse_x, mouse_y, button);
    }

    fn mouse_dragged(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) {
        self.container_mouse_dragged(ctx, mouse_x, mouse_y, button);
    }

    /// `InventoryMenuScreen.shouldPauseGame()`: false.
    fn pauses_game(&self) -> bool {
        false
    }

    /// `keyPressed(chr, key)`.
    fn key_pressed(&mut self, ctx: &mut Ctx, chr: char, key: i32) -> Action {
        let close = if selected_tab() != SEARCH_TAB {
            if ctx.keys_down.contains(&ctx.options.keys[10].code) {
                self.set_selected_tab(ctx, SEARCH_TAB);
                false
            } else {
                self.container_key_pressed(ctx, key)
            }
        } else {
            if self.scrolling {
                self.scrolling = false;
                self.search.set_text(&ctx.font, "");
            }
            if self.move_hovered_slot_to_hotbar(key) {
                false
            } else if self.search.key_pressed(ctx, chr, key) {
                self.do_search(ctx);
                false
            } else {
                self.container_key_pressed(ctx, key)
            }
        };
        if close {
            Action::Close
        } else {
            Action::None
        }
    }

    /// `removed()` after `player.closeMenu()`.
    fn removed(&mut self) {
        self.player.borrow_mut().close_menu();
        self.player.borrow_mut().creative_detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::container::pack_click_data;
    use crate::player::SandboxPlayer;
    use std::rc::Rc;

    fn screen() -> CreativeScreen {
        let player = Rc::new(RefCell::new(SandboxPlayer::new()));
        let mut s = CreativeScreen::new(player);
        s.items = TABS[0].items.iter().map(item_render::stack_of).collect();
        s.scroll_items(0.0);
        s
    }

    fn cursor(s: &CreativeScreen) -> Option<(i32, i32)> {
        s.player.borrow().inv.cursor.as_ref().map(|c| (c.id, c.size))
    }

    fn hotbar(s: &CreativeScreen, i: usize) -> Option<(i32, i32)> {
        s.player.borrow().inv.items[i].as_ref().map(|c| (c.id, c.size))
    }

    #[test]
    fn list_clicks_follow_the_creative_rules() {
        let mut s = screen();
        s.click_slot(Some(0), 0, 0, 0);
        assert_eq!(cursor(&s), Some((1, 1)), "a left click takes one");
        s.click_slot(Some(0), 0, 0, 0);
        assert_eq!(cursor(&s), Some((1, 2)), "the same item adds one");
        s.click_slot(Some(0), 0, 1, 0);
        assert_eq!(cursor(&s), Some((1, 1)), "a right click takes one away");
        s.click_slot(Some(1), 1, 0, 0);
        assert_eq!(cursor(&s), None, "another item clears the cursor");
        s.click_slot(Some(1), 1, 0, 1);
        assert_eq!(cursor(&s), Some((2, 64)), "a shift click takes a full stack");
        s.click_slot(Some(45), 45, 0, 0);
        assert_eq!((hotbar(&s, 0), cursor(&s)), (Some((2, 64)), Some((46, 64))), "swapped with the hotbar's TNT");
        s.click_slot(None, -999, 0, 0);
        assert_eq!(cursor(&s), None);
        assert_eq!(s.player.borrow().drops.iter().map(|d| (d.id, d.size)).collect::<Vec<_>>(), vec![(46, 64)], "dropped outside");
        assert_eq!(s.player.borrow().stat_drops, 1, "the client's own dropItem counts the statistic");
        s.click_slot(Some(2), 2, 2, 2);
        assert_eq!(hotbar(&s, 2), Some((3, 64)), "hotbar key 3 over the list: a full stack into slot 3");
        s.click_slot(Some(46), 46, 0, 1);
        assert_eq!(hotbar(&s, 1), None, "a shift click on the hotbar deletes the stack");
    }

    fn creative_packets(s: &CreativeScreen) -> Vec<(i32, Option<(i32, i32)>)> {
        s.player
            .borrow()
            .net_out
            .iter()
            .filter_map(|o| match o {
                crate::player::NetOut::Creative { slot, item } => Some((*slot, item.as_ref().map(|i| (i.id, i.size)))),
                _ => None,
            })
            .collect()
    }

    /// In a server game the creative screen tells the server with `CreativeMenuSlotPacket`s (`addItemToCreativeMenu`): the hotbar slot
    /// clicked (menu slot 45 + k is player slot 36 + k), a thrown stack as slot -1, the slots the player's own menu changed.
    #[test]
    fn a_server_game_sends_the_creative_slots() {
        let mut s = screen();
        s.player.borrow_mut().net = true;
        s.player.borrow_mut().inv.items.iter_mut().for_each(|x| *x = None);
        // opening: the listener is told every slot (nothing is there yet)
        s.player.borrow_mut().creative_attach();
        assert!(creative_packets(&s).is_empty());
        s.click_slot(Some(1), 1, 0, 1);
        s.click_slot(Some(46), 46, 0, 0);
        assert_eq!(creative_packets(&s), vec![(37, Some((2, 64)))], "the stack went to hotbar slot 1 (player slot 37)");
        s.click_slot(Some(2), 2, 0, 1);
        s.click_slot(None, -999, 0, 0);
        assert_eq!(creative_packets(&s).last(), Some(&(-1, Some((3, 64)))), "a thrown stack is slot -1");
        // a drag over the hotbar ends with the nine slots
        s.player.borrow_mut().inv.cursor = Some(ItemStack::new(1, 64, 0));
        let before = creative_packets(&s).len();
        s.click_slot(None, -999, pack_click_data(0, 0), 5);
        for i in 48..51 {
            s.click_slot(Some(i), i as i32, pack_click_data(1, 0), 5);
        }
        s.click_slot(None, -999, pack_click_data(2, 0), 5);
        let sent = creative_packets(&s);
        assert_eq!(sent.len() - before, 9 + 3, "the three hotbar slots dragged over, then all nine at the end of the drag");
        assert_eq!(sent[sent.len() - 9..].iter().map(|p| p.0).collect::<Vec<_>>(), (36..45).collect::<Vec<_>>());
    }

    /// The listener only sends what changed since it last told the server.
    #[test]
    fn the_creative_listener_sends_changed_slots_once() {
        let player = Rc::new(RefCell::new(SandboxPlayer::new()));
        let mut p = player.borrow_mut();
        p.net = true;
        p.inv.items.iter_mut().for_each(|x| *x = None);
        p.inv.items[0] = Some(ItemStack::new(4, 8, 0));
        p.creative_attach();
        p.creative_update_listeners();
        let sent: Vec<_> = p.net_out.iter().map(|o| format!("{o:?}")).collect();
        assert_eq!(sent.len(), 1, "{sent:?}");
        p.inv.items[0].as_mut().unwrap().size = 9;
        p.creative_update_listeners();
        assert_eq!(p.net_out.len(), 2, "a changed size is sent again");
        p.creative_detach();
        p.inv.items[0] = None;
        p.creative_update_listeners();
        assert_eq!(p.net_out.len(), 2, "no listener, no packet");
    }

    #[test]
    fn dragging_over_the_hotbar_splits_the_cursor() {
        let mut s = screen();
        {
            let mut p = s.player.borrow_mut();
            for i in 3..6 {
                p.inv.items[i] = None;
            }
            p.inv.cursor = Some(ItemStack::new(1, 64, 0));
        }
        s.click_slot(None, -999, pack_click_data(0, 0), 5);
        for i in 48..51 {
            s.click_slot(Some(i), i as i32, pack_click_data(1, 0), 5);
        }
        s.click_slot(None, -999, pack_click_data(2, 0), 5);
        assert_eq!((3..6).map(|i| hotbar(&s, i)).collect::<Vec<_>>(), vec![Some((1, 21)); 3]);
        assert_eq!(cursor(&s), Some((1, 1)));
    }

    #[test]
    fn scrolling_shows_the_last_rows() {
        let mut s = screen();
        s.items = (0..100).map(|i| ItemStack::new(1, 1, i)).collect();
        s.scroll_items(1.0);
        // 100 / 9 - 5 + 1 = 7 rows to scroll: (int)(1.0 * 7 + 0.5) = 7, the first shown is item 63
        assert_eq!(inv_get(0).map(|x| x.metadata), Some(63));
        assert_eq!(inv_get(36).map(|x| x.metadata), Some(99));
        assert_eq!(inv_get(37).map(|x| x.metadata), None);
    }

    #[test]
    fn survival_shift_click_uses_the_ported_menu() {
        let player = Rc::new(RefCell::new(SandboxPlayer::new()));
        player.borrow_mut().creative = false;
        let mut s = crate::inventory_screen::InventoryScreen::new(player.clone());
        s.click_slot(Some(36), 36, 0, 1);
        let p = player.borrow();
        assert!(p.inv.items[0].is_none());
        assert_eq!(p.inv.items[9].as_ref().map(|x| (x.id, x.size)), Some((46, 64)));
    }
}
