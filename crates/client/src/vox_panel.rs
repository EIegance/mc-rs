//! VOX (alpha 5, A5-7, `docs/extensions/villagers/ALPHA5.md` 1.8; user 2026-11-15: "exactly like the 1.14 UI, but with the extra info and tabs"): the shared widgets of the
//! villager screens, so the Ledger, the Consul's Ledger and the setup screen look like the 1.14 trading screen (`container_screens::trade_vox`): the grey bevelled
//! container panel with the container's own text colour (no shadow), slot-like insets for the lists, a list with the modern scroll handle, the small XP-style bar, level
//! pips, tick / cross boxes, bevelled buttons, and the tab row (item icon each, a tooltip) that sticks out over the panel's top edge like the creative inventory's.
//! Everything is drawn with flat fills in vanilla's colours (no asset needed); the item icons are queued ([`Icons`]) and drawn last, with the GUI lighting, so they
//! are never under a fill.

use crate::font::TextRenderer;
use crate::gui::{self, Button};
use crate::item_render::{lighting, ItemRenderer};
use crate::Ctx;
use mc_core::item::ItemStack;
use render_gl::gl;

/// The panel's size (the trading screen's panel is 276 x 166; the Ledger has more rows to show).
pub const PW: i32 = 276;
pub const PH: i32 = 196;
/// A tab: 28 wide, sticking 26 px out over the panel's top edge; the tabs are 29 px apart from the panel's left + 4.
pub const TAB_W: i32 = 28;
pub const TAB_UP: i32 = 26;
const TAB_STEP: i32 = 29;
const TAB_X: i32 = 4;

/// The container's text colours (vanilla's `0x404040` title grey and its siblings on the `0xC6C6C6` panel).
pub const TEXT: i32 = 0x404040;
pub const DIM: i32 = 0x707070;
/// The secondary text on an inset (the list's grey background).
pub const SUB: i32 = 0x505050;
pub const GOOD: i32 = 0x1B6E1B;
pub const BAD: i32 = 0xA02020;
pub const WARN: i32 = 0x9A5E0C;
const BG: i32 = 0xFFC6C6C6u32 as i32;
const SLOT_BG: i32 = 0xFF8B8B8Bu32 as i32;
const BLACK: i32 = 0xFF000000u32 as i32;
const WHITE: i32 = 0xFFFFFFFFu32 as i32;
const SHADE: i32 = 0xFF555555u32 as i32;
const DARK: i32 = 0xFF373737u32 as i32;

/// Where the panel is on the screen: the panel's top left corner (the tabs are above it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub x: i32,
    pub y: i32,
}

impl Frame {
    /// The panel and its tab row centred on a `width` x `height` screen (never above the top edge).
    pub fn centered(width: i32, height: i32) -> Frame {
        Frame { x: (width - PW) / 2, y: ((height - PH - TAB_UP) / 2).max(0) + TAB_UP }
    }

    /// The tab (of `n`) under a point.
    pub fn tab_at(&self, mx: i32, my: i32, n: usize) -> Option<usize> {
        if !(self.y - TAB_UP..self.y).contains(&my) {
            return None;
        }
        let k = mx - self.x - TAB_X;
        if k < 0 {
            return None;
        }
        let i = (k / TAB_STEP) as usize;
        (i < n && k % TAB_STEP < TAB_W).then_some(i)
    }
}

/// The text without a shadow (the container's way).
pub fn text(ctx: &mut Ctx, s: &str, x: i32, y: i32, colour: i32) {
    ctx.font.draw(&mut ctx.res, &mut ctx.tess, s, x, y, colour, false);
}

/// Text whose right edge is at `right`.
pub fn text_right(ctx: &mut Ctx, s: &str, right: i32, y: i32, colour: i32) {
    let w = ctx.font.width(s);
    text(ctx, s, right - w, y, colour);
}

/// The text cut to `width` pixels.
pub fn fit(font: &TextRenderer, s: &str, width: i32) -> String {
    if font.width(s) <= width {
        s.to_string()
    } else {
        font.trim(s, width, false)
    }
}

