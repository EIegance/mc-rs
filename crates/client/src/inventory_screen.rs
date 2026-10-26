//! `SurvivalInventoryScreen` over the player's `PlayerMenu`: the 176x166 `inventory.png` panel, the crafting grid,
//! the armour slots and the inventory. Clicks run the ported `InventoryMenu.onClickSlot` of mc-core (what the client's
//! `interactionManager.clickSlot` does to its own copy of the menu). The player model in the frame is not drawn: the
//! Rust renderer has no player model yet (`renderEntity` is skipped).

use crate::container::{Container, ContainerState};
use crate::player::SharedPlayer;
use crate::screen::{render_background, Action, Screen};
use crate::Ctx;
use mc_core::item::ItemStack;
use render_gl::gl;

/// `ArmorItem.EMPTY_SLOTS`.
pub const EMPTY_ARMOR: [&str; 4] = ["empty_armor_slot_helmet", "empty_armor_slot_chestplate", "empty_armor_slot_leggings", "empty_armor_slot_boots"];

/// The position of `PlayerMenu` slot `i`.
pub fn player_slot_pos(i: usize) -> (i32, i32) {
    match i {
        0 => (144, 36),
        1..=4 => {
            let k = i as i32 - 1;
            (88 + k % 2 * 18, 26 + k / 2 * 18)
        }
        5..=8 => (8, 8 + (i as i32 - 5) * 18),
        9..=35 => {
            let k = i as i32 - 9;
            (8 + k % 9 * 18, 84 + k / 9 * 18)
        }
        _ => (8 + (i as i32 - 36) * 18, 142),
    }
}

/// The armour slots' `isItemAllowed` (an armour piece of that slot, or a pumpkin / skull as a helmet); the crafting
/// result's is false.
pub fn player_slot_allows(i: usize, s: &ItemStack) -> bool {
    match i {
        0 => false,
        5..=8 => {
            let k = i - 5;
            if (298..=317).contains(&s.id) {
                ((s.id - 298) % 4) as usize == k
            } else {
                (s.id == 86 || s.id == 397) && k == 0
            }
        }
        _ => true,
    }
}

pub fn player_slot_max_stack(i: usize) -> i32 {
    if (5..=8).contains(&i) { 1 } else { 64 }
}

/// Which inventory a player-menu slot belongs to (result, crafting grid, player inventory).
pub fn player_slot_inventory(i: usize) -> u8 {
    match i {
        0 => 0,
        1..=4 => 1,
        _ => 2,
    }
}

pub struct InventoryScreen {
    st: ContainerState,
    player: SharedPlayer,
    /// `PlayerInventoryScreen.hasStatusEffect`: the panel moves right and the effects are listed on its left.
    has_effects: bool,
    /// The player entity of the model in the frame (`minecraft.player`): drawn with the inventory's armour and held item.
    preview: Option<Box<mc_core::entity::PlayerEntity>>,
    /// `SurvivalInventoryScreen.mouseX / mouseY`: the mouse of the previous `render` (the model follows the mouse a frame late; 0 at first).
    last_mouse: (i32, i32),
}

impl InventoryScreen {
    pub fn new(player: SharedPlayer) -> Self {
        Self { st: ContainerState::new(), player, has_effects: false, preview: None, last_mouse: (0, 0) }
    }

    /// The body the model is drawn from (None: no model).
    pub fn with_preview(mut self, body: Option<Box<mc_core::entity::PlayerEntity>>) -> Self {
        self.preview = body;
        self
    }
}

