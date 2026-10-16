//! `OpenToLanScreen` (the game menu's "Open to LAN"): the game mode and "Allow Cheats" the other players get, and the button that publishes
//! the game (`IntegratedServer.publish`, run by the server thread: see `integrated_start.rs`).

use crate::gui::{self, Button};
use crate::screen::{render_background, Action, Base, Screen};
use crate::Ctx;

/// `Text.translatable("commands.publish.started", port)` / `Text.literal("commands.publish.failed")` as `buildString(true)` makes the chat line:
/// the failure is the key itself, untranslated (a literal text in vanilla).
pub fn publish_message(ctx: &Ctx, port: Option<&str>) -> String {
    match port {
        Some(p) => ctx.lang.translate_format("commands.publish.started", &[p]),
        None => "commands.publish.failed".to_string(),
    }
}

pub struct OpenToLanScreen {
    base: Base,
    game_mode: &'static str,
    allow_commands: bool,
}

impl OpenToLanScreen {
    pub fn new() -> Self {
        Self { base: Base::default(), game_mode: "survival", allow_commands: false }
    }

    fn update_button_texts(&mut self, ctx: &Ctx) {
        let t = |k: &str| ctx.lang.translate(k);
        let mode = format!("{} {}", t("selectWorld.gameMode"), t(&format!("selectWorld.gameMode.{}", self.game_mode)));
        self.base.button(104).message = mode;
        let on = if self.allow_commands { t("options.on") } else { t("options.off") };
        self.base.button(103).message = format!("{} {on}", t("selectWorld.allowCommands"));
    }

    /// `buttonClicked(button)`.
    fn button_clicked(&mut self, ctx: &Ctx, id: i32) -> Action {
        match id {
            102 => Action::Back,
            104 => {
                self.game_mode = match self.game_mode {
                    "survival" => "creative",
                    "creative" => "adventure",
                    _ => "survival",
                };
                self.update_button_texts(ctx);
                Action::None
            }
            103 => {
                self.allow_commands = !self.allow_commands;
                self.update_button_texts(ctx);
                Action::None
            }
            // (`WorldSettings.GameMode.byKey(this.gameMode)`: survival 0, creative 1, adventure 2)
            101 => Action::PublishLan(match self.game_mode {
                "creative" => 1,
                "adventure" => 2,
                _ => 0,
            }, self.allow_commands),
            _ => Action::None,
        }
    }
}

impl Default for OpenToLanScreen {
    fn default() -> Self {
        Self::new()
    }
}

impl Screen for OpenToLanScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        let t = |k: &str| ctx.lang.translate(k);
        self.base.buttons.push(Button::sized(101, width / 2 - 155, height - 28, 150, 20, &t("lanServer.start")));
        self.base.buttons.push(Button::sized(102, width / 2 + 5, height - 28, 150, 20, &t("gui.cancel")));
        self.base.buttons.push(Button::sized(104, width / 2 - 155, 100, 150, 20, &t("selectWorld.gameMode")));
        self.base.buttons.push(Button::sized(103, width / 2 + 5, 100, 150, 20, &t("selectWorld.allowCommands")));
        self.update_button_texts(ctx);
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        render_background(ctx, self.base.width, self.base.height);
        let (title, others) = (ctx.lang.translate("lanServer.title"), ctx.lang.translate("lanServer.otherPlayers"));
        gui::draw_centered_string(ctx, &title, self.base.width / 2, 50, 16777215);
        gui::draw_centered_string(ctx, &others, self.base.width / 2, 82, 16777215);
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        for id in self.base.clicked(ctx, mouse_x, mouse_y, button) {
            let a = self.button_clicked(ctx, id);
            if !matches!(a, Action::None) {
                return a;
            }
        }
        Action::None
    }

    /// `--do screen:mode|cheats|start|cancel`: the button's click.
    fn script_screen(&mut self, ctx: &mut Ctx, what: &str) -> Option<Action> {
        let id = match what {
            "mode" => 104,
            "cheats" => 103,
            "start" => 101,
            "cancel" => 102,
            _ => return Some(Action::None),
        };
        eprintln!("[client] Open to LAN: {what}");
        Some(self.button_clicked(ctx, id))
    }
}
