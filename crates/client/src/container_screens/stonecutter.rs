//! `StonecutterScreen` (modern 1.21.7, `bp_stonecutter`) over `StonecutterMenu`'s slots: the input at (20, 33), the result at (143, 33), a list of the cuts
//! the input has (4 columns x 3 rows of 16 x 18 cells at (52, 14), each showing its result; a click chooses it) and a scroller at x 119 when there are
//! more than 12. The panel and the sprites are the files of the backports' folder (`textures/gui/bp_stonecutter*.png`); without them a panel made of
//! the dispenser's texture and flat cells is drawn.

use crate::container::{item_tooltip_lines, render_tooltip, ContainerState};
use crate::player::SharedPlayer;
use crate::Ctx;
use mc_core::bp_ext::stonecutter as cuts;
use mc_core::item::ItemStack;
use mc_core::menu::MenuKind;
use render_gl::gl;

/// The files of the manifest (`textures/gui/...` of the backports' folder).
pub const PANEL: &str = "textures/gui/bp_stonecutter.png";
const RECIPE: &str = "textures/gui/bp_stonecutter_recipe.png";
const RECIPE_HIGHLIGHTED: &str = "textures/gui/bp_stonecutter_recipe_highlighted.png";
const RECIPE_SELECTED: &str = "textures/gui/bp_stonecutter_recipe_selected.png";
const SCROLLER: &str = "textures/gui/bp_stonecutter_scroller.png";
const SCROLLER_DISABLED: &str = "textures/gui/bp_stonecutter_scroller_disabled.png";

pub const COLUMNS: usize = 4;
pub const VISIBLE: usize = 12;
/// The list's top left corner in the panel, and one cell's size.
pub const LIST_X: i32 = 52;
pub const LIST_Y: i32 = 14;
pub const CELL_W: i32 = 16;
pub const CELL_H: i32 = 18;
/// The scroller: x 119, y 15 (+ up to 41), 12 x 15; its track is 54 high from y 9 (clicks) / 14 (drags).
pub const SCROLLER_X: i32 = 119;
pub const SCROLLER_Y: i32 = 15;
pub const SCROLLER_W: i32 = 12;
pub const SCROLLER_H: i32 = 15;
pub const TRACK_H: i32 = 54;

/// Slot 0 the input (20, 33), slot 1 the result (143, 33), then the player's inventory (2-28) and hotbar (29-37).
pub fn slot_pos(i: usize) -> (i32, i32) {
    match i {
        0 => (20, 33),
        1 => (143, 33),
        _ => super::player_part(i, 2, 84, 142),
    }
}

/// `getOffscreenRows`: the rows of the list that do not fit.
pub fn offscreen_rows(n: usize) -> i32 {
    (n as i32 + COLUMNS as i32 - 1) / COLUMNS as i32 - 3
}

/// `isScrollBarActive`: more cuts than the 12 cells.
pub fn scroll_active(n: usize) -> bool {
    n > VISIBLE
}

/// The index of the first cut shown for a scroll position (`startIndex = (int)(scrollOffs * rows + 0.5) * 4`).
pub fn start_for(scroll: f32, n: usize) -> usize {
    ((scroll * offscreen_rows(n).max(0) as f32 + 0.5) as i32).max(0) as usize * COLUMNS
}

/// The scroller's y offset below `SCROLLER_Y` (`(int)(41 * scrollOffs)`).
pub fn scroller_offset(scroll: f32) -> i32 {
    (41.0f32 * scroll) as i32
}

/// The scroll position a mouse at `my` (relative to the panel) means while dragging (`mouseDragged`).
pub fn scroll_from_mouse(my: i32) -> f32 {
    (((my - LIST_Y) as f32 - 7.5f32) / (TRACK_H as f32 - 15.0f32)).clamp(0.0, 1.0)
}

/// The cut under a click at (`mx`, `my`) relative to the panel: the cell must be one of the 12 shown and name a cut that exists
/// (`mouseClicked`: the cells start at y 14, the item sprites 2 lower).
pub fn cell_at(mx: i32, my: i32, start: usize, n: usize) -> Option<usize> {
    let (dx, dy) = (mx - LIST_X, my - LIST_Y);
    if dx < 0 || dy < 0 {
        return None;
    }
    let (col, row) = ((dx / CELL_W) as usize, (dy / CELL_H) as usize);
    if col >= COLUMNS || row >= VISIBLE / COLUMNS {
        return None;
    }
    let index = start + row * COLUMNS + col;
    (index < n).then_some(index)
}

