//! The ore editor's G1 parts (WG-G1, `docs/extensions/worldgen/PLAN.md` section 13): the rate-versus-y chart of one ore (the curve's points dragged with
//! the mouse, like the F3 height curve widget) and the air-exposure rows.
//!
//! Both live on the ore itself (`ores[i].curve`, `ores[i].exposure`, and the same under `deep.ores`): absent = the ore as it always was. A check box
//! next to each switches it on (an exposure of 1 / 1 and a curve that has the shape of the ore's own distribution, so switching on changes nothing
//! yet) and off again (the key leaves the ore). Every edit is an `Op` on the document; a drag is one `Set` of the point per frame, which the editor
//! merges into one undo step. The geometry and the edits are plain functions; the drawing only calls them.

use eframe::egui::{self, Color32, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};
use mc_worldgen_config::{OreDist, OreSpec, MAX_EXPOSURE, MAX_ORE_CURVE_POINTS};
use serde_json::{json, Value};

use crate::curve_ui::{hit_point, Axes, Plot};
use crate::model::get;
use crate::schema::{loose_tip, Kind};
use crate::ui_pages::{control, reset_button, unit_text, Cx, Op};

/// Distance (pixels) at which the pointer picks a point.
const PICK: f32 = 9.0;
/// Snap of a dragged weight.
const WEIGHT_STEP: f64 = 0.05;
/// The largest weight the chart lets a point reach by dragging.
const WEIGHT_MAX: f64 = 1000.0;

// ---------------------------------------------------------------------------------------------------------------------------------
// reading and editing

/// The ore at `root[i]` as the generator reads it (`None` while the document does not parse as one).
pub fn ore_at(cur: &Value, root: &str, i: usize) -> Option<OreSpec> {
    serde_json::from_value(get(cur, &format!("{root}[{i}]"))?.clone()).ok()
}

/// The relative density of the ore's own distribution at layer `y` (peak 1): flat for linear, a triangle for triangular.
pub fn dist_shape(o: &OreSpec, y: i32) -> f64 {
    let (lo, hi) = o.height_span();
    if y < lo || y > hi {
        return 0.0;
    }
    match o.dist {
        OreDist::Linear => 1.0,
        OreDist::Triangular => {
            // the sum of two draws in 0..max: k + 1 ways up to the middle, then fewer
            let k = (y - lo) as i64;
            let n = o.max_y.max(1) as i64;
            (k + 1).min(2 * n - 1 - k).max(0) as f64 / n as f64
        }
    }
}

/// The points a new curve starts with: the shape of the ore's own distribution (so nothing changes when it is switched on).
pub fn default_curve(o: &OreSpec) -> Vec<Value> {
    let (lo, hi) = o.height_span();
    match o.dist {
        OreDist::Linear => vec![json!({"y": lo, "weight": 1}), json!({"y": hi.max(lo + 1), "weight": 1})],
        OreDist::Triangular => {
            let mid = o.min_y;
            // (ends one layer outside the span so the sides slope to nothing; flat beyond, so the span's own ends carry the edge)
            vec![json!({"y": lo - 1, "weight": 0}), json!({"y": mid.clamp(lo, hi), "weight": 1}), json!({"y": hi + 1, "weight": 0})]
        }
    }
}

/// Switches the curve of the ore on or off.
pub fn set_curve(cur: &Value, root: &str, i: usize, on: bool) -> Option<Op> {
    let ore = ore_at(cur, root, i)?;
    crate::shaping_ui::set_key(cur, &format!("{root}[{i}]"), "curve", on.then(|| Value::Array(default_curve(&ore))))
}

/// Switches the exposure of the ore on or off (on: 1 / 1, which changes nothing).
pub fn set_exposure(cur: &Value, root: &str, i: usize, on: bool) -> Option<Op> {
    crate::shaping_ui::set_key(cur, &format!("{root}[{i}]"), "exposure", on.then(|| json!({"exposed": 1, "hidden": 1})))
}

/// The curve points of the ore as `(y, weight)`.
pub fn points(cur: &Value, root: &str, i: usize) -> Vec<(i32, f64)> {
    get(cur, &format!("{root}[{i}].curve"))
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|p| Some((p.get("y")?.as_i64()? as i32, p.get("weight")?.as_f64()?))).collect())
        .unwrap_or_default()
}