impl Container for InventoryScreen {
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
        45
    }
    fn slot_pos(&self, i: usize) -> (i32, i32) {
        player_slot_pos(i)
    }
    fn slot_item(&self, i: usize) -> Option<ItemStack> {
        self.player.borrow().menu_slot(i).cloned()
    }
    fn slot_index(&self, i: usize) -> i32 {
        i as i32
    }
    fn slot_texture(&self, i: usize) -> Option<&'static str> {
        (5..=8).contains(&i).then(|| EMPTY_ARMOR[i - 5])
    }
    fn slot_max_stack(&self, i: usize) -> i32 {
        player_slot_max_stack(i)
    }
    fn slot_allows(&self, i: usize, s: &ItemStack) -> bool {
        player_slot_allows(i, s)
    }
    fn same_inventory(&self, a: usize, b: usize) -> bool {
        player_slot_inventory(a) == player_slot_inventory(b)
    }

    /// `InventoryMenuScreen.clickSlot` -> `interactionManager.clickSlot(networkId, slot, clickData, actionType, player)`.
    fn click_slot(&mut self, slot: Option<usize>, id: i32, click_data: i32, action: i32) {
        let id = slot.map_or(id, |s| self.slot_index(s));
        self.player.borrow_mut().click_player_menu(id, click_data, action);
    }

    /// `SurvivalInventoryScreen.renderMenuBackground`.
    fn render_menu_background(&mut self, ctx: &mut Ctx, _delta: f32, _mouse_x: i32, _mouse_y: i32) {
        // `this.mouseX` is stored after `super.render`: the model uses the last frame's mouse
        let (mouse_x, mouse_y) = self.last_mouse;
        unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
        ctx.bind("textures/gui/container/inventory.png");
        let (x, y) = (self.st.x, self.st.y);
        crate::gui::draw_texture(&mut ctx.tess, self.st.draw_offset, x, y, 0, 0, self.st.background_width, self.st.background_height);
        // renderEntity(x + 51, y + 75, 30, x + 51 - mouseX, y + 75 - 50 - mouseY, player)
        if let Some(b) = self.preview.as_ref() {
            let mut b = b.clone();
            b.inventory = self.player.borrow().inv.clone();
            let e = mc_core::entity::Entity::Player(b);
            crate::entity_render::set_camera_entity(true);
            crate::container_screens::horse::draw_entity(ctx, &e, x + 51, y + 75, 30.0, (x + 51 - mouse_x) as f32, (y + 75 - 50 - mouse_y) as f32);
            crate::entity_render::set_camera_entity(false);
        }
    }

    /// `renderLabels`: "Crafting" at (86, 16).
    fn render_labels(&mut self, ctx: &mut Ctx, _mouse_x: i32, _mouse_y: i32) {
        let t = ctx.lang.translate("container.crafting");
        ctx.font.draw(&mut ctx.res, &mut ctx.tess, &t, 86, 16, 4210752, false);
    }
}

impl Screen for InventoryScreen {
    fn wants_preview(&self) -> bool {
        true
    }

    fn set_preview(&mut self, body: Option<Box<mc_core::entity::PlayerEntity>>) {
        self.preview = body;
    }

