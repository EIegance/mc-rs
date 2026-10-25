//! The in-game Extensions screens (slice SET-3; **not vanilla**, an extension of the client): Options > "Extensions..." opens the hub, a grid of
//! category buttons (Video, Performance, Low-End, Music & Sounds, Quality of Life, Gameplay, Advanced); each opens a page of option buttons, and
//! a page's "..." buttons open its sub-pages. Done goes up one level. Music & Sounds is also a button of Options (decision 5b.2).
//!
//! Every screen is built from the `mc-settings` registry, the one table of the non-vanilla options (`settings_model.rs` holds what a button shows
//! and does, this file the drawing and the live options): a registry row is a button in vanilla's style (the dirt background, a 2-column grid of
//! 150 px option buttons and sliders, the vanilla font). Each page has a Defaults button left of Done that asks "Reset <page> to the defaults?"
//! (vanilla's confirm screen) and sets the page's rows, not its sub-pages', back to their defaults.
//!
//! The rows of the Vulkan renderer are greyed while OpenGL runs (the status line says `Needs the Vulkan renderer.`) and left out of a build
//! that has no Vulkan. Hover text (the registry's one sentence) shows only with Option Hints on; the status lines `Restart to apply: X` and
//! `Applies to the next world: X` always show. An edit applies at once where the option can (`gfx_options::edit_many`, `ext_options::edit`) and
//! is written to `rust-extensions.txt`, which the launcher reads back.

use std::collections::HashMap;

use mc_settings::{Apply, Control, PageId, Setting};

use crate::gui::{self, Button};
use crate::options_screens::wrap;
use crate::screen::{render_background, Action, Base, ConfirmScreen, Screen};
use crate::settings_model::{self as model, Edit, Env, Item, Values};
use crate::{ext_options, gfx_options, settings_store, Ctx};

const DONE: i32 = 200;
/// The Defaults button of a page.
const DEFAULTS: i32 = 201;
/// The buttons of the grid are `ITEM_ID + index` (clear of the ids of the game's options, `Opt::by_id`).
const ITEM_ID: i32 = 1000;
/// The id of the "Reset ...?" confirm screen.
const RESET_ID: i32 = 7001;

// ---- the options now --------------------------------------------------------------------------------------------------------------------

/// Which renderer this build has and runs.
pub fn env() -> Env {
    Env { vulkan_built: gfx_options::vulkan_built(), vulkan_running: gfx_options::vulkan_running(), perf_layer_build: cfg!(feature = "perf-layer") }
}

/// Every registry key's word in the options now.
pub fn snapshot() -> Values {
    let mut v = snapshot_of(&gfx_options::current(), &ext_options::current(), settings_store::option_hints());
    // (the keys that have no typed view are read from the store: the file's word, else the default of `snapshot_of`)
    for key in STORE_KEYS {
        if let Some(w) = settings_store::with(|s| s.effective(key, &|name| std::env::var(name).ok())) {
            v.0.insert((*key).to_string(), w);
        }
    }
    v
}

/// The keys whose value the options screens read from the settings store itself (no typed view): the inventory sorting rows.
const STORE_KEYS: &[&str] = &["inv_sort", "inv_sort_chest", "inv_sort_speed"];

/// The words of the graphics options, the extension options and Option Hints.
pub fn snapshot_of(gfx: &gfx_options::GfxOptions, ext: &ext_options::ExtOptions, option_hints: bool) -> Values {
    let mut m: HashMap<String, String> = gfx_options::entries(gfx).into_iter().collect();
    for k in ext_options::KEYS {
        if let Some(v) = ext.get(k) {
            m.insert((*k).to_string(), v);
        }
    }
    m.insert("option_hints".to_string(), if option_hints { "on" } else { "off" }.to_string());
    // (their defaults; `snapshot` puts the store's words over them)
    for key in STORE_KEYS {
        if let Some(d) = mc_settings::setting(key).and_then(|s| s.default_value(false, cfg!(feature = "perf-layer"))) {
            m.insert((*key).to_string(), d.to_string());
        }
    }
    Values(m)
}

/// The keys changed in this run that only a restart applies, and the ones only the next world applies.
fn pending() -> (Vec<&'static str>, Vec<&'static str>) {
    let mut restart = gfx_options::pending_restart();
    restart.extend(ext_options::pending_restart());
    let (start, now) = (ext_options::start(), ext_options::current());
    let world = settings_store::keys_applying(Apply::NextWorld).into_iter().filter(|k| ext_options::KEYS.contains(k) && start.get(k) != now.get(k)).collect();
    (restart, world)
}