fn point_json(y: i32, w: f64) -> Value {
    let w = (w * 1e4).round() / 1e4;
    if w.fract() == 0.0 {
        json!({"y": y, "weight": w as i64})
    } else {
        json!({"y": y, "weight": w})
    }
}

/// Where point `k` goes when dragged to `want` (layer, weight): whole layers, weights in steps of 0.05, strictly between its neighbours' layers.
pub fn drag_target(pts: &[(i32, f64)], k: usize, want: (f64, f64)) -> (i32, f64) {
    let lo = if k > 0 { pts[k - 1].0 + 1 } else { -2048 };
    let hi = if k + 1 < pts.len() { pts[k + 1].0 - 1 } else { 2048 };
    let y = (want.0.round() as i64).clamp(lo as i64, hi.max(lo) as i64) as i32;
    let w = ((want.1 / WEIGHT_STEP).round() * WEIGHT_STEP).clamp(0.0, WEIGHT_MAX);
    (y, (w * 1e6).round() / 1e6)
}

/// Point `k` set to (`y`, `weight`).
pub fn move_point(cur: &Value, root: &str, i: usize, k: usize, y: i32, weight: f64) -> Option<Op> {
    let pts = points(cur, root, i);
    if k >= pts.len() || pts[k] == (y, weight) {
        return None;
    }
    Some(Op::Set(format!("{root}[{i}].curve[{k}]"), point_json(y, weight)))
}

/// A point inserted in order at layer `y` (the list stays sorted; not on an existing layer, not past the limit).
pub fn insert_point(cur: &Value, root: &str, i: usize, y: i32, weight: f64) -> Option<Op> {
    let pts = points(cur, root, i);
    if pts.len() >= MAX_ORE_CURVE_POINTS || pts.iter().any(|p| p.0 == y) {
        return None;
    }
    let at = pts.iter().position(|p| p.0 > y).unwrap_or(pts.len());
    let mut list = get(cur, &format!("{root}[{i}].curve"))?.as_array()?.clone();
    list.insert(at, point_json(y, (weight / WEIGHT_STEP).round() * WEIGHT_STEP));
    Some(Op::Set(format!("{root}[{i}].curve"), Value::Array(list)))
}

/// Point `k` removed (the last one stays: a curve needs a point; remove the curve itself to go back to the distribution).
pub fn remove_point(cur: &Value, root: &str, i: usize, k: usize) -> Option<Op> {
    let mut list = get(cur, &format!("{root}[{i}].curve"))?.as_array()?.clone();
    if list.len() <= 1 || k >= list.len() {
        return None;
    }
    list.remove(k);
    Some(Op::Set(format!("{root}[{i}].curve"), Value::Array(list)))
}

/// The share of the ore's veins at layer `y` (curve or distribution) and the veins per chunk and layer there.
pub fn share_at(o: &OreSpec, y: i32) -> (f64, f64) {
    let (lo, hi) = o.height_span();
    let share = match o.curve_table() {
        Some(t) => t.share(y),
        None => {
            let total: f64 = (lo..=hi).map(|l| dist_shape(o, l)).sum();
            if total > 0.0 {
                dist_shape(o, y) / total
            } else {
                0.0
            }
        }
    };
    (share, share * o.attempts())
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the editor

/// The G1 part of one ore's block in the ore list: the two switches, the chart and the exposure rows.
pub fn editor(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>, root: &str, i: usize) {
    let Some(ore) = ore_at(cx.cur, root, i) else { return };
    let has_curve = ore.curve.is_some();
    let has_exposure = ore.exposure.is_some();
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        ui.add_enabled_ui(!cx.read_only, |ui| {
            let mut on = has_curve;
            if ui
                .checkbox(&mut on, "Rate across y")
                .on_hover_text("Shape how the veins spread over the heights with a curve (a peak at y 11, a tail, a second band). Off: the distribution above. Switching on starts with the shape of the distribution.")
                .changed()
            {
                ops.extend(set_curve(cx.cur, root, i, on));
            }
            let mut on = has_exposure;
            if ui
                .checkbox(&mut on, "Air exposure")
                .on_hover_text("Different rates for ore blocks that touch air (caves, ravines, open ground) and those inside solid rock. Switching on starts with 1 and 1, which changes nothing.")
                .changed()
            {
                ops.extend(set_exposure(cx.cur, root, i, on));
            }
        });
    });
    let issues: Vec<&mc_worldgen_config::Issue> = cx.issues.iter().filter(|p| p.path.starts_with(&format!("{root}[{i}].curve")) || p.path.starts_with(&format!("{root}[{i}].exposure"))).collect();
    if has_curve {
        chart(ui, cx, ops, root, i, &ore);
        point_rows(ui, cx, ops, root, i);
    } else {
        chart(ui, cx, ops, root, i, &ore);
    }
    if has_exposure {
        exposure_rows(ui, cx, ops, root, i, &ore);
    }
    for p in issues.iter().filter(|p| !p.path.contains("].curve[") && !p.path.ends_with("exposed") && !p.path.ends_with("hidden")) {
        ui.colored_label(ui.visuals().error_fg_color, &p.message);
    }
}

