//! `DeathScreen` ("You died!"): opens when the player's health is 0 and no other screen is up. The red gradient over the
//! world, the title scaled by 2, the score line, and "Respawn" / "Title screen" buttons that switch on after 20 ticks.

use crate::gui::{self, Button};
use crate::screen::{Action, Base, Screen};
use crate::Ctx;
use render_gl::gl;

/// What a click on a button of the death screen does (`DeathScreen.buttonClicked`).
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Click {
    /// Button 1: `respawn()` then `openScreen(null)`. In a hardcore game too, where the button reads "Delete World" (or "Leave Server"): the
    /// click is the same `ClientStatusPacket(1)`, and the SERVER ends the game (`handleClientStatus`: the owner of an integrated world is
    /// disconnected and the world deleted, anyone else banned and disconnected).
    Respawn,
    /// Button 2: the title screen.
    TitleScreen,
    None,
}

pub(crate) fn click_outcome(id: i32) -> Click {
    match id {
        1 => Click::Respawn,
        2 => Click::TitleScreen,
        _ => Click::None,
    }
}

pub struct DeathScreen {
    base: Base,
    score: i32,
    hardcore: bool,
    /// `minecraft.isIntegratedServerRunning()`: the hardcore button deletes the world, else it leaves the server.
    integrated: bool,
    ticks_since_death: i32,
}

impl DeathScreen {
    pub fn new(score: i32, hardcore: bool, integrated: bool) -> Self {
        Self { base: Base::default(), score, hardcore, integrated, ticks_since_death: 0 }
    }
}

impl Screen for DeathScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        let t = |k: &str| ctx.lang.translate(k);
        let (w2, h4) = (width / 2, height / 4);
        if self.hardcore {
            let label = if self.integrated { "deathScreen.deleteWorld" } else { "deathScreen.leaveServer" };
            self.base.buttons.push(Button::new(1, w2 - 100, h4 + 96, &t(label)));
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
        // `MC_AUTO_RESPAWN=1` (test runs, not vanilla): Respawn is pressed by script 5 ticks after the buttons
        // come on (screenshots, the soak)
        if self.ticks_since_death == 25 && std::env::var("MC_AUTO_RESPAWN").is_ok() {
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
            match click_outcome(id) {
                // `player.respawn()` (ClientStatus 1, sent by the game on this tick), then `openScreen(null)`
                Click::Respawn => {
                    ctx.respawn = true;
                    return Action::ResumeGame;
                }
                // `world.disconnect()`, `setWorld(null)`, the title screen
                Click::TitleScreen => return Action::QuitWorld,
                Click::None => {}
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

    fn is_death(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first click on Respawn is the one that respawns: `ctx.respawn` (ClientStatus 1, sent once by the game's tick, which takes
    /// the flag) and `ResumeGame` (the screen closes on that click). The second click cannot happen: the screen is gone.
    #[test]
    fn respawn_is_the_outcome_of_button_one_in_a_normal_game() {
        assert_eq!(click_outcome(1), Click::Respawn);
    }

    #[test]
    fn button_one_respawns_whatever_its_label_and_button_two_quits() {
        // (hardcore: the label says "Delete World" / "Leave Server", the click is the same respawn request: the server does the rest)
        assert_eq!(click_outcome(1), Click::Respawn);
        assert_eq!(click_outcome(2), Click::TitleScreen);
        assert_eq!(click_outcome(3), Click::None);
    }

    #[test]
    fn the_death_screen_is_a_death_screen_and_pauses_nothing() {
        let s = DeathScreen::new(7, false, true);
        assert!(s.is_death());
        assert!(!s.pauses_game());
    }
}
