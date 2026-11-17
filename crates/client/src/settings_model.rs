//! SET-3: what the in-game settings screens (`settings_screens.rs`) show and do, read off the `mc-settings` registry. No drawing, no game state:
//! the values are a [`Values`] (the file's words, a snapshot of the options now) and an edit is an [`Edit`] the caller applies. That is what the
//! tests drive, with every renderer / build case ([`Env`]).
//!
//! The rules (design 3b of `docs/decisions/pending/settings-organization.md`; SET-UI replaced the tree of sub-pages by six big pages, `UiPage`):
//! - a page lists its registry rows by category, in order; a row of the Vulkan renderer is **hidden** in a build without Vulkan
//!   and **greyed** while OpenGL runs; the button of a key with a partner per renderer (Render Dist., Graph Culling) edits the key of the
//!   running renderer; a row whose `needs` toggle is off is greyed;
//! - a slider has the notches `[low] min..=max [high]`; a choice cycles; a toggle flips;
//! - Defaults sets the page's rows back to their defaults for the running renderer and build;
//! - the description beside a control is the registry's hint (and a note when the row is greyed); the search matches a row's label and description.

use std::collections::HashMap;

use mc_settings::{Control, End, PageId, Renderer, Setting, Shown, UiPage, SEARCH_PAGES, SETTINGS};

/// Which renderer this build has and runs, and whether the build has the performance layer (defaults depend on all three).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Env {
    pub vulkan_built: bool,
    pub vulkan_running: bool,
    pub perf_layer_build: bool,
}

/// The values of the keys in the file's words (a snapshot of the options now). A key with no word is absent: Max FPS and Render Dist. when the
/// game's own option decides.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Values(pub HashMap<String, String>);

impl Values {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str)
    }

    pub fn is_on(&self, key: &str) -> bool {
        self.get(key) == Some("on")
    }

    /// Every key at its default for `env`.
    #[cfg(test)]
    pub fn defaults(env: Env) -> Values {
        let mut v = Values::default();
        for s in SETTINGS.iter().filter(|s| s.side != mc_settings::Side::Dedicated) {
            v.apply(s, &Edit::Default, env);
        }
        v
    }

    #[cfg(test)]
    /// Does an edit of the key `s` the way the game does: a word is stored, `Remove` drops the key, `Default` stores the default word.
    pub fn apply(&mut self, s: &Setting, edit: &Edit, env: Env) {
        match edit {
            Edit::Set(w) => {
                self.0.insert(s.key.to_string(), w.clone());
            }
            Edit::Remove => {
                self.0.remove(s.key);
            }
            Edit::Default => match s.default_value(env.vulkan_running, env.perf_layer_build) {
                Some(w) => {
                    self.0.insert(s.key.to_string(), w.to_string());
                }
                None => {
                    self.0.remove(s.key);
                }
            },
        }
    }
}

/// What a click, a slider position or a reset does to one key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edit {
    /// The key takes this word.
    Set(String),
    /// The key goes (the slider's Game Setting notch: the vanilla option decides).
    Remove,
    /// The key goes back to its default (for the running renderer and build).
    Default,
}

// ---- which rows a page has --------------------------------------------------------------------------------------------------------------

/// The key of the other renderer's partner row (`Shown::With`), if this row has one.
fn partner(s: &Setting) -> Option<&'static Setting> {
    SETTINGS.iter().find(|t| t.shown == Shown::With(s.key))
}

