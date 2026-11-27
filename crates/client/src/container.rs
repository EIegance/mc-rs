//! `InventoryMenuScreen` (the container screen base): the slots, the hover highlight, the item under the cursor,
//! tooltips, and the mouse logic (clicks, shift clicks, click-dragging, double clicks, the hotbar keys) that turns
//! input into `clickSlot(slot, id, clickData, actionType)` calls. The touchscreen paths are not ported (the option
//! is ignored: the mouse paths run).

// Signatures mirror the original methods (vanilla passes many ints).
#![allow(clippy::too_many_arguments)]

use crate::gui;
use crate::item_render::{self, lighting, ItemRenderer, RESCALE_NORMAL};
use crate::player::{same_tag, SharedPlayer};
use crate::Ctx;
use mc_core::item::ItemStack;
use render_gl::gl;

/// `InventoryMenuScreen`'s fields.
pub struct ContainerState {
    pub width: i32,
    pub height: i32,
    pub x: i32,
    pub y: i32,
    pub background_width: i32,
    pub background_height: i32,
    pub hovered: Option<usize>,
    /// `draggedInvSlots` (a set; insertion order, which no result depends on).
    pub dragged_slots: Vec<usize>,
    pub is_dragging_item: bool,
    click_drag_mode: i32,
    click_drag_button: i32,
    cancel_next_mouse_release: bool,
    dragged_item_remainder: i32,
    last_button_click_time: i64,
    clicked_slot: Option<usize>,
    last_clicked_button: i32,
    is_double_clicking: bool,
    shift_clicked_item: Option<ItemStack>,
    /// `ITEM_RENDERER`.
    pub items: ItemRenderer,
    /// `GuiElement.drawOffset`.
    pub draw_offset: f32,
    /// MOUSETWEAKS: the drag and wheel state (idle unless the extension acts).
    pub mt: crate::mouse_tweaks::DragState,
}

impl ContainerState {
    pub fn new() -> Self {
        Self {
            width: 0,
            height: 0,
            x: 0,
            y: 0,
            background_width: 176,
            background_height: 166,
            hovered: None,
            dragged_slots: Vec::new(),
            is_dragging_item: false,
            click_drag_mode: 0,
            click_drag_button: 0,
            cancel_next_mouse_release: true,
            dragged_item_remainder: 0,
            last_button_click_time: 0,
            clicked_slot: None,
            last_clicked_button: 0,
            is_double_clicking: false,
            shift_clicked_item: None,
            items: ItemRenderer::default(),
            draw_offset: 0.0,
            mt: Default::default(),
        }
    }

    /// `init()`: the panel centred.
    pub fn init(&mut self, width: i32, height: i32) {
        self.width = width;
        self.height = height;
        self.x = (width - self.background_width) / 2;
        self.y = (height - self.background_height) / 2;
    }

    /// `isMouseInRegion(x, y, width, height, mouseX, mouseY)` (relative to the panel).
    pub fn is_mouse_in_region(&self, x: i32, y: i32, w: i32, h: i32, mouse_x: i32, mouse_y: i32) -> bool {
        let (mx, my) = (mouse_x - self.x, mouse_y - self.y);
        mx >= x - 1 && mx < x + w + 1 && my >= y - 1 && my < y + h + 1
    }
}

impl Default for ContainerState {
    fn default() -> Self {
        Self::new()
    }
}

/// `InventoryMenu.canClickDragInto(slot, item, stackable)` for a slot holding `slot_item`.
pub fn can_click_drag_into(slot_item: Option<&ItemStack>, item: Option<&ItemStack>, stackable: bool) -> bool {
    let mut ok = slot_item.is_none();
    if let (Some(s), Some(it)) = (slot_item, item) {
        if it.id == s.id && it.metadata == s.metadata && same_tag(s, it) {
            ok |= s.size + if stackable { 0 } else { it.size } <= it.max_size();
        }
    }
    ok
}

/// `InventoryMenu.updateClickDragStackSize(slots, mode, item, stackSize)`.
pub fn update_click_drag_stack_size(slots: usize, mode: i32, item: &mut ItemStack, stack_size: i32) {
    match mode {
        0 => item.size = (item.size as f32 / slots as f32).floor() as i32,
        1 => item.size = 1,
        _ => {}
    }
    item.size += stack_size;
}

/// `InventoryMenu.packClickData(stage, mode)`.
pub fn pack_click_data(stage: i32, mode: i32) -> i32 {
    stage & 3 | (mode & 3) << 2
}

pub fn is_shift_down(ctx: &Ctx) -> bool {
    ctx.keys_down.contains(&42) || ctx.keys_down.contains(&54)
}

pub fn is_control_down(ctx: &Ctx) -> bool {
    ctx.keys_down.contains(&29) || ctx.keys_down.contains(&157)
}

/// `GuiElement.fillGradient` with the element's `drawOffset`.
pub fn fill_gradient(ctx: &mut Ctx, offset: f32, x1: i32, y1: i32, x2: i32, y2: i32, c1: i32, c2: i32) {
    gui::fill_gradient(&mut ctx.tess, offset, x1, y1, x2, y2, c1, c2);
}

