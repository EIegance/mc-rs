//! The options screens: `OptionsScreen`, `VideoOptionsScreen`, `ControlsOptionsScreen`, `ChatOptionsScreen`
//! ("Multiplayer Settings"), `LanguageOptionsScreen` and `SnooperScreen`. Resource packs open `resource_pack_screen`.

use crate::gui::{self, Button};
use crate::options::{GameOptions, Opt};
use crate::screen::{render_background, Action, Base, Screen};
use crate::widgets::ListWidget;
use crate::Ctx;

/// An `OptionSliderWidget` for float options, an `OptionButtonWidget` otherwise.
fn option_widget(ctx: &Ctx, o: Opt, x: i32, y: i32) -> Button {
    let text = ctx.options.get_as_string(o, &ctx.lang);
    if o.is_float() {
        Button::slider(o.id(), x, y, &text, ctx.options.get_float(o))
    } else {
        Button::option(o.id(), x, y, &text)
    }
}

/// `buttonClicked` for an option button (`id < 100`, not a slider): `options.set(option, 1)` and the new text.
fn cycle_option(ctx: &mut Ctx, base: &mut Base, id: i32) {
    let Some(o) = Opt::by_id(id) else { return };
    let b = base.button(id);
    if id < 100 && b.slider.is_none() && b.active {
        ctx.options.cycle(o, 1);
        b.message = ctx.options.get_as_string(o, &ctx.lang);
    }
}

pub struct OptionsScreen {
    base: Base,
    title: String,
}

impl OptionsScreen {
    const OPTIONS: [Opt; 7] =
        [Opt::Music, Opt::Sound, Opt::InvertMouse, Opt::Sensitivity, Opt::Fov, Opt::Difficulty, Opt::Touchscreen];

    pub fn new() -> Self {
        Self { base: Base::default(), title: "Options".into() }
    }
}

impl Screen for OptionsScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        self.title = ctx.lang.translate("options.title");
        for (i, &o) in Self::OPTIONS.iter().enumerate() {
            let i = i as i32;
            let mut b = option_widget(ctx, o, width / 2 - 155 + i % 2 * 160, height / 6 - 12 + 24 * (i >> 1));
            if o == Opt::Difficulty && ctx.world_hardcore {
                b.active = false;
                b.message = format!(
                    "{}: {}",
                    ctx.lang.translate("options.difficulty"),
                    ctx.lang.translate("options.difficulty.hardcore")
                );
            }
            self.base.buttons.push(b);
        }
        let t = |k: &str| ctx.lang.translate(k);
        let h6 = height / 6;
        let w2 = width / 2;
        self.base.buttons.push(Button::sized(101, w2 - 152, h6 + 96 - 6, 150, 20, &t("options.video")));
        self.base.buttons.push(Button::sized(100, w2 + 2, h6 + 96 - 6, 150, 20, &t("options.controls")));
        self.base.buttons.push(Button::sized(102, w2 - 152, h6 + 120 - 6, 150, 20, &t("options.language")));
        self.base.buttons.push(Button::sized(103, w2 + 2, h6 + 120 - 6, 150, 20, &t("options.multiplayer.title")));
        self.base.buttons.push(Button::sized(105, w2 - 152, h6 + 144 - 6, 150, 20, &t("options.resourcepack")));
        self.base.buttons.push(Button::sized(104, w2 + 2, h6 + 144 - 6, 150, 20, &t("options.snooper.view")));
        self.base.buttons.push(Button::new(200, w2 - 100, h6 + 168, &t("gui.done")));
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        render_background(ctx, self.base.width, self.base.height);
        gui::draw_centered_string(ctx, &self.title.clone(), self.base.width / 2, 15, 16777215);
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        for id in self.base.clicked(ctx, mouse_x, mouse_y, button) {
            cycle_option(ctx, &mut self.base, id);
            let open: Option<Box<dyn Screen>> = match id {
                101 => Some(Box::new(VideoOptionsScreen::new())),
                100 => Some(Box::new(ControlsScreen::new())),
                102 => Some(Box::new(LanguageScreen::new())),
                103 => Some(Box::new(ChatOptionsScreen::new())),
                104 => Some(Box::new(SnooperScreen::new())),
                105 => Some(Box::new(crate::resource_pack_screen::ResourcePacksScreen::new())),
                200 => {
                    ctx.options.save();
                    return Action::Back;
                }
                _ => None,
            };
            if let Some(s) = open {
                ctx.options.save();
                return Action::Open(s);
            }
        }
        Action::None
    }

    fn mouse_released(&mut self, _ctx: &mut Ctx, _x: i32, _y: i32, button: i32) {
        self.base.released(button);
    }
}

