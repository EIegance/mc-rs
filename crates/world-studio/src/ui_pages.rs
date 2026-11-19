//! The parameter pages: rows generated from the schema (value, vanilla value, range, reset, tooltip, inline problems).
//! Drawing never edits the document: a changed control pushes an [`Op`], the app applies the ops after the frame.

use egui::{self, Color32, RichText, Ui};
use mc_worldgen_config::Issue;
use serde_json::{json, Value};

use crate::model::get;
use crate::schema::{self, biome_name, block_name, instances, show_value, Inst, Kind, Page, Section, Spec};
use crate::theme;

/// An edit asked for by a control.
#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    Set(String, Value),
    /// Several values as one undo step (a page reset), with the name that step merges under.
    Many(Vec<(String, Value)>, String),
    /// The user pointed at a list entry (`ores[2]`): the previews emphasise it. Changes no value.
    Focus(String),
}

/// What the pages read.
pub struct Cx<'a> {
    pub cur: &'a Value,
    pub vanilla: &'a Value,
    pub issues: &'a [Issue],
    /// No edits (the game holds the world).
    pub read_only: bool,
    /// The ore the previews emphasise (index in `ores`).
    pub focus_ore: Option<usize>,
    /// The custom biomes (name, id) the opened world's `worldgen/biome_ids.json` already gave out (a new band biome never reuses an id or a name).
    pub reg_names: &'a [(String, i32)],
}

/// Fields of a per-biome row that "Apply to all biomes" leaves alone (they name the row).
const NOT_BROADCAST: [&str; 2] = ["biome", "kind"];

/// The edit that sets one value of a biome's decorator row in every row (the "Apply to all biomes" toggle). `None` for a path
/// that is not a per-biome number or switch.
pub fn all_biomes_edit(cur: &Value, path: &str, v: &Value) -> Option<Op> {
    let rest = path.strip_prefix("decorators[")?;
    let (_, field) = rest.split_once("].")?;
    if NOT_BROADCAST.contains(&field) {
        return None;
    }
    let rows = get(cur, "decorators")?.as_array()?;
    // (a number on the water lake row would also allow lakes in the deserts, which vanilla keeps dry: they keep following the world value)
    let desert = |j: usize| field == "water_lake_chance" && v.is_number() && v.as_f64() != Some(0.0) && matches!(rows[j].get("biome").and_then(Value::as_i64), Some(2 | 17));
    Some(Op::Many((0..rows.len()).filter(|&j| !desert(j)).map(|j| (format!("decorators[{j}].{field}"), v.clone())).collect(), format!("all-biomes:{field}")))
}

impl Cx<'_> {
    /// The vanilla value that belongs to a path. A biome's decorator row compares with the vanilla row of the same biome,
    /// every other value with the same path.
    pub fn vanilla_value(&self, path: &str) -> Option<&Value> {
        if let Some(rest) = path.strip_prefix("decorators[") {
            let (i, tail) = rest.split_once(']')?;
            let biome = get(self.cur, &format!("decorators[{i}].biome"))?;
            let j = self.vanilla.get("decorators")?.as_array()?.iter().position(|d| d.get("biome") == Some(biome))?;
            return get(self.vanilla, &format!("decorators[{j}]{tail}"));
        }
        get(self.vanilla, path)
    }

    /// Whether the value differs from vanilla (a value vanilla does not have counts as changed).
    pub fn changed(&self, path: &str) -> bool {
        match (get(self.cur, path), self.vanilla_value(path)) {
            (Some(c), Some(v)) => c != v,
            (Some(_), None) => true,
            _ => false,
        }
    }

    /// The problems shown on a row: its own, a parent's for a value checked together with a sibling.
    fn problems(&self, path: &str, spec: &Spec) -> Vec<&Issue> {
        self.issues
            .iter()
            .filter(|i| {
                i.path == path
                    || (spec.cross && path.strip_prefix(i.path.as_str()).is_some_and(|rest| rest.starts_with('.') || rest.starts_with('[')))
            })
            .collect()
    }
}

/// The version stamp of the document the page counts are for, and the `(changed, problems)` counts found so far (see [`set_stats_stamp`]).
type StatsCache = (Option<String>, Vec<(Page, (usize, usize))>);

thread_local! {
    static STATS: std::cell::RefCell<StatsCache> = const { std::cell::RefCell::new((None, Vec::new())) };
}

/// Sets what the counts of [`page_stats`] depend on (the document's hash, the vanilla base, the issues): while the stamp stays the same
/// the counts are kept, not worked out again for every page on every frame (the sidebar asks for each page twice per frame, and one count
/// walks every field of the schema). `None` (the tests, anything without a stamp) counts afresh every time.
pub fn set_stats_stamp(stamp: Option<String>) {
    STATS.with(|s| {
        let mut s = s.borrow_mut();
        if s.0 != stamp || stamp.is_none() {
            s.1.clear();
            s.0 = stamp;
        }
    });
}

/// How many values of a page differ from vanilla, and how many problems the page's rows show.
pub fn page_stats(page: Page, cx: &Cx) -> (usize, usize) {
    if let Some(hit) = STATS.with(|s| {
        let s = s.borrow();
        s.0.as_ref().and_then(|_| s.1.iter().find(|(p, _)| *p == page).map(|(_, v)| *v))
    }) {
        return hit;
    }
    let counted = page_stats_uncached(page, cx);
    STATS.with(|s| {
        let mut s = s.borrow_mut();
        if s.0.is_some() {
            s.1.push((page, counted));
        }
    });
    counted
}

fn page_stats_uncached(page: Page, cx: &Cx) -> (usize, usize) {
    if page == Page::Surface {
        // (WG-F1: the entries of the three placement lists, and the problems on them or on the biomes)
        // (and the problems of the surface biomes themselves: a band biome's problems count on the Vertical page)
        let problems = cx.issues.iter().filter(|i| i.path.starts_with("layers.placements") || i.path.starts_with("layers.rare_variants") || i.path.starts_with("layers.sub_biomes") || i.path.starts_with("formations") || i.path.starts_with("custom_features") || band_issue_is_surface(cx.cur, &i.path) == Some(true)).count();
        return (crate::surface::changed_count(cx.cur), problems);
    }
    if page == Page::Vertical {
        // (no generated rows: the entries of the two lists, and the problems on them)
        let problems = cx.issues.iter().filter(|i| i.path.starts_with("bands") || (i.path.starts_with("band_biomes") && band_issue_is_surface(cx.cur, &i.path) != Some(true))).count();
        return (crate::vertical::changed_count(cx.cur), problems);
    }
    let insts = instances(cx.cur);
    // (the cave builder's lists have no generated rows: their entries count as changes, the problems on them as problems)
    let (mut changed, mut problems) = match page {
        Page::Caves => (crate::caves_ui::list_len(cx.cur, "carvers.extra"), crate::caves_ui::problems_under(cx.issues, &["carvers.extra"])),
        Page::Deep => (
            crate::caves_ui::list_len(cx.cur, "deep.carvers.extra") + crate::caves_ui::list_len(cx.cur, "deep.stone_mix"),
            crate::caves_ui::problems_under(cx.issues, &["deep.carvers.extra", "deep.stone_mix"]),
        ),
        // (WG-BS: the per-biome sizes have no generated rows)
        Page::Biomes => (crate::caves_ui::list_len(cx.cur, "layers.biome_sizes"), crate::caves_ui::problems_under(cx.issues, &["layers.biome_sizes"])),
        _ => (0, 0),
    };
    // (WG-G1: a curve or exposure on an ore has no generated rows; each counts as a change, the problems on them as problems)
    let g1_roots: &[&str] = match page {
        Page::Ores => &["ores"],
        Page::Deep => &["deep.ores"],
        _ => &[],
    };
    for root in g1_roots {
        for n in 0..crate::caves_ui::list_len(cx.cur, root) {
            for key in ["curve", "exposure"] {
                changed += usize::from(get(cx.cur, &format!("{root}[{n}].{key}")).is_some());
                problems += cx.issues.iter().filter(|p| p.path.starts_with(&format!("{root}[{n}].{key}"))).count();
            }
        }
    }
    for i in &insts {
        let Some(spec) = i.spec else { continue };
        if schema::locate(&i.pattern).is_some_and(|(p, _)| p == page) {
            changed += usize::from(cx.changed(&i.path));
            problems += cx.problems(&i.path, spec).len();
        }
    }
    (changed, problems)
}

