//! The gradient widget (WG-T1): a vertical bar of altitude bands with draggable boundaries. First user: the `min_y` / `max_y` of a biome's surface
//! rules (what the top blocks are at which height); the geometry and the drag are generic so the node graph's `fade_y` can use the same bar.
//!
//! A boundary edits the same document key as the rule's panel row (an `Op` on the rule object, merged into one undo step per drag).

use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use serde_json::Value;

use crate::gizmo::Field;
use crate::ui_pages::{Cx, Op};
use crate::vertical::arr;

/// A boundary is taken within this many points.
const PICK: f32 = 8.0;
const BAR_W: f32 = 30.0;
const BAR_H: f32 = 170.0;

/// Which end of a band a boundary is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum End {
    Lo,
    Hi,
}

/// One band: the rows from `lo` up to `hi` (an open end runs to the bar's edge) and the document key of each end.
#[derive(Clone, Debug, PartialEq)]
pub struct Band {
    pub lo: Option<i32>,
    pub hi: Option<i32>,
    /// The object the band's keys live in, and the key names.
    pub parent: String,
    pub lo_key: &'static str,
    pub hi_key: &'static str,
    pub colour: Color32,
    pub label: String,
}

/// The bar on the screen: `rect` shows the heights `y0` (bottom) to `y1` (top).
#[derive(Clone, Copy, Debug)]
pub struct Bar {
    pub rect: Rect,
    pub y0: f64,
    pub y1: f64,
}

impl Bar {
    pub fn pos_of(&self, y: f64) -> f32 {
        let t = ((y - self.y0) / (self.y1 - self.y0)) as f32;
        self.rect.bottom() - t * self.rect.height()
    }

    pub fn y_of(&self, screen_y: f32) -> f64 {
        let t = ((self.rect.bottom() - screen_y) / self.rect.height()) as f64;
        self.y0 + t * (self.y1 - self.y0)
    }
}

/// The heights the bar shows: every boundary inside, with room round them, at least 0..256.
pub fn range_for(bands: &[Band]) -> (f64, f64) {
    let ys = bands.iter().flat_map(|b| [b.lo, b.hi]).flatten().map(f64::from);
    let (lo, hi) = ys.fold((0.0f64, 256.0f64), |(l, h), y| (l.min(y - 16.0), h.max(y + 16.0)));
    ((lo / 8.0).floor() * 8.0, (hi / 8.0).ceil() * 8.0)
}

/// The boundary nearest `pos` within `radius` points: (band index, end).
pub fn hit_boundary(bar: &Bar, bands: &[Band], pos: Pos2, radius: f32) -> Option<(usize, End)> {
    if pos.x < bar.rect.left() - radius || pos.x > bar.rect.right() + radius {
        return None;
    }
    bands
        .iter()
        .enumerate()
        .flat_map(|(i, b)| [(i, End::Lo, b.lo), (i, End::Hi, b.hi)])
        .filter_map(|(i, e, y)| Some((i, e, (bar.pos_of(f64::from(y?)) - pos.y).abs())))
        .filter(|t| t.2 <= radius)
        .min_by(|a, b| a.2.total_cmp(&b.2))
        .map(|(i, e, _)| (i, e))
}

/// Where a boundary dragged to the screen height `screen_y` goes: whole rows, inside the bar, and never past the band's other end.
pub fn drag_row(bar: &Bar, band: &Band, end: End, screen_y: f32) -> i32 {
    let y = bar.y_of(screen_y).round().clamp(bar.y0, bar.y1) as i32;
    match end {
        End::Lo => band.hi.map_or(y, |h| y.min(h)),
        End::Hi => band.lo.map_or(y, |l| y.max(l)),
    }
}

/// The edit that moves one end of a band to `row`.
pub fn move_end(cur: &Value, band: &Band, end: End, row: i32) -> Option<Op> {
    let key = if end == End::Lo { band.lo_key } else { band.hi_key };
    Field { parent: band.parent.clone(), key: key.to_string(), value: 0.0, per_unit: 1.0, lo: -2048.0, hi: 4096.0, step: 1.0, int: true }.op(cur, f64::from(row))
}