/// Applies edits as the screens do: the live options change at once and the file is written (the extension keys at once, the graphics keys when
/// the options are saved). The render distance also moves `viewDistance` of options.txt to the nearest preset, as the slider of Video Settings does
/// (the caller saves the options).
pub fn apply(ctx: &mut Ctx, edits: &[(&'static Setting, Edit)], env: Env) {
    let mut gfx: Vec<(&str, Option<String>)> = Vec::new();
    for (s, edit) in edits {
        let word = match edit {
            Edit::Set(w) => Some(w.clone()),
            Edit::Remove => None,
            Edit::Default => s.default_value(env.vulkan_running, env.perf_layer_build).map(str::to_string),
        };
        if s.key == "option_hints" {
            settings_store::with(|st| st.set(s.key, word.as_deref()));
            settings_store::save_if_dirty();
        } else if ext_options::KEYS.contains(&s.key) {
            if let Some(w) = &word {
                ext_options::edit(s.key, w);
            }
        } else if let (true, Some(n)) = (s.key.starts_with("render_distance"), word.as_deref().and_then(|w| w.parse::<i32>().ok())) {
            eprintln!("[client] graphics option {} = {n}", s.key);
            let chunks = gfx_options::set_render_distance(n);
            ctx.options.view_distance = gfx_options::nearest_preset(chunks);
        } else {
            eprintln!("[client] graphics option {} = {}", s.key, word.as_deref().unwrap_or("(removed)"));
            gfx.push((s.key, word));
        }
    }
    if !gfx.is_empty() {
        let edits: Vec<(&str, Option<&str>)> = gfx.iter().map(|(k, v)| (*k, v.as_deref())).collect();
        gfx_options::edit_many(&edits);
    }
}

/// The custom screen a `Control::Editor(name)` row opens.
pub fn editor(name: &str) -> Box<dyn Screen> {
    match name {
        "inv_sort" => Box::new(crate::inv_sort_screen::InvSortScreen::new()),
        other => panic!("the editor {other:?} is not ported"),
    }
}

// ---- layout -----------------------------------------------------------------------------------------------------------------------------

/// The place of the k-th button of the grid: two columns of 150 px buttons, 24 px apart, from `height / 6 - 12`.
pub fn slot(width: i32, height: i32, k: usize) -> (i32, i32) {
    (width / 2 - 155 + k as i32 % 2 * 160, height / 6 - 12 + 24 * (k as i32 >> 1))
}

/// What Done does on every screen of the tree: back one screen. A page opened from Video Settings (its "Rust Graphics..." button) returns to
/// Video Settings; the hub returns to Options.
pub fn done_action() -> Action {
    Action::Back
}

/// `(x, y, width)` of a bottom row button.
pub type Rect = (i32, i32, i32);

/// Defaults (left) and Done (right) of a page; Done alone, centred, on the hub. `(x, y, width)` each.
pub fn bottom_row(width: i32, height: i32, defaults: bool) -> (Option<Rect>, Rect) {
    let y = height / 6 + 168;
    if defaults {
        (Some((width / 2 - 155, y, 150)), (width / 2 + 5, y, 150))
    } else {
        (None, (width / 2 - 100, y, 200))
    }
}

// ---- the screen -------------------------------------------------------------------------------------------------------------------------

/// One screen of the Extensions tree: the hub, or a page.
pub struct SettingsScreen {
    base: Base,
    page: Option<PageId>,
    env: Env,
    items: Vec<Item>,
    values: Values,
    /// The edit the slider being dragged made last (so a held knob does not apply the same notch every frame).
    last_edit: Option<(usize, Edit)>,
    /// The options' epochs the buttons were made from.
    seen: (u64, u64),
}

impl SettingsScreen {
    /// The hub: Options > Extensions....
    pub fn hub() -> Self {
        Self { base: Base::default(), page: None, env: env(), items: Vec::new(), values: Values::default(), last_edit: None, seen: (0, 0) }
    }

    /// A page of the tree.
    pub fn page(id: PageId) -> Self {
        Self { page: Some(id), ..Self::hub() }
    }

    /// The screen named `name` (`--open ext:<name>`, the scene key `optgui=ext:<name>:..`): the hub, a page by title (`video`, `frame rate`, `qol`,
    /// `music`, ...) the fog curve editor (`curve`) or a screen of the sorting editor (`sorteditor:..`, `sortitems`, ...: `inv_sort_screen::named`).
    pub fn named(name: &str) -> Option<Box<dyn Screen>> {
        match name.trim().to_ascii_lowercase().as_str() {
            "" | "hub" | "ext" | "extensions" => Some(Box::new(Self::hub())),
            "curve" => Some(Box::new(crate::fog_curve_screen::FogCurveScreen::new())),
            n => crate::inv_sort_screen::named(n).or_else(|| model::parse_page(n).map(|p| Box::new(Self::page(p)) as Box<dyn Screen>)),
        }
    }

    fn title(&self) -> &'static str {
        self.page.map_or("Extensions", |p| mc_settings::page(p).title)
    }

    /// Texts, states and knobs of the buttons from the options now.
    fn refresh(&mut self) {
        self.values = snapshot();
        self.seen = (gfx_options::epoch(), ext_options::epoch());
        let (env, values) = (self.env, &self.values);
        for (i, item) in self.items.iter().enumerate() {
            let b = self.base.button(ITEM_ID + i as i32);
            b.message = model::item_text(item, env, values);
            if let Item::Setting(s) = item {
                b.active = !model::greyed(s, env, values);
                if model::is_slider(s) && !b.dragging {
                    b.slider = Some(model::slider_pos(s, env, values));
                }
            }
        }
    }

    /// A slider's knob moved: its notch is set.
    fn slider_moved(&mut self, ctx: &mut Ctx, i: usize) {
        let Item::Setting(s) = self.items[i] else { return };
        let Some(pos) = self.base.button(ITEM_ID + i as i32).slider else { return };
        let Some((t, edit)) = model::slider_edit(s, self.env, pos) else { return };
        let now = self.values.get(t.key);
        let same = match &edit {
            Edit::Set(w) => now == Some(w.as_str()),
            Edit::Remove => now.is_none(),
            Edit::Default => false,
        };
        if same || self.last_edit.as_ref() == Some(&(i, edit.clone())) {
            return;
        }
        apply(ctx, &[(t, edit.clone())], self.env);
        self.last_edit = Some((i, edit));
        self.refresh();
    }

    /// The sliders being dragged follow the pointer (before they draw, so their text is the new value's).
    fn drive_sliders(&mut self, ctx: &mut Ctx, mouse_x: i32) {
        for i in 0..self.items.len() {
            let b = self.base.button(ITEM_ID + i as i32);
            if b.slider.is_some() && b.dragging {
                b.slider = Some(((mouse_x - (b.x + 4)) as f32 / (b.width - 8) as f32).clamp(0.0, 1.0));
                self.slider_moved(ctx, i);
            }
        }
    }

    /// The hover text of a button (only with Option Hints on).
    fn tip(&self, id: i32) -> Option<&'static str> {
        let item = self.items.get(usize::try_from(id - ITEM_ID).ok()?)?;
        model::tooltip(item, &self.values)
    }

    /// The status lines above the bottom row.
    fn status(&self) -> Vec<(String, i32)> {
        let Some(page) = self.page else { return Vec::new() };
        let (restart, world) = pending();
        let mut lines: Vec<(String, i32)> = model::status_lines(page, self.env, &restart, &world)
            .into_iter()
            .map(|l| {
                let color = if l.starts_with("Needs") { 10526880 } else { 16777045 };
                (l, color)
            })
            .collect();
        if !gfx_options::has_file() && lines.len() < 3 {
            lines.push(("No settings file: changes last until the game closes.".to_string(), 10526880));
        }
        lines
    }
}

