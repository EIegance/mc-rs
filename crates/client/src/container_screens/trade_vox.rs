//! VOX: the trading screen of the Balanced Villager Overhaul (`docs/extensions/villagers/PLAN.md` 2.4), the 1.14 layout over `TraderMenu`'s slots: the offers in a list on the left
//! (7 rows of button-like trade rows and a scrollbar; a click selects the offer and asks the server to fill the payments, `MCRS|Vox` Pick), the payments and the result on the
//! right, "Farmer - Apprentice" (profession - level) centred over the green XP bar, the "Inventory" label over the player's grid. Two more tabs sit ABOVE the panel (VOX-UI,
//! playtest 0.7.16: nothing may overlap the 1.14 frame): the villager's needs (a tick or a cross each, the hint in the tooltip) and its village (happiness bars, prices, mourning,
//! the next re-roll, the station store), both laid out inside the list's column ([`AREA`]). The look is the modern (1.14+) merchant screen: its panel (`villager.png`, 276 x 166
//! of a 512 x 256 file) and sprites (scroller, the trade arrow, the out-of-stock cross, the XP bar) come from the backports' folder (`textures/gui/bp_villager*.png`, manifest
//! rows of `bp_vox_blocks`); a file that is absent falls back to flat fills in vanilla's colours; the rows are vanilla's own button texture (`gui/widgets.png`), as 1.14's
//! trade buttons are. Only used when the server said Hello (`vox_ui::active`); without it the vanilla merchant screen is used. Every tooltip is drawn last (the container
//! draws the slot tooltip after this overlay too: `Kind::tooltips_after_overlay`), so no icon covers it.

use crate::container::{item_tooltip_lines, render_tooltip, ContainerState};
use crate::gui;
use crate::player::SharedPlayer;
use crate::vox_panel as vp;
use crate::vox_ui::{self, HappyInfo, NeedsInfo, Trader};
use crate::Ctx;
use mc_core::item::ItemStack;
use mc_core::vox_ext::types::{Prof, LEVEL_NAMES};
use render_gl::gl;

pub const WIDTH: i32 = 276;
pub const HEIGHT: i32 = 166;
/// The list: 7 rows of 88 x 20 at (5, 18), the scrollbar at x 94.
pub const LIST_X: i32 = 5;
pub const LIST_Y: i32 = 18;
pub const ROW_W: i32 = 88;
pub const ROW_H: i32 = 20;
pub const ROWS: usize = 7;
pub const BAR_X: i32 = 94;
pub const BAR_W: i32 = 6;
pub const BAR_H: i32 = ROWS as i32 * ROW_H;
/// The scroller sprite's height (it does not grow with the list, as in the modern screen).
pub const SCROLL_H: i32 = 27;
/// The row's parts (relative to the panel): the first cost, the second cost, the arrow and the result.
pub const A_X: i32 = 10;
pub const B_X: i32 = 40;
pub const ARROW_X: i32 = 60;
pub const R_X: i32 = 73;
/// The XP bar of the villager's level (relative to the panel): x, y, width, height.
pub const XP_BAR: (i32, i32, i32, i32) = (136, 16, 102, 5);
/// The big out-of-stock cross over the arrow between the payments and the result.
pub const SOLD_X: i32 = 182;
pub const SOLD_Y: i32 = 35;
/// The 1.14 labels: the list's name centred at x 53 (y 6), the title centred at x 187 (y 6), "Inventory" at (107, 72).
pub const LABEL_Y: i32 = 6;
pub const LIST_LABEL_X: i32 = 53;
pub const TITLE_X: i32 = 187;
pub const INV_LABEL: (i32, i32) = (107, 72);
/// The right half's text column (the title and the warning line stay inside it).
pub const RIGHT: (i32, i32) = (104, 272);
/// The level warning line, between the XP bar and the payment slots' frames (y 36).
pub const WARN_Y: i32 = 25;
/// The backports' files (`assets.tsv`, 1.21.7).
pub const PANEL: &str = "textures/gui/bp_villager.png";
const SCROLLER: &str = "textures/gui/bp_villager_scroller.png";
const SCROLLER_DISABLED: &str = "textures/gui/bp_villager_scroller_disabled.png";
const OUT_OF_STOCK: &str = "textures/gui/bp_villager_out_of_stock.png";
const ARROW: &str = "textures/gui/bp_villager_trade_arrow.png";
const ARROW_OUT: &str = "textures/gui/bp_villager_trade_arrow_out_of_stock.png";
const XP_BACKGROUND: &str = "textures/gui/bp_villager_xp_background.png";
const XP_CURRENT: &str = "textures/gui/bp_villager_xp_current.png";
/// Every file the screen reads (the manifest test checks each has a row).
#[cfg(test)]
const FILES: [&str; 8] = [PANEL, SCROLLER, SCROLLER_DISABLED, OUT_OF_STOCK, ARROW, ARROW_OUT, XP_BACKGROUND, XP_CURRENT];
/// The tabs sit above the panel: an unselected tab is `TAB_H` tall and ends at the panel's top edge, the selected one is 2 px taller and covers the edge (it joins the panel).
pub const TAB_H: i32 = 12;
pub const TAB_Y: i32 = -TAB_H;
/// (label, x, width): the text (33, 29 and 35 px in the game font) plus 5 px each side, 2 px between tabs.
pub const TABS: [(&str, i32, i32); 3] = [("Trades", 4, 43), ("Needs", 49, 39), ("Village", 90, 45)];
/// The area of the Needs and Village tabs (relative to the panel): the list's column with its scrollbar (x, y, w, h).
pub const AREA: (i32, i32, i32, i32) = (LIST_X, LIST_Y, BAR_X + BAR_W - LIST_X, BAR_H);
/// The padding inside [`AREA`] and the height of a text line.
pub const PAD: i32 = 3;
pub const LINE_H: i32 = 10;
/// A Needs row: a 9 x 9 box and the need's name, 12 px apart.
pub const NEED_ROW_H: i32 = 12;
/// The station store slots of the Village tab: one row (the whole store is the workstation's own screen, `vox_station_screen`).
pub const STORE_COLS: usize = 5;
const COL_BG: i32 = 0xFFC6C6C6u32 as i32;