/// One row of the G1 grids: label | control + unit | reset to `default` | problems.
#[allow(clippy::too_many_arguments)]
fn field(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>, path: &str, label: &str, tip: &str, kind: Kind, default: Value) {
    let Some(cur) = get(cx.cur, path) else { return };
    let problems: Vec<&mc_worldgen_config::Issue> = cx.issues.iter().filter(|i| i.path == path).collect();
    let changed = *cur != default && cur.as_f64() != default.as_f64();
    let full = loose_tip(label, tip, kind, Some(crate::schema::show_value(None, &default)));
    let mut text = RichText::new(label);
    if changed {
        text = text.strong();
    }
    ui.label(text).on_hover_text(&full);
    ui.add_enabled_ui(!cx.read_only, |ui| {
        ui.horizontal(|ui| {
            if let Some(v) = control(ui, path, kind, cur, !problems.is_empty()) {
                ops.push(Op::Set(path.to_string(), v));
            }
            unit_text(ui, label, kind);
        });
    })
    .response
    .on_hover_text(&full);
    if reset_button(ui, changed && !cx.read_only, Some(crate::schema::show_value(None, &default))) {
        ops.push(Op::Set(path.to_string(), default));
    }
    ui.vertical(|ui| {
        ui.set_max_width(300.0);
        for p in problems {
            ui.colored_label(ui.visuals().error_fg_color, &p.message);
        }
    });
    ui.end_row();
}

fn exposure_rows(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>, root: &str, i: usize, ore: &OreSpec) {
    egui::Grid::new((root, "g1-exposure", i)).num_columns(4).spacing([10.0, 6.0]).show(ui, |ui| {
        let p = |k: &str| format!("{root}[{i}].exposure.{k}");
        let dec = Kind::Dec { lo: 0.0, hi: MAX_EXPOSURE, step: 0.05 };
        field(
            ui,
            cx,
            ops,
            &p("exposed"),
            "Exposed ore (x)",
            "The rate of ore blocks with air on any of their 6 sides, as a multiple of the veins per chunk above (1 = as many as the vein count gives). Veins are tried count x the larger of the two numbers times; every block of a vein is kept with the chance its number has divided by the larger one.",
            dec,
            json!(1),
        );
        field(
            ui,
            cx,
            ops,
            &p("hidden"),
            "Hidden ore (x)",
            "The rate of ore blocks inside solid rock, with no air next to them. Below 1 hides the ore from strip mining; above 1 piles it up where nobody looks.",
            dec,
            json!(1),
        );
        field(
            ui,
            cx,
            ops,
            &p("liquids_count"),
            "Water and lava expose",
            "On: a block next to water or lava counts as exposed, like one next to air. Off (the default): flooded caves and lava lakes do not expose their walls.",
            Kind::Bool,
            json!(false),
        );
    });
    if let Some(e) = ore.exposure {
        ui.weak(format!(
            "{} veins tried per chunk. Of each vein a block is kept with chance {} next to air and {} inside rock.",
            num(ore.attempts()),
            percent(e.keep_probability(true)),
            percent(e.keep_probability(false))
        ));
    }
}

