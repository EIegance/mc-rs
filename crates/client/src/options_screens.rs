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
    /// EXT-UI: the id of the "Extensions..." button (not vanilla; the hub of the Rust client's options, `settings_screens.rs`). The last row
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
                Self::EXTENSIONS => Some(Box::new(crate::settings_screens::SettingsScreen::hub())),
                Self::MUSIC_AND_SOUNDS => Some(Box::new(crate::sound_screen::SoundScreen::open())),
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
    /// Vanilla's Video Settings in reading order (two columns, 24 px apart), the same list in both modes (`options::vanilla_menus`). With the
    /// Rust client the render distance is a slider (2 to 16 chunks with OpenGL, 2 to 32 with Vulkan; decision 5b.2). Max Framerate is a slider
    /// of the `fps_limit` key in place of vanilla's three-way button (always, no setting; `fps_slider.rs`). The Frame Rate page of Extensions has the other frame rate rows; the fourteen
    /// vanilla cells are full, so "Rust Graphics..." is in the row below.
    const SLOTS: [Opt; 14] = [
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

    /// The id of the "Rust Graphics..." button (decision 6, SET-4; clear of the options' ids, `Opt::by_id`, and of Done).
    const RUST_GRAPHICS: i32 = 300;

    pub fn new() -> Self {
        Self { base: Base::default(), title: "Video Settings".into() }
    }

    /// The page a button of this screen opens: "Rust Graphics..." opens the Extensions > Graphics page, whose Done is `Action::Back` (back here).
    fn opens(id: i32) -> Option<mc_settings::UiPage> {
        (id == Self::RUST_GRAPHICS).then_some(mc_settings::UiPage::Graphics)
    }

    /// The hover text of a button the Rust client changed or added. Extra hint text is an option (Option Hints, off by default).
    fn tip(id: i32) -> Option<String> {
        if !crate::settings_store::option_hints() {
            None
        } else if id == Opt::RenderDistance.id() {
            Some("Chunks drawn: any number from 2 to 16 with OpenGL (16 is Far), 2 to 80 with the Vulkan renderer (32 until Extended View Distance is on, World > Simulation; a server sends at most its own view distance). The nearest of Far / Normal / Short / Tiny goes to options.txt, the exact number to rust-extensions.txt. In single player the integrated server sends as many chunks; on a server the game draws what the server sends and never asks for more.".to_string())
        } else if id == Self::RUST_GRAPHICS {
            Some("Settings of the Rust client: renderer, performance, details, lighting and fog. Not part of vanilla Minecraft.".to_string())
        } else {
            None
        }
    }
}