/// Whether a click at (`mx`, `my`) relative to the panel grabs the scroller's track (`mouseClicked`: x 119..131, y 9..63).
pub fn on_track(mx: i32, my: i32) -> bool {
    (SCROLLER_X..SCROLLER_X + SCROLLER_W).contains(&mx) && (9..9 + TRACK_H).contains(&my)
}

/// The screen's own state: the scroll position, the first cut shown and whether the scroller is held.
#[derive(Default, Debug)]
pub struct State {
    pub scroll: f32,
    pub start: usize,
    pub scrolling: bool,
}

impl State {
    /// `containerChanged`: without an input the list is back at the top (a list that got shorter than the position says is too).
    pub fn sync(&mut self, n: usize) {
        if n == 0 || self.start >= n || !scroll_active(n) {
            self.scroll = 0.0;
            self.start = 0;
        }
    }

    /// `mouseScrolled`: one notch of the wheel (positive = up) moves the list by 1 / rows of its length.
    pub fn wheel(&mut self, notches: i32, n: usize) {
        if !scroll_active(n) {
            return;
        }
        let rows = offscreen_rows(n) as f32;
        self.scroll = (self.scroll - notches.signum() as f32 / rows).clamp(0.0, 1.0);
        self.start = start_for(self.scroll, n);
    }

    /// `mouseDragged` with the scroller held: the mouse is at `my` relative to the panel.
    pub fn drag(&mut self, my: i32, n: usize) {
        if self.scrolling && scroll_active(n) {
            self.scroll = scroll_from_mouse(my);
            self.start = start_for(self.scroll, n);
        }
    }
}

/// What the open menu offers: the results of the input's cuts in the list's order, and the chosen one (only when the choice was made for this input).
pub fn offers(player: &SharedPlayer) -> (Vec<ItemStack>, Option<usize>) {
    let p = player.borrow();
    let Some(open) = p.open.as_ref() else { return (Vec::new(), None) };
    if !matches!(open.menu.kind, MenuKind::Stonecutter(..)) {
        return (Vec::new(), None);
    }
    let Some(key) = open.menu.grid.first().and_then(|g| g.as_ref()).filter(|s| s.size > 0).map(cuts::key_of) else { return (Vec::new(), None) };
    let list: Vec<ItemStack> = cuts::cuts_for(key).map(|c| ItemStack::new(c.result.0, c.result.1, c.result.2)).collect();
    let chosen = (open.menu.cutter.input == Some(key)).then_some(open.menu.cutter.selected).and_then(|i| usize::try_from(i).ok()).filter(|&i| i < list.len());
    (list, chosen)
}

/// Draws the whole bound texture over the rectangle (a single sprite file).
fn draw_full(x: i32, y: i32, w: i32, h: i32) {
    crate::container::draw_sprite(x, y, w, h, 0.0, [0.0, 1.0, 0.0, 1.0]);
}

/// Draws the sprite file `dest` over the rectangle, or `flat` (an ARGB colour) when the folder has no such file.
fn sprite(ctx: &mut Ctx, dest: &str, x: i32, y: i32, w: i32, h: i32, flat: i32) {
    if ctx.bind_backport(dest) {
        unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
        draw_full(x, y, w, h);
    } else {
        crate::gui::fill(&mut ctx.tess, x, y, x + w, y + h, flat);
    }
}