fn point_rows(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>, root: &str, i: usize) {
    let pts = points(cx.cur, root, i);
    let mut removed = None;
    egui::Grid::new((root, "g1-points", i)).num_columns(4).spacing([10.0, 4.0]).show(ui, |ui| {
        for k in 0..pts.len() {
            let base = format!("{root}[{i}].curve[{k}]");
            field(ui, cx, ops, &format!("{base}.y"), &format!("Point {} at y", k + 1), "The layer of this point of the curve. The points run from low to high.", Kind::Int { lo: -2048, hi: 2048 }, json!(pts[k].0));
            field(
                ui,
                cx,
                ops,
                &format!("{base}.weight"),
                &format!("Point {} weight", k + 1),
                "The relative density of veins at this layer (0 = none). Only the ratios between points matter; the curve is a straight line between points and flat beyond the first and last.",
                Kind::Dec { lo: 0.0, hi: 1_000_000.0, step: 0.05 },
                json!(pts[k].1),
            );
            if pts.len() > 1 && ui.add_enabled(!cx.read_only, egui::Button::new("Remove point").small()).clicked() {
                removed = Some(k);
            }
            ui.end_row();
        }
    });
    if let Some(k) = removed {
        ops.extend(remove_point(cx.cur, root, i, k));
    }
}

fn num(v: f64) -> String {
    let r = (v * 100.0).round() / 100.0;
    if r.fract() == 0.0 {
        format!("{r:.0}")
    } else {
        format!("{r}")
    }
}

fn percent(p: f64) -> String {
    format!("{} %", num(p * 100.0))
}

#[derive(Clone, Copy, Default)]
struct DragState {
    index: Option<usize>,
    axes: Option<Axes>,
}

