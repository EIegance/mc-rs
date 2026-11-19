//! VOX-UI (playtest 0.7.16, item 4): the workstation screen. A right-click on a VOX workstation without a function of its own (composter, kiln, butcher block,
//! cartography, fletching and smithing tables, loom, grindstone, guard post) asks the server, which answers with the `MCRS|Vox` Station message
//! (`mc_core::vox_ext::station`). Read-only, in the 1.14 container look of the trading screen (`vox_panel`): "Composter - Farmer" over the panel; on the left the
//! station's store as slots the player cannot take from and the villager who works there; on the right each level's requirements (the work area's counts, the
//! trade XP, the Master's village happiness) with a tick or a cross, a small bar and "have/want". An older server never sends the message: the block behaves as
//! before. It is a block's screen, so text is fine here (villagers themselves show what they do only in the world).

use crate::screen::{render_background, Action, Base, Screen};
use crate::vox_panel::{self as vp, Box9, Icons};
use crate::vox_ui::{self, StationInfo};
use crate::Ctx;
use mc_core::vox_ext::station::{req_name, req};
use mc_core::vox_ext::types::{Prof, LEVEL_NAMES};

/// The panel (the trading screen's size).
pub const W: i32 = 276;
pub const H: i32 = 166;
/// The store: a 3 x 3 grid of slots (the wire's most, `MAX_STORE_ITEMS`) under its label.
pub const STORE_LABEL: (i32, i32) = (8, 18);
pub const STORE_GRID: (i32, i32) = (9, 30);
pub const STORE_COLS: usize = 3;
pub const STORE_SLOTS: usize = 9;
/// The villager lines under the store.
pub const WORKER_Y: i32 = 92;
/// The left column's width (the store and the villager lines stay inside it).
pub const LEFT_W: i32 = 90;
/// The levels' column: rows from y 18, a header per level then its requirements (label, bar, have/want).
pub const RIGHT_X: i32 = 104;
pub const RIGHT_END: i32 = 270;
pub const ROWS_Y: i32 = 18;
pub const ROWS_BOTTOM: i32 = H - 4;
pub const LINE: i32 = 10;
pub const LABEL_X: i32 = RIGHT_X + 12;
pub const BAR_X: i32 = 200;
pub const BAR_W: i32 = 24;
/// A number shown above this is shown as this (the counts are small; the column has room for "999/999").
pub const SHOWN_MAX: i32 = 999;

/// The block a station screen is about, as its title: "Composter - Farmer".
pub fn title(info: &StationInfo, block: Option<&str>) -> String {
    let prof = Prof::from_id(info.prof).map_or("Villager", |p| p.name());
    match block {
        Some(b) => format!("{b} - {prof}"),
        None => format!("{prof}'s station"),
    }
}

/// One line of the levels' column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    /// A level's header: its name, whether every requirement is met, whether the villager has reached it.
    Level { level: u8, met: bool, reached: bool },
    /// A requirement: its name, have, want, and whether its level is already reached (then it is shown as done or neutral, never red).
    Req { kind: u8, have: i32, want: i32, reached: bool },
}

/// The header's box: a tick for a level the villager has reached or whose rows are all met, else a cross.
pub fn header_box(met: bool, reached: bool) -> Box9 {
    if met || reached {
        Box9::Met
    } else {
        Box9::Unmet
    }
}

/// A requirement row's colour: green when met; red when unmet for a level still to reach; neutral grey when unmet for a level already reached (the screen
/// never contradicts a "reached").
pub fn req_colour(ok: bool, reached: bool) -> i32 {
    if ok {
        vp::GOOD
    } else if reached {
        vp::SUB
    } else {
        vp::BAD
    }
}

/// The right-hand note of a level's header: "reached", else "needs all" (every row of a level is needed; no level takes just any one of them).
pub fn header_note(reached: bool) -> (&'static str, i32) {
    if reached {
        ("reached", vp::GOOD)
    } else {
        ("needs all", vp::DIM)
    }
}