/// Whether an issue path `band_biomes[i]...` names a surface biome (one with its own `base_height`) of `cur`; `None` for any other path.
fn band_issue_is_surface(cur: &Value, path: &str) -> Option<bool> {
    let rest = path.strip_prefix("band_biomes[")?;
    let i: usize = rest.split_once(']')?.0.parse().ok()?;
    Some(get(cur, &format!("band_biomes[{i}].base_height")).is_some())
}

/// [`page_of_issue`] for a document: a surface biome's problems belong to the Surface page, a band biome's to the Vertical page.
pub fn page_of_issue_in(cur: &Value, path: &str) -> Option<Page> {
    if band_issue_is_surface(cur, path) == Some(true) {
        return Some(Page::Surface);
    }
    // a size of one of the user's own surface biomes is edited on the Surface page (the vanilla biomes' sizes are on the Biomes page)
    if let Some(i) = path.strip_prefix("layers.biome_sizes[").and_then(|r| r.split_once(']')).and_then(|(i, _)| i.parse::<usize>().ok()) {
        let id = get(cur, &format!("layers.biome_sizes[{i}].biome")).and_then(Value::as_i64);
        let own = id.is_some_and(|id| crate::vertical::arr(cur, "band_biomes").iter().any(|b| b.get("id").and_then(Value::as_i64) == Some(id) && b.get("base_height").is_some()));
        if own {
            return Some(Page::Surface);
        }
    }
    page_of_issue(path)
}

/// The note above every preview while a problem of the draft pauses it (WG studio audit 1): the first problem (with how many more there are) and
/// the page it belongs to. `None` while the draft is valid.
pub fn paused_banner(cur: &Value, issues: &[Issue]) -> Option<(String, Option<Page>)> {
    let first = issues.first()?;
    let mut text = first.to_string();
    if issues.len() > 1 {
        text.push_str(&format!(" (and {} more)", issues.len() - 1));
    }
    Some((text, page_of_issue_in(cur, &first.path)))
}

/// The problems of the document that belong to a page (by the first spec they name), for the problem list's "go to".
pub fn page_of_issue(path: &str) -> Option<Page> {
    if path.starts_with("layers.placements") || path.starts_with("layers.rare_variants") || path.starts_with("layers.sub_biomes") || path.starts_with("formations") || path.starts_with("custom_features") {
        return Some(Page::Surface);
    }
    if path.starts_with("layers.biome_sizes") {
        return Some(Page::Biomes);
    }
    if path.starts_with("bands") || path.starts_with("band_biomes") {
        return Some(Page::Vertical);
    }
    if path.starts_with("carvers.extra") {
        return Some(Page::Caves);
    }
    if path.starts_with("deep.carvers.extra") || path.starts_with("deep.stone_mix") {
        return Some(Page::Deep);
    }
    // (WG-G1) the curve and exposure of an ore have no spec: the page of the ore list
    if (path.contains("].curve") || path.contains("].exposure")) && (path.starts_with("ores[") || path.starts_with("deep.ores[")) {
        return Some(if path.starts_with("deep.") { Page::Deep } else { Page::Ores });
    }
    let pat = schema::pattern_of(path);
    // a parent path names a group of values: the page of its first value
    schema::SPECS.iter().find(|s| s.pat == pat || s.pat.starts_with(&format!("{pat}.")) || s.pat.starts_with(&format!("{pat}["))).and_then(|s| schema::locate(s.pat)).map(|(p, _)| p)
}

fn accent(ui: &Ui) -> Color32 {
    theme::palette(ui.visuals().dark_mode).heading
}

fn int_speed(lo: i32, hi: i32) -> f64 {
    if lo == i32::MIN || hi == i32::MAX {
        1.0
    } else {
        ((hi as f64 - lo as f64) / 300.0).clamp(0.1, 25.0)
    }
}

fn float_speed(lo: f64, hi: f64, now: f64) -> f64 {
    if lo.is_finite() && hi.is_finite() {
        ((hi - lo) / 300.0).max(0.0005)
    } else {
        (now.abs() * 0.004).max(0.001)
    }
}

/// Rounds an edited number to 6 decimals, so a drag does not leave `684.4120000000001` in the document.
fn round6(v: f64) -> f64 {
    (v * 1e6).round() / 1e6
}

/// A decimal setting as JSON: a whole value is an integer (the form the document and the vanilla column hold), so an edit back to
/// the vanilla number reads as unchanged. Rounded to 4 decimals (a drag leaves no `2.3500000001`).
fn dec_json(v: f64) -> Value {
    let r = (v * 1e4).round() / 1e4;
    if r.fract() == 0.0 && r.abs() < 9.0e15 {
        json!(r as i64)
    } else {
        json!(r)
    }
}

/// A number for a label: no trailing `.0`.
fn num_text(v: f64) -> String {
    let r = (v * 1e4).round() / 1e4;
    if r.fract() == 0.0 {
        format!("{r:.0}")
    } else {
        format!("{r}")
    }
}

/// A test frame: runs the closure in one egui pass and drops the texture changes it made (the checked profile panics on a
/// `TexturesDelta` that is dropped while it still holds changes; a test has no renderer to hand them to).
#[cfg(test)]
pub(crate) fn test_frame(ctx: &egui::Context, add: impl FnMut(&mut Ui)) {
    let mut out = ctx.run_ui(egui::RawInput::default(), add);
    out.textures_delta.clear();
}

/// What the shell tells the pages each frame (through the egui context, so the pages' signatures stay as they are): the "changed only"
/// filter and the row a search hit asks to flash.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct UiFlags {
    pub changed_only: bool,
    /// The spec pattern of the row to flash and the time (egui seconds) the flash ends.
    pub flash: Option<(String, f64)>,
}

pub fn publish_flags(ctx: &egui::Context, flags: UiFlags) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("studio-ui-flags"), flags));
}

pub fn flags(ctx: &egui::Context) -> UiFlags {
    ctx.data(|d| d.get_temp::<UiFlags>(egui::Id::new("studio-ui-flags"))).unwrap_or_default()
}

/// Whether a slider suits the range: a small bounded one.
fn slider_range(kind: Kind) -> Option<(f64, f64)> {
    match kind {
        Kind::Int { lo, hi } if lo != i32::MIN && hi != i32::MAX && (hi as i64 - lo as i64) <= 300 => Some((lo as f64, hi as f64)),
        Kind::Float { lo, hi, open_lo: false } if lo.is_finite() && hi.is_finite() && hi - lo <= 8.0 => Some((lo, hi)),
        Kind::Dec { lo, hi, .. } if lo.is_finite() && hi.is_finite() && hi - lo <= 100.0 => Some((lo, hi)),
        _ => None,
    }
}

/// One control as a plain editing box. Returns the new value when the user changed it.
pub(crate) fn control(ui: &mut Ui, id: &str, kind: Kind, cur: &Value, error: bool) -> Option<Value> {
    control_ex(ui, id, kind, cur, error, false)
}