    fn init(&mut self, _ctx: &mut Ctx, width: i32, height: i32) {
        self.st.init(width, height);
        self.player.borrow_mut().menu_screen = true;
        // PlayerInventoryScreen.init: with status effects the panel moves right
        self.has_effects = shift_for_effects(&mut self.st, &self.player.borrow().effects);
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, delta: f32) {
        render_background(ctx, self.st.width, self.st.height);
        self.render_container(ctx, mouse_x, mouse_y, delta);
        if self.has_effects {
            let effects = self.player.borrow().effects.clone();
            draw_status_effects(ctx, &self.st, &effects);
        }
        self.last_mouse = (mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        self.container_mouse_clicked(ctx, mouse_x, mouse_y, button);
        Action::None
    }

    fn mouse_released(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) {
        self.container_mouse_released(ctx, mouse_x, mouse_y, button);
    }

    fn mouse_dragged(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) {
        self.container_mouse_dragged(ctx, mouse_x, mouse_y, button);
    }

    /// `InventoryMenuScreen.shouldPauseGame()`: false.
    fn pauses_game(&self) -> bool {
        false
    }

    fn key_pressed(&mut self, ctx: &mut Ctx, _chr: char, key: i32) -> Action {
        if self.container_key_pressed(ctx, key) {
            Action::Close
        } else {
            Action::None
        }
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

    /// `InventoryMenuScreen.removed()` after `player.closeMenu()`.
    fn removed(&mut self) {
        self.player.borrow_mut().close_menu();
    }
}

/// `PlayerInventoryScreen.init`'s part: with status effects `x = 160 + (width - backgroundWidth - 200) / 2`. True when it moved.
pub fn shift_for_effects(st: &mut ContainerState, effects: &[(i32, i32, i32, bool)]) -> bool {
    if effects.is_empty() {
        return false;
    }
    st.x = 160 + (st.width - st.background_width - 200) / 2;
    true
}

/// `StatusEffect` icon index (`setIcon(column, row)`: column + row * 8) and translation key of an effect id; the instant effects
/// have no icon.
pub fn effect_info(id: i32) -> Option<(&'static str, Option<i32>)> {
    Some(match id {
        1 => ("potion.moveSpeed", Some(0)),
        2 => ("potion.moveSlowdown", Some(1)),
        3 => ("potion.digSpeed", Some(2)),
        4 => ("potion.digSlowDown", Some(3)),
        5 => ("potion.damageBoost", Some(4)),
        6 => ("potion.heal", None),
        7 => ("potion.harm", None),
        8 => ("potion.jump", Some(10)),
        9 => ("potion.confusion", Some(11)),
        10 => ("potion.regeneration", Some(7)),
        11 => ("potion.resistance", Some(14)),
        12 => ("potion.fireResistance", Some(15)),
        13 => ("potion.waterBreathing", Some(16)),
        14 => ("potion.invisibility", Some(8)),
        15 => ("potion.blindness", Some(13)),
        16 => ("potion.nightVision", Some(12)),
        17 => ("potion.hunger", Some(9)),
        18 => ("potion.weakness", Some(5)),
        19 => ("potion.poison", Some(6)),
        20 => ("potion.wither", Some(17)),
        21 => ("potion.healthBoost", Some(18)),
        22 => ("potion.absorption", Some(18)),
        23 => ("potion.saturation", None),
        _ => return None,
    })
}

/// `StatusEffect.getDurationString(instance)`: `**:**` for a permanent instance, else the time left.
pub fn effect_duration_text(duration: i32, permanent: bool) -> String {
    if permanent {
        "**:**".to_string()
    } else {
        duration_string(duration)
    }
}

/// `StringUtils.getDurationString(ticks)`: minutes and seconds.
pub fn duration_string(ticks: i32) -> String {
    let mut sec = ticks / 20;
    let min = sec / 60;
    sec %= 60;
    if sec < 10 {
        format!("{min}:0{sec}")
    } else {
        format!("{min}:{sec}")
    }
}

/// `PlayerInventoryScreen.drawStatusEffects()`: a 140 x 32 plate per effect left of the panel with its icon, name (II, III, IV for
/// the amplifiers 1 to 3) and the time left, `33` apart (`132 / (n - 1)` with more than five).
pub fn draw_status_effects(ctx: &mut Ctx, st: &ContainerState, effects: &[(i32, i32, i32, bool)]) {
    if effects.is_empty() {
        return;
    }
    let x = st.x - 124;
    let mut y = st.y;
    unsafe {
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
        gl::Disable(gl::LIGHTING);
    }
    let mut step = 33;
    if effects.len() > 5 {
        step = 132 / (effects.len() as i32 - 1);
    }
    for &(id, amplifier, duration, permanent) in effects {
        let Some((key, icon)) = effect_info(id) else { continue };
        unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
        ctx.bind("textures/gui/container/inventory.png");
        crate::gui::draw_texture(&mut ctx.tess, st.draw_offset, x, y, 0, 166, 140, 32);
        if let Some(i) = icon {
            crate::gui::draw_texture(&mut ctx.tess, st.draw_offset, x + 6, y + 7, i % 8 * 18, 198 + i / 8 * 18, 18, 18);
        }
        let mut name = ctx.lang.translate(key);
        match amplifier {
            1 => name.push_str(" II"),
            2 => name.push_str(" III"),
            3 => name.push_str(" IV"),
            _ => {}
        }
        ctx.font.draw_with_shadow(&mut ctx.res, &mut ctx.tess, &name, x + 10 + 18, y + 6, 16777215);
        ctx.font.draw_with_shadow(&mut ctx.res, &mut ctx.tess, &effect_duration_text(duration, permanent), x + 10 + 18, y + 6 + 10, 8355711);
        y += step;
    }
}

#[cfg(test)]
mod effect_tests {
    use super::*;

    /// `StringUtils.getDurationString`: m:ss with the seconds padded.
    #[test]
    fn durations() {
        assert_eq!(duration_string(0), "0:00");
        assert_eq!(duration_string(20 * 9 + 19), "0:09");
        assert_eq!(duration_string(20 * 75), "1:15");
        assert_eq!(duration_string(3600 * 20), "60:00");
        assert_eq!(effect_duration_text(20 * 75, false), "1:15");
        assert_eq!(effect_duration_text(20 * 75, true), "**:**");
    }

    /// Speed is the first icon, regeneration the last of the first row, the instant effects have none.
    #[test]
    fn icons() {
        assert_eq!(effect_info(1), Some(("potion.moveSpeed", Some(0))));
        assert_eq!(effect_info(10), Some(("potion.regeneration", Some(7))));
        assert_eq!(effect_info(6).map(|e| e.1), Some(None));
        assert_eq!(effect_info(99), None);
    }
}
