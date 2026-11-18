//! The "Extensions" page (SET-5): every option the original 1.6.4 does not have, built from the `mc-settings` registry. A plain category list on the left
//! (the sub-pages indented), the page's controls on the right with the same labels in the same order as the game's screens (a checkbox is a Toggle, a
//! drop-down a Choice, a slider a Slider), and a Defaults button. No description lines: the registry's one-sentence hint is the hover text, and only with
//! Option Hints on. A row for the renderer that is not selected is greyed; the Vulkan rows are hidden when no Vulkan client is in the build list. The values
//! are the game folder's `rust-extensions.txt` (`ext_store.rs`), which the game edits too.

use eframe::egui::{self, Ui};
use mc_settings::{End, PageId, Setting, Shown, SETTINGS};

use crate::build_features::BuildFeatures;
use crate::ext_store::ExtStore;
use crate::game::{self, Build};
use crate::theme::{self, Palette};

/// The width of the category list.
const LIST_WIDTH: f32 = 150.0;
/// How far a sub-page is indented.
const INDENT: f32 = 14.0;

/// What the page remembers between frames.
pub struct ExtensionsTab {
    page: PageId,
    /// The text of the fog curve box while it is being typed.
    curve_draft: String,
}

impl Default for ExtensionsTab {
    fn default() -> Self {
        ExtensionsTab { page: PageId::Video, curve_draft: String::new() }
    }
}

impl ExtensionsTab {
    /// Shows this page (the screenshot mode).
    pub fn select(&mut self, page: PageId) {
        self.page = page;
    }
}

// ---- what the registry says -----------------------------------------------------------------------------------------------------------

/// The key a row edits: the button of a key with a partner per renderer (Render Distance, Graph Culling) edits the one of the selected renderer.
fn target(s: &'static Setting, vulkan: bool) -> &'static Setting {
    if vulkan {
        return s;
    }
    SETTINGS.iter().find(|t| t.shown == Shown::With(s.key)).unwrap_or(s)
}

/// Whether a key has a partner for the other renderer (its row is never greyed or hidden for the renderer).
fn has_partner(s: &Setting) -> bool {
    SETTINGS.iter().any(|t| t.shown == Shown::With(s.key))
}

/// Whether the row is shown at all: not a Vulkan row in a build list without a Vulkan client.
fn row_visible(s: &Setting, build: &BuildFeatures) -> bool {
    has_partner(s) || s.renderer != mc_settings::Renderer::Vulkan || build.vulkan
}

/// Whether the row is greyed: it belongs to the renderer that is not selected.
fn row_greyed(s: &Setting, vulkan: bool) -> bool {
    !has_partner(s)
        && match s.renderer {
            mc_settings::Renderer::Vulkan => !vulkan,
            mc_settings::Renderer::Gl => vulkan,
            mc_settings::Renderer::Both => false,
        }
}

/// Whether a page's grid lists the row itself: a sub-option is listed inside its parent (VOX one switch), and the editor row that opens the game's
/// Customize Villagers window has nothing to do here (the sub-options are right there).
pub fn listed_on_page(s: &Setting) -> bool {
    !s.is_sub_option() && s.key != "villager_editor"
}

/// The rows of a page, in the order of the game's screen, then the launcher-only rows (the Backports switches, `Shown::Launcher`).
pub fn page_rows(id: PageId, build: &BuildFeatures) -> Vec<&'static Setting> {
    mc_settings::launcher_page_settings(id).filter(|s| row_visible(s, build)).collect()
}

/// Whether the page has a row to show, or a sub-page that has (a page whose rows are all hidden loses its entry).
fn page_visible(id: PageId, build: &BuildFeatures) -> bool {
    !page_rows(id, build).is_empty() || mc_settings::children(id).any(|c| page_visible(c.id, build))
}

