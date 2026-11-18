//! VOX: the trading screen of the Balanced Villager Overhaul (`docs/extensions/villagers/PLAN.md` 2.4), the 1.14 layout over `TraderMenu`'s slots: the offers in a list on the left
//! (7 rows and a scrollbar; a click selects the offer and asks the server to fill the payments, `MCRS|Vox` Pick), the payments and the result on the right, the level's title with
//! a progress bar in days, and two more tabs over the list: the villager's needs (a tick or a cross each, the hint of the one under the mouse) and its village (happiness, prices,
//! mourning, the next re-roll). The look is the modern (1.14+) merchant screen: its panel (`villager.png`, 276 x 166 of a 512 x 256 file) and sprites (scroller, the
//! trade arrow, the out-of-stock cross, the progress bar) come from the backports' folder (`textures/gui/bp_villager*.png`, manifest rows of `bp_vox_blocks`); a file that
//! is absent falls back to flat fills in vanilla's colours. Only used when the server said Hello (`vox_ui::active`); without it the vanilla merchant screen is used.

use crate::container::{item_tooltip_lines, render_tooltip, ContainerState};
use crate::gui;
use crate::player::SharedPlayer;
use crate::vox_panel as vp;
use crate::vox_ui::{self, HappyInfo, NeedsInfo, Trader};
use crate::Ctx;
use mc_core::item::ItemStack;
use mc_core::vox_ext::types::LEVEL_NAMES;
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
/// The progress bar of the villager's level (relative to the panel): x, y, width, height.
pub const XP_BAR: (i32, i32, i32, i32) = (136, 16, 102, 5);
/// The big out-of-stock cross over the arrow between the payments and the result.
pub const SOLD_X: i32 = 182;
pub const SOLD_Y: i32 = 35;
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
/// The tabs over the list.
pub const TAB_Y: i32 = 3;
pub const TAB_H: i32 = 13;
/// (label, x, width): each tab is its text (33, 29 and 35 px in the game font) plus 3 px each side, 2 px between tabs.
const TABS: [(&str, i32, i32); 3] = [("Trades", 5, 39), ("Needs", 46, 35), ("Village", 83, 41)];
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
    if !(TAB_Y..TAB_Y + TAB_H).contains(&py) {
        return None;
    }
    [Tab::Trades, Tab::Needs, Tab::Village].into_iter().zip(TABS).find(|(_, (_, x, w))| px >= *x && px < x + w).map(|(t, _)| t)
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

/// The width in pixels of the progress bar's fill for a fraction `done` (0 to 1): none at 0, else at least 1 pixel (the modern bar draws `l + 1`).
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

/// The panel with its bevel, in vanilla's colours.
fn panel(ctx: &mut Ctx, x: i32, y: i32, w: i32, h: i32) {
    let t = &mut ctx.tess;
    gui::fill(t, x, y, x + w, y + h, 0xFF000000u32 as i32);
    gui::fill(t, x + 1, y + 1, x + w - 1, y + h - 1, 0xFFFFFFFFu32 as i32);
    gui::fill(t, x + 3, y + 3, x + w - 1, y + h - 1, 0xFF555555u32 as i32);
    gui::fill(t, x + 3, y + 3, x + w - 3, y + h - 3, COL_BG);
}