/// [`control`]; with `slider` a small bounded number gets a slider (with its editing box) instead of a bare box.
pub(crate) fn control_ex(ui: &mut Ui, id: &str, kind: Kind, cur: &Value, error: bool, slider: bool) -> Option<Value> {
    let mut out = None;
    let range = if slider { slider_range(kind) } else { None };
    ui.scope(|ui| {
        if error {
            let stroke = egui::Stroke::new(1.5, ui.visuals().error_fg_color);
            let w = &mut ui.visuals_mut().widgets;
            w.inactive.bg_stroke = stroke;
            w.hovered.bg_stroke = stroke;
        }
        ui.spacing_mut().slider_width = 110.0;
        match kind {
            Kind::Int { lo, hi } => {
                let mut n = cur.as_i64().unwrap_or(0).clamp(i32::MIN as i64, i32::MAX as i64) as i32;
                let changed = match range {
                    Some(_) => ui.add(egui::Slider::new(&mut n, lo..=hi).clamping(egui::SliderClamping::Never)).changed(),
                    None => ui.add(egui::DragValue::new(&mut n).speed(int_speed(lo, hi))).changed(),
                };
                if changed {
                    out = Some(json!(n));
                }
            }
            Kind::Dec { lo, hi, step } => {
                let mut n = cur.as_f64().unwrap_or(0.0);
                let changed = match range {
                    Some(_) => ui.add(egui::Slider::new(&mut n, lo..=hi).clamping(egui::SliderClamping::Never).max_decimals(4)).changed(),
                    None => ui.add(egui::DragValue::new(&mut n).speed(step).max_decimals(4)).changed(),
                };
                if changed && n.is_finite() {
                    out = Some(dec_json(n));
                }
            }
            Kind::Float { lo, hi, .. } => {
                let mut n = cur.as_f64().unwrap_or(0.0);
                let speed = float_speed(lo, hi, n);
                let changed = match range {
                    Some(_) => ui.add(egui::Slider::new(&mut n, lo..=hi).clamping(egui::SliderClamping::Never).max_decimals(6)).changed(),
                    None => ui.add(egui::DragValue::new(&mut n).speed(speed).max_decimals(6)).changed(),
                };
                if changed && n.is_finite() {
                    out = Some(json!(round6(n)));
                }
            }
            Kind::Bool => {
                let mut b = cur.as_bool().unwrap_or(false);
                if ui.checkbox(&mut b, "").changed() {
                    out = Some(json!(b));
                }
            }
            Kind::Choice(opts) => {
                let now = cur.as_str().unwrap_or("");
                let shown = opts.iter().find(|o| o.0 == now).map_or(now, |o| o.1);
                egui::ComboBox::from_id_salt(id).width(150.0).selected_text(shown).show_ui(ui, |ui| {
                    for (value, label) in opts {
                        if ui.selectable_label(*value == now, *label).clicked() && *value != now {
                            out = Some(json!(value));
                        }
                    }
                });
            }
            Kind::Biome => {
                let now = cur.as_i64().unwrap_or(0);
                egui::ComboBox::from_id_salt(id).width(150.0).selected_text(biome_name(now)).show_ui(ui, |ui| {
                    for (i, name) in schema::BIOME_NAMES.iter().enumerate() {
                        if ui.selectable_label(i as i64 == now, *name).clicked() && i as i64 != now {
                            out = Some(json!(i));
                        }
                    }
                });
            }
            Kind::Block => {
                let mut n = cur.as_i64().unwrap_or(0).clamp(i32::MIN as i64, i32::MAX as i64) as i32;
                ui.horizontal(|ui| {
                    if ui.add(egui::DragValue::new(&mut n).speed(0.2)).changed() {
                        out = Some(json!(n));
                    }
                    ui.weak(block_name(n as i64));
                });
            }
            Kind::ReadOnly => {
                ui.label(show_value(None, cur));
            }
        }
    });
    out
}

/// A read-only biome id shows the biome's name.
fn read_only_text(cur: &Value, spec: &Spec) -> String {
    if spec.pat.ends_with(".biome") {
        cur.as_i64().map(biome_name).unwrap_or_default()
    } else {
        show_value(None, cur)
    }
}

/// The unit text after a control (nothing for a bare number).
pub(crate) fn unit_text(ui: &mut Ui, label: &str, kind: Kind) {
    let unit = schema::unit_for(label, kind);
    if schema::unit_is_shown(unit) {
        ui.weak(RichText::new(unit).small());
    }
}

/// The reset-to-vanilla icon button (`can`: the value differs and can be reset). Returns whether it was clicked.
pub(crate) fn reset_button(ui: &mut Ui, can: bool, vanilla: Option<String>) -> bool {
    let text = RichText::new("\u{21BA}").size(14.0);
    let b = ui.add_enabled(can, egui::Button::new(text).small().frame(false));
    let b = match vanilla {
        Some(v) if can => b.on_hover_text(format!("Reset to the vanilla value ({v})")),
        Some(v) => b.on_disabled_hover_text(format!("Already the vanilla value ({v})")),
        None => b.on_disabled_hover_text("No vanilla value to go back to"),
    };
    can && b.clicked()
}

/// One row of a value grid, the same everywhere: a dot when changed + label | control (slider for a small range) + unit | reset |
/// problems. The tooltip of the whole row says what the value does, the vanilla value, range, unit and what the preview redoes.
fn row(ui: &mut Ui, cx: &Cx, inst: &Inst, ops: &mut Vec<Op>, all_biomes: bool) {
    let Some(spec) = inst.spec else { return };
    let Some(cur) = get(cx.cur, &inst.path) else { return };
    let vanilla = cx.vanilla_value(&inst.path);
    let changed = cx.changed(&inst.path);
    let problems = cx.problems(&inst.path, spec);
    let fl = flags(ui.ctx());
    if fl.changed_only && !changed && problems.is_empty() {
        return;
    }
    let flashing = fl.flash.as_ref().is_some_and(|(pat, until)| *pat == inst.pattern && ui.input(|i| i.time) < *until);
    let tip = schema::row_tip(spec, vanilla);

    let mut label = RichText::new(inst.label());
    if changed {
        label = label.strong().color(accent(ui));
    }
    if flashing {
        label = label.background_color(accent(ui).gamma_multiply(0.35));
    }
    let label_resp = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            // (a dot in front of a changed row; an unchanged row keeps the room so the labels line up)
            let (dot, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
            if changed {
                ui.painter().circle_filled(dot.center(), 3.0, accent(ui));
            }
            ui.label(label)
        })
        .response;
    if flashing {
        label_resp.scroll_to_me(Some(egui::Align::Center));
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
    }
    let label_resp = label_resp.on_hover_text(&tip);
    // (MC_STUDIO_TIP=<spec pattern>: that row's tooltip is shown without the pointer, for a screenshot)
    static FORCE_TIP: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    if FORCE_TIP.get_or_init(|| std::env::var("MC_STUDIO_TIP").ok()).as_deref() == Some(inst.pattern.as_str()) {
        label_resp.show_tooltip_text(&tip);
    }

    if matches!(spec.kind, Kind::ReadOnly) {
        ui.label(read_only_text(cur, spec)).on_hover_text(&tip);
    } else {
        ui.add_enabled_ui(!cx.read_only, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if let Some(v) = control_ex(ui, &inst.path, spec.kind, cur, !problems.is_empty(), true) {
                    let all = if all_biomes { all_biomes_edit(cx.cur, &inst.path, &v) } else { None };
                    ops.push(all.unwrap_or_else(|| Op::Set(inst.path.clone(), v)));
                }
                unit_text(ui, spec.label, spec.kind);
            });
        })
        .response
        .on_hover_text(&tip);
    }

    let can_reset = changed && vanilla.is_some() && !cx.read_only && !matches!(spec.kind, Kind::ReadOnly);
    if reset_button(ui, can_reset, vanilla.map(|v| show_value(Some(spec), v))) {
        if let Some(v) = vanilla {
            ops.push(Op::Set(inst.path.clone(), v.clone()));
        }
    }

    ui.vertical(|ui| {
        ui.set_max_width(300.0);
        for p in problems {
            ui.colored_label(ui.visuals().error_fg_color, &p.message);
        }
    });
    ui.end_row();
}

/// A section that starts open.
fn collapsing_open(ui: &mut Ui, title: &str, id: &str, add: impl FnOnce(&mut Ui)) {
    egui::CollapsingHeader::new(RichText::new(title).strong()).id_salt(id).default_open(true).show(ui, add);
}

fn grid(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, add: impl FnOnce(&mut Ui)) {
    egui::Grid::new(id).num_columns(4).spacing([10.0, 6.0]).show(ui, add);
}