pub struct VideoOptionsScreen {
    base: Base,
    title: String,
}

impl VideoOptionsScreen {
    const OPTIONS: [Opt; 14] = [
        Opt::Graphics,
        Opt::RenderDistance,
        Opt::AmbientOcclusion,
        Opt::FramerateLimit,
        Opt::Anaglyph,
        Opt::ViewBobbing,
        Opt::GuiScale,
        Opt::AdvancedOpengl,
        Opt::Gamma,
        Opt::RenderClouds,
        Opt::Particles,
        Opt::UseServerTextures,
        Opt::UseFullscreen,
        Opt::EnableVsync,
    ];

    pub fn new() -> Self {
        Self { base: Base::default(), title: "Video Settings".into() }
    }

    /// The id of the "Rust Graphics..." button (VK-UI: the entry to the Rust client's own graphics screens, `gfx_screens.rs`).
    const RUST_GRAPHICS: i32 = 300;

    /// Where the button sits: left edge and width, to the right of Done (which is 200 wide and centred), 4 pixels from the screen's edge at most.
    fn rust_graphics_button(width: i32) -> (i32, i32) {
        let x = width / 2 + 104;
        (x, (width - x - 4).clamp(40, 100))
    }
}

impl Screen for VideoOptionsScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        self.title = ctx.lang.translate("options.videoTitle");
        self.base.buttons.push(Button::new(200, width / 2 - 100, height / 6 + 168, &ctx.lang.translate("gui.done")));
        // is64BitJava: the port is a 64-bit program, so the far-render-distance warning never shows
        for (i, &o) in Self::OPTIONS.iter().enumerate() {
            let i = i as i32;
            self.base.buttons.push(option_widget(ctx, o, width / 2 - 155 + i % 2 * 160, height / 7 + 24 * (i >> 1)));
        }
        // the one new entry (VK-UI, not vanilla): right of Done, so every vanilla button stays where it is
        let (x, w) = Self::rust_graphics_button(width);
        let label = if w < 96 { "Rust..." } else { "Rust Graphics..." };
        self.base.buttons.push(Button::sized(Self::RUST_GRAPHICS, x, height / 6 + 168, w, 20, label));
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        render_background(ctx, self.base.width, self.base.height);
        gui::draw_centered_string(ctx, &self.title.clone(), self.base.width / 2, 20, 16777215);
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        for id in self.base.clicked(ctx, mouse_x, mouse_y, button) {
            let scale = ctx.options.gui_scale;
            cycle_option(ctx, &mut self.base, id);
            if id == 200 {
                ctx.options.save();
                return Action::Back;
            }
            if id == Self::RUST_GRAPHICS {
                ctx.options.save();
                return Action::Open(Box::new(crate::gfx_screens::RustGraphicsScreen::new(crate::gfx_screens::Page::Hub)));
            }
            if ctx.options.gui_scale != scale {
                return Action::Reinit; // init again with the new scaled size
            }
        }
        Action::None
    }

    fn mouse_released(&mut self, _ctx: &mut Ctx, _x: i32, _y: i32, button: i32) {
        self.base.released(button);
    }

    /// `screen:rust` (`MC_MENU_DO`, scripted runs): a click on "Rust Graphics..." (VK-UI).
    fn script_screen(&mut self, ctx: &mut Ctx, what: &str) -> Option<Action> {
        if !what.eq_ignore_ascii_case("rust") {
            eprintln!("[client] screen:{what}: Video Settings has only the step `rust`");
            return Some(Action::None);
        }
        let b = self.base.button(Self::RUST_GRAPHICS);
        let (x, y) = (b.x + 1, b.y + 1);
        Some(self.mouse_clicked(ctx, x, y, 0))
    }
}

