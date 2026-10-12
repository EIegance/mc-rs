//! `DispenserScreen` (dispenser.png, also for droppers) over `DispenserMenu`'s slots.

use crate::container::ContainerState;
use crate::Ctx;
use render_gl::gl;

/// The 3x3 container at (62 + 18c, 17 + 18r), then the player's inventory (84) and hotbar (142).
pub fn slot_pos(i: usize) -> (i32, i32) {
    if i < 9 {
        (62 + i as i32 % 3 * 18, 17 + i as i32 / 3 * 18)
    } else {
        super::player_part(i, 9, 84, 142)
    }
}

pub fn render_background(ctx: &mut Ctx, st: &ContainerState) {
    unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
    ctx.bind("textures/gui/container/dispenser.png");
    crate::gui::draw_texture(&mut ctx.tess, st.draw_offset, st.x, st.y, 0, 0, st.background_width, st.background_height);
}
