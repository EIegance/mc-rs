//! The graph editor of a biome's height curve (WG-F3): the curve of `band_biomes[i].shaping.height_curve` drawn as a plot, with the points
//! dragged by the mouse. Double-click on empty space adds a point there, double-click (or right-click) on a point removes it. The numeric
//! rows under it stay: this is another way to enter the same numbers, and every change is an `Op` on the document like theirs (a drag is one
//! `Set` of the point per frame, which the editor merges into one undo step).
//!
//! The geometry (axes, hit test, the clamp that keeps the points in increasing order) and the edits are plain functions; the drawing only
//! calls them.

use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use serde_json::{json, Value};

use crate::model::get;
use crate::ui_pages::{Cx, Op};
use crate::vertical::arr;
use mc_worldgen_config::MAX_CURVE_POINTS;

/// Snap of a dragged point: noise input 0.01, y input 1 block, offsets half a block.
const NOISE_STEP: f64 = 0.01;
const Y_STEP: f64 = 1.0;
const OFFSET_STEP: f64 = 0.5;
/// Distance (pixels) at which the pointer picks a point.
const PICK: f32 = 9.0;
/// The steepest slope a y curve may have (the validator's limit).
const MAX_Y_SLOPE: f64 = 0.95;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Axes {
    pub x0: f64,
    pub x1: f64,
    pub y0: f64,
    pub y1: f64,
}

/// The ranges the plot shows: noise input -1..1; y input the points' span with room round it; the offset range from the points, 0 always inside.
pub fn axes_for(noise: bool, pts: &[(f64, f64)]) -> Axes {
    let (mut lo, mut hi) = (0.0f64, 0.0f64);
    for p in pts {
        lo = lo.min(p.1);
        hi = hi.max(p.1);
    }
    let pad = ((hi - lo) * 0.2).max(8.0);
    let round = |v: f64, up: bool| if up { (v / 10.0).ceil() * 10.0 } else { (v / 10.0).floor() * 10.0 };
    let (y0, y1) = (round(lo - pad, false), round(hi + pad, true));
    if noise {
        return Axes { x0: -1.0, x1: 1.0, y0, y1 };
    }
    let (mut a, mut b) = (f64::MAX, f64::MIN);
    for p in pts {
        a = a.min(p.0);
        b = b.max(p.0);
    }
    if pts.is_empty() {
        (a, b) = (60.0, 100.0);
    }
    let px = ((b - a) * 0.25).max(20.0);
    Axes { x0: round(a - px, false), x1: round(b + px, true), y0, y1 }
}

#[derive(Clone, Copy)]
pub struct Plot {
    pub rect: Rect,
    pub ax: Axes,
}

impl Plot {
    pub fn to_screen(&self, x: f64, y: f64) -> Pos2 {
        let tx = (x - self.ax.x0) / (self.ax.x1 - self.ax.x0);
        let ty = (y - self.ax.y0) / (self.ax.y1 - self.ax.y0);
        Pos2::new(self.rect.left() + tx as f32 * self.rect.width(), self.rect.bottom() - ty as f32 * self.rect.height())
    }

    pub fn from_screen(&self, p: Pos2) -> (f64, f64) {
        let tx = ((p.x - self.rect.left()) / self.rect.width()) as f64;
        let ty = ((self.rect.bottom() - p.y) / self.rect.height()) as f64;
        (self.ax.x0 + tx * (self.ax.x1 - self.ax.x0), self.ax.y0 + ty * (self.ax.y1 - self.ax.y0))
    }
}