/// The whole page.
pub fn show_page(ui: &mut Ui, page: Page, cx: &Cx, ops: &mut Vec<Op>) {
    theme::heading(ui, page.title());
    ui.weak(page.intro());
    // which preview shows this page's edits, and what they remake (WG-B4)
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Preview:").strong().color(accent(ui)));
        ui.label(page.wiring().text);
    });
    ui.add_space(4.0);
    if cx.read_only {
        ui.colored_label(ui.visuals().warn_fg_color, "Read-only: the game has this world open. Close it and press Check again.");
    }
    ui.horizontal(|ui| {
        let reset = reset_ops(page, cx);
        if ui.add_enabled(!reset.is_empty() && !cx.read_only, egui::Button::new("Reset page to vanilla").small()).clicked() {
            ops.push(Op::Many(reset, format!("page:{}", page.title())));
        }
    });
    let insts = instances(cx.cur);
    let fl = flags(ui.ctx());
    if fl.changed_only {
        ui.colored_label(accent(ui), "Changed only: rows that differ from vanilla (or have a problem). Turn it off in the sidebar or with Ctrl+D.");
    }
    for (n, section) in page.sections().iter().enumerate() {
        match section {
            Section::Fields(title, _) => {
                let rows: Vec<&Inst> = insts.iter().filter(|i| section.covers(&i.pattern)).collect();
                if fl.changed_only && !rows.iter().any(|i| cx.changed(&i.path) || i.spec.is_some_and(|s| !cx.problems(&i.path, s).is_empty())) {
                    continue;
                }
                collapsing_open(ui, title, &format!("sec-{}-{n}", page.title()), |ui| {
                    // (ST-ONBOARD) the jargon and the fine tuning sit behind an "Advanced" fold; it opens by itself when a row inside differs from
                    // vanilla, has a problem or is the hit of a search
                    let (adv, basic): (Vec<&Inst>, Vec<&Inst>) = rows.into_iter().partition(|i| i.spec.is_some_and(|s| s.adv));
                    if !basic.is_empty() {
                        grid(ui, ("grid", page.title(), n), |ui| {
                            for i in basic {
                                row(ui, cx, i, ops, false);
                            }
                        });
                    }
                    if !adv.is_empty() {
                        let now = ui.input(|i| i.time);
                        let flashing = adv.iter().any(|i| fl.flash.as_ref().is_some_and(|(pat, until)| *pat == i.pattern && now < *until));
                        let busy = adv.iter().any(|i| cx.changed(&i.path) || i.spec.is_some_and(|s| !cx.problems(&i.path, s).is_empty()));
                        let mut head = egui::CollapsingHeader::new(RichText::new(format!("Advanced ({})", adv.len())).color(ui.visuals().weak_text_color()))
                            .id_salt(format!("adv-{}-{n}", page.title()))
                            .default_open(busy);
                        if flashing {
                            head = head.open(Some(true));
                        }
                        head.show(ui, |ui| {
                            ui.weak("Fine tuning: the vanilla values are a good start. Hover a row for the setting's technical name.");
                            grid(ui, ("grid-adv", page.title(), n), |ui| {
                                for i in adv {
                                    row(ui, cx, i, ops, false);
                                }
                            });
                        });
                    }
                });
            }
            Section::BiomeTable => biome_table(ui, cx, ops),
            Section::Ores => ores(ui, cx, &insts, ops, OreList::Surface),
            Section::DeepOres => ores(ui, cx, &insts, ops, OreList::Deep),
            Section::CavePreset(deep) => crate::caves_ui::preset_bar(ui, cx, ops, *deep),
            Section::ExtraCarvers(deep) => crate::caves_ui::extra_carvers(ui, cx, ops, *deep),
            Section::StoneMix => crate::caves_ui::stone_mix(ui, cx, ops),
            Section::Decorators => decorators(ui, cx, &insts, ops),
            Section::Bands => crate::vertical::rules(ui, cx, ops),
            Section::BandBiomes => crate::vertical::biomes(ui, cx, ops),
            Section::SurfaceBiomes => {
                crate::surface::new_biome_button(ui, cx, ops);
                crate::vertical::biomes_titled(ui, cx, ops, "Biome editor", "sec-surface-biomes", true);
            }
            Section::Placement => {
                crate::surface::placements(ui, cx, ops);
                crate::rarity_ui::regions_section(ui, cx, ops);
                crate::formations_ui::formations_section(ui, cx, ops);
                crate::features_ui::features_section(ui, cx, ops);
            }
        }
        ui.add_space(4.0);
    }
}

/// The edits that put every value of the page back to vanilla (lists are replaced as a whole).
pub fn reset_ops(page: Page, cx: &Cx) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    // the biomes a reset of this page removes (id, name): what names them is repaired after the lists are reset
    let mut removed: Vec<(i64, String)> = Vec::new();
    let insts = instances(cx.cur);
    for section in page.sections() {
        let list = match section {
            Section::BiomeTable => {
                // (WG-BS) the per-biome sizes are part of the table's block
                if let Some(v) = get(cx.vanilla, "layers.biome_sizes") {
                    if get(cx.cur, "layers.biome_sizes") != Some(v) {
                        out.push(("layers.biome_sizes".to_string(), v.clone()));
                    }
                }
                Some("layers.biome_table")
            }
            Section::Ores => Some("ores"),
            Section::DeepOres => Some("deep.ores"),
            Section::CavePreset(_) => continue,
            Section::ExtraCarvers(false) => Some("carvers.extra"),
            Section::ExtraCarvers(true) => Some("deep.carvers.extra"),
            Section::StoneMix => Some("deep.stone_mix"),
            Section::Decorators => Some("decorators"),
            Section::Bands => Some("bands"),
            Section::BandBiomes | Section::SurfaceBiomes => {
                // (one list holds both kinds: each page resets only its own, a surface biome has a base height)
                let own_kind_is_surface = matches!(section, Section::SurfaceBiomes);
                let is_own = |b: &Value| b.get("base_height").is_some() == own_kind_is_surface;
                let cur_list = get(cx.cur, "band_biomes").and_then(Value::as_array);
                if let (Some(vanilla), Some(cur_list)) = (get(cx.vanilla, "band_biomes").and_then(Value::as_array), cur_list) {
                    let mut next: Vec<Value> = vanilla.clone();
                    next.extend(cur_list.iter().filter(|b| !is_own(b)).cloned());
                    if &next != cur_list {
                        for b in cur_list.iter().filter(|b| is_own(b)) {
                            if let Some(id) = b.get("id").and_then(Value::as_i64) {
                                removed.push((id, b.get("name").and_then(Value::as_str).unwrap_or("").to_string()));
                            }
                        }
                        out.push(("band_biomes".to_string(), Value::Array(next)));
                    }
                }
                continue;
            }
            Section::Placement => {
                for root in ["layers.placements", "layers.rare_variants", "layers.sub_biomes"] {
                    if let Some(v) = get(cx.vanilla, root) {
                        if get(cx.cur, root) != Some(v) {
                            out.push((root.to_string(), v.clone()));
                        }
                    }
                }
                // (WG-REGION) the lists vanilla leaves out of the document: a reset empties them
                for root in ["layers.regions", "layers.shore_variants", "layers.biome_rivers", "formations", "custom_features"] {
                    if get(cx.vanilla, root).is_none() && get(cx.cur, root).and_then(Value::as_array).is_some_and(|a| !a.is_empty()) {
                        out.push((root.to_string(), Value::Array(Vec::new())));
                    }
                }
                continue;
            }
            Section::Fields(..) => None,
        };
        if let Some(root) = list {
            if let Some(v) = get(cx.vanilla, root) {
                if get(cx.cur, root) != Some(v) {
                    out.push((root.to_string(), v.clone()));
                }
            }
            continue;
        }
        for i in insts.iter().filter(|i| section.covers(&i.pattern)) {
            if cx.changed(&i.path) {
                if let Some(v) = cx.vanilla_value(&i.path) {
                    out.push((i.path.clone(), v.clone()));
                }
            }
        }
    }
    if !removed.is_empty() {
        // (the lists above are reset first; then every place that still names a removed biome is repaired, on the document as it will be)
        let mut work = cx.cur.clone();
        for (path, v) in &out {
            let _ = crate::model::set(&mut work, path, v.clone());
        }
        for (id, name) in removed {
            out.extend(crate::biome_refs::repair_after_removal(&mut work, id, &name));
        }
    }
    out
}

