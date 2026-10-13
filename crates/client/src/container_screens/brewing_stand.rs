//! `BrewingStandScreen` (brewing_stand.png) over `BrewingStandMenu`'s slots, with the bubbles and the progress arrow
//! drawn from the stand's brew time.

use crate::container::ContainerState;
use crate::Ctx;
use render_gl::gl;

/// The three potion slots (56, 46), (79, 53), (102, 46), the ingredient (79, 17), then the player's inventory (4-30) and
/// hotbar (31-39).
pub fn slot_pos(i: usize) -> (i32, i32) {
    match i {
        0 => (56, 46),
        1 => (79, 53),
        2 => (102, 46),
        3 => (79, 17),
        _ => super::player_part(i, 4, 84, 142),
    }
}

/// `BrewingStandScreen.renderMenuBackground`; `timer` is `getTimer()` of the stand (window property 0).
pub fn render_background(ctx: &mut Ctx, st: &ContainerState, timer: i32) {
    unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
    ctx.bind("textures/gui/container/brewing_stand.png");
    let (x, y) = (st.x, st.y);
    crate::gui::draw_texture(&mut ctx.tess, st.draw_offset, x, y, 0, 0, st.background_width, st.background_height);
    if timer > 0 {
        // the arrow: 28 * (1 - timer / 400) rows
        let h = (28.0f32 * (1.0f32 - timer as f32 / 400.0f32)) as i32;
        if h > 0 {
            crate::gui::draw_texture(&mut ctx.tess, st.draw_offset, x + 97, y + 16, 176, 0, 9, h);
        }
        // the bubbles: a height from the timer's phase
        let h = match timer / 2 % 7 {
            0 => 29,
            1 => 24,
            2 => 20,
            3 => 16,
            4 => 11,
            5 => 6,
            _ => 0,
        };
        if h > 0 {
            crate::gui::draw_texture(&mut ctx.tess, st.draw_offset, x + 65, y + 14 + 29 - h, 185, 29 - h, 12, h);
        }
    }
}
