//! `SignEditScreen` ("Edit sign message:"): the screen the server opens with packet 133 (`handleOpenSignEditor`) when a sign is placed.
//!
//! [`SignSession`] is the screen's state (the sign block entity it edits: its four lines, `currentRow`, the `editable` flag, the
//! block-entity cache `getBlock()` / `getBlockMetadata()` fill) without the drawing; [`SignEditScreen`] draws it (the big sign, rotated
//! like the block, the edited line between `> <` for six ticks of twelve, the Done button) and hands the packet 130 to the connection
//! when it is removed. The game ([`crate::game`]) shares the session: it tells it what the world has at the sign's place and, when the
//! block entity is the world's own (`getBlockEntity` found one), writes the typed lines and the flag into it.
//!
//! Not ported: the command block editor (`openSignEditor` of a command block opens `CommandBlockScreen`; a message screen stands in).

use crate::gui::Button;
use crate::player::{NetOut, SharedPlayer};
use crate::screen::{Action, Base, Screen};
use crate::Ctx;
use mc_jvm::JString;
use render_gl::gl;
use std::cell::RefCell;
use std::rc::Rc;

/// `Keyboard.KEY_UP`, `KEY_DOWN`, `KEY_RETURN`, `KEY_NUMPADENTER`, `KEY_BACK`, `KEY_ESCAPE`.
const KEY_UP: i32 = 200;
const KEY_DOWN: i32 = 208;

/// What `SignEditScreen` edits: a `SignBlockEntity` and the fields of the screen.
pub struct SignSession {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    /// `sign.lines`.
    pub lines: [JString; 4],
    /// `row`: the line the keys write to.
    pub row: i32,
    /// `ticks`: the blinking of the markers.
    pub ticks: i32,
    /// `sign.isEditable()`: the screen clears it on `init` and sets it again when it is removed.
    pub editable: bool,
    /// The block entity is the world's own (it was there when the packet came): the game copies `lines` and `editable` into it.
    /// Otherwise it is a new one that only the screen knows (`new SignBlockEntity()` with the world set).
    pub world_backed: bool,
    /// What the world has at the place now (id, metadata); the game refreshes it every frame.
    pub live: (i32, i32),
    /// `BlockEntity.block` (cached once it is not null) and `BlockEntity.metadata` (cached once read; -1: not read yet) of a block
    /// entity the world does not know (it never clears them).
    cached_block: Option<i32>,
    cached_meta: i32,
    /// `markDirty` was called (Done): the game does what it does to the world (the comparators around).
    pub mark_dirty: bool,
    /// The screen was removed (the packet is out): the game lets go of the session.
    pub closed: bool,
    /// A scene pins `ticks` (the oracle sets the screen's field after every tick): the screen does not count.
    pub pinned: bool,
}

pub type Shared = Rc<RefCell<SignSession>>;

impl SignSession {
    pub fn new(x: i32, y: i32, z: i32, lines: [JString; 4], world_backed: bool) -> Self {
        Self { x, y, z, lines, row: 0, ticks: 0, editable: true, world_backed, live: (0, 0), cached_block: None, cached_meta: -1, mark_dirty: false, closed: false, pinned: false }
    }

    /// `sign.getBlock()` as an id (0: null): a block entity of the world sees the world's block, a new one keeps the first block it
    /// found.
    pub fn block(&mut self) -> i32 {
        if self.world_backed {
            return self.live.0;
        }
        if self.cached_block.is_none() && self.live.0 != 0 && mc_core::block::by_id(self.live.0).is_some() {
            self.cached_block = Some(self.live.0);
        }
        self.cached_block.unwrap_or(0)
    }

    /// `sign.getBlockMetadata()`.
    pub fn meta(&mut self) -> i32 {
        if self.world_backed {
            return self.live.1;
        }
        if self.cached_meta == -1 {
            self.cached_meta = self.live.1;
        }
        self.cached_meta
    }

    /// `SignEditScreen.init`: `sign.setEditable(false)`.
    pub fn init(&mut self) {
        self.editable = false;
    }

    /// `SignEditScreen.tick`.
    pub fn tick(&mut self) {
        if self.pinned {
            return;
        }
        self.ticks += 1;
    }

