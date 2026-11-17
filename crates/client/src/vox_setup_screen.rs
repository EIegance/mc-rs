//! VOX: the Ledger setup screen (`docs/extensions/villagers/PLAN.md` section 6, user 2026-11-15): what right-clicking a Ledger that belongs to no village yet opens.
//! Each requirement of a claim has a tick or a cross and the current value: inside a village, the room's floor size (n/40), and a Consul (an unemployed villager that
//! has claimed the Ledger); a last paragraph says what happens next. The screen asks the server for a fresh status about once a second while it is open (`MCRS|Vox`
//! SetupAsk / SetupStatus), and the Ledger screen takes its place the moment the Ledger is set up. Drawn like the 1.14 trading screen (`vox_panel`): the grey container panel, the container's text
//! colours and the same tick and cross boxes. The game keeps running behind it.

use crate::gui::Button;
use crate::screen::{render_background, Action, Base, Screen};
use crate::vox_panel::{self as vp, panel, Box9, PW};
use crate::vox_ui::{self, SetupInfo};
use crate::Ctx;
use mc_net::vox_channel as ch;

const DONE: i32 = 1;
/// Ticks between two asks (about one second).
const ASK_EVERY: i32 = 20;
/// The floor cells a Ledger's room needs (`mc_core::vox_ext::ledger::LEDGER_ROOM_MIN`).
const ROOM_MIN: i32 = mc_core::vox_ext::ledger::LEDGER_ROOM_MIN;

/// One requirement row: a tick or a cross, its name, the current value and, when it is not met, what to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetupRow {
    pub ok: bool,
    pub title: &'static str,
    pub value: String,
    pub hint: String,
}

/// The requirement rows of a status: inside a village, the room, a Consul.
pub fn setup_rows(s: &SetupInfo) -> Vec<SetupRow> {
    let village = if s.inside {
        let which = if !s.name.is_empty() {
            s.name.clone()
        } else if s.village >= 0 {
            format!("Village {}", s.village)
        } else {
            "an unnamed village".to_string()
        };
        SetupRow { ok: true, title: "Inside a village", value: format!("{which}, {} blocks from its centre", s.distance.max(0)), hint: String::new() }
    } else if s.distance < 0 {
        SetupRow { ok: false, title: "Inside a village", value: "There is no village in this world yet".into(), hint: "Build the Ledger in a village: villagers and their doors make one.".into() }
    } else {
        SetupRow {
            ok: false,
            title: "Inside a village",
            value: format!("The nearest village is {} blocks away", s.distance),
            hint: "Put the Ledger inside a village (about its doors, radius ".to_string() + &s.radius.to_string() + ").",
        }
    };
    let floor = i32::from(s.floor);
    let room = match s.room {
        ch::setup_room::OK => SetupRow { ok: true, title: "Room size", value: format!("{floor}/{ROOM_MIN} floor blocks"), hint: String::new() },
        ch::setup_room::TOO_SMALL => SetupRow { ok: false, title: "Room size", value: format!("{floor}/{ROOM_MIN} floor blocks"), hint: format!("Make the room bigger: {ROOM_MIN} floor blocks.") },
        ch::setup_room::OPEN => SetupRow { ok: false, title: "Room size", value: format!("Not in a closed room (0/{ROOM_MIN})"), hint: "Close the room with walls and a roof.".into() },
        ch::setup_room::UNKNOWN => SetupRow { ok: false, title: "Room size", value: "Part of the room is not loaded".into(), hint: "Stay near the Ledger until the room has loaded.".into() },
        _ => SetupRow { ok: false, title: "Room size", value: "No free block beside the Ledger".into(), hint: "Leave a free block next to the Ledger to stand in.".into() },
    };
    let consul = match s.consul {
        ch::setup_consul::CLAIMED => SetupRow { ok: true, title: "A Consul", value: "An unemployed villager has claimed the Ledger".into(), hint: String::new() },
        ch::setup_consul::FREE => SetupRow {
            ok: false,
            title: "A Consul",
            value: format!("{} unemployed villager{} near, none has claimed it", s.free, if s.free == 1 { "" } else { "s" }),
            hint: "One claims it once the village and the room are right.".into(),
        },
        _ => SetupRow {
            ok: false,
            title: "A Consul",
            value: "No unemployed villager near".into(),
            hint: "Breed a villager, or break a villager's workstation to free it.".into(),
        },
    };
    vec![village, room, consul]
}