/// The category list: every page of the game's Extensions screens, the sub-pages right after their parent. `(page, indent level)`.
pub fn page_list(build: &BuildFeatures) -> Vec<(PageId, usize)> {
    // (the tree is three deep at most: Performance > Advanced Performance > Optimisations)
    fn push(out: &mut Vec<(PageId, usize)>, id: PageId, level: usize, build: &BuildFeatures) {
        out.push((id, level));
        for child in mc_settings::children(id).filter(|c| page_visible(c.id, build)) {
            push(out, child.id, level + 1, build);
        }
    }
    let mut out = Vec::new();
    for top in mc_settings::top_pages().filter(|p| !p.dedicated_only && page_visible(p.id, build)) {
        push(&mut out, top.id, 0, build);
    }
    out
}

// ---- values ---------------------------------------------------------------------------------------------------------------------------

/// The slider's notches: the numbers `min..=max`, one extra notch below `min` for `low` and one above `max` for `high`.
fn notch_range(min: i32, max: i32, step: i32, low: Option<End>, high: Option<End>) -> (i32, i32) {
    (if low.is_some() { min - step } else { min }, if high.is_some() { max + step } else { max })
}

/// The notch a word of the file stands for (an absent key is the `low` notch when there is one).
fn notch_of(word: Option<&str>, s: &Setting) -> i32 {
    let mc_settings::Control::Slider { min, max, step, low, high, file_div, .. } = s.control else { return 0 };
    let (lo, hi) = notch_range(min, max, step, low, high);
    let Some(w) = word else { return lo };
    if low.is_some_and(|e| e.file_value() == Some(w)) {
        return lo;
    }
    if high.is_some_and(|e| e.file_value() == Some(w)) {
        return hi;
    }
    let shown = w.trim().trim_end_matches(['%', 'x']).parse::<f64>().map_or(min, |x| (x * f64::from(file_div)).round() as i32);
    shown.clamp(min, max)
}

/// The word of the file for a notch (`None`: the key is removed, as Game Setting is).
fn word_of(notch: i32, s: &Setting) -> Option<String> {
    let mc_settings::Control::Slider { min, max, step, low, high, file_div, .. } = s.control else { return None };
    let (lo, hi) = notch_range(min, max, step, low, high);
    if let (Some(e), true) = (low, notch <= lo) {
        return e.file_value().map(str::to_string);
    }
    if let (Some(e), true) = (high, notch >= hi) {
        return e.file_value().map(str::to_string);
    }
    let n = notch.clamp(min, max);
    Some(if file_div == 1 { n.to_string() } else { format!("{}.{:02}", n / file_div, n % file_div).trim_end_matches('0').trim_end_matches('.').to_string() })
}

/// What a slider shows for a notch: the number and its unit, or the name of the end.
fn notch_text(notch: i32, s: &Setting) -> String {
    let mc_settings::Control::Slider { min, max, step, unit, low, high, .. } = s.control else { return String::new() };
    let (lo, hi) = notch_range(min, max, step, low, high);
    match (low, high) {
        (Some(e), _) if notch <= lo => e.label().to_string(),
        (_, Some(e)) if notch >= hi => e.label().to_string(),
        _ => format!("{notch}{unit}"),
    }
}

/// What is wrong with a fog curve text, if anything (the game's `FogCurve::parse` has the same rules: 2 to 16 points `x:y`, x and y from 0 to 1, x
/// strictly increasing).
pub fn fog_curve_error(text: &str) -> Option<String> {
    let mut prev: Option<f32> = None;
    let mut n = 0;
    for (i, part) in text.split(',').enumerate() {
        let part = part.trim();
        let Some((x, y)) = part.split_once(':') else { return Some(format!("point {} '{part}' is not x:y", i + 1)) };
        let (Ok(x), Ok(y)) = (x.trim().parse::<f32>(), y.trim().parse::<f32>()) else {
            return Some(format!("point {} '{part}' has a coordinate that is not a number", i + 1));
        };
        if !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) {
            return Some(format!("point {} '{part}' is not from 0 to 1", i + 1));
        }
        if prev.is_some_and(|p| x <= p) {
            return Some(format!("point {} '{part}': x must come after the previous x", i + 1));
        }
        prev = Some(x);
        n += 1;
    }
    if n < 2 {
        return Some(format!("needs at least 2 points, has {n}"));
    }
    if n > 16 {
        return Some(format!("has {n} points, at most 16"));
    }
    None
}