    /// `SignEditScreen.keyPressed(chr, key)`; true when the Done button was pressed (Escape).
    pub fn key_pressed(&mut self, chr: char, key: i32) -> bool {
        if key == KEY_UP {
            self.row = self.row.wrapping_sub(1) & 3;
        }
        if key == KEY_DOWN || key == crate::keys::RETURN || key == crate::keys::NUMPADENTER {
            self.row = self.row.wrapping_add(1) & 3;
        }
        let line = &mut self.lines[self.row as usize];
        if key == crate::keys::BACK && !line.is_empty() {
            // (`substring(0, length() - 1)`: a UTF-16 unit)
            let mut u = line.units().to_vec();
            u.pop();
            *line = JString(u);
        }
        if valid_character(chr) && line.len() < 15 {
            let mut u = line.units().to_vec();
            u.push(chr as u32 as u16);
            *line = JString(u);
        }
        key == crate::keys::ESCAPE
    }

    /// `buttonClicked(doneButton)`: `sign.markDirty()` and `openScreen(null)`.
    pub fn done(&mut self) {
        self.mark_dirty = true;
    }

    /// `SignEditScreen.removed`: the packet 130 with the lines; `sign.setEditable(true)`.
    pub fn removed(&mut self) -> NetOut {
        self.editable = true;
        self.closed = true;
        NetOut::SignUpdate { x: self.x, y: self.y, z: self.z, lines: self.lines.clone() }
    }

    /// `SignBlockEntity.currentRow` while the screen draws the sign: the row for the first six ticks of every twelve.
    pub fn current_row(&self) -> i32 {
        if self.ticks / 6 % 2 == 0 {
            self.row
        } else {
            -1
        }
    }
}

/// `VALID_CHARACTERS.indexOf(chr) >= 0` (`SharedConstants.VALID_CHAT_CHARACTERS`, the characters of font.txt): a character outside the
/// BMP is two UTF-16 units and never one of them.
pub fn valid_character(chr: char) -> bool {
    u16::try_from(chr as u32).is_ok_and(mc_core::world::signs::is_valid_chat_character)
}

/// The screen's pose of the sign (`SignEditScreen.render`): the turn about the vertical axis, in degrees. The translation after it is
/// `(0, -1.0625, 0)` in both cases.
pub fn screen_yaw(block: i32, meta: i32) -> f32 {
    crate::block_entity_render::sign_yaw(block, meta)
}

/// `SignEditScreen`.
pub struct SignEditScreen {
    s: Shared,
    player: SharedPlayer,
    base: Base,
}

impl SignEditScreen {
    pub fn new(s: Shared, player: SharedPlayer) -> Self {
        Self { s, player, base: Base::default() }
    }

    /// `buttonClicked(button)` with the Done button.
    fn button_clicked(&mut self, id: i32, active: bool) -> Action {
        if active && id == 0 {
            self.s.borrow_mut().done();
            return Action::Close;
        }
        Action::None
    }
}

impl Screen for SignEditScreen {
    fn init(&mut self, _ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        self.base.buttons.push(Button::new(0, width / 2 - 100, height / 4 + 120, "Done"));
        self.s.borrow_mut().init();
    }

    fn tick(&mut self, _ctx: &mut Ctx) {
        self.s.borrow_mut().tick();
    }

    fn removed(&mut self) {
        let out = self.s.borrow_mut().removed();
        let mut p = self.player.borrow_mut();
        // (`var1 != null`: the network handler; a viewed scene has none)
        if p.net {
            p.net_out.push(out);
        }
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        crate::screen::render_background(ctx, self.base.width, self.base.height);
        crate::gui::draw_centered_string(ctx, "Edit sign message:", self.base.width / 2, 40, 16777215);
        let (block, meta, row, lines) = {
            let mut s = self.s.borrow_mut();
            let block = s.block();
            let meta = s.meta();
            (block, meta, s.current_row(), s.lines.clone())
        };
        unsafe {
            gl::PushMatrix();
            gl::Translatef((self.base.width / 2) as f32, 0.0, 50.0);
            let var4 = 93.75f32;
            gl::Scalef(-var4, -var4, -var4);
            gl::Rotatef(180.0, 0.0, 1.0, 0.0);
            gl::Rotatef(screen_yaw(block, meta), 0.0, 1.0, 0.0);
            gl::Translatef(0.0, -1.0625, 0.0);
        }
        crate::block_entity_render::render_sign_model(ctx, block, meta, &lines, row, (-0.5, -0.75, -0.5));
        unsafe { gl::PopMatrix() };
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        let ids = self.base.clicked(ctx, mouse_x, mouse_y, button);
        let mut action = Action::None;
        for id in ids {
            if let Action::None = action {
                action = self.button_clicked(id, true);
            }
        }
        action
    }