/// The index of the point nearest `pos` within `radius` pixels.
pub fn hit_point(plot: &Plot, pts: &[(f64, f64)], pos: Pos2, radius: f32) -> Option<usize> {
    pts.iter()
        .enumerate()
        .map(|(i, p)| (i, plot.to_screen(p.0, p.1).distance(pos)))
        .filter(|(_, d)| *d <= radius)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

fn snap(v: f64, step: f64) -> f64 {
    (v / step).round() * step
}

/// Where point `i` goes when dragged to `want`: snapped, inside the input's range and strictly between its neighbours (the list stays sorted).
pub fn drag_target(pts: &[(f64, f64)], i: usize, want: (f64, f64), noise: bool) -> (f64, f64) {
    let step = if noise { NOISE_STEP } else { Y_STEP };
    let (lo, hi) = if noise { (-1.0, 1.0) } else { (-2048.0, 2048.0) };
    let lo = if i > 0 { pts[i - 1].0 + step } else { lo };
    let hi = if i + 1 < pts.len() { pts[i + 1].0 - step } else { hi };
    let at = snap(want.0, step).clamp(lo, hi.max(lo));
    let off = snap(want.1, OFFSET_STEP).clamp(-512.0, 512.0);
    (round6(at), round6(off))
}

fn round6(v: f64) -> f64 {
    (v * 1e6).round() / 1e6
}

/// Where a new point at `want` goes: the sorted index and the snapped position; `None` when it would sit on an existing point or the list is full.
pub fn insert_target(pts: &[(f64, f64)], want: (f64, f64), noise: bool) -> Option<(usize, (f64, f64))> {
    if pts.len() >= MAX_CURVE_POINTS {
        return None;
    }
    let step = if noise { NOISE_STEP } else { Y_STEP };
    let (lo, hi) = if noise { (-1.0, 1.0) } else { (-2048.0, 2048.0) };
    let at = round6(snap(want.0, step).clamp(lo, hi));
    if pts.iter().any(|p| (p.0 - at).abs() < step * 0.5) {
        return None;
    }
    let off = round6(snap(want.1, OFFSET_STEP).clamp(-512.0, 512.0));
    let i = pts.iter().position(|p| p.0 > at).unwrap_or(pts.len());
    Some((i, (at, off)))
}

// ---------------------------------------------------------------------------------------------------------------------------------
// edits

fn curve_path(sel: usize) -> String {
    format!("band_biomes[{sel}].shaping.height_curve")
}

/// The curve's input and points as the document has them.
pub fn read_curve(cur: &Value, sel: usize) -> Option<(bool, Vec<(f64, f64)>)> {
    let cp = curve_path(sel);
    let noise = get(cur, &format!("{cp}.input")).and_then(Value::as_str) != Some("y");
    let pts = arr(cur, &format!("{cp}.points")).iter().map(|p| Some((p.get("at")?.as_f64()?, p.get("offset")?.as_f64()?))).collect::<Option<Vec<_>>>()?;
    get(cur, &cp)?;
    Some((noise, pts))
}

/// Point `i` set to (`at`, `offset`).
pub fn move_point(cur: &Value, sel: usize, i: usize, at: f64, offset: f64) -> Option<Op> {
    let (_, pts) = read_curve(cur, sel)?;
    if i >= pts.len() || pts[i] == (at, offset) {
        return None;
    }
    Some(Op::Set(format!("{}.points[{i}]", curve_path(sel)), json!({"at": at, "offset": offset})))
}

/// A point inserted in order. One `Set` of the point list.
pub fn insert_point(cur: &Value, sel: usize, at: f64, offset: f64) -> Option<Op> {
    let (noise, pts) = read_curve(cur, sel)?;
    let (i, (at, offset)) = insert_target(&pts, (at, offset), noise)?;
    let mut list = arr(cur, &format!("{}.points", curve_path(sel))).to_vec();
    list.insert(i, json!({"at": at, "offset": offset}));
    Some(Op::Set(format!("{}.points", curve_path(sel)), Value::Array(list)))
}

/// Point `i` removed; the last point stays (a curve needs one).
pub fn remove_point(cur: &Value, sel: usize, i: usize) -> Option<Op> {
    let (_, pts) = read_curve(cur, sel)?;
    if pts.len() <= 1 || i >= pts.len() {
        return None;
    }
    crate::shaping_ui::remove_point(cur, sel, i)
}

/// Whether the segment between two points of a y curve is steeper than the validator allows.
fn too_steep(a: (f64, f64), b: (f64, f64)) -> bool {
    b.0 > a.0 && (b.1 - a.1) / (b.0 - a.0) > MAX_Y_SLOPE
}

// ---------------------------------------------------------------------------------------------------------------------------------
// drawing

#[derive(Clone, Copy, Default)]
struct DragState {
    index: Option<usize>,
    axes: Option<Axes>,
}

/// The plot row of the curve at `band_biomes[sel].shaping.height_curve`.
pub fn graph(ui: &mut Ui, cx: &Cx, sel: usize, ops: &mut Vec<Op>) {
    let Some((noise, pts)) = read_curve(cx.cur, sel) else { return };
    let id = egui::Id::new(("curve-graph", sel));
    let mut st: DragState = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    let ax = st.axes.unwrap_or_else(|| axes_for(noise, &pts));
    let width = ui.available_width().clamp(200.0, 300.0);
    let (resp, painter) = ui.allocate_painter(Vec2::new(width, 150.0), Sense::click_and_drag());
    let plot = Plot { rect: resp.rect.shrink2(Vec2::new(30.0, 8.0)).translate(Vec2::new(14.0, 0.0)), ax };
    let dark = ui.visuals().dark_mode;
    let (bg, grid, line, dot, text) = if dark {
        (Color32::from_gray(26), Color32::from_gray(58), Color32::from_rgb(120, 200, 140), Color32::from_rgb(235, 235, 235), Color32::from_gray(170))
    } else {
        (Color32::from_gray(246), Color32::from_gray(205), Color32::from_rgb(40, 130, 70), Color32::from_gray(40), Color32::from_gray(90))
    };
    painter.rect_filled(resp.rect, 3.0, bg);
    painter.rect_stroke(resp.rect, 3.0, Stroke::new(1.0, grid), egui::StrokeKind::Inside);
    let font = egui::FontId::proportional(10.0);
    // the grid: the zero lines and a few labelled ticks
    let ticks = |a: f64, b: f64| -> Vec<f64> {
        let span = b - a;
        let step = [1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 0.1, 0.2, 0.5].into_iter().filter(|s| span / s <= 8.0 && span / s >= 2.0).fold(f64::MAX, f64::min);
        let step = if step == f64::MAX { span / 4.0 } else { step };
        let mut v = (a / step).ceil() * step;
        let mut out = Vec::new();
        while v <= b + 1e-9 {
            out.push(v);
            v += step;
        }
        out
    };
    for x in ticks(plot.ax.x0, plot.ax.x1) {
        let p = plot.to_screen(x, plot.ax.y0);
        let zero = x.abs() < 1e-9;
        painter.line_segment([p, Pos2::new(p.x, plot.rect.top())], Stroke::new(if zero { 1.5 } else { 1.0 }, grid));
        painter.text(Pos2::new(p.x, plot.rect.bottom() + 2.0), egui::Align2::CENTER_TOP, trim(x), font.clone(), text);
    }
    for y in ticks(plot.ax.y0, plot.ax.y1) {
        let p = plot.to_screen(plot.ax.x0, y);
        let zero = y.abs() < 1e-9;
        painter.line_segment([p, Pos2::new(plot.rect.right(), p.y)], Stroke::new(if zero { 1.5 } else { 1.0 }, grid));
        painter.text(Pos2::new(plot.rect.left() - 3.0, p.y), egui::Align2::RIGHT_CENTER, trim(y), font.clone(), text);
    }
    painter.text(Pos2::new(resp.rect.right() - 4.0, resp.rect.top() + 3.0), egui::Align2::RIGHT_TOP, if noise { "noise -> blocks" } else { "y -> blocks shifted up" }, font.clone(), text);
    // the curve: flat beyond the ends, red where a y curve is too steep
    if !pts.is_empty() {
        let first = pts[0];
        let last = pts[pts.len() - 1];
        let mut path: Vec<(f64, f64)> = vec![(plot.ax.x0, first.1)];
        path.extend(pts.iter().copied());
        path.push((plot.ax.x1, last.1));
        for w in path.windows(2) {
            let bad = !noise && too_steep(w[0], w[1]);
            painter.line_segment([plot.to_screen(w[0].0, w[0].1), plot.to_screen(w[1].0, w[1].1)], Stroke::new(2.0, if bad { Color32::from_rgb(230, 80, 70) } else { line }));
        }
    }
    // the pointer: pick, drag, add, remove
    let hover = resp.hover_pos();
    let near = hover.and_then(|p| hit_point(&plot, &pts, p, PICK));
    let editable = !cx.read_only;
    if editable {
        if resp.drag_started_by(egui::PointerButton::Primary) {
            let start = resp.interact_pointer_pos().and_then(|p| hit_point(&plot, &pts, p, PICK));
            st.index = start;
            // (the axes stay as they were while a point is dragged, so the plot does not rescale under the pointer)
            st.axes = start.map(|_| ax);
        }
        if let (Some(i), true) = (st.index, resp.dragged_by(egui::PointerButton::Primary)) {
            if let Some(p) = resp.interact_pointer_pos() {
                let want = plot.from_screen(p);
                let (at, off) = drag_target(&pts, i, want, noise);
                ops.extend(move_point(cx.cur, sel, i, at, off));
            }
        }
        if resp.drag_stopped() {
            st = DragState::default();
        }
        if resp.double_clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                match hit_point(&plot, &pts, p, PICK) {
                    Some(i) => ops.extend(remove_point(cx.cur, sel, i)),
                    None if plot.rect.contains(p) => {
                        let want = plot.from_screen(p);
                        ops.extend(insert_point(cx.cur, sel, want.0, want.1));
                    }
                    None => {}
                }
            }
        }
        if resp.secondary_clicked() {
            if let Some(i) = resp.interact_pointer_pos().and_then(|p| hit_point(&plot, &pts, p, PICK)) {
                ops.extend(remove_point(cx.cur, sel, i));
            }
        }
    }
    ui.data_mut(|d| d.insert_temp(id, st));
    let active = st.index.or(near);
    for (i, p) in pts.iter().enumerate() {
        let c = plot.to_screen(p.0, p.1);
        let on = active == Some(i);
        painter.circle(c, if on { 6.0 } else { 4.5 }, if on { line } else { dot }, Stroke::new(1.5, bg));
    }
    if let Some(i) = active {
        let p = pts[i];
        let c = plot.to_screen(p.0, p.1);
        let label = format!("{} {}, {} blocks", if noise { "noise" } else { "y" }, trim(p.0), trim(p.1));
        let pos = Pos2::new(c.x.clamp(resp.rect.left() + 70.0, resp.rect.right() - 70.0), (c.y - 12.0).max(resp.rect.top() + 8.0));
        painter.text(pos, egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(11.0), dot);
    }
    if editable && resp.hovered() {
        ui.ctx().set_cursor_icon(if near.is_some() { egui::CursorIcon::Grab } else { egui::CursorIcon::Crosshair });
    }
    resp.on_hover_text("Drag a point to move it. Double-click empty space to add a point, double-click a point (or right-click it) to remove it. The numbers below stay editable.");
}