pub struct ControlsScreen {
    base: Base,
    title: String,
    selected: i32,
}

impl ControlsScreen {
    pub fn new() -> Self {
        Self { base: Base::default(), title: "Controls".into(), selected: -1 }
    }

    fn bound_name(ctx: &Ctx, i: usize) -> String {
        GameOptions::key_name(ctx.options.keys[i].code, &ctx.lang)
    }

    fn bind(&mut self, ctx: &mut Ctx, code: i32) {
        let i = self.selected as usize;
        ctx.options.keys[i].code = code;
        ctx.options.save();
        self.base.buttons[i].message = Self::bound_name(ctx, i);
        self.selected = -1;
    }
}

impl Screen for ControlsScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        let x = width / 2 - 155;
        for i in 0..ctx.options.keys.len() {
            let n = i as i32;
            let name = Self::bound_name(ctx, i);
            self.base.buttons.push(Button::sized(n, x + n % 2 * 160, height / 6 + 24 * (n >> 1), 70, 20, &name));
        }
        self.base.buttons.push(Button::new(200, width / 2 - 100, height / 6 + 168, &ctx.lang.translate("gui.done")));
        self.title = ctx.lang.translate("controls.title");
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        render_background(ctx, self.base.width, self.base.height);
        gui::draw_centered_string(ctx, &self.title.clone(), self.base.width / 2, 20, 16777215);
        let x = self.base.width / 2 - 155;
        let n = ctx.options.keys.len();
        for i in 0..n {
            let code = ctx.options.keys[i].code;
            let clash = (0..n).any(|j| j != i && ctx.options.keys[j].code == code);
            self.base.buttons[i].message = if self.selected == i as i32 {
                "\u{a7}f> \u{a7}e??? \u{a7}f<".into()
            } else if clash {
                format!("\u{a7}c{}", Self::bound_name(ctx, i))
            } else {
                Self::bound_name(ctx, i)
            };
            let k = i as i32;
            let label = ctx.lang.translate(ctx.options.keys[i].name);
            gui::draw_string(ctx, &label, x + k % 2 * 160 + 70 + 6, self.base.height / 6 + 24 * (k >> 1) + 7, -1);
        }
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        if self.selected >= 0 {
            self.bind(ctx, -100 + button);
            return Action::None;
        }
        for id in self.base.clicked(ctx, mouse_x, mouse_y, button) {
            for i in 0..ctx.options.keys.len() {
                self.base.buttons[i].message = Self::bound_name(ctx, i);
            }
            if id == 200 {
                return Action::Back;
            }
            self.selected = id;
            self.base.buttons[id as usize].message = format!("> {} <", Self::bound_name(ctx, id as usize));
        }
        Action::None
    }

    fn key_pressed(&mut self, ctx: &mut Ctx, _chr: char, key: i32) -> Action {
        if self.selected >= 0 {
            self.bind(ctx, key);
            Action::None
        } else if key == crate::keys::ESCAPE {
            Action::Close
        } else {
            Action::None
        }
    }
}

pub struct ChatOptionsScreen {
    base: Base,
    chat_title: String,
    multiplayer_title: String,
    separator_y: i32,
}