/// The key the button of `s` edits: the running renderer's of a pair (Render Dist., Graph Culling), else its own.
pub fn target(s: &'static Setting, env: Env) -> &'static Setting {
    if env.vulkan_running {
        s
    } else {
        partner(s).unwrap_or(s)
    }
}

/// Whether the row is on the page at all: not a Vulkan row in a build without the Vulkan renderer.
pub fn visible(s: &Setting, env: Env) -> bool {
    partner(s).is_some() || s.renderer != Renderer::Vulkan || env.vulkan_built
}

/// Whether the row belongs to the renderer that is not running (greyed; the status line says so).
pub fn wrong_renderer(s: &Setting, env: Env) -> bool {
    partner(s).is_none()
        && match s.renderer {
            Renderer::Vulkan => !env.vulkan_running,
            Renderer::Gl => env.vulkan_running,
            Renderer::Both => false,
        }
}

/// Whether the button is greyed: the other renderer runs, the toggle it needs is off, or it is the renderer choice of a build without Vulkan.
pub fn greyed(s: &Setting, env: Env, v: &Values) -> bool {
    wrong_renderer(s, env) || s.needs.is_some_and(|k| !v.is_on(k)) || (s.key == "renderer" && !env.vulkan_built)
}

/// The rows of a big page in the order the screen lists them (by category): the visible ones, the partner key of a pair left out.
pub fn ui_rows(page: UiPage, env: Env) -> Vec<&'static Setting> {
    mc_settings::ui_page_settings(page).into_iter().filter(|s| visible(s, env)).collect()
}

/// Whether the row matches a search: every word of `query` (any case) is in the label or the description.
pub fn matches_query(s: &Setting, query: &str) -> bool {
    let hay = format!("{} {}", s.label, s.hint).to_ascii_lowercase();
    query.split_whitespace().all(|w| hay.contains(&w.to_ascii_lowercase()))
}

/// The rows that match a search over all the pages, in the order of the pages and their categories. An empty query matches nothing.
pub fn search(query: &str, env: Env) -> Vec<&'static Setting> {
    if query.trim().is_empty() {
        return Vec::new();
    }
    SEARCH_PAGES.iter().flat_map(|p| ui_rows(*p, env)).filter(|s| matches_query(s, query)).collect()
}

/// The registry's description of a row and, when it is greyed, why: `Needs the Vulkan renderer.`, `Needs the OpenGL renderer.`, `Needs <label> on.`
pub fn description(s: &'static Setting, env: Env, v: &Values) -> String {
    let mut text = s.hint.to_string();
    if wrong_renderer(s, env) {
        text.push_str(if s.renderer == Renderer::Vulkan { " Needs the Vulkan renderer." } else { " Needs the OpenGL renderer." });
    } else if let Some(n) = s.needs.filter(|k| !v.is_on(k)) {
        let label = mc_settings::setting(n).map_or(n, |t| t.label);
        text.push_str(&format!(" Needs {label} on."));
    }
    text
}

/// Where an old page name opens: the big page and the category of the old page's first row (a page of sub-pages only: its first sub-page's).
pub fn place_of(id: PageId) -> Option<(UiPage, &'static str)> {
    let first = mc_settings::launcher_page_settings(id).next().or_else(|| mc_settings::children(id).find_map(|c| mc_settings::launcher_page_settings(c.id).next()))?;
    first.ui.in_game().then_some((first.ui, first.category))
}

/// The page named `name` (`--open ext:<name>`): its title or nav text without spaces and punctuation, any case, or a short alias.
pub fn parse_page(name: &str) -> Option<PageId> {
    let norm = |t: &str| t.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase();
    let want = norm(name);
    let alias = match want.as_str() {
        "music" | "sound" => "sounds",
        "qol" => "qualityoflife",
        "flight" => "flightrecorder",
        "fog" | "sky" | "clouds" | "skyclouds" => "fogskyclouds",
        "light" => "lightoverlay",
        w => w,
    };
    mc_settings::PAGES.iter().find(|p| !p.dedicated_only && (norm(p.title) == alias || format!("{:?}", p.id).to_ascii_lowercase() == alias)).map(|p| p.id)
}

// ---- the text and the knob of a button -----------------------------------------------------------------------------------------------------

/// The numbers a slider reaches and the extra notches at its ends.
struct Notches {
    min: i32,
    step: i32,
    count: i32,
    low: Option<End>,
    high: Option<End>,
    unit: &'static str,
    div: i32,
    /// Render Dist.: the memory estimate follows the number above 32 chunks (`rd_state::memory_label`).
    memory: bool,
    /// Screenshot Scale (HIRES-SHOT): the slider has these eight numbers (shown / file number times `div`) and not every `step`; the text says `1.25x`.
    steps: Option<&'static [u32]>,
}

