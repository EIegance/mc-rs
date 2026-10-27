//! "Upgrade to deep & tall world" (WG-UPG): the confirmation with the one-way warning, then the upgrade of a CLOSED world folder
//! (`mc_core::worldgen_upgrade::upgrade_world`: backup first) on a worker thread, then the result. Reached from the Edit World screen
//! with the extension `world_gen` on. Hard-coded English, like the other extension screens.

use crate::gui::{self, Button};
use crate::screen::{render_background, Action, Base, Screen};
use crate::Ctx;
use mc_core::worldgen_upgrade as upg;
use mc_core::worldgen_ext::WorldBounds;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};

enum State {
    Confirm,
    Working(Receiver<Result<upg::UpgradeReport, String>>),
    Done(Vec<String>),
}

pub struct UpgradeWorldScreen {
    base: Base,
    dir: PathBuf,
    state: State,
}

impl UpgradeWorldScreen {
    pub fn new(dir: PathBuf) -> Self {
        Self { base: Base::default(), dir, state: State::Confirm }
    }

    fn start(&mut self) {
        let (tx, rx) = channel();
        let dir = self.dir.clone();
        std::thread::spawn(move || {
            let _ = tx.send(upg::upgrade_world(&dir, &upg::UpgradeOptions::default()));
        });
        self.state = State::Working(rx);
        self.layout_buttons();
    }

    fn layout_buttons(&mut self) {
        let (w, h) = (self.base.width, self.base.height);
        self.base.buttons.clear();
        match &self.state {
            State::Confirm => {
                self.base.buttons.push(Button::sized(0, w / 2 - 155, h - 52, 150, 20, "Back up and upgrade"));
                self.base.buttons.push(Button::sized(1, w / 2 + 5, h - 52, 150, 20, "Cancel"));
            }
            State::Working(_) => {
                let mut b = Button::sized(1, w / 2 - 100, h - 52, 200, 20, "Please wait ...");
                b.active = false;
                self.base.buttons.push(b);
            }
            State::Done(_) => self.base.buttons.push(Button::sized(1, w / 2 - 100, h - 52, 200, 20, "Done")),
        }
    }
}

impl Screen for UpgradeWorldScreen {
    fn init(&mut self, _ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        self.layout_buttons();
    }

    fn tick(&mut self, _ctx: &mut Ctx) {
        let result = match &self.state {
            State::Working(rx) => rx.try_recv().ok(),
            _ => None,
        };
        if let Some(r) = result {
            self.state = State::Done(match r {
                Ok(report) => vec![
                    "The world is a deep & tall world now.".to_string(),
                    format!("It reaches y {} to {}. Existing chunks keep their blocks.", report.bounds.min_y, report.bounds.max_y),
                    format!("Backup ({} files): {}", report.files, report.backup.display()),
                ],
                Err(e) => vec!["The world was not upgraded:".to_string(), e],
            });
            self.layout_buttons();
        }
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        let w = self.base.width;
        render_background(ctx, w, self.base.height);
        gui::draw_centered_string(ctx, "Upgrade to deep & tall world", w / 2, 20, 16777215);
        let (text, color) = match &self.state {
            State::Confirm => (upg::warning(WorldBounds::TALL), 16777215),
            State::Working(_) => ("Making the backup and upgrading the world. This can take a while for a big world.".to_string(), 16777215),
            State::Done(lines) => (lines.join("\n"), 16777215),
        };
        let lines = crate::options_screens::wrap(&ctx.font, &text, (w - 60).clamp(100, 320));
        for (i, line) in lines.iter().enumerate() {
            gui::draw_centered_string(ctx, line, w / 2, 44 + 10 * i as i32, color);
        }
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        for id in self.base.clicked(ctx, mouse_x, mouse_y, button) {
            match (id, &self.state) {
                (0, State::Confirm) => self.start(),
                (1, State::Confirm) | (1, State::Done(_)) => return Action::Back,
                _ => {}
            }
        }
        Action::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_warning_names_the_backup_and_that_it_is_one_way() {
        let t = upg::warning(WorldBounds::TALL);
        assert!(t.contains("cannot be undone") && t.contains("backup") && t.contains("-128..512"), "{t}");
    }
}
