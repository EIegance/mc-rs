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
    /// The id of the "Music & Sounds..." button (EXT-SND; clear of the ids of the options, `Opt::by_id`).
    const MUSIC_AND_SOUNDS: i32 = 106;
    /// EXT-UI: the id of the "Extensions..." button (not vanilla; the Rust client's options that are not graphics, `ext_screens.rs`). The last row
    /// is split: Extensions... on the left, Done on the right (no other place is free on this screen).
    const EXTENSIONS: i32 = 107;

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
        let vanilla = crate::options::vanilla_menus();
        // EXT-SND: the empty place after Touchscreen
        if !vanilla {
            self.base.buttons.push(Button::option(Self::MUSIC_AND_SOUNDS, w2 + 5, h6 - 12 + 24 * 3, "Music & Sounds..."));
        }
        self.base.buttons.push(Button::sized(101, w2 - 152, h6 + 96 - 6, 150, 20, &t("options.video")));
        self.base.buttons.push(Button::sized(100, w2 + 2, h6 + 96 - 6, 150, 20, &t("options.controls")));
        self.base.buttons.push(Button::sized(102, w2 - 152, h6 + 120 - 6, 150, 20, &t("options.language")));
        self.base.buttons.push(Button::sized(103, w2 + 2, h6 + 120 - 6, 150, 20, &t("options.multiplayer.title")));
        self.base.buttons.push(Button::sized(105, w2 - 152, h6 + 144 - 6, 150, 20, &t("options.resourcepack")));
        self.base.buttons.push(Button::sized(104, w2 + 2, h6 + 144 - 6, 150, 20, &t("options.snooper.view")));
        if vanilla {
            self.base.buttons.push(Button::new(200, w2 - 100, h6 + 168, &t("gui.done")));
        } else {
            self.base.buttons.push(Button::sized(Self::EXTENSIONS, w2 - 152, h6 + 168, 150, 20, "Extensions..."));
            self.base.buttons.push(Button::sized(200, w2 + 2, h6 + 168, 150, 20, &t("gui.done")));
        }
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
                Self::EXTENSIONS => Some(Box::new(crate::ext_screens::ExtScreen::new(crate::ext_screens::Page::Hub))),
                Self::MUSIC_AND_SOUNDS => Some(Box::new(crate::gfx_screens::RustGraphicsScreen::new(crate::gfx_screens::Page::Sounds))),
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

/// One button of Video Settings: a vanilla option, or one of the two the Rust client adds (VK-UI): "Use VSync" moved to where "3D Anaglyph" was, the
/// frame rate slider where "Advanced OpenGL" was, "Rust Graphics..." in the last place (those two options keep their values in options.txt and
/// have no button).
#[derive(Clone, Copy)]
enum Slot {
    Opt(Opt),
    /// "Rust Graphics...": the entry to `gfx_screens.rs`.
    Rust,
    /// The frame rate slider (`fps_limit`).
    Fps,
}

impl VideoOptionsScreen {
    /// The buttons in reading order (two columns). The render distance is a slider (2 to 16 chunks with OpenGL, 2 to 32 with Vulkan).
    const SLOTS: [Slot; 14] = [
        Slot::Opt(Opt::Graphics),
        Slot::Opt(Opt::RenderDistance),
        Slot::Opt(Opt::AmbientOcclusion),
        Slot::Opt(Opt::FramerateLimit),
        Slot::Opt(Opt::EnableVsync),
        Slot::Opt(Opt::ViewBobbing),
        Slot::Opt(Opt::GuiScale),
        Slot::Fps,
        Slot::Opt(Opt::Gamma),
        Slot::Opt(Opt::RenderClouds),
        Slot::Opt(Opt::Particles),
        Slot::Opt(Opt::UseServerTextures),
        Slot::Opt(Opt::UseFullscreen),
        Slot::Rust,
    ];

    /// Vanilla's `VIDEO_OPTIONS` (the parity mode, `options::vanilla_menus`).
    const VANILLA_SLOTS: [Slot; 14] = [
        Slot::Opt(Opt::Graphics),
        Slot::Opt(Opt::RenderDistance),
        Slot::Opt(Opt::AmbientOcclusion),
        Slot::Opt(Opt::FramerateLimit),
        Slot::Opt(Opt::Anaglyph),
        Slot::Opt(Opt::ViewBobbing),
        Slot::Opt(Opt::GuiScale),
        Slot::Opt(Opt::AdvancedOpengl),
        Slot::Opt(Opt::Gamma),
        Slot::Opt(Opt::RenderClouds),
        Slot::Opt(Opt::Particles),
        Slot::Opt(Opt::UseServerTextures),
        Slot::Opt(Opt::UseFullscreen),
        Slot::Opt(Opt::EnableVsync),
    ];

