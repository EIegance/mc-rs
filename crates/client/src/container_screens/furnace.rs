//! `FurnaceScreen` (furnace.png) over `FurnaceMenu`'s slots, with the burn flame and the progress arrow.

use crate::container::ContainerState;
use crate::Ctx;
use render_gl::gl;

/// Input (56, 17), fuel (56, 53), result (116, 35), then the player's inventory (3-29) and hotbar (30-38).
pub fn slot_pos(i: usize) -> (i32, i32) {
    match i {
        0 => (56, 17),
        1 => (56, 53),
        2 => (116, 35),
        _ => super::player_part(i, 3, 84, 142),
    }
}

/// `props` = `(cookTime, fuelTime, totalFuelTime)` of the furnace block entity, as the menu's properties carry them.
pub fn render_background(ctx: &mut Ctx, st: &ContainerState, props: (i32, i32, i32)) {
    let (cook_time, fuel_time, mut total) = props;
    unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
    ctx.bind("textures/gui/container/furnace.png");
    let (x, y) = (st.x, st.y);
    crate::gui::draw_texture(&mut ctx.tess, st.draw_offset, x, y, 0, 0, st.background_width, st.background_height);
    // hasFuel(): fuelTime > 0; getLitProgress(12)
    if fuel_time > 0 {
        if total == 0 {
            total = 200;
        }
        let lit = fuel_time * 12 / total;
        crate::gui::draw_texture(&mut ctx.tess, st.draw_offset, x + 56, y + 36 + 12 - lit, 176, 12 - lit, 14, lit + 2);
    }
    // getCookProgress(24)
    let cook = cook_time * 24 / 200;
    crate::gui::draw_texture(&mut ctx.tess, st.draw_offset, x + 79, y + 34, 176, 14, cook + 1, 16);
}

/// The name centred at y 6 and "Inventory" at (8, backgroundHeight - 96 + 2) (furnace and dispenser alike).
pub fn render_centered_labels(ctx: &mut Ctx, st: &ContainerState, title: &str) {
    let w = ctx.font.width(title);
    ctx.font.draw(&mut ctx.res, &mut ctx.tess, title, st.background_width / 2 - w / 2, 6, 4210752, false);
    let t = ctx.lang.translate("container.inventory");
    ctx.font.draw(&mut ctx.res, &mut ctx.tess, &t, 8, st.background_height - 96 + 2, 4210752, false);
}
