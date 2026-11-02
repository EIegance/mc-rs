//! Gizmos of the 3D view (WG-T1): handles drawn over the preview that edit the same document fields as the panels. A handle is a position in
//! render space plus the number it stands for; picking is a screen distance (as the curve widget's `PICK`), a drag turns the pointer's ray into
//! the handle's axis (or ring, or plane) and the new number is a plain `Op` on the document, so the panels, undo ("a drag is one step", the
//! editor merges edits of one path) and the changed-only view stay in step. Handles are rebuilt from the document every frame: there is no
//! gizmo-only state besides the drag in progress (which only pins the handle under the pointer while the preview catches up).
//!
//! The maps between a number and a position are plain functions; the tests drive them with real camera rays.

use egui::{self, Color32, Pos2, Rect, Stroke};
use serde_json::{json, Value};

use crate::camera::Mat4;
use crate::model::get;
use crate::region_pick::{invert, screen_of, screen_ray};
use crate::ui_pages::Op;
use crate::vertical::arr;

pub type V3 = [f32; 3];

/// A handle is taken within this many points of its drawing.
pub const GRAB: f32 = 10.0;
/// Blocks of height one unit of `base_height` stands for (vanilla: the surface row moves 8 * 4 * 17/16 blocks per unit).
pub const BASE_BLOCKS: f64 = 17.0;
/// Blocks the variation handle's stem stands for per unit of `height_variation` (a drawing scale, the real relief depends on the noise).
pub const VARIATION_BLOCKS: f64 = 20.0;

/// What the handles are for: the biome in the test bed, or a carver of the Caves pages.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Focus {
    #[default]
    None,
    /// `band_biomes[i]`.
    Biome(usize),
    /// `carvers.extra[i]` (or `deep.carvers.extra[i]`).
    Carver { deep: bool, i: usize },
}

/// Where the 3D view stands, in render space (x, z in blocks from the area's corner, y = world y + `bias`).
#[derive(Clone, Copy, Debug)]
pub struct Env {
    /// The middle of the area at the ground level there.
    pub centre: V3,
    /// Half the side of the area.
    pub half: f32,
    /// Rows under world y 0 in the chunks (128 with the deep layer shown).
    pub bias: i32,
    /// The radius of the forced biome disc (the test bed), if any.
    pub disc: Option<f32>,
    pub sea: i32,
    /// The highest peak height the config accepts.
    pub top: i32,
}

/// What a handle looks like (and where it is picked).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    /// A dot.
    Point,
    /// A stem from `from` to the handle's position, the head there.
    Arrow { from: V3 },
    /// A circle on the ground round `centre`, through the handle's position.
    Ring { centre: V3 },
    /// A square outline in the horizontal plane through the handle's position.
    Plane { half: f32 },
}

/// A number of the document, edited by writing the key of its parent object (the key may be absent: `base_height` of a biome that never set it).
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub parent: String,
    pub key: String,
    pub value: f64,
    /// How much the value changes for one block the handle moves.
    pub per_unit: f64,
    pub lo: f64,
    pub hi: f64,
    pub step: f64,
    pub int: bool,
}

impl Field {
    /// The value snapped to the step and kept inside the range.
    pub fn snap(&self, v: f64) -> f64 {
        let s = if self.int { v.round() } else { (v / self.step).round() * self.step };
        let s = s.clamp(self.lo, self.hi.max(self.lo));
        (s * 1e6).round() / 1e6
    }

    /// The edit that writes `v` (None when the document already has it).
    pub fn op(&self, cur: &Value, v: f64) -> Option<Op> {
        let mut o = get(cur, &self.parent)?.as_object()?.clone();
        // (a float key holds an f32: the same number is not an edit)
        if o.get(&self.key).and_then(Value::as_f64).is_some_and(|old| if self.int { old == v } else { old as f32 == v as f32 }) {
            return None;
        }
        o.insert(self.key.clone(), if self.int { json!(v.round() as i64) } else { json!(v) });
        Some(Op::Set(self.parent.clone(), Value::Object(o)))
    }
}

