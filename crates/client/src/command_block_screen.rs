//! `CommandBlockScreen` ("Set Console Command for Block"): the editor a right-click on a command block opens on the client
//! (`CommandBlock.use` runs on the client too and calls `player.openSignEditor(blockEntity)`, which opens this screen for a command
//! block entity). A text field of up to 32767 characters at (width / 2 - 150, 60), the hints for `@p`, `@r` and `@a`, a Done button
//! that is active while the text is not blank and a Cancel button. Done sends `MC|AdvCdm` (the block's x, y and z as ints and the
//! command as `Packet.writeString` writes it) and closes the screen; the server accepts it only from an operator in creative mode
//! on a server that runs command blocks.

use crate::gui::{self, Button};
use crate::player::{NetOut, SharedPlayer};
use crate::screen::{render_background, Action, Base, Screen};
use crate::widgets::TextField;
use crate::Ctx;

/// `String.trim()`: the characters up to the space are cut off both ends.
fn java_trim(s: &str) -> &str {
    s.trim_matches(|c: char| c <= ' ')
}

/// The data of the `MC|AdvCdm` payload (`DataOutputStream`: three ints, then `Packet.writeString(command)`: a short length and the
/// UTF-16 units). None for a command over 32767 units (`writeString` throws "String too big": the packet is not sent).
pub fn payload(x: i32, y: i32, z: i32, command: &str) -> Option<Vec<u8>> {
    let units: Vec<u16> = command.encode_utf16().collect();
    if units.len() > 32767 {
        return None;
    }
    let mut d = Vec::with_capacity(14 + 2 * units.len());
    for v in [x, y, z] {
        d.extend_from_slice(&v.to_be_bytes());
    }
    d.extend_from_slice(&(units.len() as i16).to_be_bytes());
    for u in units {
        d.extend_from_slice(&u.to_be_bytes());
    }
    Some(d)
}

/// `CommandBlockScreen`.
pub struct CommandBlockScreen {
    base: Base,
    player: SharedPlayer,
    pos: (i32, i32, i32),
    /// `executor.getCommand()` when the screen opened.
    command: String,
    input: TextField,
    /// A scene pins the text field's cursor blink (the oracle sets the field's counter after every tick).
    pinned_ticks: Option<i32>,
}

impl CommandBlockScreen {
    pub fn new(player: SharedPlayer, pos: (i32, i32, i32), command: String) -> Self {
        Self { base: Base::default(), player, pos, command, input: TextField::new(0, 0, 0, 0), pinned_ticks: None }
    }

    /// A scene's screen: the blink counter of the text field stays at `ticks`.
    pub fn pin_ticks(&mut self, ticks: i32) {
        self.pinned_ticks = Some(ticks);
        self.input.set_focused_ticks(ticks);
    }

    fn update_done(&mut self) {
        self.base.button(0).active = !java_trim(&self.input.text()).is_empty();
    }

    /// `buttonClicked(button)`.
    fn button_clicked(&mut self, id: i32) -> Action {
        if !self.base.button(id).active {
            return Action::None;
        }
        if id == 0 {
            let (x, y, z) = self.pos;
            // (`var6.printStackTrace()` for a string that is too big: nothing is sent)
            if let Some(data) = payload(x, y, z, &self.input.text()) {
                let mut p = self.player.borrow_mut();
                // (`getNetworkHandler()`: a viewed scene has none)
                if p.net {
                    p.net_out.push(NetOut::Payload { channel: "MC|AdvCdm", data });
                }
            }
        }
        // (Done and Cancel both `openScreen(null)`)
        Action::Close
    }
}

impl Screen for CommandBlockScreen {
    /// `Keyboard.enableRepeatEvents(true)` in `init`.
    fn repeat_events(&self) -> bool {
        true
    }

    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        let t = |k: &str| ctx.lang.translate(k);
        self.base.buttons.push(Button::new(0, width / 2 - 100, height / 4 + 96 + 12, &t("gui.done")));
        self.base.buttons.push(Button::new(1, width / 2 - 100, height / 4 + 120 + 12, &t("gui.cancel")));
        self.input = TextField::new(width / 2 - 150, 60, 300, 20);
        self.input.set_max_length(32767);
        self.input.set_focused(true);
        let command = self.command.clone();
        self.input.set_text(&ctx.font, &command);
        if let Some(n) = self.pinned_ticks {
            self.input.set_focused_ticks(n);
        }
        self.update_done();
    }

    fn tick(&mut self, _ctx: &mut Ctx) {
        if self.pinned_ticks.is_none() {
            self.input.tick();
        }
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        let w = self.base.width;
        render_background(ctx, w, self.base.height);
        let t = |k: &str| ctx.lang.translate(k);
        let (title, command, nearest, random, all) = (t("advMode.setCommand"), t("advMode.command"), t("advMode.nearestPlayer"), t("advMode.randomPlayer"), t("advMode.allPlayers"));
        gui::draw_centered_string(ctx, &title, w / 2, 20, 16777215);
        gui::draw_string(ctx, &command, w / 2 - 150, 47, 10526880);
        gui::draw_string(ctx, &nearest, w / 2 - 150, 97, 10526880);
        gui::draw_string(ctx, &random, w / 2 - 150, 108, 10526880);
        gui::draw_string(ctx, &all, w / 2 - 150, 119, 10526880);
        self.input.render(ctx);
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        // (`super.mouseClicked`: the buttons first, then the text field)
        let mut action = Action::None;
        for id in self.base.clicked(ctx, mouse_x, mouse_y, button) {
            if let Action::None = action {
                action = self.button_clicked(id);
            }
        }
        self.input.mouse_clicked(ctx, mouse_x, mouse_y, button);
        action
    }

    fn key_pressed(&mut self, ctx: &mut Ctx, chr: char, key: i32) -> Action {
        self.input.key_pressed(ctx, chr, key);
        self.update_done();
        if key == crate::keys::RETURN || key == crate::keys::NUMPADENTER {
            self.button_clicked(0)
        } else if key == crate::keys::ESCAPE {
            self.button_clicked(1)
        } else {
            Action::None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_payload_is_three_ints_and_a_string() {
        let d = payload(1, -2, 3, "say hi").unwrap();
        assert_eq!(&d[..12], &[0, 0, 0, 1, 255, 255, 255, 254, 0, 0, 0, 3]);
        assert_eq!(&d[12..14], &[0, 6]);
        assert_eq!(&d[14..16], &[0, b's']);
        assert_eq!(d.len(), 14 + 12);
        // (a unit is two bytes: a character outside the BMP is two units)
        assert_eq!(payload(0, 0, 0, "\u{1F600}").unwrap().len(), 14 + 4);
        assert!(payload(0, 0, 0, &"a".repeat(32768)).is_none());
        assert_eq!(payload(0, 0, 0, &"a".repeat(32767)).unwrap().len(), 14 + 2 * 32767);
    }

    #[test]
    fn java_trim_cuts_the_control_characters_and_spaces() {
        assert_eq!(java_trim("  \t a b\u{1} "), "a b");
        assert_eq!(java_trim(" \u{0} "), "");
        assert_eq!(java_trim("\u{a0}x"), "\u{a0}x");
    }
}