/// `renderTooltip(List<String> tooltip, x, y)`.
pub fn render_tooltip(ctx: &mut Ctx, st: &mut ContainerState, lines: &[String], x: i32, y: i32) {
    if lines.is_empty() {
        return;
    }
    unsafe { gl::Disable(RESCALE_NORMAL) };
    lighting::turn_off();
    unsafe {
        gl::Disable(gl::LIGHTING);
        gl::Disable(gl::DEPTH_TEST);
    }
    let mut w = 0;
    for l in lines {
        w = w.max(ctx.font.width(l));
    }
    let mut tx = x + 12;
    let mut ty = y - 12;
    let mut h = 8;
    if lines.len() > 1 {
        h += 2 + (lines.len() as i32 - 1) * 10;
    }
    if tx + w > st.width {
        tx -= 28 + w;
    }
    if ty + h + 6 > st.height {
        ty = st.height - h - 6;
    }
    st.draw_offset = 300.0;
    st.items.z_offset = 300.0;
    let o = st.draw_offset;
    let bg = -267386864;
    fill_gradient(ctx, o, tx - 3, ty - 4, tx + w + 3, ty - 3, bg, bg);
    fill_gradient(ctx, o, tx - 3, ty + h + 3, tx + w + 3, ty + h + 4, bg, bg);
    fill_gradient(ctx, o, tx - 3, ty - 3, tx + w + 3, ty + h + 3, bg, bg);
    fill_gradient(ctx, o, tx - 4, ty - 3, tx - 3, ty + h + 3, bg, bg);
    fill_gradient(ctx, o, tx + w + 3, ty - 3, tx + w + 4, ty + h + 3, bg, bg);
    let b1 = 1347420415;
    let b2 = (b1 & 16711422) >> 1 | b1 & 0xFF000000u32 as i32;
    fill_gradient(ctx, o, tx - 3, ty - 3 + 1, tx - 3 + 1, ty + h + 3 - 1, b1, b2);
    fill_gradient(ctx, o, tx + w + 2, ty - 3 + 1, tx + w + 3, ty + h + 3 - 1, b1, b2);
    fill_gradient(ctx, o, tx - 3, ty - 3, tx + w + 3, ty - 3 + 1, b1, b1);
    fill_gradient(ctx, o, tx - 3, ty + h + 2, tx + w + 3, ty + h + 3, b2, b2);
    for (i, l) in lines.iter().enumerate() {
        ctx.font.draw_with_shadow(&mut ctx.res, &mut ctx.tess, l, tx, ty, -1);
        if i == 0 {
            ty += 2;
        }
        ty += 10;
    }
    st.draw_offset = 0.0;
    st.items.z_offset = 0.0;
    unsafe {
        gl::Enable(gl::LIGHTING);
        gl::Enable(gl::DEPTH_TEST);
    }
    lighting::turn_on();
    unsafe { gl::Enable(RESCALE_NORMAL) };
}

/// `renderTooltip(ItemStack, x, y)`: the first line in the rarity's colour, the others grey.
pub fn item_tooltip_lines(ctx: &Ctx, stack: &ItemStack) -> Vec<String> {
    let mut lines = item_render::tooltip(stack, ctx.options.advanced_item_tooltips, &ctx.lang);
    let rarity = item_render::rarity(stack);
    for (i, l) in lines.iter_mut().enumerate() {
        *l = if i == 0 { format!("\u{a7}{:x}{l}", rarity) } else { format!("\u{a7}7{l}") };
    }
    lines
}

/// A container screen: its slots, its click handling and its background (the subclass methods of
/// `InventoryMenuScreen`); the base behaviour is in the provided methods.
/// `craft_shift_into_grid` is on (the player's own choice, in single player and on every server) and the server announced the grid shift-click
/// (`MCRS|Ext`; the single-player server always does): the only case a client asks for it.
pub fn craft_grid_wanted() -> bool {
    crate::ext_options::craft_shift_into_grid() && mc_core::menu::craft_shift_announced()
}