fn biome_table(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>) {
    let section = Section::BiomeTable;
    collapsing_open(ui, section.title(), "sec-biome-table", |ui| {
        let Some(table) = get(cx.cur, "layers.biome_table").and_then(Value::as_array) else { return };
        let van_table = get(cx.vanilla, "layers.biome_table").and_then(Value::as_array);
        // (the share counts the weights of the user's own biomes too: the weighted-pick rows that reach the temperate regions)
        let total = crate::surface::temperate_total(cx.cur);
        ui.weak("How often each biome is picked on temperate land: weight divided by the sum of all weights, your own biomes' rows included. Vanilla gives every biome the same weight.");
        ui.horizontal(|ui| {
            ui.weak("These are the vanilla biomes. Your own biomes' weight and Size:");
            if ui.link("Surface biomes page").on_hover_text("The biome editor there has a Placed by row with the weight and the Size; the Placement section has all the rows").clicked() {
                ops.push(Op::Focus("goto:surface".into()));
            }
        });
        let spec = schema::spec_for("layers.biome_table[][1]").expect("spec");
        let mut removed = None;
        egui::Grid::new("biome_table_grid").num_columns(7).spacing([10.0, 6.0]).show(ui, |ui| {
            for (i, entry) in table.iter().enumerate() {
                let id = entry.get(0).cloned().unwrap_or(Value::Null);
                let weight = entry.get(1).cloned().unwrap_or(Value::Null);
                let van_w = van_table.and_then(|t| t.iter().find(|e| e.get(0) == Some(&id))).and_then(|e| e.get(1)).cloned();
                let changed = van_w.as_ref() != Some(&weight);
                ui.add_enabled_ui(!cx.read_only, |ui| {
                    if let Some(v) = control(ui, &format!("bt-{i}"), Kind::Biome, &id, false) {
                        ops.push(Op::Set(format!("layers.biome_table[{i}][0]"), v));
                    }
                });
                let own = format!("layers.biome_table[{i}][1]");
                let problems = cx.problems(&own, spec);
                ui.add_enabled_ui(!cx.read_only, |ui| {
                    if let Some(v) = control(ui, &own, spec.kind, &weight, !problems.is_empty()) {
                        ops.push(Op::Set(own.clone(), v));
                    }
                })
                .response
                .on_hover_text(spec.tip);
                // (WG-BS) the size of this biome's patches
                crate::surface::size_label(ui);
                crate::surface::size_control(ui, cx, id.as_i64().unwrap_or(-1), ops);
                let w = weight.as_f64().unwrap_or(0.0).max(0.0);
                let share = if total > 0.0 { w * 100.0 / total } else { 0.0 };
                let mut info = format!("{share:.1} %");
                match &van_w {
                    Some(v) => info.push_str(&format!("   vanilla weight {v}")),
                    None => info.push_str("   not in the vanilla table"),
                }
                let mut text = RichText::new(info);
                if changed {
                    text = text.color(accent(ui));
                }
                ui.label(text);
                if ui.add_enabled(table.len() > 1 && !cx.read_only, egui::Button::new("Remove").small()).on_hover_text("Take this biome out of the table").clicked() {
                    removed = Some(i);
                }
                ui.vertical(|ui| {
                    ui.set_max_width(260.0);
                    for p in problems {
                        ui.colored_label(ui.visuals().error_fg_color, &p.message);
                    }
                });
                ui.end_row();
            }
        });
        if let Some(i) = removed {
            let mut t = table.to_vec();
            t.remove(i);
            ops.push(Op::Set("layers.biome_table".into(), Value::Array(t)));
        }
        // problems of the table as a whole (the weights add up to 0 ...)
        for p in cx.issues.iter().filter(|p| p.path == "layers.biome_table" || p.path.starts_with("layers.biome_sizes")) {
            ui.colored_label(ui.visuals().error_fg_color, &p.message);
        }
        ui.horizontal(|ui| {
            ui.add_enabled_ui(!cx.read_only, |ui| {
                let present: Vec<i64> = table.iter().filter_map(|e| e.get(0).and_then(Value::as_i64)).collect();
                egui::ComboBox::from_id_salt("bt-add").width(170.0).selected_text("Add a biome ...").show_ui(ui, |ui| {
                    for (id, name) in schema::BIOME_NAMES.iter().enumerate() {
                        if !present.contains(&(id as i64)) && ui.selectable_label(false, *name).clicked() {
                            let mut t = table.to_vec();
                            t.push(json!([id, 1]));
                            ops.push(Op::Set("layers.biome_table".into(), Value::Array(t)));
                        }
                    }
                });
            });
            ui.weak(format!("Total weight {}", num_text(total)));
        });
    });
}

/// Which ore list a section edits: the surface one (`ores`) or the deep band's (`deep.ores`, WG-D8).
#[derive(Clone, Copy, PartialEq, Eq)]
enum OreList {
    Surface,
    Deep,
}

impl OreList {
    fn root(self) -> &'static str {
        match self {
            OreList::Surface => "ores",
            OreList::Deep => "deep.ores",
        }
    }
}

fn ore_title(cx: &Cx, list: OreList, i: usize) -> String {
    let root = list.root();
    let id = get(cx.cur, &format!("{root}[{i}].block")).and_then(Value::as_i64).unwrap_or(0);
    let count = num_text(get(cx.cur, &format!("{root}[{i}].count")).and_then(Value::as_f64).unwrap_or(0.0));
    let size = get(cx.cur, &format!("{root}[{i}].size")).and_then(Value::as_i64).unwrap_or(0);
    let g1 = |k: &str| get(cx.cur, &format!("{root}[{i}].{k}")).is_some();
    let extras = match (g1("curve"), g1("exposure")) {
        (true, true) => "   (curve, exposure)",
        (true, false) => "   (curve)",
        (false, true) => "   (exposure)",
        (false, false) => "",
    };
    format!("{}   {count} veins of {size}{extras}", block_name(id))
}

fn ores(ui: &mut Ui, cx: &Cx, insts: &[Inst], ops: &mut Vec<Op>, which: OreList) {
    let root = which.root();
    let prefix = format!("{root}[");
    let section = if which == OreList::Deep { Section::DeepOres } else { Section::Ores };
    collapsing_open(ui, section.title(), if which == OreList::Deep { "sec-deep-ores" } else { "sec-ores" }, |ui| {
        let Some(list) = get(cx.cur, root).and_then(Value::as_array) else { return };
        let van_len = get(cx.vanilla, root).and_then(Value::as_array).map_or(0, Vec::len);
        if list.len() != van_len {
            ui.weak(format!("The list has {} ores, vanilla has {van_len}: the vanilla column compares by position.", list.len()));
        }
        let mut removed = None;
        for i in 0..list.len() {
            let any_changed = insts.iter().filter(|n| n.pattern.starts_with(&prefix) && n.idx.first() == Some(&i)).any(|n| cx.changed(&n.path));
            if flags(ui.ctx()).changed_only && !any_changed {
                continue;
            }
            let mut title = RichText::new(ore_title(cx, which, i));
            if any_changed {
                title = title.strong().color(accent(ui));
            }
            egui::CollapsingHeader::new(title).id_salt((root, i)).default_open(true).show(ui, |ui| {
                grid(ui, (root, "ore-grid", i), |ui| {
                    for n in insts.iter().filter(|n| n.pattern.starts_with(&prefix) && n.idx.first() == Some(&i)) {
                        row(ui, cx, n, ops, false);
                    }
                });
                crate::ore_g1::editor(ui, cx, ops, root, i);
                ui.horizontal(|ui| {
                    if which == OreList::Surface {
                        let shown = cx.focus_ore == Some(i);
                        if ui.add_enabled(!shown, egui::Button::new(if shown { "Glowing in the 3D view" } else { "Show in 3D" }).small()).on_hover_text("Switch the 3D view to the ore view and make this ore glow brightest (editing a value of it does the same)").clicked() {
                            ops.push(Op::Focus(format!("ores[{i}]")));
                        }
                    }
                    if ui.add_enabled(!cx.read_only, egui::Button::new("Remove this ore").small()).clicked() {
                        removed = Some(i);
                    }
                });
            });
        }
        if let Some(i) = removed {
            let mut l = list.clone();
            l.remove(i);
            ops.push(Op::Set(root.into(), Value::Array(l)));
        }
        if ui.add_enabled(!cx.read_only, egui::Button::new("Add an ore")).on_hover_text("A new coal-like ore at the end of the list; change its block and numbers").clicked() {
            let mut l = list.clone();
            l.push(if which == OreList::Deep {
                json!({"block": 16, "size": 8, "count": 1, "min_y": -100, "max_y": -20, "dist": "linear"})
            } else {
                json!({"block": 16, "size": 8, "count": 1, "min_y": 0, "max_y": 64, "dist": "linear"})
            });
            ops.push(Op::Set(root.into(), Value::Array(l)));
        }
        if which == OreList::Deep
            && ui
                .add_enabled(!cx.read_only, egui::Button::new("Use the balanced ores"))
                .on_hover_text("The ore list of a new deep world: the diamonds are as dense as at y 11, 1.5 times as many next to air and a quarter as many inside rock, so strip mining down here does not pay. Replaces the list.")
                .clicked()
        {
            let l = serde_json::to_value(mc_worldgen_config::DeepConfig::balanced_ores()).unwrap_or(Value::Null);
            if l.is_array() {
                ops.push(Op::Set(root.into(), l));
            }
        }
        crate::ore_stats::panel(ui, cx);
    });
}

/// A per-biome lake chance (`decorators[i].water_lake_chance`): empty while the biome follows the world-wide value, so the
/// document leaves the key out; the box turns it into a number, and 0 means no lakes of that kind here.
fn lake_row(ui: &mut Ui, cx: &Cx, sel: usize, spec: &Spec, ops: &mut Vec<Op>, all_biomes: bool) {
    let field = spec.pat.rsplit('.').next().unwrap_or(spec.pat);
    // (the world value is the natural start)
    let start = get(cx.cur, &format!("features.{field}")).and_then(Value::as_f64).unwrap_or(4.0);
    opt_dec_row(ui, cx, &format!("decorators[{sel}].{field}"), spec, start, ops, all_biomes);
}