/// What happens next, in words (the last paragraph).
pub fn next_line(s: &SetupInfo) -> &'static str {
    let rows = setup_rows(s);
    if rows.iter().all(|r| r.ok) {
        "The villager takes the Ledger as the Consul. Right-click the Ledger again to claim it as King."
    } else {
        "When all three are met, an unemployed villager becomes the Consul. You can then claim the Ledger as King."
    }
}

/// What a placed piece of the screen is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    /// A tick or a cross box.
    Box(bool),
    /// A line of text: its words, and how it is coloured.
    Line(String, Kind),
    /// The sunken area round the last paragraph.
    Inset,
}

/// The colour of a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Title,
    Dim,
    Text,
    Good,
    Bad,
}

/// One piece of the screen, relative to the panel's top left (`w` x `h` is the box it covers).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placed {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub what: What,
}

/// The Done button (relative to the panel): x, y, w, h.
pub const DONE_RECT: (i32, i32, i32, i32) = (PW - 48, 4, 42, 14);
/// The panel's left margin and the text column's indent.
const LEFT: i32 = 10;
const INDENT: i32 = 14;
const LINE_H: i32 = 10;

/// Every piece of the screen for a status, and the panel's height: nothing is cut, the long lines wrap (`wrap(text, width)` splits at a pixel width, `width(text)` measures).
pub fn layout(s: &SetupInfo, wrap: &dyn Fn(&str, i32) -> Vec<String>, width: &dyn Fn(&str) -> i32) -> (i32, Vec<Placed>) {
    let mut out = Vec::new();
    let line = |out: &mut Vec<Placed>, text: &str, x: i32, y: i32, kind: Kind| {
        out.push(Placed { x, y, w: width(text), h: 8, what: What::Line(text.to_string(), kind) });
    };
    line(&mut out, "Ledger", 8, 7, Kind::Title);
    let text_w = PW - LEFT - INDENT - LEFT;
    let mut y = 22;
    for l in wrap("This Ledger does not belong to a village yet", PW - 2 * LEFT) {
        line(&mut out, &l, LEFT, y, Kind::Dim);
        y += LINE_H;
    }
    y += 4;
    for r in setup_rows(s) {
        out.push(Placed { x: LEFT, y, w: 9, h: 9, what: What::Box(r.ok) });
        line(&mut out, r.title, LEFT + INDENT, y + 1, Kind::Text);
        y += 11;
        for l in wrap(&r.value, text_w) {
            line(&mut out, &l, LEFT + INDENT, y, if r.ok { Kind::Good } else { Kind::Bad });
            y += LINE_H;
        }
        for l in wrap(&r.hint, text_w).into_iter().filter(|l| !l.is_empty()) {
            line(&mut out, &l, LEFT + INDENT, y, Kind::Dim);
            y += LINE_H;
        }
        y += 4;
    }
    line(&mut out, "What happens next", LEFT, y, Kind::Text);
    y += 11;
    let lines = wrap(next_line(s), PW - 2 * LEFT - 6);
    let inset_h = 4 + lines.len() as i32 * LINE_H;
    out.push(Placed { x: LEFT - 2, y: y - 2, w: PW - 16, h: inset_h, what: What::Inset });
    for l in lines {
        line(&mut out, &l, LEFT + 2, y + 1, Kind::Text);
        y += LINE_H;
    }
    (y + 14, out)
}

/// The panel's top left for a `height` tall panel on a `width` x `height` screen (centred, never above the top edge).
pub fn panel_pos(sw: i32, sh: i32, panel_h: i32) -> (i32, i32) {
    ((sw - PW) / 2, ((sh - panel_h) / 2).max(0))
}

pub struct VoxSetupScreen {
    base: Base,
    ticks: i32,
}

impl VoxSetupScreen {
    pub fn new() -> Self {
        Self { base: Base::default(), ticks: 0 }
    }
}

impl Default for VoxSetupScreen {
    fn default() -> Self {
        Self::new()
    }
}