// ---- the page -------------------------------------------------------------------------------------------------------------------------

impl ExtensionsTab {
    /// `backport_assets`: the `vendor-private/backports` folder (the Backports page counts the files in it).
    pub fn show(&mut self, ui: &mut Ui, p: Palette, store: &mut ExtStore, selected_build: Build, rust_game_dir: Option<&std::path::Path>, backport_assets: Option<&std::path::Path>) {
        if selected_build != Build::Rust {
            ui.colored_label(theme::warn(ui), format!("Selected build: {}. The Java builds ignore these options.", selected_build.label()));
        }
        if let Some(e) = store.error.clone() {
            ui.colored_label(theme::err(ui), e);
        }
        let build = store.build;
        let list = page_list(&build);
        if !list.iter().any(|(id, _)| *id == self.page) {
            self.page = list.first().map_or(PageId::Video, |(id, _)| *id);
        }
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(egui::vec2(LIST_WIDTH, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_width(LIST_WIDTH);
                for (id, level) in &list {
                    ui.horizontal(|ui| {
                        ui.add_space(INDENT * *level as f32);
                        if ui.selectable_label(self.page == *id, mc_settings::page(*id).title).clicked() {
                            self.page = *id;
                        }
                    });
                }
            });
            ui.separator();
            ui.vertical(|ui| self.panel(ui, p, store, rust_game_dir, backport_assets));
        });
    }

    /// The right pane: the title, Defaults and the rows of the selected page.
    fn panel(&mut self, ui: &mut Ui, p: Palette, store: &mut ExtStore, rust_game_dir: Option<&std::path::Path>, backport_assets: Option<&std::path::Path>) {
        let build = store.build;
        let page = mc_settings::page(self.page);
        let rows = page_rows(self.page, &build);
        // the title with the Defaults button at the right of the same line
        let right = ui.max_rect().right();
        let top = ui.cursor().min.y;
        theme::section(ui, p, &page.title.to_uppercase());
        let defaults = egui::Rect::from_min_size(egui::pos2(right - 84.0, top + 6.0), egui::vec2(84.0, 22.0));
        if ui.put(defaults, egui::Button::new("Defaults")).clicked() {
            let mut keys: Vec<&str> = Vec::new();
            for s in mc_settings::launcher_page_settings(self.page) {
                keys.push(s.key);
                keys.extend(SETTINGS.iter().filter(|t| t.shown == Shown::With(s.key)).map(|t| t.key));
            }
            store.reset(&keys);
        }
        ui.add_space(4.0);
        let vulkan = store.vulkan();
        let hints = store.option_hints();
        let mut changes: Vec<(&'static str, Option<String>)> = Vec::new();
        let mut any_greyed = false;
        egui::Grid::new(("ext_rows", self.page as u8)).num_columns(2).spacing([14.0, 7.0]).show(ui, |ui| {
            for s in rows.iter().filter(|s| listed_on_page(s)) {
                let t = target(s, vulkan);
                let greyed = row_greyed(s, vulkan);
                any_greyed |= greyed;
                let enabled = !greyed && s.needs.is_none_or(|k| store.is_on(k));
                row(ui, store, s, t, enabled, hints, &mut self.curve_draft, &mut changes);
                ui.end_row();
            }
        });
        // (VOX one switch: the sub-options of a switch fold out under it, greyed while it is off)
        for parent in rows.iter().filter(|s| listed_on_page(s)) {
            let subs: Vec<&'static Setting> = rows.iter().copied().filter(|s| s.parent == Some(parent.key)).collect();
            if subs.is_empty() {
                continue;
            }
            let parent_on = store.is_on(parent.key);
            egui::CollapsingHeader::new("Customize").id_salt(("ext_sub", parent.key)).show(ui, |ui| {
                ui.add_enabled_ui(parent_on, |ui| {
                    egui::Grid::new(("ext_sub_rows", parent.key)).num_columns(2).spacing([14.0, 7.0]).show(ui, |ui| {
                        for s in subs {
                            let enabled = s.needs.is_none_or(|k| store.is_on(k));
                            row(ui, store, s, s, enabled, hints, &mut self.curve_draft, &mut changes);
                            ui.end_row();
                        }
                    });
                });
            });
        }
        if any_greyed {
            ui.add_space(4.0);
            ui.label(egui::RichText::new("Needs the Vulkan renderer.").size(11.5).weak());
        }
        for (key, word) in changes {
            store.set(key, word.as_deref());
        }
        if self.page == PageId::Backports {
            if let Some(root) = backport_assets {
                ui.add_space(8.0);
                ui.label(egui::RichText::new(backport_assets_line(root)).size(11.5).weak());
            }
        }
        if self.page == PageId::FlightRecorder {
            if let Some(dir) = rust_game_dir {
                flight_captures(ui, dir);
            }
        }
    }
}