fn trim(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Editor;
    use crate::surface::add_surface_biome;
    use mc_worldgen_config::WorldgenConfig;

    fn editor_with_curve() -> Editor {
        let mut e = Editor::new(WorldgenConfig::vanilla());
        let (op, _) = add_surface_biome(e.doc(), &[]).unwrap();
        set(&mut e, op, 0.0);
        let op = crate::shaping_ui::set_shaping(e.doc(), 0, true).unwrap();
        set(&mut e, op, 1.0);
        let op = crate::shaping_ui::set_term(e.doc(), 0, "height_curve", true).unwrap();
        set(&mut e, op, 2.0);
        e
    }

    fn set(e: &mut Editor, op: Op, now: f64) {
        match op {
            Op::Set(p, v) => {
                e.set(&p, v, now).unwrap();
            }
            Op::Many(m, k) => {
                e.set_many(&m, &k, now).unwrap();
            }
            Op::Focus(_) => {}
        }
    }

    fn apply(e: &mut Editor, op: impl FnOnce(&Value) -> Option<Op>, now: f64) {
        let op = op(e.doc()).expect("an edit");
        set(e, op, now);
    }

    fn points(e: &Editor) -> Vec<(f32, f32)> {
        e.cfg().gen.band_biomes[0].shaping.as_ref().unwrap().height_curve.as_ref().unwrap().points.iter().map(|p| (p.at, p.offset)).collect()
    }

    #[test]
    fn the_axes_hold_the_points_and_the_zero_line() {
        let a = axes_for(true, &[(-1.0, -10.0), (0.0, 0.0), (1.0, 40.0)]);
        assert_eq!((a.x0, a.x1), (-1.0, 1.0));
        assert!(a.y0 <= -10.0 && a.y1 >= 40.0 && a.y0 < 0.0 && a.y1 > 0.0);
        let a = axes_for(false, &[(60.0, 0.0), (100.0, 20.0)]);
        assert!(a.x0 <= 50.0 && a.x1 >= 110.0, "{a:?}");
        // all offsets positive: the zero line is still inside
        let a = axes_for(true, &[(0.0, 30.0)]);
        assert!(a.y0 <= 0.0 && a.y1 >= 30.0);
        // no points: still a plot
        let a = axes_for(false, &[]);
        assert!(a.x1 > a.x0 && a.y1 > a.y0);
    }

    #[test]
    fn the_plot_maps_both_ways_and_picks_the_nearest_point() {
        let plot = Plot { rect: Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(200.0, 100.0)), ax: Axes { x0: -1.0, x1: 1.0, y0: -50.0, y1: 50.0 } };
        let c = plot.to_screen(0.0, 0.0);
        assert!((c.x - 110.0).abs() < 1e-3 && (c.y - 70.0).abs() < 1e-3);
        let (x, y) = plot.from_screen(plot.to_screen(0.4, 12.5));
        assert!((x - 0.4).abs() < 1e-5 && (y - 12.5).abs() < 1e-5);
        let pts = [(-1.0, -10.0), (0.0, 0.0), (0.1, 5.0)];
        let near = plot.to_screen(0.02, 1.0);
        assert_eq!(hit_point(&plot, &pts, near, 12.0), Some(1), "the nearer of two close points");
        assert_eq!(hit_point(&plot, &pts, plot.to_screen(0.6, 40.0), 12.0), None);
    }

    #[test]
    fn a_dragged_point_snaps_and_stays_between_its_neighbours() {
        let pts = [(-1.0, -10.0), (0.0, 0.0), (0.5, 20.0)];
        assert_eq!(drag_target(&pts, 1, (0.2349, 7.26), true), (0.23, 7.5));
        assert_eq!(drag_target(&pts, 1, (0.9, 7.0), true), (0.49, 7.0), "not past the next point");
        assert_eq!(drag_target(&pts, 1, (-3.0, 7.0), true), (-0.99, 7.0), "not past the previous one");
        assert_eq!(drag_target(&pts, 0, (-4.0, 900.0), true), (-1.0, 512.0), "inside the input's range and the offset limits");
        assert_eq!(drag_target(&pts, 2, (4.0, 1.0), true).0, 1.0);
        let y = [(60.0, 0.0), (100.0, 20.0)];
        assert_eq!(drag_target(&y, 1, (100.4, 19.7), false), (100.0, 19.5));
        assert_eq!(drag_target(&y, 1, (30.0, 0.0), false).0, 61.0);
        // a lone point can go anywhere
        assert_eq!(drag_target(&[(0.0, 0.0)], 0, (0.337, -3.1), true), (0.34, -3.0));
    }

    #[test]
    fn a_new_point_goes_in_order_and_never_on_another() {
        let pts = [(-1.0, -10.0), (0.0, 0.0), (1.0, 40.0)];
        assert_eq!(insert_target(&pts, (0.5, 12.3), true), Some((2, (0.5, 12.5))));
        assert_eq!(insert_target(&pts, (-0.6, 3.0), true), Some((1, (-0.6, 3.0))));
        assert_eq!(insert_target(&pts, (0.001, 3.0), true), None, "on the point at 0");
        assert_eq!(insert_target(&pts, (7.0, 3.0), true), None, "clamped onto the point at 1");
        let full: Vec<(f64, f64)> = (0..MAX_CURVE_POINTS).map(|i| (i as f64 * 0.1 - 0.8, 0.0)).collect();
        assert!(insert_target(&full, (0.95, 0.0), true).is_none(), "the list is full");
        assert_eq!(insert_target(&[], (0.3, 4.0), true), Some((0, (0.3, 4.0))));
    }

    #[test]
    fn dragging_adding_and_removing_edit_the_document_and_keep_it_valid() {
        let mut e = editor_with_curve();
        assert_eq!(points(&e), [(-1.0, -10.0), (0.0, 0.0), (1.0, 40.0)]);
        // a drag: many frames, one undo step
        let mut t = 10.0;
        for (at, off) in [(0.1, 2.0), (0.2, 4.0), (0.3, 6.5)] {
            let (a, o) = drag_target(&read_curve(e.doc(), 0).unwrap().1, 1, (at, off), true);
            apply(&mut e, |d| move_point(d, 0, 1, a, o), t);
            t += 0.01;
        }
        assert_eq!(points(&e)[1], (0.3, 6.5));
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        assert!(move_point(e.doc(), 0, 1, 0.3, 6.5).is_none(), "no change, no edit");
        assert!(move_point(e.doc(), 0, 9, 0.0, 0.0).is_none());
        assert!(e.undo(), "one undo");
        assert_eq!(points(&e)[1], (0.0, 0.0), "the whole drag was one step");
        // add between the first two points
        apply(&mut e, |d| insert_point(d, 0, -0.5, 7.0), 20.0);
        assert_eq!(points(&e), [(-1.0, -10.0), (-0.5, 7.0), (0.0, 0.0), (1.0, 40.0)]);
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        // remove down to one point, which stays
        for _ in 0..3 {
            apply(&mut e, |d| remove_point(d, 0, 0), 30.0 + t);
            t += 10.0;
        }
        assert_eq!(points(&e).len(), 1);
        assert!(remove_point(e.doc(), 0, 0).is_none(), "a curve keeps one point");
        assert!(e.issues().is_empty(), "{:?}", e.issues());
    }

    #[test]
    fn a_y_curve_reports_a_too_steep_segment_where_the_graph_paints_it_red() {
        assert!(too_steep((60.0, 0.0), (100.0, 39.0)) && !too_steep((60.0, 0.0), (100.0, 38.0)) && !too_steep((60.0, 20.0), (100.0, 0.0)));
        let mut e = editor_with_curve();
        apply(&mut e, |d| crate::shaping_ui::set_curve_input(d, 0, "y"), 5.0);
        let (noise, pts) = read_curve(e.doc(), 0).unwrap();
        assert!(!noise && pts.len() == 2);
        let (a, o) = drag_target(&pts, 1, (100.0, 90.0), false);
        apply(&mut e, |d| move_point(d, 0, 1, a, o), 6.0);
        assert!(e.issues().iter().any(|i| i.path.contains("height_curve.points[1].offset")), "the validator agrees");
    }

    /// The graph draws with every kind of curve (and none), read-only too, without touching the document.
    #[test]
    fn the_graph_draws_and_changes_nothing_by_itself() {
        let ctx = egui::Context::default();
        let vanilla = crate::model::gen_value(&mc_worldgen_config::GenConfig::default());
        let mut e = editor_with_curve();
        let noise_doc = e.doc().clone();
        apply(&mut e, |d| crate::shaping_ui::set_curve_input(d, 0, "y"), 5.0);
        let y_doc = e.doc().clone();
        let none_doc = Editor::new(WorldgenConfig::vanilla()).doc().clone();
        for (doc, read_only) in [(noise_doc, false), (y_doc.clone(), false), (y_doc, true), (none_doc, false)] {
            let cx = Cx { cur: &doc, vanilla: &vanilla, issues: &[], read_only, focus_ore: None, reg_ids: &[] };
            let mut ops = Vec::new();
            let _ = ctx.run_ui(egui::RawInput::default(), |ui| graph(ui, &cx, 0, &mut ops));
            assert!(ops.is_empty(), "{ops:?}");
        }
    }
}
