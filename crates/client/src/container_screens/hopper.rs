//! `HopperScreen` (hopper.png) over `HopperMenu`'s slots.

use crate::container::ContainerState;
use crate::Ctx;
use render_gl::gl;

/// `backgroundHeight = 133`.
pub const BACKGROUND_HEIGHT: i32 = 133;

/// The 5 slots at (44 + 18i, 20), then the player's inventory at y 51 and the hotbar at 58 + 51.
pub fn slot_pos(i: usize) -> (i32, i32) {
    if i < 5 {
        (44 + i as i32 * 18, 20)
    } else {
        super::player_part(i, 5, 51, 58 + 51)
    }
}

pub fn render_background(ctx: &mut Ctx, st: &ContainerState) {
    unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
    ctx.bind("textures/gui/container/hopper.png");
    crate::gui::draw_texture(&mut ctx.tess, st.draw_offset, st.x, st.y, 0, 0, st.background_width, st.background_height);
}

/// The inventory's name at (8, 6) and "Inventory" at (8, backgroundHeight - 96 + 2).
pub fn render_labels(ctx: &mut Ctx, st: &ContainerState, title: &str) {
    ctx.font.draw(&mut ctx.res, &mut ctx.tess, title, 8, 6, 4210752, false);
    let t = ctx.lang.translate("container.inventory");
    ctx.font.draw(&mut ctx.res, &mut ctx.tess, &t, 8, st.background_height - 96 + 2, 4210752, false);
}
