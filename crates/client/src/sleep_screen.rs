//! `SleepingChatScreen`: opens while the player lies in a bed. A bar for the chat line at the bottom (the chat itself is not ported) and
//! "Leave Bed", which sends `PlayerMovementActionPacket(player, 3)`; Escape does the same. The world goes on behind it.

use crate::gui::{self, Button};
use crate::screen::{Action, Base, Screen};
use crate::Ctx;

pub struct SleepScreen {
    base: Base,
}

impl SleepScreen {
    pub fn new() -> Self {
        Self { base: Base::default() }
    }
}

impl Screen for SleepScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        self.base.buttons.push(Button::new(1, width / 2 - 100, height - 40, &ctx.lang.translate("multiplayer.stopSleeping")));
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        // ChatScreen.render: the chat line's bar, the text field ("> " and the cursor), then the buttons
        gui::fill(&mut ctx.tess, 2, self.base.height - 14, self.base.width - 2, self.base.height - 2, i32::MIN);
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        if !self.base.clicked(ctx, mouse_x, mouse_y, button).is_empty() {
            ctx.wake_up = true;
        }
        Action::None
    }

    /// Escape: `stopSleeping()`; other keys would go to the chat field.
    fn key_pressed(&mut self, ctx: &mut Ctx, _chr: char, key: i32) -> Action {
        if key == crate::keys::ESCAPE {
            ctx.wake_up = true;
        }
        Action::None
    }

    /// `shouldPauseGame()`: false.
    fn pauses_game(&self) -> bool {
        false
    }

    fn is_sleep(&self) -> bool {
        true
    }
}