    fn key_pressed(&mut self, _ctx: &mut Ctx, chr: char, key: i32) -> Action {
        let done = self.s.borrow_mut().key_pressed(chr, key);
        if done {
            // (the Done button is active)
            return self.button_clicked(0, true);
        }
        Action::None
    }

    /// `Keyboard.enableRepeatEvents(true)` in `init`.
    fn repeat_events(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_net::{Out, Packet};

    fn session() -> SignSession {
        SignSession::new(3, 70, -5, std::array::from_fn(|_| JString::new()), false)
    }

    fn type_text(s: &mut SignSession, text: &str) {
        for c in text.chars() {
            s.key_pressed(c, 0);
        }
    }

    fn line(s: &SignSession, i: usize) -> String {
        s.lines[i].to_string()
    }

    #[test]
    fn typing_writes_the_current_row_up_to_fifteen_characters() {
        let mut s = session();
        type_text(&mut s, "Hello World 1234567");
        assert_eq!(line(&s, 0), "Hello World 123");
        assert_eq!(s.lines[0].len(), 15);
        // the characters of the font file only: a section sign, a control character, a character outside the BMP and 0 are not typed
        let mut s = session();
        type_text(&mut s, "a\u{a7}b\u{1}c\u{1F600}d");
        assert_eq!(line(&s, 0), "abcd");
        s.key_pressed('\0', 200);
        assert_eq!(line(&s, 3), "");
        // (accented letters of font.txt are)
        let mut s = session();
        type_text(&mut s, "\u{e9}\u{fc} \u{2302}");
        assert_eq!(line(&s, 0), "\u{e9}\u{fc} \u{2302}");
    }

    #[test]
    fn up_down_and_enter_move_the_row_modulo_four_and_the_key_acts_on_the_new_row() {
        let mut s = session();
        // up from row 0 wraps to 3 (`row - 1 & 3`)
        s.key_pressed('\0', KEY_UP);
        assert_eq!(s.row, 3);
        s.key_pressed('\0', KEY_DOWN);
        assert_eq!(s.row, 0);
        s.key_pressed('\r', crate::keys::RETURN);
        assert_eq!(s.row, 1);
        s.key_pressed('\r', crate::keys::NUMPADENTER);
        assert_eq!(s.row, 2);
        // a key that moves and types (not possible on a real keyboard, but the code is a chain of ifs): the new row gets the character
        s.key_pressed('x', KEY_DOWN);
        assert_eq!(s.row, 3);
        assert_eq!(line(&s, 3), "x");
        assert_eq!(line(&s, 2), "");
        s.key_pressed('y', KEY_UP);
        assert_eq!((s.row, line(&s, 2).as_str()), (2, "y"));
    }

    #[test]
    fn backspace_cuts_the_last_unit_and_does_nothing_on_an_empty_line() {
        let mut s = session();
        type_text(&mut s, "abc");
        s.key_pressed('\u{8}', crate::keys::BACK);
        assert_eq!(line(&s, 0), "ab");
        s.key_pressed('\0', crate::keys::BACK);
        s.key_pressed('\0', crate::keys::BACK);
        s.key_pressed('\0', crate::keys::BACK);
        assert_eq!(line(&s, 0), "");
        assert_eq!(s.row, 0);
    }

    #[test]
    fn a_full_line_still_takes_backspace_and_then_a_character() {
        let mut s = session();
        type_text(&mut s, "123456789012345");
        s.key_pressed('x', 0);
        assert_eq!(line(&s, 0), "123456789012345");
        s.key_pressed('z', crate::keys::BACK);
        // (backspace first, then the character fits: both ifs ran)
        assert_eq!(line(&s, 0), "12345678901234z");
    }

    #[test]
    fn escape_is_the_done_button_and_the_markers_blink_six_ticks_of_twelve() {
        let mut s = session();
        assert!(!s.key_pressed('a', 0));
        assert!(s.key_pressed('\0', crate::keys::ESCAPE));
        s.row = 2;
        let mut seen = Vec::new();
        for _ in 0..13 {
            seen.push(s.current_row());
            s.tick();
        }
        assert_eq!(seen, [2, 2, 2, 2, 2, 2, -1, -1, -1, -1, -1, -1, 2]);
    }

    #[test]
    fn a_scene_can_pin_the_tick_count() {
        let mut s = session();
        s.ticks = 6;
        s.pinned = true;
        s.tick();
        assert_eq!((s.ticks, s.current_row()), (6, -1));
    }

    #[test]
    fn init_makes_the_sign_not_editable_and_removing_sends_packet_130_with_the_lines() {
        let mut s = session();
        assert!(s.editable);
        s.init();
        assert!(!s.editable);
        type_text(&mut s, "Hi");
        s.key_pressed('\0', KEY_DOWN);
        type_text(&mut s, "\u{e9}t\u{e9}");
        s.done();
        assert!(s.mark_dirty);
        let out = s.removed();
        assert!(s.editable && s.closed);
        let NetOut::SignUpdate { x, y, z, lines } = out else { panic!("{out:?}") };
        let pk = mc_net::packets::SignUpdate { x, y, z, lines: Some(lines.to_vec()) };
        let mut w = Out::new();
        pk.write(&mut w).unwrap();
        assert_eq!(pk.id(), 130);
        let bytes = w.buf.clone();
        let mut want = Vec::new();
        want.extend_from_slice(&3i32.to_be_bytes());
        want.extend_from_slice(&70i16.to_be_bytes());
        want.extend_from_slice(&(-5i32).to_be_bytes());
        for l in ["Hi", "\u{e9}t\u{e9}", "", ""] {
            let u: Vec<u16> = l.encode_utf16().collect();
            want.extend_from_slice(&(u.len() as i16).to_be_bytes());
            for c in u {
                want.extend_from_slice(&c.to_be_bytes());
            }
        }
        assert_eq!(bytes, want);
    }

    #[test]
    fn a_new_block_entity_keeps_the_first_metadata_it_read_and_the_first_block_that_was_not_air() {
        let mut s = session();
        // the packet came before the block change: air, metadata 0 (read, so cached)
        assert_eq!(s.block(), 0);
        assert_eq!(s.meta(), 0);
        // the standing sign (block 63, metadata 7) appears: the block is found at last, the metadata stays 0
        s.live = (63, 7);
        assert_eq!(s.block(), 63);
        assert_eq!(s.meta(), 0);
        // and the block stays even if the world changes again
        s.live = (68, 3);
        assert_eq!(s.block(), 63);
        // a block entity of the world sees the world
        let mut w = SignSession::new(0, 0, 0, std::array::from_fn(|_| JString::new()), true);
        w.live = (68, 3);
        assert_eq!((w.block(), w.meta()), (68, 3));
        w.live = (63, 12);
        assert_eq!((w.block(), w.meta()), (63, 12));
    }

    #[test]
    fn the_sign_is_turned_like_the_block_in_the_screen_and_in_the_world() {
        // standing: metadata * 360 / 16.0F (an int product, then a float division)
        assert_eq!(screen_yaw(63, 0), 0.0);
        assert_eq!(screen_yaw(63, 1), 22.5);
        assert_eq!(screen_yaw(63, 4), 90.0);
        assert_eq!(screen_yaw(63, 15), 337.5);
        // wall (any other block, even air): 2 -> 180, 4 -> 90, 5 -> -90, 3 -> 0
        assert_eq!(screen_yaw(68, 2), 180.0);
        assert_eq!(screen_yaw(68, 3), 0.0);
        assert_eq!(screen_yaw(68, 4), 90.0);
        assert_eq!(screen_yaw(68, 5), -90.0);
        assert_eq!(screen_yaw(0, 4), 90.0);
        assert_eq!(screen_yaw(0, 6), 0.0);
    }

    #[test]
    fn the_screen_hands_the_packet_to_a_server_player_only() {
        let player: SharedPlayer = Rc::new(RefCell::new(crate::player::SandboxPlayer::new()));
        let s: Shared = Rc::new(RefCell::new(session()));
        let mut screen = SignEditScreen::new(s.clone(), player.clone());
        s.borrow_mut().key_pressed('q', 0);
        screen.removed();
        assert!(player.borrow().net_out.is_empty(), "a viewed scene has no connection");
        player.borrow_mut().net = true;
        screen.removed();
        assert!(matches!(player.borrow().net_out.as_slice(), [NetOut::SignUpdate { x: 3, y: 70, z: -5, .. }]));
    }
}