impl ChatOptionsScreen {
    const CHAT: [Opt; 9] = [
        Opt::ChatVisibility,
        Opt::ChatColor,
        Opt::ChatLinks,
        Opt::ChatOpacity,
        Opt::ChatLinksPrompt,
        Opt::ChatScale,
        Opt::ChatHeightFocused,
        Opt::ChatHeightUnfocused,
        Opt::ChatWidth,
    ];

    pub fn new() -> Self {
        Self { base: Base::default(), chat_title: String::new(), multiplayer_title: String::new(), separator_y: 0 }
    }
}

impl Screen for ChatOptionsScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        self.chat_title = ctx.lang.translate("options.chat.title");
        self.multiplayer_title = ctx.lang.translate("options.multiplayer.title");
        let mut i = 0;
        for &o in Self::CHAT.iter() {
            self.base.buttons.push(option_widget(ctx, o, width / 2 - 155 + i % 2 * 160, height / 6 + 24 * (i >> 1)));
            i += 1;
        }
        if i % 2 == 1 {
            i += 1;
        }
        self.separator_y = height / 6 + 24 * (i >> 1);
        let j = i + 2;
        self.base.buttons.push(option_widget(ctx, Opt::ShowCape, width / 2 - 155 + j % 2 * 160, height / 6 + 24 * (j >> 1)));
        self.base.buttons.push(Button::new(200, width / 2 - 100, height / 6 + 168, &ctx.lang.translate("gui.done")));
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        render_background(ctx, self.base.width, self.base.height);
        gui::draw_centered_string(ctx, &self.chat_title.clone(), self.base.width / 2, 20, 16777215);
        gui::draw_centered_string(ctx, &self.multiplayer_title.clone(), self.base.width / 2, self.separator_y + 7, 16777215);
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        for id in self.base.clicked(ctx, mouse_x, mouse_y, button) {
            cycle_option(ctx, &mut self.base, id);
            if id == 200 {
                ctx.options.save();
                return Action::Back;
            }
        }
        Action::None
    }

    fn mouse_released(&mut self, _ctx: &mut Ctx, _x: i32, _y: i32, button: i32) {
        self.base.released(button);
    }
}

/// A language from `pack.mcmeta` (`Language`; shown as "name (region)").
#[derive(Clone)]
pub struct Language {
    pub code: String,
    pub label: String,
}

/// `LanguageManager.getLanguages()`: the `language` section of the `pack.mcmeta` of the default pack and of every pack on the
/// stack (`LanguageManager.reload(packs)`; the first definition of a code wins; a pack whose section does not parse is skipped
/// with a warning), sorted by code (`TreeSet<Language>`).
pub fn languages(ctx: &mut Ctx) -> Vec<Language> {
    let mut out: Vec<Language> = Vec::new();
    for (n, meta) in ctx.res.pack_metas().into_iter().enumerate() {
        let Some(bytes) = meta else { continue };
        match crate::pack_meta::read_languages(&bytes) {
            Ok(defs) => {
                for d in defs {
                    if !out.iter().any(|l| l.code == d.code) {
                        out.push(Language { code: d.code, label: format!("{} ({})", d.name, d.region) });
                    }
                }
            }
            Err(e) => eprintln!("[client] Unable to parse metadata section of resourcepack #{n}: {e}"),
        }
    }
    out.sort_by(|a, b| a.code.cmp(&b.code));
    out
}

pub struct LanguageScreen {
    base: Base,
    list: ListWidget,
    languages: Vec<Language>,
}

impl LanguageScreen {
    pub fn new() -> Self {
        Self { base: Base::default(), list: ListWidget::new(0, 0, 0, 0, 18), languages: Vec::new() }
    }
}

