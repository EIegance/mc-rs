//! `VillagerScreen` (villager.png) over `TraderMenu`'s slots: the two payment slots and the result slot, the previous /
//! next offer buttons (`PaginationButton`, which send `MC|TrSel`: here `Menu::trade_select`), the red cross when the
//! offer is used up, and the offer's items drawn above the slots with their tooltips (`render`).

use crate::container::{item_tooltip_lines, render_tooltip, ContainerState};
use crate::player::SharedPlayer;
use crate::Ctx;
use mc_core::menu::MenuKind;
use mc_core::village::TradeOffer;
use render_gl::gl;

const TEXTURE: &str = "textures/gui/container/villager.png";

/// The payment slots at (36, 53) and (62, 53), the result at (120, 53), then the player's inventory (3-29) and hotbar
/// (30-38).
pub fn slot_pos(i: usize) -> (i32, i32) {
    match i {
        0 => (36, 53),
        1 => (62, 53),
        2 => (120, 53),
        _ => super::player_part(i, 3, 84, 142),
    }
}

/// The screen's own state: `currentPage` and the two buttons' `active` flags (set by `tick`).
#[derive(Default)]
pub struct State {
    pub page: i32,
    pub forward_active: bool,
    pub back_active: bool,
}

/// `PaginationButton(id, x, y, hasHeight)`: 12 x 19; the forward button (hasHeight) at (x + 147, y + 23), the back one
/// at (x + 17, y + 23).
pub const BUTTON_W: i32 = 12;
pub const BUTTON_H: i32 = 19;

pub fn forward_pos(st: &ContainerState) -> (i32, i32) {
    (st.x + 120 + 27, st.y + 24 - 1)
}

pub fn back_pos(st: &ContainerState) -> (i32, i32) {
    (st.x + 36 - 19, st.y + 24 - 1)
}

fn in_button(pos: (i32, i32), mouse_x: i32, mouse_y: i32) -> bool {
    mouse_x >= pos.0 && mouse_y >= pos.1 && mouse_x < pos.0 + BUTTON_W && mouse_y < pos.1 + BUTTON_H
}

/// The texture rectangle of a button: `u = 176` (+12 hovered, +24 inactive), `v = 0` for the forward button, 19 for the back
/// one.
pub fn button_uv(has_height: bool, active: bool, hovered: bool) -> (i32, i32) {
    let mut u = 176;
    if !active {
        u += BUTTON_W * 2;
    } else if hovered {
        u += BUTTON_W;
    }
    (u, if has_height { 0 } else { BUTTON_H })
}

/// `buttonClicked`: which button a left click hits (1 forward, 2 back); only an active one.
pub fn button_at(st: &ContainerState, s: &State, mouse_x: i32, mouse_y: i32) -> Option<i32> {
    if s.forward_active && in_button(forward_pos(st), mouse_x, mouse_y) {
        Some(1)
    } else if s.back_active && in_button(back_pos(st), mouse_x, mouse_y) {
        Some(2)
    } else {
        None
    }
}

/// `Screen.render`'s buttons (`PaginationButton.render`).
pub fn render_buttons(ctx: &mut Ctx, st: &ContainerState, s: &State, mouse_x: i32, mouse_y: i32) {
    for (pos, has_height, active) in [(forward_pos(st), true, s.forward_active), (back_pos(st), false, s.back_active)] {
        ctx.bind(TEXTURE);
        unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
        let (u, v) = button_uv(has_height, active, in_button(pos, mouse_x, mouse_y));
        crate::gui::draw_texture(&mut ctx.tess, 0.0, pos.0, pos.1, u, v, BUTTON_W, BUTTON_H);
    }
}

/// The offers of the open trade menu and the selected one.
pub fn offers(player: &SharedPlayer) -> Vec<TradeOffer> {
    let p = player.borrow();
    match p.open.as_ref().map(|o| &o.menu.kind) {
        Some(MenuKind::Trade(ctx)) => ctx.offers.clone(),
        _ => Vec::new(),
    }
}

/// `tick()`: the buttons are active while there is an offer before / after the current one.
pub fn tick(player: &SharedPlayer, s: &mut State) {
    let n = offers(player).len() as i32;
    s.forward_active = s.page < n - 1;
    s.back_active = s.page > 0;
}

/// `renderMenuBackground`: the panel, and the red cross over the arrow when the offer is out of stock.
pub fn render_background(ctx: &mut Ctx, st: &ContainerState, player: &SharedPlayer, s: &State) {
    unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
    ctx.bind(TEXTURE);
    crate::gui::draw_texture(&mut ctx.tess, st.draw_offset, st.x, st.y, 0, 0, st.background_width, st.background_height);
    let offers = offers(player);
    if let Some(offer) = offers.get(s.page as usize) {
        if offer.is_disabled() {
            ctx.bind(TEXTURE);
            unsafe {
                gl::Color4f(1.0, 1.0, 1.0, 1.0);
                gl::Disable(gl::LIGHTING);
            }
            crate::gui::draw_texture(&mut ctx.tess, st.draw_offset, st.x + 83, st.y + 21, 212, 0, 28, 21);
            crate::gui::draw_texture(&mut ctx.tess, st.draw_offset, st.x + 83, st.y + 51, 212, 0, 28, 21);
        }
    }
}