/// The levels' column as lines (2 to 5, each a header and its rows), in the order the server sent the rows.
pub fn lines(info: &StationInfo) -> Vec<Line> {
    let mut out = Vec::new();
    for level in 2..=5u8 {
        let rows: Vec<_> = info.reqs.iter().filter(|r| r.level == level).collect();
        if rows.is_empty() {
            continue;
        }
        let met = rows.iter().all(|r| r.have >= r.want);
        let reached = info.worker.is_some_and(|(l, _)| l >= level);
        out.push(Line::Level { level, met, reached });
        out.extend(rows.iter().map(|r| Line::Req { kind: r.kind, have: i32::from(r.have), want: i32::from(r.want), reached }));
    }
    out
}

/// "have/want", each capped at [`SHOWN_MAX`].
pub fn value(have: i32, want: i32) -> String {
    format!("{}/{}", have.clamp(0, SHOWN_MAX), want.clamp(0, SHOWN_MAX))
}

/// The lines about the villager working at the station.
pub fn worker_lines(info: &StationInfo) -> Vec<(String, i32)> {
    match info.worker {
        None => vec![("Nobody works".to_string(), vp::DIM), ("here yet".to_string(), vp::DIM)],
        Some((level, xp)) => {
            let prof = Prof::from_id(info.prof).map_or("Villager", |p| p.name());
            let name = LEVEL_NAMES[usize::from(level.clamp(1, 5) - 1)];
            vec![("Worked by".to_string(), vp::TEXT), (name.to_string(), vp::SUB), (prof.to_string(), vp::SUB), (format!("Trade XP {}", xp.clamp(0, 99_999)), vp::SUB)]
        }
    }
}

/// The store slot `i`'s item position (relative to the panel).
pub fn store_slot(i: usize) -> (i32, i32) {
    (STORE_GRID.0 + (i % STORE_COLS) as i32 * 18, STORE_GRID.1 + (i / STORE_COLS) as i32 * 18)
}

/// How many lines of the levels' column fit.
pub fn visible_lines() -> usize {
    ((ROWS_BOTTOM - ROWS_Y) / LINE) as usize
}

pub struct VoxStationScreen {
    base: Base,
    /// The first line of the levels' column shown (the wheel scrolls a column that does not fit).
    start: usize,
    icons: Icons,
}

impl VoxStationScreen {
    pub fn new() -> Self {
        Self { base: Base::default(), start: 0, icons: Icons::default() }
    }
}

impl Default for VoxStationScreen {
    fn default() -> Self {
        Self::new()
    }
}