/// `renderBg`: the panel, the scroller and the cells of the list (the results themselves are drawn by [`render_overlay`]).
pub fn render_background(ctx: &mut Ctx, st: &ContainerState, player: &SharedPlayer, s: &State, mouse_x: i32, mouse_y: i32) {
    unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
    if ctx.bind_backport(PANEL) {
        crate::gui::draw_texture(&mut ctx.tess, st.draw_offset, st.x, st.y, 0, 0, st.background_width, st.background_height);
    } else {
        // the dispenser's panel with its 3 x 3 grid painted over and two slot frames where the input and the result go
        ctx.bind("textures/gui/container/dispenser.png");
        crate::gui::draw_texture(&mut ctx.tess, st.draw_offset, st.x, st.y, 0, 0, st.background_width, st.background_height);
        crate::gui::fill(&mut ctx.tess, st.x + 61, st.y + 16, st.x + 115, st.y + 70, 0xFFC6C6C6u32 as i32);
        unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
        ctx.bind("textures/gui/container/dispenser.png");
        for sx in [19, 142] {
            crate::gui::draw_texture(&mut ctx.tess, st.draw_offset, st.x + sx, st.y + 32, 61, 16, 18, 18);
        }
    }
    let (list, chosen) = offers(player);
    let n = list.len();
    let (px, py) = (mouse_x - st.x, mouse_y - st.y);
    let dest = if scroll_active(n) { SCROLLER } else { SCROLLER_DISABLED };
    sprite(ctx, dest, st.x + SCROLLER_X, st.y + SCROLLER_Y + scroller_offset(s.scroll), SCROLLER_W, SCROLLER_H, if scroll_active(n) { 0xFFE0E0E0u32 as i32 } else { 0xFF9A9A9Au32 as i32 });
    for i in s.start..(s.start + VISIBLE).min(n) {
        let j = i - s.start;
        let (cx, cy) = (LIST_X + (j % COLUMNS) as i32 * CELL_W, LIST_Y + (j / COLUMNS) as i32 * CELL_H + 2);
        let hovered = px >= cx && py >= cy && px < cx + CELL_W && py < cy + CELL_H;
        let (dest, flat) = if chosen == Some(i) {
            (RECIPE_SELECTED, 0xFF5A78C8u32 as i32)
        } else if hovered {
            (RECIPE_HIGHLIGHTED, 0xFFB4B4B4u32 as i32)
        } else {
            (RECIPE, 0xFF8B8B8Bu32 as i32)
        };
        sprite(ctx, dest, st.x + cx, st.y + cy - 1, CELL_W, CELL_H, flat);
    }
}

/// "Stonecutter" at (8, 4) and "Inventory" at (8, backgroundHeight - 94).
pub fn render_labels(ctx: &mut Ctx, st: &ContainerState, title: &str) {
    ctx.font.draw(&mut ctx.res, &mut ctx.tess, title, 8, 4, 4210752, false);
    let t = ctx.lang.translate("container.inventory");
    ctx.font.draw(&mut ctx.res, &mut ctx.tess, &t, 8, st.background_height - 94, 4210752, false);
}