/// The centred name (a custom name or "Villager") at y 6 and "Inventory" at (8, backgroundHeight - 96 + 2).
pub fn render_labels(ctx: &mut Ctx, st: &ContainerState, title: &str) {
    super::furnace::render_centered_labels(ctx, st, title);
}

/// `VillagerScreen.render` after the container's own: the offer's payments and result above the slots (the stacks' counts
/// and bars too), and the tooltip of the one under the mouse.
pub fn render_overlay(ctx: &mut Ctx, st: &mut ContainerState, player: &SharedPlayer, s: &State, mouse_x: i32, mouse_y: i32) {
    let offers = offers(player);
    let Some(offer) = offers.get(s.page as usize) else { return };
    let (x, y) = (st.x, st.y);
    unsafe {
        gl::PushMatrix();
        crate::item_render::lighting::turn_on_gui();
        gl::Disable(gl::LIGHTING);
        gl::Enable(crate::item_render::RESCALE_NORMAL);
        gl::Enable(0x0B57); // GL_COLOR_MATERIAL
        gl::Enable(gl::LIGHTING);
    }
    st.items.z_offset = 100.0;
    let spots = [(Some(&offer.primary), 36), (offer.secondary.as_ref(), 62), (Some(&offer.result), 120)];
    for (stack, dx) in spots {
        if let Some(stack) = stack {
            st.items.render_gui_item_with_glint(ctx, Some(stack), x + dx, y + 24);
            st.items.render_gui_item_decoration(ctx, Some(stack), x + dx, y + 24, None);
        }
    }
    st.items.z_offset = 0.0;
    unsafe { gl::Disable(gl::LIGHTING) };
    let shown = if st.is_mouse_in_region(36, 24, 16, 16, mouse_x, mouse_y) {
        Some(&offer.primary)
    } else if offer.secondary.is_some() && st.is_mouse_in_region(62, 24, 16, 16, mouse_x, mouse_y) {
        offer.secondary.as_ref()
    } else if st.is_mouse_in_region(120, 24, 16, 16, mouse_x, mouse_y) {
        Some(&offer.result)
    } else {
        None
    };
    if let Some(stack) = shown {
        let lines = item_tooltip_lines(ctx, stack);
        render_tooltip(ctx, st, &lines, mouse_x, mouse_y);
    }
    unsafe {
        gl::PopMatrix();
        gl::Enable(gl::LIGHTING);
        gl::Enable(gl::DEPTH_TEST);
        crate::item_render::lighting::turn_on();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `TraderMenu`'s constructor: the payments at (36, 53) and (62, 53), the result at (120, 53), the inventory below.
    #[test]
    fn slot_layout() {
        assert_eq!((slot_pos(0), slot_pos(1), slot_pos(2)), ((36, 53), (62, 53), (120, 53)));
        assert_eq!(slot_pos(3), (8, 84));
        assert_eq!(slot_pos(3 + 26), (8 + 8 * 18, 84 + 2 * 18));
        assert_eq!(slot_pos(30), (8, 142));
        assert_eq!(slot_pos(38), (8 + 8 * 18, 142));
    }

    /// The buttons: 12 x 19 at (x + 147, y + 23) and (x + 17, y + 23); inactive ones are not hit.
    #[test]
    fn buttons() {
        let mut st = ContainerState::new();
        st.init(320, 240);
        let (fx, fy) = forward_pos(&st);
        let (bx, by) = back_pos(&st);
        assert_eq!((fx - st.x, fy - st.y, bx - st.x, by - st.y), (147, 23, 17, 23));
        let mut s = State { page: 0, forward_active: true, back_active: false };
        assert_eq!(button_at(&st, &s, fx + 11, fy + 18), Some(1));
        assert_eq!(button_at(&st, &s, fx + 12, fy), None);
        assert_eq!(button_at(&st, &s, bx + 3, by + 3), None);
        s.back_active = true;
        assert_eq!(button_at(&st, &s, bx + 3, by + 3), Some(2));
        s.forward_active = false;
        assert_eq!(button_at(&st, &s, fx, fy), None);
    }

    /// `PaginationButton.render`'s texture rectangle: 176 + 12 hovered, + 24 inactive; v 0 forward, 19 back.
    #[test]
    fn button_textures() {
        assert_eq!(button_uv(true, true, false), (176, 0));
        assert_eq!(button_uv(true, true, true), (188, 0));
        assert_eq!(button_uv(false, true, false), (176, 19));
        assert_eq!(button_uv(false, false, true), (200, 19));
    }
}