/// One row of the grid: the control of `t` (the key it edits) labelled as `s` is.
#[allow(clippy::too_many_arguments)]
fn row(ui: &mut Ui, store: &ExtStore, s: &Setting, t: &'static Setting, enabled: bool, hints: bool, curve_draft: &mut String, changes: &mut Vec<(&'static str, Option<String>)>) {
    let cur = store.effective(t);
    let hint = if hints && !t.hint.is_empty() { Some(t.hint) } else { None };
    let tip = |r: egui::Response| match hint {
        Some(h) => r.on_hover_text(h).on_disabled_hover_text(h),
        None => r,
    };
    match t.control {
        mc_settings::Control::Toggle => {
            let mut on = cur.as_deref().and_then(mc_settings::file::parse_bool).unwrap_or(false);
            let r = tip(ui.add_enabled(enabled, egui::Checkbox::new(&mut on, s.label)));
            if r.changed() {
                changes.push((t.key, Some(if on { "on" } else { "off" }.to_string())));
            }
            ui.label("");
        }
        mc_settings::Control::Choice(list) => {
            ui.add_enabled_ui(enabled, |ui| ui.label(s.label));
            let now = cur.unwrap_or_default();
            let shown = list.iter().find(|(v, _)| v.eq_ignore_ascii_case(&now)).map_or(now.as_str(), |(_, l)| *l);
            let r = ui.add_enabled_ui(enabled, |ui| {
                egui::ComboBox::from_id_salt(t.key)
                    .selected_text(shown)
                    .show_ui(ui, |ui| {
                        for (v, l) in list {
                            // (a client without Vulkan has no use for the Vulkan choice, unless the file names it)
                            if t.key == "renderer" && *v == "vulkan" && !store.build.vulkan && !now.eq_ignore_ascii_case(v) {
                                continue;
                            }
                            if ui.selectable_label(v.eq_ignore_ascii_case(&now), *l).clicked() {
                                changes.push((t.key, Some((*v).to_string())));
                            }
                        }
                    })
                    .response
            });
            tip(r.inner);
        }
        mc_settings::Control::Slider { min, max, step, low, high, .. } => {
            ui.add_enabled_ui(enabled, |ui| ui.label(s.label));
            let (lo, hi) = notch_range(min, max, step, low, high);
            let mut notch = notch_of(cur.as_deref(), t);
            let r = ui.add_enabled_ui(enabled, |ui| {
                ui.spacing_mut().slider_width = 200.0;
                ui.add(egui::Slider::new(&mut notch, lo..=hi).step_by(f64::from(step)).custom_formatter(|v, _| notch_text(v.round() as i32, t)).custom_parser(|text| parse_notch(text, t)))
            });
            if r.inner.changed() {
                changes.push((t.key, word_of(notch, t)));
            }
            tip(r.inner);
        }
        mc_settings::Control::FogCurve => {
            ui.add_enabled_ui(enabled, |ui| ui.label(s.label));
            let word = cur.unwrap_or_default();
            let r = ui.add_enabled_ui(enabled, |ui| {
                if curve_draft.is_empty() {
                    *curve_draft = word.clone();
                }
                let bad = fog_curve_error(curve_draft);
                let r = ui.add(egui::TextEdit::singleline(curve_draft).desired_width(200.0).text_color_opt(bad.is_some().then(|| theme::err(ui))));
                if r.changed() && bad.is_none() {
                    changes.push((t.key, Some(curve_draft.trim().to_string())));
                }
                if !r.has_focus() {
                    *curve_draft = word.clone();
                }
                match bad {
                    Some(e) if r.has_focus() => r.on_hover_text(e),
                    _ => r,
                }
            });
            tip(r.inner);
        }
        mc_settings::Control::Editor(_) => {
            // (a screen of the game: nothing to edit here)
            ui.add_enabled_ui(enabled, |ui| ui.label(s.label));
            let r = ui.add_enabled(false, egui::Button::new("Edit in game"));
            tip(r);
        }
    }
}

