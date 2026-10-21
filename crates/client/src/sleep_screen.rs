//! `SleepingChatScreen extends ChatScreen`: opens while the player lies in a bed. The chat line is a full `ChatScreen` (P7-8: typing,
//! Tab, the history keys all work); Enter sends the line and clears the field but keeps the screen open; "Leave Bed" (button or
//! Escape) sends `PlayerMovementActionPacket(player, 3)`. The world goes on behind it.

use crate::chat::ChatScreen;
use crate::gui::Button;
use crate::screen::{Action, Base, Screen};
use crate::Ctx;

pub struct SleepScreen {
    base: Base,
    chat: ChatScreen,
}

impl SleepScreen {
    pub fn new(ctx: &Ctx) -> Self {
        Self { base: Base::default(), chat: ChatScreen::new(ctx, "") }
    }
}

impl Screen for SleepScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        // super.init() (the chat's field and focus), then the button
        self.chat.init(ctx, width, height);
        self.base.set_size(width, height);
        self.base.buttons.push(Button::new(1, width / 2 - 100, height - 40, &ctx.lang.translate("multiplayer.stopSleeping")));
    }

    fn tick(&mut self, ctx: &mut Ctx) {
        self.chat.tick(ctx);
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, delta: f32) {
        // ChatScreen.render: the chat line's bar and the text field, then the buttons
        self.chat.render(ctx, mouse_x, mouse_y, delta);
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        if !self.base.clicked(ctx, mouse_x, mouse_y, button).is_empty() {
            ctx.wake_up = true;
            return Action::None;
        }
        self.chat.mouse_clicked(ctx, mouse_x, mouse_y, button)
    }

    /// `SleepingChatScreen.keyPressed`: Escape stops sleeping, Enter sends the line (the screen stays open), the rest is the chat's.
    fn key_pressed(&mut self, ctx: &mut Ctx, chr: char, key: i32) -> Action {
        if key == crate::keys::ESCAPE {
            ctx.wake_up = true;
            return Action::None;
        }
        if key == 28 || key == 156 {
            self.chat.send_line_and_clear(ctx);
            return Action::None;
        }
        self.chat.key_pressed(ctx, chr, key)
    }

    fn repeat_events(&self) -> bool {
        self.chat.repeat_events()
    }

    fn removed(&mut self) {
        self.chat.removed();
    }

    /// `shouldPauseGame()`: false.
    fn pauses_game(&self) -> bool {
        false
    }

    fn is_sleep(&self) -> bool {
        true
    }
}