impl Screen for SettingsScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        self.env = env();
        self.items = match self.page {
            Some(p) => model::page_items(p, self.env),
            None => model::hub_items(self.env),
        };
        for (k, item) in self.items.iter().enumerate() {
            let (x, y) = slot(width, height, k);
            let id = ITEM_ID + k as i32;
            self.base.buttons.push(match item {
                Item::Setting(s) if model::is_slider(s) => Button::slider(id, x, y, "", 0.0),
                _ => Button::option(id, x, y, ""),
            });
        }
        // (a page of nothing but "..." buttons has no row to reset)
        let resets = self.page.is_some_and(|p| !model::reset_edits(p, self.env).is_empty());
        let (defaults, done) = bottom_row(width, height, resets);
        if let Some((x, y, w)) = defaults {
            self.base.buttons.push(Button::sized(DEFAULTS, x, y, w, 20, "Defaults"));
        }
        self.base.buttons.push(Button::sized(DONE, done.0, done.1, done.2, 20, &ctx.lang.translate("gui.done")));
        self.refresh();
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        if self.seen != (gfx_options::epoch(), ext_options::epoch()) {
            self.refresh();
        }
        render_background(ctx, self.base.width, self.base.height);
        gui::draw_centered_string(ctx, self.title(), self.base.width / 2, 20, 16777215);
        self.drive_sliders(ctx, mouse_x);
        self.base.render_buttons(ctx, mouse_x, mouse_y);
        // the status lines above the bottom row
        let lines: Vec<(String, i32)> = self.status().into_iter().flat_map(|(l, c)| wrap(&ctx.font, &l, self.base.width - 40).into_iter().map(move |w| (w, c))).collect();
        let mut y = self.base.height / 6 + 168 - 4 - 10 * lines.len() as i32;
        for (line, color) in lines {
            gui::draw_centered_string(ctx, &line, self.base.width / 2, y, color);
            y += 10;
        }
        // the hover text (also of a greyed button)
        let hovered = self.base.buttons.iter().find(|b| mouse_x >= b.x && mouse_y >= b.y && mouse_x < b.x + b.width && mouse_y < b.y + b.height).map(|b| b.id);
        if let Some(text) = hovered.and_then(|id| self.tip(id)) {
            draw_tooltip(ctx, text, mouse_x, mouse_y, self.base.width, self.base.height);
        }
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        for id in self.base.clicked(ctx, mouse_x, mouse_y, button) {
            match id {
                DONE => {
                    ctx.options.save();
                    return done_action();
                }
                DEFAULTS => {
                    let t = |k: &str| ctx.lang.translate(k);
                    return Action::Open(Box::new(ConfirmScreen::new(format!("Reset {} to the defaults?", self.title()), String::new(), t("gui.yes"), t("gui.cancel"), RESET_ID)));
                }
                _ => {}
            }
            let i = (id - ITEM_ID) as usize;
            match self.items[i] {
                Item::Nav(p) => {
                    ctx.options.save();
                    return Action::Open(Box::new(SettingsScreen::page(p.id)));
                }
                Item::Setting(s) if matches!(s.control, Control::FogCurve) => {
                    ctx.options.save();
                    return Action::Open(Box::new(crate::fog_curve_screen::FogCurveScreen::new()));
                }
                Item::Setting(s) if matches!(s.control, Control::Editor(_)) => {
                    ctx.options.save();
                    if let Control::Editor(name) = s.control {
                        return Action::Open(editor(name));
                    }
                }
                Item::Setting(s) if model::is_slider(s) => self.slider_moved(ctx, i),
                Item::Setting(s) => {
                    if let Some((t, edit)) = model::click(s, self.env, &self.values) {
                        apply(ctx, &[(t, edit)], self.env);
                        self.refresh();
                    }
                }
            }
        }
        Action::None
    }

    fn mouse_released(&mut self, ctx: &mut Ctx, _x: i32, _y: i32, button: i32) {
        self.base.released(button);
        if self.last_edit.take().is_some() {
            // (a slider let go saves, as `OptionSliderWidget.mouseReleased` does: the render distance's nearest preset is in options.txt)
            ctx.options.save();
        }
    }

    fn removed(&mut self) {
        gfx_options::save_if_dirty();
    }

    /// The answer of the "Reset ...?" screen: Yes sets the rows of this page back to their defaults.
    fn confirm_result(&mut self, ctx: &mut Ctx, result: bool, id: i32) -> Action {
        if result && id == RESET_ID {
            if let Some(page) = self.page {
                let edits = model::reset_edits(page, self.env);
                eprintln!("[client] settings: {} reset to the defaults ({} keys)", self.title(), edits.len());
                apply(ctx, &edits, self.env);
                ctx.options.save();
            }
        }
        Action::None
    }

    /// `--do screen:NAME` clicks the button whose text starts with NAME (any case); `NAME=0.5` puts a slider's knob there. `Yes` / `Cancel` answer the
    /// reset question (the confirm screen has no steps of its own: ask the page).
    fn script_screen(&mut self, ctx: &mut Ctx, what: &str) -> Option<Action> {
        let (name, pos) = match what.split_once('=') {
            Some((n, p)) => (n, p.trim().parse::<f32>().ok()),
            None => (what, None),
        };
        let lower = name.trim().to_ascii_lowercase();
        let Some((id, cx, cy)) = self.base.buttons.iter().find(|b| b.message.to_ascii_lowercase().starts_with(&lower)).map(|b| (b.id, b.x + b.width / 2, b.y + b.height / 2)) else {
            eprintln!("[client] screen:{what}: no such button on {}", self.title());
            return Some(Action::None);
        };
        if let (Some(pos), true) = (pos, id >= ITEM_ID) {
            self.base.button(id).slider = Some(pos);
            self.slider_moved(ctx, (id - ITEM_ID) as usize);
            self.last_edit = None;
            return Some(Action::None);
        }
        let action = self.mouse_clicked(ctx, cx, cy, 0);
        self.base.released(0);
        Some(action)
    }
}