/// The status line of the Backports page: how many of the manifest's modern Mojang files `vendor-private/backports` holds, and what to run if some are missing.
pub fn backport_assets_line(root: &std::path::Path) -> String {
    mc_backports::assets::status(root).line()
}

/// A number typed into a slider's box: its notch (the name of an end works too).
fn parse_notch(text: &str, s: &Setting) -> Option<f64> {
    let mc_settings::Control::Slider { min, max, step, low, high, .. } = s.control else { return None };
    let (lo, hi) = notch_range(min, max, step, low, high);
    let t = text.trim();
    if low.is_some_and(|e| e.label().eq_ignore_ascii_case(t)) {
        return Some(f64::from(lo));
    }
    if high.is_some_and(|e| e.label().eq_ignore_ascii_case(t)) {
        return Some(f64::from(hi));
    }
    let n = t.trim_end_matches(|c: char| !c.is_ascii_digit()).parse::<f64>().ok()?;
    Some(n.clamp(f64::from(lo), f64::from(hi)))
}

/// The flight recorder's captures in the Rust client's game folder: the folder button and the newest files.
fn flight_captures(ui: &mut Ui, dir: &std::path::Path) {
    ui.add_space(8.0);
    let folder = dir.join("flight-recorder");
    ui.horizontal(|ui| {
        if ui.button("Open captures folder").on_hover_text(folder.display().to_string()).clicked() {
            let _ = std::fs::create_dir_all(&folder);
            open_folder(&folder);
        }
        ui.label(egui::RichText::new(folder.display().to_string()).weak());
    });
    let latest = game::flight_captures(dir, 5);
    if latest.is_empty() {
        ui.label(egui::RichText::new("No captures yet.").size(11.5).weak());
    } else {
        for name in latest {
            ui.label(egui::RichText::new(name).monospace());
        }
    }
}

/// Shows a folder in the system's file manager (best effort).
fn open_folder(folder: &std::path::Path) {
    #[cfg(windows)]
    let program = "explorer";
    #[cfg(target_os = "macos")]
    let program = "open";
    #[cfg(all(not(windows), not(target_os = "macos")))]
    let program = "xdg-open";
    let _ = std::process::Command::new(program).arg(folder).spawn();
}

#[cfg(test)]
#[path = "extensions_tab_tests.rs"]
mod tests;
