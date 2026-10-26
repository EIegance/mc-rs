//! The `Screen` base: the screen stack's interface, the dirt background, and the small screens every menu uses
//! (`ConfirmScreen`, a message screen for things that are not ported yet).

use crate::gui::{self, Button};
use crate::Ctx;
use render_gl::gl;

/// What a screen asks the client to do after handling an event.
pub enum Action {
    None,
    /// `minecraft.openScreen(screen)` with the current screen as its parent (pushed on the stack).
    Open(Box<dyn Screen>),
    /// `minecraft.openScreen(parent)`: back to the screen below (it is initialised again, as in vanilla).
    Back,
    /// `minecraft.openScreen(null)` (`Screen.keyPressed` on Escape): back to the game in a world, otherwise a new
    /// title screen.
    Close,
    /// `init` again (a new GUI scale, a refreshed list).
    Reinit,
    /// Back to the title screen (clears the stack).
    Title,
    /// `ConfirmScreen` answered: back to the parent, which gets `confirmResult(result, id)`.
    Confirm(bool, i32),
    /// Start the game with this world (`minecraft.startGame`); the stack is cleared.
    StartWorld(crate::worlds::WorldStart),
    /// `openScreen(null)` while in a world: back to the game.
    ResumeGame,
    /// Leave the world (Save and Quit to Title).
    QuitWorld,
    Quit,
    /// `minecraft.openScreen(screen)` in place of the current one (its parent stays): a `ConnectScreen` that failed.
    Replace(Box<dyn Screen>),
    /// The login finished (`handleLogin`): the game starts on the connection.
    JoinRemote(Box<crate::net_client::Remote>, crate::net_client::LoginInfo),
    /// The connection ended in the game: `handleDisconnect` / `onDisconnect` (the title, the server list, the message).
    LeftRemote(crate::net_client::Failure),
    /// `new ConnectScreen(parent, minecraft, address)` on top of the current screen.
    Connect(String),
    /// T / the command key: `openScreen(new ChatScreen(initial))`.
    OpenChat(String),
    /// `OpenToLanScreen`'s "Start LAN World": `openScreen(null)`, then `server.publish(gameMode, allowCommands)` (game mode id, cheats).
    PublishLan(i32, bool),
}

/// One menu screen. `init` is called on open, when returning from a child screen and on resize.
pub trait Screen {
    /// The screen's type, for the flight recorder.
    fn type_name(&self) -> &'static str {
        std::any::type_name::<Self>().rsplit("::").next().unwrap_or("screen")
    }
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32);
    fn tick(&mut self, _ctx: &mut Ctx) {}
    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, delta: f32);
    /// `mouseClicked`: by default the buttons (`buttonClicked` for each hit).
    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action;
    fn mouse_released(&mut self, _ctx: &mut Ctx, _mouse_x: i32, _mouse_y: i32, _button: i32) {}
    /// `mouseDragged(mouseX, mouseY, button, duration)`: a mouse move while a button is held.
    fn mouse_dragged(&mut self, _ctx: &mut Ctx, _mouse_x: i32, _mouse_y: i32, _button: i32) {}
    /// `removed()`: the screen is closed (popped or the stack cleared).
    fn removed(&mut self) {}
    /// Scripted runs (`--do click:SLOT,BUTTON,MODE`): the click a mouse press would have made on the slot (-999: outside the panel).
    fn script_click(&mut self, _slot: i32, _button: i32, _mode: i32) {}
    /// Scripted runs (`--do sort:container|player[:shift|ctrl]`, `sort:deposit[:ctrl]`; EXT-SORT-4): the sorting action a key press or a sort button
    /// would have made, with no mouse. Only the container screens know it.
    fn script_sort(&mut self, _ctx: &mut Ctx, what: &str) {
        eprintln!("[client] sort:{what}: this screen has no sorting");
    }
    /// Scripted runs (`--do page:N`): the trader screen shows offer N, as its page buttons would have it.
    fn script_page(&mut self, _page: i32) {}
    /// Scripted runs (`--do screen:WHAT`, `MC_MENU_DO`): a click on one of this screen's buttons by name. `None`: not possible yet (the
    /// step is tried again on the next frame); the default knows nothing.
    fn script_screen(&mut self, _ctx: &mut Ctx, what: &str) -> Option<Action> {
        eprintln!("[client] screen:{what}: this screen has no such step");
        Some(Action::None)
    }
    /// `shouldPauseGame()`: the world stops while the screen is open.
    fn pauses_game(&self) -> bool {
        true
    }
    /// `Screen.keyPressed(chr, key)`: Escape is `openScreen(null)`.
    fn key_pressed(&mut self, _ctx: &mut Ctx, _chr: char, key: i32) -> Action {
        if key == crate::keys::ESCAPE {
            Action::Close
        } else {
            Action::None
        }
    }
    fn confirm_result(&mut self, _ctx: &mut Ctx, _result: bool, _id: i32) -> Action {
        Action::None
    }
    /// `Keyboard.enableRepeatEvents(true)` in `init` (text-entry screens).
    fn repeat_events(&self) -> bool {
        false
    }
    /// The screen draws `minecraft.player` (`SurvivalInventoryScreen.renderEntity`): the game hands it the live body after each tick.
    fn wants_preview(&self) -> bool {
        false
    }
    fn set_preview(&mut self, _body: Option<Box<mc_core::entity::PlayerEntity>>) {}
    /// A progress line (the loading screen).
    fn set_status(&mut self, _status: &str) {}
    fn is_title(&self) -> bool {
        false
    }
    /// The sleep screen (`SleepingChatScreen`): the game closes it when the player wakes.
    fn is_sleep(&self) -> bool {
        false
    }
    /// The death screen (`DeathScreen`): a respawn packet closes it (`respawnPlayer`).
    fn is_death(&self) -> bool {
        false
    }
    /// The screen shown after `handleLogin` until the first position packet.
    fn is_downloading_terrain(&self) -> bool {
        false
    }
    /// The chat screen.
    fn is_chat(&self) -> bool {
        false
    }
}