impl Screen for VideoOptionsScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        self.title = ctx.lang.translate("options.videoTitle");
        let (w2, h6) = (width / 2, height / 6);
        // is64BitJava: the port is a 64-bit program, so the far-render-distance warning never shows
        for (i, &o) in Self::SLOTS.iter().enumerate() {
            let i = i as i32;
            let (x, y) = (w2 - 155 + i % 2 * 160, height / 7 + 24 * (i >> 1));
            if o == Opt::FramerateLimit {
                // the Max Framerate slider in place of vanilla's three-way button: a slider of the `fps_limit` key
                let limit = crate::fps_slider::shown();
                let text = crate::fps_slider::text(&ctx.lang.translate("options.framerateLimit"), limit);
                self.base.buttons.push(Button::slider(o.id(), x, y, &text, crate::fps_slider::pos_of(limit)));
                continue;
            }
            self.base.buttons.push(option_widget(ctx, o, x, y));
        }
        if crate::options::vanilla_menus() {
            self.base.buttons.push(Button::new(200, w2 - 100, h6 + 168, &ctx.lang.translate("gui.done")));
        } else {
            // the row below the grid holds the Rust Graphics... / Done split, as Options has Extensions... / Done
            self.base.buttons.push(Button::sized(Self::RUST_GRAPHICS, w2 - 152, h6 + 168, 150, 20, "Rust Graphics..."));
            self.base.buttons.push(Button::sized(200, w2 + 2, h6 + 168, 150, 20, &ctx.lang.translate("gui.done")));
        }
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        render_background(ctx, self.base.width, self.base.height);
        gui::draw_centered_string(ctx, &self.title.clone(), self.base.width / 2, 20, 16777215);
        self.base.render_buttons(ctx, mouse_x, mouse_y);
        let hovered = self.base.buttons.iter().find(|b| mouse_x >= b.x && mouse_y >= b.y && mouse_x < b.x + b.width && mouse_y < b.y + b.height).map(|b| b.id);
        if let Some(text) = hovered.and_then(Self::tip) {
            crate::settings_screens::draw_tooltip(ctx, &text, mouse_x, mouse_y, self.base.width, self.base.height);
        }
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        for id in self.base.clicked(ctx, mouse_x, mouse_y, button) {
            let scale = ctx.options.gui_scale;
            cycle_option(ctx, &mut self.base, id);
            if id == 200 {
                ctx.options.save();
                return crate::settings_screens::done_action();
            }
            if let Some(page) = Self::opens(id) {
                ctx.options.save();
                return Action::Open(Box::new(crate::settings_screens::SettingsScreen::page(page)));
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

    /// `screen:done` / `screen:rust` (`MC_MENU_DO`, scripted runs): a click on Done / "Rust Graphics..."; `screen:rd=0.5` puts the render distance
    /// slider's knob there.
    fn script_screen(&mut self, ctx: &mut Ctx, what: &str) -> Option<Action> {
        if let Some(pos) = what.strip_prefix("rd=").and_then(|p| p.trim().parse::<f32>().ok()) {
            ctx.options.set_float(Opt::RenderDistance, pos);
            let message = ctx.options.get_as_string(Opt::RenderDistance, &ctx.lang);
            let b = self.base.button(Opt::RenderDistance.id());
            b.slider = Some(pos);
            b.message = message;
            return Some(Action::None);
        }
        let id = match what.to_ascii_lowercase().as_str() {
            "done" => 200,
            "rust" => Self::RUST_GRAPHICS,
            _ => {
                eprintln!("[client] screen:{what}: Video Settings has only the steps `done`, `rust` and `rd=<0..1>`");
                return Some(Action::None);
            }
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
    fn video_settings_is_vanilla_fourteen_in_vanilla_order() {
        let s = VideoOptionsScreen::SLOTS;
        assert_eq!(s.len(), 14);
        assert_eq!(s[1], Opt::RenderDistance);
        assert_eq!(s[3], Opt::FramerateLimit);
        assert_eq!(s[4], Opt::Anaglyph);
        assert_eq!(s[7], Opt::AdvancedOpengl);
        assert_eq!(s[13], Opt::EnableVsync);
        let mut ids: Vec<i32> = s.iter().map(|o| o.id()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 14, "every vanilla button once");
        assert!(Opt::RenderDistance.is_float() && !Opt::FramerateLimit.is_float());
    }

    #[test]
    fn rust_graphics_opens_the_video_page_and_done_goes_back() {
        assert_eq!(VideoOptionsScreen::opens(VideoOptionsScreen::RUST_GRAPHICS), Some(mc_settings::UiPage::Graphics));
        assert!(VideoOptionsScreen::SLOTS.iter().all(|o| VideoOptionsScreen::opens(o.id()).is_none()));
        assert!(Opt::by_id(VideoOptionsScreen::RUST_GRAPHICS).is_none());
        assert!(matches!(crate::settings_screens::done_action(), Action::Back));
    }

    #[test]
    fn render_distance_presets_release_their_key() {
        // the render distance: a preset distance removes the key (the override is released), an exact one is written
        assert_eq!(crate::gfx_options::render_distance_edit(8, false, false).2, None);
        assert_eq!(crate::gfx_options::render_distance_edit(5, false, false).2.as_deref(), Some("5"));
    }

    #[test]
    fn tooltips_are_option_hints_only() {
        // (the test process has no settings file: Option Hints is off, so no hover text)
        assert!(VideoOptionsScreen::tip(Opt::RenderDistance.id()).is_none());
        assert!(VideoOptionsScreen::tip(VideoOptionsScreen::RUST_GRAPHICS).is_none());
    }
}

/// Which of the Rust client's own key rows are listed (the switches of their extensions).
#[derive(Clone, Copy)]
struct ExtKeys {
    zoom: bool,
    orbit: bool,
    voice: bool,
    sort: bool,
}

/// The indexes of `options.keys` the Controls screen lists (see `ControlsScreen::rows`), in order.
fn listed_keys(total: usize, vanilla_menus: bool, on: ExtKeys) -> Vec<usize> {
    (0..total)
        .filter(|&i| {
            if i < 14 {
                true
            } else if vanilla_menus {
                false
            } else if i == crate::zoom::KEY_INDEX {
                on.zoom
            } else if i == crate::light_overlay::KEY_INDEX {
                true
            } else if i == crate::orbit_cam::KEY_INDEX {
                on.orbit
            } else if i == crate::ragdoll::KEY_INDEX || i == crate::hires_shot::KEY_INDEX {
                // (the ragdoll key, RAGDOLL, and the High-Res Screenshot key, HIRES-SHOT: no setting turns them off, so they are always listed outside the
                // parity menus)
                true
            } else if (crate::voice::KEY_INDEX..=crate::voice::SCREEN_KEY_INDEX).contains(&i) {
                on.voice
            } else {
                on.sort
            }
        })
        .collect()
}

#[cfg(test)]
mod controls_rows_tests {
    use super::*;

    const OFF: ExtKeys = ExtKeys { zoom: false, orbit: false, voice: false, sort: false };

    #[test]
    fn every_page_and_done_fit_a_240_pixel_screen() {
        let total = crate::hires_shot::KEY_INDEX + 1;
        let all = listed_keys(total, false, ExtKeys { zoom: true, orbit: true, voice: true, sort: true });
        assert_eq!(ControlsScreen::pages(all.len()), 2);
        assert_eq!(ControlsScreen::pages(14), 1);
        for len in [14, 16, all.len()] {
            let (top, pitch, done) = (ControlsScreen::top(len, 240), ControlsScreen::pitch(len), ControlsScreen::done_y(len, 240));
            let per_page = ControlsScreen::PAGE.min(len);
            let last_line = (per_page as i32 - 1) / 2;
            assert!(top + pitch * last_line + 20 <= done, "the rows run into Done with {len} keys");
            assert!(done + 20 <= 240, "Done is off a 240 px screen with {len} keys");
        }
    }

    #[test]
    fn a_key_of_an_extension_that_is_off_is_not_listed() {
        let total = crate::hires_shot::KEY_INDEX + 1;
        // everything off: vanilla's fourteen, the light overlay key (it turns the overlay on, so it is always of use), the ragdoll key and the
        // High-Res Screenshot key
        let rows = listed_keys(total, false, OFF);
        assert_eq!(rows.len(), 17);
        assert_eq!(rows[14], crate::light_overlay::KEY_INDEX);
        assert_eq!(rows[15], crate::ragdoll::KEY_INDEX);
        assert_eq!(rows[16], crate::hires_shot::KEY_INDEX);
        // each extension brings back its own keys
        assert!(listed_keys(total, false, ExtKeys { zoom: true, ..OFF }).contains(&crate::zoom::KEY_INDEX));
        assert!(listed_keys(total, false, ExtKeys { orbit: true, ..OFF }).contains(&crate::orbit_cam::KEY_INDEX));
        let voice = listed_keys(total, false, ExtKeys { voice: true, ..OFF });
        assert!([crate::voice::KEY_INDEX, crate::voice::WHISPER_KEY_INDEX, crate::voice::SCREEN_KEY_INDEX].iter().all(|k| voice.contains(k)));
        let sort = listed_keys(total, false, ExtKeys { sort: true, ..OFF });
        assert!(sort.contains(&crate::inv_sort::KEY_INDEX) && sort.contains(&crate::inv_sort::DEPOSIT_KEY_INDEX));
        // all on: every key
        assert_eq!(listed_keys(total, false, ExtKeys { zoom: true, orbit: true, voice: true, sort: true }), (0..total).collect::<Vec<_>>());
        // the parity mode lists vanilla's fourteen whatever is on
        assert_eq!(listed_keys(total, true, ExtKeys { zoom: true, orbit: true, voice: true, sort: true }), (0..14).collect::<Vec<_>>());
    }
}

pub struct ControlsScreen {
    base: Base,
    title: String,
    selected: i32,
    page: usize,
}

impl ControlsScreen {
    /// The key rows per page: sixteen (eight rows of two). More keys than that are paged (Previous / Next beside Done), so the rows and Done stay
    /// inside a 240 px screen (GUI scale 2 at 854x480). Vanilla's fourteen and the sixteen of the default extension keys fit on one page.
    const PAGE: usize = 16;

    pub fn new() -> Self {
        Self { base: Base::default(), title: "Controls".into(), selected: -1, page: 0 }
    }

    fn pages(len: usize) -> usize {
        len.div_ceil(Self::PAGE).max(1)
    }

    /// The rows of page `page` (the last page may be short).
    fn page_rows(rows: &[usize], page: usize) -> &[usize] {
        let start = (page * Self::PAGE).min(rows.len());
        &rows[start..(start + Self::PAGE).min(rows.len())]
    }

    /// The key bindings listed, as indexes into `options.keys`: vanilla's fourteen, then (not in the parity mode, `options::vanilla_menus`) the Rust client's own
    /// keys, each only while the extension it belongs to is on: zoom (`zoom_key`), the light overlay (always: the key turns the overlay on), the orbit camera
    /// (`orbit_cam`), the three voice keys (`voice_enabled`), the sort and deposit keys (`inv_sort`). A hidden key keeps its binding in the options file.
    fn rows(ctx: &Ctx) -> Vec<usize> {
        listed_keys(
            ctx.options.keys.len(),
            crate::options::vanilla_menus(),
            ExtKeys {
                zoom: crate::gfx_options::zoom_key(),
                orbit: crate::orbit_cam::params().enabled,
                voice: crate::voice::Settings::current().enabled,
                sort: crate::inv_sort::enabled(),
            },
        )
    }

    /// The rows' vertical pitch: vanilla's 24, or 21 on a paged list (eight rows of two at 24 would put Done past 240 px).
    fn pitch(len: usize) -> i32 {
        if len > 16 { 21 } else { 24 }
    }

    /// The top of the rows: vanilla's `height / 6`; with the zoom and light overlay keys (sixteen rows, eight of two) that puts Done at 252 px,
    /// past a 240 px screen (GUI scale 2 at 854x480), so those rows start 12 px higher (Options' `height / 6 - 12`): Done ends at 240.
    /// Vanilla's own fourteen keys keep vanilla's top.
    fn top(len: usize, height: i32) -> i32 {
        if len > 14 { height / 6 - 12 } else { height / 6 }
    }

    /// The y of Done: the row after the last one (vanilla: 168 past the top with fourteen keys), or after a full page of eight rows when paged,
    /// so Done does not move between pages.
    fn done_y(len: usize, height: i32) -> i32 {
        let lines = if len > 16 { 8 } else { (len as i32 + 1) / 2 };
        Self::top(len, height) + Self::pitch(len) * lines
    }

    /// The label of key `i`: its name translated ("Zoom" and "Light Overlay" for the Rust client's own keys, which no language file knows).
    fn label(ctx: &Ctx, i: usize) -> String {
        match ctx.options.keys[i].name {
            crate::ragdoll::KEY_NAME => "Ragdoll".to_string(),
            crate::hires_shot::KEY_NAME => "High-Res Screenshot".to_string(),
            "key.zoom" => "Zoom".to_string(),
            crate::light_overlay::KEY_NAME => "Light Overlay".to_string(),
            crate::inv_sort::KEY_NAME => "Sort".to_string(),
            crate::inv_sort::DEPOSIT_KEY_NAME => "Deposit".to_string(),
            crate::orbit_cam::KEY_NAME => "Orbit Camera".to_string(),
            crate::voice::KEY_NAME => "Push to Talk".to_string(),
            crate::voice::WHISPER_KEY_NAME => "Whisper".to_string(),
            crate::voice::SCREEN_KEY_NAME => "Voice Chat".to_string(),
            name => ctx.lang.translate(name),
        }
    }

    fn bound_name(ctx: &Ctx, i: usize) -> String {
        let code = ctx.options.keys[i].code;
        if ctx.options.keys[i].name == crate::hires_shot::KEY_NAME {
            return crate::hires_shot::key_text(code, &|c| GameOptions::key_name(c, &ctx.lang));
        }
        crate::voice::key_text(code, GameOptions::key_name(code, &ctx.lang))
    }

    /// The message of every key button (a button's id is its key's index, its place in `buttons` is its row).
    fn refresh(&mut self, ctx: &Ctx) {
        for b in self.base.buttons.iter_mut().filter(|b| b.id < 200) {
            b.message = Self::bound_name(ctx, b.id as usize);
        }
    }

    fn button_of(&mut self, key: usize) -> Option<&mut Button> {
        self.base.buttons.iter_mut().find(|b| b.id == key as i32)
    }

    /// The buttons of the page shown: its key rows, Done, and Previous / Next when the list is paged.
    fn build(&mut self, ctx: &Ctx) {
        let rows = Self::rows(ctx);
        let len = rows.len();
        self.page = self.page.min(Self::pages(len) - 1);
        let (width, height) = (self.base.width, self.base.height);
        let x = width / 2 - 155;
        let top = Self::top(len, height);
        let pitch = Self::pitch(len);
        self.base.buttons.clear();
        for (row, &i) in Self::page_rows(&rows, self.page).iter().enumerate() {
            let n = row as i32;
            let name = Self::bound_name(ctx, i);
            self.base.buttons.push(Button::sized(i as i32, x + n % 2 * 160, top + pitch * (n >> 1), 70, 20, &name));
        }
        let done = Self::done_y(len, height);
        self.base.buttons.push(Button::new(200, width / 2 - 100, done, &ctx.lang.translate("gui.done")));
        if Self::pages(len) > 1 {
            self.base.buttons.push(Button::sized(201, x, done, 20, 20, "<"));
            self.base.buttons.push(Button::sized(202, x + 290, done, 20, 20, ">"));
        }
    }

    fn bind(&mut self, ctx: &mut Ctx, code: i32) {
        let i = self.selected as usize;
        ctx.options.keys[i].code = code;
        ctx.options.save();
        if let Some(b) = self.button_of(i) {
            b.message = Self::bound_name(ctx, i);
        }
        self.selected = -1;
    }
}

impl Screen for ControlsScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        self.title = ctx.lang.translate("controls.title");
        self.build(ctx);
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        render_background(ctx, self.base.width, self.base.height);
        gui::draw_centered_string(ctx, &self.title.clone(), self.base.width / 2, 20, 16777215);
        let x = self.base.width / 2 - 155;
        let rows = Self::rows(ctx);
        let len = rows.len();
        for (row, &i) in Self::page_rows(&rows, self.page).iter().enumerate() {
            let code = ctx.options.keys[i].code;
            // (a key with no binding, code 0, clashes with nothing; a key of an extension that is off is not listed and clashes with nothing)
            let clash = code != crate::voice::NO_KEY && rows.iter().any(|&j| j != i && ctx.options.keys[j].code == code);
            let message = if self.selected == i as i32 {
                "\u{a7}f> \u{a7}e??? \u{a7}f<".into()
            } else if clash {
                format!("\u{a7}c{}", Self::bound_name(ctx, i))
            } else {
                Self::bound_name(ctx, i)
            };
            if let Some(b) = self.button_of(i) {
                b.message = message;
            }
            let k = row as i32;
            let label = Self::label(ctx, i);
            gui::draw_string(ctx, &label, x + k % 2 * 160 + 70 + 6, Self::top(len, self.base.height) + Self::pitch(len) * (k >> 1) + 7, -1);
        }
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        if self.selected >= 0 {
            // (the High-Res Screenshot key is a keyboard key, with Shift or without: a mouse button leaves the row waiting)
            if ctx.options.keys[self.selected as usize].name != crate::hires_shot::KEY_NAME {
                self.bind(ctx, -100 + button);
            }
            return Action::None;
        }
        for id in self.base.clicked(ctx, mouse_x, mouse_y, button) {
            self.refresh(ctx);
            if id == 200 {
                return Action::Back;
            }
            if id == 201 || id == 202 {
                let pages = Self::pages(Self::rows(ctx).len());
                self.page = if id == 201 { self.page.saturating_sub(1) } else { (self.page + 1).min(pages - 1) };
                self.build(ctx);
                return Action::None;
            }
            self.selected = id;
            if let Some(b) = self.button_of(id as usize) {
                b.message = format!("> {} <", Self::bound_name(ctx, id as usize));
            }
        }
        Action::None
    }

    fn key_pressed(&mut self, ctx: &mut Ctx, _chr: char, key: i32) -> Action {
        if self.selected >= 0 {
            // (Escape takes the binding off a voice key that has no default; on any other key it binds Escape, as in vanilla)
            let name = ctx.options.keys[self.selected as usize].name;
            let unbind = key == crate::keys::ESCAPE && (crate::voice::unbindable(name) || crate::ragdoll::unbindable(name) || crate::hires_shot::unbindable(name));
            if name == crate::hires_shot::KEY_NAME && !unbind {
                // (High-Res Screenshot: a combination, so Shift or Control on their own only start it; the key after them is bound with Shift if it is held)
                let shift = ctx.shift || ctx.keys_down.contains(&42) || ctx.keys_down.contains(&54);
                if let Some(code) = crate::hires_shot::binding_of_press(key, shift) {
                    self.bind(ctx, code);
                }
                return Action::None;
            }
            self.bind(ctx, if unbind { crate::voice::NO_KEY } else { key });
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