    pub fn new() -> Self {
        Self { base: Base::default(), title: "Video Settings".into() }
    }

    /// The ids of the "Rust Graphics..." button and the frame rate slider (clear of the ids of the options, `Opt::by_id`).
    const RUST_GRAPHICS: i32 = 300;
    const FPS_SLIDER: i32 = 301;

    /// The row of `fps_limit` (the same the Performance screen of Rust Graphics shows).
    fn fps_row() -> &'static crate::gfx_rows::Row {
        crate::gfx_rows::PERFORMANCE.iter().find(|r| r.key == "fps_limit").expect("the Max FPS row")
    }

    /// The slider's text and knob from the options now.
    fn refresh_fps(&mut self) {
        // (the parity mode `vanilla_menus` has no frame rate slider)
        if !self.base.buttons.iter().any(|b| b.id == Self::FPS_SLIDER) {
            return;
        }
        let cur = crate::gfx_options::current();
        let row = Self::fps_row();
        let b = self.base.button(Self::FPS_SLIDER);
        b.message = row.text(&cur);
        if !b.dragging {
            b.slider = Some(row.slider_pos(&cur));
        }
    }

    /// The frame rate slider's knob moved: `fps_limit` is set (no key at the left end: the Performance button below decides again).
    fn fps_moved(&mut self) {
        let Some(pos) = self.base.button(Self::FPS_SLIDER).slider else { return };
        if let Some(edit) = Self::fps_row().slider_edit(pos) {
            if Self::fps_row().value(&crate::gfx_options::current()) != edit.value().map(str::to_string) {
                crate::gfx_options::edit("fps_limit", edit.value());
                self.refresh_fps();
            }
        }
    }

    /// The hover text of a button the Rust client added or changed.
    fn tip(id: i32) -> Option<String> {
        if id == Self::RUST_GRAPHICS {
            Some("Settings of the Rust client: renderer, performance, details, lighting and fog. Not part of vanilla Minecraft.".to_string())
        } else if id == Self::FPS_SLIDER {
            Some(format!(
                "{}\n\u{a7}7The left end leaves the decision to the Performance button; moving the slider overrides it, and pressing Performance gives the decision back.",
                Self::fps_row().hint
            ))
        } else if id == Opt::RenderDistance.id() {
            Some("Chunks drawn: any number from 2 to 16 with OpenGL (16 is Far), 2 to 32 with the Vulkan renderer. The nearest of Far / Normal / Short / Tiny goes to options.txt, the exact number to rust-graphics.txt. In single player the integrated server sends as many chunks; on a server the game draws what the server sends and never asks for more.".to_string())
        } else {
            None
        }
    }
}