/// The panel with its bevel, in vanilla's colours (the same as the trading screen's fallback).
pub fn panel(ctx: &mut Ctx, x: i32, y: i32, w: i32, h: i32) {
    let t = &mut ctx.tess;
    gui::fill(t, x, y, x + w, y + h, BLACK);
    gui::fill(t, x + 1, y + 1, x + w - 1, y + h - 1, WHITE);
    gui::fill(t, x + 3, y + 3, x + w - 1, y + h - 1, SHADE);
    gui::fill(t, x + 3, y + 3, x + w - 3, y + h - 3, BG);
}

/// A sunken area like a slot (the lists' background).
pub fn inset(ctx: &mut Ctx, x: i32, y: i32, w: i32, h: i32) {
    let t = &mut ctx.tess;
    gui::fill(t, x, y, x + w, y + h, DARK);
    gui::fill(t, x + 1, y + 1, x + w, y + h, WHITE);
    gui::fill(t, x + 1, y + 1, x + w - 1, y + h - 1, SLOT_BG);
}

/// One slot's frame (18 x 18 around a 16 x 16 item at (x, y)).
pub fn slot(ctx: &mut Ctx, x: i32, y: i32) {
    let t = &mut ctx.tess;
    gui::fill(t, x - 1, y - 1, x + 17, y + 17, DARK);
    gui::fill(t, x, y, x + 18, y + 18, WHITE);
    gui::fill(t, x, y, x + 17, y + 17, SLOT_BG);
}

/// The tab at index `i`, over the panel at `f` (the icon goes on top through [`Icons`]; its position is [`tab_icon_pos`]).
pub fn tab(ctx: &mut Ctx, f: Frame, i: usize, selected: bool, hover: bool) {
    let x = f.x + TAB_X + i as i32 * TAB_STEP;
    let (y0, y1) = if selected { (f.y - TAB_UP, f.y + 3) } else { (f.y - TAB_UP + 2, f.y) };
    let fill = if selected { BG } else if hover { 0xFFA8A8A8u32 as i32 } else { 0xFF8B8B8Bu32 as i32 };
    let t = &mut ctx.tess;
    gui::fill(t, x, y0, x + TAB_W, y1, BLACK);
    gui::fill(t, x + 1, y0 + 1, x + TAB_W - 1, y1, if selected { WHITE } else { fill });
    gui::fill(t, x + 2, y0 + 2, x + TAB_W - 1, y1, fill);
}

/// The top left of the 16 x 16 icon of tab `i`.
pub fn tab_icon_pos(f: Frame, i: usize, selected: bool) -> (i32, i32) {
    (f.x + TAB_X + i as i32 * TAB_STEP + 6, f.y - TAB_UP + if selected { 6 } else { 8 })
}

/// A bevelled button (the screen keeps the [`Button`] for its position, id and state; the vanilla widgets texture is not used).
pub fn button(ctx: &mut Ctx, b: &Button, mouse_x: i32, mouse_y: i32) {
    if !b.visible {
        return;
    }
    let hover = b.active && mouse_x >= b.x && mouse_x < b.x + b.width && mouse_y >= b.y && mouse_y < b.y + b.height;
    let (x, y, w, h) = (b.x, b.y, b.width, b.height);
    let t = &mut ctx.tess;
    gui::fill(t, x, y, x + w, y + h, BLACK);
    if b.active {
        gui::fill(t, x + 1, y + 1, x + w - 1, y + h - 1, SHADE);
        gui::fill(t, x + 1, y + 1, x + w - 2, y + h - 2, WHITE);
        gui::fill(t, x + 2, y + 2, x + w - 2, y + h - 2, if hover { 0xFFDADADAu32 as i32 } else { BG });
    } else {
        gui::fill(t, x + 1, y + 1, x + w - 1, y + h - 1, 0xFFA4A4A4u32 as i32);
    }
    let colour = if !b.active { 0x808080 } else if hover { 0x101010 } else { TEXT };
    let msg = fit(&ctx.font, &b.message, w - 4);
    let tw = ctx.font.width(&msg);
    text(ctx, &msg, x + (w - tw) / 2, y + (h - 8) / 2, colour);
}