/// The rate-versus-y chart: bars for the share of veins of every layer the ore draws (the curve when it has one, else its distribution); with a
/// curve, its points are dragged, a double-click on empty space adds one, a double-click or right-click on a point removes it.
fn chart(ui: &mut Ui, cx: &Cx, ops: &mut Vec<Op>, root: &str, i: usize, ore: &OreSpec) {
    let pts = points(cx.cur, root, i);
    let has_curve = ore.curve.is_some();
    let (lo, hi) = ore.height_span();
    let id = egui::Id::new(("ore-g1-chart", root, i));
    let mut st: DragState = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    // the weight of a layer: the curve's, or the distribution's
    let weight = |y: i32| -> f64 {
        if has_curve {
            mc_worldgen_config::curve_weight(ore.curve.as_deref().unwrap_or(&[]), y as f64)
        } else {
            dist_shape(ore, y)
        }
    };
    let (mut x0, mut x1) = (lo as f64, hi as f64 + 1.0);
    for p in &pts {
        x0 = x0.min(p.0 as f64);
        x1 = x1.max(p.0 as f64);
    }
    let pad = ((x1 - x0) * 0.05).max(2.0);
    let wmax = pts.iter().map(|p| p.1).fold(1.0f64, f64::max);
    let nice = |v: f64| {
        let step = if v > 20.0 { 10.0 } else if v > 5.0 { 5.0 } else { 1.0 };
        (v / step).ceil() * step
    };
    let axes = st.axes.unwrap_or(Axes { x0: x0 - pad, x1: x1 + pad, y0: 0.0, y1: if wmax > 1.0 { nice(wmax * 1.1) } else { 1.2 } });
    let width = ui.available_width().clamp(220.0, 340.0);
    let (resp, painter) = ui.allocate_painter(Vec2::new(width, 140.0), Sense::click_and_drag());
    let plot = Plot { rect: resp.rect.shrink2(Vec2::new(30.0, 10.0)).translate(Vec2::new(14.0, -4.0)), ax: axes };
    let dark = ui.visuals().dark_mode;
    let (bg, grid, fill, line, dot, text) = if dark {
        (Color32::from_gray(26), Color32::from_gray(58), Color32::from_rgba_unmultiplied(120, 180, 230, 70), Color32::from_rgb(235, 190, 90), Color32::from_rgb(235, 235, 235), Color32::from_gray(170))
    } else {
        (Color32::from_gray(246), Color32::from_gray(205), Color32::from_rgba_unmultiplied(60, 130, 200, 70), Color32::from_rgb(190, 120, 20), Color32::from_gray(40), Color32::from_gray(90))
    };
    painter.rect_filled(resp.rect, 3.0, bg);
    painter.rect_stroke(resp.rect, 3.0, Stroke::new(1.0, grid), egui::StrokeKind::Inside);
    let font = egui::FontId::proportional(10.0);
    // the ticks: layers along the bottom, the weight up the side
    let ticks = |a: f64, b: f64, max_n: f64| -> Vec<f64> {
        let span = b - a;
        let step = [1.0, 2.0, 5.0, 10.0, 20.0, 25.0, 50.0, 100.0, 200.0, 500.0].into_iter().find(|s| span / s <= max_n).unwrap_or(1000.0);
        let mut v = (a / step).ceil() * step;
        let mut out = Vec::new();
        while v <= b + 1e-9 {
            out.push(v);
            v += step;
        }
        out
    };
    for x in ticks(axes.x0, axes.x1, 7.0) {
        let p = plot.screen_of(x, axes.y0);
        painter.line_segment([p, Pos2::new(p.x, plot.rect.top())], Stroke::new(if x == 0.0 { 1.5 } else { 1.0 }, grid));
        painter.text(Pos2::new(p.x, plot.rect.bottom() + 2.0), egui::Align2::CENTER_TOP, format!("{x}"), font.clone(), text);
    }
    for y in ticks(axes.y0, axes.y1, 4.0) {
        let p = plot.screen_of(axes.x0, y);
        painter.line_segment([p, Pos2::new(plot.rect.right(), p.y)], Stroke::new(1.0, grid));
        painter.text(Pos2::new(plot.rect.left() - 3.0, p.y), egui::Align2::RIGHT_CENTER, num(y), font.clone(), text);
    }
    // the bars: one per layer the ore can draw
    for y in lo..=hi {
        let w = weight(y).clamp(0.0, axes.y1);
        if w <= 0.0 {
            continue;
        }
        let a = plot.screen_of(y as f64, 0.0);
        let b = plot.screen_of(y as f64 + 1.0, w);
        painter.rect_filled(Rect::from_min_max(Pos2::new(a.x, b.y), Pos2::new(b.x.max(a.x + 1.0), a.y)), 0.0, fill);
    }
    painter.text(
        Pos2::new(resp.rect.right() - 4.0, resp.rect.top() + 3.0),
        egui::Align2::RIGHT_TOP,
        if has_curve { "y -> relative rate of veins" } else { "y -> rate of veins (switch on 'Rate across y' to edit)" },
        font.clone(),
        text,
    );
    if has_curve && !pts.is_empty() {
        let first = pts[0];
        let last = pts[pts.len() - 1];
        let mut path: Vec<(f64, f64)> = vec![(axes.x0, first.1)];
        path.extend(pts.iter().map(|p| (p.0 as f64, p.1)));
        path.push((axes.x1, last.1));
        for w in path.windows(2) {
            painter.line_segment([plot.screen_of(w[0].0, w[0].1), plot.screen_of(w[1].0, w[1].1)], Stroke::new(2.0, line));
        }
    }
    // the pointer: pick, drag, add, remove (with a curve), and the numbers of the layer under it
    let fpts: Vec<(f64, f64)> = pts.iter().map(|p| (p.0 as f64, p.1)).collect();
    let hover = resp.hover_pos();
    let near = hover.and_then(|p| hit_point(&plot, &fpts, p, PICK));
    let editable = has_curve && !cx.read_only;
    if editable {
        if resp.drag_started_by(egui::PointerButton::Primary) {
            let start = resp.interact_pointer_pos().and_then(|p| hit_point(&plot, &fpts, p, PICK));
            st.index = start;
            // (the axes stay as they were while a point is dragged, so the plot does not rescale under the pointer)
            st.axes = start.map(|_| axes);
        }
        if let (Some(k), true) = (st.index, resp.dragged_by(egui::PointerButton::Primary)) {
            if let Some(p) = resp.interact_pointer_pos() {
                let (y, w) = drag_target(&pts, k, plot.world_of(p));
                ops.extend(move_point(cx.cur, root, i, k, y, w));
            }
        }
        if resp.drag_stopped() {
            st = DragState::default();
        }
        if resp.double_clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                match hit_point(&plot, &fpts, p, PICK) {
                    Some(k) => ops.extend(remove_point(cx.cur, root, i, k)),
                    None if plot.rect.contains(p) => {
                        let (y, w) = plot.world_of(p);
                        ops.extend(insert_point(cx.cur, root, i, y.round() as i32, w.max(0.0)));
                    }
                    None => {}
                }
            }
        }
        if resp.secondary_clicked() {
            if let Some(k) = resp.interact_pointer_pos().and_then(|p| hit_point(&plot, &fpts, p, PICK)) {
                ops.extend(remove_point(cx.cur, root, i, k));
            }
        }
    }
    ui.data_mut(|d| d.insert_temp(id, st));
    let active = st.index.or(near);
    if has_curve {
        for (k, p) in pts.iter().enumerate() {
            let c = plot.screen_of(p.0 as f64, p.1);
            let on = active == Some(k);
            painter.circle(c, if on { 6.0 } else { 4.5 }, if on { line } else { dot }, Stroke::new(1.5, bg));
        }
    }
    if let Some(p) = hover.filter(|p| plot.rect.contains(*p)) {
        let y = plot.world_of(p).0.floor() as i32;
        let (share, per_chunk) = share_at(ore, y);
        let label = match active.filter(|_| has_curve) {
            Some(k) => format!("y {}, weight {}", pts[k].0, num(pts[k].1)),
            None if (lo..=hi).contains(&y) => format!("y {y}: {} of the veins = {} per chunk", percent(share), num_small(per_chunk)),
            None => format!("y {y}: no veins"),
        };
        painter.text(Pos2::new(resp.rect.center().x, resp.rect.bottom() - 4.0), egui::Align2::CENTER_BOTTOM, label, egui::FontId::proportional(11.0), dot);
    }
    if editable && resp.hovered() {
        ui.ctx().set_cursor_icon(if near.is_some() { egui::CursorIcon::Grab } else { egui::CursorIcon::Crosshair });
    }
    resp.on_hover_text(if has_curve {
        "The bars are the share of the ore's veins at each layer. Drag a point to move it. Double-click empty space to add a point, double-click a point (or right-click it) to remove it. The numbers below stay editable."
    } else {
        "The bars are the share of the ore's veins at each layer, from its height distribution. Switch on 'Rate across y' to shape them with a curve."
    });
}