/// The buttons every screen has, and the click dispatch of `Screen.mouseClicked` (which also remembers the button
/// for `mouseReleased`, used by sliders).
#[derive(Default)]
pub struct Base {
    pub width: i32,
    pub height: i32,
    pub buttons: Vec<Button>,
    last_clicked: Option<usize>,
}

impl Base {
    pub fn set_size(&mut self, width: i32, height: i32) {
        self.width = width;
        self.height = height;
        self.buttons.clear();
    }

    pub fn button(&mut self, id: i32) -> &mut Button {
        self.buttons.iter_mut().find(|b| b.id == id).expect("button")
    }

    /// The ids of the buttons hit by a left click, in order (`ButtonWidget.mouseClicked`).
    pub fn clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Vec<i32> {
        let mut ids = Vec::new();
        if button == 0 {
            for (i, b) in self.buttons.iter_mut().enumerate() {
                if b.mouse_clicked(ctx, mouse_x, mouse_y) {
                    self.last_clicked = Some(i);
                    crate::sound::click();
                    ids.push(b.id);
                }
            }
        }
        ids
    }

    pub fn released(&mut self, button: i32) {
        if button == 0 {
            if let Some(i) = self.last_clicked.take() {
                if let Some(b) = self.buttons.get_mut(i) {
                    b.dragging = false;
                }
            }
        }
    }

    pub fn render_buttons(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32) {
        for b in self.buttons.iter_mut() {
            b.render(ctx, mouse_x, mouse_y);
        }
    }
}

/// `Screen.renderBackground`: in a world a dark gradient over it, otherwise the tiled dirt texture.
pub fn render_background(ctx: &mut Ctx, width: i32, height: i32) {
    if ctx.in_world {
        gui::fill_gradient(&mut ctx.tess, 0.0, 0, 0, width, height, -1072689136, -804253680);
    } else {
        draw_background_texture(ctx, width, height, 0);
    }
}

/// `Screen.drawBackgroundTexture(offset)`: options_background.png tiled every 32 pixels, colour 0x404040.
pub fn draw_background_texture(ctx: &mut Ctx, width: i32, height: i32, offset: i32) {
    unsafe {
        gl::Disable(gl::LIGHTING);
        gl::Disable(gl::FOG);
    }
    ctx.bind("textures/gui/options_background.png");
    unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
    let f = 32.0f32;
    let (w, h) = (width as f64, height as f64);
    let t = &mut ctx.tess;
    t.begin();
    t.color_rgb(4210752);
    t.vertex_uv(0.0, h, 0.0, 0.0, (height as f32 / f + offset as f32) as f64);
    t.vertex_uv(w, h, 0.0, (width as f32 / f) as f64, (height as f32 / f + offset as f32) as f64);
    t.vertex_uv(w, 0.0, 0.0, (width as f32 / f) as f64, offset as f64);
    t.vertex_uv(0.0, 0.0, 0.0, 0.0, offset as f64);
    t.end();
}