/// A slot's frame (18 x 18 around the item's 16 x 16).
fn slot_frame(ctx: &mut Ctx, x: i32, y: i32) {
    let t = &mut ctx.tess;
    gui::fill(t, x - 1, y - 1, x + 17, y + 17, 0xFF373737u32 as i32);
    gui::fill(t, x, y, x + 18, y + 18, 0xFFFFFFFFu32 as i32);
    gui::fill(t, x, y, x + 17, y + 17, 0xFF8B8B8Bu32 as i32);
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

/// `renderMenuBackground`: the panel, the slots' frames, the list's rows and the tabs.
pub fn render_background(ctx: &mut Ctx, st: &ContainerState, s: &State, mouse_x: i32, mouse_y: i32) {
    unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
    let (x, y) = (st.x, st.y);
    if ctx.bind_backport(PANEL) {
        // the modern panel: the slots' frames, the list's inset and the arrow are in it (a 276 x 166 corner of the 512 x 256 file)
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
        // the arrow between the payments and the result
        let ar = 0xFF555555u32 as i32;
        gui::fill(&mut ctx.tess, x + 188, y + 43, x + 204, y + 46, ar);
        gui::fill(&mut ctx.tess, x + 204, y + 40, x + 206, y + 49, ar);
        gui::fill(&mut ctx.tess, x + 206, y + 41, x + 208, y + 48, ar);
        gui::fill(&mut ctx.tess, x + 208, y + 42, x + 210, y + 47, ar);
    }
    // the tabs
    for (tab, (label, tx, tw)) in [Tab::Trades, Tab::Needs, Tab::Village].into_iter().zip(TABS) {
        let on = s.tab == tab;
        let hover = tab_at(mouse_x - x, mouse_y - y) == Some(tab);
        let fill = if on { 0xFF8B8B8Bu32 } else if hover { 0xFFA8A8A8 } else { 0xFF707070 };
        gui::fill(&mut ctx.tess, x + tx, y + TAB_Y, x + tx + tw, y + TAB_Y + TAB_H, 0xFF000000u32 as i32);
        gui::fill(&mut ctx.tess, x + tx + 1, y + TAB_Y + 1, x + tx + tw - 1, y + TAB_Y + TAB_H - if on { 0 } else { 1 }, fill as i32);
        let lw = ctx.font.width(label);
        gui::draw_string(ctx, label, x + tx + (tw - lw) / 2, y + TAB_Y + 3, if on { 0xFFFFFF } else { 0xE0E0E0 });
    }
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

/// The offers' rows: the rows' backgrounds first, then (with the item lighting on) the stacks and the red cross of a sold-out offer.
fn render_rows(ctx: &mut Ctx, st: &mut ContainerState, trader: &Trader, s: &State, selected: usize) {
    let (x, y) = (st.x, st.y);
    let modern = ctx.bind_backport(PANEL);
    for row in 0..ROWS {
        let i = s.start + row;
        if i >= trader.offers.len() {
            break;
        }
        let (rx, ry) = (x + LIST_X, y + LIST_Y + row as i32 * ROW_H);
        if modern {
            // (the modern list has no row frames: the chosen offer only gets a darker band)
            if i == selected {
                gui::fill(&mut ctx.tess, rx, ry, rx + ROW_W, ry + ROW_H, 0x38000000);
            }
        } else {
            let (edge, fill) = if i == selected { (0xFF000000u32, 0xFFB4B4B4u32) } else { (0xFF555555, 0xFFA0A0A0) };
            gui::fill(&mut ctx.tess, rx, ry, rx + ROW_W, ry + ROW_H - 1, edge as i32);
            gui::fill(&mut ctx.tess, rx + 1, ry + 1, rx + ROW_W - 1, ry + ROW_H - 2, fill as i32);
        }
        // the row's arrow (a crossed red one when the offer is sold out)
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
    // the scrollbar (the modern panel has the track; the sprite is the handle, greyed when nothing scrolls)
    let (hy, hh) = handle(s.start, trader.offers.len());
    let active = trader.offers.len() > ROWS;
    if !sprite(ctx, if active { SCROLLER } else { SCROLLER_DISABLED }, x + BAR_X, y + LIST_Y + hy, BAR_W, hh, 1.0) {
        gui::fill(&mut ctx.tess, x + BAR_X, y + LIST_Y, x + BAR_X + BAR_W, y + LIST_Y + BAR_H, 0xFF555555u32 as i32);
        gui::fill(&mut ctx.tess, x + BAR_X + 1, y + LIST_Y + hy, x + BAR_X + BAR_W - 1, y + LIST_Y + hy + hh, if active { 0xFFE0E0E0u32 } else { 0xFF8B8B8B } as i32);
    }
}

/// The stacks and marks of the rows (after the container's own items, with GUI lighting).
fn render_row_items(ctx: &mut Ctx, st: &mut ContainerState, trader: &Trader, s: &State) {
    let (x, y) = (st.x, st.y);
    for row in 0..ROWS {
        let Some(o) = trader.offers.get(s.start + row) else { break };
        let ry = y + LIST_Y + row as i32 * ROW_H + 1;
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

/// The line under the title: the XP in this level (and the lock), else the days line of the Needs message.
pub fn xp_line(prog: Option<&vox_ui::ProgressInfo>, needs: Option<&NeedsInfo>, level: u8) -> String {
    match (prog, needs) {
        // (a villager at risk of losing a level says so first)
        (_, Some(n)) if n.bad_days > 0 && level > 1 => vox_ui::progress_line(n, level),
        (_, _) if level >= 5 => "Highest level".to_string(),
        (Some(p), _) if p.locked => format!("XP {0}/{0} - locked", (p.to - p.from).max(0)),
        (Some(p), _) => format!("XP {}/{}", (p.xp - p.from).clamp(0, (p.to - p.from).max(0)), (p.to - p.from).max(0)),
        (None, Some(n)) => vox_ui::progress_line(n, level),
        (None, None) => String::new(),
    }
}

/// The tooltip of the bar: what fills it, or what the lock waits for.
pub fn xp_tooltip(prog: Option<&vox_ui::ProgressInfo>, level: u8) -> Vec<String> {
    let Some(p) = prog.filter(|_| level < 5) else { return Vec::new() };
    if p.locked {
        let mut v = vec!["\u{a7}cLocked: the village must grow first".to_string(), "\u{a7}7The next level needs:".to_string()];
        v.extend(p.needs.iter().map(|n| format!("\u{a7}7- {}", vox_ui::need_name(n.need))));
        v
    } else {
        vec![format!("\u{a7}7Trade XP {}/{}", (p.xp - p.from).clamp(0, (p.to - p.from).max(0)), (p.to - p.from).max(0)), "\u{a7}7Every trade adds to it".to_string()]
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

/// The right half: the title, the progress bar and its line, and the selected offer's red cross.
fn render_head(ctx: &mut Ctx, st: &ContainerState, trader: &Trader, needs: Option<&NeedsInfo>, prog: Option<&vox_ui::ProgressInfo>, selected_sold_out: bool) {
    let (x, y) = (st.x, st.y);
    let title = vox_ui::title(trader.prof, trader.level);
    let tw = ctx.font.width(&title);
    gui::draw_string(ctx, &title, x + 188 - tw / 2, y + 6, 0x404040);
    // the progress bar (the modern one, from level 5 on none): the XP towards the next level; amber when locked or when a level is at risk
    let (bx, by, bw, bh) = (x + XP_BAR.0, y + XP_BAR.1, XP_BAR.2, XP_BAR.3);
    if trader.level < 5 {
        let modern = sprite(ctx, XP_BACKGROUND, bx, by, bw, bh, 1.0);
        if !modern {
            gui::fill(&mut ctx.tess, bx, by, bx + bw, by + bh + 1, 0xFF000000u32 as i32);
            gui::fill(&mut ctx.tess, bx + 1, by + 1, bx + bw - 1, by + bh, 0xFF373737u32 as i32);
        }
        let state = bar_state(prog, needs);
        let amber = needs.is_some_and(|n| n.bad_days > 0) || state.is_some_and(|s| s.1);
        if let Some((done, locked)) = state {
            let fill = bar_fill_px(done);
            if fill > 0 {
                unsafe { gl::Color4f(1.0, if amber { 0.7 } else { 1.0 }, if amber { 0.3 } else { 1.0 }, 1.0) };
                if !(modern && sprite(ctx, XP_CURRENT, bx, by, fill.min(bw), bh, fill.min(bw) as f32 / bw as f32)) {
                    let colour = if amber { 0xFFD0A030u32 } else { 0xFF55CC55 };
                    gui::fill(&mut ctx.tess, bx + 1, by + 1, bx + fill.min(bw - 1), by + bh, colour as i32);
                }
                unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
            }
            if locked {
                lock_icon(ctx, bx + bw + 3, by - 2);
            }
        }
    }
    let line = xp_line(prog, needs, trader.level);
    if !line.is_empty() {
        let lw = ctx.font.width(&line);
        gui::draw_string(ctx, &line, x + 188 - lw / 2, y + 23, 0x606060);
    }
    if selected_sold_out && !sprite(ctx, OUT_OF_STOCK, x + SOLD_X, y + SOLD_Y, 28, 21, 1.0) {
        mark(ctx, x + 195, y + 41, false, 0xFFCC2222u32 as i32);
    }
}

/// The needs tab: one row per need with its mark; the hint of the row under the mouse goes under the slots.
fn render_needs(ctx: &mut Ctx, st: &mut ContainerState, needs: Option<&NeedsInfo>, mouse_x: i32, mouse_y: i32) {
    let (x, y) = (st.x, st.y);
    gui::fill(&mut ctx.tess, x + LIST_X, y + LIST_Y, x + LIST_X + ROW_W + 8, y + LIST_Y + BAR_H, 0xFF8B8B8Bu32 as i32);
    let Some(n) = needs else {
        gui::draw_string(ctx, "Loading...", x + LIST_X + 4, y + LIST_Y + 4, 0x404040);
        return;
    };
    let mut hovered_hint: Option<String> = None;
    let mut hovered_tip: Vec<String> = Vec::new();
    let mut first_unmet: Option<String> = None;
    for (i, r) in n.needs.iter().enumerate() {
        let ry = y + LIST_Y + 3 + i as i32 * 12;
        // (the same boxes as the Ledger's Villagers tab)
        let state = match r.state {
            0 => vp::Box9::Met,
            3 => vp::Box9::Warn,
            _ => vp::Box9::Unmet,
        };
        vp::need_box(ctx, x + LIST_X + 2, ry - 1, state);
        gui::draw_string(ctx, vox_ui::need_name(r.need), x + LIST_X + 15, ry, if r.state == 0 { 0x205020 } else { 0x402020 });
        let hovered = mouse_x >= x + LIST_X && mouse_x < x + LIST_X + ROW_W + 8 && mouse_y >= ry - 1 && mouse_y < ry + 11;
        if hovered {
            hovered_hint = Some(vox_ui::hint_text(r));
            hovered_tip = vox_ui::need_tooltip(r.need, r.state != 1, Some(r));
        }
        if r.state != 0 && first_unmet.is_none() {
            first_unmet = Some(vox_ui::hint_text(r));
        }
    }
    // (the row under the mouse; else the first need that is not met)
    let hint = hovered_hint.or(first_unmet).unwrap_or_default();
    if n.needs.is_empty() {
        gui::draw_string(ctx, "Nothing needed", x + LIST_X + 4, y + LIST_Y + 4, 0x404040);
    }
    if !hint.is_empty() {
        // (under the slots, above the inventory: 2 lines of the panel's width)
        let mut y2 = y + 62;
        for line in wrap(ctx, &hint, 160) {
            gui::draw_string(ctx, &line, x + 108, y2, 0x404040);
            y2 += 10;
        }
    }
    // alpha 4 (A4-1): the mark under the mouse says what is missing and how to fix it (`ui.need-hints`: the server sends the hints only then)
    if !hovered_tip.is_empty() && vox_ui::need_hints_on() {
        let lines: Vec<String> = hovered_tip.iter().flat_map(|l| wrap_coloured(ctx, l, 170)).collect();
        render_tooltip(ctx, st, &lines, mouse_x, mouse_y);
        unsafe {
            gl::Enable(gl::DEPTH_TEST);
            gl::Enable(gl::LIGHTING);
            crate::item_render::lighting::turn_on();
        }
    }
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
    let mut lines = Vec::new();
    let mut cur = String::new();
    for word in text.split(' ') {
        let next = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
        if ctx.font.width(&next) > w && !cur.is_empty() {
            lines.push(std::mem::take(&mut cur));
            cur = word.to_string();
        } else {
            cur = next;
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

/// The village tab: the lines on the left; on the right the happiness bars and the villager's station store as slots (alpha 5, A5-7).
fn render_village(ctx: &mut Ctx, st: &ContainerState, needs: Option<&NeedsInfo>, happy: Option<&HappyInfo>, store: Option<&mc_net::vox_channel::StoreRow>) {
    let (x, y) = (st.x, st.y);
    gui::fill(&mut ctx.tess, x + LIST_X, y + LIST_Y, x + LIST_X + ROW_W + 8, y + LIST_Y + BAR_H, 0xFF8B8B8Bu32 as i32);
    let lines = village_lines(needs, happy);
    for (i, (text, colour)) in lines.iter().enumerate() {
        gui::draw_string(ctx, text, x + LIST_X + 4, y + LIST_Y + 4 + i as i32 * 10, *colour);
    }
    for (i, (label, points, max)) in village_bars(needs, happy).iter().enumerate() {
        let by = y + 30 + i as i32 * 10;
        gui::draw_string(ctx, label, x + 112, by, 0x404040);
        vp::bar(ctx, x + 160, by + 1, 70, 6, *points as f32 / (*max).max(1) as f32, crate::vox_ledger_screen::bar_colour(*points, *max));
        gui::draw_string(ctx, &format!("{points}/{max}"), x + 234, by, 0x404040);
    }
    if let Some(s) = store {
        gui::draw_string(ctx, "Store", x + 112, y + 68, 0x404040);
        for i in 0..store_slots(s) {
            let (sx, sy) = store_slot_pos(i);
            slot_frame(ctx, x + sx, y + sy);
        }
    }
}

/// The happiness bars of the village tab: the three parts when the Happy message is this happiness's, else the one number out of 100; none without a village.
pub fn village_bars(needs: Option<&NeedsInfo>, happy: Option<&HappyInfo>) -> Vec<(&'static str, i32, i32)> {
    let Some(n) = needs.filter(|n| n.happiness != 255) else { return Vec::new() };
    match happy.filter(|h| h.total() == i32::from(n.happiness)) {
        Some(h) => vec![("Needs", i32::from(h.needs), i32::from(h.needs_max)), ("Safety", i32::from(h.safety), 25), ("Leisure", i32::from(h.leisure), 25)],
        None => vec![("Happiness", i32::from(n.happiness), 100)],
    }
}

/// How many slots the station store shows (seven fit the panel's width).
pub fn store_slots(s: &mc_net::vox_channel::StoreRow) -> usize {
    s.items.len().min(7)
}

/// The station store's slot `i` (relative to the panel).
pub fn store_slot_pos(i: usize) -> (i32, i32) {
    (144 + i as i32 * 18, 64)
}

/// The villager's own station store: the one row of the Stores message that is its profession's.
pub fn trader_store(prof: u8) -> Option<mc_net::vox_channel::StoreRow> {
    vox_ui::stores().and_then(|s| s.stores.into_iter().find(|r| r.prof == prof))
}

/// The lines of the village tab (text, colour).
pub fn village_lines(needs: Option<&NeedsInfo>, happy: Option<&HappyInfo>) -> Vec<(String, i32)> {
    let Some(n) = needs.filter(|n| n.happiness != 255) else { return vec![("No village".to_string(), 0x404040)] };
    let signed = |p: i16| if p >= 0 { format!("+{p} %") } else { format!("{p} %") };
    let total = i32::from(n.size_pct) + i32::from(n.happy_pct);
    let mut v = vec![
        (format!("Happiness {}", n.happiness), 0x205020),
    ];
    // (alpha 4, A4-1: the three parts of the happiness are the bars on the right: `village_bars`)
    let _ = happy;
    v.extend([
        (format!("Prices {}", signed(total as i16)), 0x202020),
        (format!("  size {}", signed(n.size_pct)), 0x505050),
        (format!("  mood {}", signed(n.happy_pct)), 0x505050),
    ]);
    if n.mourn_pct > 0 {
        v.push((format!("Mourning -{} %", n.mourn_pct), 0x802020));
        v.push((format!("  {} day{} left", n.mourn_days, if n.mourn_days == 1 { "" } else { "s" }), 0x505050));
    }
    v.push((format!("New offers in {} day{}", n.days_to_reroll, if n.days_to_reroll == 1 { "" } else { "s" }), 0x202020));
    if n.supply_iron > 0 || n.supply_diamond > 0 {
        v.push((format!("Supply: {} iron", n.supply_iron), 0x505050));
        v.push((format!("        {} diamond", n.supply_diamond), 0x505050));
    }
    v
}

/// `render_overlay`: the title and bar, the list or the tab, the tooltip of a hovered stack.
pub fn render_overlay(ctx: &mut Ctx, st: &mut ContainerState, player: &SharedPlayer, s: &State, mouse_x: i32, mouse_y: i32) {
    let trader = vox_ui::trader().unwrap_or_default();
    // (the needs of this villager, not of the one before)
    let needs = vox_ui::needs().filter(|n| trader.entity == n.entity);
    let selected = selected_index(player);
    let sold = trader.offers.get(selected).is_some_and(vox_ui::Offer::sold_out);
    let prog = vox_ui::progress().filter(|p| p.entity == trader.entity);
    render_head(ctx, st, &trader, needs.as_ref(), prog.as_ref(), sold);
    match s.tab {
        Tab::Trades => {
            render_rows(ctx, st, &trader, s, selected);
            unsafe {
                gl::PushMatrix();
                crate::item_render::lighting::turn_on_gui();
                gl::Disable(gl::LIGHTING);
                gl::Enable(crate::item_render::RESCALE_NORMAL);
                gl::Enable(0x0B57); // GL_COLOR_MATERIAL
                gl::Enable(gl::LIGHTING);
            }
            st.items.z_offset = 100.0;
            render_row_items(ctx, st, &trader, s);
            st.items.z_offset = 0.0;
            unsafe { gl::Disable(gl::LIGHTING) };
            if let Some((stack, extra)) = hovered_row_stack(st, &trader, s, mouse_x, mouse_y) {
                let mut lines = item_tooltip_lines(ctx, stack);
                lines.extend(extra);
                render_tooltip(ctx, st, &lines, mouse_x, mouse_y);
            }
            unsafe {
                gl::PopMatrix();
                gl::Enable(gl::LIGHTING);
                gl::Enable(gl::DEPTH_TEST);
                crate::item_render::lighting::turn_on();
            }
        }
        Tab::Needs => render_needs(ctx, st, needs.as_ref(), mouse_x, mouse_y),
        Tab::Village => {
            let store = trader_store(trader.prof);
            render_village(ctx, st, needs.as_ref(), vox_ui::happy().as_ref(), store.as_ref());
            if let Some(s) = &store {
                render_store_items(ctx, st, s, mouse_x, mouse_y);
            }
        }
    }
    if trader.offers.is_empty() && s.tab == Tab::Trades {
        gui::draw_string(ctx, "No trades", st.x + LIST_X + 4, st.y + LIST_Y + 4, 0x404040);
        // (an unemployed villager: the needs panel is the whole screen)
    }
    // alpha 5 (A5-7): the bar says what fills it, or what the lock waits for
    let (bx, by, bw, bh) = (st.x + XP_BAR.0, st.y + XP_BAR.1, XP_BAR.2 + 12, XP_BAR.3);
    if (bx - 2..bx + bw).contains(&mouse_x) && (by - 3..by + bh + 3).contains(&mouse_y) {
        let lines = xp_tooltip(prog.as_ref(), trader.level);
        if !lines.is_empty() {
            render_tooltip(ctx, st, &lines, mouse_x, mouse_y);
            unsafe {
                gl::Enable(gl::DEPTH_TEST);
                gl::Enable(gl::LIGHTING);
                crate::item_render::lighting::turn_on();
            }
        }
    }
}

/// The station store's stacks over their slots (read-only: the player cannot take from it), and the tooltip of the one under the mouse.
fn render_store_items(ctx: &mut Ctx, st: &mut ContainerState, s: &mc_net::vox_channel::StoreRow, mouse_x: i32, mouse_y: i32) {
    unsafe {
        gl::PushMatrix();
        crate::item_render::lighting::turn_on_gui();
        gl::Disable(gl::LIGHTING);
        gl::Enable(crate::item_render::RESCALE_NORMAL);
        gl::Enable(0x0B57); // GL_COLOR_MATERIAL
        gl::Enable(gl::LIGHTING);
    }
    st.items.z_offset = 100.0;
    let mut tip = None;
    for (i, it) in s.items.iter().take(store_slots(s)).enumerate() {
        let (sx, sy) = store_slot_pos(i);
        let stack = ItemStack::new(i32::from(it.item), i32::from(it.count).max(1), i32::from(it.damage));
        draw_stack(ctx, st, &stack, st.x + sx, st.y + sy);
        if (st.x + sx..st.x + sx + 16).contains(&mouse_x) && (st.y + sy..st.y + sy + 16).contains(&mouse_y) {
            tip = Some(item_tooltip_lines(ctx, &stack));
        }
    }
    st.items.z_offset = 0.0;
    unsafe { gl::Disable(gl::LIGHTING) };
    if let Some(lines) = tip {
        render_tooltip(ctx, st, &lines, mouse_x, mouse_y);
    }
    unsafe {
        gl::PopMatrix();
        gl::Enable(gl::LIGHTING);
        gl::Enable(gl::DEPTH_TEST);
        crate::item_render::lighting::turn_on();
    }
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
        assert_eq!(tab_at(10, 5), Some(Tab::Trades));
        assert_eq!(tab_at(50, 5), Some(Tab::Needs));
        assert_eq!(tab_at(90, 5), Some(Tab::Village));
        assert_eq!(tab_at(10, 20), None);
        assert_eq!(tab_at(130, 5), None);
        // the tabs never touch each other and hold their text (measured widths) with room to spare
        for (i, ((_, x, w), text_w)) in TABS.iter().zip([33, 29, 35]).enumerate() {
            assert!(*w >= text_w + 6, "tab {i}");
            if let Some((_, nx, _)) = TABS.get(i + 1) {
                assert!(x + w < *nx, "tab {i} touches the next");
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
        let lines = village_lines(Some(&n), Some(&h));
        assert_eq!(lines[0].0, "Happiness 62");
        // (the parts are the bars on the right)
        assert_eq!(lines[1].0, "Prices +15 %");
        assert_eq!(village_bars(Some(&n), Some(&h)), vec![("Needs", 38, 50), ("Safety", 15, 25), ("Leisure", 9, 25)]);
        // parts of another happiness (a message of another village) are not shown
        let other = HappyInfo { needs: 10, ..h };
        assert_eq!(village_lines(Some(&n), Some(&other))[1].0, "Prices +15 %");
        assert_eq!(village_bars(Some(&n), Some(&other)), vec![("Happiness", 62, 100)]);
        assert!(village_bars(None, None).is_empty() && village_bars(Some(&NeedsInfo { happiness: 255, ..n.clone() }), None).is_empty());
        // without the Happy message (the setting is off, or an older server) the tab is the alpha 3 one
        assert_eq!(village_lines(Some(&n), None)[1].0, "Prices +15 %");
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

    #[test]
    fn the_line_under_the_title_says_the_xp_the_lock_or_the_top_level() {
        assert_eq!(xp_line(Some(&progress(110, false)), None, 2), "XP 40/80");
        assert_eq!(xp_line(Some(&progress(150, true)), None, 2), "XP 80/80 - locked");
        assert_eq!(xp_line(Some(&progress(999, false)), None, 5), "Highest level");
        assert_eq!(xp_line(None, None, 1), "");
        let n = NeedsInfo { entity: 1, progress: 0.0, days_next: 2, bad_days: 0, needs: vec![], happiness: 70, size_pct: 0, happy_pct: 0, mourn_pct: 0, mourn_days: 0, days_to_reroll: 0, supply_iron: 0, supply_diamond: 0 };
        assert_eq!(xp_line(None, Some(&n), 2), "Next level in 2 days", "an older server's line");
    }

    #[test]
    fn the_bar_tooltip_names_what_the_lock_waits_for() {
        let t = xp_tooltip(Some(&progress(150, true)), 2);
        assert!(t[0].contains("Locked") && t.iter().any(|l| l.ends_with("Bed")), "{t:?}");
        assert!(xp_tooltip(Some(&progress(100, false)), 2)[0].contains("30/80"));
        assert!(xp_tooltip(Some(&progress(100, false)), 5).is_empty(), "the top level has no bar");
        assert!(xp_tooltip(None, 2).is_empty());
    }

    #[test]
    fn the_station_store_shows_at_most_seven_slots_inside_the_panel() {
        let item = mc_net::vox_channel::StoreItem { item: 297, damage: 0, count: 3 };
        let row = |n: usize| mc_net::vox_channel::StoreRow { x: 0, y: 0, z: 0, prof: 1, carrying: false, items: vec![item; n] };
        assert_eq!((store_slots(&row(0)), store_slots(&row(3)), store_slots(&row(9))), (0, 3, 7));
        for i in 0..7 {
            let (x, y) = store_slot_pos(i);
            assert!(x + 16 <= WIDTH - 3 && y + 16 < 84, "slot {i} fits above the inventory");
        }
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
        assert_eq!(village_lines(None, None)[0].0, "No village");
        let mut n = NeedsInfo { entity: 1, progress: 0.0, days_next: 2, bad_days: 0, needs: vec![], happiness: 72, size_pct: 20, happy_pct: -5, mourn_pct: 0, mourn_days: 0, days_to_reroll: 1, supply_iron: 0, supply_diamond: 0 };
        let lines = village_lines(Some(&n), None);
        assert_eq!(lines[1].0, "Prices +15 %");
        assert!(lines.iter().any(|l| l.0 == "New offers in 1 day"));
        assert!(!lines.iter().any(|l| l.0.starts_with("Mourning")));
        n.mourn_pct = 30;
        n.mourn_days = 5;
        n.supply_iron = 24;
        let lines = village_lines(Some(&n), None);
        assert!(lines.iter().any(|l| l.0 == "Mourning -30 %") && lines.iter().any(|l| l.0 == "  5 days left") && lines.iter().any(|l| l.0 == "Supply: 24 iron"));
        n.happiness = 255;
        assert_eq!(village_lines(Some(&n), None)[0].0, "No village");
    }
}
