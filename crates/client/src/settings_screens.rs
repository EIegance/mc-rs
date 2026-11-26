//! The in-game Extensions screen (slices SET-3 and SET-UI; **not vanilla**, an extension of the client): Options > "Extensions..." opens six big
//! pages (Graphics, Performance, Gameplay, Interface, Backports, World), one tab each. A page is a scrolling list: a yellow header for each
//! category, and under it the rows, each a control in vanilla's style (150 px, the vanilla font) with its description beside it, wrapped, and in
//! front of it on graphics and performance rows a coloured cost tag (`No cost`, `Low cost`, `Saves time` green, `Medium cost` yellow, `High cost`
//! red). A search box above the list filters the rows of all the pages by label and description. Music & Sounds is a window of its own (`sound_screen.rs`), opened from Options
//! (decision 5b.2); Video Settings' "Rust Graphics..." opens the Graphics page. The vanilla Options and Video Settings screens stay vanilla.
//! PERF-ADVANCED: the Performance page keeps what trades quality for speed; every option that gives the same picture faster is on Performance > Advanced
//! (`UiPage::PerfAdvanced`), opened by the Advanced... button between Defaults and Done (its Performance button goes back); it is no tab of its own.
//!
//! The screen is built from the `mc-settings` registry, the one table of the non-vanilla options (`settings_model.rs` holds what a row shows and
//! does, `settings_layout.rs` the geometry and the scrolling, this file the drawing and the live options). Defaults, left of Done, asks "Reset
//! <page> to the defaults?" (vanilla's confirm screen) and sets the page's rows back to their defaults.
//!
//! The rows of the Vulkan renderer are greyed while OpenGL runs (the description says `Needs the Vulkan renderer.`) and left out of a build
//! that has no Vulkan; the status lines `Restart to apply: X` and `Applies to the next world: X` show above the bottom row. An edit applies at
//! once where the option can (`gfx_options::edit_many`, `ext_options::edit`) and is written to `rust-extensions.txt`, which the launcher reads back.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};

use mc_settings::{Apply, Control, Cost, Setting, UiPage, View, SEARCH_PAGES, UI_PAGES};
use render_gl::gl;

use crate::gui::{self, Button};
use crate::options_screens::wrap;
use crate::screen::{render_background, Action, Base, ConfirmScreen, Screen};
use crate::settings_layout::{self as layout, Geometry, Kind, Layout, RowText, Section};
use crate::settings_model::{self as model, Edit, Env, Values};
use crate::widgets::TextField;
use crate::{ext_options, gfx_options, keys, settings_store, Ctx};

const DONE: i32 = 200;
/// The Defaults button of a page.
const DEFAULTS: i32 = 201;
/// The button between Defaults and Done of the Performance page (Advanced...) and of the Advanced page (Performance): PERF-ADVANCED.
const ADVANCED: i32 = 202;
/// The tabs are `TAB_ID + index`.
const TAB_ID: i32 = 300;
/// The controls of the list are `ITEM_ID + index` (clear of the ids of the game's options, `Opt::by_id`).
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
    snapshot_of(&gfx_options::current(), &ext_options::current(), settings_store::option_hints())
}

/// Whether the registry's default of a toggle is on (the word of a row whose file has no line for it).
pub fn registry_default_on(key: &str) -> bool {
    mc_settings::setting(key).and_then(|s| s.default_value(gfx_options::vulkan_running(), cfg!(feature = "perf-layer"))) == Some("on")
}

/// The word of a [`View::Store`] row in a store's map: the file's (or `MC_OPT_<KEY>`'s) word when the row accepts it, else the registry's default.
fn store_word(s: &Setting, file: Option<&str>, env: Env) -> Option<String> {
    let default = s.default_value(env.vulkan_running, env.perf_layer_build);
    match file {
        Some(w) if matches!(s.control, Control::Toggle) => match settings_store::parse_bool(w) {
            Some(b) => Some(if b { "on" } else { "off" }.to_string()),
            None => default.map(str::to_string),
        },
        Some(w) if s.accepts(w) => Some(w.to_string()),
        _ => default.map(str::to_string),
    }
}

/// The words of the graphics options, the extension options and Option Hints; the rows of [`View::Store`] are read from the store.
pub fn snapshot_of(gfx: &gfx_options::GfxOptions, ext: &ext_options::ExtOptions, option_hints: bool) -> Values {
    let mut m: HashMap<String, String> = gfx_options::entries(gfx).into_iter().collect();
    for k in ext_options::KEYS {
        if let Some(v) = ext.get(k) {
            m.insert((*k).to_string(), v);
        }
    }
    // (the rows no typed view holds: the store's word, or the registry's default when the file says nothing)
    let env = env();
    for s in mc_settings::SETTINGS.iter().filter(|s| s.view == View::Store) {
        let file = settings_store::with(|st| st.effective(s.key, &|name| std::env::var(name).ok()));
        if let Some(w) = store_word(s, file.as_deref(), env) {
            m.insert(s.key.to_string(), w);
        }
    }
    m.insert("option_hints".to_string(), if option_hints { "on" } else { "off" }.to_string());
    // (the modules whose words are cleaned up by their own parsers)
    m.extend(crate::inv_sort::words());
    m.extend(crate::mouse_tweaks::words());
    m.extend(crate::orbit_cam::words());
    m.extend(crate::voice::words());
    m.extend(crate::lod_cfg::words());
    m.extend(crate::backport::words());
    m.insert(crate::hires_shot::SETTING.to_string(), crate::hires_shot::word());
    Values(m)
}