/// `ConfirmScreen(listener, title, description, confirmText, abortText, id)`.
pub struct ConfirmScreen {
    base: Base,
    title: String,
    description: String,
    confirm: String,
    abort: String,
    id: i32,
}

impl ConfirmScreen {
    pub fn new(title: String, description: String, confirm: String, abort: String, id: i32) -> Self {
        Self { base: Base::default(), title, description, confirm, abort, id }
    }
}

impl Screen for ConfirmScreen {
    fn init(&mut self, _ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        self.base.buttons.push(Button::sized(0, width / 2 - 155, height / 6 + 96, 150, 20, &self.confirm));
        self.base.buttons.push(Button::sized(1, width / 2 - 155 + 160, height / 6 + 96, 150, 20, &self.abort));
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        render_background(ctx, self.base.width, self.base.height);
        gui::draw_centered_string(ctx, &self.title.clone(), self.base.width / 2, 70, 16777215);
        gui::draw_centered_string(ctx, &self.description.clone(), self.base.width / 2, 90, 16777215);
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        match self.base.clicked(ctx, mouse_x, mouse_y, button).first() {
            Some(&id) => Action::Confirm(id == 0, self.id),
            None => Action::None,
        }
    }

}

/// `FatalErrorScreen(title, description)` (`GuiErrorScreen`): a blue-grey gradient, two lines and a Cancel button that goes back to the game or the
/// title screen. Escape does nothing.
pub struct FatalErrorScreen {
    base: Base,
    title: String,
    description: String,
}

impl FatalErrorScreen {
    pub fn new(title: &str, description: &str) -> Self {
        Self { base: Base::default(), title: title.into(), description: description.into() }
    }
}

impl Screen for FatalErrorScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        self.base.buttons.push(Button::new(0, width / 2 - 100, 140, &ctx.lang.translate("gui.cancel")));
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        gui::fill_gradient(&mut ctx.tess, 0.0, 0, 0, self.base.width, self.base.height, -12574688, -11530224);
        gui::draw_centered_string(ctx, &self.title.clone(), self.base.width / 2, 90, 16777215);
        gui::draw_centered_string(ctx, &self.description.clone(), self.base.width / 2, 110, 16777215);
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn key_pressed(&mut self, _ctx: &mut Ctx, _chr: char, _key: i32) -> Action {
        Action::None
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        if self.base.clicked(ctx, mouse_x, mouse_y, button).is_empty() {
            Action::None
        } else {
            Action::Close
        }
    }
}

/// `OutOfMemoryScreen`: what the original shows when the JVM runs out of memory (the port cannot run out the same way; the screen is kept for the
/// scenes and for a caller that wants it).
pub struct OutOfMemoryScreen {
    base: Base,
}

impl OutOfMemoryScreen {
    pub fn new() -> Self {
        Self { base: Base::default() }
    }
}

impl Default for OutOfMemoryScreen {
    fn default() -> Self {
        Self::new()
    }
}

impl Screen for OutOfMemoryScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        self.base.buttons.push(Button::option(0, width / 2 - 155, height / 4 + 120 + 12, &ctx.lang.translate("gui.toMenu")));
        self.base.buttons.push(Button::option(1, width / 2 - 155 + 160, height / 4 + 120 + 12, &ctx.lang.translate("menu.quit")));
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        render_background(ctx, self.base.width, self.base.height);
        let (w, h) = (self.base.width, self.base.height);
        gui::draw_centered_string(ctx, "Out of memory!", w / 2, h / 4 - 60 + 20, 16777215);
        let lines: [(&str, i32); 9] = [
            ("Minecraft has run out of memory.", 0),
            ("This could be caused by a bug in the game or by the", 18),
            ("Java Virtual Machine not being allocated enough", 27),
            ("memory. If you are playing in a web browser, try", 36),
            ("downloading the game and playing it offline.", 45),
            ("To prevent level corruption, the current game has quit.", 63),
            ("We've tried to free up enough memory to let you go back to", 81),
            ("the main menu and back to playing, but this may not have worked.", 90),
            ("Please restart the game if you see this message again.", 99),
        ];
        for (text, dy) in lines {
            gui::draw_string(ctx, text, w / 2 - 140, h / 4 - 60 + 60 + dy, 10526880);
        }
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn key_pressed(&mut self, _ctx: &mut Ctx, _chr: char, _key: i32) -> Action {
        Action::None
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        match self.base.clicked(ctx, mouse_x, mouse_y, button).first() {
            Some(0) => Action::Title,
            Some(1) => Action::Quit,
            _ => Action::None,
        }
    }
}

