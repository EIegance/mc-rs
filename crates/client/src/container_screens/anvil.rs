//! `AnvilScreen` (anvil.png) over `AnvilMenu`'s slots: the two inputs at (27, 47) and (76, 47), the result at (134, 47), the
//! rename text field at (62, 24) (a `TextFieldWidget` without border, white, 40 characters), the "Enchantment Cost" text in
//! green, red when the player cannot pay, or "Too Expensive!" from 40 levels on (not in creative mode), the arrow's cross
//! while there are inputs and no result. The screen is the menu's listener: a new stack in the first slot puts its name in
//! the field and sends the rename (`MC|ItemName`: [`SandboxPlayer::anvil_item_name`]).

use crate::container::ContainerState;
use crate::item_render;
use crate::lang::Lang;
use crate::player::SharedPlayer;
use crate::widgets::TextField;
use crate::Ctx;
use mc_core::item::ItemStack;
use render_gl::gl;

const TEXTURE: &str = "textures/gui/container/anvil.png";

/// The inputs (27, 47) and (76, 47), the result (134, 47), then the player's inventory (3-29) and hotbar (30-38).
pub fn slot_pos(i: usize) -> (i32, i32) {
    match i {
        0 => (27, 47),
        1 => (76, 47),
        2 => (134, 47),
        _ => super::player_part(i, 3, 84, 142),
    }
}

/// The screen's own state: the rename field and what the listener saw of the first slot.
pub struct State {
    pub field: TextField,
    /// The first slot's stack as the listener last saw it (`trackedStacks`: `ItemStack.matches`).
    seen: String,
}

fn stack_key(s: &Option<ItemStack>) -> String {
    format!("{s:?}")
}

impl State {
    /// `init()`: the field at (x + 62, y + 24), 103 x 12, white in both states, no border, 40 characters; then the menu's
    /// `addListener`, which reports the first slot (`onMenuChanged`).
    pub fn new(ctx: &Ctx, st: &ContainerState, player: &SharedPlayer) -> Self {
        let mut field = TextField::new(st.x + 62, st.y + 24, 103, 12);
        field.editable_color = -1;
        field.uneditable_color = -1;
        field.has_border = false;
        field.set_max_length(40);
        let mut s = Self { field, seen: String::new() };
        s.slot_changed(ctx, player);
        s
    }

    /// `onSlotChanged(menu, 0, item)`: the field shows the item's name and is editable if there is an item, whose rename is
    /// sent at once.
    fn slot_changed(&mut self, ctx: &Ctx, player: &SharedPlayer) {
        let item = player.borrow().open_slot(0);
        self.seen = stack_key(&item);
        self.field.set_text(&ctx.font, &item.as_ref().map_or(String::new(), |i| item_render::hover_name(i, &ctx.lang)));
        self.field.set_editable(item.is_some());
        if item.is_some() {
            self.send_rename(ctx, player);
        }
    }

    /// The menu's listener: called each frame, it reports a first slot that differs from what it saw.
    pub fn poll(&mut self, ctx: &Ctx, player: &SharedPlayer) {
        if stack_key(&player.borrow().open_slot(0)) != self.seen {
            self.slot_changed(ctx, player);
        }
    }

    /// `sendRenameUpdates()`: the text (the empty string while it is the item's own name) goes to the menu and the server.
    pub fn send_rename(&mut self, ctx: &Ctx, player: &SharedPlayer) {
        let mut name = self.field.text();
        if let Some(item) = player.borrow().open_slot(0) {
            if !mc_core::anvil::has_custom_hover_name(&item) && name == item_render::hover_name(&item, &ctx.lang) {
                name.clear();
            }
        }
        player.borrow_mut().anvil_item_name(&name);
    }
}

/// `AnvilMenu.repairCost` (window property 0: the cost the menu worked out).
pub fn repair_cost(player: &SharedPlayer) -> i32 {
    player.borrow().open.as_ref().map_or(0, |o| o.menu.anvil.repair_cost)
}

