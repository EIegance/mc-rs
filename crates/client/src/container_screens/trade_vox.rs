//! VOX: the trading screen of the Balanced Villager Overhaul (`docs/extensions/villagers/PLAN.md` 2.4), the 1.14 layout over `TraderMenu`'s slots: the offers in a list on the left
//! (7 rows and a scrollbar; a click selects the offer and asks the server to fill the payments, `MCRS|Vox` Pick), the payments and the result on the right, the level's title with
//! a progress bar in days, and two more tabs over the list: the villager's needs (a tick or a cross each, the hint of the one under the mouse) and its village (happiness, prices,
//! mourning, the next re-roll). The panel is drawn with flat fills in vanilla's colours (no new texture file). Only used when the server said Hello (`vox_ui::active`).

use crate::container::{item_tooltip_lines, render_tooltip, ContainerState};
use crate::gui;
use crate::player::SharedPlayer;
use crate::vox_ui::{self, NeedsInfo, Trader};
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
/// The tabs over the list.
pub const TAB_Y: i32 = 3;
pub const TAB_H: i32 = 13;
const TABS: [(&str, i32, i32); 3] = [("Trades", 5, 33), ("Needs", 40, 31), ("Village", 74, 36)];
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

/// The most the list can scroll: the offers that do not fit.
pub fn max_start(n: usize) -> usize {
    n.saturating_sub(ROWS)
}