impl Screen for VideoOptionsScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        self.title = ctx.lang.translate("options.videoTitle");
        self.base.buttons.push(Button::new(200, width / 2 - 100, height / 6 + 168, &ctx.lang.translate("gui.done")));
        // is64BitJava: the port is a 64-bit program, so the far-render-distance warning never shows
        let cur = crate::gfx_options::current();
        let slots = if crate::options::vanilla_menus() { &Self::VANILLA_SLOTS } else { &Self::SLOTS };
        for (i, slot) in slots.iter().enumerate() {
            let i = i as i32;
            let (x, y) = (width / 2 - 155 + i % 2 * 160, height / 7 + 24 * (i >> 1));
            match *slot {
                Slot::Opt(o) => self.base.buttons.push(option_widget(ctx, o, x, y)),
                Slot::Rust => self.base.buttons.push(Button::option(Self::RUST_GRAPHICS, x, y, "Rust Graphics...")),
                Slot::Fps => {
                    let row = Self::fps_row();
                    self.base.buttons.push(Button::slider(Self::FPS_SLIDER, x, y, &row.text(&cur), row.slider_pos(&cur)));
                }
            }
        }
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        render_background(ctx, self.base.width, self.base.height);
        gui::draw_centered_string(ctx, &self.title.clone(), self.base.width / 2, 20, 16777215);
        // the frame rate slider follows the pointer while dragged (before it draws, so its text is the new value's)
        if let Some(b) = self.base.buttons.iter_mut().find(|b| b.id == Self::FPS_SLIDER).filter(|b| b.dragging) {
            b.slider = Some(((mouse_x - (b.x + 4)) as f32 / (b.width - 8) as f32).clamp(0.0, 1.0));
            self.fps_moved();
        }
        self.base.render_buttons(ctx, mouse_x, mouse_y);
        let hovered = self.base.buttons.iter().find(|b| mouse_x >= b.x && mouse_y >= b.y && mouse_x < b.x + b.width && mouse_y < b.y + b.height).map(|b| b.id);
        if let Some(text) = hovered.and_then(Self::tip) {
            crate::gfx_screens::draw_tooltip(ctx, &text, mouse_x, mouse_y, self.base.width, self.base.height);
        }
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
            if id == Self::FPS_SLIDER {
                self.fps_moved();
            }
            if id == Opt::FramerateLimit.id() {
                // (Performance: pressing it gives the decision back to the vanilla option)
                crate::gfx_options::edit("fps_limit", None);
                self.refresh_fps();
            }
            if ctx.options.gui_scale != scale {
                return Action::Reinit; // init again with the new scaled size
            }
        }
        Action::None
    }

    fn mouse_released(&mut self, ctx: &mut Ctx, _x: i32, _y: i32, button: i32) {
        self.base.released(button);
        // (a slider let go saves, as `OptionSliderWidget.mouseReleased` does: the render distance's nearest preset is in options.txt)
        ctx.options.save();
    }

    fn removed(&mut self) {
        crate::gfx_options::save_if_dirty();
    }

    /// `screen:rust` / `screen:done` (`MC_MENU_DO`, scripted runs): a click on "Rust Graphics..." (VK-UI) / Done; `screen:fps=0.3` / `screen:rd=0.5` put the frame rate /
    /// render distance slider's knob there.
    fn script_screen(&mut self, ctx: &mut Ctx, what: &str) -> Option<Action> {
        if let Some(pos) = what.strip_prefix("fps=").and_then(|p| p.trim().parse::<f32>().ok()) {
            self.base.button(Self::FPS_SLIDER).slider = Some(pos);
            self.fps_moved();
            return Some(Action::None);
        }
        if let Some(pos) = what.strip_prefix("rd=").and_then(|p| p.trim().parse::<f32>().ok()) {
            ctx.options.set_float(Opt::RenderDistance, pos);
            let message = ctx.options.get_as_string(Opt::RenderDistance, &ctx.lang);
            let b = self.base.button(Opt::RenderDistance.id());
            b.slider = Some(pos);
            b.message = message;
            return Some(Action::None);
        }
        let id = if what.eq_ignore_ascii_case("rust") {
            Self::RUST_GRAPHICS
        } else if what.eq_ignore_ascii_case("done") {
            200
        } else {
            eprintln!("[client] screen:{what}: Video Settings has only the steps `rust`, `done`, `fps=<0..1>` and `rd=<0..1>`");
            return Some(Action::None);
        };
        let b = self.base.button(id);
        let (x, y) = (b.x + 1, b.y + 1);
        Some(self.mouse_clicked(ctx, x, y, 0))
    }
}

#[cfg(test)]
mod video_tests {
    use super::*;

    #[test]
    fn video_settings_has_the_vanilla_buttons_but_anaglyph_and_advanced_opengl_and_the_two_rust_ones_in_their_places() {
        let slots = VideoOptionsScreen::SLOTS;
        assert_eq!(slots.len(), 14);
        // "3D Anaglyph" (left column, third row) and "Advanced OpenGL" (right column, fourth row) were: Use VSync moved up, the frame rate slider
        assert!(matches!(slots[4], Slot::Opt(Opt::EnableVsync)) && matches!(slots[7], Slot::Fps));
        // the bottom right place, where Use VSync was
        assert!(matches!(slots[13], Slot::Rust));
        let opts: Vec<Opt> = slots.iter().filter_map(|s| if let Slot::Opt(o) = s { Some(*o) } else { None }).collect();
        assert_eq!(opts.len(), 12);
        assert!(!opts.contains(&Opt::Anaglyph) && !opts.contains(&Opt::AdvancedOpengl));
        // every other button of vanilla's screen is still there, in its own place
        let vanilla = [
            (0, Opt::Graphics),
            (1, Opt::RenderDistance),
            (2, Opt::AmbientOcclusion),
            (3, Opt::FramerateLimit),
            (4, Opt::EnableVsync),
            (5, Opt::ViewBobbing),
            (6, Opt::GuiScale),
            (8, Opt::Gamma),
            (9, Opt::RenderClouds),
            (10, Opt::Particles),
            (11, Opt::UseServerTextures),
            (12, Opt::UseFullscreen),
        ];
        for (i, o) in vanilla {
            assert!(matches!(slots[i], Slot::Opt(x) if x == o), "slot {i}");
        }
        // the render distance is a slider, the Performance button a plain one, and the two new ids are clear of the options' ids
        assert!(Opt::RenderDistance.is_float() && !Opt::FramerateLimit.is_float());
        assert!(Opt::by_id(VideoOptionsScreen::RUST_GRAPHICS).is_none() && Opt::by_id(VideoOptionsScreen::FPS_SLIDER).is_none());
        // (the two options without a button keep their values: they are still options)
        assert!(Opt::by_id(Opt::Anaglyph.id()).is_some() && Opt::by_id(Opt::AdvancedOpengl.id()).is_some());
    }