/// `renderMenuBackground`: the panel, the field's backdrop (lit while the first slot holds an item) and the arrow's cross.
pub fn render_background(ctx: &mut Ctx, st: &ContainerState, player: &SharedPlayer) {
    unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
    ctx.bind(TEXTURE);
    let (x, y) = (st.x, st.y);
    crate::gui::draw_texture(&mut ctx.tess, st.draw_offset, x, y, 0, 0, st.background_width, st.background_height);
    let (s0, s1, s2) = {
        let p = player.borrow();
        (p.open_slot(0).is_some(), p.open_slot(1).is_some(), p.open_slot(2).is_some())
    };
    crate::gui::draw_texture(&mut ctx.tess, st.draw_offset, x + 59, y + 20, 0, st.background_height + if s0 { 0 } else { 16 }, 110, 16);
    if (s0 || s1) && !s2 {
        crate::gui::draw_texture(&mut ctx.tess, st.draw_offset, x + 99, y + 45, st.background_width, 0, 28, 21);
    }
}

/// What the cost line says: the text, its colour, and whether it is drawn at all (`renderLabels`).
pub fn cost_line(lang: &Lang, cost: i32, creative: bool, xp_level: i32, has_result: bool) -> Option<(String, i32)> {
    if cost <= 0 {
        return None;
    }
    let mut color = 8453920;
    let mut text = lang.translate_format("container.repair.cost", &[&cost.to_string()]);
    if cost >= 40 && !creative {
        text = lang.translate("container.repair.expensive");
        color = 16736352;
    } else if !has_result {
        return None;
    } else if !(creative || xp_level >= cost) {
        // (`slot.canPickUp(player)`: the levels, a cost, an item)
        color = 16736352;
    }
    Some((text, color))
}