/// The scrollbar's handle: its y (relative to the list's top) and height for a scroll position.
pub fn handle(start: usize, n: usize) -> (i32, i32) {
    if n <= ROWS {
        return (0, BAR_H);
    }
    let h = (BAR_H * ROWS as i32 / n as i32).max(10);
    let y = (BAR_H - h) * start as i32 / max_start(n) as i32;
    (y, h)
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

fn draw_stack(ctx: &mut Ctx, st: &mut ContainerState, stack: &ItemStack, x: i32, y: i32) {
    if stack.size > 0 {
        st.items.render_gui_item_with_glint(ctx, Some(stack), x, y);
        st.items.render_gui_item_decoration(ctx, Some(stack), x, y, None);
    }
}

/// The offers' rows: the rows' backgrounds first, then (with the item lighting on) the stacks and the red cross of a sold-out offer.
fn render_rows(ctx: &mut Ctx, st: &mut ContainerState, trader: &Trader, s: &State, selected: usize) {
    let (x, y) = (st.x, st.y);
    for row in 0..ROWS {
        let i = s.start + row;
        if i >= trader.offers.len() {
            break;
        }
        let (rx, ry) = (x + LIST_X, y + LIST_Y + row as i32 * ROW_H);
        let (edge, fill) = if i == selected { (0xFF000000u32, 0xFFB4B4B4u32) } else { (0xFF555555, 0xFFA0A0A0) };
        gui::fill(&mut ctx.tess, rx, ry, rx + ROW_W, ry + ROW_H - 1, edge as i32);
        gui::fill(&mut ctx.tess, rx + 1, ry + 1, rx + ROW_W - 1, ry + ROW_H - 2, fill as i32);
    }
    // the scrollbar
    gui::fill(&mut ctx.tess, x + BAR_X, y + LIST_Y, x + BAR_X + BAR_W, y + LIST_Y + BAR_H, 0xFF555555u32 as i32);
    let (hy, hh) = handle(s.start, trader.offers.len());
    let active = trader.offers.len() > ROWS;
    gui::fill(&mut ctx.tess, x + BAR_X + 1, y + LIST_Y + hy, x + BAR_X + BAR_W - 1, y + LIST_Y + hy + hh, if active { 0xFFE0E0E0u32 } else { 0xFF8B8B8B } as i32);
}

/// The stacks and marks of the rows (after the container's own items, with GUI lighting).
fn render_row_items(ctx: &mut Ctx, st: &mut ContainerState, trader: &Trader, s: &State) {
    let (x, y) = (st.x, st.y);
    for row in 0..ROWS {
        let Some(o) = trader.offers.get(s.start + row) else { break };
        let (rx, ry) = (x + LIST_X + 2, y + LIST_Y + row as i32 * ROW_H + 1);
        draw_stack(ctx, st, &o.a, rx, ry);
        if let Some(b) = &o.b {
            draw_stack(ctx, st, b, rx + 20, ry);
        }
        draw_stack(ctx, st, &o.r, rx + 62, ry);
        // (the arrow of the row)
        gui::fill(&mut ctx.tess, rx + 44, ry + 7, rx + 55, ry + 9, 0xFF555555u32 as i32);
        gui::fill(&mut ctx.tess, rx + 55, ry + 5, rx + 57, ry + 11, 0xFF555555u32 as i32);
        if o.sold_out() {
            mark(ctx, rx + 46, ry + 4, false, 0xFFCC2222u32 as i32);
        }
    }
}

/// The right half: the title, the progress bar and its line, and the selected offer's red cross.
fn render_head(ctx: &mut Ctx, st: &ContainerState, trader: &Trader, needs: Option<&NeedsInfo>, selected_sold_out: bool) {
    let (x, y) = (st.x, st.y);
    let title = vox_ui::title(trader.prof, trader.level);
    let tw = ctx.font.width(&title);
    gui::draw_string(ctx, &title, x + 188 - tw / 2, y + 6, 0x404040);
    // the progress bar: the days towards the next level
    let (bx, by, bw) = (x + 112, y + 18, 156);
    gui::fill(&mut ctx.tess, bx, by, bx + bw, by + 6, 0xFF000000u32 as i32);
    gui::fill(&mut ctx.tess, bx + 1, by + 1, bx + bw - 1, by + 5, 0xFF373737u32 as i32);
    if let Some(n) = needs {
        let done = if trader.level >= 5 { 1.0 } else { (n.progress / (n.progress + f32::from(n.days_next).max(0.01))).clamp(0.0, 1.0) };
        let colour = if n.bad_days > 0 { 0xFFD0A030u32 } else { 0xFF55CC55 };
        let fill = ((bw - 2) as f32 * done) as i32;
        if fill > 0 {
            gui::fill(&mut ctx.tess, bx + 1, by + 1, bx + 1 + fill, by + 5, colour as i32);
        }
        let line = vox_ui::progress_line(n, trader.level);
        let lw = ctx.font.width(&line);
        gui::draw_string(ctx, &line, x + 188 - lw / 2, y + 26, 0x606060);
    }
    if selected_sold_out {
        mark(ctx, x + 195, y + 41, false, 0xFFCC2222u32 as i32);
    }
}

/// The needs tab: one row per need with its mark; the hint of the row under the mouse goes under the slots.
fn render_needs(ctx: &mut Ctx, st: &ContainerState, needs: Option<&NeedsInfo>, mouse_x: i32, mouse_y: i32) {
    let (x, y) = (st.x, st.y);
    gui::fill(&mut ctx.tess, x + LIST_X, y + LIST_Y, x + LIST_X + ROW_W + 8, y + LIST_Y + BAR_H, 0xFF8B8B8Bu32 as i32);
    let Some(n) = needs else {
        gui::draw_string(ctx, "Loading...", x + LIST_X + 4, y + LIST_Y + 4, 0x404040);
        return;
    };
    let mut hovered_hint: Option<String> = None;
    let mut first_unmet: Option<String> = None;
    for (i, r) in n.needs.iter().enumerate() {
        let ry = y + LIST_Y + 3 + i as i32 * 12;
        let (tick, colour) = match r.state {
            0 => (true, 0xFF22AA22u32),
            3 => (false, 0xFFD09020),
            _ => (false, 0xFFCC2222),
        };
        mark(ctx, x + LIST_X + 3, ry, tick, colour as i32);
        gui::draw_string(ctx, vox_ui::need_name(r.need), x + LIST_X + 14, ry, if r.state == 0 { 0x205020 } else { 0x402020 });
        let hovered = mouse_x >= x + LIST_X && mouse_x < x + LIST_X + ROW_W + 8 && mouse_y >= ry - 1 && mouse_y < ry + 11;
        if hovered {
            hovered_hint = Some(vox_ui::hint_text(r));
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

/// The village tab.
fn render_village(ctx: &mut Ctx, st: &ContainerState, needs: Option<&NeedsInfo>) {
    let (x, y) = (st.x, st.y);
    gui::fill(&mut ctx.tess, x + LIST_X, y + LIST_Y, x + LIST_X + ROW_W + 8, y + LIST_Y + BAR_H, 0xFF8B8B8Bu32 as i32);
    let lines = village_lines(needs);
    for (i, (text, colour)) in lines.iter().enumerate() {
        gui::draw_string(ctx, text, x + LIST_X + 4, y + LIST_Y + 4 + i as i32 * 10, *colour);
    }
}

/// The lines of the village tab (text, colour).
pub fn village_lines(needs: Option<&NeedsInfo>) -> Vec<(String, i32)> {
    let Some(n) = needs.filter(|n| n.happiness != 255) else { return vec![("No village".to_string(), 0x404040)] };
    let signed = |p: i16| if p >= 0 { format!("+{p} %") } else { format!("{p} %") };
    let total = i32::from(n.size_pct) + i32::from(n.happy_pct);
    let mut v = vec![
        (format!("Happiness {}", n.happiness), 0x205020),
        (format!("Prices {}", signed(total as i16)), 0x202020),
        (format!("  size {}", signed(n.size_pct)), 0x505050),
        (format!("  mood {}", signed(n.happy_pct)), 0x505050),
    ];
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
    render_head(ctx, st, &trader, needs.as_ref(), sold);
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
        Tab::Village => render_village(ctx, st, needs.as_ref()),
    }
    if trader.offers.is_empty() && s.tab == Tab::Trades {
        gui::draw_string(ctx, "No trades", st.x + LIST_X + 4, st.y + LIST_Y + 4, 0x404040);
        // (an unemployed villager: the needs panel is the whole screen)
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

/// The stack of the row item under the mouse and the stock line.
fn hovered_row_stack<'a>(st: &ContainerState, trader: &'a Trader, s: &State, mouse_x: i32, mouse_y: i32) -> Option<(&'a ItemStack, Vec<String>)> {
    let (px, py) = (mouse_x - st.x, mouse_y - st.y);
    let i = row_at(px, py, s.start, trader.offers.len())?;
    let o = &trader.offers[i];
    let rx = px - LIST_X - 2;
    let mut stock = vec![format!("\u{a7}7Stock {}/{}", o.stock_left(), o.max)];
    if let Some(name) = o.tier.checked_sub(1).and_then(|t| LEVEL_NAMES.get(usize::from(t))) {
        stock.push(format!("\u{a7}7{name} offer"));
    }
    if (0..16).contains(&rx) {
        Some((&o.a, stock))
    } else if (20..36).contains(&rx) && o.b.is_some() {
        o.b.as_ref().map(|b| (b, stock))
    } else if (62..78).contains(&rx) {
        Some((&o.r, stock))
    } else {
        None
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
        assert_eq!(tab_at(45, 5), Some(Tab::Needs));
        assert_eq!(tab_at(80, 5), Some(Tab::Village));
        assert_eq!(tab_at(10, 20), None);
        assert_eq!(tab_at(120, 5), None);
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
        assert_eq!(handle(0, 5), (0, BAR_H));
        let (y0, h) = handle(0, 14);
        let (y1, _) = handle(7, 14);
        assert_eq!((y0, h), (0, BAR_H / 2));
        assert_eq!(y1, BAR_H - h);
        assert_eq!(start_from_mouse(LIST_Y, 14), 0);
        assert_eq!(start_from_mouse(LIST_Y + BAR_H, 14), 7);
        assert_eq!(start_from_mouse(0, 3), 0);
    }

    #[test]
    fn the_village_tab_says_what_it_knows() {
        assert_eq!(village_lines(None)[0].0, "No village");
        let mut n = NeedsInfo { entity: 1, progress: 0.0, days_next: 2, bad_days: 0, needs: vec![], happiness: 72, size_pct: 20, happy_pct: -5, mourn_pct: 0, mourn_days: 0, days_to_reroll: 1, supply_iron: 0, supply_diamond: 0 };
        let lines = village_lines(Some(&n));
        assert_eq!(lines[1].0, "Prices +15 %");
        assert!(lines.iter().any(|l| l.0 == "New offers in 1 day"));
        assert!(!lines.iter().any(|l| l.0.starts_with("Mourning")));
        n.mourn_pct = 30;
        n.mourn_days = 5;
        n.supply_iron = 24;
        let lines = village_lines(Some(&n));
        assert!(lines.iter().any(|l| l.0 == "Mourning -30 %") && lines.iter().any(|l| l.0 == "  5 days left") && lines.iter().any(|l| l.0 == "Supply: 24 iron"));
        n.happiness = 255;
        assert_eq!(village_lines(Some(&n))[0].0, "No village");
    }
}