/// The words of the [`View::Store`] rows in a store's file (the start of the run: what the rows said when the game opened).
fn store_words(map: &HashMap<String, String>, env: Env) -> HashMap<&'static str, Option<String>> {
    mc_settings::SETTINGS.iter().filter(|s| s.view == View::Store).map(|s| (s.key, store_word(s, map.get(s.key).map(String::as_str), env))).collect()
}

/// What the last world (or server connection) opened in this run applied: the extension options and the store words at that moment. `None`
/// until a world opens. The next-world line compares against it, so a change a world already applied no longer waits for "the next world".
type WorldBase = (ext_options::ExtOptions, HashMap<&'static str, Option<String>>);
static WORLD_BASE: std::sync::Mutex<Option<WorldBase>> = std::sync::Mutex::new(None);

/// A world or a server connection opens now: every next-world option as it stands is applied, so the line "Applies to the next world" starts over
/// from these words.
pub fn world_applied() {
    // (unit tests share the process-wide options and edit them in parallel: a world a test opens is not a baseline for the others)
    if cfg!(test) {
        return;
    }
    *WORLD_BASE.lock().unwrap_or_else(|e| e.into_inner()) = Some(world_base_now());
}

/// The words as they stand now (what a world opened now applies).
fn world_base_now() -> WorldBase {
    let env = env();
    (ext_options::current(), settings_store::with(|st| store_words(st.map(), env)))
}

/// The keys changed in this run that only a restart applies, and the ones only the next world applies. Every row counts, whichever part of the
/// client holds its word: the extension options against their start (restart) or against the last opened world (next world), the other store
/// rows against the file as it was when the game opened (restart) or when the last world opened (next world).
fn pending() -> (Vec<&'static str>, Vec<&'static str>) {
    let base = WORLD_BASE.lock().unwrap_or_else(|e| e.into_inner()).clone();
    pending_since(base)
}

/// [`pending`] with the words of the last opened world given (`None`: no world opened in this run, the start's words count).
fn pending_since(base: Option<WorldBase>) -> (Vec<&'static str>, Vec<&'static str>) {
    let mut restart = gfx_options::pending_restart();
    restart.extend(ext_options::pending_restart());
    let now = ext_options::current();
    let world_ext = base.as_ref().map_or_else(ext_options::start, |b| b.0);
    let mut world: Vec<&'static str> = settings_store::keys_applying(Apply::NextWorld).into_iter().filter(|k| ext_options::KEYS.contains(k) && world_ext.get(k) != now.get(k)).collect();
    let env = env();
    let (was, is) = settings_store::with(|st| (store_words(st.start_map(), env), store_words(st.map(), env)));
    let was_world = base.map_or_else(|| was.clone(), |b| b.1);
    for s in mc_settings::SETTINGS.iter().filter(|s| s.view == View::Store) {
        match s.apply {
            Apply::Restart if was.get(s.key) != is.get(s.key) => restart.push(s.key),
            Apply::NextWorld if was_world.get(s.key) != is.get(s.key) => world.push(s.key),
            _ => {}
        }
    }
    (restart, world)
}

/// Applies edits as the screens do: the live options change at once and the file is written (the extension keys at once, the graphics keys when
/// the options are saved). The render distance also moves `viewDistance` of options.txt to the nearest preset, as the slider of Video Settings does
/// (the caller saves the options).
pub fn apply(ctx: &mut Ctx, edits: &[(&'static Setting, Edit)], env: Env) {
    apply_edits(&mut |chunks| ctx.options.view_distance = gfx_options::nearest_preset(chunks), edits, env);
}

/// [`apply`] with the options' view distance behind `set_view_distance` (the part a test has no `Ctx` for). Each row goes where its
/// [`Setting::view`] says.
fn apply_edits(set_view_distance: &mut dyn FnMut(i32), edits: &[(&'static Setting, Edit)], env: Env) {
    let mut gfx: Vec<(&str, Option<String>)> = Vec::new();
    for (s, edit) in edits {
        let word = match edit {
            Edit::Set(w) => Some(w.clone()),
            Edit::Remove => None,
            Edit::Default => s.default_value(env.vulkan_running, env.perf_layer_build).map(str::to_string),
        };
        match s.view {
            View::Store => {
                settings_store::with(|st| st.set(s.key, word.as_deref()));
                settings_store::save_if_dirty();
            }
            View::Ext => {
                if let Some(w) = &word {
                    ext_options::edit(s.key, w);
                }
            }
            View::Gfx => {
                if let (true, Some(n)) = (s.key.starts_with("render_distance"), word.as_deref().and_then(|w| w.parse::<i32>().ok())) {
                    eprintln!("[client] graphics option {} = {n}", s.key);
                    set_view_distance(gfx_options::set_render_distance(n));
                } else {
                    eprintln!("[client] graphics option {} = {}", s.key, word.as_deref().unwrap_or("(removed)"));
                    gfx.push((s.key, word));
                }
            }
            // (a dedicated server's key, a row that opens a screen: nothing in the client to edit)
            View::Server | View::None => {}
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
        "voice" => Box::new(crate::voice::screen::VoiceScreen::new()),
        "gpu_bench" => Box::new(crate::gpu_bench_screen::GpuBenchScreen::new()),
        "hdr_calibrate" => Box::new(crate::hdr_screen::HdrCalibrationScreen::new()),
        "villagers" => Box::new(crate::villager_screen::VillagerScreen::new()),
        other => panic!("the editor {other:?} is not ported"),
    }
}

// ---- layout ----------------------------------------------------------------------------------------------------------------------------

/// What Done does on every screen of the tree: back one screen. A page opened from Video Settings (its "Rust Graphics..." button) returns to
/// Video Settings; the hub returns to Options.
pub fn done_action() -> Action {
    Action::Back
}

// ---- the screen -------------------------------------------------------------------------------------------------------------------------

/// The last page the screen showed this run (the hub opens it again).
static LAST_PAGE: AtomicUsize = AtomicUsize::new(0);

/// The page index in [`UI_PAGES`] (the tab of the page: Performance > Advanced is reached from the Performance tab).
fn page_index(page: UiPage) -> usize {
    UI_PAGES.iter().position(|p| *p == page.tab()).unwrap_or(0)
}

/// The tab text that fits `width` px: the title, else the short form.
pub fn tab_label(page: UiPage, width: i32, measure: &dyn Fn(&str) -> i32) -> &'static str {
    if measure(page.title()) <= width - 6 {
        page.title()
    } else {
        page.short()
    }
}

/// The colour of a cost tag: green for what costs little or saves, yellow for medium, red for high.
pub fn cost_color(cost: Cost) -> i32 {
    match cost {
        Cost::NoCost | Cost::LowCost | Cost::SavesTime => 5636095,
        Cost::MediumCost => 16777045,
        Cost::HighCost => 16733525,
    }
}

/// The sections of the list: one per category of the page, or, for a search, one per page and category of the results; the rows of
/// consecutive results with the same header share it.
pub fn sections_of(rows: &[&'static Setting], searching: bool, env: Env, v: &Values) -> Vec<Section> {
    let mut out: Vec<Section> = Vec::new();
    let mut last: Option<(UiPage, &str)> = None;
    for s in rows {
        let row = RowText { desc: model::description(s, env, v), tag: s.cost.map(Cost::label) };
        if last != Some((s.ui, s.category)) {
            let header = if searching { format!("{}: {}", s.ui.title(), s.category) } else { s.category.to_string() };
            out.push(Section { header, rows: Vec::new() });
            last = Some((s.ui, s.category));
        }
        out.last_mut().expect("a section").rows.push(row);
    }
    out
}

/// The Extensions screen: six big pages of settings, a tab for each, a search over all of them, and for each row the control with its
/// description beside it.
pub struct SettingsScreen {
    /// The tabs, Defaults and Done.
    base: Base,
    /// The controls of the rows (their ids are `ITEM_ID` + the row's number in `rows`).
    list: Base,
    page: UiPage,
    /// The category the list scrolls to when the screen opens.
    jump: Option<&'static str>,
    env: Env,
    /// The rows listed now: the page's, or the search's results.
    rows: Vec<&'static Setting>,
    layout: Layout,
    geo: Geometry,
    values: Values,
    /// The edit the slider being dragged made last (so a held knob does not apply the same notch every frame).
    last_edit: Option<(usize, Edit)>,
    /// The options' epochs the buttons were made from.
    seen: (u64, u64),
    search: TextField,
    query: String,
    scroll: f32,
    /// The scrollbar's thumb is held: the distance from the pointer to the thumb's top.
    bar_drag: Option<i32>,
}

impl SettingsScreen {
    /// The hub: Options > Extensions... (the page it showed last).
    pub fn hub() -> Self {
        Self::page(UI_PAGES[LAST_PAGE.load(Ordering::Relaxed).min(UI_PAGES.len() - 1)])
    }

    /// A page of the screen.
    pub fn page(page: UiPage) -> Self {
        let env = env();
        Self {
            base: Base::default(),
            list: Base::default(),
            page,
            jump: None,
            env,
            rows: Vec::new(),
            layout: Layout::default(),
            geo: layout::geometry(427, 240),
            values: Values::default(),
            last_edit: None,
            seen: (0, 0),
            search: TextField::new(0, 0, 0, 0),
            query: String::new(),
            scroll: 0.0,
            bar_drag: None,
        }
    }

    /// A page, scrolled to a category.
    pub fn at(page: UiPage, category: &'static str) -> Self {
        Self { jump: Some(category), ..Self::page(page) }
    }

    /// The screen named `name` (`--open ext:<name>`, the scene key `optgui=ext:<name>:..`): the hub, a page by title (`graphics`, `performance`,
    /// `gameplay`, `interface`, `backports`, `world`), an old page by name (`video`, `frame rate`, `qol`, `music`, ...: its page scrolled to its first
    /// category), the fog curve editor (`curve`) or a screen of the sorting editor (`sorteditor:..`, `sortitems`, ...: `inv_sort_screen::named`).
    pub fn named(name: &str) -> Option<Box<dyn Screen>> {
        let n = name.trim().to_ascii_lowercase();
        match n.as_str() {
            "" | "hub" | "ext" | "extensions" => return Some(Box::new(Self::hub())),
            "curve" => return Some(Box::new(crate::fog_curve_screen::FogCurveScreen::new())),
            _ => {}
        }
        if let Some(page) = SEARCH_PAGES.iter().find(|p| p.title().to_ascii_lowercase() == n) {
            return Some(Box::new(Self::page(*page)));
        }
        if let Some(q) = n.strip_prefix("search:") {
            let mut s = Self::hub();
            s.query = q.to_string();
            return Some(Box::new(s));
        }
        if model::parse_page(&n) == Some(mc_settings::PageId::Sounds) {
            return Some(Box::new(crate::sound_screen::SoundScreen::open()));
        }
        if model::parse_page(&n) == Some(mc_settings::PageId::VillagerSounds) {
            return Some(Box::new(crate::sound_screen::SoundScreen::villagers()));
        }
        crate::inv_sort_screen::named(&n).or_else(|| model::parse_page(&n).and_then(model::place_of).map(|(p, c)| Box::new(Self::at(p, c)) as Box<dyn Screen>))
    }

    fn title(&self) -> String {
        if self.searching() {
            "Extensions: Search".to_string()
        } else {
            format!("Extensions: {}", self.page.title())
        }
    }

    fn searching(&self) -> bool {
        !self.query.trim().is_empty()
    }

    /// The rows of the page now, or the search's results.
    fn pick_rows(&self) -> Vec<&'static Setting> {
        if self.searching() {
            model::search(&self.query, self.env)
        } else {
            // (VOICE: the Voice Chat screen has the voice rows; the page keeps the button that opens it)
            // (VOX: a sub-option of the villager overhaul is on the Customize Villagers window, not in the list)
            model::ui_rows(self.page, self.env).into_iter().filter(|s| !crate::voice::KEYS.contains(&s.key) && !s.is_sub_option()).collect()
        }
    }

    /// Lays the sections out again (the descriptions follow the values).
    fn relayout(&mut self, ctx: &Ctx) {
        let sections = sections_of(&self.rows, self.searching(), self.env, &self.values);
        self.layout = layout::build(&self.geo, &sections, &|t| ctx.font.width(t));
        self.scroll = layout::clamp_scroll(self.scroll, self.layout.content_h, self.geo.view_h());
    }

    /// The controls of the rows (made again when the rows change) and the list laid out.
    fn rebuild(&mut self, ctx: &Ctx) {
        self.rows = self.pick_rows();
        self.values = snapshot();
        self.list.set_size(self.geo.width, self.geo.height);
        for (i, s) in self.rows.iter().enumerate() {
            let id = ITEM_ID + i as i32;
            let mut b = if model::is_slider(s) { Button::slider(id, 0, 0, "", 0.0) } else { Button::option(id, 0, 0, "") };
            b.width = self.geo.ctrl_w;
            self.list.buttons.push(b);
        }
        self.last_edit = None;
        self.relayout(ctx);
        self.refresh(ctx);
        // (Defaults resets a page, not a search's mixed results)
        let show = !self.searching();
        if let Some(b) = self.base.buttons.iter_mut().find(|b| b.id == DEFAULTS) {
            b.visible = show;
            b.active = show;
        }
        self.place_bottom_row(show);
        // (the selected tab is yellow, and dark when it is the page shown; none while searching; the Performance tab stays selected on the Advanced page and
        // takes back to the Performance page)
        let (searching, shown) = (self.searching(), self.page);
        for (i, p) in UI_PAGES.iter().enumerate() {
            let label = tab_label(*p, self.geo.tab(i, UI_PAGES.len()).2, &|t| ctx.font.width(t));
            let selected = !searching && *p == shown.tab();
            let b = self.base.button(TAB_ID + i as i32);
            b.message = if selected { format!("\u{a7}e{label}") } else { label.to_string() };
            b.active = searching || *p != shown;
        }
    }

    /// Defaults, the Advanced / Performance button and Done: a row of three on the Performance page and its Advanced page (PERF-ADVANCED), else Defaults and
    /// Done as everywhere. The button is hidden while a search shows (its results are not of one page).
    fn place_bottom_row(&mut self, show: bool) {
        let nav = show && matches!(self.page, UiPage::Performance | UiPage::PerfAdvanced);
        let (defaults, done) = self.geo.bottom_row(true);
        let [d3, a3, n3] = self.geo.bottom_row3();
        let (d, n) = if nav { (d3, n3) } else { (defaults.unwrap_or(d3), done) };
        let text = if self.page == UiPage::PerfAdvanced { "Performance" } else { "Advanced..." };
        for b in &mut self.base.buttons {
            let rect = match b.id {
                DEFAULTS => d,
                DONE => n,
                ADVANCED => a3,
                _ => continue,
            };
            (b.x, b.y, b.width) = rect;
            if b.id == ADVANCED {
                b.visible = nav;
                b.active = nav;
                b.message = text.to_string();
            }
        }
    }

    /// Texts, states and knobs of the controls from the options now, and the descriptions.
    fn refresh(&mut self, ctx: &Ctx) {
        self.values = snapshot();
        self.seen = (gfx_options::epoch(), ext_options::epoch());
        let (env, values) = (self.env, &self.values);
        for (i, s) in self.rows.iter().enumerate() {
            let b = self.list.button(ITEM_ID + i as i32);
            b.message = model::text(s, env, values);
            b.active = !model::greyed(s, env, values);
            if model::is_slider(s) && !b.dragging {
                b.slider = Some(model::slider_pos(s, env, values));
            }
        }
        self.relayout(ctx);
    }

    /// Puts the controls where the scroll leaves them; the ones outside the list are hidden (and so are not clicked).
    fn place_controls(&mut self) {
        let g = self.geo;
        for k in 0..self.rows.len() {
            let Some(e) = self.layout.row(k) else { continue };
            let y = g.list_top + e.control_y() - self.scroll as i32;
            let b = self.list.button(ITEM_ID + k as i32);
            (b.x, b.y, b.width) = (g.ctrl_x, y, g.ctrl_w);
            b.visible = y + 20 > g.list_top && y < g.list_bottom;
        }
    }

    fn scroll_by(&mut self, delta: f32) {
        self.scroll = layout::clamp_scroll(self.scroll + delta, self.layout.content_h, self.geo.view_h());
    }

    /// Switches to a page (clears the search).
    fn show_page(&mut self, ctx: &Ctx, page: UiPage) {
        self.page = page;
        LAST_PAGE.store(page_index(page), Ordering::Relaxed);
        self.set_query(ctx, "");
        self.scroll = 0.0;
    }

    fn set_query(&mut self, ctx: &Ctx, query: &str) {
        if self.search.text() != query {
            self.search.set_text(&ctx.font, query);
        }
        self.query = query.to_string();
        self.scroll = 0.0;
        self.rebuild(ctx);
    }

    /// A slider's knob moved: its notch is set.
    fn slider_moved(&mut self, ctx: &mut Ctx, i: usize) {
        let s = self.rows[i];
        let Some(pos) = self.list.button(ITEM_ID + i as i32).slider else { return };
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
        self.refresh(ctx);
    }

    /// The sliders being dragged follow the pointer (before they draw, so their text is the new value's).
    fn drive_sliders(&mut self, ctx: &mut Ctx, mouse_x: i32) {
        for i in 0..self.rows.len() {
            let b = self.list.button(ITEM_ID + i as i32);
            if b.slider.is_some() && b.dragging {
                b.slider = Some(((mouse_x - (b.x + 4)) as f32 / (b.width - 8) as f32).clamp(0.0, 1.0));
                self.slider_moved(ctx, i);
            }
        }
    }

    /// A click on the control of row `i`: a toggle flips, a choice cycles, a slider takes the knob, an editor opens.
    fn click_row(&mut self, ctx: &mut Ctx, i: usize) -> Action {
        let s = self.rows[i];
        match s.control {
            Control::FogCurve => {
                ctx.options.save();
                Action::Open(Box::new(crate::fog_curve_screen::FogCurveScreen::new()))
            }
            Control::Editor(name) => {
                ctx.options.save();
                Action::Open(editor(name))
            }
            _ if model::is_slider(s) => {
                self.slider_moved(ctx, i);
                Action::None
            }
            _ => {
                if let Some((t, edit)) = model::click(s, self.env, &self.values) {
                    apply(ctx, &[(t, edit)], self.env);
                    self.refresh(ctx);
                }
                Action::None
            }
        }
    }

    /// The status lines above the bottom row (at most two).
    fn status(&self) -> Vec<(String, i32)> {
        let (restart, world) = pending();
        let mut lines: Vec<(String, i32)> = model::status_lines(&self.rows, self.env, &restart, &world).into_iter().map(|l| (l, 16777045)).collect();
        if !gfx_options::has_file() && lines.len() < 2 {
            lines.push(("No settings file: changes last until the game closes.".to_string(), 10526880));
        }
        lines
    }

    /// A key: the keys of the list and the tabs (the text field takes the rest).
    fn list_key(&mut self, key: i32) -> bool {
        let step = layout::page_step(self.geo.view_h());
        match key {
            keys::UP => self.scroll_by(-layout::WHEEL_STEP),
            keys::DOWN => self.scroll_by(layout::WHEEL_STEP),
            keys::PRIOR => self.scroll_by(-step),
            keys::NEXT => self.scroll_by(step),
            _ => return false,
        }
        true
    }

    fn hole(&self, ctx: &mut Ctx, top: i32, bottom: i32) {
        ctx.bind("textures/gui/options_background.png");
        unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
        let f = 32.0f32;
        let w = self.geo.width as f64;
        let t = &mut ctx.tess;
        t.begin();
        t.color_rgb_alpha(4210752, 255);
        t.vertex_uv(0.0, bottom as f64, 0.0, 0.0, (bottom as f32 / f) as f64);
        t.vertex_uv(w, bottom as f64, 0.0, (self.geo.width as f32 / f) as f64, (bottom as f32 / f) as f64);
        t.vertex_uv(w, top as f64, 0.0, (self.geo.width as f32 / f) as f64, (top as f32 / f) as f64);
        t.vertex_uv(0.0, top as f64, 0.0, 0.0, (top as f32 / f) as f64);
        t.end();
    }

    /// The list: the dark backdrop, the headers, the descriptions, the controls, then the strips above and below that cut it off, the shadows
    /// and the scrollbar.
    fn draw_list(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32) {
        let g = self.geo;
        let scroll = self.scroll as i32;
        gui::fill(&mut ctx.tess, 0, g.list_top, g.width, g.list_bottom, 0x80000000u32 as i32);
        let right = g.desc_x + g.desc_w;
        let entries: Vec<_> = self.layout.visible(scroll, g.view_h()).cloned().collect();
        for e in &entries {
            let y = g.list_top + e.y - scroll;
            match &e.kind {
                Kind::Header(text) => {
                    gui::draw_string(ctx, text, g.ctrl_x, y + 8, 16777045);
                    gui::fill(&mut ctx.tess, g.ctrl_x, y + 19, right, y + 20, 0x60FFFF55u32 as i32);
                }
                Kind::Row(k) => {
                    let s = self.rows[*k];
                    let greyed = model::greyed(s, self.env, &self.values);
                    let color = if greyed { 7368816 } else { 13421772 };
                    let mut ty = g.list_top + e.text_y() - scroll;
                    for (n, line) in e.lines.iter().enumerate() {
                        let mut x = g.desc_x;
                        if let (0, Some(cost)) = (n, s.cost) {
                            gui::draw_string(ctx, cost.label(), x, ty, if greyed { 7368816 } else { cost_color(cost) });
                            x += e.tag_w;
                        }
                        gui::draw_string(ctx, line, x, ty, color);
                        ty += layout::LINE_H;
                    }
                }
            }
        }
        if self.rows.is_empty() {
            let text = if self.searching() { "No settings match." } else { "Nothing here." };
            gui::draw_centered_string(ctx, text, g.width / 2, g.list_top + 20, 10526880);
        }
        self.place_controls();
        self.list.render_buttons(ctx, mouse_x, mouse_y);
        self.hole(ctx, 0, g.list_top);
        self.hole(ctx, g.list_bottom, g.height);
        let (top, bottom, w) = (g.list_top, g.list_bottom, g.width);
        gui::fill_gradient(&mut ctx.tess, 0.0, 0, top, w, top + 4, -16777216, 0);
        gui::fill_gradient(&mut ctx.tess, 0.0, 0, bottom - 4, w, bottom, 0, -16777216);
        if let Some((ty, th)) = layout::thumb(self.layout.content_h, g.view_h(), self.scroll, top, g.view_h()) {
            gui::fill(&mut ctx.tess, g.bar_x, top, g.bar_x + 6, bottom, -16777216);
            gui::fill(&mut ctx.tess, g.bar_x, ty, g.bar_x + 6, ty + th, -8355712);
            gui::fill(&mut ctx.tess, g.bar_x, ty, g.bar_x + 5, ty + th - 1, -4144960);
        }
    }
}

impl Screen for SettingsScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        self.env = env();
        self.geo = layout::geometry(width, height);
        let g = self.geo;
        for i in 0..UI_PAGES.len() {
            let (x, y, w, h) = g.tab(i, UI_PAGES.len());
            self.base.buttons.push(Button::sized(TAB_ID + i as i32, x, y, w, h, ""));
        }
        let (defaults, done) = g.bottom_row(true);
        if let Some((x, y, w)) = defaults {
            self.base.buttons.push(Button::sized(DEFAULTS, x, y, w, 20, "Defaults"));
        }
        self.base.buttons.push(Button::sized(DONE, done.0, done.1, done.2, 20, &ctx.lang.translate("gui.done")));
        self.base.buttons.push(Button::sized(ADVANCED, 0, g.bottom_y, 100, 20, ""));
        let (sx, sy, sw, sh) = g.search;
        let text = self.query.clone();
        self.search = TextField::new(sx, sy, sw, sh);
        self.search.set_max_length(40);
        self.search.set_text(&ctx.font, &text);
        self.rebuild(ctx);
        if let Some(cat) = self.jump.take() {
            if let Some(y) = self.layout.header_y(cat) {
                self.scroll = layout::clamp_scroll(y as f32, self.layout.content_h, g.view_h());
            }
        }
    }

    fn tick(&mut self, _ctx: &mut Ctx) {
        self.search.tick();
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        if self.seen != (gfx_options::epoch(), ext_options::epoch()) {
            self.refresh(ctx);
        }
        // the wheel
        for d in std::mem::take(&mut ctx.wheel) {
            self.scroll_by(-(d.signum() as f32) * layout::WHEEL_STEP);
        }
        render_background(ctx, self.geo.width, self.geo.height);
        self.drive_sliders(ctx, mouse_x);
        self.draw_list(ctx, mouse_x, mouse_y);
        let g = self.geo;
        let title = self.title();
        gui::draw_centered_string(ctx, &title, g.width / 2, 6, 16777215);
        self.base.render_buttons(ctx, mouse_x, mouse_y);
        self.search.render(ctx);
        if self.query.is_empty() && !self.search.is_focused() {
            gui::draw_string(ctx, "Search all settings...", g.search.0 + 4, g.search.1 + 3, 7368816);
        }
        // the status lines above the bottom row
        let lines: Vec<(String, i32)> = self.status().into_iter().flat_map(|(l, c)| wrap(&ctx.font, &l, g.width - 40).into_iter().map(move |w| (w, c))).take(2).collect();
        let mut y = g.bottom_y - 4 - 10 * lines.len() as i32;
        for (line, color) in lines {
            gui::draw_centered_string(ctx, &line, g.width / 2, y, color);
            y += 10;
        }
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        let g = self.geo;
        self.search.mouse_clicked(ctx, mouse_x, mouse_y, button);
        // the scrollbar
        if button == 0 && mouse_x >= g.bar_x && mouse_x < g.bar_x + 6 && mouse_y >= g.list_top && mouse_y < g.list_bottom {
            if let Some((ty, th)) = layout::thumb(self.layout.content_h, g.view_h(), self.scroll, g.list_top, g.view_h()) {
                let grab = if (ty..ty + th).contains(&mouse_y) { mouse_y - ty } else { th / 2 };
                self.bar_drag = Some(grab);
                self.scroll = layout::scroll_for_thumb(mouse_y - grab, self.layout.content_h, g.view_h(), g.list_top, g.view_h());
            }
            return Action::None;
        }
        // the controls of the list (only inside it)
        if mouse_y >= g.list_top && mouse_y < g.list_bottom {
            self.place_controls();
            for id in self.list.clicked(ctx, mouse_x, mouse_y, button) {
                let action = self.click_row(ctx, (id - ITEM_ID) as usize);
                if !matches!(action, Action::None) {
                    return action;
                }
            }
            return Action::None;
        }
        for id in self.base.clicked(ctx, mouse_x, mouse_y, button) {
            match id {
                DONE => {
                    ctx.options.save();
                    return done_action();
                }
                DEFAULTS => {
                    let t = |k: &str| ctx.lang.translate(k);
                    return Action::Open(Box::new(ConfirmScreen::new(format!("Reset {} to the defaults?", self.page.title()), String::new(), t("gui.yes"), t("gui.cancel"), RESET_ID)));
                }
                ADVANCED => self.show_page(ctx, if self.page == UiPage::PerfAdvanced { UiPage::Performance } else { UiPage::PerfAdvanced }),
                id if (TAB_ID..TAB_ID + UI_PAGES.len() as i32).contains(&id) => self.show_page(ctx, UI_PAGES[(id - TAB_ID) as usize]),
                _ => {}
            }
        }
        Action::None
    }

    fn mouse_dragged(&mut self, _ctx: &mut Ctx, _mouse_x: i32, mouse_y: i32, _button: i32) {
        if let Some(grab) = self.bar_drag {
            let g = self.geo;
            self.scroll = layout::scroll_for_thumb(mouse_y - grab, self.layout.content_h, g.view_h(), g.list_top, g.view_h());
        }
    }

    fn mouse_released(&mut self, ctx: &mut Ctx, _x: i32, _y: i32, button: i32) {
        self.base.released(button);
        self.list.released(button);
        if button == 0 {
            self.bar_drag = None;
        }
        if self.last_edit.take().is_some() {
            // (a slider let go saves, as `OptionSliderWidget.mouseReleased` does: the render distance's nearest preset is in options.txt)
            ctx.options.save();
        }
    }

    fn removed(&mut self) {
        gfx_options::save_if_dirty();
    }

    fn repeat_events(&self) -> bool {
        true
    }

    /// Escape clears a search first, else closes; the list keys scroll; Left and Right (Tab) change the page unless the search box has the focus;
    /// a letter starts a search.
    fn key_pressed(&mut self, ctx: &mut Ctx, chr: char, key: i32) -> Action {
        if key == keys::ESCAPE {
            if self.searching() || self.search.is_focused() {
                self.search.set_focused(false);
                self.set_query(ctx, "");
                return Action::None;
            }
            return Action::Close;
        }
        if self.list_key(key) {
            return Action::None;
        }
        if self.search.is_focused() {
            if self.search.key_pressed(ctx, chr, key) {
                let q = self.search.text();
                if q != self.query {
                    self.set_query(ctx, &q);
                }
            }
            return Action::None;
        }
        let n = UI_PAGES.len();
        let at = page_index(self.page);
        match key {
            keys::LEFT => self.show_page(ctx, UI_PAGES[(at + n - 1) % n]),
            keys::RIGHT => self.show_page(ctx, UI_PAGES[(at + 1) % n]),
            keys::TAB => self.show_page(ctx, UI_PAGES[if ctx.shift { (at + n - 1) % n } else { (at + 1) % n }]),
            keys::HOME => self.scroll = 0.0,
            keys::END => self.scroll_by(self.layout.content_h as f32),
            _ if crate::widgets::is_valid_chat_char(chr) && chr != ' ' => {
                self.search.set_focused(true);
                if self.search.key_pressed(ctx, chr, key) {
                    let q = self.search.text();
                    self.set_query(ctx, &q);
                }
            }
            _ => {}
        }
        Action::None
    }

    /// The answer of the "Reset ...?" screen: Yes sets the rows of this page back to their defaults.
    fn confirm_result(&mut self, ctx: &mut Ctx, result: bool, id: i32) -> Action {
        if result && id == RESET_ID && !self.searching() {
            // (Defaults also resets the sub-options the page lists inside their parent)
            let mut all = self.rows.clone();
            all.extend(self.rows.iter().flat_map(|p| mc_settings::sub_options(p.key)));
            let edits = model::reset_edits(&all, self.env);
            eprintln!("[client] settings: {} reset to the defaults ({} keys)", self.page.title(), edits.len());
            apply(ctx, &edits, self.env);
            ctx.options.save();
            self.refresh(ctx);
        }
        Action::None
    }

    /// `--do screen:NAME` clicks the tab, the bottom button or the control whose text starts with NAME (any case); `NAME=0.5` puts a slider's knob
    /// there; `search=TEXT` types a search and `scroll=N` scrolls the list to N pixels. `Yes` / `Cancel` answer the reset question (the confirm
    /// screen has no steps of its own: ask the page).
    fn script_screen(&mut self, ctx: &mut Ctx, what: &str) -> Option<Action> {
        if let Some(q) = what.strip_prefix("search=") {
            self.set_query(ctx, q);
            return Some(Action::None);
        }
        if let Some(n) = what.strip_prefix("scroll=").and_then(|n| n.trim().parse::<f32>().ok()) {
            self.scroll = layout::clamp_scroll(n, self.layout.content_h, self.geo.view_h());
            return Some(Action::None);
        }
        let (name, pos) = match what.split_once('=') {
            Some((n, p)) => (n, p.trim().parse::<f32>().ok()),
            None => (what, None),
        };
        let lower = name.trim().to_ascii_lowercase();
        let plain = |m: &str| m.strip_prefix('\u{a7}').map_or(m.to_string(), |r| r.chars().skip(1).collect::<String>()).to_ascii_lowercase();
        // a control of the list: no need to scroll to it
        if let Some(i) = self.rows.iter().position(|s| model::text(s, self.env, &self.values).to_ascii_lowercase().starts_with(&lower)) {
            if let (Some(pos), true) = (pos, model::is_slider(self.rows[i])) {
                self.list.button(ITEM_ID + i as i32).slider = Some(pos);
                self.slider_moved(ctx, i);
                self.last_edit = None;
                return Some(Action::None);
            }
            return Some(self.click_row(ctx, i));
        }
        let Some(id) = self.base.buttons.iter().find(|b| plain(&b.message).starts_with(&lower) || b.message.to_ascii_lowercase().starts_with(&lower)).map(|b| b.id) else {
            eprintln!("[client] screen:{what}: no such button on {}", self.title());
            return Some(Action::None);
        };
        let b = self.base.button(id);
        let (cx, cy) = (b.x + b.width / 2, b.y + b.height / 2);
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