/// A per-biome number that is absent while the biome follows the world (a lake chance, a cave amount; `path` is its key in a vanilla
/// row or in a custom biome's `decorator`): a switch ("its own") that writes `start` or takes the key away, and the box. With
/// `all_biomes` (vanilla rows only) an edit goes to every vanilla row.
pub(crate) fn opt_dec_row(ui: &mut Ui, cx: &Cx, path: &str, spec: &Spec, start: f64, ops: &mut Vec<Op>, all_biomes: bool) {
    let path = path.to_string();
    let cur = get(cx.cur, &path).filter(|v| v.is_number());
    let problems = cx.problems(&path, spec);
    let tip = schema::row_tip(spec, None);
    let mut label = RichText::new(spec.label);
    if cur.is_some() {
        label = label.strong().color(accent(ui));
    }
    ui.label(label).on_hover_text(&tip);
    let mut edit = |v: Value| {
        let all = if all_biomes { all_biomes_edit(cx.cur, &path, &v) } else { None };
        ops.push(all.unwrap_or_else(|| Op::Set(path.clone(), v)));
    };
    ui.add_enabled_ui(!cx.read_only, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let mut on = cur.is_some();
            if ui.checkbox(&mut on, "").on_hover_text("Off: this biome uses the world value. On: this biome has its own number.").changed() {
                edit(if on { dec_json(start) } else { Value::Null });
            }
            match cur {
                Some(c) => {
                    if let Some(v) = control_ex(ui, &path, spec.kind, c, !problems.is_empty(), true) {
                        edit(v);
                    }
                    ui.weak("0 = none");
                }
                None => {
                    ui.weak("world value");
                }
            }
        });
    })
    .response
    .on_hover_text(&tip);
    ui.label("");
    ui.vertical(|ui| {
        ui.set_max_width(300.0);
        for p in problems {
            ui.colored_label(ui.visuals().error_fg_color, &p.message);
        }
    });
    ui.end_row();
}

/// Whether the built-in surface ruins may start in biome `id` by their own lists (the "default" of the per-biome switch).
pub(crate) fn ruins_by_default(id: i64) -> bool {
    mc_core::structure::ruins::surface_set().iter().any(|p| p.def.standalone.biomes.iter().any(|&b| i64::from(b) == id))
}

/// The edit of a biome's surface ruins switch (`path` = its `surface_ruins` key): `None` takes the key away (the default).
pub(crate) fn ruins_edit(cur: &Value, path: &str, v: Option<bool>, all_biomes: bool) -> Op {
    let value = v.map_or(Value::Null, Value::Bool);
    let all = if all_biomes { all_biomes_edit(cur, path, &value) } else { None };
    all.unwrap_or_else(|| Op::Set(path.to_string(), value))
}

/// The surface ruins switch of a biome (`path` = its `surface_ruins` key in a vanilla row or a custom biome's `decorator`): the default
/// (the key absent: the ruins' own lists), always, or never. With `all_biomes` (vanilla rows only) an edit goes to every vanilla row.
pub(crate) fn ruins_row(ui: &mut Ui, cx: &Cx, path: &str, biome: i64, ops: &mut Vec<Op>, all_biomes: bool) {
    let cur = get(cx.cur, path).and_then(Value::as_bool);
    let default = if ruins_by_default(biome) { "Default (yes)" } else { "Default (no)" };
    let text = |v: Option<bool>| match v {
        None => default,
        Some(true) => "Yes",
        Some(false) => "No",
    };
    let mut label = RichText::new("Surface ruins");
    if cur.is_some() {
        label = label.strong().color(accent(ui));
    }
    ui.label(label).on_hover_text(schema::RUINS_TIP);
    ui.add_enabled_ui(!cx.read_only, |ui| {
        egui::ComboBox::from_id_salt(("ruins-row", path)).width(140.0).selected_text(text(cur)).show_ui(ui, |ui| {
            for v in [None, Some(true), Some(false)] {
                if ui.selectable_label(v == cur, text(v)).clicked() && v != cur {
                    ops.push(ruins_edit(cx.cur, path, v, all_biomes));
                }
            }
        });
    })
    .response
    .on_hover_text(schema::RUINS_TIP);
    ui.end_row();
}

fn decorators(ui: &mut Ui, cx: &Cx, insts: &[Inst], ops: &mut Vec<Op>) {
    collapsing_open(ui, Section::Decorators.title(), "sec-decorators", |ui| {
        let Some(list) = get(cx.cur, "decorators").and_then(Value::as_array) else { return };
        ui.weak("Attempts per chunk of each plant or patch, by biome. A negative number means none.");
        ui.horizontal(|ui| {
            ui.weak("These are the vanilla biomes. Your own biomes have their own counts:");
            if ui.link("Surface biomes page").on_hover_text("The Biome editor there has the Decoration section of every biome of yours").clicked() {
                ops.push(Op::Focus("goto:surface".into()));
            }
        });
        if list.is_empty() {
            return;
        }
        // one biome at a time (picked here), or every biome at once ("Apply to all biomes")
        let (sel_key, all_key) = (egui::Id::new("decorator-biome"), egui::Id::new("decorator-all"));
        let mut sel: usize = ui.data_mut(|d| d.get_temp(sel_key)).unwrap_or(0).min(list.len() - 1);
        let mut all: bool = ui.data_mut(|d| d.get_temp(all_key)).unwrap_or(false);
        let tag = |i: usize| -> String {
            let id = list[i].get("biome").and_then(Value::as_i64).unwrap_or(-1);
            let marks = insts.iter().filter(|n| n.pattern.starts_with("decorators[") && n.idx.first() == Some(&i));
            let (changed, bad) = marks.fold((false, false), |(c, b), n| (c || cx.changed(&n.path), b || n.spec.is_some_and(|s| !cx.problems(&n.path, s).is_empty())));
            format!("{}{}{}", biome_name(id), if changed { " *" } else { "" }, if bad { " (problem)" } else { "" })
        };
        ui.horizontal(|ui| {
            ui.label("Biome");
            egui::ComboBox::from_id_salt("decorator-biome-pick").width(220.0).selected_text(tag(sel)).show_ui(ui, |ui| {
                for i in 0..list.len() {
                    if ui.selectable_label(i == sel, tag(i)).clicked() {
                        sel = i;
                    }
                }
            });
            ui.checkbox(&mut all, "Apply to all biomes").on_hover_text("An edit of a number below sets the same number in every vanilla biome's row (not your own biomes: they are edited on the Surface biomes page). Reset still puts back only the biome shown.");
        });
        ui.data_mut(|d| {
            d.insert_temp(sel_key, sel);
            d.insert_temp(all_key, all);
        });
        if all {
            ui.colored_label(ui.visuals().warn_fg_color, format!("Edits below change all {} vanilla biomes. A * in the list marks biomes that differ from vanilla.", list.len()));
        } else {
            ui.weak("A * in the list marks biomes that differ from vanilla.");
        }
        let id = list[sel].get("biome").and_then(Value::as_i64).unwrap_or(-1);
        ui.label(RichText::new(biome_name(id)).strong());
        let rows: Vec<&Inst> = insts.iter().filter(|n| n.pattern.starts_with("decorators[") && n.idx.first() == Some(&sel)).collect();
        grid(ui, ("dec-grid", sel), |ui| {
            for n in rows.into_iter().filter(|n| n.pattern != "decorators[].biome") {
                row(ui, cx, n, ops, all);
            }
            for spec in &schema::BIOME_LAKE_ROWS {
                lake_row(ui, cx, sel, spec, ops, all);
            }
            // (Studio audit C) the biome's share of the world's caves and ravines, and its surface ruins switch
            for spec in &schema::BIOME_CARVE_ROWS {
                let field = spec.pat.rsplit('.').next().unwrap_or(spec.pat);
                opt_dec_row(ui, cx, &format!("decorators[{sel}].{field}"), spec, 1.0, ops, all);
            }
            ruins_row(ui, cx, &format!("decorators[{sel}].surface_ruins"), id, ops, all);
        });
    });
}

#[cfg(test)]
mod audit_c_tests {
    use super::*;
    use crate::model::Editor;
    use mc_worldgen_config::WorldgenConfig;

    fn apply(e: &mut Editor, op: impl FnOnce(&Value) -> Op) {
        let doc = e.doc().clone();
        match op(&doc) {
            Op::Set(p, v) => {
                e.set(&p, v, 0.0).unwrap();
            }
            Op::Many(m, k) => {
                e.set_many(&m, &k, 0.0).unwrap();
            }
            Op::Focus(_) => {}
        }
    }