/// A small bar like the trading screen's XP bar: a black frame, a dark well and the fill (`frac` 0 to 1, at least one pixel when above 0).
pub fn bar(ctx: &mut Ctx, x: i32, y: i32, w: i32, h: i32, frac: f32, colour: i32) {
    let t = &mut ctx.tess;
    gui::fill(t, x, y, x + w, y + h, BLACK);
    gui::fill(t, x + 1, y + 1, x + w - 1, y + h - 1, DARK);
    let inner = w - 2;
    let fill = fill_px(frac, inner);
    if fill > 0 {
        gui::fill(t, x + 1, y + 1, x + 1 + fill, y + h - 1, colour | 0xFF000000u32 as i32);
    }
}

/// The filled pixels of a bar `inner` wide for a fraction.
pub fn fill_px(frac: f32, inner: i32) -> i32 {
    if frac <= 0.0 || inner <= 0 {
        0
    } else {
        ((frac.clamp(0.0, 1.0) * inner as f32).round() as i32).clamp(1, inner)
    }
}

/// The level pips: `max` 5 x 5 boxes, the first `level` filled emerald green.
pub fn pips(ctx: &mut Ctx, x: i32, y: i32, level: u8, max: u8) {
    for i in 0..max {
        let px = x + i32::from(i) * 6;
        let filled = i < level;
        gui::fill(&mut ctx.tess, px, y, px + 5, y + 5, BLACK);
        gui::fill(&mut ctx.tess, px + 1, y + 1, px + 4, y + 4, if filled { 0xFF2FBF4Fu32 as i32 } else { SLOT_BG });
    }
}

/// How a need box looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Box9 {
    Met,
    Unmet,
    /// Unmet and about to cost a level.
    Warn,
}

/// A 9 x 9 box on a green, red or amber background with a tick or a cross (the need icons of the Ledger and of the trading screen).
pub fn need_box(ctx: &mut Ctx, x: i32, y: i32, state: Box9) {
    const TICK: [(i32, i32); 7] = [(1, 4), (2, 5), (3, 6), (4, 5), (5, 4), (6, 3), (7, 2)];
    const CROSS: [(i32, i32); 9] = [(2, 2), (3, 3), (4, 4), (5, 5), (6, 6), (6, 2), (5, 3), (3, 5), (2, 6)];
    let (bg, mark) = match state {
        Box9::Met => (0xFF2F9F3Fu32, true),
        Box9::Unmet => (0xFFC03030, false),
        Box9::Warn => (0xFFD08A20, false),
    };
    let t = &mut ctx.tess;
    gui::fill(t, x, y, x + 9, y + 9, BLACK);
    gui::fill(t, x + 1, y + 1, x + 8, y + 8, bg as i32);
    let shape: &[(i32, i32)] = if mark { &TICK } else { &CROSS };
    for &(dx, dy) in shape {
        gui::fill(t, x + dx, y + dy, x + dx + 1, y + dy + 1, WHITE);
    }
}

/// The scroll bar's handle height (the modern sprite does not grow with the list).
const HANDLE_H: i32 = 27;
const BAR_W: i32 = 6;

/// A scrolling list of equal rows at (x, y): the first row shown, the wheel and a held handle. The screen draws the rows; this owns the geometry.
#[derive(Clone, Debug, Default)]
pub struct ScrollList {
    pub start: usize,
    pub dragging: bool,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub row_h: i32,
    pub rows: usize,
}

impl ScrollList {
    pub fn new(row_h: i32, rows: usize) -> Self {
        Self { row_h, rows, ..Default::default() }
    }

    pub fn place(&mut self, x: i32, y: i32, w: i32) {
        self.x = x;
        self.y = y;
        self.w = w;
    }

    pub fn height(&self) -> i32 {
        self.rows as i32 * self.row_h
    }

    pub fn max_start(&self, n: usize) -> usize {
        n.saturating_sub(self.rows)
    }

    /// The handle's y (relative to the list's top) and height.
    pub fn handle(&self, n: usize) -> (i32, i32) {
        let m = self.max_start(n);
        if m == 0 {
            return (0, HANDLE_H.min(self.height()));
        }
        ((self.height() - HANDLE_H) * self.start.min(m) as i32 / m as i32, HANDLE_H)
    }

