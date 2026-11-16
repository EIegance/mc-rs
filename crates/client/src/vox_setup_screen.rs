//! VOX: the Ledger setup screen (`docs/extensions/villagers/PLAN.md` section 6, user 2026-11-15): what right-clicking a Ledger that belongs to no village yet opens.
//! Each requirement of a claim has a tick or a cross and the current value: inside a village, the room's floor size (n/40), and a Consul (an unemployed villager that
//! has claimed the Ledger); a last paragraph says what happens next. The screen asks the server for a fresh status about once a second while it is open (`MCRS|Vox`
//! SetupAsk / SetupStatus), and the Ledger screen takes its place the moment the Ledger is set up. Drawn like the 1.14 trading screen (`vox_panel`): the grey container panel, the container's text
//! colours and the same tick and cross boxes. The game keeps running behind it.

use crate::gui::Button;
use crate::screen::{render_background, Action, Base, Screen};
use crate::vox_panel::{self as vp, panel, Box9, Frame, PH, PW, TAB_UP};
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
        ch::setup_room::TOO_SMALL => SetupRow { ok: false, title: "Room size", value: format!("{floor}/{ROOM_MIN} floor blocks"), hint: format!("Make the room around the Ledger bigger: {ROOM_MIN} floor blocks.") },
        ch::setup_room::OPEN => SetupRow { ok: false, title: "Room size", value: format!("Not in a closed room (0/{ROOM_MIN})"), hint: "Close the room with walls and a roof.".into() },
        ch::setup_room::UNKNOWN => SetupRow { ok: false, title: "Room size", value: "Part of the room is not loaded".into(), hint: "Stay near the Ledger until the room has loaded.".into() },
        _ => SetupRow { ok: false, title: "Room size", value: "No free block beside the Ledger".into(), hint: "Leave a free block next to the Ledger to stand in.".into() },
    };
    let consul = match s.consul {
        ch::setup_consul::CLAIMED => SetupRow { ok: true, title: "A Consul", value: "An unemployed villager has claimed the Ledger".into(), hint: String::new() },
        ch::setup_consul::FREE => SetupRow {
            ok: false,
            title: "A Consul",
            value: format!("{} unemployed villager{} near, none has claimed it yet", s.free, if s.free == 1 { "" } else { "s" }),
            hint: "One claims the Ledger once the village and the room are right.".into(),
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
        let f = Frame::centered(width, height);
        self.base.buttons.push(Button::sized(DONE, f.x + PW - 48, f.y + 5, 42, 14, &ctx.lang.translate("gui.done")));
    }

    fn tick(&mut self, _ctx: &mut Ctx) {
        self.ticks += 1;
        if self.ticks % ASK_EVERY == 0 {
            if let Some(s) = vox_ui::setup() {
                vox_ui::ask_setup(s.pos);
            }
        }
    }

    /// The 1.14 container look (`vox_panel`): the grey panel, the title in the container's grey, a tick or a cross box per requirement.
    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        let (width, height) = (self.base.width, self.base.height);
        render_background(ctx, width, height);
        let f = Frame::centered(width, height);
        // (no tabs on this screen: the panel starts where the tab row would)
        let top = f.y - TAB_UP / 2;
        panel(ctx, f.x, top, PW, PH + TAB_UP / 2 - 8);
        vp::text(ctx, "Ledger", f.x + 8, top + 7, vp::TEXT);
        let Some(s) = vox_ui::setup() else {
            vp::text(ctx, "Loading the Ledger...", f.x + 8, top + 30, vp::DIM);
            for b in &self.base.buttons {
                vp::button(ctx, b, mouse_x, mouse_y);
            }
            return;
        };
        let left = f.x + 10;
        let text_w = PW - 20 - 14;
        vp::text(ctx, "This Ledger does not belong to a village yet", left, top + 22, vp::DIM);
        let mut y = top + 38;
        for r in setup_rows(&s) {
            vp::need_box(ctx, left, y, if r.ok { Box9::Met } else { Box9::Unmet });
            vp::text(ctx, r.title, left + 14, y + 1, vp::TEXT);
            y += 11;
            vp::text(ctx, &vp::fit(&ctx.font, &r.value, text_w), left + 14, y, if r.ok { vp::GOOD } else { vp::BAD });
            y += 10;
            if !r.hint.is_empty() {
                vp::text(ctx, &vp::fit(&ctx.font, &r.hint, text_w), left + 14, y, vp::DIM);
                y += 10;
            }
            y += 6;
        }
        // what happens next: an inset like a list, the text wrapped to its width
        y += 2;
        vp::text(ctx, "What happens next", left, y, vp::TEXT);
        y += 11;
        let lines = crate::container_screens::trade_vox::wrap(ctx, next_line(&s), PW - 28);
        vp::inset(ctx, left - 2, y - 2, PW - 16, 4 + lines.len() as i32 * 10);
        for l in lines {
            vp::text(ctx, &l, left + 2, y + 1, vp::TEXT);
            y += 10;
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

    #[test]
    fn the_consul_row_tells_how_to_get_one() {
        let free = SetupInfo { consul: ch::setup_consul::FREE, free: 2, ..status() };
        assert_eq!(setup_rows(&free)[2].value, "2 unemployed villagers near, none has claimed it yet");
        let one = SetupInfo { consul: ch::setup_consul::FREE, free: 1, ..status() };
        assert!(setup_rows(&one)[2].value.starts_with("1 unemployed villager near"));
        let none = SetupInfo { consul: ch::setup_consul::NONE, free: 0, ..status() };
        let r = &setup_rows(&none)[2];
        assert!(!r.ok && r.value == "No unemployed villager near" && r.hint.contains("Breed"));
    }
}