/// After the container: the result of each shown cut on its cell, and the tooltip of the one under the mouse.
pub fn render_overlay(ctx: &mut Ctx, st: &mut ContainerState, player: &SharedPlayer, s: &State, mouse_x: i32, mouse_y: i32) {
    let (list, _) = offers(player);
    if list.is_empty() {
        return;
    }
    unsafe {
        gl::PushMatrix();
        crate::item_render::lighting::turn_on_gui();
        gl::Disable(gl::LIGHTING);
        gl::Enable(crate::item_render::RESCALE_NORMAL);
        gl::Enable(0x0B57); // GL_COLOR_MATERIAL
        gl::Enable(gl::LIGHTING);
    }
    st.items.z_offset = 100.0;
    let (px, py) = (mouse_x - st.x, mouse_y - st.y);
    let mut tip = None;
    for (i, stack) in list.iter().enumerate().skip(s.start).take(VISIBLE) {
        let j = i - s.start;
        let (cx, cy) = (LIST_X + (j % COLUMNS) as i32 * CELL_W, LIST_Y + (j / COLUMNS) as i32 * CELL_H + 2);
        st.items.render_gui_item_with_glint(ctx, Some(stack), st.x + cx, st.y + cy);
        st.items.render_gui_item_decoration(ctx, Some(stack), st.x + cx, st.y + cy, None);
        if px >= cx && py >= cy && px < cx + CELL_W && py < cy + CELL_H {
            tip = Some(i);
        }
    }
    st.items.z_offset = 0.0;
    unsafe { gl::Disable(gl::LIGHTING) };
    if let Some(i) = tip {
        let lines = item_tooltip_lines(ctx, &list[i]);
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

    #[test]
    fn slot_layout() {
        assert_eq!((slot_pos(0), slot_pos(1)), ((20, 33), (143, 33)));
        assert_eq!(slot_pos(2), (8, 84));
        assert_eq!(slot_pos(2 + 26), (8 + 8 * 18, 84 + 2 * 18));
        assert_eq!(slot_pos(29), (8, 142));
        assert_eq!(slot_pos(37), (8 + 8 * 18, 142));
    }

    #[test]
    fn the_list_has_twelve_cells_and_a_click_names_the_cut_under_it() {
        // 5 cuts (stone): row 0 holds cells 0..3 and the first cell of row 1
        let n = 5;
        assert_eq!(cell_at(52, 14, 0, n), Some(0));
        assert_eq!(cell_at(52 + 15, 14 + 17, 0, n), Some(0));
        assert_eq!(cell_at(52 + 16, 14, 0, n), Some(1));
        assert_eq!(cell_at(52 + 3 * 16, 14, 0, n), Some(3));
        assert_eq!(cell_at(52, 14 + 18, 0, n), Some(4));
        assert_eq!(cell_at(52 + 16, 14 + 18, 0, n), None, "no sixth cut");
        assert_eq!(cell_at(51, 14, 0, n), None);
        assert_eq!(cell_at(52, 13, 0, n), None);
        assert_eq!(cell_at(52 + 64, 14, 0, n), None, "past the fourth column");
        assert_eq!(cell_at(52, 14 + 54, 0, 40), None, "past the third row");
        // scrolled by a row: the first cell is cut 4
        assert_eq!(cell_at(52, 14, 4, 20), Some(4));
        assert_eq!(cell_at(52 + 16 * 3, 14 + 18 * 2, 4, 20), Some(15));
    }

    #[test]
    fn the_scroller_is_active_past_twelve_cuts_and_maps_the_position_to_a_row() {
        assert!(!scroll_active(12) && scroll_active(13));
        assert_eq!(offscreen_rows(13), 1);
        assert_eq!(offscreen_rows(16), 1);
        assert_eq!(offscreen_rows(17), 2);
        assert_eq!(start_for(0.0, 17), 0);
        assert_eq!(start_for(1.0, 17), 8);
        assert_eq!(start_for(0.5, 17), 4);
        assert_eq!(start_for(0.4, 13), 0, "one hidden row: the lower half is the second page");
        assert_eq!(start_for(0.6, 13), 4);
        assert_eq!((scroller_offset(0.0), scroller_offset(1.0), scroller_offset(0.5)), (0, 41, 20));
        assert_eq!(scroll_from_mouse(14), 0.0);
        assert_eq!(scroll_from_mouse(14 + 54), 1.0);
        assert!((scroll_from_mouse(14 + 27) - (27.0 - 7.5) / 39.0).abs() < 1e-6);
        assert!(on_track(119, 9) && on_track(130, 62) && !on_track(131, 30) && !on_track(125, 63) && !on_track(125, 8));
    }

    #[test]
    fn wheel_and_drag_move_the_list_and_a_short_list_resets_it() {
        let mut s = State::default();
        s.wheel(-1, 40);
        assert!(s.scroll > 0.0 && s.start == 4 * ((s.scroll * offscreen_rows(40) as f32 + 0.5) as usize));
        for _ in 0..50 {
            s.wheel(-1, 40);
        }
        assert_eq!((s.scroll, s.start), (1.0, 4 * offscreen_rows(40) as usize));
        s.wheel(3, 40);
        assert!(s.scroll < 1.0);
        for _ in 0..50 {
            s.wheel(1, 40);
        }
        assert_eq!((s.scroll, s.start), (0.0, 0));
        // no wheel with 12 or fewer cuts
        s.wheel(-1, 12);
        assert_eq!((s.scroll, s.start), (0.0, 0));
        // the held scroller follows the mouse; a released one does not
        s.drag(14 + 54, 20);
        assert_eq!(s.start, 0);
        s.scrolling = true;
        s.drag(14 + 54, 20);
        assert_eq!((s.scroll, s.start), (1.0, 4 * offscreen_rows(20) as usize));
        // the input changes to something with 5 cuts: back to the top
        s.sync(5);
        assert_eq!((s.scroll, s.start), (0.0, 0));
        // no input at all too
        s.start = 8;
        s.scroll = 1.0;
        s.sync(0);
        assert_eq!((s.scroll, s.start), (0.0, 0));
    }
}