    /// The row index under a point (rows without an entry are none).
    pub fn row_at(&self, mx: i32, my: i32, n: usize) -> Option<usize> {
        if !(self.x..self.x + self.w).contains(&mx) || my < self.y {
            return None;
        }
        let row = ((my - self.y) / self.row_h) as usize;
        (row < self.rows && self.start + row < n).then_some(self.start + row)
    }

    /// The y of the shown row `row` (0 = the first shown).
    pub fn row_y(&self, row: usize) -> i32 {
        self.y + row as i32 * self.row_h
    }

    pub fn on_track(&self, mx: i32, my: i32) -> bool {
        (self.x + self.w + 2..self.x + self.w + 2 + BAR_W).contains(&mx) && (self.y..self.y + self.height()).contains(&my)
    }

    /// The first row for a mouse at `my` while the handle is held.
    pub fn start_from_mouse(&self, my: i32, n: usize) -> usize {
        let m = self.max_start(n);
        if m == 0 {
            return 0;
        }
        let f = ((my - self.y) as f32 - HANDLE_H as f32 / 2.0) / (self.height() - HANDLE_H).max(1) as f32;
        ((f.clamp(0.0, 1.0) * m as f32).round() as usize).min(m)
    }

    /// A left press: grabs the handle when it is on the track. Returns whether it did.
    pub fn press(&mut self, mx: i32, my: i32, n: usize) -> bool {
        if self.max_start(n) > 0 && self.on_track(mx, my) {
            self.dragging = true;
            self.start = self.start_from_mouse(my, n);
            return true;
        }
        false
    }

    /// The wheel (when the mouse is over the list or its bar) and a held handle.
    pub fn drive(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, n: usize) {
        let over = (self.x..self.x + self.w + 2 + BAR_W).contains(&mouse_x) && (self.y..self.y + self.height()).contains(&mouse_y);
        for d in std::mem::take(&mut ctx.wheel) {
            if over {
                self.start = if d > 0 { self.start.saturating_sub(1) } else { self.start + 1 };
            }
        }
        if !ctx.ui_mouse_down {
            self.dragging = false;
        }
        if self.dragging {
            self.start = self.start_from_mouse(mouse_y, n);
        }
        self.start = self.start.min(self.max_start(n));
    }

    /// The track and the handle (the track is the inset's right edge; greyed when nothing scrolls).
    pub fn draw_bar(&self, ctx: &mut Ctx, n: usize) {
        let bx = self.x + self.w + 2;
        let (hy, hh) = self.handle(n);
        let active = n > self.rows;
        let t = &mut ctx.tess;
        gui::fill(t, bx, self.y, bx + BAR_W, self.y + self.height(), DARK);
        gui::fill(t, bx + 1, self.y + hy, bx + BAR_W - 1, self.y + hy + hh, if active { 0xFFE0E0E0u32 as i32 } else { SLOT_BG });
    }
}

/// The depth the queued item icons are drawn at (and a screen's tooltip must be above it: `vox_ledger_screen::TOOLTIP_Z`).
pub const ICON_Z: f32 = 100.0;

/// The item icons of a frame, queued while the screen draws its fills and text, then drawn on top with the GUI lighting.
#[derive(Default)]
pub struct Icons {
    items: ItemRenderer,
    queue: Vec<(ItemStack, i32, i32)>,
}

impl Icons {
    /// An icon (a count above 1 is drawn on it).
    pub fn push(&mut self, id: i32, damage: i32, count: i32, x: i32, y: i32) {
        self.queue.push((ItemStack::new(id, count.max(1), damage), x, y));
    }