/// The colour of surface rule `i` (a fixed palette, so a rule keeps its colour while others come and go).
pub fn rule_colour(i: usize) -> Color32 {
    const P: [Color32; 8] = [
        Color32::from_rgb(224, 190, 90),
        Color32::from_rgb(120, 190, 120),
        Color32::from_rgb(130, 160, 220),
        Color32::from_rgb(220, 130, 130),
        Color32::from_rgb(190, 140, 220),
        Color32::from_rgb(110, 205, 200),
        Color32::from_rgb(220, 160, 100),
        Color32::from_rgb(170, 170, 170),
    ];
    P[i % P.len()]
}

/// The surface rules of band biome `sel` that name an altitude.
pub fn rule_bands(cur: &Value, sel: usize) -> Vec<Band> {
    let p = format!("band_biomes[{sel}].surface_rules");
    arr(cur, &p)
        .iter()
        .enumerate()
        .filter_map(|(i, r)| {
            let g = |k: &str| r.get(k).and_then(Value::as_i64).map(|v| v as i32);
            let (lo, hi) = (g("min_y"), g("max_y"));
            (lo.is_some() || hi.is_some()).then(|| Band { lo, hi, parent: format!("{p}[{i}]"), lo_key: "min_y", hi_key: "max_y", colour: rule_colour(i), label: format!("Rule {}", i + 1) })
        })
        .collect()
}

#[derive(Clone, Copy, Default)]
struct DragState {
    grab: Option<(usize, End)>,
}