fn notches(s: &Setting) -> Option<Notches> {
    let Control::Slider { min, max, step, unit, low, high, file_div } = s.control else { return None };
    let steps = (s.key == crate::hires_shot::SETTING).then_some(&crate::hires_shot::STEPS[..]);
    let count = steps.map_or((max - min) / step + 1, |l| l.len() as i32);
    Some(Notches { min, step, count, low, high, unit, div: file_div, memory: s.key == "render_distance", steps })
}

impl Notches {
    /// All notches: the low end, the numbers, the high end.
    fn total(&self) -> i32 {
        self.count + i32::from(self.low.is_some()) + i32::from(self.high.is_some())
    }

    fn first_number(&self) -> i32 {
        i32::from(self.low.is_some())
    }

    /// The notch of a file word (none: the key is absent).
    fn notch_of(&self, word: Option<&str>) -> i32 {
        let Some(w) = word else {
            return match self.low {
                Some(End::GameSetting) => 0,
                _ => self.first_number(),
            };
        };
        if self.low.and_then(End::file_value) == Some(w) {
            return 0;
        }
        if self.high.and_then(End::file_value) == Some(w) {
            return self.total() - 1;
        }
        let shown = (w.parse::<f64>().unwrap_or(f64::from(self.min)) * f64::from(self.div)).round() as i32;
        if let Some(list) = self.steps {
            let nearest = (0..list.len()).min_by_key(|&i| (list[i] as i32 - shown).abs()).unwrap_or(0);
            return self.first_number() + nearest as i32;
        }
        let n = ((shown - self.min) as f64 / f64::from(self.step)).round() as i32;
        self.first_number() + n.clamp(0, self.count - 1)
    }

    fn number(&self, notch: i32) -> i32 {
        if let Some(list) = self.steps {
            return list[(notch - self.first_number()).clamp(0, list.len() as i32 - 1) as usize] as i32;
        }
        self.min + (notch - self.first_number()) * self.step
    }

    /// What the notch sets.
    fn edit_of(&self, notch: i32) -> Edit {
        let notch = notch.clamp(0, self.total() - 1);
        if let (0, Some(end)) = (notch, self.low) {
            return end.file_value().map_or(Edit::Remove, |w| Edit::Set(w.to_string()));
        }
        if let (true, Some(end)) = (notch == self.total() - 1, self.high) {
            return end.file_value().map_or(Edit::Remove, |w| Edit::Set(w.to_string()));
        }
        let n = self.number(notch);
        Edit::Set(match self.div {
            1 => n.to_string(),
            100 => crate::gfx_options::fog_scale_text(n as f32 / 100.0),
            d => panic!("a slider with file_div {d} is not ported"),
        })
    }

    fn text(&self, notch: i32) -> String {
        if let (0, Some(end)) = (notch, self.low) {
            return end.label().to_string();
        }
        if let (true, Some(end)) = (notch == self.total() - 1, self.high) {
            return end.label().to_string();
        }
        if self.steps.is_some() {
            return crate::hires_shot::suffix(self.number(notch) as u32);
        }
        if self.memory {
            let asked = self.number(notch);
            if let Some(l) = crate::rd_state::cap_label(asked, crate::ext_options::extended_view_distance(), crate::rd_state::served_radius()) {
                return l;
            }
        }
        match self.memory.then(|| crate::rd_state::memory_label(self.number(notch))).flatten() {
            Some(m) => format!("{}{} ({m})", self.number(notch), self.unit),
            None => format!("{}{}", self.number(notch), self.unit),
        }
    }
}

fn on_off(on: bool) -> &'static str {
    if on {
        "ON"
    } else {
        "OFF"
    }
}

/// The value part of a button text for the key `t`.
fn value_text(t: &Setting, v: &Values) -> String {
    match t.control {
        Control::Toggle => on_off(v.is_on(t.key)).to_string(),
        // (VOICE: the Microphone button shows the device's name)
        Control::Choice(_) if t.key == "voice_mic_device" => crate::voice::mic_label(v.get(t.key)),
        Control::Choice(list) => v.get(t.key).and_then(|w| list.iter().find(|(f, _)| *f == w)).map_or("?", |(_, l)| *l).to_string(),
        Control::Slider { .. } => {
            let n = notches(t).expect("a slider");
            n.text(n.notch_of(v.get(t.key)))
        }
        Control::FogCurve | Control::Editor(_) => String::new(),
    }
}