    /// Draws and clears the queue.
    pub fn flush(&mut self, ctx: &mut Ctx) {
        if self.queue.is_empty() {
            return;
        }
        lighting::turn_on_gui();
        unsafe {
            gl::Disable(gl::LIGHTING);
            gl::Enable(crate::item_render::RESCALE_NORMAL);
            gl::Enable(gl::COLOR_MATERIAL);
            gl::Enable(gl::LIGHTING);
        }
        self.items.z_offset = ICON_Z;
        for (stack, x, y) in std::mem::take(&mut self.queue) {
            self.items.render_gui_item_with_glint(ctx, Some(&stack), x, y);
            self.items.render_gui_item_decoration(ctx, Some(&stack), x, y, None);
        }
        self.items.z_offset = 0.0;
        unsafe {
            gl::Disable(gl::LIGHTING);
            gl::DepthMask(gl::TRUE);
            gl::Enable(gl::DEPTH_TEST);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_frame_is_centred_with_room_for_the_tabs() {
        let f = Frame::centered(480, 270);
        assert_eq!(f.x, (480 - PW) / 2);
        assert!(f.y >= TAB_UP, "the tabs are on the screen");
        assert_eq!(Frame::centered(480, 100).y, TAB_UP, "a short screen keeps the tabs on it");
    }

    #[test]
    fn a_tab_is_found_by_its_box_and_the_gap_between_tabs_is_none() {
        let f = Frame { x: 100, y: 40 };
        assert_eq!(f.tab_at(100 + TAB_X + 1, 20, 7), Some(0));
        assert_eq!(f.tab_at(100 + TAB_X + TAB_STEP + 5, 30, 7), Some(1));
        assert_eq!(f.tab_at(100 + TAB_X + TAB_W, 30, 7), None, "the gap");
        assert_eq!(f.tab_at(100 + TAB_X + 6 * TAB_STEP + 1, 30, 7), Some(6));
        assert_eq!(f.tab_at(100 + TAB_X + 7 * TAB_STEP + 1, 30, 7), None, "past the last tab");
        assert_eq!(f.tab_at(120, 41, 7), None, "inside the panel");
        assert_eq!(f.tab_at(120, 13, 7), None, "above the tabs");
        assert_eq!(f.tab_at(101, 30, 7), None, "left of the first");
    }

    #[test]
    fn a_bar_fills_one_pixel_at_least_once_it_has_anything() {
        assert_eq!(fill_px(0.0, 100), 0);
        assert_eq!(fill_px(0.001, 100), 1);
        assert_eq!(fill_px(0.5, 100), 50);
        assert_eq!(fill_px(2.0, 100), 100);
        assert_eq!(fill_px(0.5, 0), 0);
    }

    #[test]
    fn the_list_scrolls_by_rows_and_the_handle_follows() {
        let mut l = ScrollList::new(20, 6);
        l.place(10, 30, 200);
        assert_eq!(l.max_start(5), 0, "everything fits");
        assert_eq!(l.max_start(10), 4);
        l.start = 4;
        assert_eq!(l.handle(10).0, l.height() - HANDLE_H, "the bottom");
        l.start = 0;
        assert_eq!(l.handle(10).0, 0);
        assert_eq!(l.start_from_mouse(30, 10), 0);
        assert_eq!(l.start_from_mouse(30 + l.height(), 10), 4);
        assert_eq!(l.start_from_mouse(1000, 3), 0, "a short list never scrolls");
    }

    #[test]
    fn rows_are_found_only_where_there_is_an_entry() {
        let mut l = ScrollList::new(20, 6);
        l.place(10, 30, 200);
        l.start = 2;
        assert_eq!(l.row_at(15, 31, 10), Some(2));
        assert_eq!(l.row_at(15, 30 + 20 * 5 + 1, 10), Some(7));
        assert_eq!(l.row_at(15, 30 + 20 * 5 + 1, 7), None, "past the last entry");
        assert_eq!(l.row_at(5, 40, 10), None, "left of the list");
        assert_eq!(l.row_at(15, 30 + 20 * 6, 10), None, "below the rows");
        assert_eq!(l.row_y(1), 50);
    }

    #[test]
    fn a_press_on_the_track_grabs_the_handle_only_when_the_list_scrolls() {
        let mut l = ScrollList::new(20, 6);
        l.place(10, 30, 200);
        let bx = 10 + 200 + 3;
        assert!(!l.press(bx, 40, 4), "nothing to scroll");
        assert!(l.press(bx, 30 + l.height() - 1, 10));
        assert!(l.dragging);
        assert_eq!(l.start, 4);
        assert!(!l.press(50, 40, 10), "not on the track");
    }
}
