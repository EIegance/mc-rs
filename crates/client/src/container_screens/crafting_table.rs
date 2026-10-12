//! `CraftingTableScreen` (crafting_table.png) over `CraftingTableMenu`'s slots.

use crate::container::ContainerState;
use crate::Ctx;
use render_gl::gl;

/// Slot 0 the result (124, 35), 1-9 the 3x3 grid, then the player's inventory (10-36) and hotbar (37-45).
pub fn slot_pos(i: usize) -> (i32, i32) {
    match i {
        0 => (124, 35),
        1..=9 => {
            let k = i as i32 - 1;
            (30 + k % 3 * 18, 17 + k / 3 * 18)
        }
        _ => super::player_part(i, 10, 84, 142),
    }
}

pub fn render_background(ctx: &mut Ctx, st: &ContainerState) {
    unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
    ctx.bind("textures/gui/container/crafting_table.png");
    crate::gui::draw_texture(&mut ctx.tess, st.draw_offset, st.x, st.y, 0, 0, st.background_width, st.background_height);
}

/// "Crafting" at (28, 6), "Inventory" at (8, backgroundHeight - 96 + 2).
pub fn render_labels(ctx: &mut Ctx, st: &ContainerState) {
    let t = ctx.lang.translate("container.crafting");
    ctx.font.draw(&mut ctx.res, &mut ctx.tess, &t, 28, 6, 4210752, false);
    let t = ctx.lang.translate("container.inventory");
    ctx.font.draw(&mut ctx.res, &mut ctx.tess, &t, 8, st.background_height - 96 + 2, 4210752, false);
}