impl Screen for VoxStationScreen {
    fn init(&mut self, _ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        self.base.buttons.clear();
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        let (width, height) = (self.base.width, self.base.height);
        render_background(ctx, width, height);
        let (px, py) = ((width - W) / 2, (height - H) / 2);
        vp::panel(ctx, px, py, W, H);
        let Some(info) = vox_ui::station() else {
            vp::text(ctx, "Loading...", px + 8, py + 6, vp::TEXT);
            return;
        };
        let block = mc_core::bp_ext::blocks::display_name(Prof::from_id(info.prof).and_then(|p| p.workstation()).map_or(0, i32::from));
        let t = vp::fit(&ctx.font, &title(&info, block), W - 16);
        let tw = ctx.font.width(&t);
        vp::text(ctx, &t, px + (W - tw) / 2, py + 6, vp::TEXT);
        // the store (read-only: drawn, never a slot of a menu)
        vp::text(ctx, "Storage", px + STORE_LABEL.0, py + STORE_LABEL.1, vp::TEXT);
        let mut tip: Vec<String> = Vec::new();
        for i in 0..STORE_SLOTS {
            let (sx, sy) = store_slot(i);
            vp::slot(ctx, px + sx, py + sy);
            if let Some(it) = info.store.get(i) {
                self.icons.push(i32::from(it.item), i32::from(it.damage), i32::from(it.count), px + sx, py + sy);
                if (px + sx..px + sx + 16).contains(&mouse_x) && (py + sy..py + sy + 16).contains(&mouse_y) {
                    let stack = mc_core::item::ItemStack::new(i32::from(it.item), i32::from(it.count).max(1), i32::from(it.damage));
                    tip = crate::container::item_tooltip_lines(ctx, &stack);
                }
            }
        }
        for (k, (line, colour)) in worker_lines(&info).iter().enumerate() {
            let line = vp::fit(&ctx.font, line, LEFT_W);
            vp::text(ctx, &line, px + 8, py + WORKER_Y + k as i32 * LINE, *colour);
        }
        if info.unknown {
            vp::text(ctx, &vp::fit(&ctx.font, "Counts incomplete", LEFT_W), px + 8, py + ROWS_BOTTOM - 9, vp::WARN);
        }
        // the levels
        let all = lines(&info);
        let shown = visible_lines();
        self.start = self.start.min(all.len().saturating_sub(shown));
        for (k, line) in all.iter().skip(self.start).take(shown).enumerate() {
            let y = py + ROWS_Y + k as i32 * LINE;
            match line {
                Line::Level { level, met, reached } => {
                    vp::need_box(ctx, px + RIGHT_X, y - 1, header_box(*met, *reached));
                    let name = LEVEL_NAMES[usize::from(*level - 1)];
                    vp::text(ctx, name, px + RIGHT_X + 12, y, vp::TEXT);
                    let (note, colour) = header_note(*reached);
                    vp::text_right(ctx, note, px + RIGHT_END, y, colour);
                    if (px + RIGHT_X..px + RIGHT_END).contains(&mouse_x) && (y - 1..y + LINE - 1).contains(&mouse_y) {
                        let state = if *reached {
                            "\u{a7}aReached by the villager working here"
                        } else if *met {
                            "\u{a7}aEvery row below is met"
                        } else {
                            "\u{a7}cEvery row below is needed"
                        };
                        tip = vec![format!("\u{a7}7Level {level}: {name}"), state.to_string()];
                    }
                }
                Line::Req { kind, have, want, reached } => {
                    let ok = have >= want;
                    let label = vp::fit(&ctx.font, req_name(*kind), BAR_X - LABEL_X - 3);
                    vp::text(ctx, &label, px + LABEL_X, y, req_colour(ok, *reached));
                    let frac = if *want > 0 { *have as f32 / *want as f32 } else { 1.0 };
                    let bar = if !ok && *reached { 0x8B8B8B } else { crate::vox_ledger_screen::bar_colour(*have, (*want).max(1)) };
                    vp::bar(ctx, px + BAR_X, y + 1, BAR_W, 6, frac, bar);
                    vp::text_right(ctx, &value(*have, *want), px + RIGHT_END, y, vp::SUB);
                    if (px + LABEL_X..px + RIGHT_END).contains(&mouse_x) && (y - 1..y + LINE - 1).contains(&mouse_y) {
                        tip = vec![format!("{}{}: {} of {}", if ok { "\u{a7}a" } else if *reached { "\u{a7}7" } else { "\u{a7}c" }, req_name(*kind), have, want)];
                        if *kind == req::XP {
                            tip.push("\u{a7}7Every trade adds to it".to_string());
                        }
                    }
                }
            }
        }
        if all.is_empty() {
            vp::text(ctx, "No levels here", px + RIGHT_X, py + ROWS_Y, vp::DIM);
        }
        self.icons.flush(ctx);
        if !tip.is_empty() {
            crate::vox_ledger_screen::draw_tooltip(ctx, &tip, mouse_x, mouse_y, width, height);
        }
        // the wheel scrolls a column that does not fit
        let n = all.len();
        for d in std::mem::take(&mut ctx.wheel) {
            self.start = if d > 0 { self.start.saturating_sub(1) } else { (self.start + 1).min(n.saturating_sub(shown)) };
        }
    }

    fn mouse_clicked(&mut self, _ctx: &mut Ctx, _mouse_x: i32, _mouse_y: i32, _button: i32) -> Action {
        Action::None
    }