impl Screen for LanguageScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        self.base.buttons.push(Button::option(6, width / 2 - 75, height - 38, &ctx.lang.translate("gui.done")));
        self.list = ListWidget::new(width, height, 32, height - 65 + 4, 18);
        self.languages = languages(ctx);
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        let n = self.languages.len();
        render_background(ctx, self.base.width, self.base.height);
        if let Some((i, _)) = self.list.input(ctx, mouse_x, mouse_y, n, n as i32 * 18) {
            // entryClicked: the language, a resource reload (only en_US ships in the jar), save
            let code = self.languages[i].code.clone();
            ctx.set_language(&code);
            self.base.button(6).message = ctx.lang.translate("gui.done");
            ctx.options.save();
        }
        // LanguageManager.getLanguage(): en_US when the code is unknown
        let selected = self
            .languages
            .iter()
            .position(|l| l.code == ctx.options.language)
            .or_else(|| self.languages.iter().position(|l| l.code == "en_US"));
        let langs = self.languages.clone();
        let w = self.base.width;
        self.list.draw(ctx, n, n as i32 * 18, selected, &mut |ctx, i, _x, y, _h| {
            gui::draw_centered_string(ctx, &langs[i].label, w / 2, y + 1, 16777215);
        });
        gui::draw_centered_string(ctx, &ctx.lang.translate("options.language"), w / 2, 16, 16777215);
        let warn = format!("({})", ctx.lang.translate("options.languageWarning"));
        gui::draw_centered_string(ctx, &warn, w / 2, self.base.height - 56, 8421504);
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        if self.base.clicked(ctx, mouse_x, mouse_y, button).contains(&6) {
            return Action::Back;
        }
        Action::None
    }
}

/// `SnooperScreen`. The port collects no snooper data, so the list is empty; the toggle works and is saved.
pub struct SnooperScreen {
    base: Base,
    title: String,
    description: Vec<String>,
    list: ListWidget,
}

impl SnooperScreen {
    pub fn new() -> Self {
        Self { base: Base::default(), title: String::new(), description: Vec::new(), list: ListWidget::new(0, 0, 0, 0, 10) }
    }
}

/// `TextRenderer.split(text, width)` for plain text: greedy word wrapping (formatting codes are not carried over).
pub fn wrap(font: &crate::font::TextRenderer, text: &str, width: i32) -> Vec<String> {
    let mut lines = Vec::new();
    for para in text.split('\n') {
        let mut line = String::new();
        for word in para.split(' ') {
            let candidate = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if font.width(&candidate) > width && !line.is_empty() {
                lines.push(std::mem::take(&mut line));
                line = word.to_string();
            } else {
                line = candidate;
            }
        }
        lines.push(line);
    }
    lines
}

impl Screen for SnooperScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        self.title = ctx.lang.translate("options.snooper.title");
        self.description = wrap(&ctx.font, &ctx.lang.translate("options.snooper.desc"), width - 30);
        let toggle = ctx.options.get_as_string(Opt::SnooperEnabled, &ctx.lang);
        self.base.buttons.push(Button::sized(1, width / 2 - 152, height - 30, 150, 20, &toggle));
        self.base.buttons.push(Button::sized(2, width / 2 + 2, height - 30, 150, 20, &ctx.lang.translate("gui.done")));
        self.list = ListWidget::new(width, height, 80, height - 40, 9 + 1);
        self.list.scrollbar_x = Some(width - 10);
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        render_background(ctx, self.base.width, self.base.height);
        self.list.input(ctx, mouse_x, mouse_y, 0, 0);
        self.list.draw(ctx, 0, 0, None, &mut |_, _, _, _, _| {});
        gui::draw_centered_string(ctx, &self.title.clone(), self.base.width / 2, 8, 16777215);
        let mut y = 22;
        for l in self.description.clone() {
            gui::draw_centered_string(ctx, &l, self.base.width / 2, y, 8421504);
            y += 9;
        }
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        for id in self.base.clicked(ctx, mouse_x, mouse_y, button) {
            if id == 2 {
                ctx.options.save();
                return Action::Back;
            }
            if id == 1 {
                ctx.options.cycle(Opt::SnooperEnabled, 1);
                self.base.button(1).message = ctx.options.get_as_string(Opt::SnooperEnabled, &ctx.lang);
            }
        }
        Action::None
    }
}