    /// Studio audit C: the surface ruins switch of a vanilla biome: on, off, back to the default (the key leaves), and "Apply to all biomes".
    #[test]
    fn the_ruins_switch_of_a_vanilla_biome_round_trips() {
        let mut e = Editor::new(WorldgenConfig::vanilla());
        assert!(ruins_by_default(1) && ruins_by_default(4) && !ruins_by_default(2) && !ruins_by_default(40), "plains and forest yes, desert and custom no");
        apply(&mut e, |d| ruins_edit(d, "decorators[2].surface_ruins", Some(true), false));
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        assert_eq!(e.cfg().gen.decorators[2].surface_ruins, Some(true));
        assert_eq!(e.cfg().format(), 3);
        apply(&mut e, |d| ruins_edit(d, "decorators[2].surface_ruins", Some(false), false));
        assert_eq!(e.cfg().gen.decorators[2].surface_ruins, Some(false));
        apply(&mut e, |d| ruins_edit(d, "decorators[2].surface_ruins", None, false));
        assert_eq!(e.cfg().gen.decorators[2].surface_ruins, None);
        assert!(get(e.doc(), "decorators[2].surface_ruins").is_none(), "the default: no key");
        assert_eq!(e.cfg().format(), 1);
        // every vanilla row at once
        apply(&mut e, |d| ruins_edit(d, "decorators[0].surface_ruins", Some(false), true));
        assert!(e.cfg().gen.decorators.iter().all(|d| d.surface_ruins == Some(false)));
        apply(&mut e, |d| ruins_edit(d, "decorators[0].surface_ruins", None, true));
        assert!(e.cfg().gen.decorators.iter().all(|d| d.surface_ruins.is_none()));
        // a cave amount through the same path the rows write (and the broadcast of "Apply to all biomes")
        apply(&mut e, |d| all_biomes_edit(d, "decorators[3].cave_amount", &json!(0)).unwrap());
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        assert!(e.cfg().gen.decorators.iter().all(|d| d.cave_amount == Some(0.0)));
        apply(&mut e, |_| Op::Set("decorators[3].cave_amount".into(), Value::Null));
        assert_eq!(e.cfg().gen.decorators[3].cave_amount, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::gen_value;
    use mc_worldgen_config::{GenConfig, WorldgenConfig};

    fn cx_of<'a>(cur: &'a Value, vanilla: &'a Value, issues: &'a [Issue]) -> Cx<'a> {
        Cx { cur, vanilla, issues, read_only: false, focus_ore: None, reg_names: &[] }
    }

    #[test]
    fn vanilla_values_pair_by_path_and_decorators_by_biome() {
        let vanilla = gen_value(&GenConfig::default());
        let mut cur = vanilla.clone();
        // swap two decorator rows: row 0 of cur is the old row 1, and the vanilla value is still found by biome
        let list = cur["decorators"].as_array_mut().unwrap();
        list.swap(0, 1);
        let b0 = cur["decorators"][0]["biome"].clone();
        let cx = cx_of(&cur, &vanilla, &[]);
        let v = cx.vanilla_value("decorators[0].tree_attempts").unwrap();
        let expect = vanilla["decorators"].as_array().unwrap().iter().find(|d| d["biome"] == b0).unwrap()["tree_attempts"].clone();
        assert_eq!(v, &expect);
        assert!(!cx.changed("decorators[0].tree_attempts"));
        assert!(!cx.changed("terrain.sea_level"));
        assert!(cx.vanilla_value("ores[99].size").is_none());
    }

    #[test]
    fn page_counts_are_kept_while_the_stamp_stays_and_made_again_when_it_moves() {
        let vanilla = gen_value(&GenConfig::default());
        let mut cfg = WorldgenConfig::vanilla();
        cfg.gen.carvers.caves.rarity = 3.0;
        let one = gen_value(&cfg.gen);
        cfg.gen.carvers.lava_level = 12;
        let two = gen_value(&cfg.gen);
        // without a stamp every call counts afresh
        set_stats_stamp(None);
        assert_eq!(page_stats(Page::Caves, &cx_of(&one, &vanilla, &[])).0, 1);
        assert_eq!(page_stats(Page::Caves, &cx_of(&two, &vanilla, &[])).0, 2);
        // with one, the counts of the stamp's document are kept ...
        set_stats_stamp(Some("a".into()));
        assert_eq!(page_stats(Page::Caves, &cx_of(&one, &vanilla, &[])).0, 1);
        assert_eq!(page_stats(Page::Caves, &cx_of(&two, &vanilla, &[])).0, 1, "kept: the stamp did not move");
        set_stats_stamp(Some("a".into()));
        assert_eq!(page_stats(Page::Caves, &cx_of(&two, &vanilla, &[])).0, 1, "the same stamp again keeps them");
        // ... and counted again when it moves
        set_stats_stamp(Some("b".into()));
        assert_eq!(page_stats(Page::Caves, &cx_of(&two, &vanilla, &[])).0, 2);
        set_stats_stamp(None);
    }

    #[test]
    fn changed_and_reset_ops_cover_a_page() {
        let vanilla = gen_value(&GenConfig::default());
        let mut cfg = WorldgenConfig::vanilla();
        cfg.gen.carvers.caves.rarity = 3.0;
        cfg.gen.carvers.lava_level = 12;
        cfg.gen.ores[2].count = 99.0;
        cfg.gen.ores.pop();
        let cur = gen_value(&cfg.gen);
        let cx = cx_of(&cur, &vanilla, &[]);
        assert_eq!(page_stats(Page::Caves, &cx).0, 2);
        assert_eq!(page_stats(Page::Terrain, &cx).0, 0);
        let caves = reset_ops(Page::Caves, &cx);
        assert_eq!(caves.len(), 2);
        assert!(caves.iter().any(|(p, v)| p == "carvers.caves.rarity" && *v == json!(15)));
        // the ore list is replaced as a whole
        let ores = reset_ops(Page::Ores, &cx);
        assert_eq!(ores.len(), 1);
        assert_eq!(ores[0].0, "ores");
        assert_eq!(ores[0].1.as_array().unwrap().len(), 8);
        // a vanilla document has nothing to reset
        let same = cx_of(&vanilla, &vanilla, &[]);
        assert!(Page::ALL.into_iter().all(|p| reset_ops(p, &same).is_empty()));
    }

    #[test]
    fn issues_map_to_pages() {
        assert_eq!(page_of_issue("terrain.sea_level"), Some(Page::SeaLevel));
        assert_eq!(page_of_issue("terrain.octaves[3]"), Some(Page::Terrain));
        assert_eq!(page_of_issue("ores[1].size"), Some(Page::Ores));
        assert_eq!(page_of_issue("ores[1]"), Some(Page::Ores));
        assert_eq!(page_of_issue("decoration.flower_y"), Some(Page::Decoration));
        assert_eq!(page_of_issue("layers.biome_table"), Some(Page::Biomes));
        assert_eq!(page_of_issue("decorators"), Some(Page::Decoration));
        assert_eq!(page_of_issue("carvers.caves.rarity"), Some(Page::Caves));
        assert_eq!(page_of_issue("name"), None);
    }

    #[test]
    fn problems_show_on_their_row_and_cross_rows() {
        let vanilla = gen_value(&GenConfig::default());
        let issues = vec![
            Issue { path: "terrain.sea_level".into(), message: "bad".into() },
            Issue { path: "ores[0]".into(), message: "range".into() },
        ];
        let cx = cx_of(&vanilla, &vanilla, &issues);
        let sea = schema::spec_for("terrain.sea_level").unwrap();
        assert_eq!(cx.problems("terrain.sea_level", sea).len(), 1);
        assert_eq!(cx.problems("terrain.horizontal_scale", schema::spec_for("terrain.horizontal_scale").unwrap()).len(), 0);
        let min_y = schema::spec_for("ores[].min_y").unwrap();
        let size = schema::spec_for("ores[].size").unwrap();
        assert_eq!(cx.problems("ores[0].min_y", min_y).len(), 1, "a checked-together value shows its parent's problem");
        assert_eq!(cx.problems("ores[0].size", size).len(), 0);
        assert_eq!(cx.problems("ores[1].min_y", min_y).len(), 0);
    }

