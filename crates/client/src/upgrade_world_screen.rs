//! "Upgrade to deep & tall world" (WG-UPG) and "Enable custom world gen" (WG-QUICK, the same world height): the confirmation with the warning,
//! then the change of a CLOSED world folder (`mc_core::worldgen_upgrade::upgrade_world` / `enable_worldgen`: backup first) on a worker thread,
//! then the result. Reached from the Edit World screen with the extension `world_gen` on. Hard-coded English, like the other extension screens.

use crate::gui::{self, Button};
use crate::screen::{render_background, Action, Base, Screen};
use crate::Ctx;
use mc_core::worldgen_upgrade as upg;
use mc_core::worldgen_ext::WorldBounds;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};

/// Which change the screen makes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// The one-way upgrade to -128..512.
    Tall,
    /// Custom world gen at the world's own height.
    Enable,
}

enum State {
    Confirm,
    Working(Receiver<Result<Vec<String>, String>>),
    Done(Vec<String>),
}

pub struct UpgradeWorldScreen {
    base: Base,
    dir: PathBuf,
    mode: Mode,
    state: State,
}

impl UpgradeWorldScreen {
    pub fn new(dir: PathBuf) -> Self {
        Self::with_mode(dir, Mode::Tall)
    }

    pub fn with_mode(dir: PathBuf, mode: Mode) -> Self {
        Self { base: Base::default(), dir, mode, state: State::Confirm }
    }

    fn start(&mut self) {
        let (tx, rx) = channel();
        let dir = self.dir.clone();
        let mode = self.mode;
        std::thread::spawn(move || {
            let _ = tx.send(run(&dir, mode));
        });
        self.state = State::Working(rx);
        self.layout_buttons();
    }

    fn title(&self) -> &'static str {
        match self.mode {
            Mode::Tall => "Upgrade to deep & tall world",
            Mode::Enable => "Enable custom world gen",
        }
    }

    fn layout_buttons(&mut self) {
        let (w, h) = (self.base.width, self.base.height);
        self.base.buttons.clear();
        match &self.state {
            State::Confirm => {
                self.base.buttons.push(Button::sized(0, w / 2 - 155, h - 52, 150, 20, if self.mode == Mode::Tall { "Back up and upgrade" } else { "Back up and enable" }));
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

/// The change itself, on the worker thread: the lines the result shows.
fn run(dir: &std::path::Path, mode: Mode) -> Result<Vec<String>, String> {
    match mode {
        Mode::Tall => upg::upgrade_world(dir, &upg::UpgradeOptions { deep_biome: true, ..Default::default() }).map(|report| {
            vec![
                "The world is a deep & tall world now.".to_string(),
                format!("It reaches y {} to {}. Existing chunks keep their blocks.", report.bounds.min_y, report.bounds.max_y),
                format!("Backup ({} files): {}", report.files, report.backup.display()),
            ]
        }),
        Mode::Enable => upg::enable_worldgen(dir, false).map(|report| {
            vec![
                "Custom world gen is enabled for this world.".to_string(),
                "Open the folder in the World Studio (Open world), edit the biome rarity and press Apply to this world.".to_string(),
                format!("Backup ({} files): {}", report.files, report.backup.display()),
            ]
        }),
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
                Ok(lines) => lines,
                Err(e) => vec!["The world was not changed:".to_string(), e],
            });
            self.layout_buttons();
        }
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        let w = self.base.width;
        render_background(ctx, w, self.base.height);
        gui::draw_centered_string(ctx, self.title(), w / 2, 20, 16777215);
        let (text, color) = match &self.state {
            State::Confirm if self.mode == Mode::Tall => (upg::warning(WorldBounds::TALL), 16777215),
            State::Confirm => (upg::enable_warning(), 16777215),
            State::Working(_) => ("Making the backup and changing the world. This can take a while for a big world.".to_string(), 16777215),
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
        assert!(upg::enable_warning().contains("backup"));
    }
}