pub trait Container {
    fn st(&mut self) -> &mut ContainerState;
    fn st_ref(&self) -> &ContainerState;
    fn player(&self) -> SharedPlayer;
    fn slot_count(&self) -> usize;
    /// `slot.x`, `slot.y`.
    fn slot_pos(&self, i: usize) -> (i32, i32);
    /// `slot.getItem()`.
    fn slot_item(&self, i: usize) -> Option<ItemStack>;
    /// `slot.index`.
    fn slot_index(&self, i: usize) -> i32;
    /// `slot.getTexture()` (an items-atlas sprite drawn in an empty slot).
    fn slot_texture(&self, _i: usize) -> Option<&'static str> {
        None
    }
    fn slot_max_stack(&self, _i: usize) -> i32 {
        64
    }
    /// `slot.isActive()`.
    fn slot_active(&self, _i: usize) -> bool {
        true
    }
    fn slot_allows(&self, _i: usize, _s: &ItemStack) -> bool {
        true
    }
    /// `menu.canClickDragInto(slot)`.
    fn menu_can_click_drag_into(&self, _i: usize) -> bool {
        true
    }
    /// `menu.canRemoveForPickupAll(null, slot)`.
    fn menu_can_remove_for_pickup_all(&self, _i: usize) -> bool {
        true
    }
    /// `clickSlot(actualSlot, slot, clickData, actionType)`.
    fn click_slot(&mut self, slot: Option<usize>, id: i32, click_data: i32, action: i32);
    /// The button of a shift-click (`craft_shift_into_grid`): in a crafting table an inventory stack asks the server for the grid first (button 2),
    /// when the setting is on and the server announced it; anything else keeps the vanilla button.
    fn shift_button(&self, id: i32, button: i32) -> i32 {
        let player = self.player();
        let p = player.borrow();
        // (the survival inventory screen has no open container: its menu is the player's own, whose main + hotbar slots are 9..45;
        // its 2x2 grid has a switch of its own, default off, user 2026-11-07: moving items from the hotbar to the inventory "just
        // throws them in the crafting area")
        let range = match p.open.as_ref() {
            Some(o) if matches!(o.menu.kind, mc_core::menu::MenuKind::CraftingTable(..)) => 10..46,
            None if p.menu_screen && !p.creative && crate::ext_options::craft_shift_into_inv_grid() => 9..45,
            _ => 0..0,
        };
        if p.net && range.contains(&id) && craft_grid_wanted() {
            mc_core::menu::CRAFT_SHIFT_BUTTON
        } else {
            button
        }
    }
    fn render_menu_background(&mut self, ctx: &mut Ctx, delta: f32, mouse_x: i32, mouse_y: i32);
    fn render_labels(&mut self, _ctx: &mut Ctx, _mouse_x: i32, _mouse_y: i32) {}
    /// `Screen.render`'s buttons (drawn before the slots; the screens with buttons of their own override this).
    fn render_buttons(&mut self, _ctx: &mut Ctx, _mouse_x: i32, _mouse_y: i32) {}
    /// What a subclass draws after `InventoryMenuScreen.render` (`VillagerScreen.render`'s offer items and tooltips).
    fn render_overlay(&mut self, _ctx: &mut Ctx, _mouse_x: i32, _mouse_y: i32) {}
    /// `renderTooltip(ItemStack, x, y)`.
    fn render_item_tooltip(&mut self, ctx: &mut Ctx, stack: &ItemStack, x: i32, y: i32) {
        let lines = item_tooltip_lines(ctx, stack);
        render_tooltip(ctx, self.st(), &lines, x, y);
    }

    fn cursor(&self) -> Option<ItemStack> {
        self.player().borrow().inv.cursor.clone()
    }

    fn is_mouse_over_slot(&self, i: usize, mouse_x: i32, mouse_y: i32) -> bool {
        let (x, y) = self.slot_pos(i);
        self.st_ref().is_mouse_in_region(x, y, 16, 16, mouse_x, mouse_y)
    }

    /// `getSlot(x, y)`.
    fn slot_at(&self, mouse_x: i32, mouse_y: i32) -> Option<usize> {
        (0..self.slot_count()).find(|&i| self.is_mouse_over_slot(i, mouse_x, mouse_y))
    }

    /// `InventoryMenuScreen.render(mouseX, mouseY, tickDelta)` (after `renderBackground`, which the caller does).
    fn render_container(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, delta: f32) {
        let (x, y) = (self.st_ref().x, self.st_ref().y);
        self.render_menu_background(ctx, delta, mouse_x, mouse_y);
        unsafe { gl::Disable(RESCALE_NORMAL) };
        lighting::turn_off();
        unsafe {
            gl::Disable(gl::LIGHTING);
            gl::Disable(gl::DEPTH_TEST);
        }
        // super.render: the buttons
        self.render_buttons(ctx, mouse_x, mouse_y);
        lighting::turn_on_gui();
        unsafe {
            gl::PushMatrix();
            gl::Translatef(x as f32, y as f32, 0.0);
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
            gl::Enable(RESCALE_NORMAL);
        }
        self.st().hovered = None;
        unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
        for i in 0..self.slot_count() {
            self.render_slot(ctx, i);
            if self.is_mouse_over_slot(i, mouse_x, mouse_y) && self.slot_active(i) {
                self.st().hovered = Some(i);
                unsafe {
                    gl::Disable(gl::LIGHTING);
                    gl::Disable(gl::DEPTH_TEST);
                }
                let (sx, sy) = self.slot_pos(i);
                let o = self.st_ref().draw_offset;
                fill_gradient(ctx, o, sx, sy, sx + 16, sy + 16, -2130706433, -2130706433);
                unsafe {
                    gl::Enable(gl::LIGHTING);
                    gl::Enable(gl::DEPTH_TEST);
                }
            }
        }
        self.render_labels(ctx, mouse_x, mouse_y);
        // the sort buttons (EXT-SORT-7; only with Inventory Sorting and Sort Buttons on: otherwise nothing here runs)
        let sort_tip = if crate::inv_sort::buttons_on() { self.render_sort_buttons(ctx, mouse_x, mouse_y) } else { None };
        // the wheel over a slot (MOUSETWEAKS; what a sort button took is gone from `ctx.wheel`)
        if !ctx.wheel.is_empty() && self.st_ref().hovered.is_some() && self.cursor().is_none() && self.mt_allowed() {
            let cfg = crate::mouse_tweaks::Config::current();
            if cfg.wheel != crate::mouse_tweaks::WheelMode::Off {
                let events = std::mem::take(&mut ctx.wheel);
                let hovered = self.st_ref().hovered;
                let st = self.st();
                if st.mt.wheel_slot != hovered {
                    st.mt.wheel_slot = hovered;
                    st.mt.wheel_acc = 0;
                }
                let n = crate::mouse_tweaks::take_notches(&mut st.mt.wheel_acc, &events);
                if n != 0 {
                    self.mt_wheel(cfg, n);
                }
            }
        }
        if let Some(mut cursor) = self.cursor() {
            let mut info = None;
            let (dragging, n) = (self.st_ref().is_dragging_item, self.st_ref().dragged_slots.len());
            if dragging && n > 1 {
                cursor.size = self.st_ref().dragged_item_remainder;
                if cursor.size == 0 {
                    info = Some("\u{a7}e0".to_string());
                }
            }
            self.draw_item(ctx, &cursor, mouse_x - x - 8, mouse_y - y - 8, info.as_deref());
        }
        unsafe { gl::PopMatrix() };
        // (a screen whose overlay draws item icons of its own - the stonecutter's cuts - gets the slot tooltip after them: it is drawn without depth, so
        // anything drawn later would cover it)
        let late = self.tooltips_after_overlay();
        if !late {
            self.render_slot_tooltips(ctx, mouse_x, mouse_y, sort_tip.clone());
        }
        unsafe {
            gl::Enable(gl::LIGHTING);
            gl::Enable(gl::DEPTH_TEST);
        }
        lighting::turn_on();
        lighting::LEFT_ON.store(true, std::sync::atomic::Ordering::Relaxed);
        self.render_overlay(ctx, mouse_x, mouse_y);
        if late {
            self.render_slot_tooltips(ctx, mouse_x, mouse_y, sort_tip);
            unsafe {
                gl::Enable(gl::LIGHTING);
                gl::Enable(gl::DEPTH_TEST);
            }
            lighting::turn_on();
        }
    }

    /// Whether the slot tooltip is drawn after [`Self::render_overlay`] (the overlay draws item icons that would cover it).
    fn tooltips_after_overlay(&self) -> bool {
        false
    }

    /// The tooltip of the hovered slot (only with an empty cursor) and the sort button's.
    fn render_slot_tooltips(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, sort_tip: Option<String>) {
        if self.cursor().is_none() {
            if let Some(h) = self.st_ref().hovered {
                if let Some(stack) = self.slot_item(h) {
                    self.render_item_tooltip(ctx, &stack, mouse_x, mouse_y);
                }
            }
        }
        if let Some(tip) = sort_tip {
            render_tooltip(ctx, self.st(), &[tip], mouse_x, mouse_y);
        }
    }

    /// `drawItem(item, x, y, itemInfo)`: the stack under the cursor.
    fn draw_item(&mut self, ctx: &mut Ctx, stack: &ItemStack, x: i32, y: i32, info: Option<&str>) {
        unsafe { gl::Translatef(0.0, 0.0, 32.0) };
        let st = self.st();
        st.draw_offset = 200.0;
        st.items.z_offset = 200.0;
        st.items.render_gui_item_with_glint(ctx, Some(stack), x, y);
        st.items.render_gui_item_decoration(ctx, Some(stack), x, y, info);
        st.draw_offset = 0.0;
        st.items.z_offset = 0.0;
    }

    /// `renderSlot(slot)`.
    fn render_slot(&mut self, ctx: &mut Ctx, i: usize) {
        let (sx, sy) = self.slot_pos(i);
        let mut stack = self.slot_item(i);
        let mut highlight = false;
        let mut info: Option<String> = None;
        let cursor = self.cursor();
        let dragged = self.st_ref().is_dragging_item && self.st_ref().dragged_slots.contains(&i);
        if let (true, Some(cur)) = (dragged, cursor.as_ref()) {
            if self.st_ref().dragged_slots.len() == 1 {
                return;
            }
            if can_click_drag_into(stack.as_ref(), Some(cur), true) && self.menu_can_click_drag_into(i) {
                let mut s = cur.copy();
                highlight = true;
                let n = self.st_ref().dragged_slots.len();
                let mode = self.st_ref().click_drag_mode;
                update_click_drag_stack_size(n, mode, &mut s, stack.as_ref().map_or(0, |s| s.size));
                if s.size > s.max_size() {
                    info = Some(format!("\u{a7}e{}", s.max_size()));
                    s.size = s.max_size();
                }
                if s.size > self.slot_max_stack(i) {
                    info = Some(format!("\u{a7}e{}", self.slot_max_stack(i)));
                    s.size = self.slot_max_stack(i);
                }
                stack = Some(s);
            } else {
                self.st().dragged_slots.retain(|&d| d != i);
                self.update_dragged_stack_remainder();
            }
        }
        {
            let st = self.st();
            st.draw_offset = 100.0;
            st.items.z_offset = 100.0;
        }
        let mut skip = false;
        if stack.is_none() {
            if let Some(tex) = self.slot_texture(i) {
                unsafe { gl::Disable(gl::LIGHTING) };
                let uv = ctx.bind_atlas_sprite(1, Some(tex));
                draw_sprite(sx, sy, 16, 16, self.st_ref().draw_offset, uv);
                unsafe { gl::Enable(gl::LIGHTING) };
                skip = true;
            }
        }
        if !skip {
            if highlight {
                gui::fill(&mut ctx.tess, sx, sy, sx + 16, sy + 16, -2130706433);
            }
            unsafe { gl::Enable(gl::DEPTH_TEST) };
            let st = self.st();
            st.items.render_gui_item_with_glint(ctx, stack.as_ref(), sx, sy);
            st.items.render_gui_item_decoration(ctx, stack.as_ref(), sx, sy, info.as_deref());
        }
        let st = self.st();
        st.items.z_offset = 0.0;
        st.draw_offset = 0.0;
    }

    /// `updateDraggedStackRemainder()`.
    fn update_dragged_stack_remainder(&mut self) {
        let Some(cur) = self.cursor() else { return };
        if !self.st_ref().is_dragging_item {
            return;
        }
        let mut rem = cur.size;
        let slots = self.st_ref().dragged_slots.clone();
        let mode = self.st_ref().click_drag_mode;
        for &s in &slots {
            let mut c = cur.copy();
            let have = self.slot_item(s).map_or(0, |x| x.size);
            update_click_drag_stack_size(slots.len(), mode, &mut c, have);
            if c.size > c.max_size() {
                c.size = c.max_size();
            }
            if c.size > self.slot_max_stack(s) {
                c.size = self.slot_max_stack(s);
            }
            rem -= c.size - have;
        }
        self.st().dragged_item_remainder = rem;
    }

    /// `mouseClicked(mouseX, mouseY, button)`.
    fn container_mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) {
        // (a sort in progress holds the player's own clicks: its plan is made for the window as it is)
        if self.player().borrow().sort.busy() {
            return;
        }
        // a click on a sort button (EXT-SORT-7): the button takes it
        if crate::inv_sort::buttons_on() && self.sort_button_clicked(ctx, mouse_x, mouse_y, button) {
            return;
        }
        let pick = ctx.options.keys[12].code + 100;
        let is_pick = button == pick;
        // (KEYBIND-MOUSE: the sort and deposit keys bound to a mouse button act on its press; the left, right and pick buttons click slots)
        if button != 0 && button != 1 && !is_pick && self.sort_allowed() {
            let code = crate::mouse_bind::code_of(button);
            self.sort_key_pressed(ctx, code);
            self.deposit_key_pressed(ctx, code);
        }
        let slot = self.slot_at(mouse_x, mouse_y);
        // MOUSETWEAKS: a press that picks up a stack (or shift-clicks one) may start a drag; judged before vanilla's press changes anything
        let mt_cfg = crate::mouse_tweaks::Config::current();
        let mt_was_empty = self.cursor().is_none();
        self.st().mt.stop();
        let mt_press_ok = button == 0 && mt_was_empty && (mt_cfg.collect || mt_cfg.shift_drag) && slot.is_some_and(|s| self.mt_press_ok(s));
        // the middle click sorts (EXT-SORT-7; Middle-Click Sort on): with an empty cursor, in place of the pick-item click, whose rule is in
        // `inv_sort::buttons`: creative keeps its copy on a slot that holds a stack
        if is_pick && crate::inv_sort::middle_on() && self.cursor().is_none() && !self.st_ref().is_dragging_item && self.sort_allowed() && self.middle_click_sort(ctx, slot) {
            let now = ctx.time_ms();
            let st = self.st();
            st.cancel_next_mouse_release = true;
            st.clicked_slot = slot;
            st.last_button_click_time = now;
            st.last_clicked_button = button;
            st.is_double_clicking = false;
            return;
        }
        let now = ctx.time_ms();
        {
            let st = self.st();
            st.is_double_clicking = st.clicked_slot == slot && now - st.last_button_click_time < 250 && st.last_clicked_button == button;
            st.cancel_next_mouse_release = false;
        }
        if button == 0 || button == 1 || is_pick {
            let st = self.st_ref();
            let outside = mouse_x < st.x || mouse_y < st.y || mouse_x >= st.x + st.background_width || mouse_y >= st.y + st.background_height;
            let mut id = slot.map_or(-1, |s| self.slot_index(s));
            if outside {
                id = -999;
            }
            if id != -1 && !self.st_ref().is_dragging_item {
                if self.cursor().is_none() {
                    if is_pick {
                        self.click_slot(slot, id, button, 3);
                    } else {
                        let shift = id != -999 && is_shift_down(ctx);
                        let mut action = 0;
                        if shift {
                            self.st().shift_clicked_item = slot.and_then(|s| self.slot_item(s));
                            action = 1;
                        } else if id == -999 {
                            action = 4;
                        }
                        let button = if action == 1 { self.shift_button(id, button) } else { button };
                        self.click_slot(slot, id, button, action);
                    }
                    self.st().cancel_next_mouse_release = true;
                } else {
                    let st = self.st();
                    st.is_dragging_item = true;
                    st.click_drag_button = button;
                    st.dragged_slots.clear();
                    if button == 0 {
                        st.click_drag_mode = 0;
                    } else if button == 1 {
                        st.click_drag_mode = 1;
                    }
                }
            }
        }
        let st = self.st();
        st.clicked_slot = slot;
        st.last_button_click_time = now;
        st.last_clicked_button = button;
        if mt_press_ok {
            self.mt_pressed(mt_cfg, slot, is_shift_down(ctx), (mouse_x, mouse_y));
        }
    }

    /// `mouseDragged(mouseX, mouseY, button, duration)`.
    fn container_mouse_dragged(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _button: i32) {
        if self.st_ref().mt.kind.is_some() {
            let shift = is_shift_down(ctx);
            self.mt_drag(crate::mouse_tweaks::Config::current(), (mouse_x, mouse_y), shift);
        }
        let slot = self.slot_at(mouse_x, mouse_y);
        let cursor = self.cursor();
        if let (true, Some(s), Some(cur)) = (self.st_ref().is_dragging_item, slot, cursor.as_ref()) {
            if cur.size > self.st_ref().dragged_slots.len() as i32
                && can_click_drag_into(self.slot_item(s).as_ref(), Some(cur), true)
                && self.slot_allows(s, cur)
                && self.menu_can_click_drag_into(s)
            {
                if !self.st_ref().dragged_slots.contains(&s) {
                    self.st().dragged_slots.push(s);
                }
                self.update_dragged_stack_remainder();
            }
        }
    }

    /// `mouseReleased(mouseX, mouseY, button)`.
    fn container_mouse_released(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) {
        self.st().mt.stop();
        if self.player().borrow().sort.busy() {
            return;
        }
        let slot = self.slot_at(mouse_x, mouse_y);
        let st = self.st_ref();
        let outside = mouse_x < st.x || mouse_y < st.y || mouse_x >= st.x + st.background_width || mouse_y >= st.y + st.background_height;
        let mut id = slot.map_or(-1, |s| self.slot_index(s));
        if outside {
            id = -999;
        }
        let double = self.st_ref().is_double_clicking;
        let collect = slot.filter(|&s| double && button == 0 && self.menu_can_remove_for_pickup_all(s));
        if let Some(s) = collect {
            if is_shift_down(ctx) {
                if let Some(shifted) = self.st_ref().shift_clicked_item.clone() {
                    for k in 0..self.slot_count() {
                        // canPickUp is true for every slot here; the same inventory as the double-clicked slot
                        let item = self.slot_item(k);
                        if item.is_some() && self.same_inventory(k, s) && can_click_drag_into(item.as_ref(), Some(&shifted), true) {
                            let idx = self.slot_index(k);
                            self.click_slot(Some(k), idx, button, 1);
                        }
                    }
                }
            } else {
                self.click_slot(slot, id, button, 6);
            }
            let st = self.st();
            st.is_double_clicking = false;
            st.last_button_click_time = 0;
        } else {
            if self.st_ref().is_dragging_item && self.st_ref().click_drag_button != button {
                let st = self.st();
                st.is_dragging_item = false;
                st.dragged_slots.clear();
                st.cancel_next_mouse_release = true;
                return;
            }
            if self.st_ref().cancel_next_mouse_release {
                self.st().cancel_next_mouse_release = false;
                return;
            }
            if self.st_ref().is_dragging_item && !self.st_ref().dragged_slots.is_empty() {
                let mode = self.st_ref().click_drag_mode;
                self.click_slot(None, -999, pack_click_data(0, mode), 5);
                for s in self.st_ref().dragged_slots.clone() {
                    let idx = self.slot_index(s);
                    self.click_slot(Some(s), idx, pack_click_data(1, mode), 5);
                }
                self.click_slot(None, -999, pack_click_data(2, mode), 5);
            } else if self.cursor().is_some() {
                if button == ctx.options.keys[12].code + 100 {
                    self.click_slot(slot, id, button, 3);
                } else {
                    let shift = id != -999 && is_shift_down(ctx);
                    if shift {
                        self.st().shift_clicked_item = slot.and_then(|s| self.slot_item(s));
                    }
                    let button = if shift { self.shift_button(id, button) } else { button };
                    self.click_slot(slot, id, button, if shift { 1 } else { 0 });
                }
            }
        }
        if self.cursor().is_none() {
            self.st().last_button_click_time = 0;
        }
        self.st().is_dragging_item = false;
    }

    /// `var14.inventory == var4.inventory` in the shift double click.
    fn same_inventory(&self, a: usize, b: usize) -> bool;

    /// MOUSETWEAKS acts on this screen: every screen whose clicks are window clicks (packet 102); the creative screen's are not.
    fn mt_allowed(&self) -> bool {
        true
    }

    /// The window as it is now, for the planner.
    fn mt_view(&self) -> crate::mouse_tweaks::View {
        crate::mouse_tweaks::View::of(&self.player().borrow())
    }

    /// Sends planned clicks as a human's: `click_slot` runs each one on the menu and queues its packet.
    fn mt_send(&mut self, clicks: &[crate::mouse_tweaks::Click]) {
        for c in clicks {
            self.click_slot(None, c.id, c.data, c.action);
        }
    }

    /// A press on `slot` (before vanilla's click) may start a drag: a stack in a slot that takes part in the tweaks, nothing running that holds the clicks.
    fn mt_press_ok(&self, slot: usize) -> bool {
        if !self.mt_allowed() || self.player().borrow().sort.busy() || self.slot_item(slot).is_none() || !self.menu_can_remove_for_pickup_all(slot) {
            return false;
        }
        crate::mouse_tweaks::side(&self.mt_view().menu, self.slot_index(slot).max(0) as usize).is_some()
    }

    /// After vanilla's press on `slot` with an empty cursor (judged by [`Self::mt_press_ok`]): a left press that picked a stack up starts T1 (collect), with
    /// Shift (vanilla shift-clicked it) T2.
    fn mt_pressed(&mut self, cfg: crate::mouse_tweaks::Config, slot: Option<usize>, shift: bool, at: (i32, i32)) {
        use crate::mouse_tweaks::DragKind;
        let Some(s) = slot else { return };
        let kind = if shift {
            cfg.shift_drag.then_some(DragKind::Shift)
        } else {
            (cfg.collect && self.cursor().is_some()).then_some(DragKind::Collect)
        };
        if let Some(kind) = kind {
            let st = self.st();
            st.mt.kind = Some(kind);
            st.mt.visited = vec![s];
            st.mt.last = at;
        }
    }

    /// The mouse moved with the button held after a tweak press: each slot passed (the ones between two events too) is handled once.
    fn mt_drag(&mut self, cfg: crate::mouse_tweaks::Config, at: (i32, i32), shift: bool) {
        use crate::mouse_tweaks::DragKind;
        let Some(kind) = self.st_ref().mt.kind else { return };
        if !self.mt_allowed() || self.player().borrow().sort.busy() || (kind == DragKind::Collect && self.cursor().is_none()) {
            self.st().mt.stop();
            return;
        }
        let last = std::mem::replace(&mut self.st().mt.last, at);
        // (Collect needs its switch; Shift also needs the key still down)
        let live = match kind {
            DragKind::Collect => cfg.collect,
            DragKind::Shift => cfg.shift_drag && shift,
        };
        if !live {
            return;
        }
        let slots = crate::mouse_tweaks::slots_on_segment(last, at, |x, y| self.slot_at(x, y).filter(|&s| self.slot_active(s)));
        for s in slots {
            if self.st_ref().mt.visited.contains(&s) {
                continue;
            }
            self.st().mt.visited.push(s);
            if !self.menu_can_remove_for_pickup_all(s) {
                continue;
            }
            let id = self.slot_index(s);
            let view = self.mt_view();
            let plan = match kind {
                DragKind::Collect => crate::mouse_tweaks::plan_collect(&view, id),
                DragKind::Shift => crate::mouse_tweaks::plan_shift(&view, id, self.shift_button(id, 0)),
            };
            if let Some(clicks) = plan {
                self.mt_send(&clicks);
            }
        }
    }

    /// `notches` whole wheel notches (positive = up) over the hovered slot: one item out to the other part or one in, by the wheel's setting, each
    /// notch planned on the window as the one before left it. Stops at the first notch that has no plan.
    fn mt_wheel(&mut self, cfg: crate::mouse_tweaks::Config, notches: i32) {
        use crate::mouse_tweaks::WheelMode;
        let Some(h) = self.st_ref().hovered else { return };
        if cfg.wheel == WheelMode::Off || !self.mt_allowed() || self.player().borrow().sort.busy() || self.cursor().is_some() || self.st_ref().is_dragging_item {
            return;
        }
        if !self.menu_can_remove_for_pickup_all(h) {
            return;
        }
        let out = (notches < 0) == (cfg.wheel == WheelMode::DownOut);
        for _ in 0..notches.abs() {
            let id = self.slot_index(h);
            let view = self.mt_view();
            let plan = if out { crate::mouse_tweaks::plan_push(&view, id) } else { crate::mouse_tweaks::plan_pull(&view, id) };
            match plan {
                Some(clicks) => self.mt_send(&clicks),
                None => break,
            }
        }
    }

    /// `keyPressed(chr, key)`: true when the screen closes (`player.closeMenu()`).
    fn container_key_pressed(&mut self, ctx: &mut Ctx, key: i32) -> bool {
        let close = key == crate::keys::ESCAPE || key == ctx.options.keys[9].code;
        if close {
            // (a sort in progress finishes its current chain first: the cursor is empty before the close packet, which follows its clicks)
            self.player().borrow_mut().sort_before_close();
            // `player.closeMenu()` (the close packet in a server game) comes before the other key handling
            self.player().borrow_mut().net_close();
        }
        if self.player().borrow().sort.busy() {
            // (held: the keys that click are ignored while a sort runs; Escape and the inventory key above still work)
            return close;
        }
        self.move_hovered_slot_to_hotbar(key);
        if let Some(h) = self.st_ref().hovered {
            if self.slot_item(h).is_some() {
                let idx = self.slot_index(h);
                if key == ctx.options.keys[12].code {
                    self.click_slot(Some(h), idx, 0, 3);
                } else if key == ctx.options.keys[8].code {
                    let data = if is_control_down(ctx) { 1 } else { 0 };
                    self.click_slot(Some(h), idx, data, 4);
                }
            }
        }
        // the sort key (EXT-SORT-3; not vanilla): after every vanilla key, so a binding clash always leaves vanilla's function working
        if !close && self.sort_allowed() {
            self.sort_key_pressed(ctx, key);
            self.deposit_key_pressed(ctx, key);
        }
        close
    }

    /// The screen may sort (the creative screen only on its Inventory tab).
    fn sort_allowed(&self) -> bool {
        true
    }

    /// The window slot id under the mouse, `None` outside the slots.
    fn sort_hover(&self) -> Option<i32> {
        self.st_ref().hovered.map(|h| self.slot_index(h))
    }

    /// The sort key: with the extension on, a sort of what the mouse is over (`inv_sort::trigger::press`).
    fn sort_key_pressed(&mut self, ctx: &Ctx, key: i32) {
        let o = &ctx.options;
        // (any other function of the key wins: the pick, the drop, the hotbar numbers and F3 + key)
        let f3 = ctx.keys_down.contains(&crate::keys::F3);
        if !crate::inv_sort::trigger::key_wanted(key, o.keys[crate::inv_sort::KEY_INDEX].code, o.keys[12].code, o.keys[8].code, f3, crate::inv_sort::enabled()) {
            return;
        }
        let hover = self.sort_hover();
        let part = crate::inv_sort::trigger::part_for(&self.player().borrow(), hover);
        if let Some(part) = part {
            // (Shift: Quick Stack / Restock, Ctrl: remember the chest; the table is `trigger::Act`)
            self.sort_act(ctx, part, crate::inv_sort::trigger::Modifier::of(is_shift_down(ctx), is_control_down(ctx)));
        }
    }

    /// An action of the sort key's family on `part` (`Part::Container` or `Part::Player`), from the key, a button or the middle click
    /// (`trigger::do_act`: what it asks for is `trigger::act_for`; the player's layout, the kept slots and the remembered layout are read from
    /// the file at the press).
    fn sort_act(&mut self, ctx: &Ctx, part: crate::inv_sort::executor::Part, m: crate::inv_sort::trigger::Modifier) -> bool {
        let env = crate::inv_sort::trigger::Env {
            game_dir: &ctx.game_dir,
            player: &ctx.local.name,
            scope: crate::inv_sort::store::scope(),
            chest: crate::inv_sort::chest_order(),
            inventory: crate::inv_sort::inventory_order(),
            speed: crate::inv_sort::speed(),
        };
        crate::inv_sort::trigger::do_act(&mut self.player().borrow_mut(), part, m, &env)
    }

    /// Whether this screen has the sort buttons (the creative screen has none).
    fn sort_buttons_shown(&self) -> bool {
        true
    }

    /// The buttons of this screen, relative to the panel.
    fn sort_button_places(&self) -> Vec<crate::inv_sort::buttons::Button> {
        if !self.sort_buttons_shown() {
            return Vec::new();
        }
        let p = self.player();
        let p = p.borrow();
        let sortable = p.open.as_ref().is_some_and(|o| crate::inv_sort::trigger::container_section(&o.menu).is_some());
        let st = self.st_ref();
        crate::inv_sort::buttons::places(p.open.is_some(), sortable, st.background_width, st.background_height)
    }

    /// Draws the sort buttons (inside the panel's matrix) and takes the wheel turns over one; the tooltip text of the hovered button with Option
    /// Hints on.
    fn render_sort_buttons(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32) -> Option<String> {
        use crate::inv_sort::buttons;
        let (rx, ry) = (mouse_x - self.st_ref().x, mouse_y - self.st_ref().y);
        let mut tip = None;
        for b in self.sort_button_places() {
            let hovered = b.contains(rx, ry);
            let key = buttons::order_key(b.which);
            let order = if b.which == buttons::Which::Container { crate::inv_sort::chest_order() } else { crate::inv_sort::inventory_order() };
            if hovered {
                // the wheel over a button changes that section's order (a registry row, so the settings page shows it)
                if let Some(next) = buttons::wheel_order(order, &std::mem::take(&mut ctx.wheel)) {
                    crate::settings_store::with(|s| s.set(key, Some(buttons::word(next))));
                    crate::settings_store::save_if_dirty();
                }
                if crate::settings_store::option_hints() {
                    tip = Some(buttons::tooltip(b.which, &crate::options::GameOptions::key_name(ctx.options.keys[crate::inv_sort::KEY_INDEX].code, &ctx.lang)));
                }
            }
            let order = if b.which == buttons::Which::Container { crate::inv_sort::chest_order() } else { crate::inv_sort::inventory_order() };
            let remembered = b.which == buttons::Which::Container && self.player().borrow().open.as_ref().is_some_and(|o| o.remembered);
            buttons::draw(ctx, &b, hovered, order, remembered);
        }
        tip
    }

    /// A click at the mouse position: true when a sort button took it (left, right; the action of the click's modifier).
    fn sort_button_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> bool {
        let (rx, ry) = (mouse_x - self.st_ref().x, mouse_y - self.st_ref().y);
        let Some(b) = self.sort_button_places().into_iter().find(|b| b.contains(rx, ry)) else { return false };
        let Some(m) = crate::inv_sort::buttons::click_modifier(button, is_shift_down(ctx), is_control_down(ctx)) else { return false };
        // (`Screen.mouseClicked`: a button that took the click plays the GUI click)
        crate::sound::click();
        self.sort_act(ctx, b.which.part(), m);
        self.st().cancel_next_mouse_release = true;
        true
    }

    /// The middle click on `slot` (`None`: no slot): sorts what the mouse is over when there is something to sort. The creative pick-block on a
    /// stack is left to vanilla (`inv_sort::buttons::middle_sorts`).
    fn middle_click_sort(&mut self, ctx: &Ctx, slot: Option<usize>) -> bool {
        let hover = slot.map(|s| self.slot_index(s));
        let has_stack = slot.is_some_and(|s| self.slot_item(s).is_some());
        let part = crate::inv_sort::trigger::middle_part(&self.player().borrow(), hover, has_stack);
        match part {
            Some(part) => self.sort_act(ctx, part, crate::inv_sort::trigger::Modifier::None),
            None => false,
        }
    }

    /// The deposit key (EXT-SORT-9): with the extension on and a container open, the player's items that are not in a kept slot go into it
    /// (Ctrl: all of them, else those the container already holds an item or group of). The sort key wins when both keys are one.
    fn deposit_key_pressed(&mut self, ctx: &Ctx, key: i32) {
        let o = &ctx.options;
        let f3 = ctx.keys_down.contains(&crate::keys::F3);
        if key == o.keys[crate::inv_sort::KEY_INDEX].code
            || !crate::inv_sort::trigger::key_wanted(key, o.keys[crate::inv_sort::DEPOSIT_KEY_INDEX].code, o.keys[12].code, o.keys[8].code, f3, crate::inv_sort::enabled())
        {
            return;
        }
        let ctrl = ctx.keys_down.contains(&29) || ctx.keys_down.contains(&157);
        self.deposit_act(ctx, ctrl);
    }

    /// The deposit (`ctrl`: all of it, Ctrl + the key) of the player's items that are not kept into the open container.
    fn deposit_act(&mut self, ctx: &Ctx, ctrl: bool) {
        let kept = crate::inv_sort::store::kept_slots(&ctx.game_dir, &ctx.local.name);
        let remembered = crate::inv_sort::remember::remembered_of(&self.player().borrow(), &ctx.game_dir, &ctx.local.name, crate::inv_sort::store::scope().as_deref());
        crate::inv_sort::trigger::press_deposit(&mut self.player().borrow_mut(), ctrl, kept, remembered, crate::inv_sort::chest_order(), crate::inv_sort::speed());
    }

    /// `--do sort:WHAT` (EXT-SORT-4): `container` / `player` with an optional `:shift` / `:ctrl` is the action of the sort key (or a sort button)
    /// over that part; `deposit` / `deposit:ctrl` is the deposit key. No mouse: the part is named.
    fn container_script_sort(&mut self, ctx: &Ctx, what: &str) {
        let mut it = what.split(':');
        let target = it.next().unwrap_or("");
        let modifier = it.next();
        if target == "deposit" {
            self.deposit_act(ctx, modifier == Some("ctrl") || modifier == Some("all"));
            return;
        }
        let part = match target {
            "container" => crate::inv_sort::executor::Part::Container,
            "player" => crate::inv_sort::executor::Part::Player,
            _ => {
                eprintln!("[client] sort:{what}: container, player or deposit expected");
                return;
            }
        };
        let m = match modifier {
            Some("shift") => crate::inv_sort::trigger::Modifier::Shift,
            Some("ctrl") => crate::inv_sort::trigger::Modifier::Ctrl,
            _ => crate::inv_sort::trigger::Modifier::None,
        };
        if !crate::inv_sort::enabled() {
            eprintln!("[client] sort:{what}: Inventory Sorting is off");
            return;
        }
        let did = self.sort_act(ctx, part, m);
        eprintln!("[client] sort:{what}: {}", if did { "asked" } else { "nothing to do" });
    }

    /// `moveHoveredSlotToHotbar(key)`.
    fn move_hovered_slot_to_hotbar(&mut self, key: i32) -> bool {
        if self.cursor().is_none() {
            if let Some(h) = self.st_ref().hovered {
                for k in 0..9 {
                    if key == 2 + k {
                        let idx = self.slot_index(h);
                        self.click_slot(Some(h), idx, k, 2);
                        return true;
                    }
                }
            }
        }
        false
    }
}

/// `GuiElement.drawSprite(x, y, sprite, width, height)`: the sprite's rectangle of the bound atlas, `uv` = `[uMin, uMax, vMin, vMax]`.
pub fn draw_sprite(x: i32, y: i32, w: i32, h: i32, z: f32, uv: [f32; 4]) {
    let (x0, y0, x1, y1) = (x as f32, y as f32, (x + w) as f32, (y + h) as f32);
    let [u0, u1, v0, v1] = uv;
    unsafe {
        gl::Begin(gl::QUADS);
        gl::TexCoord2f(u0, v1);
        gl::Vertex3f(x0, y1, z);
        gl::TexCoord2f(u1, v1);
        gl::Vertex3f(x1, y1, z);
        gl::TexCoord2f(u1, v0);
        gl::Vertex3f(x1, y0, z);
        gl::TexCoord2f(u0, v0);
        gl::Vertex3f(x0, y0, z);
        gl::End();
    }
}