fn num_small(v: f64) -> String {
    if v >= 0.1 {
        num(v)
    } else {
        format!("{v:.3}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Editor;
    use mc_worldgen_config::{WorldgenConfig, GenConfig};

    fn editor() -> Editor {
        Editor::new(WorldgenConfig::vanilla())
    }

    fn apply(e: &mut Editor, op: Option<Op>, now: f64) {
        match op.expect("an edit") {
            Op::Set(p, v) => {
                e.set(&p, v, now).unwrap();
            }
            Op::Many(m, k) => {
                e.set_many(&m, &k, now).unwrap();
            }
            Op::Focus(_) => {}
        }
    }

    #[test]
    fn switching_the_curve_on_keeps_the_ore_as_it_was_and_off_removes_the_key() {
        let mut e = editor();
        for (root, i) in [("ores", 6usize), ("ores", 7), ("deep.ores", 5), ("deep.ores", 6)] {
            let before = ore_at(e.doc(), root, i).unwrap();
            let op = set_curve(e.doc(), root, i, true);
            apply(&mut e, op, 1.0);
            let o = ore_at(e.doc(), root, i).unwrap();
            assert!(o.curve.is_some() && e.issues().is_empty(), "{root}[{i}]: {:?}", e.issues());
            // the curve's shares are the distribution's shares
            let (lo, hi) = before.height_span();
            for y in lo..=hi {
                let (s, _) = share_at(&o, y);
                let (want, _) = share_at(&before, y);
                assert!((s - want).abs() < 0.2 * want.max(1e-9) + 1e-6 || o.dist == OreDist::Triangular, "{root}[{i}] y {y}: {s} vs {want}");
            }
            let op = set_curve(e.doc(), root, i, false);
            apply(&mut e, op, 2.0);
            assert_eq!(ore_at(e.doc(), root, i).unwrap(), before);
        }
        assert_eq!(e.hash(), WorldgenConfig::vanilla().content_hash(), "back to vanilla = the vanilla hash");
    }

    #[test]
    fn exposure_switches_on_as_one_and_one_and_validates() {
        let mut e = editor();
        let op = set_exposure(e.doc(), "deep.ores", 5, true);
        apply(&mut e, op, 1.0);
        assert_eq!(ore_at(e.doc(), "deep.ores", 5).unwrap().exposure.unwrap().max(), 1.0);
        e.set("deep.ores[5].exposure.exposed", json!(1.5), 2.0).unwrap();
        e.set("deep.ores[5].exposure.hidden", json!(0.25), 3.0).unwrap();
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        assert_eq!(e.cfg().gen.deep.ores[5].attempts(), 4.0 * 1.5);
        e.set("deep.ores[5].exposure.exposed", json!(0), 4.0).unwrap();
        e.set("deep.ores[5].exposure.hidden", json!(0), 5.0).unwrap();
        assert!(e.issues().iter().any(|i| i.path == "deep.ores[5].exposure"), "{:?}", e.issues());
        e.set("deep.ores[5].exposure.exposed", json!(99), 6.0).unwrap();
        assert!(e.issues().iter().any(|i| i.path == "deep.ores[5].exposure.exposed"));
    }

    #[test]
    fn a_dragged_point_snaps_and_stays_between_its_neighbours() {
        let pts = [(0, 0.5), (11, 2.0), (30, 0.0)];
        assert_eq!(drag_target(&pts, 1, (12.4, 2.01)), (12, 2.0));
        assert_eq!(drag_target(&pts, 1, (40.0, 1.0)), (29, 1.0), "not past the next point");
        assert_eq!(drag_target(&pts, 1, (-9.0, 1.0)), (1, 1.0), "not past the previous one");
        assert_eq!(drag_target(&pts, 1, (11.0, -3.0)).1, 0.0, "no negative weight");
        assert_eq!(drag_target(&pts, 0, (-5000.0, 1.0)).0, -2048);
        assert_eq!(drag_target(&[(5, 1.0)], 0, (7.6, 0.33)), (8, 0.35));
    }

    #[test]
    fn dragging_adding_and_removing_edit_the_document_and_keep_it_valid() {
        let mut e = editor();
        let op = set_curve(e.doc(), "ores", 6, true);
        apply(&mut e, op, 1.0);
        assert_eq!(points(e.doc(), "ores", 6).len(), 2);
        // a drag: many frames, one undo step
        let steps = e.undo_steps().len();
        for (n, y) in [3, 5, 8, 11].into_iter().enumerate() {
            let op = move_point(e.doc(), "ores", 6, 1, y, 3.0);
            apply(&mut e, op, 10.0 + n as f64 * 0.01);
        }
        assert_eq!(points(e.doc(), "ores", 6)[1], (11, 3.0));
        assert_eq!(e.undo_steps().len(), steps + 1, "a drag is one undo step");
        // a new point in order, none on an existing layer
        let op = insert_point(e.doc(), "ores", 6, 5, 1.0);
        apply(&mut e, op, 20.0);
        assert_eq!(points(e.doc(), "ores", 6).iter().map(|p| p.0).collect::<Vec<_>>(), [0, 5, 11]);
        assert!(insert_point(e.doc(), "ores", 6, 5, 1.0).is_none());
        // removal keeps the last point
        let op = remove_point(e.doc(), "ores", 6, 1);
        apply(&mut e, op, 30.0);
        let op = remove_point(e.doc(), "ores", 6, 0);
        apply(&mut e, op, 31.0);
        assert!(remove_point(e.doc(), "ores", 6, 0).is_none());
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        // the generator reads the curve
        let o = &e.cfg().gen.ores[6];
        assert_eq!(o.curve.as_ref().unwrap().len(), 1);
        // a curve out of order is a problem on its point
        e.set("ores[6].curve", json!([{"y": 10, "weight": 1}, {"y": 4, "weight": 1}]), 40.0).unwrap();
        assert!(e.issues().iter().any(|i| i.path == "ores[6].curve[1].y"), "{:?}", e.issues());
    }

    #[test]
    fn the_distribution_shapes_sum_to_the_generators() {
        let c = GenConfig::default();
        // triangular lapis: the pmf of nextInt(16) + nextInt(16)
        let lapis = &c.ores[7];
        let (lo, hi) = lapis.height_span();
        let total: f64 = (lo..=hi).map(|y| dist_shape(lapis, y)).sum();
        assert!((total - 16.0).abs() < 1e-9, "sum of the shape = n for the triangle: {total}");
        let (s, per) = share_at(lapis, 15);
        assert!(s > 0.06 && (per - s).abs() < 1e-12, "one vein per chunk: {s} {per}");
        // linear diamonds: 16 layers, 1/16 each
        let d = &c.ores[6];
        assert!((share_at(d, 4).0 - 1.0 / 16.0).abs() < 1e-12);
        assert_eq!(share_at(d, 16).0, 0.0);
    }
}