/// The payments (136, 37) and (162, 37), the result (220, 37), then the player's inventory (108, 84) and hotbar (108, 142).
pub fn slot_pos(i: usize) -> (i32, i32) {
    match i {
        0 => (136, 37),
        1 => (162, 37),
        2 => (220, 37),
        _ => {
            let k = (i - 3) as i32;
            if k < 27 {
                (108 + k % 9 * 18, 84 + k / 9 * 18)
            } else {
                (108 + (k - 27) * 18, 142)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Trades,
    Needs,
    Village,
}

/// The screen's own state.
#[derive(Default)]
pub struct State {
    pub tab: Tab,
    /// The first offer shown.
    pub start: usize,
    pub dragging: bool,
}

/// The tab under a point (relative to the panel).
pub fn tab_at(px: i32, py: i32) -> Option<Tab> {
    if !(TAB_Y..0).contains(&py) {
        return None;
    }
    [Tab::Trades, Tab::Needs, Tab::Village].into_iter().zip(TABS).find(|(_, (_, x, w))| px >= *x && px < x + w).map(|(t, _)| t)
}

/// A tab's box (relative to the panel): x, y, w, h (the selected one is 2 px taller and reaches 1 px into the panel's edge).
pub fn tab_rect(i: usize, selected: bool) -> (i32, i32, i32, i32) {
    let (_, x, w) = TABS[i];
    if selected {
        (x, TAB_Y - 2, w, TAB_H + 3)
    } else {
        (x, TAB_Y, w, TAB_H)
    }
}

/// The offer row under a point (relative to the panel), for the first shown row `start` and `n` offers.
pub fn row_at(px: i32, py: i32, start: usize, n: usize) -> Option<usize> {
    let (dx, dy) = (px - LIST_X, py - LIST_Y);
    if !(0..ROW_W).contains(&dx) || dy < 0 {
        return None;
    }
    let row = (dy / ROW_H) as usize;
    (row < ROWS && start + row < n).then_some(start + row)
}

/// What of a row a point (relative to the panel) is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    CostA,
    CostB,
    Result,
}

/// The stack of a row under a point's x (relative to the panel): 16 wide each.
pub fn part_at(px: i32) -> Option<Part> {
    [(A_X, Part::CostA), (B_X, Part::CostB), (R_X, Part::Result)].into_iter().find(|(x, _)| (*x..*x + 16).contains(&px)).map(|(_, p)| p)
}

/// The width in pixels of the XP bar's fill for a fraction `done` (0 to 1): none at 0, else at least 1 pixel (the modern bar draws `l + 1`).
pub fn bar_fill_px(done: f32) -> i32 {
    let w = XP_BAR.2 - 2;
    if done <= 0.0 {
        0
    } else {
        ((done.clamp(0.0, 1.0) * w as f32) as i32 + 1).min(w + 2)
    }
}

/// The most the list can scroll: the offers that do not fit.
pub fn max_start(n: usize) -> usize {
    n.saturating_sub(ROWS)
}

/// The scrollbar's handle: its y (relative to the list's top) and height for a scroll position.
pub fn handle(start: usize, n: usize) -> (i32, i32) {
    if n <= ROWS {
        return (0, SCROLL_H);
    }
    let y = (BAR_H - SCROLL_H) * start as i32 / max_start(n) as i32;
    (y, SCROLL_H)
}

/// The first row shown for a mouse at `py` (relative to the panel) while the handle is held.
pub fn start_from_mouse(py: i32, n: usize) -> usize {
    let m = max_start(n);
    if m == 0 {
        return 0;
    }
    let (_, h) = handle(0, n);
    let f = ((py - LIST_Y) as f32 - h as f32 / 2.0) / (BAR_H - h).max(1) as f32;
    ((f.clamp(0.0, 1.0) * m as f32).round() as usize).min(m)
}

/// Whether a point (relative to the panel) is on the scrollbar's track.
pub fn on_track(px: i32, py: i32) -> bool {
    (BAR_X..BAR_X + BAR_W).contains(&px) && (LIST_Y..LIST_Y + BAR_H).contains(&py)
}

/// The 1.14 title: "Farmer - Apprentice" (a villager without levels: its profession alone).
pub fn title(prof: u8, level: u8) -> String {
    match Prof::from_id(prof) {
        None => "Villager".to_string(),
        Some(p @ (Prof::Unemployed | Prof::Nitwit | Prof::Consul | Prof::Bandit)) => p.name().to_string(),
        Some(p) => format!("{} - {}", p.name(), LEVEL_NAMES[usize::from(level.clamp(1, 5) - 1)]),
    }
}

/// The line under the XP bar: only a level at risk (1.14 has no line there; the XP is the bar's tooltip). Short enough for the right half.
pub fn warning_line(needs: Option<&NeedsInfo>, level: u8) -> Option<String> {
    let n = needs.filter(|n| n.bad_days > 0 && level > 1)?;
    let left = n.needs.iter().find(|r| r.hint == mc_net::vox_channel::hint::LEVEL_WARNING).map_or(0, |r| r.have);
    Some(match left {
        0 => "Level at risk: needs unmet".to_string(),
        1 => "Level at risk: 1 day left".to_string(),
        n => format!("Level at risk: {n} days left"),
    })
}

/// The panel with its bevel, in vanilla's colours.
fn panel(ctx: &mut Ctx, x: i32, y: i32, w: i32, h: i32) {
    vp::panel(ctx, x, y, w, h);
}

/// A slot's frame (18 x 18 around the item's 16 x 16).
fn slot_frame(ctx: &mut Ctx, x: i32, y: i32) {
    vp::slot(ctx, x, y);
}

/// A 7 x 7 tick or cross, in pixels.
fn mark(ctx: &mut Ctx, x: i32, y: i32, tick: bool, colour: i32) {
    const TICK: [(i32, i32); 8] = [(0, 4), (1, 5), (2, 6), (3, 5), (4, 4), (5, 3), (6, 2), (7, 1)];
    const CROSS: [(i32, i32); 11] = [(1, 1), (2, 2), (3, 3), (4, 4), (5, 5), (6, 6), (6, 1), (5, 2), (4, 3), (2, 5), (1, 6)];
    let pixels: &[(i32, i32)] = if tick { &TICK } else { &CROSS };
    for &(dx, dy) in pixels {
        gui::fill(&mut ctx.tess, x + dx, y + dy, x + dx + 1, y + dy + 1, colour);
    }
}

/// One tab above the panel: the selected one in the panel's grey with the white bevel, joining the panel; the others darker.
fn draw_tab(ctx: &mut Ctx, x: i32, y: i32, i: usize, on: bool, hover: bool) {
    let (tx, ty, tw, th) = tab_rect(i, on);
    let (x0, y0, x1, y1) = (x + tx, y + ty, x + tx + tw, y + ty + th);
    let t = &mut ctx.tess;
    gui::fill(t, x0, y0, x1, y1, 0xFF000000u32 as i32);
    if on {
        gui::fill(t, x0 + 1, y0 + 1, x1 - 1, y1, 0xFFFFFFFFu32 as i32);
        gui::fill(t, x0 + 2, y0 + 2, x1 - 1, y1, 0xFF555555u32 as i32);
        gui::fill(t, x0 + 2, y0 + 2, x1 - 2, y1, COL_BG);
    } else {
        let fill = if hover { 0xFFB0B0B0u32 } else { 0xFF8B8B8B };
        gui::fill(t, x0 + 1, y0 + 1, x1 - 1, y1, fill as i32);
    }
    let label = TABS[i].0;
    let lw = ctx.font.width(label);
    vp::text(ctx, label, x0 + (tw - lw) / 2, y0 + if on { 4 } else { 2 }, if on { vp::TEXT } else { 0x2A2A2A });
}

/// `renderMenuBackground`: the tabs above the panel, the panel (the modern texture or flat fills with the slots' frames and the scrollbar's track).
pub fn render_background(ctx: &mut Ctx, st: &ContainerState, s: &State, mouse_x: i32, mouse_y: i32) {
    unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
    let (x, y) = (st.x, st.y);
    // (the unselected tabs first: the panel's edge covers their foot; the selected one after the panel)
    let tabs = [Tab::Trades, Tab::Needs, Tab::Village];
    for (i, tab) in tabs.iter().enumerate() {
        if s.tab != *tab {
            draw_tab(ctx, x, y, i, false, tab_at(mouse_x - x, mouse_y - y) == Some(*tab));
        }
    }
    unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
    if ctx.bind_backport(PANEL) {
        // the modern panel: the slots' frames, the scrollbar's track and the arrow are in it (a 276 x 166 corner of the 512 x 256 file)
        unsafe {
            gl::Enable(gl::TEXTURE_2D);
            gl::Enable(gl::BLEND);
        }
        crate::container::draw_sprite(x, y, WIDTH, HEIGHT, st.draw_offset, [0.0, WIDTH as f32 / 512.0, 0.0, HEIGHT as f32 / 256.0]);
    } else {
        panel(ctx, x, y, WIDTH, HEIGHT);
        for i in 0..39 {
            let (sx, sy) = slot_pos(i);
            slot_frame(ctx, x + sx, y + sy);
        }
        // the scrollbar's track, sunken like a slot
        vp::inset(ctx, x + BAR_X - 1, y + LIST_Y - 1, BAR_W + 2, BAR_H + 2);
        // the arrow between the payments and the result
        let ar = 0xFF555555u32 as i32;
        gui::fill(&mut ctx.tess, x + 188, y + 43, x + 204, y + 46, ar);
        gui::fill(&mut ctx.tess, x + 204, y + 40, x + 206, y + 49, ar);
        gui::fill(&mut ctx.tess, x + 206, y + 41, x + 208, y + 48, ar);
        gui::fill(&mut ctx.tess, x + 208, y + 42, x + 210, y + 47, ar);
    }
    if let Some(i) = tabs.iter().position(|t| *t == s.tab) {
        draw_tab(ctx, x, y, i, true, false);
    }
    unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
}

/// Draws the sprite file `dest` (the part `u` of its width) at (x, y, w, h); `false` when the folder has no such file (the caller draws its fallback).
fn sprite(ctx: &mut Ctx, dest: &str, x: i32, y: i32, w: i32, h: i32, u: f32) -> bool {
    if !ctx.bind_backport(dest) {
        return false;
    }
    unsafe {
        gl::Enable(gl::TEXTURE_2D);
        gl::Enable(gl::BLEND);
        gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
    }
    crate::container::draw_sprite(x, y, w, h, 0.0, [0.0, u, 0.0, 1.0]);
    true
}

fn draw_stack(ctx: &mut Ctx, st: &mut ContainerState, stack: &ItemStack, x: i32, y: i32) {
    if stack.size > 0 {
        st.items.render_gui_item_with_glint(ctx, Some(stack), x, y);
        st.items.render_gui_item_decoration(ctx, Some(stack), x, y, None);
    }
}

/// The offers' rows: each a vanilla button (1.14's `TradeOfferButton`; highlighted under the mouse and when chosen), the arrow (a crossed red one when the offer is
/// used up), then the scrollbar's handle. The stacks come after, with the item lighting on ([`render_row_items`]).
fn render_rows(ctx: &mut Ctx, st: &mut ContainerState, trader: &Trader, s: &State, selected: usize, mouse_x: i32, mouse_y: i32) {
    let (x, y) = (st.x, st.y);
    let n = trader.offers.len();
    let hovered = row_at(mouse_x - x, mouse_y - y, s.start, n);
    ctx.bind("textures/gui/widgets.png");
    unsafe {
        gl::Enable(gl::TEXTURE_2D);
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
    }
    for row in 0..ROWS {
        let i = s.start + row;
        if i >= n {
            break;
        }
        let (rx, ry) = (x + LIST_X, y + LIST_Y + row as i32 * ROW_H);
        let v = if i == selected || hovered == Some(i) { 86 } else { 66 };
        gui::draw_texture(&mut ctx.tess, 0.0, rx, ry, 0, v, ROW_W / 2, ROW_H);
        gui::draw_texture(&mut ctx.tess, 0.0, rx + ROW_W / 2, ry, 200 - ROW_W / 2, v, ROW_W / 2, ROW_H);
    }
    for row in 0..ROWS {
        let i = s.start + row;
        if i >= n {
            break;
        }
        let ry = y + LIST_Y + row as i32 * ROW_H;
        let o = &trader.offers[i];
        let (ax, ay) = (x + ARROW_X, ry + 5);
        if !sprite(ctx, if o.sold_out() { ARROW_OUT } else { ARROW }, ax, ay, 10, 9, 1.0) {
            gui::fill(&mut ctx.tess, ax, ay + 3, ax + 8, ay + 5, 0xFF555555u32 as i32);
            gui::fill(&mut ctx.tess, ax + 8, ay + 1, ax + 10, ay + 7, 0xFF555555u32 as i32);
            if o.sold_out() {
                mark(ctx, ax + 1, ay + 1, false, 0xFFCC2222u32 as i32);
            }
        }
    }
    // the scrollbar's handle (the track is the panel's; greyed when nothing scrolls)
    let (hy, hh) = handle(s.start, n);
    let active = n > ROWS;
    if !sprite(ctx, if active { SCROLLER } else { SCROLLER_DISABLED }, x + BAR_X, y + LIST_Y + hy, BAR_W, hh, 1.0) {
        gui::fill(&mut ctx.tess, x + BAR_X, y + LIST_Y + hy, x + BAR_X + BAR_W, y + LIST_Y + hy + hh, 0xFF000000u32 as i32);
        gui::fill(&mut ctx.tess, x + BAR_X, y + LIST_Y + hy, x + BAR_X + BAR_W - 1, y + LIST_Y + hy + hh - 1, if active { 0xFFE0E0E0u32 } else { 0xFF8B8B8B } as i32);
        gui::fill(&mut ctx.tess, x + BAR_X + 1, y + LIST_Y + hy + 1, x + BAR_X + BAR_W - 1, y + LIST_Y + hy + hh - 1, if active { 0xFFC0C0C0u32 } else { 0xFF707070 } as i32);
    }
}

/// The stacks of the rows (after the container's own items, with GUI lighting).
fn render_row_items(ctx: &mut Ctx, st: &mut ContainerState, trader: &Trader, s: &State) {
    let (x, y) = (st.x, st.y);
    for row in 0..ROWS {
        let Some(o) = trader.offers.get(s.start + row) else { break };
        let ry = y + LIST_Y + row as i32 * ROW_H + 2;
        draw_stack(ctx, st, &o.a, x + A_X, ry);
        if let Some(b) = &o.b {
            draw_stack(ctx, st, b, x + B_X, ry);
        }
        draw_stack(ctx, st, &o.r, x + R_X, ry);
    }
}

/// The bar's state: the filled fraction (0 to 1) and whether it is locked. From the Progress message (alpha 5: the villager's trade XP between its level's bounds), else from the
/// Needs message's days towards the next level (an older server, or one without the Village Work switch).
pub fn bar_state(prog: Option<&vox_ui::ProgressInfo>, needs: Option<&NeedsInfo>) -> Option<(f32, bool)> {
    if let Some(p) = prog {
        return Some((p.fraction(), p.locked));
    }
    needs.map(|n| ((n.progress / (n.progress + f32::from(n.days_next).max(0.01))).clamp(0.0, 1.0), false))
}

/// The tooltip of the bar: the XP and what fills it, or what the lock waits for (an older server: the days line of the Needs message).
pub fn xp_tooltip(prog: Option<&vox_ui::ProgressInfo>, needs: Option<&NeedsInfo>, level: u8) -> Vec<String> {
    if level >= 5 {
        return vec!["\u{a7}7Highest level".to_string()];
    }
    let Some(p) = prog else {
        return needs.map(|n| vec![format!("\u{a7}7{}", vox_ui::progress_line(n, level))]).unwrap_or_default();
    };
    let span = (p.to - p.from).max(0);
    if p.locked {
        let mut v = vec![format!("\u{a7}7Trade XP {span}/{span}"), "\u{a7}cLocked: the village must grow first".to_string(), "\u{a7}7The next level needs:".to_string()];
        v.extend(p.needs.iter().map(|n| format!("\u{a7}7- {}", vox_ui::need_name(n.need))));
        v
    } else {
        vec![format!("\u{a7}7Trade XP {}/{}", (p.xp - p.from).clamp(0, span), span), "\u{a7}7Every trade adds to it".to_string()]
    }
}

/// A 7 x 8 padlock at (x, y) (the locked bar's end): a shackle over a gold body.
fn lock_icon(ctx: &mut Ctx, x: i32, y: i32) {
    let t = &mut ctx.tess;
    gui::fill(t, x + 1, y, x + 6, y + 4, 0xFF000000u32 as i32);
    gui::fill(t, x + 2, y + 1, x + 5, y + 4, COL_BG);
    gui::fill(t, x, y + 3, x + 7, y + 8, 0xFF000000u32 as i32);
    gui::fill(t, x + 1, y + 4, x + 6, y + 7, 0xFFD0A030u32 as i32);
}

/// The labels (the tab's name over the list, the title, "Inventory"), the XP bar with its lock, the warning line and the selected offer's red cross.
fn render_head(ctx: &mut Ctx, st: &ContainerState, s: &State, trader: &Trader, needs: Option<&NeedsInfo>, prog: Option<&vox_ui::ProgressInfo>, selected_sold_out: bool) {
    let (x, y) = (st.x, st.y);
    let label = TABS[[Tab::Trades, Tab::Needs, Tab::Village].iter().position(|t| *t == s.tab).unwrap_or(0)].0;
    let lw = ctx.font.width(label);
    vp::text(ctx, label, x + LIST_LABEL_X - lw / 2, y + LABEL_Y, vp::TEXT);
    let title = vp::fit(&ctx.font, &title(trader.prof, trader.level), RIGHT.1 - RIGHT.0);
    let tw = ctx.font.width(&title);
    vp::text(ctx, &title, x + TITLE_X - tw / 2, y + LABEL_Y, vp::TEXT);
    vp::text(ctx, "Inventory", x + INV_LABEL.0, y + INV_LABEL.1, vp::TEXT);
    // the XP bar (none from level 5 on): the XP towards the next level; amber when locked or when a level is at risk
    let (bx, by, bw, bh) = (x + XP_BAR.0, y + XP_BAR.1, XP_BAR.2, XP_BAR.3);
    if trader.level < 5 {
        let modern = sprite(ctx, XP_BACKGROUND, bx, by, bw, bh, 1.0);
        if !modern {
            gui::fill(&mut ctx.tess, bx, by, bx + bw, by + bh, 0xFF000000u32 as i32);
            gui::fill(&mut ctx.tess, bx + 1, by + 1, bx + bw - 1, by + bh - 1, 0xFF373737u32 as i32);
        }
        let state = bar_state(prog, needs);
        let amber = needs.is_some_and(|n| n.bad_days > 0) || state.is_some_and(|s| s.1);
        if let Some((done, locked)) = state {
            let fill = bar_fill_px(done);
            if fill > 0 {
                unsafe { gl::Color4f(1.0, if amber { 0.7 } else { 1.0 }, if amber { 0.3 } else { 1.0 }, 1.0) };
                if !(modern && sprite(ctx, XP_CURRENT, bx, by, fill.min(bw), bh, fill.min(bw) as f32 / bw as f32)) {
                    let colour = if amber { 0xFFD0A030u32 } else { 0xFF55CC55 };
                    gui::fill(&mut ctx.tess, bx + 1, by + 1, bx + fill.min(bw - 1), by + bh - 1, colour as i32);
                }
                unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
            }
            if locked {
                lock_icon(ctx, bx + bw + 3, by - 2);
            }
        }
    }
    if let Some(line) = warning_line(needs, trader.level) {
        let line = vp::fit(&ctx.font, &line, RIGHT.1 - RIGHT.0);
        let lw = ctx.font.width(&line);
        vp::text(ctx, &line, x + TITLE_X - lw / 2, y + WARN_Y, vp::WARN);
    }
    if selected_sold_out && !sprite(ctx, OUT_OF_STOCK, x + SOLD_X, y + SOLD_Y, 28, 21, 1.0) {
        mark(ctx, x + 195, y + 41, false, 0xFFCC2222u32 as i32);
    }
}

/// The Needs row `i`'s top (relative to the panel).
pub fn need_row_y(i: usize) -> i32 {
    AREA.1 + PAD + i as i32 * NEED_ROW_H
}

/// The needs tab: one row per need with its box, inside the list's column; the row under the mouse gives its tooltip (the hint, and how to fix it when the server
/// has the need hints on). Returns that tooltip.
fn render_needs(ctx: &mut Ctx, st: &mut ContainerState, needs: Option<&NeedsInfo>, mouse_x: i32, mouse_y: i32) -> Vec<String> {
    let (x, y) = (st.x, st.y);
    let (ax, ay, aw, ah) = AREA;
    vp::inset(ctx, x + ax, y + ay, aw, ah);
    let Some(n) = needs else {
        vp::text(ctx, "Loading...", x + ax + PAD + 1, y + ay + PAD + 1, vp::SUB);
        return Vec::new();
    };
    if n.needs.is_empty() {
        vp::text(ctx, "Nothing needed", x + ax + PAD + 1, y + ay + PAD + 1, vp::SUB);
    }
    let mut tip = Vec::new();
    let name_w = aw - PAD * 2 - 12;
    for (i, r) in n.needs.iter().enumerate() {
        let ry = y + need_row_y(i);
        if ry + NEED_ROW_H > y + ay + ah {
            break;
        }
        let state = match r.state {
            0 => vp::Box9::Met,
            3 => vp::Box9::Warn,
            _ => vp::Box9::Unmet,
        };
        vp::need_box(ctx, x + ax + PAD, ry, state);
        let name = vp::fit(&ctx.font, vox_ui::need_name(r.need), name_w);
        vp::text(ctx, &name, x + ax + PAD + 12, ry + 1, if r.state == 0 { vp::GOOD } else { vp::BAD });
        if (x + ax..x + ax + aw).contains(&mouse_x) && (ry - 1..ry + NEED_ROW_H - 1).contains(&mouse_y) {
            tip = if vox_ui::need_hints_on() {
                vox_ui::need_tooltip(r.need, r.state != 1, Some(r))
            } else {
                let hint = vox_ui::hint_text(r);
                let mut v = vec![format!("{}{}", if r.state == 0 { "\u{a7}a" } else { "\u{a7}c" }, vox_ui::need_name(r.need))];
                if !hint.is_empty() {
                    v.push(format!("\u{a7}7{hint}"));
                }
                v
            };
        }
    }
    tip
}

/// A tooltip line cut to `w` pixels; every piece keeps the line's leading colour code.
pub fn wrap_coloured(ctx: &Ctx, text: &str, w: i32) -> Vec<String> {
    let (code, body) = match text.strip_prefix('\u{a7}') {
        Some(rest) if rest.chars().next().is_some() => {
            let c = rest.chars().next().unwrap_or('7');
            (format!("\u{a7}{c}"), &rest[c.len_utf8()..])
        }
        _ => (String::new(), text),
    };
    wrap(ctx, body, w).into_iter().map(|l| format!("{code}{l}")).collect()
}

/// Text cut into lines of at most `w` pixels, at spaces.
pub fn wrap(ctx: &Ctx, text: &str, w: i32) -> Vec<String> {
    wrap_with(&|s: &str| ctx.font.width(s), text, w)
}

/// [`wrap`] with any width function (the layout tests measure with a fixed glyph width). A word longer than the line is cut.
pub fn wrap_with(width: &dyn Fn(&str) -> i32, text: &str, w: i32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    for word in text.split(' ') {
        let next = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
        if width(&next) > w && !cur.is_empty() {
            lines.push(std::mem::take(&mut cur));
            cur = word.to_string();
        } else {
            cur = next;
        }
        // (a single word wider than the line: cut it)
        while width(&cur) > w && cur.chars().count() > 1 {
            let mut head = String::new();
            for c in cur.chars() {
                let mut t = head.clone();
                t.push(c);
                if width(&t) > w && !head.is_empty() {
                    break;
                }
                head = t;
            }
            let rest = cur[head.len()..].to_string();
            lines.push(head);
            cur = rest;
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

/// What a piece of the Village tab is.
#[derive(Clone, Debug, PartialEq)]
pub enum PieceKind {
    /// A line of text and its colour.
    Text(String, i32),
    /// A happiness bar: its label, the bar's left edge (relative to the panel), points and maximum.
    Bar { label: &'static str, bar_x: i32, points: i32, max: i32 },
    /// The station store's slot `n` (the item at the rect's top left + 1).
    Slot(usize),
}

/// One piece of the Village tab: its box (relative to the panel: x, y, w, h), what it is and its tooltip.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub rect: (i32, i32, i32, i32),
    pub kind: PieceKind,
    pub tip: Vec<String>,
}

/// The Village tab's layout inside [`AREA`] (VOX-UI, playtest 0.7.16: nothing over the trading panel, every string inside): the happiness, its three parts as bars (the
/// numbers in their tooltips), the prices (the split in the tooltip), the mourning, the next re-roll, the supply, then the station store as one row of slots. `width`
/// measures a string; lines that would leave the area are dropped (the store first).
pub fn village_layout(needs: Option<&NeedsInfo>, happy: Option<&HappyInfo>, store: Option<&mc_net::vox_channel::StoreRow>, width: &dyn Fn(&str) -> i32) -> Vec<Piece> {
    let (ax, ay, aw, ah) = AREA;
    let (x0, inner) = (ax + PAD, aw - PAD * 2);
    let bottom = ay + ah - PAD;
    let mut out = Vec::new();
    let mut y = ay + PAD + 1;
    let text = |out: &mut Vec<Piece>, y: &mut i32, s: &str, colour: i32, tip: Vec<String>| {
        for line in wrap_with(width, s, inner) {
            if *y + 9 > bottom {
                return;
            }
            out.push(Piece { rect: (x0, *y, width(&line), 9), kind: PieceKind::Text(line, colour), tip: tip.clone() });
            *y += LINE_H;
        }
    };
    let Some(n) = needs.filter(|n| n.happiness != 255) else {
        text(&mut out, &mut y, "No village", vp::TEXT, Vec::new());
        return out;
    };
    text(&mut out, &mut y, &format!("Happiness {}", n.happiness), vp::GOOD, Vec::new());
    let bars = village_bars(needs, happy);
    let label_w = bars.iter().map(|(l, _, _)| width(l)).max().unwrap_or(0);
    for (label, points, max) in bars {
        if y + 9 > bottom {
            break;
        }
        out.push(Piece { rect: (x0, y, inner, 9), kind: PieceKind::Bar { label, bar_x: x0 + label_w + 4, points, max }, tip: vec![format!("{label} {points}/{max}")] });
        y += LINE_H;
    }
    y += 2;
    let signed = |p: i32| if p >= 0 { format!("+{p} %") } else { format!("{p} %") };
    let total = i32::from(n.size_pct) + i32::from(n.happy_pct);
    text(&mut out, &mut y, &format!("Prices {}", signed(total)), 0x202020, vec![format!("\u{a7}7Village size {}", signed(i32::from(n.size_pct))), format!("\u{a7}7Happiness {}", signed(i32::from(n.happy_pct)))]);
    if n.mourn_pct > 0 {
        let days = format!("\u{a7}7{} day{} left", n.mourn_days, if n.mourn_days == 1 { "" } else { "s" });
        text(&mut out, &mut y, &format!("Mourning -{} %", n.mourn_pct), 0x802020, vec![days]);
    }
    // (too long for one line: "New offers in" / "4 days", never a lone "days")
    let days = format!("{} day{}", n.days_to_reroll, if n.days_to_reroll == 1 { "" } else { "s" });
    let offers = format!("New offers in {days}");
    if width(&offers) <= inner {
        text(&mut out, &mut y, &offers, 0x202020, Vec::new());
    } else {
        text(&mut out, &mut y, "New offers in", 0x202020, Vec::new());
        text(&mut out, &mut y, &days, 0x202020, Vec::new());
    }
    if n.supply_iron > 0 || n.supply_diamond > 0 {
        let tip = vec!["\u{a7}7The village's supply for its guards' gear".to_string()];
        text(&mut out, &mut y, &format!("Iron stock {}", n.supply_iron), vp::SUB, tip.clone());
        text(&mut out, &mut y, &format!("Diamonds {}", n.supply_diamond), vp::SUB, tip);
    }
    if let Some(s) = store {
        let shown = s.items.len().min(STORE_COLS);
        let label = if s.items.len() > shown { format!("Store ({shown} of {})", s.items.len()) } else { "Store".to_string() };
        // (the label and one row of slots, or nothing: never a label without its slots)
        if y + 1 + LINE_H + 18 <= bottom {
            text(&mut out, &mut y, &label, vp::TEXT, Vec::new());
            for i in 0..STORE_COLS {
                out.push(Piece { rect: (x0 + i as i32 * 18, y, 18, 18), kind: PieceKind::Slot(i), tip: Vec::new() });
            }
        }
    }
    out
}

/// The happiness bars of the village tab: the three parts when the Happy message is this happiness's, else the one number out of 100; none without a village.
pub fn village_bars(needs: Option<&NeedsInfo>, happy: Option<&HappyInfo>) -> Vec<(&'static str, i32, i32)> {
    let Some(n) = needs.filter(|n| n.happiness != 255) else { return Vec::new() };
    match happy.filter(|h| h.total() == i32::from(n.happiness)) {
        Some(h) => vec![("Needs", i32::from(h.needs), i32::from(h.needs_max)), ("Safety", i32::from(h.safety), 25), ("Leisure", i32::from(h.leisure), 25)],
        None => vec![("Happiness", i32::from(n.happiness), 100)],
    }
}

/// The villager's own station store: the one row of the Stores message that is its profession's.
pub fn trader_store(prof: u8) -> Option<mc_net::vox_channel::StoreRow> {
    vox_ui::stores().and_then(|s| s.stores.into_iter().find(|r| r.prof == prof))
}

/// The village tab: [`village_layout`] drawn on an inset, the store's items after (with the item lighting). Returns the tooltip of the piece under the mouse.
fn render_village(ctx: &mut Ctx, st: &mut ContainerState, needs: Option<&NeedsInfo>, happy: Option<&HappyInfo>, store: Option<&mc_net::vox_channel::StoreRow>, mouse_x: i32, mouse_y: i32) -> Vec<String> {
    let (x, y) = (st.x, st.y);
    let (ax, ay, aw, ah) = AREA;
    vp::inset(ctx, x + ax, y + ay, aw, ah);
    let pieces = {
        let font = &ctx.font;
        village_layout(needs, happy, store, &|s: &str| font.width(s))
    };
    let mut tip = Vec::new();
    let mut items = Vec::new();
    for p in &pieces {
        let (px, py, pw, ph) = p.rect;
        match &p.kind {
            PieceKind::Text(s, colour) => vp::text(ctx, s, x + px, y + py, *colour),
            PieceKind::Bar { label, bar_x, points, max } => {
                vp::text(ctx, label, x + px, y + py, vp::TEXT);
                vp::bar(ctx, x + bar_x, y + py + 1, px + pw - bar_x, 6, *points as f32 / (*max).max(1) as f32, crate::vox_ledger_screen::bar_colour(*points, *max));
            }
            PieceKind::Slot(i) => {
                slot_frame(ctx, x + px + 1, y + py + 1);
                if let Some(it) = store.and_then(|s| s.items.get(*i)) {
                    let stack = ItemStack::new(i32::from(it.item), i32::from(it.count).max(1), i32::from(it.damage));
                    if (x + px..x + px + pw).contains(&mouse_x) && (y + py..y + py + ph).contains(&mouse_y) {
                        tip = item_tooltip_lines(ctx, &stack);
                    }
                    items.push((stack, x + px + 1, y + py + 1));
                }
            }
        }
        if !p.tip.is_empty() && (x + px..x + px + pw.max(1)).contains(&mouse_x) && (y + py - 1..y + py + ph).contains(&mouse_y) {
            tip = p.tip.clone();
        }
    }
    if !items.is_empty() {
        items_pass(ctx, st, |ctx, st| {
            for (stack, ix, iy) in &items {
                draw_stack(ctx, st, stack, *ix, *iy);
            }
        });
    }
    tip
}

/// Item icons drawn as the container draws its own: the GUI lighting, over everything drawn before (z 100), the state put back after.
fn items_pass(ctx: &mut Ctx, st: &mut ContainerState, f: impl FnOnce(&mut Ctx, &mut ContainerState)) {
    unsafe {
        gl::PushMatrix();
        crate::item_render::lighting::turn_on_gui();
        gl::Disable(gl::LIGHTING);
        gl::Enable(crate::item_render::RESCALE_NORMAL);
        gl::Enable(0x0B57); // GL_COLOR_MATERIAL
        gl::Enable(gl::LIGHTING);
    }
    st.items.z_offset = 100.0;
    f(ctx, st);
    st.items.z_offset = 0.0;
    unsafe {
        gl::Disable(gl::LIGHTING);
        gl::PopMatrix();
    }
}

/// `render_overlay`: the labels and the XP bar, the list or the tab, then the one tooltip under the mouse, last (nothing drawn after it can cover it).
pub fn render_overlay(ctx: &mut Ctx, st: &mut ContainerState, player: &SharedPlayer, s: &State, mouse_x: i32, mouse_y: i32) {
    let trader = vox_ui::trader().unwrap_or_default();
    // (the needs of this villager, not of the one before)
    let needs = vox_ui::needs().filter(|n| trader.entity == n.entity);
    let selected = selected_index(player);
    let sold = trader.offers.get(selected).is_some_and(vox_ui::Offer::sold_out);
    let prog = vox_ui::progress().filter(|p| p.entity == trader.entity);
    unsafe {
        gl::Disable(gl::LIGHTING);
        gl::Disable(gl::DEPTH_TEST);
    }
    render_head(ctx, st, s, &trader, needs.as_ref(), prog.as_ref(), sold);
    let mut tip: Vec<String> = Vec::new();
    match s.tab {
        Tab::Trades => {
            render_rows(ctx, st, &trader, s, selected, mouse_x, mouse_y);
            if trader.offers.is_empty() {
                vp::text(ctx, "No trades", st.x + LIST_X + 4, st.y + LIST_Y + 6, vp::TEXT);
            }
            items_pass(ctx, st, |ctx, st| render_row_items(ctx, st, &trader, s));
            if let Some((stack, extra)) = hovered_row_stack(st, &trader, s, mouse_x, mouse_y) {
                tip = item_tooltip_lines(ctx, stack);
                tip.extend(extra);
            }
        }
        Tab::Needs => tip = render_needs(ctx, st, needs.as_ref(), mouse_x, mouse_y),
        Tab::Village => {
            let store = trader_store(trader.prof);
            tip = render_village(ctx, st, needs.as_ref(), vox_ui::happy().as_ref(), store.as_ref(), mouse_x, mouse_y);
        }
    }
    // alpha 5 (A5-7): the bar says the XP and what fills it, or what the lock waits for
    let (bx, by, bw, bh) = (st.x + XP_BAR.0, st.y + XP_BAR.1, XP_BAR.2 + 12, XP_BAR.3);
    if tip.is_empty() && (bx - 2..bx + bw).contains(&mouse_x) && (by - 3..by + bh + 3).contains(&mouse_y) {
        tip = xp_tooltip(prog.as_ref(), needs.as_ref(), trader.level);
    }
    if !tip.is_empty() {
        let lines: Vec<String> = tip.iter().flat_map(|l| wrap_coloured(ctx, l, 200)).collect();
        render_tooltip(ctx, st, &lines, mouse_x, mouse_y);
    }
    unsafe {
        gl::Enable(gl::LIGHTING);
        gl::Enable(gl::DEPTH_TEST);
    }
    crate::item_render::lighting::turn_on();
}

/// The offer the menu has selected (`TraderMenu.offer index`).
fn selected_index(player: &SharedPlayer) -> usize {
    let p = player.borrow();
    match p.open.as_ref().map(|o| &o.menu.kind) {
        Some(mc_core::menu::MenuKind::Trade(ctx)) => ctx.offer_index.max(0) as usize,
        _ => 0,
    }
}

/// The lines under a hovered offer's item: the stock, the tier, and (alpha 4, A4-1: the server sent the Price message) how the price is made up.
pub fn offer_lines(o: &vox_ui::Offer, price: Option<(&mc_net::vox_channel::PriceParts, &mc_net::vox_channel::PriceRow)>) -> Vec<String> {
    let mut stock = vec![format!("\u{a7}7Stock {}/{}", o.stock_left(), o.max)];
    if let Some(name) = o.tier.checked_sub(1).and_then(|t| LEVEL_NAMES.get(usize::from(t))) {
        stock.push(format!("\u{a7}7{name} offer"));
    }
    if let Some((parts, row)) = price {
        stock.extend(vox_ui::price_lines(parts, row));
    }
    stock
}

/// The stack of the row item under the mouse and the stock line.
fn hovered_row_stack<'a>(st: &ContainerState, trader: &'a Trader, s: &State, mouse_x: i32, mouse_y: i32) -> Option<(&'a ItemStack, Vec<String>)> {
    let (px, py) = (mouse_x - st.x, mouse_y - st.y);
    let i = row_at(px, py, s.start, trader.offers.len())?;
    let o = &trader.offers[i];
    let stock = offer_lines(o, trader.price.as_ref().and_then(|p| p.rows.get(i).map(|r| (&p.parts, r))));
    match part_at(px)? {
        Part::CostA => Some((&o.a, stock)),
        Part::CostB => o.b.as_ref().map(|b| (b, stock)),
        Part::Result => Some((&o.r, stock)),
    }
}

/// A left click at (`mouse_x`, `mouse_y`): a tab, a row (selects the offer and asks the server to fill the payments), the scrollbar.
/// Returns whether the click was taken.
pub fn click(st: &ContainerState, s: &mut State, player: &SharedPlayer, mouse_x: i32, mouse_y: i32) -> bool {
    let (px, py) = (mouse_x - st.x, mouse_y - st.y);
    if let Some(t) = tab_at(px, py) {
        crate::sound::click();
        s.tab = t;
        return true;
    }
    if s.tab != Tab::Trades {
        return false;
    }
    let trader = vox_ui::trader().unwrap_or_default();
    let n = trader.offers.len();
    if on_track(px, py) {
        s.dragging = true;
        s.start = start_from_mouse(py, n);
        return true;
    }
    if let Some(i) = row_at(px, py, s.start, n) {
        crate::sound::click();
        player.borrow_mut().trade_select(i as i32);
        vox_ui::pick(trader.window, i);
        return true;
    }
    false
}

/// The wheel and a held scrollbar move the list.
pub fn drive(ctx: &mut Ctx, st: &ContainerState, s: &mut State, mouse_y: i32) {
    let n = vox_ui::trader().map_or(0, |t| t.offers.len());
    for d in std::mem::take(&mut ctx.wheel) {
        if s.tab == Tab::Trades {
            s.start = if d > 0 { s.start.saturating_sub(1) } else { (s.start + 1).min(max_start(n)) };
        }
    }
    if !ctx.ui_mouse_down {
        s.dragging = false;
    }
    if s.dragging {
        s.start = start_from_mouse(mouse_y - st.y, n);
    }
    s.start = s.start.min(max_start(n));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slots_are_the_1_14_layout() {
        assert_eq!((slot_pos(0), slot_pos(1), slot_pos(2)), ((136, 37), (162, 37), (220, 37)));
        assert_eq!(slot_pos(3), (108, 84));
        assert_eq!(slot_pos(3 + 26), (108 + 8 * 18, 84 + 2 * 18));
        assert_eq!(slot_pos(30), (108, 142));
        assert_eq!(slot_pos(38), (108 + 8 * 18, 142));
        // everything fits the panel
        for i in 0..39 {
            let (x, y) = slot_pos(i);
            assert!(x >= 0 && x + 16 <= WIDTH && y >= 0 && y + 16 <= HEIGHT, "slot {i}");
        }
    }

    #[test]
    fn rows_tabs_and_the_scrollbar() {
        // (the tabs are above the panel: negative y)
        assert_eq!(tab_at(10, -5), Some(Tab::Trades));
        assert_eq!(tab_at(50, -5), Some(Tab::Needs));
        assert_eq!(tab_at(91, -5), Some(Tab::Village));
        assert_eq!(tab_at(10, 5), None, "inside the panel is no tab");
        assert_eq!(tab_at(10, TAB_Y - 1), None);
        assert_eq!(tab_at(140, -5), None);
        // the tabs never touch each other and hold their text (measured widths) with room to spare
        for (i, ((_, x, w), text_w)) in TABS.iter().zip([33, 29, 35]).enumerate() {
            assert!(*w >= text_w + 6, "tab {i}");
            if let Some((_, nx, _)) = TABS.get(i + 1) {
                assert!(x + w < *nx, "tab {i} touches the next");
            }
            for on in [false, true] {
                let (tx, ty, tw, th) = tab_rect(i, on);
                assert!(tx >= 0 && tx + tw <= WIDTH && ty < 0 && ty + th <= 3, "tab {i} stays above the panel (at most the 3 px edge)");
            }
        }
        assert_eq!(row_at(LIST_X + 3, LIST_Y + 1, 0, 3), Some(0));
        assert_eq!(row_at(LIST_X + 3, LIST_Y + 2 * ROW_H, 0, 3), Some(2));
        assert_eq!(row_at(LIST_X + 3, LIST_Y + 3 * ROW_H, 0, 3), None, "only 3 offers");
        assert_eq!(row_at(LIST_X + 3, LIST_Y + 2 * ROW_H, 4, 12), Some(6));
        assert_eq!(row_at(LIST_X - 1, LIST_Y + 1, 0, 3), None);
        assert_eq!(row_at(LIST_X + ROW_W, LIST_Y + 1, 0, 3), None);
        assert_eq!(max_start(7), 0);
        assert_eq!(max_start(12), 5);
        assert_eq!(max_start(0), 0);
        // the handle covers the track when nothing scrolls, and travels the rest of it
        assert_eq!(handle(0, 5), (0, SCROLL_H), "the sprite keeps its size and sits at the top when nothing scrolls");
        let (y0, h) = handle(0, 14);
        let (y1, _) = handle(7, 14);
        assert_eq!((y0, h), (0, SCROLL_H));
        assert_eq!(y1, BAR_H - h);
        assert_eq!(handle(3, 14).0, (BAR_H - SCROLL_H) * 3 / 7);
        assert_eq!(handle(0, 0), (0, SCROLL_H));
        assert_eq!(start_from_mouse(LIST_Y, 14), 0);
        assert_eq!(start_from_mouse(LIST_Y + BAR_H, 14), 7);
        assert_eq!(start_from_mouse(0, 3), 0);
    }

    #[test]
    fn a_row_has_two_costs_an_arrow_and_a_result_inside_its_88_pixels() {
        assert_eq!(part_at(A_X), Some(Part::CostA));
        assert_eq!(part_at(A_X + 15), Some(Part::CostA));
        assert_eq!(part_at(A_X + 16), None);
        assert_eq!(part_at(B_X + 3), Some(Part::CostB));
        assert_eq!(part_at(ARROW_X + 4), None, "the arrow is no stack");
        assert_eq!(part_at(R_X + 15), Some(Part::Result));
        assert_eq!(part_at(R_X + 16), None);
        const { assert!(A_X >= LIST_X && R_X + 16 <= LIST_X + ROW_W, "the stacks stay in the row") };
        const { assert!(A_X + 16 <= B_X && B_X + 16 <= ARROW_X && ARROW_X + 10 <= R_X) };
        // the arrow sits between the two payments and the result of the big layout too
        assert!(slot_pos(1).0 + 16 < SOLD_X && SOLD_X + 28 <= slot_pos(2).0 + 16);
    }

    #[test]
    fn the_progress_bar_fills_from_one_pixel_to_its_width() {
        assert_eq!(bar_fill_px(0.0), 0);
        assert_eq!(bar_fill_px(-1.0), 0);
        assert_eq!(bar_fill_px(0.001), 1);
        assert_eq!(bar_fill_px(0.5), 51);
        assert_eq!(bar_fill_px(1.0), XP_BAR.2 - 1);
        assert_eq!(bar_fill_px(7.0), XP_BAR.2 - 1, "clamped");
    }

    /// A click on a row selects its offer and asks the server to fill the payments (`MCRS|Vox` Pick); the fill itself is `Menu::trade_fill` (mc-core tests).
    #[test]
    fn a_pick_names_the_window_and_the_offer() {
        let enc = |m: &mc_net::vox_channel::Message| mc_net::vox_channel::decode(&mc_net::vox_channel::encode(m).unwrap()).unwrap();
        assert!(matches!(enc(&vox_ui::pick_message(7, 3)), mc_net::vox_channel::Message::Pick { window: 7, offer: 3 }));
        assert!(matches!(enc(&vox_ui::pick_message(7, 999)), mc_net::vox_channel::Message::Pick { window: 7, offer: 255 }), "an index past a byte is clamped");
    }

    #[test]
    fn a_sold_out_offer_is_told_from_the_stock() {
        let offer = |uses, max| vox_ui::Offer { a: ItemStack::new(388, 1, 0), b: None, r: ItemStack::new(297, 1, 0), uses, max, tier: 1 };
        assert!(!offer(0, 3).sold_out() && offer(0, 3).stock_left() == 3);
        assert!(!offer(2, 3).sold_out() && offer(2, 3).stock_left() == 1);
        assert!(offer(3, 3).sold_out() && offer(3, 3).stock_left() == 0);
        assert!(offer(4, 3).sold_out() && offer(4, 3).stock_left() == 0, "never negative");
    }

    #[test]
    fn every_file_of_the_screen_has_a_manifest_row() {
        for f in FILES {
            assert!(mc_backports::assets::manifest().iter().any(|e| e.dest == f && e.setting == "bp_vox_blocks"), "{f}");
        }
    }

    #[test]
    fn the_village_tab_splits_the_happiness_when_the_parts_are_its_own() {
        let n = NeedsInfo { entity: 1, progress: 0.0, days_next: 2, bad_days: 0, needs: vec![], happiness: 62, size_pct: 20, happy_pct: -5, mourn_pct: 0, mourn_days: 0, days_to_reroll: 1, supply_iron: 0, supply_diamond: 0 };
        let h = HappyInfo { village: 1, needs: 38, needs_max: 50, safety: 15, leisure: 9, rows: vec![] };
        assert_eq!(texts(&village_layout(Some(&n), Some(&h), None, &glyph6))[..2], ["Happiness 62".to_string(), "Prices +15 %".to_string()]);
        assert_eq!(village_bars(Some(&n), Some(&h)), vec![("Needs", 38, 50), ("Safety", 15, 25), ("Leisure", 9, 25)]);
        // parts of another happiness (a message of another village) are not shown
        let other = HappyInfo { needs: 10, ..h };
        assert_eq!(village_bars(Some(&n), Some(&other)), vec![("Happiness", 62, 100)]);
        assert!(village_bars(None, None).is_empty() && village_bars(Some(&NeedsInfo { happiness: 255, ..n.clone() }), None).is_empty());
    }

    /// A worst-case glyph width (every character 6 px, the space 4: wider than most of the game font's), so a string that fits here fits in the game.
    fn glyph6(s: &str) -> i32 {
        s.chars().filter(|c| *c != '\u{a7}').map(|c| if c == ' ' { 4 } else { 6 }).sum()
    }

    fn texts(p: &[Piece]) -> Vec<String> {
        p.iter().filter_map(|p| if let PieceKind::Text(s, _) = &p.kind { Some(s.clone()) } else { None }).collect()
    }

    fn overlaps(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32)) -> bool {
        a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
    }

    /// VOX-UI (playtest 0.7.16): the Village tab stays inside the list's column (never over the payment slots, the title or the inventory), no two pieces overlap, and
    /// every string fits, in the fullest case (mourning, supply, a full store) as in the emptiest.
    #[test]
    fn the_village_tab_fits_its_own_area_without_overlaps() {
        let full = NeedsInfo { entity: 1, progress: 0.0, days_next: 2, bad_days: 0, needs: vec![], happiness: 100, size_pct: -100, happy_pct: -100, mourn_pct: 100, mourn_days: 255, days_to_reroll: 255, supply_iron: 999, supply_diamond: 999 };
        let h = HappyInfo { village: 1, needs: 50, needs_max: 50, safety: 25, leisure: 25, rows: vec![] };
        let item = mc_net::vox_channel::StoreItem { item: 297, damage: 0, count: 64 };
        let store = mc_net::vox_channel::StoreRow { x: 0, y: 0, z: 0, prof: 1, carrying: false, items: vec![item; 9] };
        let (ax, ay, aw, ah) = AREA;
        for (n, h, s) in [(Some(&full), Some(&h), Some(&store)), (Some(&full), None, Some(&store)), (Some(&full), None, None), (None, None, None)] {
            let pieces = village_layout(n, h, s, &glyph6);
            assert!(!pieces.is_empty());
            for (i, p) in pieces.iter().enumerate() {
                let (x, y, w, hh) = p.rect;
                assert!(x >= ax + PAD && y >= ay + PAD && x + w <= ax + aw - PAD + 1 && y + hh <= ay + ah, "{p:?} leaves the area");
                if let PieceKind::Text(t, _) = &p.kind {
                    assert!(glyph6(t) <= aw - PAD * 2, "{t:?} is too wide");
                }
                if let PieceKind::Bar { label, bar_x, .. } = &p.kind {
                    assert!(x + glyph6(label) < *bar_x && bar_x + 10 <= x + w, "{label}: the bar keeps room");
                }
                for q in &pieces[i + 1..] {
                    assert!(!overlaps(p.rect, q.rect), "{p:?} overlaps {q:?}");
                }
                // nothing of the tab reaches the right half's slots
                for k in 0..39 {
                    let (sx, sy) = slot_pos(k);
                    assert!(!overlaps(p.rect, (sx - 1, sy - 1, 18, 18)));
                }
            }
        }
        // the full store shows its first row and says how many there are
        let pieces = village_layout(Some(&full), Some(&h), Some(&store), &glyph6);
        assert_eq!(pieces.iter().filter(|p| matches!(p.kind, PieceKind::Slot(_))).count(), STORE_COLS);
        assert!(texts(&pieces).iter().any(|t| t == "Store (5 of 9)"), "{:?}", texts(&pieces));
    }

    /// The Needs tab's rows (at most the 11 needs of a guard) fit the area; the names fit beside their boxes.
    #[test]
    fn the_needs_tab_fits_its_own_area() {
        let (_, ay, aw, ah) = AREA;
        assert!(need_row_y(10) + NEED_ROW_H <= ay + ah, "11 rows fit");
        for code in 0..11u8 {
            assert!(glyph6(vox_ui::need_name(code)) <= aw - PAD * 2 - 12, "{}", vox_ui::need_name(code));
        }
    }

    /// The labels and the title of the 1.14 frame stay clear of each other, of the slots and of the list; the longest title fits the right half.
    #[test]
    fn the_labels_and_the_title_fit_the_frame() {
        let longest = (0..18u8).flat_map(|p| (1..=5u8).map(move |l| title(p, l))).max_by_key(|t| glyph6(t)).unwrap();
        assert!(glyph6(&longest) <= RIGHT.1 - RIGHT.0, "{longest}");
        assert_eq!(title(1, 2), "Farmer - Apprentice");
        assert_eq!(title(14, 3), "Nitwit");
        let title_box = (TITLE_X - glyph6(&longest) / 2, LABEL_Y, glyph6(&longest), 9);
        let list = (LIST_X, LIST_Y, BAR_X + BAR_W - LIST_X, BAR_H);
        let inv = (INV_LABEL.0, INV_LABEL.1, glyph6("Inventory"), 9);
        let warn = (TITLE_X - 84, WARN_Y, 168, 9);
        let bar = (XP_BAR.0, XP_BAR.1, XP_BAR.2 + 12, XP_BAR.3);
        let boxes = [title_box, list, inv, warn, bar];
        for (i, a) in boxes.iter().enumerate() {
            assert!(a.0 >= 3 && a.0 + a.2 <= WIDTH - 3, "{a:?} inside the panel");
            for b in &boxes[i + 1..] {
                assert!(!overlaps(*a, *b), "{a:?} overlaps {b:?}");
            }
            for k in 0..39 {
                let (sx, sy) = slot_pos(k);
                assert!(!overlaps(*a, (sx - 1, sy - 1, 18, 18)), "{a:?} over slot {k}");
            }
        }
        for l in ["Level at risk: needs unmet", "Level at risk: 255 days left"] {
            assert!(glyph6(l) <= 168, "{l}");
        }
    }

    fn progress(xp: i32, locked: bool) -> vox_ui::ProgressInfo {
        vox_ui::ProgressInfo { window: 1, entity: 1, xp, from: 70, to: 150, locked, needs: vec![mc_net::vox_channel::ProgressNeed { need: 0, have: 0, want: 0 }] }
    }

    #[test]
    fn the_bar_fills_from_the_xp_and_locks_when_a_need_is_unmet() {
        let p = progress(110, false);
        assert_eq!(bar_state(Some(&p), None), Some((0.5, false)));
        assert_eq!(bar_state(Some(&progress(150, true)), None), Some((1.0, true)));
        assert_eq!(bar_state(Some(&progress(30, false)), None), Some((0.0, false)), "below the level's start is empty");
        // without the message the Needs message's days make the bar
        let n = NeedsInfo { entity: 1, progress: 1.0, days_next: 1, bad_days: 0, needs: vec![], happiness: 70, size_pct: 0, happy_pct: 0, mourn_pct: 0, mourn_days: 0, days_to_reroll: 0, supply_iron: 0, supply_diamond: 0 };
        assert_eq!(bar_state(None, Some(&n)), Some((0.5, false)));
        assert_eq!(bar_state(None, None), None);
    }

    /// 1.14 has no line under the bar: only a level at risk is said there; the XP is the bar's tooltip.
    #[test]
    fn the_line_under_the_bar_is_only_the_warning() {
        let mut n = NeedsInfo { entity: 1, progress: 0.0, days_next: 2, bad_days: 0, needs: vec![], happiness: 70, size_pct: 0, happy_pct: 0, mourn_pct: 0, mourn_days: 0, days_to_reroll: 0, supply_iron: 0, supply_diamond: 0 };
        assert_eq!(warning_line(Some(&n), 2), None);
        assert_eq!(warning_line(None, 2), None);
        n.bad_days = 1;
        assert_eq!(warning_line(Some(&n), 1), None, "level 1 cannot be lost");
        assert_eq!(warning_line(Some(&n), 3).as_deref(), Some("Level at risk: needs unmet"));
        n.needs.push(mc_net::vox_channel::NeedRow { need: 0, state: 3, hint: mc_net::vox_channel::hint::LEVEL_WARNING, have: 2, want: 0 });
        assert_eq!(warning_line(Some(&n), 3).as_deref(), Some("Level at risk: 2 days left"));
    }

    #[test]
    fn the_bar_tooltip_names_what_the_lock_waits_for() {
        let t = xp_tooltip(Some(&progress(150, true)), None, 2);
        assert!(t[1].contains("Locked") && t.iter().any(|l| l.ends_with("Bed")), "{t:?}");
        assert!(xp_tooltip(Some(&progress(100, false)), None, 2)[0].contains("30/80"));
        assert_eq!(xp_tooltip(Some(&progress(100, false)), None, 5), vec!["\u{a7}7Highest level".to_string()]);
        assert!(xp_tooltip(None, None, 2).is_empty());
        let n = NeedsInfo { entity: 1, progress: 0.0, days_next: 2, bad_days: 0, needs: vec![], happiness: 70, size_pct: 0, happy_pct: 0, mourn_pct: 0, mourn_days: 0, days_to_reroll: 0, supply_iron: 0, supply_diamond: 0 };
        assert_eq!(xp_tooltip(None, Some(&n), 2), vec!["\u{a7}7Next level in 2 days".to_string()], "an older server's line");
    }

    #[test]
    fn an_offer_tooltip_adds_the_price_only_when_the_server_sent_it() {
        use mc_net::vox_channel as ch;
        let o = vox_ui::Offer { a: ItemStack::new(388, 10, 0), b: None, r: ItemStack::new(297, 1, 0), uses: 1, max: 5, tier: 2 };
        let plain = offer_lines(&o, None);
        assert_eq!(plain, vec!["\u{a7}7Stock 4/5".to_string(), "\u{a7}7Apprentice offer".to_string()]);
        let parts = ch::PriceParts { who: ch::who::STRANGER, size_pct: 20, happy_pct: -5, clamp_pct: 0, stranger_pct: 50, defender_pct: 0 };
        let row = ch::PriceRow { mode: ch::price_mode::SELL, base: 10, size: 20, happy: -6, clamp: 0, stranger: 56, defender: 0, shown: 17 };
        let with = offer_lines(&o, Some((&parts, &row)));
        assert_eq!(&with[..2], &plain[..]);
        assert_eq!(with[2], "\u{a7}7Price: 17");
        // the lines after the head carry the base and the steps
        assert_eq!(with.len(), 2 + 1 + 4);
    }

    #[test]
    fn the_village_tab_says_what_it_knows() {
        assert_eq!(texts(&village_layout(None, None, None, &glyph6)), ["No village".to_string()]);
        let mut n = NeedsInfo { entity: 1, progress: 0.0, days_next: 2, bad_days: 0, needs: vec![], happiness: 72, size_pct: 20, happy_pct: -5, mourn_pct: 0, mourn_days: 0, days_to_reroll: 1, supply_iron: 0, supply_diamond: 0 };
        let p = village_layout(Some(&n), None, None, &glyph6);
        let lines = texts(&p);
        assert_eq!(lines[1], "Prices +15 %");
        // (the price's split is its tooltip)
        assert!(p.iter().any(|q| q.tip.iter().any(|t| t.ends_with("Village size +20 %"))));
        assert!(lines.iter().any(|l| l == "New offers in") && lines.iter().any(|l| l == "1 day"), "{lines:?}");
        assert!(!lines.iter().any(|l| l.starts_with("Mourning")));
        n.mourn_pct = 30;
        n.mourn_days = 5;
        n.supply_iron = 24;
        let p = village_layout(Some(&n), None, None, &glyph6);
        assert!(p.iter().any(|q| q.kind == PieceKind::Text("Mourning -30 %".into(), 0x802020) && q.tip == ["\u{a7}75 days left".to_string()]));
        assert!(texts(&p).iter().any(|l| l == "Iron stock 24"));
        n.happiness = 255;
        assert_eq!(texts(&village_layout(Some(&n), None, None, &glyph6)), ["No village".to_string()]);
    }

    #[test]
    fn a_long_word_is_cut_to_the_line() {
        assert_eq!(wrap_with(&glyph6, "aaaaaaaaaa", 24), vec!["aaaa", "aaaa", "aa"]);
        assert_eq!(wrap_with(&glyph6, "aa bb", 100), vec!["aa bb"]);
    }
}