/// `renderLabels`: "Repair & Name" at (60, 6) and the cost line at the right edge, y 67 (with its shadow, as the font without
/// the unicode flag draws it: three copies, one pixel off).
pub fn render_labels(ctx: &mut Ctx, st: &ContainerState, player: &SharedPlayer) {
    unsafe { gl::Disable(gl::LIGHTING) };
    let title = ctx.lang.translate("container.repair");
    ctx.font.draw(&mut ctx.res, &mut ctx.tess, &title, 60, 6, 4210752, false);
    let (cost, creative, xp, has_result) = {
        let p = player.borrow();
        (repair_cost(player), p.creative, p.xp_level, p.open_slot(2).is_some())
    };
    if let Some((text, color)) = cost_line(&ctx.lang, cost, creative, xp, has_result) {
        let shadow = 0xFF000000u32 as i32 | (color & 16579836) >> 2 | color & 0xFF000000u32 as i32;
        let x = st.background_width - 8 - ctx.font.width(&text);
        let y = 67;
        for (dx, dy) in [(0, 1), (1, 0), (1, 1)] {
            ctx.font.draw(&mut ctx.res, &mut ctx.tess, &text, x + dx, y + dy, shadow, false);
        }
        ctx.font.draw(&mut ctx.res, &mut ctx.tess, &text, x, y, color, false);
    }
    unsafe { gl::Enable(gl::LIGHTING) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::{OpenContainer, SandboxPlayer};
    use mc_core::menu::MenuKind;

    /// `AnvilMenu`'s constructor: inputs (27, 47) and (76, 47), the result (134, 47), the player's slots at 84 and 142.
    #[test]
    fn slot_layout() {
        assert_eq!((slot_pos(0), slot_pos(1), slot_pos(2)), ((27, 47), (76, 47), (134, 47)));
        assert_eq!(slot_pos(3), (8, 84));
        assert_eq!(slot_pos(3 + 26), (8 + 8 * 18, 84 + 2 * 18));
        assert_eq!(slot_pos(30), (8, 142));
    }

    /// `renderLabels`' cost line: green, red when the levels do not suffice, "Too Expensive!" from 40 (survival), nothing
    /// without a result (below 40) or a cost.
    #[test]
    fn the_cost_line() {
        let lang = Lang::load(b"container.repair.cost=Enchantment Cost: %1$d\ncontainer.repair.expensive=Too Expensive!\n");
        assert_eq!(cost_line(&lang, 0, false, 30, true), None);
        assert_eq!(cost_line(&lang, 2, false, 30, true), Some(("Enchantment Cost: 2".to_string(), 8453920)));
        assert_eq!(cost_line(&lang, 2, false, 1, true), Some(("Enchantment Cost: 2".to_string(), 16736352)));
        assert_eq!(cost_line(&lang, 2, true, 0, true), Some(("Enchantment Cost: 2".to_string(), 8453920)));
        assert_eq!(cost_line(&lang, 3, false, 30, false), None);
        assert_eq!(cost_line(&lang, 40, false, 99, false), Some(("Too Expensive!".to_string(), 16736352)));
        assert_eq!(cost_line(&lang, 40, true, 99, true), Some(("Enchantment Cost: 40".to_string(), 8453920)));
        assert_eq!(cost_line(&lang, 40, true, 99, false), None);
    }

    fn player_with_anvil(xp: i32) -> SandboxPlayer {
        let mut p = SandboxPlayer::new();
        p.creative = false;
        p.xp_level = xp;
        p.inv.items[0] = Some(ItemStack::new(267, 1, 120));
        p.inv.items[1] = Some(ItemStack::new(265, 5, 0));
        p.open = Some(OpenContainer::new(MenuKind::Anvil(3, 64, 4), "container.repair"));
        // the hotbar's first two slots are menu slots 30 and 31: shift-clicked into the inputs
        p.click_open_menu(30, 0, 1);
        p.click_open_menu(31, 0, 1);
        p
    }

    /// The screen's menu calls: the sword and the iron go into the inputs, the result and its cost appear, a rename
    /// (`MC|ItemName`) changes the result; a name over 30 characters is ignored, the section sign is cut out.
    #[test]
    fn repair_and_rename_through_the_menu() {
        let mut p = player_with_anvil(30);
        assert_eq!(p.open_slot(0).map(|s| s.id), Some(267));
        assert_eq!(p.open_slot(1).map(|s| s.id), Some(265));
        let result = p.open_slot(2).expect("a repaired sword");
        assert!(result.metadata < 120);
        let plain = player_with_anvil(30).open.as_ref().unwrap().menu.anvil.repair_cost;
        assert!(plain > 0);
        p.anvil_item_name("Exca\u{a7}libur");
        assert_eq!(mc_core::anvil::custom_hover_name(&p.open_slot(2).expect("renamed")).as_deref(), Some("Excalibur"));
        let renamed_cost = p.open.as_ref().unwrap().menu.anvil.repair_cost;
        assert!(renamed_cost > plain, "a rename costs a level more");
        p.anvil_item_name(&"x".repeat(31));
        assert_eq!(mc_core::anvil::custom_hover_name(&p.open_slot(2).unwrap()).as_deref(), Some("Excalibur"), "ignored");
        // the empty name resets the rename
        p.anvil_item_name("");
        assert_eq!(mc_core::anvil::custom_hover_name(&p.open_slot(2).unwrap()), None);
        assert_eq!(p.open.as_ref().unwrap().menu.anvil.repair_cost, plain);
    }

    /// Taking the result needs the levels: without them the click does nothing; with them it costs them, uses up the inputs and
    /// queues the anvil's wear.
    #[test]
    fn taking_the_result_costs_levels() {
        let mut poor = player_with_anvil(0);
        poor.click_open_menu(2, 0, 0);
        assert!(poor.inv.cursor.is_none() && poor.open_slot(0).is_some(), "not enough levels");
        let mut p = player_with_anvil(30);
        let cost = p.open.as_ref().unwrap().menu.anvil.repair_cost;
        p.click_open_menu(2, 0, 0);
        assert_eq!(p.inv.cursor.as_ref().map(|s| s.id), Some(267));
        assert_eq!(p.pending_levels, -cost);
        assert!(p.open_slot(0).is_none());
        assert_eq!(p.anvil_used, vec![(3, 64, 4)]);
    }
}
