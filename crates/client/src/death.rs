//! `DeathScreen` ("You died!"): opens when the player's health is 0 and no other screen is up. The red gradient over the
//! world, the title scaled by 2, the score line, and "Respawn" / "Title screen" buttons that switch on after 20 ticks.

use crate::gui::{self, Button};
use crate::screen::{Action, Base, MessageScreen, Screen};
use crate::Ctx;
use render_gl::gl;

pub struct DeathScreen {
    base: Base,
    score: i32,
    hardcore: bool,
    ticks_since_death: i32,
}

impl DeathScreen {
    pub fn new(score: i32, hardcore: bool) -> Self {
        Self { base: Base::default(), score, hardcore, ticks_since_death: 0 }
    }
}

impl Screen for DeathScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        let t = |k: &str| ctx.lang.translate(k);
        let (w2, h4) = (width / 2, height / 4);
        if self.hardcore {
            // an integrated server: the world is deleted
            self.base.buttons.push(Button::new(1, w2 - 100, h4 + 96, &t("deathScreen.deleteWorld")));
        } else {
            self.base.buttons.push(Button::new(1, w2 - 100, h4 + 72, &t("deathScreen.respawn")));
            self.base.buttons.push(Button::new(2, w2 - 100, h4 + 96, &t("deathScreen.titleScreen")));
        }
        for b in self.base.buttons.iter_mut() {
            b.active = self.ticks_since_death >= 20;
        }
    }

    fn tick(&mut self, ctx: &mut Ctx) {
        self.ticks_since_death += 1;
        // `MC_SANDBOX_RESPAWN=1` / `MC_AUTO_RESPAWN=1` (test runs, not vanilla): Respawn is pressed by script 5 ticks after the buttons
        // come on (screenshots, the soak)
        if self.ticks_since_death == 25 && (std::env::var("MC_SANDBOX_RESPAWN").is_ok() || std::env::var("MC_AUTO_RESPAWN").is_ok()) {
            ctx.respawn = true;
            ctx.pending = Some(Action::ResumeGame);
        }
        if self.ticks_since_death == 20 {
            for b in self.base.buttons.iter_mut() {
                b.active = true;
            }
        }
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        let (width, _height) = (self.base.width, self.base.height);
        gui::fill_gradient(&mut ctx.tess, 0.0, 0, 0, width, self.base.height, 1615855616, -1602211792);
        unsafe {
            gl::PushMatrix();
            gl::Scalef(2.0, 2.0, 2.0);
        }
        let title = ctx.lang.translate(if self.hardcore { "deathScreen.title.hardcore" } else { "deathScreen.title" });
        gui::draw_centered_string(ctx, &title, width / 2 / 2, 30, 16777215);
        unsafe { gl::PopMatrix() };
        if self.hardcore {
            let info = ctx.lang.translate("deathScreen.hardcoreInfo");
            gui::draw_centered_string(ctx, &info, width / 2, 144, 16777215);
        }
        let score = format!("{}: \u{a7}e{}", ctx.lang.translate("deathScreen.score"), self.score);
        gui::draw_centered_string(ctx, &score, width / 2, 100, 16777215);
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        for id in self.base.clicked(ctx, mouse_x, mouse_y, button) {
            match (id, self.hardcore) {
                // `player.respawn()` (ClientStatus 1), then `openScreen(null)`
                (1, false) => {
                    ctx.respawn = true;
                    return Action::ResumeGame;
                }
                (1, true) => return Action::Open(Box::new(MessageScreen::not_ported(ctx, "deathScreen.deleteWorld", "Delete world"))),
                // `world.disconnect()`, `setWorld(null)`, the title screen
                (2, _) => return Action::QuitWorld,
                _ => {}
            }
        }
        Action::None
    }

    /// `keyPressed` does nothing: Escape does not close the screen.
    fn key_pressed(&mut self, _ctx: &mut Ctx, _chr: char, _key: i32) -> Action {
        Action::None
    }

    /// `shouldPauseGame()`: the world goes on.
    fn pauses_game(&self) -> bool {
        false
    }
}