impl Screen for VoxSetupScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        self.base.buttons.clear();
        let (px, py) = panel_pos(width, height, 40);
        self.base.buttons.push(Button::sized(DONE, px + DONE_RECT.0, py + DONE_RECT.1, DONE_RECT.2, DONE_RECT.3, &ctx.lang.translate("gui.done")));
    }

    fn tick(&mut self, _ctx: &mut Ctx) {
        self.ticks += 1;
        if self.ticks % ASK_EVERY == 0 {
            if let Some(s) = vox_ui::setup() {
                vox_ui::ask_setup(s.pos);
            }
        }
    }

    /// The 1.14 container look (`vox_panel`): the grey panel, the title in the container's grey, a tick or a cross box per requirement. The panel is as tall as its wrapped text.
    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        let (width, height) = (self.base.width, self.base.height);
        render_background(ctx, width, height);
        let status = vox_ui::setup();
        let placed = status.as_ref().map(|s| layout(s, &|t, w| ctx.font.split(t, w), &|t| ctx.font.width(t)));
        let panel_h = placed.as_ref().map_or(40, |p| p.0);
        let (px, py) = panel_pos(width, height, panel_h);
        panel(ctx, px, py, PW, panel_h);
        if let Some(b) = self.base.buttons.iter_mut().find(|b| b.id == DONE) {
            b.x = px + DONE_RECT.0;
            b.y = py + DONE_RECT.1;
        }
        match placed {
            None => {
                vp::text(ctx, "Ledger", px + 8, py + 7, vp::TEXT);
                vp::text(ctx, "Loading the Ledger...", px + 8, py + 22, vp::DIM);
            }
            Some((_, items)) => {
                for p in items {
                    let (x, y) = (px + p.x, py + p.y);
                    match p.what {
                        What::Box(ok) => vp::need_box(ctx, x, y, if ok { Box9::Met } else { Box9::Unmet }),
                        What::Inset => vp::inset(ctx, x, y, p.w, p.h),
                        What::Line(t, k) => {
                            let colour = match k {
                                Kind::Title | Kind::Text => vp::TEXT,
                                Kind::Dim => vp::DIM,
                                Kind::Good => vp::GOOD,
                                Kind::Bad => vp::BAD,
                            };
                            vp::text(ctx, &t, x, y, colour);
                        }
                    }
                }
            }
        }
        for b in &self.base.buttons {
            vp::button(ctx, b, mouse_x, mouse_y);
        }
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        if self.base.clicked(ctx, mouse_x, mouse_y, button).contains(&DONE) {
            Action::Close
        } else {
            Action::None
        }
    }

    fn mouse_released(&mut self, _ctx: &mut Ctx, _x: i32, _y: i32, button: i32) {
        self.base.released(button);
    }

    fn removed(&mut self) {
        vox_ui::clear_setup();
    }

    /// The setup screen does not pause the game: the connection must keep running for the server's answers.
    fn pauses_game(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status() -> SetupInfo {
        SetupInfo { pos: [1, 64, 2], inside: true, village: 3, name: "Oakvale".into(), distance: 12, radius: 20, room: ch::setup_room::OK, floor: 52, consul: ch::setup_consul::CLAIMED, free: 0 }
    }

    #[test]
    fn a_ledger_that_meets_everything_shows_three_ticks_and_the_king_claim() {
        let rows = setup_rows(&status());
        assert!(rows.iter().all(|r| r.ok && r.hint.is_empty()));
        assert_eq!(rows[0].value, "Oakvale, 12 blocks from its centre");
        assert_eq!(rows[1].value, "52/40 floor blocks");
        assert!(next_line(&status()).contains("claim it as King"));
    }

    #[test]
    fn a_ledger_outside_every_village_says_why() {
        let s = SetupInfo { inside: false, village: -1, name: String::new(), distance: 83, radius: 20, ..status() };
        let rows = setup_rows(&s);
        assert!(!rows[0].ok && rows[0].value == "The nearest village is 83 blocks away" && rows[0].hint.contains("radius 20"));
        let none = SetupInfo { distance: -1, ..s };
        assert_eq!(setup_rows(&none)[0].value, "There is no village in this world yet");
        // the other rows stand on their own
        assert!(setup_rows(&none)[1].ok);
        assert!(next_line(&none).starts_with("When all three are met"));
    }

    #[test]
    fn the_room_row_shows_the_size_and_what_is_wrong() {
        let small = SetupInfo { room: ch::setup_room::TOO_SMALL, floor: 31, ..status() };
        let r = &setup_rows(&small)[1];
        assert!(!r.ok && r.value == "31/40 floor blocks" && r.hint.contains("bigger"));
        for (code, word) in [(ch::setup_room::OPEN, "closed"), (ch::setup_room::UNKNOWN, "loaded"), (ch::setup_room::NO_SPACE, "free block")] {
            let r = &setup_rows(&SetupInfo { room: code, ..status() })[1];
            assert!(!r.ok && r.value.contains(word), "{r:?}");
        }
    }

    /// A wrap that is never narrower than the real font (6 px a glyph, 4 a space: vanilla's widest).
    fn wide_width(t: &str) -> i32 {
        t.chars().map(|c| if c == ' ' { 4 } else { 6 }).sum()
    }

    fn wide_wrap(text: &str, w: i32) -> Vec<String> {
        let mut lines = Vec::new();
        let mut cur = String::new();
        for word in text.split(' ') {
            let next = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
            if wide_width(&next) > w && !cur.is_empty() {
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

    /// Every status the screen can show (every room, consul and village state).
    fn all_statuses() -> Vec<SetupInfo> {
        let mut v = Vec::new();
        for (inside, distance) in [(true, 12), (false, 83), (false, -1)] {
            for room in [ch::setup_room::OK, ch::setup_room::TOO_SMALL, ch::setup_room::OPEN, ch::setup_room::UNKNOWN, ch::setup_room::NO_SPACE] {
                for consul in [ch::setup_consul::CLAIMED, ch::setup_consul::FREE, ch::setup_consul::NONE] {
                    v.push(SetupInfo { inside, distance, room, consul, free: 2, village: if inside { 3 } else { -1 }, name: if inside { "A Very Long Village Name Indeed".into() } else { String::new() }, ..status() });
                }
            }
        }
        v
    }

    fn overlap(a: &Placed, b: &Placed) -> bool {
        a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
    }

    #[test]
    fn the_setup_screen_wraps_everything_inside_the_panel_without_overlaps() {
        let done = Placed { x: DONE_RECT.0, y: DONE_RECT.1, w: DONE_RECT.2, h: DONE_RECT.3, what: What::Inset };
        for s in all_statuses() {
            let (h, items) = layout(&s, &wide_wrap, &wide_width);
            for p in &items {
                // inside the panel's 3 px bevel (it ends at PW - 3, h - 3)
                assert!(p.x >= 3 && p.y >= 3 && p.x + p.w <= PW - 3 && p.y + p.h <= h - 3, "{p:?} outside the {PW} x {h} panel for {s:?}");
                assert!(!overlap(p, &done), "{p:?} under Done");
            }
            for (i, a) in items.iter().enumerate() {
                for b in &items[i + 1..] {
                    // (the paragraph's lines sit inside its inset on purpose)
                    if matches!(a.what, What::Inset) || matches!(b.what, What::Inset) {
                        continue;
                    }
                    assert!(!overlap(a, b), "{a:?} overlaps {b:?} for {s:?}");
                }
            }
            // it fits a vanilla-default 854 x 480 window at GUI scale 2 (427 x 240)
            assert!(h <= 240, "the panel is {h} tall");
            assert!(panel_pos(427, 240, h).1 + h <= 240);
        }
    }

    #[test]
    fn the_consul_row_tells_how_to_get_one() {
        let free = SetupInfo { consul: ch::setup_consul::FREE, free: 2, ..status() };
        assert_eq!(setup_rows(&free)[2].value, "2 unemployed villagers near, none has claimed it");
        let one = SetupInfo { consul: ch::setup_consul::FREE, free: 1, ..status() };
        assert!(setup_rows(&one)[2].value.starts_with("1 unemployed villager near"));
        let none = SetupInfo { consul: ch::setup_consul::NONE, free: 0, ..status() };
        let r = &setup_rows(&none)[2];
        assert!(!r.ok && r.value == "No unemployed villager near" && r.hint.contains("Breed"));
    }
}