    #[test]
    fn the_frame_rate_slider_is_the_max_fps_row_of_the_performance_screen() {
        assert_eq!(VideoOptionsScreen::fps_row().key, "fps_limit");
        assert!(VideoOptionsScreen::fps_row().is_slider());
        assert!(VideoOptionsScreen::tip(VideoOptionsScreen::FPS_SLIDER).unwrap().contains("Performance"));
        assert!(VideoOptionsScreen::tip(Opt::RenderDistance.id()).unwrap().contains("options.txt"));
        assert!(VideoOptionsScreen::tip(Opt::Graphics.id()).is_none());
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

    /// The key bindings listed: all, or vanilla's fourteen in the parity mode (`options::vanilla_menus`; the zoom key is the fifteenth, the light overlay key the sixteenth).
    fn rows(ctx: &Ctx) -> usize {
        if crate::options::vanilla_menus() { ctx.options.keys.len().min(14) } else { ctx.options.keys.len() }
    }

    /// The rows' vertical pitch: vanilla's 24 for its fourteen keys; 22 with the zoom key's eighth row, so Done still fits on a 240 high screen.
    fn pitch(ctx: &Ctx) -> i32 {
        if Self::rows(ctx) > 14 { 22 } else { 24 }
    }

    /// The label of key `i`: its name translated ("Zoom" and "Light Overlay" for the Rust client's own keys, which no language file knows).
    fn label(ctx: &Ctx, i: usize) -> String {
        match ctx.options.keys[i].name {
            "key.zoom" => "Zoom".to_string(),
            crate::light_overlay::KEY_NAME => "Light Overlay".to_string(),
            name => ctx.lang.translate(name),
        }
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
        let pitch = Self::pitch(ctx);
        for i in 0..Self::rows(ctx) {
            let n = i as i32;
            let name = Self::bound_name(ctx, i);
            self.base.buttons.push(Button::sized(n, x + n % 2 * 160, height / 6 + pitch * (n >> 1), 70, 20, &name));
        }
        // (the rows of the keys, two a row: Done is the row after the last one, 168 with vanilla's fourteen)
        let done = height / 6 + pitch * ((Self::rows(ctx) as i32 + 1) / 2);
        self.base.buttons.push(Button::new(200, width / 2 - 100, done, &ctx.lang.translate("gui.done")));
        self.title = ctx.lang.translate("controls.title");
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        render_background(ctx, self.base.width, self.base.height);
        gui::draw_centered_string(ctx, &self.title.clone(), self.base.width / 2, 20, 16777215);
        let x = self.base.width / 2 - 155;
        let n = Self::rows(ctx);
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
            let label = Self::label(ctx, i);
            gui::draw_string(ctx, &label, x + k % 2 * 160 + 70 + 6, self.base.height / 6 + Self::pitch(ctx) * (k >> 1) + 7, -1);
        }
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        if self.selected >= 0 {
            self.bind(ctx, -100 + button);
            return Action::None;
        }
        for id in self.base.clicked(ctx, mouse_x, mouse_y, button) {
            for i in 0..Self::rows(ctx) {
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
    /// `Language.isBidirectional()`: the text of the language is drawn right to left.
    pub bidirectional: bool,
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
                        out.push(Language { code: d.code, label: format!("{} ({})", d.name, d.region), bidirectional: d.bidirectional });
                    }
                }
            }
            Err(e) => eprintln!("[client] Unable to parse metadata section of resourcepack #{n}: {e}"),
        }
    }
    out.sort_by(|a, b| a.code.cmp(&b.code));
    out
}

/// `languageManager.getLanguage().isBidirectional()`: the selected language (en_US when the code is unknown) is a right-to-left one.
pub fn is_bidirectional(languages: &[Language], code: &str) -> bool {
    languages
        .iter()
        .find(|l| l.code == code)
        .or_else(|| languages.iter().find(|l| l.code == "en_US"))
        .is_some_and(|l| l.bidirectional)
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
            // (`textRenderer.setUnicode(languageManager.isUnicode())` and `setBidirectional(languageManager.isBidirectional())`: `set_language`)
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
        let current_bidi = is_bidirectional(&langs, &ctx.options.language);
        self.list.draw(ctx, n, n as i32 * 18, selected, &mut |ctx, i, _x, y, _h| {
            // (`renderEntry`: the names are shaped right to left whatever the language is, then the language's own setting comes back)
            ctx.font.set_bidirectional(true);
            gui::draw_centered_string(ctx, &langs[i].label, w / 2, y + 1, 16777215);
            ctx.font.set_bidirectional(current_bidi);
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