    /// The game keeps running behind it (multiplayer: nothing pauses anyway).
    fn pauses_game(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_net::vox_channel as ch;

    fn glyph6(s: &str) -> i32 {
        s.chars().filter(|c| *c != '\u{a7}').map(|c| if c == ' ' { 4 } else { 6 }).sum()
    }

    fn info(reqs: Vec<ch::StationReq>, worker: Option<(u8, i32)>) -> StationInfo {
        StationInfo { pos: [0, 64, 0], prof: 1, worker, unknown: false, store: Vec::new(), reqs }
    }

    fn r(level: u8, kind: u8, have: i16, want: i16) -> ch::StationReq {
        ch::StationReq { level, kind, have, want }
    }

    /// The farmer's full set (the longest of any profession: 4 headers and 10 rows) fits the column without scrolling.
    #[test]
    fn the_levels_are_grouped_under_their_headers_and_fit() {
        let reqs = vec![
            r(2, req::FARMLAND, 12, 16),
            r(2, req::PLANTED, 20, 8),
            r(2, req::XP, 34, 10),
            r(3, req::XP, 34, 70),
            r(4, req::FARMLAND, 12, 32),
            r(4, req::CROP_KINDS, 1, 3),
            r(4, req::CHEST, 1, 1),
            r(4, req::XP, 34, 150),
            r(5, req::XP, 34, 250),
            r(5, req::HAPPINESS, 64, 60),
        ];
        let l = lines(&info(reqs, Some((2, 34))));
        assert_eq!(l.len(), 14);
        assert!(l.len() <= visible_lines(), "{} lines, {} fit", l.len(), visible_lines());
        assert_eq!(l[0], Line::Level { level: 2, met: false, reached: true });
        assert_eq!(l[4], Line::Level { level: 3, met: false, reached: false });
        assert_eq!(l[11], Line::Level { level: 5, met: false, reached: false });
        assert_eq!(l[13], Line::Req { kind: req::HAPPINESS, have: 64, want: 60, reached: false });
        assert_eq!(l[1], Line::Req { kind: req::FARMLAND, have: 12, want: 16, reached: true }, "a reached level's rows know it");
        // a level without rows has no header; no worker reaches nothing
        let l = lines(&info(vec![r(4, req::CHEST, 1, 1)], None));
        assert_eq!(l, vec![Line::Level { level: 4, met: true, reached: false }, Line::Req { kind: req::CHEST, have: 1, want: 1, reached: false }]);
        assert!(lines(&info(Vec::new(), None)).is_empty());
    }

    /// Every piece of the screen stays inside the panel, the columns do not overlap, every name and number fits its room.
    #[test]
    fn the_screen_fits_its_panel_without_overlaps() {
        let last = store_slot(STORE_SLOTS - 1);
        assert!(last.0 + 17 <= 8 + LEFT_W && last.1 + 17 < WORKER_Y, "the grid stays above the villager lines");
        const { assert!(STORE_LABEL.1 + 9 < STORE_GRID.1 - 1) };
        const { assert!(8 + LEFT_W <= RIGHT_X - 4, "the columns keep a gap") };
        const { assert!(WORKER_Y + 4 * LINE <= ROWS_BOTTOM - 10, "four villager lines and the incomplete note") };
        for code in 0..=req::LAST {
            assert!(LABEL_X + glyph6(req_name(code)) <= BAR_X - 3, "{}", req_name(code));
        }
        assert!(BAR_X + BAR_W + 2 + glyph6(&value(9999, 9999)) <= RIGHT_END, "the bar and the value");
        assert!(RIGHT_END <= W - 4 && ROWS_Y + visible_lines() as i32 * LINE <= H - 3);
        for (s, _) in worker_lines(&info(Vec::new(), Some((5, 99_999)))).iter().chain(worker_lines(&info(Vec::new(), None)).iter()) {
            assert!(glyph6(s) <= LEFT_W, "{s}");
        }
        for name in LEVEL_NAMES {
            for reached in [false, true] {
                assert!(RIGHT_X + 12 + glyph6(name) + 4 + glyph6(header_note(reached).0) <= RIGHT_END, "{name}");
            }
        }
        assert_eq!(value(-3, 120_000), "0/999");
    }

    /// A reached level never shows red: a tick box, "reached", its rows green (met) or grey (unmet); a level still to reach says "needs all" and shows red rows.
    #[test]
    fn a_reached_level_never_contradicts_itself() {
        assert_eq!(header_box(false, true), Box9::Met);
        assert_eq!(header_box(true, false), Box9::Met);
        assert_eq!(header_box(false, false), Box9::Unmet);
        assert_eq!((req_colour(false, true), req_colour(true, true)), (vp::SUB, vp::GOOD));
        assert_eq!(req_colour(false, false), vp::BAD);
        assert_eq!(header_note(true), ("reached", vp::GOOD));
        assert_eq!(header_note(false).0, "needs all");
    }

    #[test]
    fn the_title_names_the_block_and_the_profession() {
        let i = info(Vec::new(), None);
        assert_eq!(title(&i, Some("Composter")), "Composter - Farmer");
        assert_eq!(title(&i, None), "Farmer's station");
        assert!(glyph6(&title(&StationInfo { prof: 10, ..i }, Some("Smithing Table"))) <= W - 16);
    }
}