/// The button text: `Label: Value`, or the label alone for the fog curve editor's button.
pub fn text(s: &'static Setting, env: Env, v: &Values) -> String {
    match s.control {
        Control::FogCurve | Control::Editor(_) => s.label.to_string(),
        _ => format!("{}: {}", s.label, value_text(target(s, env), v)),
    }
}

pub fn is_slider(s: &Setting) -> bool {
    matches!(s.control, Control::Slider { .. })
}

/// The knob position (0 to 1) of a slider row.
pub fn slider_pos(s: &'static Setting, env: Env, v: &Values) -> f32 {
    let t = target(s, env);
    let Some(n) = notches(t) else { return 0.0 };
    n.notch_of(v.get(t.key)) as f32 / (n.total() - 1).max(1) as f32
}

/// What the knob at `pos` (0 to 1) sets, for a slider row, and the key it sets (the running renderer's of a pair).
pub fn slider_edit(s: &'static Setting, env: Env, pos: f32) -> Option<(&'static Setting, Edit)> {
    let t = target(s, env);
    let n = notches(t)?;
    Some((t, n.edit_of((pos.clamp(0.0, 1.0) * (n.total() - 1) as f32).round() as i32)))
}

/// What a click on a toggle or choice button sets: the other state or the next choice (the first after the last). The renderer choice skips
/// Vulkan in a build without it.
pub fn click(s: &'static Setting, env: Env, v: &Values) -> Option<(&'static Setting, Edit)> {
    let t = target(s, env);
    match t.control {
        Control::Toggle => Some((t, Edit::Set(if v.is_on(t.key) { "off" } else { "on" }.to_string()))),
        Control::Choice(list) => {
            let at = list.iter().position(|(f, _)| Some(*f) == v.get(t.key)).unwrap_or(0);
            let mut next = (at + 1) % list.len();
            if t.key == "renderer" && !env.vulkan_built && list[next].0 == "vulkan" {
                next = 0;
            }
            Some((t, Edit::Set(list[next].0.to_string())))
        }
        Control::Slider { .. } | Control::FogCurve | Control::Editor(_) => None,
    }
}

/// The next word of a choice key (the fog curve editor's mode button cycles Fog Mode from there).
pub fn next_choice(key: &str, v: &Values) -> Option<String> {
    let s = mc_settings::setting(key)?;
    let Control::Choice(list) = s.control else { return None };
    let at = list.iter().position(|(f, _)| Some(*f) == v.get(key)).unwrap_or(0);
    Some(list[(at + 1) % list.len()].0.to_string())
}

// ---- Defaults ---------------------------------------------------------------------------------------------------------------------------

/// The edits of Defaults on a page: every key of the page's rows (both keys of a pair) back to its default, the editors left alone.
pub fn reset_edits(rows: &[&'static Setting], env: Env) -> Vec<(&'static Setting, Edit)> {
    let mut out = Vec::new();
    for s in rows.iter().filter(|s| visible(s, env) && !matches!(s.control, Control::Editor(_))) {
        out.push((*s, Edit::Default));
        if let Some(p) = partner(s) {
            out.push((p, Edit::Default));
        }
    }
    out
}

// ---- status lines ---------------------------------------------------------------------------------------------------------------------------

/// The status lines under the list, in order: what waits for a restart, what waits for the next world (a greyed row says what it needs beside its
/// own description). `restart` and `next_world` are the keys changed in this run whose change only a restart / the next world applies; only the rows
/// shown are named.
pub fn status_lines(rows: &[&'static Setting], env: Env, restart: &[&str], next_world: &[&str]) -> Vec<String> {
    let mut lines = Vec::new();
    for (keys, head) in [(restart, "Restart to apply"), (next_world, "Applies to the next world")] {
        let changed: Vec<&str> = rows.iter().filter(|s| visible(s, env)).map(|s| target(s, env)).filter(|t| keys.contains(&t.key)).map(|t| t.label).collect();
        if !changed.is_empty() {
            lines.push(format!("{head}: {}", changed.join(", ")));
        }
    }
    lines
}

#[cfg(test)]
#[path = "settings_model_tests.rs"]
mod tests;