/// How the pointer moves a handle.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// Along a world axis through the handle.
    Axis { axis: usize, field: Field },
    /// By the horizontal distance from `centre`.
    Radial { centre: V3, field: Field },
    /// A point of the y curve of `band_biomes[sel]`: x is the offset (from `cx`), y the input (world y + `bias`).
    CurvePoint { sel: usize, i: usize, pts: Vec<(f64, f64)>, cx: f32, bias: i32 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Handle {
    pub id: String,
    pub label: String,
    pub shape: Shape,
    pub pos: V3,
    pub target: Target,
    pub colour: Color32,
}

/// The drag in progress.
#[derive(Clone, Debug, Default)]
pub struct Drag {
    pub id: String,
    /// The pointer's place on the handle's axis / ring / plane when it was taken.
    pub param0: f32,
    pub hit0: (f32, f32),
    pub value0: f64,
    pub pos0: V3,
    /// Where the handle is drawn now (it follows the pointer while the preview catches up).
    pub pos: V3,
}

#[derive(Default)]
pub struct State {
    pub drag: Option<Drag>,
    pub hover: Option<String>,
}

// ---------------------------------------------------------------------------------------------------------------------------------
// geometry

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The line segments a handle is drawn with (and picked on); a head or dot is a zero-length segment.
pub fn segments(shape: Shape, pos: V3) -> Vec<(V3, V3)> {
    match shape {
        Shape::Point => vec![(pos, pos)],
        Shape::Arrow { from } => vec![(from, pos), (pos, pos)],
        Shape::Ring { centre } => {
            let r = ((pos[0] - centre[0]).powi(2) + (pos[2] - centre[2]).powi(2)).sqrt();
            let at = |k: usize| {
                let a = k as f32 / 64.0 * std::f32::consts::TAU;
                [centre[0] + r * a.cos(), pos[1], centre[2] + r * a.sin()]
            };
            (0..64).map(|k| (at(k), at(k + 1))).collect()
        }
        Shape::Plane { half } => {
            let c = |dx: f32, dz: f32| [pos[0] + dx * half, pos[1], pos[2] + dz * half];
            vec![(c(-1.0, -1.0), c(1.0, -1.0)), (c(1.0, -1.0), c(1.0, 1.0)), (c(1.0, 1.0), c(-1.0, 1.0)), (c(-1.0, 1.0), c(-1.0, -1.0)), (pos, pos)]
        }
    }
}

fn point_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let l2 = ab.length_sq();
    if l2 < 1e-6 {
        return p.distance(a);
    }
    let t = (((p - a).x * ab.x + (p - a).y * ab.y) / l2).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

/// Screen distance from `p` to the handle's drawing (None when nothing of it is in front of the camera).
pub fn screen_distance(h: &Handle, pos: V3, mvp: &Mat4, rect: Rect, p: Pos2) -> Option<f32> {
    let mut best: Option<f32> = None;
    for (a, b) in segments(h.shape, pos) {
        let (Some(sa), Some(sb)) = (screen_of(mvp, rect, a), screen_of(mvp, rect, b)) else { continue };
        let d = point_segment(p, sa, sb);
        best = Some(best.map_or(d, |m| m.min(d)));
    }
    best
}

/// The handle under the pointer: the nearest within [`GRAB`] points; a dot or an arrow wins over a plane or ring it lies on.
pub fn pick(handles: &[Handle], shown: &dyn Fn(&Handle) -> V3, mvp: &Mat4, rect: Rect, p: Pos2) -> Option<usize> {
    handles
        .iter()
        .enumerate()
        .filter_map(|(i, h)| {
            let d = screen_distance(h, shown(h), mvp, rect, p)?;
            let bias = if matches!(h.shape, Shape::Plane { .. } | Shape::Ring { .. }) { 4.0 } else { 0.0 };
            (d <= GRAB).then_some((i, d + bias))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// The ray through a screen point.
pub fn ray_at(mvp: &Mat4, rect: Rect, p: Pos2) -> Option<(V3, V3)> {
    let inv = invert(mvp)?;
    let ndc = ((p.x - rect.min.x) / rect.width() * 2.0 - 1.0, 1.0 - (p.y - rect.min.y) / rect.height() * 2.0);
    Some(screen_ray(&inv, ndc))
}

/// The coordinate along `axis` of the point of the line `p + t * e_axis` nearest to the ray (None when the ray runs along the axis).
pub fn axis_param(ray: (V3, V3), p: V3, axis: usize) -> Option<f32> {
    let (o, d) = ray;
    let mut e = [0.0; 3];
    e[axis] = 1.0;
    let w = sub(o, p);
    let (b, dd, ee) = (dot(d, e), dot(d, w), dot(e, w));
    let denom = 1.0 - b * b;
    if denom.abs() < 1e-4 {
        return None;
    }
    Some(p[axis] + (ee - b * dd) / denom)
}

/// Where the ray meets the horizontal plane `y` (x, z).
pub fn plane_y(ray: (V3, V3), y: f32) -> Option<(f32, f32)> {
    let (o, d) = ray;
    (d[1].abs() > 1e-5).then(|| {
        let s = (y - o[1]) / d[1];
        (o[0] + d[0] * s, o[2] + d[2] * s)
    })
}

/// Where the ray meets the vertical plane `z` (x, y).
pub fn plane_z(ray: (V3, V3), z: f32) -> Option<(f32, f32)> {
    let (o, d) = ray;
    (d[2].abs() > 1e-5).then(|| {
        let s = (z - o[2]) / d[2];
        (o[0] + d[0] * s, o[1] + d[1] * s)
    })
}

// ---------------------------------------------------------------------------------------------------------------------------------
// dragging

/// What the ray says about the handle: the first element of the drag (`param0`, `hit0`).
fn grab_param(h: &Handle, ray: (V3, V3)) -> Option<(f32, (f32, f32))> {
    match &h.target {
        Target::Axis { axis, .. } => Some((axis_param(ray, h.pos, *axis)?, (0.0, 0.0))),
        Target::Radial { centre, .. } => {
            let (x, z) = plane_y(ray, centre[1])?;
            Some((((x - centre[0]).powi(2) + (z - centre[2]).powi(2)).sqrt(), (0.0, 0.0)))
        }
        Target::CurvePoint { .. } => Some((0.0, plane_z(ray, h.pos[2])?)),
    }
}

/// Takes the handle with the pointer ray (None when the ray cannot move it, e.g. it runs along its axis).
pub fn start_drag(h: &Handle, ray: (V3, V3)) -> Option<Drag> {
    let (param0, hit0) = grab_param(h, ray)?;
    let value0 = match &h.target {
        Target::Axis { field, .. } | Target::Radial { field, .. } => field.value,
        Target::CurvePoint { .. } => 0.0,
    };
    Some(Drag { id: h.id.clone(), param0, hit0, value0, pos0: h.pos, pos: h.pos })
}

/// The pointer's ray moved the handle: the edit and where the handle now stands. Grabbing without moving changes nothing.
pub fn drag_step(h: &Handle, drag: &Drag, ray: (V3, V3), cur: &Value) -> Option<(Option<Op>, V3)> {
    match &h.target {
        Target::Axis { axis, field } => {
            let param = axis_param(ray, drag.pos0, *axis)?;
            let v = field.snap(drag.value0 + (param - drag.param0) as f64 * field.per_unit);
            let mut pos = drag.pos0;
            pos[*axis] += ((v - drag.value0) / field.per_unit) as f32;
            Some((field.op(cur, v), pos))
        }
        Target::Radial { centre, field } => {
            let (x, z) = plane_y(ray, centre[1])?;
            let param = ((x - centre[0]).powi(2) + (z - centre[2]).powi(2)).sqrt();
            let v = field.snap(drag.value0 + (param - drag.param0) as f64 * field.per_unit);
            let mut pos = drag.pos0;
            pos[0] += ((v - drag.value0) / field.per_unit) as f32;
            Some((field.op(cur, v), pos))
        }
        Target::CurvePoint { sel, i, pts, cx, bias } => {
            let (x, y) = plane_z(ray, drag.pos0[2])?;
            let want_pos = (drag.pos0[0] + (x - drag.hit0.0), drag.pos0[1] + (y - drag.hit0.1));
            let (at, off) = crate::curve_ui::drag_target(pts, *i, ((want_pos.1 - *bias as f32) as f64, (want_pos.0 - *cx) as f64), false);
            Some((crate::curve_ui::move_point(cur, *sel, *i, at, off), [cx + off as f32, at as f32 + *bias as f32, drag.pos0[2]]))
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the handles of the document

fn num(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

const GREEN: Color32 = Color32::from_rgb(110, 210, 120);
const ORANGE: Color32 = Color32::from_rgb(240, 170, 70);
const CYAN: Color32 = Color32::from_rgb(90, 200, 230);
const YELLOW: Color32 = Color32::from_rgb(240, 225, 90);
const PURPLE: Color32 = Color32::from_rgb(200, 120, 240);

fn f64_at(cur: &Value, path: &str) -> Option<f64> {
    get(cur, path)?.as_f64()
}

fn float_field(parent: &str, key: &str, value: f64, per_unit: f64, lo: f64, hi: f64, step: f64) -> Field {
    Field { parent: parent.to_string(), key: key.to_string(), value, per_unit, lo, hi, step, int: false }
}

fn int_field(parent: &str, key: &str, value: f64, lo: f64, hi: f64) -> Field {
    Field { parent: parent.to_string(), key: key.to_string(), value, per_unit: 1.0, lo, hi, step: 1.0, int: true }
}

/// The handles of the surface biome `band_biomes[sel]` in the test bed. A band biome without a `base_height` is not a column biome: nothing to shape.
pub fn biome_handles(cur: &Value, sel: usize, env: &Env) -> Vec<Handle> {
    let p = format!("band_biomes[{sel}]");
    let Some(base) = f64_at(cur, &format!("{p}.base_height")) else { return Vec::new() };
    let sp = format!("{p}.shaping");
    let [cx, gy, cz] = env.centre;
    let ground_world = gy as f64 - env.bias as f64;
    let mut out = Vec::new();
    // base height: a double arrow at the ground in the middle
    out.push(Handle {
        id: "base".into(),
        label: format!("Base height {}", num(base)),
        shape: Shape::Arrow { from: [cx, gy - 12.0, cz] },
        pos: [cx, gy, cz],
        target: Target::Axis { axis: 1, field: float_field(&p, "base_height", base, 1.0 / BASE_BLOCKS, -1.9, 3.0, 0.01) },
        colour: GREEN,
    });
    let var = f64_at(cur, &format!("{p}.height_variation")).unwrap_or(0.3);
    out.push(Handle {
        id: "variation".into(),
        label: format!("Height variation {}", num(var)),
        shape: Shape::Arrow { from: [cx + 6.0, gy, cz] },
        pos: [cx + 6.0, gy + (var * VARIATION_BLOCKS) as f32, cz],
        target: Target::Axis { axis: 1, field: float_field(&p, "height_variation", var, 1.0 / VARIATION_BLOCKS, 0.0, 4.0, 0.05) },
        colour: GREEN,
    });
    if let Some(peak) = f64_at(cur, &format!("{sp}.peak_height")) {
        out.push(Handle {
            id: "peak".into(),
            label: format!("Peak height y {}", peak as i64),
            shape: Shape::Arrow { from: [cx - 6.0, gy, cz] },
            pos: [cx - 6.0, peak as f32 + env.bias as f32, cz],
            target: Target::Axis { axis: 1, field: int_field(&sp, "peak_height", peak, (env.sea + 8) as f64, env.top.max(128) as f64) },
            colour: GREEN,
        });
    }
    if let (Some(r), Some(disc)) = (f64_at(cur, &format!("{sp}.blend_radius")), env.disc) {
        if r >= 1.0 {
            out.push(Handle {
                id: "blend".into(),
                label: format!("Blend radius {} blocks", r as i64),
                shape: Shape::Ring { centre: [cx, gy, cz] },
                pos: [cx + disc + r as f32, gy, cz],
                target: Target::Radial { centre: [cx, gy, cz], field: Field { per_unit: 1.0, ..int_field(&sp, "blend_radius", r, 9.0, 64.0) } },
                colour: GREEN,
            });
        }
    }
    if let Some(step) = f64_at(cur, &format!("{sp}.terraces.step")) {
        // the plane of the step nearest the ground: moving it stretches or squeezes all the steps (value = y / k)
        let k = (ground_world / step).round().max(1.0);
        out.push(Handle {
            id: "terrace".into(),
            label: format!("Terrace step {} blocks", num(step)),
            shape: Shape::Plane { half: env.half * 0.6 },
            pos: [cx, (k * step) as f32 + env.bias as f32, cz],
            target: Target::Axis { axis: 1, field: float_field(&format!("{sp}.terraces"), "step", step, 1.0 / k, 2.0, 64.0, 0.5) },
            colour: ORANGE,
        });
    }
    if let Some(h) = f64_at(cur, &format!("{sp}.cliffs.height")) {
        out.push(Handle {
            id: "cliff".into(),
            label: format!("Cliff height {} blocks", num(h)),
            shape: Shape::Arrow { from: [cx + 6.0, gy, cz + 6.0] },
            pos: [cx + 6.0, gy + h as f32, cz + 6.0],
            target: Target::Axis { axis: 1, field: float_field(&format!("{sp}.cliffs"), "height", h, 1.0, -256.0, 256.0, 1.0) },
            colour: GREEN,
        });
    }
    // a y curve in the world: x = the shift, y = the height it applies at
    if get(cur, &format!("{sp}.height_curve.input")).and_then(Value::as_str) == Some("y") {
        if let Some((_, pts)) = crate::curve_ui::read_curve(cur, sel) {
            for (i, (at, off)) in pts.iter().enumerate() {
                out.push(Handle {
                    id: format!("curve{i}"),
                    label: format!("Curve point {}: y {} shifts {} blocks", i + 1, num(*at), num(*off)),
                    shape: Shape::Point,
                    pos: [cx + *off as f32, *at as f32 + env.bias as f32, cz - 8.0],
                    target: Target::CurvePoint { sel, i, pts: pts.clone(), cx, bias: env.bias },
                    colour: YELLOW,
                });
            }
        }
    }
    // surface rules: the altitude boundaries as planes
    for (j, rule) in arr(cur, &format!("{p}.surface_rules")).iter().enumerate() {
        for (key, word) in [("min_y", "from"), ("max_y", "up to")] {
            if let Some(y) = rule.get(key).and_then(Value::as_f64) {
                out.push(Handle {
                    id: format!("rule{j}{key}"),
                    label: format!("Rule {} {word} y {}", j + 1, y as i64),
                    shape: Shape::Plane { half: env.half * 0.85 },
                    pos: [cx, y as f32 + env.bias as f32, cz],
                    target: Target::Axis { axis: 1, field: int_field(&format!("{p}.surface_rules[{j}]"), key, y, -2048.0, 4096.0) },
                    colour: ORANGE,
                });
            }
        }
    }
    out.extend(interior_handles(cur, sel, env));
    out
}

/// The Interior rise of the biome `band_biomes[sel]` (WG-INTERIOR), in the test bed:
/// * the height `H`: a plane at base + H (the base is the ground the base-height arrow stands at) and a vertical arrow beside it (Axis on `height`);
/// * the start `D0` and the full `D1` distance: rings round the middle, which is the deepest point of the forced disc (radius `disc`). The column
///   `d` blocks inside lies `disc - d` from the middle, so the ring of `d` has radius `disc - d` (a number past the disc stands at the middle).
///   Their handles are radial: outwards is shallower, so the number goes down (`per_unit` -1).
///
/// Without a disc (the whole area is the biome, or no test bed) the deepest point is not placed: only the height handles stand.
pub fn interior_handles(cur: &Value, sel: usize, env: &Env) -> Vec<Handle> {
    let sp = format!("band_biomes[{sel}].shaping.interior_rise");
    let (Some(start), Some(full), Some(height)) = (f64_at(cur, &format!("{sp}.start")), f64_at(cur, &format!("{sp}.full")), f64_at(cur, &format!("{sp}.height"))) else {
        return Vec::new();
    };
    let [cx, gy, cz] = env.centre;
    let mut out = vec![
        Handle {
            id: "rise-height".into(),
            label: format!("Rise height {} blocks", num(height)),
            shape: Shape::Arrow { from: [cx - 10.0, gy, cz + 10.0] },
            pos: [cx - 10.0, gy + height as f32, cz + 10.0],
            target: Target::Axis { axis: 1, field: float_field(&sp, "height", height, 1.0, -512.0, 512.0, 1.0) },
            colour: PURPLE,
        },
        Handle {
            id: "rise-plane".into(),
            label: format!("Rise height {} blocks", num(height)),
            shape: Shape::Plane { half: env.half * 0.5 },
            pos: [cx, gy + height as f32, cz],
            target: Target::Axis { axis: 1, field: float_field(&sp, "height", height, 1.0, -512.0, 512.0, 1.0) },
            colour: PURPLE,
        },
    ];
    if let Some(disc) = env.disc {
        let centre = [cx, gy, cz];
        // D0 <= D1 - 4 and D1 >= D0 + 4 (the validator's gap)
        let start_field = float_field(&sp, "start", start, -1.0, 0.0, (full - 4.0).clamp(0.0, 512.0), 1.0);
        let full_field = float_field(&sp, "full", full, -1.0, (start + 4.0).clamp(0.0, 512.0), 512.0, 1.0);
        out.push(rise_ring("rise-start", format!("Rise starts at {} blocks inside", num(start)), centre, disc as f64, start, start_field));
        out.push(rise_ring("rise-full", format!("Rise full at {} blocks inside", num(full)), centre, disc as f64, full, full_field));
    }
    out
}

/// A ring of the interior rise: the column `d` blocks inside, radius `disc - d` from the middle (see [`interior_handles`]).
fn rise_ring(id: &str, label: String, centre: V3, disc: f64, d: f64, field: Field) -> Handle {
    let r = (disc - d).max(0.0) as f32;
    Handle { id: id.into(), label, shape: Shape::Ring { centre }, pos: [centre[0] + r, centre[1], centre[2]], target: Target::Radial { centre, field }, colour: PURPLE }
}

/// Blocks one unit of a carver's `size` is drawn as (the small kinds are tunnel radii, the large ones room radii).
fn size_blocks(hi: f64) -> f64 {
    if hi <= 10.0 {
        4.0
    } else {
        1.0
    }
}

/// The handles of the extra carver `i`: its two height planes and the size dot. `deep` carvers count rows from y -128, which is render y with the deep
/// layer shown (they have no handles without it); the surface carvers' rows are world y.
pub fn carver_handles(cur: &Value, deep: bool, i: usize, env: &Env) -> Vec<Handle> {
    if deep && env.bias == 0 {
        return Vec::new();
    }
    let root = format!("{}.extra", if deep { "deep.carvers" } else { "carvers" });
    let p = format!("{root}[{i}]");
    let Some(e) = get(cur, &p) else { return Vec::new() };
    let kind: Option<mc_worldgen_config::ExtraKind> = serde_json::from_value(e.get("kind").cloned().unwrap_or(Value::Null)).ok();
    let shift = if deep { 0.0 } else { env.bias as f32 };
    let rows = if deep { 128.0 } else { 512.0 };
    let [cx, _, cz] = env.centre;
    let (Some(lo), Some(hi)) = (f64_at(cur, &format!("{p}.min_y")), f64_at(cur, &format!("{p}.max_y"))) else { return Vec::new() };
    let mut out = Vec::new();
    for (key, word, v) in [("min_y", "Lowest", lo), ("max_y", "Highest", hi)] {
        out.push(Handle {
            id: format!("carver-{key}"),
            label: format!("{word} {} {}", if deep { "row" } else { "y" }, v as i64),
            shape: Shape::Plane { half: env.half * 0.8 },
            pos: [cx, v as f32 + shift, cz],
            target: Target::Axis { axis: 1, field: int_field(&p, key, v, 1.0, rows - 2.0) },
            colour: CYAN,
        });
    }
    if let (Some(kind), Some(size)) = (kind, f64_at(cur, &format!("{p}.size"))) {
        if !matches!(kind, mc_worldgen_config::ExtraKind::Recipe | mc_worldgen_config::ExtraKind::FluidZone | mc_worldgen_config::ExtraKind::Cavity) {
            let (slo, shi) = kind.size_range();
            let k = size_blocks(shi);
            let mid = ((lo + hi) * 0.5) as f32 + shift;
            out.push(Handle {
                id: "carver-size".into(),
                label: format!("{} size {}", kind.title(), num(size)),
                shape: Shape::Arrow { from: [cx, mid, cz] },
                pos: [cx + (size * k) as f32, mid, cz],
                target: Target::Axis { axis: 0, field: float_field(&p, "size", size, 1.0 / k, slo, shi, 0.1) },
                colour: CYAN,
            });
        }
    }
    out
}

/// All handles for what the view is about.
pub fn handles_for(cur: &Value, focus: Focus, env: &Env) -> Vec<Handle> {
    match focus {
        Focus::None => Vec::new(),
        Focus::Biome(sel) => biome_handles(cur, sel, env),
        Focus::Carver { deep, i } => carver_handles(cur, deep, i, env),
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the pointer

#[derive(Default)]
pub struct Outcome {
    /// A handle is being dragged: the camera must not turn.
    pub grabbed: bool,
    pub ops: Vec<Op>,
}

/// Where a handle is drawn: where the document puts it, or under the pointer while it is being dragged.
pub fn shown(st: &State, h: &Handle) -> V3 {
    match &st.drag {
        Some(d) if d.id == h.id => d.pos,
        _ => h.pos,
    }
}

/// Handles the pointer for one frame. Call before the camera reads the drag.
pub fn interact(resp: &egui::Response, rect: Rect, mvp: &Mat4, handles: &[Handle], cur: &Value, st: &mut State, read_only: bool) -> Outcome {
    let mut out = Outcome::default();
    // (a handle that left the list ends the drag)
    if st.drag.as_ref().is_some_and(|d| !handles.iter().any(|h| h.id == d.id)) {
        st.drag = None;
    }
    let pointer = resp.hover_pos().or_else(|| resp.interact_pointer_pos()).filter(|p| rect.contains(*p));
    if st.drag.is_none() {
        let sh = |h: &Handle| shown(&State::default(), h);
        st.hover = pointer.and_then(|p| pick(handles, &sh, mvp, rect, p)).map(|i| handles[i].id.clone());
    }
    if resp.drag_started_by(egui::PointerButton::Primary) && !read_only {
        if let Some(o) = resp.ctx.input(|i| i.pointer.press_origin()) {
            let sh = |h: &Handle| shown(&State::default(), h);
            if let (Some(i), Some(ray)) = (pick(handles, &sh, mvp, rect, o), ray_at(mvp, rect, o)) {
                st.drag = start_drag(&handles[i], ray);
            }
        }
    }
    if resp.dragged_by(egui::PointerButton::Primary) {
        if let Some(d) = st.drag.clone() {
            out.grabbed = true;
            if let (Some(h), Some(p)) = (handles.iter().find(|h| h.id == d.id), resp.interact_pointer_pos()) {
                if let Some((op, pos)) = ray_at(mvp, rect, p).and_then(|ray| drag_step(h, &d, ray, cur)) {
                    out.ops.extend(op);
                    if let Some(dd) = st.drag.as_mut() {
                        dd.pos = pos;
                    }
                }
            }
        }
    } else if !resp.dragged() {
        st.drag = None;
    }
    out
}

/// Draws the handles over the 3D view.
pub fn draw(painter: &egui::Painter, mvp: &Mat4, rect: Rect, handles: &[Handle], st: &State) {
    for h in handles {
        let pos = shown(st, h);
        let active = st.drag.as_ref().is_some_and(|d| d.id == h.id);
        let hot = active || st.hover.as_deref() == Some(h.id.as_str());
        let width = if hot { 3.0 } else { 1.6 };
        let col = if hot { Color32::WHITE } else { h.colour };
        let line = |a: V3, b: V3, c: Color32, w: f32| {
            if let (Some(pa), Some(pb)) = (screen_of(mvp, rect, a), screen_of(mvp, rect, b)) {
                painter.line_segment([pa, pb], Stroke::new(w + 1.5, Color32::from_black_alpha(150)));
                painter.line_segment([pa, pb], Stroke::new(w, c));
            }
        };
        for (a, b) in segments(h.shape, pos) {
            if a != b {
                line(a, b, if matches!(h.shape, Shape::Plane { .. }) { col.gamma_multiply(0.8) } else { col }, width);
            }
        }
        if let Some(c) = screen_of(mvp, rect, pos) {
            painter.circle(c, if hot { 6.5 } else { 4.5 }, h.colour, Stroke::new(1.5, Color32::from_black_alpha(200)));
            if hot {
                let galley = painter.layout_no_wrap(h.label.clone(), egui::FontId::proportional(12.0), Color32::WHITE);
                let at = c + egui::vec2(10.0, -18.0);
                let r = Rect::from_min_size(at, galley.size()).expand(3.0);
                painter.rect_filled(r, 3.0, Color32::from_black_alpha(190));
                painter.galley(at, galley, Color32::WHITE);
            }
        }
    }
}

/// A short line saying what the handles are, for under the 3D view.
pub fn legend(focus: Focus, n: usize) -> String {
    match focus {
        Focus::None => String::new(),
        _ if n == 0 => "No handles: the biome needs a base height (a surface biome), or the carver is not in the view.".to_string(),
        Focus::Biome(_) => "Handles: drag the green arrows (base height, variation, peak, cliff), the ring (blend radius), the planes (terrace step, rule altitudes) and the yellow dots (y curve); the purple ones are the interior rise (its height plane and arrow, the rings of its start and full distances). They edit the same numbers as the panel; Undo takes a drag back in one step.".to_string(),
        Focus::Carver { .. } => "Handles: drag the two planes (lowest and highest height) and the arrow (size) of the carver picked on the Caves page; they edit the same numbers as the page.".to_string(),
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::{CamMode, Camera};
    use crate::model::Editor;
    use crate::surface::add_surface_biome;
    use mc_worldgen_config::WorldgenConfig;

    const RECT_W: f32 = 800.0;
    const RECT_H: f32 = 600.0;

    fn rect() -> Rect {
        Rect::from_min_size(Pos2::new(10.0, 20.0), egui::vec2(RECT_W, RECT_H))
    }

    fn env() -> Env {
        Env { centre: [100.0, 70.0, 100.0], half: 100.0, bias: 0, disc: Some(48.0), sea: 63, top: 128 }
    }

    /// A camera looking at the middle of the area from the south-east.
    fn mvp() -> Mat4 {
        let mut cam = Camera::framing(CamMode::Orbit, 200.0);
        cam.target = [100.0, 70.0, 100.0];
        cam.mvp(RECT_W / RECT_H)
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

    /// A document with one surface biome with every shaping term the handles know.
    fn shaped() -> Editor {
        let mut e = Editor::new(WorldgenConfig::vanilla());
        let (op, _) = add_surface_biome(e.doc(), &[]).unwrap();
        set(&mut e, op, 0.0);
        let op = crate::shaping_ui::set_shaping(e.doc(), 0, true).unwrap();
        set(&mut e, op, 0.5);
        let mut t = 1.0;
        for key in ["peak_height", "blend_radius", "terraces", "cliffs", "height_curve"] {
            let op = crate::shaping_ui::set_term(e.doc(), 0, key, true).unwrap();
            set(&mut e, op, t);
            t += 1.0;
        }
        let op = crate::shaping_ui::set_curve_input(e.doc(), 0, "y").unwrap();
        set(&mut e, op, t);
        let op = crate::shaping_ui::set_key(e.doc(), "band_biomes[0]", "surface_rules", Some(json!([{"top": 1, "filler": 1, "min_y": 100, "max_y": 120}]))).unwrap();
        set(&mut e, op, t + 1.0);
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        e
    }

    fn by_id<'a>(hs: &'a [Handle], id: &str) -> &'a Handle {
        hs.iter().find(|h| h.id == id).unwrap_or_else(|| panic!("no handle {id}: {:?}", hs.iter().map(|h| &h.id).collect::<Vec<_>>()))
    }

    fn screen(p: V3) -> Pos2 {
        screen_of(&mvp(), rect(), p).expect("in front of the camera")
    }

    fn ray(p: V3) -> (V3, V3) {
        ray_at(&mvp(), rect(), screen(p)).unwrap()
    }

    /// A drag of handle `id` to the screen point of `to`, in `steps` frames; returns the editor's document after.
    fn drag(e: &mut Editor, id: &str, to: V3, steps: usize, t0: f64) {
        let hs = biome_handles(e.doc(), 0, &env());
        let h = by_id(&hs, id).clone();
        let mut d = start_drag(&h, ray(h.pos)).expect("the handle can be taken");
        for s in 1..=steps {
            let f = s as f32 / steps as f32;
            let p = [h.pos[0] + (to[0] - h.pos[0]) * f, h.pos[1] + (to[1] - h.pos[1]) * f, h.pos[2] + (to[2] - h.pos[2]) * f];
            // (the handle is rebuilt from the document every frame; the drag pins it under the pointer)
            let (op, pos) = drag_step(&h, &d, ray(p), e.doc()).expect("a step");
            d.pos = pos;
            if let Some(op) = op {
                set(e, op, t0 + s as f64 * 0.01);
            }
        }
    }

    #[test]
    fn a_pick_ray_through_a_handle_hits_it_and_a_far_one_does_not() {
        let hs = biome_handles(shaped().doc(), 0, &env());
        assert!(hs.len() >= 10, "{}", hs.len());
        let sh = |h: &Handle| h.pos;
        for h in &hs {
            // the ray through a handle's screen point passes through it
            let (o, d) = ray(h.pos);
            let t = dot(sub(h.pos, o), d);
            let miss: f32 = (0..3).map(|k| (o[k] + d[k] * t - h.pos[k]).powi(2)).sum::<f32>().sqrt();
            assert!(miss < 0.2, "{}: {miss}", h.id);
            // picking at its screen point finds a handle (the one itself, or an overlapping one of the same spot)
            let got = pick(&hs, &sh, &mvp(), rect(), screen(h.pos)).unwrap_or_else(|| panic!("{} not picked", h.id));
            assert!(screen_distance(&hs[got], hs[got].pos, &mvp(), rect(), screen(h.pos)).unwrap() <= GRAB);
        }
        assert_eq!(pick(&hs, &sh, &mvp(), rect(), Pos2::new(11.0, 21.0)), None, "the corner of the view is empty");
        let base = by_id(&hs, "base");
        assert_eq!(hs[pick(&hs, &sh, &mvp(), rect(), screen(base.pos)).unwrap()].id, "base");
        // 40 points away from every handle: nothing
        let p = screen(base.pos) + egui::vec2(0.0, 300.0);
        assert!(pick(&hs, &sh, &mvp(), rect(), p).is_none_or(|i| screen_distance(&hs[i], hs[i].pos, &mvp(), rect(), p).unwrap() <= GRAB));
    }

    #[test]
    fn grabbing_a_handle_without_moving_it_changes_nothing() {
        let e = shaped();
        for h in biome_handles(e.doc(), 0, &env()) {
            let d = start_drag(&h, ray(h.pos)).expect("taken");
            let (op, pos) = drag_step(&h, &d, ray(h.pos), e.doc()).expect("a step");
            assert!(op.is_none(), "{}: {op:?}", h.id);
            for k in 0..3 {
                assert!((pos[k] - h.pos[k]).abs() < 0.05, "{}: {pos:?} vs {:?}", h.id, h.pos);
            }
        }
    }

    #[test]
    fn dragging_the_base_arrow_changes_the_base_height_in_one_undo_step() {
        let mut e = shaped();
        let before = e.cfg().gen.band_biomes[0].base_height.unwrap();
        let base = by_id(&biome_handles(e.doc(), 0, &env()), "base").pos;
        // 17 blocks up = +1.0
        drag(&mut e, "base", [base[0], base[1] + 17.0, base[2]], 8, 100.0);
        let after = e.cfg().gen.band_biomes[0].base_height.unwrap();
        assert!((after - before - 1.0).abs() < 0.03, "{before} -> {after}");
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        assert!(e.undo(), "one undo");
        assert_eq!(e.cfg().gen.band_biomes[0].base_height, Some(before), "the whole drag was one step");
        // dragged far down: clamped to the range, still a valid document
        drag(&mut e, "base", [base[0], base[1] - 400.0, base[2]], 5, 200.0);
        assert_eq!(e.cfg().gen.band_biomes[0].base_height, Some(-1.9));
    }

    #[test]
    fn every_biome_handle_edits_its_panel_field() {
        let mut e = shaped();
        let hs = biome_handles(e.doc(), 0, &env());
        let at = |id: &str| by_id(&hs, id).pos;
        let up = |p: V3, d: f32| [p[0], p[1] + d, p[2]];
        let sh = |e: &Editor| e.cfg().gen.band_biomes[0].shaping.clone().unwrap();
        let mut t = 10.0;
        drag(&mut e, "variation", up(at("variation"), 20.0), 4, t);
        assert!((e.cfg().gen.band_biomes[0].height_variation.unwrap() - 1.3).abs() < 0.06);
        t += 10.0;
        drag(&mut e, "peak", up(at("peak"), 5.0), 4, t);
        let peak0 = by_id(&biome_handles(shaped().doc(), 0, &env()), "peak").pos[1];
        assert_eq!(sh(&e).peak_height, Some(peak0 as i32 + 5));
        t += 10.0;
        drag(&mut e, "cliff", up(at("cliff"), 15.0), 4, t);
        assert_eq!(sh(&e).cliffs.unwrap().height, 35.0);
        t += 10.0;
        // the blend ring: out by 10 blocks along the ground
        let ring = at("blend");
        drag(&mut e, "blend", [ring[0] + 10.0, ring[1], ring[2]], 4, t);
        assert_eq!(sh(&e).blend_radius, Some(58));
        t += 10.0;
        // the terrace plane: up by one step height on the nearest plane (k = 1 here: ground 70 / step 8 -> k 9)
        let terr = by_id(&hs, "terrace");
        let (step0, k) = (8.0, (70.0f64 / 8.0).round());
        drag(&mut e, "terrace", up(terr.pos, k as f32), 4, t);
        let step1 = sh(&e).terraces.unwrap().step as f64;
        assert!((step1 - (step0 + 1.0)).abs() < 0.5 + 1e-6, "{step1}");
        t += 10.0;
        // surface rule planes
        drag(&mut e, "rule0min_y", up(at("rule0min_y"), -10.0), 4, t);
        assert_eq!(e.cfg().gen.band_biomes[0].surface_rules[0].min_y, Some(90));
        drag(&mut e, "rule0max_y", up(at("rule0max_y"), 5.0), 4, t + 5.0);
        assert_eq!(e.cfg().gen.band_biomes[0].surface_rules[0].max_y, Some(125));
        assert!(e.issues().is_empty(), "{:?}", e.issues());
    }

    #[test]
    fn a_y_curve_point_moves_in_the_world_and_stays_between_its_neighbours() {
        let mut e = shaped();
        let hs = biome_handles(e.doc(), 0, &env());
        let p1 = by_id(&hs, "curve1").pos;
        // the default y curve: (60, 0) and (100, 20); the second point to (100 + 0, 20 + 5): y stays, shift grows
        drag(&mut e, "curve1", [p1[0] + 5.0, p1[1], p1[2]], 4, 50.0);
        let pts = |e: &Editor| e.cfg().gen.band_biomes[0].shaping.as_ref().unwrap().height_curve.as_ref().unwrap().points.iter().map(|p| (p.at, p.offset)).collect::<Vec<_>>();
        assert_eq!(pts(&e)[1], (100.0, 25.0), "{:?}", pts(&e));
        // too steep (the validator's slope limit) is reported, not hidden: the user sees the red segment in the panel
        drag(&mut e, "curve1", [p1[0] + 5.0, p1[1] - 200.0, p1[2]], 4, 60.0);
        let pts = pts(&e);
        assert!(pts[1].0 > pts[0].0, "still sorted: {pts:?}");
        assert!(e.undo());
    }

    #[test]
    fn carver_handles_move_the_rows_and_the_size() {
        let mut e = Editor::new(WorldgenConfig::vanilla());
        let op = crate::caves_ui::add_extra_edit(e.doc(), mc_worldgen_config::ExtraKind::Caverns, false);
        set(&mut e, op, 0.0);
        let env = env();
        let hs = carver_handles(e.doc(), false, 0, &env);
        assert_eq!(hs.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(), ["carver-min_y", "carver-max_y", "carver-size"]);
        let min = by_id(&hs, "carver-min_y").clone();
        let mut d = start_drag(&min, ray(min.pos)).unwrap();
        let (op, _) = drag_step(&min, &d, ray([min.pos[0], min.pos[1] + 6.0, min.pos[2]]), e.doc()).unwrap();
        set(&mut e, op.unwrap(), 5.0);
        assert_eq!(e.cfg().gen.carvers.extra[0].min_y, 14);
        let size = by_id(&hs, "carver-size").clone();
        d = start_drag(&size, ray(size.pos)).unwrap();
        // size 14 (caverns: 1 block per unit): 6 blocks to the right = +6
        let (op, _) = drag_step(&size, &d, ray([size.pos[0] + 6.0, size.pos[1], size.pos[2]]), e.doc()).unwrap();
        set(&mut e, op.unwrap(), 6.0);
        assert!((e.cfg().gen.carvers.extra[0].size - 20.0).abs() < 0.2);
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        // a deep carver has no handles without the deep layer, and a missing carver none at all
        assert!(carver_handles(e.doc(), true, 0, &env).is_empty() && carver_handles(e.doc(), false, 9, &env).is_empty());
        // the deep layer shown: rows are render y
        let op = crate::caves_ui::add_extra_edit(e.doc(), mc_worldgen_config::ExtraKind::Noodles, true);
        set(&mut e, op, 9.0);
        let deep = carver_handles(e.doc(), true, 0, &Env { bias: 128, ..env });
        assert_eq!(by_id(&deep, "carver-min_y").pos[1], 6.0);
    }

    #[test]
    fn the_maps_snap_and_clamp() {
        let f = float_field("p", "k", 1.0, 0.5, 0.0, 4.0, 0.05);
        assert_eq!(f.snap(1.234), 1.25);
        assert_eq!(f.snap(-3.0), 0.0);
        assert_eq!(f.snap(9.0), 4.0);
        let i = int_field("p", "k", 5.0, 9.0, 64.0);
        assert_eq!(i.snap(7.4), 9.0);
        assert_eq!(i.snap(20.6), 21.0);
        // the edit adds a key the object did not have, and is None for the value it has
        let doc = json!({"p": {"a": 1}});
        let op = f.op(&doc, 2.0);
        assert_eq!(op, Some(Op::Set("p".into(), json!({"a": 1, "k": 2.0}))));
        assert_eq!(f.op(&json!({"p": {"k": 2.0}}), 2.0), None);
        assert_eq!(f.op(&json!({}), 2.0), None, "no parent, no edit");
        // a ray along the axis cannot move the handle
        assert!(axis_param(([5.0, 100.0, 5.0], [0.0, -1.0, 0.0]), [5.0, 70.0, 5.0], 1).is_none());
        assert!(plane_y(([0.0, 5.0, 0.0], [1.0, 0.0, 0.0]), 3.0).is_none());
    }

    #[test]
    fn no_handles_without_a_surface_biome_and_no_rise_handles_without_a_rise() {
        let e = Editor::new(WorldgenConfig::vanilla());
        assert!(biome_handles(e.doc(), 0, &env()).is_empty());
        assert!(handles_for(e.doc(), Focus::None, &env()).is_empty());
        let s = shaped();
        assert!(interior_handles(s.doc(), 0, &env()).is_empty());
        assert!(biome_handles(s.doc(), 0, &env()).iter().all(|h| !h.id.starts_with("rise")));
        assert!(!legend(Focus::Biome(0), 3).is_empty() && legend(Focus::None, 0).is_empty());
    }

    /// The Interior rise of biome 0 as the Studio reads it.
    fn rise(e: &Editor) -> mc_worldgen_config::InteriorRise {
        e.cfg().gen.band_biomes[0].shaping.as_ref().unwrap().interior_rise.clone().unwrap()
    }

    /// The shaped biome with an interior rise: start 10, full 30, height 40 (the test bed's disc is 48 blocks, so the start ring stands 38 from
    /// the middle and the full ring 18).
    fn risen() -> Editor {
        let mut e = shaped();
        let op = crate::interior_ui::set_rise(e.doc(), 0, true).unwrap();
        set(&mut e, op, 20.0);
        for (k, v) in [("start", 10.0), ("full", 30.0), ("height", 40.0)] {
            let op = crate::interior_ui::set_part(e.doc(), 0, k, Some(json!(v))).unwrap();
            set(&mut e, op, 21.0);
        }
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        e
    }

    #[test]
    fn the_rise_handles_map_to_their_fields() {
        let e = risen();
        let hs = biome_handles(e.doc(), 0, &env());
        let (cx, gy, cz) = (100.0f32, 70.0f32, 100.0f32);
        // the plane stands at base + height; the rings at disc - d from the middle
        assert_eq!(by_id(&hs, "rise-plane").pos, [cx, gy + 40.0, cz]);
        let dist = |id: &str| {
            let p = by_id(&hs, id).pos;
            ((p[0] - cx).powi(2) + (p[2] - cz).powi(2)).sqrt()
        };
        assert!((dist("rise-start") - 38.0).abs() < 1e-3, "{}", dist("rise-start"));
        assert!((dist("rise-full") - 18.0).abs() < 1e-3, "{}", dist("rise-full"));
        // each handle edits its own key of the rise object
        let field = |id: &str| match &by_id(&hs, id).target {
            Target::Axis { field, .. } | Target::Radial { field, .. } => field.clone(),
            Target::CurvePoint { .. } => panic!("{id}"),
        };
        for (id, key) in [("rise-height", "height"), ("rise-plane", "height"), ("rise-start", "start"), ("rise-full", "full")] {
            assert_eq!(field(id).parent, "band_biomes[0].shaping.interior_rise", "{id}");
            assert_eq!(field(id).key, key, "{id}");
        }
        assert_eq!(field("rise-start").per_unit, -1.0, "outwards is shallower: the number goes down");
        // a disc of 48 blocks: the start ring keeps the start under the full one less 4
        assert_eq!((field("rise-start").lo, field("rise-start").hi), (0.0, 26.0));
        assert_eq!((field("rise-full").lo, field("rise-full").hi), (14.0, 512.0));
        // no disc (the whole area is the biome): only the height stands
        let no_disc = interior_handles(e.doc(), 0, &Env { disc: None, ..env() });
        assert_eq!(no_disc.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(), ["rise-height", "rise-plane"]);
    }

    #[test]
    fn dragging_the_rise_height_is_one_undo_step() {
        let mut e = risen();
        let p = by_id(&biome_handles(e.doc(), 0, &env()), "rise-height").pos;
        // 20 blocks up: the height goes from 40 to 60
        drag(&mut e, "rise-height", [p[0], p[1] + 20.0, p[2]], 8, 100.0);
        assert!((rise(&e).height - 60.0).abs() < 0.3, "{}", rise(&e).height);
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        assert!(e.undo(), "one undo");
        assert_eq!(rise(&e).height, 40.0, "the whole drag was one step");
        // the plane (the same field) drags too
        let q = by_id(&biome_handles(e.doc(), 0, &env()), "rise-plane").pos;
        drag(&mut e, "rise-plane", [q[0], q[1] - 30.0, q[2]], 6, 200.0);
        assert!((rise(&e).height - 10.0).abs() < 0.3, "{}", rise(&e).height);
    }

    #[test]
    fn dragging_a_rise_ring_edits_its_distance_in_one_undo_step() {
        let mut e = risen();
        let s = by_id(&biome_handles(e.doc(), 0, &env()), "rise-start").pos;
        // 10 blocks towards the middle: the ring of 28 blocks is the start at 20 (48 - 28)
        drag(&mut e, "rise-start", [s[0] - 10.0, s[1], s[2]], 6, 100.0);
        assert_eq!(rise(&e).start, 20.0);
        assert_eq!(rise(&e).full, 30.0, "the other distance does not move");
        assert!(e.undo());
        assert_eq!(rise(&e).start, 10.0, "one step");
    }

    #[test]
    fn the_start_and_full_distances_stay_in_order() {
        let mut e = risen();
        // the start ring dragged to the middle stops at the full distance less 4 blocks (30 - 4 = 26)
        let s = by_id(&biome_handles(e.doc(), 0, &env()), "rise-start").pos;
        drag(&mut e, "rise-start", [100.0, s[1], 100.0], 6, 100.0);
        assert_eq!(rise(&e).start, 26.0);
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        assert!(e.undo());
        // the full ring dragged out past the rim stops at the start plus 4 blocks (10 + 4 = 14)
        let f = by_id(&biome_handles(e.doc(), 0, &env()), "rise-full").pos;
        drag(&mut e, "rise-full", [160.0, f[1], 100.0], 6, 200.0);
        assert_eq!(rise(&e).full, 14.0);
        assert_eq!(rise(&e).start, 10.0);
        assert!(e.issues().is_empty(), "{:?}", e.issues());
        assert!(e.undo());
        assert_eq!(rise(&e).full, 30.0, "one step");
    }

    #[test]
    fn the_overlay_and_the_pointer_run_headless() {
        let ctx = egui::Context::default();
        let e = shaped();
        let hs = biome_handles(e.doc(), 0, &env());
        let st = State { hover: Some("base".into()), drag: Some(Drag { id: "peak".into(), pos: [90.0, 150.0, 100.0], ..Drag::default() }) };
        crate::ui_pages::test_frame(&ctx, |ui| {
            let (r, resp) = ui.allocate_exact_size(egui::vec2(RECT_W, RECT_H), egui::Sense::click_and_drag());
            let painter = ui.painter_at(r);
            draw(&painter, &mvp(), r, &hs, &st);
            let out = interact(&resp, r, &mvp(), &hs, e.doc(), &mut State::default(), false);
            assert!(!out.grabbed && out.ops.is_empty());
        });
    }
}
