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
}

impl InventoryScreen {
    pub fn new(player: SharedPlayer) -> Self {
        Self { st: ContainerState::new(), player }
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
        unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
        ctx.bind("textures/gui/container/inventory.png");
        let (x, y) = (self.st.x, self.st.y);
        crate::gui::draw_texture(&mut ctx.tess, self.st.draw_offset, x, y, 0, 0, self.st.background_width, self.st.background_height);
        // renderEntity(x + 51, y + 75, 30, ...): no player model in the port's renderer
    }

    /// `renderLabels`: "Crafting" at (86, 16).
    fn render_labels(&mut self, ctx: &mut Ctx, _mouse_x: i32, _mouse_y: i32) {
        let t = ctx.lang.translate("container.crafting");
        ctx.font.draw(&mut ctx.res, &mut ctx.tess, &t, 86, 16, 4210752, false);
    }
}

impl Screen for InventoryScreen {
    fn init(&mut self, _ctx: &mut Ctx, width: i32, height: i32) {
        // PlayerInventoryScreen.init: no status effects in the sandbox
        self.st.init(width, height);
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, delta: f32) {
        render_background(ctx, self.st.width, self.st.height);
        self.render_container(ctx, mouse_x, mouse_y, delta);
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

    /// `InventoryMenuScreen.removed()` after `player.closeMenu()`.
    fn removed(&mut self) {
        self.player.borrow_mut().close_menu();
    }
}
