//! VOX: the Ledger setup screen (`docs/extensions/villagers/PLAN.md` section 6, user 2026-11-15): what right-clicking a Ledger that belongs to no village yet opens.
//! Each requirement of a claim has a tick or a cross and the current value: inside a village, the room's floor size (n/40), and a Consul (an unemployed villager that
//! has claimed the Ledger); a last paragraph says what happens next. The screen asks the server for a fresh status about once a second while it is open (`MCRS|Vox`
//! SetupAsk / SetupStatus), and the Ledger screen takes its place the moment the Ledger is set up. Drawn like the Ledger screen: the dirt background, the game's
//! font and the same small tick boxes. The game keeps running behind it.

use crate::gui::{self, Button};
use crate::screen::{render_background, Action, Base, Screen};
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

/// The text cut to `width` pixels.
fn cut(ctx: &Ctx, text: &str, width: i32) -> String {
    if ctx.font.width(text) <= width {
        text.to_string()
    } else {
        ctx.font.trim(text, width, false)
    }
}

impl Screen for VoxSetupScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        self.base.buttons.clear();
        self.base.buttons.push(Button::sized(DONE, width / 2 - 100, height - 26, 200, 20, &ctx.lang.translate("gui.done")));
    }

    fn tick(&mut self, _ctx: &mut Ctx) {
        self.ticks += 1;
        if self.ticks % ASK_EVERY == 0 {
            if let Some(s) = vox_ui::setup() {
                vox_ui::ask_setup(s.pos);
            }
        }
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        let (width, height) = (self.base.width, self.base.height);
        let cx = width / 2;
        render_background(ctx, width, height);
        gui::draw_centered_string(ctx, "Ledger", cx, 12, 0xFFFFFF);
        let Some(s) = vox_ui::setup() else {
            gui::draw_centered_string(ctx, "Loading the Ledger...", cx, height / 2, 0xFFFFFF);
            self.base.render_buttons(ctx, mouse_x, mouse_y);
            return;
        };
        gui::draw_centered_string(ctx, "This Ledger does not belong to a village yet", cx, 26, 0xA0A0A0);
        let left = (cx - 150).max(8);
        let text_w = (width - 2 * left - 14).max(60);
        let mut y = 48;
        for r in setup_rows(&s) {
            crate::vox_ledger_screen::mark(ctx, left, y + 1, r.ok);
            gui::draw_string(ctx, r.title, left + 14, y, 0xFFFFFF);
            y += 12;
            gui::draw_string(ctx, &cut(ctx, &r.value, text_w), left + 14, y, if r.ok { 0x55FF55 } else { 0xFF5555 });
            y += 11;
            if !r.hint.is_empty() {
                gui::draw_string(ctx, &cut(ctx, &r.hint, text_w), left + 14, y, 0xA0A0A0);
                y += 11;
            }
            y += 9;
        }
        // what happens next (wrapped to the width)
        gui::draw_string(ctx, "What happens next", left, y, 0xFFFF55);
        y += 12;
        let mut line = String::new();
        for word in next_line(&s).split(' ') {
            let try_line = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if ctx.font.width(&try_line) > text_w + 14 && !line.is_empty() {
                gui::draw_string(ctx, &line, left, y, 0xA0A0A0);
                y += 11;
                line = word.to_string();
            } else {
                line = try_line;
            }
        }
        if !line.is_empty() {
            gui::draw_string(ctx, &line, left, y, 0xA0A0A0);
        }
        self.base.render_buttons(ctx, mouse_x, mouse_y);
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