/// `ConfirmChatLinkScreen(listener, link, id, trusted)`: the link under a "Yes / Copy / No" row and a warning line. Copy puts the link on the
/// clipboard and answers "no" (`confirmResult(false, id)`).
pub struct ConfirmChatLinkScreen {
    base: Base,
    title: String,
    link: String,
    confirm: String,
    abort: String,
    copy: String,
    warning: String,
    id: i32,
}

impl ConfirmChatLinkScreen {
    pub fn new(ctx: &Ctx, link: &str, id: i32, trusted: bool) -> Self {
        let t = |k: &str| ctx.lang.translate(k);
        Self {
            base: Base::default(),
            title: t(if trusted { "chat.link.confirmTrusted" } else { "chat.link.confirm" }),
            link: link.to_string(),
            confirm: t(if trusted { "chat.link.open" } else { "gui.yes" }),
            abort: t(if trusted { "gui.cancel" } else { "gui.no" }),
            copy: t("chat.copy"),
            warning: t("chat.link.warning"),
            id,
        }
    }
}

impl Screen for ConfirmChatLinkScreen {
    fn init(&mut self, _ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        self.base.buttons.push(Button::sized(0, width / 3 - 83, height / 6 + 96, 100, 20, &self.confirm));
        self.base.buttons.push(Button::sized(2, width / 3 - 83 + 105, height / 6 + 96, 100, 20, &self.copy));
        self.base.buttons.push(Button::sized(1, width / 3 - 83 + 210, height / 6 + 96, 100, 20, &self.abort));
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        render_background(ctx, self.base.width, self.base.height);
        gui::draw_centered_string(ctx, &self.title.clone(), self.base.width / 2, 70, 16777215);
        gui::draw_centered_string(ctx, &self.link.clone(), self.base.width / 2, 90, 16777215);
        self.base.render_buttons(ctx, mouse_x, mouse_y);
        // (`noWarning()` is only the title screen's PowerPC / Java 1.5 notice, which Java 8 never shows)
        gui::draw_centered_string(ctx, &self.warning.clone(), self.base.width / 2, 110, 16764108);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        match self.base.clicked(ctx, mouse_x, mouse_y, button).first() {
            Some(&id) => {
                if id == 2 {
                    crate::clipboard::set(&self.link);
                }
                Action::Confirm(id == 0, self.id)
            }
            None => Action::None,
        }
    }
}

/// A screen with a title, a few lines of text and a "Done" button: used where vanilla opens something that is not
/// ported yet (so the menu can be explored without dead buttons).
pub struct MessageScreen {
    base: Base,
    title: String,
    lines: Vec<String>,
}

impl MessageScreen {
    pub fn new(title: &str, lines: &[&str]) -> Self {
        Self { base: Base::default(), title: title.into(), lines: lines.iter().map(|s| s.to_string()).collect() }
    }

    pub fn not_ported(ctx: &Ctx, title_key: &str, what: &str) -> Self {
        Self::new(
            &ctx.lang.translate(title_key),
            &[&format!("{what} is not part of the Rust port yet."), "Use the original game for it in the meantime."],
        )
    }
}

impl Screen for MessageScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        self.base.buttons.push(Button::new(0, width / 2 - 100, height / 6 + 168, &ctx.lang.translate("gui.done")));
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        render_background(ctx, self.base.width, self.base.height);
        gui::draw_centered_string(ctx, &self.title.clone(), self.base.width / 2, 20, 16777215);
        for (i, l) in self.lines.clone().iter().enumerate() {
            gui::draw_centered_string(ctx, l, self.base.width / 2, 70 + 12 * i as i32, 10526880);
        }
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        if self.base.clicked(ctx, mouse_x, mouse_y, button).is_empty() {
            Action::None
        } else {
            Action::Back
        }
    }
}