    #[test]
    fn apply_to_all_biomes_sets_the_same_value_in_every_row() {
        let cur = gen_value(&GenConfig::default());
        let n = cur["decorators"].as_array().unwrap().len();
        let Some(Op::Many(edits, key)) = all_biomes_edit(&cur, "decorators[4].tree_attempts", &json!(7)) else { panic!("a broadcast") };
        assert_eq!(edits.len(), n);
        assert!(edits.iter().all(|(p, v)| p.ends_with(".tree_attempts") && *v == json!(7)));
        assert_eq!(edits[0].0, "decorators[0].tree_attempts");
        assert_eq!(key, "all-biomes:tree_attempts");
        // the row's name and class are never copied, other lists are not per-biome
        assert!(all_biomes_edit(&cur, "decorators[4].kind", &json!("desert")).is_none());
        assert!(all_biomes_edit(&cur, "decorators[4].biome", &json!(2)).is_none());
        assert!(all_biomes_edit(&cur, "ores[1].size", &json!(2)).is_none());
        // applied to the document: every biome gets it and the result is a config the generator takes
        let mut doc = cur.clone();
        for (p, v) in &edits {
            crate::model::set(&mut doc, p, v.clone()).unwrap();
        }
        let cfg: GenConfig = serde_json::from_value(doc).unwrap();
        assert!(cfg.decorators.iter().all(|d| d.tree_attempts == 7.0));
    }

    #[test]
    fn rounding_keeps_documents_clean() {
        assert_eq!(round6(684.4120000000001), 684.412);
        assert_eq!(round6(0.30000000000000004), 0.3);
        assert!(int_speed(0, 255) > 0.5 && int_speed(i32::MIN, 10) == 1.0);
        assert!(float_speed(f64::NEG_INFINITY, f64::INFINITY, 684.412) > 1.0);
        assert!((float_speed(0.0, 1.0, 0.01) - 1.0 / 300.0).abs() < 1e-9);
    }

    /// Draws every page for a vanilla document and for one full of problems (twice, so the second frame lays out with the
    /// first frame's sizes): nothing panics and no control reports an edit nobody made.
    #[test]
    fn every_page_draws_without_edits() {
        let vanilla = gen_value(&GenConfig::default());
        let mut broken = WorldgenConfig::vanilla();
        broken.gen.terrain.sea_level = 999;
        broken.gen.ores[0].min_y = 200;
        broken.gen.layers.biome_table.clear();
        broken.gen.carvers.caves.rarity = 0.0;
        let broken_doc = gen_value(&broken.gen);
        let issues = broken.validate();
        assert!(issues.len() >= 3);
        let ctx = egui::Context::default();
        for (cur, issues, read_only) in [(&vanilla, Vec::new(), false), (&broken_doc, issues, false), (&vanilla, Vec::new(), true)] {
            let cx = Cx { cur, vanilla: &vanilla, issues: &issues, read_only, focus_ore: None, reg_names: &[] };
            for page in Page::ALL {
                for _ in 0..2 {
                    let mut ops = Vec::new();
                    // the headless context has no painter to apply texture changes to: clear them (epaint asserts on dropped ones)
                    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| show_page(ui, page, &cx, &mut ops));
                    out.textures_delta.clear();
                    assert!(ops.is_empty(), "{}: {ops:?}", page.title());
                }
            }
        }
    }

    /// A document with one surface biome (id 40, placed by a weighted row) and one band biome (id 41, with a rule and a shore variant).
    fn two_kinds() -> crate::model::Editor {
        let mut e = crate::model::Editor::new(WorldgenConfig::vanilla());
        let (op, _) = crate::surface::add_surface_biome(e.doc(), &[]).unwrap();
        if let Op::Many(m, k) = op {
            e.set_many(&m, &k, 0.0).unwrap();
        }
        let (op, name) = crate::vertical::add_biome(e.doc(), &[]).unwrap();
        if let Op::Set(p, v) = op {
            e.set(&p, v, 1.0).unwrap();
        }
        if let Op::Set(p, v) = crate::vertical::add_rule(e.doc(), &name) {
            e.set(&p, v, 2.0).unwrap();
        }
        e.set("layers.shore_variants", json!([{"biome": 41, "width": [4.0, 8.0]}]), 3.0).unwrap();
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        e
    }

    #[test]
    fn resetting_one_biome_page_keeps_the_other_pages_biomes_and_repairs_what_names_the_removed() {
        let vanilla = gen_value(&GenConfig::default());
        // the Vertical page: the band biome, its rule and the shore variant that named it go; the surface biome and its row stay
        let mut e = two_kinds();
        let doc = e.doc().clone();
        let cx = cx_of(&doc, &vanilla, &[]);
        let edits = reset_ops(Page::Vertical, &cx);
        e.set_many(&edits, "reset", 10.0).unwrap();
        let g = &e.cfg().gen;
        assert_eq!(g.band_biomes.iter().map(|b| b.id).collect::<Vec<_>>(), [40]);
        assert!(g.bands.is_empty() && g.layers.shore_variants.is_empty());
        assert_eq!(g.layers.placements.len(), 1, "the surface biome keeps its row");
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        // the Surface page: the surface biome and its row go, the band biome and its rule stay
        let mut e = two_kinds();
        let doc = e.doc().clone();
        let cx = cx_of(&doc, &vanilla, &[]);
        let edits = reset_ops(Page::Surface, &cx);
        e.set_many(&edits, "reset", 10.0).unwrap();
        let g = &e.cfg().gen;
        assert_eq!(g.band_biomes.iter().map(|b| b.id).collect::<Vec<_>>(), [41]);
        assert_eq!(g.bands.len(), 1);
        assert!(g.layers.placements.is_empty());
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        // a page with only its own kind of biome (or none) resets as before
        let vanilla_cfg = gen_value(&GenConfig::default());
        let cx = cx_of(&vanilla_cfg, &vanilla, &[]);
        assert!(reset_ops(Page::Vertical, &cx).is_empty() && reset_ops(Page::Surface, &cx).is_empty());
    }

    #[test]
    fn a_surface_biomes_problems_count_on_and_go_to_the_surface_page() {
        let e = two_kinds();
        let doc = e.doc().clone();
        let vanilla = gen_value(&GenConfig::default());
        let issues = vec![
            Issue { path: "band_biomes[0].name".into(), message: "a".into() },
            Issue { path: "band_biomes[1].title".into(), message: "b".into() },
            Issue { path: "layers.placements[0].weight".into(), message: "c".into() },
        ];
        let cx = cx_of(&doc, &vanilla, &issues);
        assert_eq!(page_stats(Page::Surface, &cx).1, 2, "the surface biome and the placement row");
        assert_eq!(page_stats(Page::Vertical, &cx).1, 1, "the band biome");
        assert_eq!(page_of_issue_in(&doc, "band_biomes[0].name"), Some(Page::Surface));
        assert_eq!(page_of_issue_in(&doc, "band_biomes[1].title"), Some(Page::Vertical));
        assert_eq!(page_of_issue_in(&doc, "band_biomes"), Some(Page::Vertical));
        assert_eq!(page_of_issue_in(&doc, "terrain.sea_level"), Some(Page::SeaLevel));
    }
}

#[cfg(test)]
mod fix_d_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn apply_to_all_biomes_leaves_the_deserts_on_the_world_lake_value() {
        let cur = json!({"decorators": [{"biome": 1}, {"biome": 2}, {"biome": 17}, {"biome": 4}]});
        let targets = |v: Value| match all_biomes_edit(&cur, "decorators[0].water_lake_chance", &v) {
            Some(Op::Many(m, _)) => m.into_iter().map(|(p, _)| p).collect::<Vec<_>>(),
            _ => panic!("a Many"),
        };
        assert_eq!(targets(json!(3.0)), ["decorators[0].water_lake_chance", "decorators[3].water_lake_chance"]);
        assert_eq!(targets(json!(0.0)).len(), 4, "no lakes anywhere is fine for deserts too");
        assert_eq!(targets(Value::Null).len(), 4, "back to the world value everywhere");
        // other fields reach every row
        let Some(Op::Many(m, _)) = all_biomes_edit(&cur, "decorators[0].tree_attempts", &json!(3)) else { panic!() };
        assert_eq!(m.len(), 4);
    }

    /// Studio UX audit 1: the banner above the previews names the first problem, counts the others and knows its page.
    #[test]
    fn the_paused_banner_names_the_first_problem_and_its_page() {
        let doc = crate::model::gen_value(&mc_worldgen_config::GenConfig::default());
        assert!(paused_banner(&doc, &[]).is_none());
        let issues = vec![Issue { path: "carvers.extra[0].min_y".into(), message: "too low".into() }, Issue { path: "terrain.sea_level".into(), message: "x".into() }];
        let (text, page) = paused_banner(&doc, &issues).unwrap();
        assert_eq!(text, "carvers.extra[0].min_y: too low (and 1 more)");
        assert_eq!(page, Some(Page::Caves));
        let (text, _) = paused_banner(&doc, &issues[..1]).unwrap();
        assert_eq!(text, "carvers.extra[0].min_y: too low");
    }
}