// ---- text and tooltips (also used by Video Settings) -----------------------------------------------------------------------------------

/// `text` wrapped to `width` pixels: `\n` starts a paragraph, and a colour code (`\u{a7}x`) that opens a paragraph colours each of its lines.
pub fn wrap_paragraphs(font: &crate::font::TextRenderer, text: &str, width: i32) -> Vec<String> {
    let mut lines = Vec::new();
    for para in text.split('\n') {
        let (prefix, body) = if para.starts_with('\u{a7}') && para.chars().count() > 2 {
            let split = para.char_indices().nth(2).map_or(para.len(), |(i, _)| i);
            (&para[..split], &para[split..])
        } else {
            ("", para)
        };
        for l in wrap(font, body, width) {
            lines.push(format!("{prefix}{l}"));
        }
    }
    lines
}

/// A tooltip in the style of the item tooltips (`GuiContainer.renderTooltip`): a dark box with a purple border; `text` is wrapped, `\n` starts a
/// paragraph and a leading `\u{a7}x` colours the paragraph. Placed at the pointer, kept on the screen.
pub fn draw_tooltip(ctx: &mut Ctx, text: &str, mouse_x: i32, mouse_y: i32, width: i32, height: i32) {
    let lines = wrap_paragraphs(&ctx.font, text, (width / 2).clamp(120, 200));
    let w = lines.iter().map(|l| ctx.font.width(l)).max().unwrap_or(0);
    let h = 8 + (lines.len() as i32 - 1) * 10;
    let mut tx = mouse_x + 12;
    let mut ty = mouse_y - 12;
    if tx + w + 4 > width {
        tx = (mouse_x - 16 - w).max(4);
    }
    if ty < 4 {
        ty = 4;
    }
    if ty + h + 6 > height {
        ty = (height - h - 6).max(4);
    }
    let bg = -267386864;
    let fill = |ctx: &mut Ctx, x1: i32, y1: i32, x2: i32, y2: i32, c1: i32, c2: i32| gui::fill_gradient(&mut ctx.tess, 0.0, x1, y1, x2, y2, c1, c2);
    fill(ctx, tx - 3, ty - 4, tx + w + 3, ty - 3, bg, bg);
    fill(ctx, tx - 3, ty + h + 3, tx + w + 3, ty + h + 4, bg, bg);
    fill(ctx, tx - 3, ty - 3, tx + w + 3, ty + h + 3, bg, bg);
    fill(ctx, tx - 4, ty - 3, tx - 3, ty + h + 3, bg, bg);
    fill(ctx, tx + w + 3, ty - 3, tx + w + 4, ty + h + 3, bg, bg);
    let b1 = 1347420415;
    let b2 = (b1 & 16711422) >> 1 | b1 & 0xFF000000u32 as i32;
    fill(ctx, tx - 3, ty - 3 + 1, tx - 3 + 1, ty + h + 3 - 1, b1, b2);
    fill(ctx, tx + w + 2, ty - 3 + 1, tx + w + 3, ty + h + 3 - 1, b1, b2);
    fill(ctx, tx - 3, ty - 3, tx + w + 3, ty - 3 + 1, b1, b1);
    fill(ctx, tx - 3, ty + h + 2, tx + w + 3, ty + h + 3, b2, b2);
    for (i, l) in lines.iter().enumerate() {
        gui::draw_string(ctx, l, tx, ty + 10 * i as i32, -1);
    }
}

#[cfg(test)]
#[path = "settings_screens_tests.rs"]
mod tests;