/// The bar of the surface rules' altitude bands (nothing when no rule names an altitude).
pub fn rules_bar(ui: &mut Ui, cx: &Cx, sel: usize, ops: &mut Vec<Op>) {
    let bands = rule_bands(cx.cur, sel);
    if bands.is_empty() {
        return;
    }
    let (y0, y1) = range_for(&bands);
    let id = egui::Id::new(("rules-bar", sel));
    let mut st: DragState = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    let (resp, painter) = ui.allocate_painter(Vec2::new(BAR_W + 150.0, BAR_H + 16.0), Sense::click_and_drag());
    let bar = Bar { rect: Rect::from_min_size(resp.rect.min + Vec2::new(36.0, 8.0), Vec2::new(BAR_W, BAR_H)), y0, y1 };
    let dark = ui.visuals().dark_mode;
    let (bg, text) = if dark { (Color32::from_gray(30), Color32::from_gray(190)) } else { (Color32::from_gray(240), Color32::from_gray(70)) };
    painter.rect_filled(bar.rect, 2.0, bg);
    // the bands, later rules over earlier ones is the other way round in the game (the first that holds wins): draw back to front
    for b in bands.iter().rev() {
        let top = b.hi.map_or(bar.rect.top(), |h| bar.pos_of(f64::from(h)).clamp(bar.rect.top(), bar.rect.bottom()));
        let bot = b.lo.map_or(bar.rect.bottom(), |l| bar.pos_of(f64::from(l)).clamp(bar.rect.top(), bar.rect.bottom()));
        if bot > top {
            painter.rect_filled(Rect::from_min_max(Pos2::new(bar.rect.left(), top), Pos2::new(bar.rect.right(), bot)), 0.0, b.colour.gamma_multiply(0.75));
        }
    }
    painter.rect_stroke(bar.rect, 2.0, Stroke::new(1.0, text), egui::StrokeKind::Inside);
    let font = egui::FontId::proportional(10.0);
    for y in [y0 as i32, (y0 + y1) as i32 / 2, y1 as i32] {
        painter.text(Pos2::new(bar.rect.left() - 4.0, bar.pos_of(f64::from(y))), egui::Align2::RIGHT_CENTER, y.to_string(), font.clone(), text);
    }
    let editable = !cx.read_only;
    if editable {
        if resp.drag_started_by(egui::PointerButton::Primary) {
            st.grab = resp.interact_pointer_pos().and_then(|p| hit_boundary(&bar, &bands, p, PICK));
        }
        if let (Some((i, end)), true) = (st.grab, resp.dragged_by(egui::PointerButton::Primary)) {
            if let Some(p) = resp.interact_pointer_pos() {
                ops.extend(move_end(cx.cur, &bands[i], end, drag_row(&bar, &bands[i], end, p.y)));
            }
        }
        if resp.drag_stopped() {
            st.grab = None;
        }
    }
    ui.data_mut(|d| d.insert_temp(id, st));
    let near = resp.hover_pos().and_then(|p| hit_boundary(&bar, &bands, p, PICK));
    let active = st.grab.or(near);
    for (i, b) in bands.iter().enumerate() {
        for (end, y, name) in [(End::Lo, b.lo, "from"), (End::Hi, b.hi, "up to")] {
            let Some(y) = y else { continue };
            let on = active == Some((i, end));
            let py = bar.pos_of(f64::from(y));
            let x = bar.rect.right();
            painter.line_segment([Pos2::new(bar.rect.left(), py), Pos2::new(x + 4.0, py)], Stroke::new(if on { 2.5 } else { 1.5 }, if on { Color32::WHITE } else { b.colour }));
            painter.circle(Pos2::new(x + 8.0, py), if on { 5.5 } else { 4.0 }, b.colour, Stroke::new(1.0, Color32::from_black_alpha(160)));
            painter.text(Pos2::new(x + 18.0, py), egui::Align2::LEFT_CENTER, format!("{} {name} y {y}", b.label), font.clone(), text);
        }
    }
    if editable && resp.hovered() {
        ui.ctx().set_cursor_icon(if active.is_some() { egui::CursorIcon::ResizeVertical } else { egui::CursorIcon::Default });
    }
    resp.on_hover_text("The altitude bands of the rules that name a height. Drag a boundary to move it; the rows below hold the same numbers. The first rule that holds wins, so a later rule only shows where the earlier ones do not.");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Editor;
    use mc_worldgen_config::WorldgenConfig;
    use serde_json::json;

    fn band(lo: Option<i32>, hi: Option<i32>) -> Band {
        Band { lo, hi, parent: "p".into(), lo_key: "min_y", hi_key: "max_y", colour: rule_colour(0), label: "Rule 1".into() }
    }

    fn bar() -> Bar {
        Bar { rect: Rect::from_min_size(Pos2::new(10.0, 10.0), Vec2::new(30.0, 200.0)), y0: 0.0, y1: 200.0 }
    }

    fn editor() -> Editor {
        let mut e = Editor::new(WorldgenConfig::vanilla());
        let (op, _) = crate::surface::add_surface_biome(e.doc(), &[]).unwrap();
        match op {
            Op::Set(p, v) => {
                e.set(&p, v, 0.0).unwrap();
            }
            Op::Many(m, k) => {
                e.set_many(&m, &k, 0.0).unwrap();
            }
            Op::Focus(_) => {}
        }
        let rules = json!([{"top": 1, "filler": 1, "min_y": 100, "max_y": 140}, {"top": 3, "filler": 3, "max_y": 70}, {"top": 2, "filler": 3}]);
        if let Some(Op::Set(p, v)) = crate::shaping_ui::set_key(e.doc(), "band_biomes[0]", "surface_rules", Some(rules)) {
            e.set(&p, v, 1.0).unwrap();
        }
        e
    }

    #[test]
    fn the_bar_maps_heights_both_ways() {
        let b = bar();
        assert_eq!(b.pos_of(0.0), 210.0);
        assert_eq!(b.pos_of(200.0), 10.0);
        for y in [0.0, 63.0, 127.0, 200.0] {
            assert!((b.y_of(b.pos_of(y)) - y).abs() < 1e-3);
        }
    }

    #[test]
    fn the_range_holds_every_boundary_and_at_least_the_vanilla_height() {
        assert_eq!(range_for(&[]), (0.0, 256.0));
        assert_eq!(range_for(&[band(Some(100), Some(140))]), (0.0, 256.0));
        let (lo, hi) = range_for(&[band(Some(-64), Some(480))]);
        assert!(lo <= -64.0 - 16.0 && hi >= 480.0 + 16.0 && lo % 8.0 == 0.0 && hi % 8.0 == 0.0);
    }

    #[test]
    fn a_boundary_is_picked_near_its_line_and_the_nearer_wins() {
        let b = bar();
        let bands = [band(Some(100), Some(104))];
        let at = |y: f64| Pos2::new(25.0, b.pos_of(y));
        assert_eq!(hit_boundary(&b, &bands, at(100.0), 6.0), Some((0, End::Lo)));
        assert_eq!(hit_boundary(&b, &bands, at(104.0), 6.0), Some((0, End::Hi)));
        assert_eq!(hit_boundary(&b, &bands, at(103.0), 6.0), Some((0, End::Hi)), "nearer to the upper one");
        assert_eq!(hit_boundary(&b, &bands, at(130.0), 6.0), None);
        assert_eq!(hit_boundary(&b, &bands, Pos2::new(200.0, b.pos_of(100.0)), 6.0), None, "far to the side");
        // an open end has no boundary
        assert_eq!(hit_boundary(&b, &[band(None, Some(50))], at(0.0), 6.0), None);
    }

    #[test]
    fn a_dragged_boundary_stays_in_the_bar_and_on_its_side_of_the_other_end() {
        let b = bar();
        let bd = band(Some(100), Some(140));
        assert_eq!(drag_row(&b, &bd, End::Lo, b.pos_of(120.4)), 120);
        assert_eq!(drag_row(&b, &bd, End::Lo, b.pos_of(170.0)), 140, "not above the upper end");
        assert_eq!(drag_row(&b, &bd, End::Hi, b.pos_of(90.0)), 100, "not under the lower end");
        assert_eq!(drag_row(&b, &bd, End::Hi, -999.0), 200, "inside the bar");
        assert_eq!(drag_row(&b, &band(None, Some(70)), End::Hi, b.pos_of(75.0)), 75);
    }

    #[test]
    fn the_rules_make_bands_and_a_drag_edits_the_rule_in_one_undo_step() {
        let mut e = editor();
        let bands = rule_bands(e.doc(), 0);
        assert_eq!(bands.len(), 2, "the rule without an altitude has no band");
        assert_eq!((bands[0].lo, bands[0].hi, bands[0].parent.as_str()), (Some(100), Some(140), "band_biomes[0].surface_rules[0]"));
        assert_eq!((bands[1].lo, bands[1].hi, bands[1].parent.as_str()), (None, Some(70), "band_biomes[0].surface_rules[1]"));
        let b = bar();
        for (k, row) in [101, 105, 112, 118].into_iter().enumerate() {
            let r = drag_row(&b, &bands[0], End::Lo, b.pos_of(f64::from(row)));
            if let Some(Op::Set(p, v)) = move_end(e.doc(), &bands[0], End::Lo, r) {
                e.set(&p, v, 10.0 + k as f64 * 0.01).unwrap();
            }
        }
        assert_eq!(e.cfg().gen.band_biomes[0].surface_rules[0].min_y, Some(118));
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        assert!(move_end(e.doc(), &bands[0], End::Lo, 118).is_none(), "no change, no edit");
        assert!(e.undo());
        assert_eq!(e.cfg().gen.band_biomes[0].surface_rules[0].min_y, Some(100));
        // an open end can be dragged too: the key appears
        if let Some(Op::Set(p, v)) = move_end(e.doc(), &bands[1], End::Hi, 60) {
            e.set(&p, v, 30.0).unwrap();
        }
        assert_eq!(e.cfg().gen.band_biomes[0].surface_rules[1].max_y, Some(60));
    }

    #[test]
    fn the_bar_draws_headless_with_and_without_bands_and_changes_nothing() {
        let ctx = egui::Context::default();
        let vanilla = crate::model::gen_value(&mc_worldgen_config::GenConfig::default());
        let e = editor();
        let empty = Editor::new(WorldgenConfig::vanilla());
        for (doc, ro) in [(e.doc().clone(), false), (e.doc().clone(), true), (empty.doc().clone(), false)] {
            let cx = Cx { cur: &doc, vanilla: &vanilla, issues: &[], read_only: ro, focus_ore: None, reg_ids: &[] };
            let mut ops = Vec::new();
            crate::ui_pages::test_frame(&ctx, |ui| rules_bar(ui, &cx, 0, &mut ops));
            assert!(ops.is_empty());
        }
    }
}
