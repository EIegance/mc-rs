//! `ChestScreen` (generic_54.png, three rows for a chest and six for a double chest) over `ChestMenu`'s slots.

use crate::container::ContainerState;
use crate::Ctx;
use render_gl::gl;

/// `(222 - 108) + rows * 18`.
pub fn background_height(rows: usize) -> i32 {
    222 - 108 + rows as i32 * 18
}

/// The container's `rows * 9` slots at (8 + 18c, 18 + 18r), then the player's at `103 + 18r + (rows - 4) * 18` and
/// the hotbar at `161 + (rows - 4) * 18`.
pub fn slot_pos(rows: usize, i: usize) -> (i32, i32) {
    let off = (rows as i32 - 4) * 18;
    if i < rows * 9 {
        (8 + i as i32 % 9 * 18, 18 + i as i32 / 9 * 18)
    } else {
        super::player_part(i, rows * 9, 103 + off, 161 + off)
    }
}

/// The top part (title and the rows), then the player's inventory part from v = 126.
pub fn render_background(ctx: &mut Ctx, st: &ContainerState, rows: usize) {
    unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
    ctx.bind("textures/gui/container/generic_54.png");
    let r = rows as i32;
    crate::gui::draw_texture(&mut ctx.tess, st.draw_offset, st.x, st.y, 0, 0, st.background_width, r * 18 + 17);
    crate::gui::draw_texture(&mut ctx.tess, st.draw_offset, st.x, st.y + r * 18 + 17, 0, 126, st.background_width, 96);
}

/// The inventory's name at (8, 6) and "Inventory" at (8, backgroundHeight - 96 + 2).
pub fn render_labels(ctx: &mut Ctx, st: &ContainerState, title: &str) {
    ctx.font.draw(&mut ctx.res, &mut ctx.tess, title, 8, 6, 4210752, false);
    let t = ctx.lang.translate("container.inventory");
    ctx.font.draw(&mut ctx.res, &mut ctx.tess, &t, 8, st.background_height - 96 + 2, 4210752, false);
}
