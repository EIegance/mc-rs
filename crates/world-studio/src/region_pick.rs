//! ST follow-up: the region of "Export a region of the world" picked in the 3D view. Click a surface for the first corner, click another for the
//! opposite one, then nudge each face of the box with its handle (drag) or the arrow keys; the box is drawn with an outline and its size, and
//! the coordinate fields of the Structures page stay in step (they are the same numbers).
//!
//! The pure parts (ray to block, box normalisation and nudging, the picture of the box on screen) are here and tested; `view3d.rs` calls
//! [`interact`] and [`draw`] from its viewport.

use eframe::egui::{self, Color32, Pos2, Stroke};

use crate::camera::{project, Mat4};

/// A block of the world.
pub type Block = (i32, i32, i32);

/// The highest and lowest rows an export may take (vanilla height; the coordinate fields use the same range).
pub const Y_MIN: i32 = 0;
pub const Y_MAX: i32 = 255;
/// Horizontal coordinates stay inside the world border of the game.
pub const XZ_LIMIT: i32 = 29_999_999;

/// A face of the box, named by its axis and side.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Face {
    XMin,
    XMax,
    YMin,
    YMax,
    ZMin,
    ZMax,
}

impl Face {
    pub const ALL: [Face; 6] = [Face::XMin, Face::XMax, Face::YMin, Face::YMax, Face::ZMin, Face::ZMax];

    /// 0 = x, 1 = y, 2 = z.
    pub fn axis(self) -> usize {
        match self {
            Face::XMin | Face::XMax => 0,
            Face::YMin | Face::YMax => 1,
            Face::ZMin | Face::ZMax => 2,
        }
    }

    pub fn is_max(self) -> bool {
        matches!(self, Face::XMax | Face::YMax | Face::ZMax)
    }

    pub fn label(self) -> &'static str {
        match self {
            Face::XMin => "west (x-)",
            Face::XMax => "east (x+)",
            Face::YMin => "bottom (y-)",
            Face::YMax => "top (y+)",
            Face::ZMin => "north (z-)",
            Face::ZMax => "south (z+)",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    /// Nothing picked: the next click is the first corner.
    First,
    /// The first corner is set: the next click is the opposite corner.
    Second,
    /// A box exists: its faces can be nudged. A click on a surface starts a new box.
    Adjust,
}

/// The export region: the two corners the coordinate fields show, and the state of picking them in the 3D view.
#[derive(Clone, Debug)]
pub struct RegionPick {
    pub from: Block,
    pub to: Block,
    /// The export form is shown: its box is drawn in the 3D view.
    pub open: bool,
    /// Clicks in the 3D view set the corners.
    pub picking: bool,
    pub stage: Stage,
    /// The face whose handle was taken last: the arrow keys move it.
    pub face: Option<Face>,
    /// The fractional drag of a handle not yet worth a block.
    acc: f32,
    drag: Option<Face>,
}

impl Default for RegionPick {
    fn default() -> Self {
        RegionPick { from: (0, 60, 0), to: (15, 80, 15), open: false, picking: false, stage: Stage::First, face: None, acc: 0.0, drag: None }
    }
}

fn clamp_block(b: Block) -> Block {
    (b.0.clamp(-XZ_LIMIT, XZ_LIMIT), b.1.clamp(Y_MIN, Y_MAX), b.2.clamp(-XZ_LIMIT, XZ_LIMIT))
}

impl RegionPick {
    /// The box as (lowest corner, highest corner), both included.
    pub fn normalized(&self) -> (Block, Block) {
        ((self.from.0.min(self.to.0), self.from.1.min(self.to.1), self.from.2.min(self.to.2)), (self.from.0.max(self.to.0), self.from.1.max(self.to.1), self.from.2.max(self.to.2)))
    }

    /// Width (x), height (y) and length (z) in blocks, corners included.
    pub fn size(&self) -> (i32, i32, i32) {
        let (a, b) = self.normalized();
        (b.0 - a.0 + 1, b.1 - a.1 + 1, b.2 - a.2 + 1)
    }

    /// Whether the 3D view has a box to show: one was picked or typed.
    pub fn defined(&self) -> bool {
        self.stage != Stage::First
    }

    /// The coordinate fields were edited: the box exists and can be nudged.
    pub fn set_manual(&mut self) {
        self.stage = Stage::Adjust;
    }

    pub fn clear(&mut self) {
        self.stage = Stage::First;
        self.face = None;
        self.drag = None;
        self.acc = 0.0;
    }

    /// A click on a surface block in the 3D view.
    pub fn click(&mut self, b: Block) {
        let b = clamp_block(b);
        match self.stage {
            Stage::First | Stage::Adjust => {
                self.from = b;
                self.to = b;
                self.stage = Stage::Second;
                self.face = None;
            }
            Stage::Second => {
                self.to = b;
                self.stage = Stage::Adjust;
            }
        }
    }

    /// While the second corner is not clicked, the box runs to the block under the pointer.
    pub fn preview(&self, hover: Option<Block>) -> (Block, Block) {
        match (self.stage, hover) {
            (Stage::Second, Some(h)) => {
                let h = clamp_block(h);
                ((self.from.0.min(h.0), self.from.1.min(h.1), self.from.2.min(h.2)), (self.from.0.max(h.0), self.from.1.max(h.1), self.from.2.max(h.2)))
            }
            _ => self.normalized(),
        }
    }

    /// Moves a face by `d` blocks (a minimum face moves toward the opposite face and stops one block short of it; the box never turns inside
    /// out). Returns whether anything moved.
    pub fn nudge(&mut self, face: Face, d: i32) -> bool {
        if d == 0 {
            return false;
        }
        let (mut lo, mut hi) = {
            let (a, b) = self.normalized();
            ([a.0, a.1, a.2], [b.0, b.1, b.2])
        };
        let ax = face.axis();
        let (min, max) = if ax == 1 { (Y_MIN, Y_MAX) } else { (-XZ_LIMIT, XZ_LIMIT) };
        let before = (lo[ax], hi[ax]);
        if face.is_max() {
            hi[ax] = (hi[ax] + d).clamp(lo[ax], max);
        } else {
            lo[ax] = (lo[ax] + d).clamp(min, hi[ax]);
        }
        if (lo[ax], hi[ax]) == before {
            return false;
        }
        self.from = (lo[0], lo[1], lo[2]);
        self.to = (hi[0], hi[1], hi[2]);
        self.stage = Stage::Adjust;
        true
    }
}

// ------------------------------------------------------------------ ray to block

/// The inverse of a column-major 4x4 matrix.
pub fn invert(m: &Mat4) -> Option<Mat4> {
    // Gauss-Jordan on [m | I] in f64
    let mut a = [[0f64; 8]; 4];
    for r in 0..4 {
        for c in 0..4 {
            a[r][c] = m[c * 4 + r] as f64;
        }
        a[r][4 + r] = 1.0;
    }
    for col in 0..4 {
        let piv = (col..4).max_by(|&i, &j| a[i][col].abs().partial_cmp(&a[j][col].abs()).unwrap_or(std::cmp::Ordering::Equal))?;
        if a[piv][col].abs() < 1e-12 {
            return None;
        }
        a.swap(col, piv);
        let p = a[col][col];
        for v in a[col].iter_mut() {
            *v /= p;
        }
        for r in 0..4 {
            if r != col {
                let f = a[r][col];
                if f != 0.0 {
                    let src = a[col];
                    for (v, s) in a[r].iter_mut().zip(src) {
                        *v -= f * s;
                    }
                }
            }
        }
    }
    let mut out = [0f32; 16];
    for r in 0..4 {
        for c in 0..4 {
            out[c * 4 + r] = a[r][4 + c] as f32;
        }
    }
    Some(out)
}

/// A point of normalised device coordinates (x, y in -1..1, z = -1 near, 1 far) back to the space the matrix came from.
fn unproject_point(inv: &Mat4, ndc: [f32; 3]) -> [f32; 3] {
    let v = [ndc[0], ndc[1], ndc[2], 1.0];
    let mut o = [0f32; 4];
    for (r, out) in o.iter_mut().enumerate() {
        *out = (0..4).map(|c| inv[c * 4 + r] * v[c]).sum();
    }
    let w = if o[3].abs() < 1e-12 { 1e-12 } else { o[3] };
    [o[0] / w, o[1] / w, o[2] / w]
}

/// The ray through a point of the picture: its origin on the near plane and its unit direction.
pub fn screen_ray(inv: &Mat4, ndc: (f32, f32)) -> ([f32; 3], [f32; 3]) {
    let a = unproject_point(inv, [ndc.0, ndc.1, -1.0]);
    let b = unproject_point(inv, [ndc.0, ndc.1, 1.0]);
    let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1e-12);
    (a, [d[0] / l, d[1] / l, d[2] / l])
}

/// What a ray hit: the block and the face it entered by (the outward normal; zero when the ray started inside the block).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Hit {
    pub block: Block,
    pub normal: [i32; 3],
}

/// The part of the ray inside the box `lo..hi`: (entry, exit) as distances along the ray.
fn clip_to_box(o: [f32; 3], d: [f32; 3], lo: [f32; 3], hi: [f32; 3]) -> Option<(f32, f32)> {
    let (mut t0, mut t1) = (0.0f32, f32::INFINITY);
    for k in 0..3 {
        if d[k].abs() < 1e-9 {
            if o[k] < lo[k] || o[k] >= hi[k] {
                return None;
            }
        } else {
            let (a, b) = ((lo[k] - o[k]) / d[k], (hi[k] - o[k]) / d[k]);
            t0 = t0.max(a.min(b));
            t1 = t1.min(a.max(b));
        }
    }
    (t0 <= t1).then_some((t0, t1))
}

/// The first block along a ray for which `solid` is true (a 3D DDA, Amanatides and Woo), looking only inside the box `lo..hi` (render space:
/// the preview's blocks). Block coordinates are those of the space the ray is in.
pub fn raycast(o: [f32; 3], d: [f32; 3], lo: [f32; 3], hi: [f32; 3], solid: &dyn Fn(i32, i32, i32) -> bool) -> Option<Hit> {
    let (t0, t1) = clip_to_box(o, d, lo, hi)?;
    // start a hair inside the box
    let start = t0 + 1e-3;
    let p0 = [o[0] + d[0] * start, o[1] + d[1] * start, o[2] + d[2] * start];
    let mut cell = [p0[0].floor() as i32, p0[1].floor() as i32, p0[2].floor() as i32];
    let step = [if d[0] > 0.0 { 1 } else { -1 }, if d[1] > 0.0 { 1 } else { -1 }, if d[2] > 0.0 { 1 } else { -1 }];
    let mut tmax = [f32::INFINITY; 3];
    let mut tdelta = [f32::INFINITY; 3];
    for k in 0..3 {
        if d[k].abs() > 1e-9 {
            let next = if step[k] > 0 { cell[k] as f32 + 1.0 } else { cell[k] as f32 };
            tmax[k] = start + (next - p0[k]) / d[k];
            tdelta[k] = (1.0 / d[k]).abs();
        }
    }
    if solid(cell[0], cell[1], cell[2]) {
        return Some(Hit { block: (cell[0], cell[1], cell[2]), normal: [0, 0, 0] });
    }
    // (the box is at most a few thousand blocks across)
    for _ in 0..20_000 {
        let k = if tmax[0] <= tmax[1] && tmax[0] <= tmax[2] {
            0
        } else if tmax[1] <= tmax[2] {
            1
        } else {
            2
        };
        if tmax[k] > t1 {
            return None;
        }
        cell[k] += step[k];
        tmax[k] += tdelta[k];
        if solid(cell[0], cell[1], cell[2]) {
            let mut normal = [0; 3];
            normal[k] = -step[k];
            return Some(Hit { block: (cell[0], cell[1], cell[2]), normal });
        }
    }
    None
}

// ------------------------------------------------------------------ the box on screen

/// The box in render space (blocks from the preview's corner, rows of the chunk arrays): the corner blocks included, so the high side is one
/// block further out.
pub fn render_box(min: Block, max: Block, anchor: (i32, i32), bias: i32) -> ([f32; 3], [f32; 3]) {
    ([(min.0 - anchor.0) as f32, (min.1 + bias) as f32, (min.2 - anchor.1) as f32], [(max.0 + 1 - anchor.0) as f32, (max.1 + 1 + bias) as f32, (max.2 + 1 - anchor.1) as f32])
}

/// The centre of a face of the box `lo..hi`.
pub fn face_centre(lo: [f32; 3], hi: [f32; 3], face: Face) -> [f32; 3] {
    let mut c = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0];
    c[face.axis()] = if face.is_max() { hi[face.axis()] } else { lo[face.axis()] };
    c
}

/// The twelve edges of a box (pairs of corner indices; corner `i` has x from bit 0, y from bit 1, z from bit 2).
const EDGES: [(usize, usize); 12] = [(0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7)];

fn corner(lo: [f32; 3], hi: [f32; 3], i: usize) -> [f32; 3] {
    [if i & 1 == 0 { lo[0] } else { hi[0] }, if i & 2 == 0 { lo[1] } else { hi[1] }, if i & 4 == 0 { lo[2] } else { hi[2] }]
}

/// A segment in clip space cut to the part in front of the camera (w above a small value); `None` when none of it is.
pub fn clip_segment(a: [f32; 4], b: [f32; 4]) -> Option<([f32; 4], [f32; 4])> {
    const EPS: f32 = 0.02;
    let (ia, ib) = (a[3] >= EPS, b[3] >= EPS);
    match (ia, ib) {
        (true, true) => Some((a, b)),
        (false, false) => None,
        _ => {
            let t = (EPS - a[3]) / (b[3] - a[3]);
            let m = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t, EPS];
            Some(if ia { (a, m) } else { (m, b) })
        }
    }
}

fn to_screen(rect: egui::Rect, c: [f32; 4]) -> Pos2 {
    let (x, y) = (c[0] / c[3], c[1] / c[3]);
    Pos2::new(rect.min.x + (x * 0.5 + 0.5) * rect.width(), rect.min.y + (0.5 - y * 0.5) * rect.height())
}

/// A point of render space on the screen (None behind the camera).
pub fn screen_of(mvp: &Mat4, rect: egui::Rect, p: [f32; 3]) -> Option<Pos2> {
    let c = project(mvp, p);
    (c[3] >= 0.02).then(|| to_screen(rect, c))
}

/// The change of a drag along a box axis, in blocks: `axis_px` is the screen vector of one block along the axis, `drag_px` the pointer's move.
pub fn drag_to_blocks(axis_px: [f32; 2], drag_px: [f32; 2]) -> f32 {
    let len2 = axis_px[0] * axis_px[0] + axis_px[1] * axis_px[1];
    if len2 < 1e-4 {
        return 0.0;
    }
    (drag_px[0] * axis_px[0] + drag_px[1] * axis_px[1]) / len2
}

/// The handles are taken within this many points.
const GRAB: f32 = 11.0;

/// What the 3D view hands the picker each frame.
pub struct Frame<'a> {
    pub rect: egui::Rect,
    pub mvp: Mat4,
    /// Block coordinates of the preview's corner, and the rows under world y 0.
    pub anchor: (i32, i32),
    pub bias: i32,
    /// The preview's extent in render space (the area the ray looks in).
    pub lo: [f32; 3],
    pub hi: [f32; 3],
    /// Whether the render-space block (x, row, z) is not air.
    pub solid: &'a dyn Fn(i32, i32, i32) -> bool,
}

/// What [`interact`] found this frame.
#[derive(Default)]
pub struct Outcome {
    /// A handle is being dragged: the camera must not turn.
    pub grabbed: bool,
    /// The block under the pointer (while picking), in world coordinates.
    pub hover: Option<Block>,
}

fn world_block(h: Hit, anchor: (i32, i32), bias: i32) -> Block {
    (h.block.0 + anchor.0, h.block.1 - bias, h.block.2 + anchor.1)
}

/// Handles the pointer and keys: grabbing a handle, clicks on surfaces, arrow keys. Call before the camera reads the drag.
pub fn interact(ctx: &egui::Context, resp: &egui::Response, pick: &mut RegionPick, f: &Frame) -> Outcome {
    let mut out = Outcome::default();
    let pointer = resp.hover_pos().or_else(|| ctx.input(|i| i.pointer.latest_pos())).filter(|p| f.rect.contains(*p));
    let (min, max) = pick.preview(None);
    let (lo, hi) = render_box(min, max, f.anchor, f.bias);
    // ---- handles
    let handles = if pick.defined() && pick.stage == Stage::Adjust {
        Face::ALL.map(|fc| screen_of(&f.mvp, f.rect, face_centre(lo, hi, fc)).map(|p| (fc, p)))
    } else {
        [None; 6]
    };
    if resp.drag_started_by(egui::PointerButton::Primary) {
        let origin = ctx.input(|i| i.pointer.press_origin());
        pick.drag = origin.and_then(|o| handles.iter().flatten().filter(|(_, p)| p.distance(o) <= GRAB).min_by(|a, b| a.1.distance(o).partial_cmp(&b.1.distance(o)).unwrap_or(std::cmp::Ordering::Equal)).map(|(fc, _)| *fc));
        pick.acc = 0.0;
        if let Some(fc) = pick.drag {
            pick.face = Some(fc);
        }
    }
    if resp.dragged_by(egui::PointerButton::Primary) {
        if let Some(fc) = pick.drag {
            out.grabbed = true;
            let c0 = face_centre(lo, hi, fc);
            let mut c1 = c0;
            c1[fc.axis()] += 1.0;
            if let (Some(a), Some(b)) = (screen_of(&f.mvp, f.rect, c0), screen_of(&f.mvp, f.rect, c1)) {
                let d = resp.drag_delta();
                pick.acc += drag_to_blocks([b.x - a.x, b.y - a.y], [d.x, d.y]);
                let whole = pick.acc.trunc() as i32;
                if whole != 0 {
                    pick.acc -= whole as f32;
                    pick.nudge(fc, whole);
                }
            }
        }
    } else if !resp.dragged() {
        pick.drag = None;
    }
    // ---- the block under the pointer, and clicks
    let over_handle = pointer.is_some_and(|p| handles.iter().flatten().any(|(_, h)| h.distance(p) <= GRAB));
    if pick.picking && !out.grabbed && !over_handle {
        if let (Some(p), Some(inv)) = (pointer, invert(&f.mvp)) {
            let ndc = ((p.x - f.rect.min.x) / f.rect.width() * 2.0 - 1.0, 1.0 - (p.y - f.rect.min.y) / f.rect.height() * 2.0);
            let (o, d) = screen_ray(&inv, ndc);
            let hit = raycast(o, d, f.lo, f.hi, f.solid);
            out.hover = hit.map(|h| world_block(h, f.anchor, f.bias));
            if resp.clicked_by(egui::PointerButton::Primary) {
                if let Some(b) = out.hover {
                    pick.click(b);
                }
            }
        }
    }
    // ---- keys: the arrows move the face that was taken last
    if let (Some(fc), false) = (pick.face, ctx.egui_wants_keyboard_input()) {
        if pick.defined() && (resp.hovered() || resp.dragged() || pick.picking) {
            let d = ctx.input(|i| {
                let step = if i.modifiers.shift { 8 } else { 1 };
                let mut d = 0;
                for (k, s) in [(egui::Key::ArrowUp, 1), (egui::Key::ArrowRight, 1), (egui::Key::PageUp, 1), (egui::Key::ArrowDown, -1), (egui::Key::ArrowLeft, -1), (egui::Key::PageDown, -1)] {
                    if i.key_pressed(k) {
                        d += s * step;
                    }
                }
                d
            });
            if d != 0 {
                pick.nudge(fc, d);
            }
        }
    }
    if pick.picking && !ctx.egui_wants_keyboard_input() && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        pick.clear();
    }
    out
}

fn axis_colour(axis: usize) -> Color32 {
    [Color32::from_rgb(235, 90, 80), Color32::from_rgb(110, 210, 110), Color32::from_rgb(100, 150, 245)][axis]
}

fn line(painter: &egui::Painter, mvp: &Mat4, rect: egui::Rect, a: [f32; 3], b: [f32; 3], stroke: Stroke) {
    if let Some((ca, cb)) = clip_segment(project(mvp, a), project(mvp, b)) {
        painter.line_segment([to_screen(rect, ca), to_screen(rect, cb)], stroke);
    }
}

fn outline_box(painter: &egui::Painter, mvp: &Mat4, rect: egui::Rect, lo: [f32; 3], hi: [f32; 3], colour: Color32, width: f32) {
    for (a, b) in EDGES {
        let (pa, pb) = (corner(lo, hi, a), corner(lo, hi, b));
        line(painter, mvp, rect, pa, pb, Stroke::new(width + 2.0, Color32::from_black_alpha(190)));
    }
    for (a, b) in EDGES {
        let (pa, pb) = (corner(lo, hi, a), corner(lo, hi, b));
        line(painter, mvp, rect, pa, pb, Stroke::new(width, colour));
    }
}

/// Draws the hovered block, the box with its size and the face handles over the 3D picture.
pub fn draw(painter: &egui::Painter, pick: &RegionPick, f: &Frame, hover: Option<Block>) {
    if !pick.open {
        return;
    }
    let gold = Color32::from_rgb(255, 205, 70);
    if pick.picking {
        if let Some(h) = hover {
            let (lo, hi) = render_box(h, h, f.anchor, f.bias);
            outline_box(painter, &f.mvp, f.rect, lo, hi, Color32::from_rgb(120, 230, 255), 1.5);
        }
    }
    if !pick.defined() {
        return;
    }
    let (min, max) = pick.preview(hover);
    let (lo, hi) = render_box(min, max, f.anchor, f.bias);
    outline_box(painter, &f.mvp, f.rect, lo, hi, gold, 2.0);
    // the selected face
    if let (Some(fc), Stage::Adjust) = (pick.face, pick.stage) {
        let ax = fc.axis();
        let c = [(ax + 1) % 3, (ax + 2) % 3];
        let at = if fc.is_max() { hi[ax] } else { lo[ax] };
        let mut quad = [[0f32; 3]; 4];
        for (i, q) in quad.iter_mut().enumerate() {
            q[ax] = at;
            q[c[0]] = if i == 0 || i == 3 { lo[c[0]] } else { hi[c[0]] };
            q[c[1]] = if i < 2 { lo[c[1]] } else { hi[c[1]] };
        }
        let col = Color32::from_rgba_unmultiplied(255, 205, 70, 70);
        let pts: Vec<Pos2> = quad.iter().filter_map(|p| screen_of(&f.mvp, f.rect, *p)).collect();
        if pts.len() == 4 {
            painter.add(egui::Shape::convex_polygon(pts, col, Stroke::NONE));
        }
    }
    // the handles
    if pick.stage == Stage::Adjust {
        for fc in Face::ALL {
            if let Some(p) = screen_of(&f.mvp, f.rect, face_centre(lo, hi, fc)) {
                if f.rect.contains(p) {
                    let sel = pick.face == Some(fc);
                    painter.circle(p, if sel { 7.5 } else { 6.0 }, axis_colour(fc.axis()), Stroke::new(if sel { 2.5 } else { 1.5 }, Color32::WHITE));
                }
            }
        }
    }
    // the size, over the top of the box
    let (w, h, l) = if pick.stage == Stage::Second { ((max.0 - min.0 + 1), (max.1 - min.1 + 1), (max.2 - min.2 + 1)) } else { pick.size() };
    let top = [(lo[0] + hi[0]) / 2.0, hi[1], (lo[2] + hi[2]) / 2.0];
    if let Some(p) = screen_of(&f.mvp, f.rect, top) {
        let text = format!("{w} x {h} x {l}  ({} blocks)", w as i64 * h as i64 * l as i64);
        let font = egui::FontId::proportional(13.0);
        let galley = painter.layout_no_wrap(text, font, Color32::WHITE);
        let at = Pos2::new(p.x - galley.size().x / 2.0, p.y - galley.size().y - 10.0);
        painter.rect_filled(egui::Rect::from_min_size(at, galley.size()).expand(3.0), 3.0, Color32::from_black_alpha(190));
        painter.galley(at, galley, Color32::WHITE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::{CamMode, Camera};

    fn pick() -> RegionPick {
        RegionPick::default()
    }

    #[test]
    fn the_box_is_normalised_whatever_order_the_corners_came_in() {
        let mut p = pick();
        p.from = (10, 70, -3);
        p.to = (2, 60, 4);
        assert_eq!(p.normalized(), ((2, 60, -3), (10, 70, 4)));
        // both corners are included
        assert_eq!(p.size(), (9, 11, 8));
        p.to = p.from;
        assert_eq!(p.size(), (1, 1, 1));
    }

    #[test]
    fn two_clicks_make_a_box_and_a_third_starts_over() {
        let mut p = pick();
        assert!(!p.defined());
        p.click((5, 64, 5));
        assert_eq!((p.stage, p.from, p.to), (Stage::Second, (5, 64, 5), (5, 64, 5)));
        // while the second corner is not set, the box follows the pointer
        assert_eq!(p.preview(Some((8, 60, 2))), ((5, 60, 2), (8, 64, 5)));
        p.click((1, 70, 9));
        assert_eq!((p.stage, p.size()), (Stage::Adjust, (5, 7, 5)));
        assert_eq!(p.preview(Some((100, 1, 1))), p.normalized());
        p.click((0, 63, 0));
        assert_eq!((p.stage, p.size()), (Stage::Second, (1, 1, 1)));
        p.clear();
        assert!(!p.defined());
        // a click far above the world is held to y 255
        p.click((0, 400, 0));
        assert_eq!(p.from.1, 255);
    }

    #[test]
    fn nudging_a_face_never_turns_the_box_inside_out_or_out_of_the_world() {
        let mut p = pick();
        p.from = (0, 10, 0);
        p.to = (3, 12, 3);
        assert!(p.nudge(Face::XMax, 2));
        assert_eq!(p.normalized(), ((0, 10, 0), (5, 12, 3)));
        assert!(p.nudge(Face::XMin, -4));
        assert_eq!(p.normalized().0 .0, -4);
        // the low face stops one block short of the high face
        assert!(p.nudge(Face::XMin, 100));
        assert_eq!(p.size().0, 1);
        assert!(!p.nudge(Face::XMin, 5), "already at the high face");
        // y stays 0..=255
        assert!(p.nudge(Face::YMin, -50));
        assert_eq!(p.normalized().0 .1, 0);
        assert!(p.nudge(Face::YMax, 1000));
        assert_eq!(p.normalized().1 .1, 255);
        assert!(!p.nudge(Face::ZMax, 0));
        // moving a high face down past the low one stops at it
        assert!(p.nudge(Face::ZMax, -100));
        assert_eq!(p.size().2, 1);
        assert_eq!(p.stage, Stage::Adjust);
    }

    #[test]
    fn typing_the_fields_makes_the_box_real() {
        let mut p = pick();
        p.from = (1, 2, 3);
        p.set_manual();
        assert!(p.defined());
        assert_eq!(p.stage, Stage::Adjust);
    }

    #[test]
    fn a_matrix_times_its_inverse_is_the_identity() {
        let cam = Camera::framing(CamMode::Orbit, 96.0);
        let m = cam.mvp(1.4);
        let inv = invert(&m).expect("invertible");
        let id = crate::camera::mul(&m, &inv);
        for r in 0..4 {
            for c in 0..4 {
                let want = if r == c { 1.0 } else { 0.0 };
                assert!((id[c * 4 + r] - want).abs() < 1e-3, "{r},{c}: {}", id[c * 4 + r]);
            }
        }
        assert!(invert(&[0.0; 16]).is_none());
    }

    #[test]
    fn the_ray_through_the_middle_of_the_picture_runs_through_the_target() {
        for mode in [CamMode::Orbit, CamMode::Iso] {
            let cam = Camera::framing(mode, 96.0);
            let inv = invert(&cam.mvp(1.0)).unwrap();
            let (o, d) = screen_ray(&inv, (0.0, 0.0));
            // the closest approach of the ray to the target
            let t = [cam.target[0] - o[0], cam.target[1] - o[1], cam.target[2] - o[2]];
            let along = t[0] * d[0] + t[1] * d[1] + t[2] * d[2];
            let miss = [t[0] - d[0] * along, t[1] - d[1] * along, t[2] - d[2] * along];
            let dist = (miss[0] * miss[0] + miss[1] * miss[1] + miss[2] * miss[2]).sqrt();
            assert!(dist < 0.5, "{mode:?}: the ray passes {dist} from the target");
            assert!(along > 0.0);
        }
    }

    #[test]
    fn a_ray_from_above_hits_the_top_of_the_ground_and_one_from_the_side_its_wall() {
        // ground: everything below row 64 is solid in a 32 x 128 x 32 area
        let solid = |_x: i32, y: i32, _z: i32| y < 64;
        let (lo, hi) = ([0.0, 0.0, 0.0], [32.0, 128.0, 32.0]);
        let h = raycast([10.5, 120.0, 20.5], [0.0, -1.0, 0.0], lo, hi, &solid).unwrap();
        assert_eq!((h.block, h.normal), ((10, 63, 20), [0, 1, 0]));
        // a slanted ray from far outside the box (the isometric camera is 1500 blocks away) still finds the ground
        let d = {
            let v = [0.3f32, -0.6, 0.2];
            let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            [v[0] / l, v[1] / l, v[2] / l]
        };
        let target = [16.0, 63.5, 16.0];
        let o = [target[0] - d[0] * 1500.0, target[1] - d[1] * 1500.0, target[2] - d[2] * 1500.0];
        let h = raycast(o, d, lo, hi, &solid).unwrap();
        assert_eq!(h.normal, [0, 1, 0]);
        assert_eq!(h.block.1, 63);
        // a wall: a column of stone at x = 20 seen from the west
        let wall = |x: i32, y: i32, _z: i32| x == 20 && y < 100;
        let h = raycast([2.5, 50.5, 5.5], [1.0, 0.0, 0.0], lo, hi, &wall).unwrap();
        assert_eq!((h.block, h.normal), ((20, 50, 5), [-1, 0, 0]));
        // nothing in the way, or pointing away
        assert!(raycast([2.5, 50.5, 5.5], [-1.0, 0.0, 0.0], lo, hi, &wall).is_none());
        assert!(raycast([10.5, 120.0, 20.5], [0.0, 1.0, 0.0], lo, hi, &solid).is_none());
        // a ray that misses the box altogether
        assert!(raycast([100.0, 120.0, 100.0], [0.0, -1.0, 0.0], lo, hi, &solid).is_none());
        // starting inside a solid block reports that block with no face
        let h = raycast([5.5, 10.5, 5.5], [0.0, 1.0, 0.0], lo, hi, &solid).unwrap();
        assert_eq!((h.block, h.normal), ((5, 10, 5), [0, 0, 0]));
    }

    #[test]
    fn the_ray_reads_negative_coordinates_right() {
        // the cell of -5.5 is -6 (floor, not truncation)
        let solid = |_x: i32, y: i32, _z: i32| y < 64;
        let h = raycast([-5.5, 100.0, -7.5], [0.0, -1.0, 0.0], [-10.0, 0.0, -10.0], [10.0, 128.0, 10.0], &solid).expect("hits the ground");
        assert_eq!((h.block, h.normal), ((-6, 63, -8), [0, 1, 0]));
        // and a slanted ray crossing zero
        let h = raycast([-3.5, 70.5, -3.5], [1.0, -0.5, 1.0], [-10.0, 0.0, -10.0], [10.0, 128.0, 10.0], &solid).expect("hits the ground");
        assert_eq!(h.block.1, 63);
        assert!(h.block.0 >= -3 && h.block.2 >= -3);
    }

    #[test]
    fn a_click_picks_the_block_it_points_at_through_the_camera() {
        // the camera of the 3D view over a flat world: the ray of the middle pixel lands on the ground near the target
        let mut cam = Camera::framing(CamMode::Orbit, 64.0);
        cam.target = [32.0, 63.0, 32.0];
        cam.dist = 80.0;
        let inv = invert(&cam.mvp(1.5)).unwrap();
        let (o, d) = screen_ray(&inv, (0.0, 0.0));
        let h = raycast(o, d, [0.0, 0.0, 0.0], [64.0, 128.0, 64.0], &|_, y, _| y < 64).expect("hits the ground");
        assert_eq!(h.block.1, 63);
        assert!((h.block.0 - 32).abs() <= 2 && (h.block.2 - 32).abs() <= 2, "{:?}", h.block);
    }

    #[test]
    fn the_box_in_render_space_includes_its_last_blocks_and_follows_the_anchor_and_the_deep_bias() {
        let (lo, hi) = render_box((16, 60, -32), (17, 61, -30), (16, -48), 0);
        assert_eq!((lo, hi), ([0.0, 60.0, 16.0], [2.0, 62.0, 19.0]));
        let (lo, hi) = render_box((16, 0, -32), (16, 0, -32), (0, -48), 128);
        assert_eq!((lo, hi), ([16.0, 128.0, 16.0], [17.0, 129.0, 17.0]));
        assert_eq!(face_centre([0.0, 0.0, 0.0], [4.0, 6.0, 8.0], Face::YMax), [2.0, 6.0, 4.0]);
        assert_eq!(face_centre([0.0, 0.0, 0.0], [4.0, 6.0, 8.0], Face::ZMin), [2.0, 3.0, 0.0]);
    }

    #[test]
    fn a_segment_behind_the_camera_is_cut_at_the_near_plane() {
        let a = [0.0, 0.0, 0.0, 2.0];
        let b = [4.0, 0.0, 0.0, -2.0];
        let (ca, cb) = clip_segment(a, b).unwrap();
        assert_eq!(ca, a);
        assert!((cb[3] - 0.02).abs() < 1e-6 && cb[0] > 0.0 && cb[0] < 4.0);
        assert!(clip_segment([0.0, 0.0, 0.0, -1.0], [1.0, 0.0, 0.0, -2.0]).is_none());
        assert_eq!(clip_segment(a, [1.0, 1.0, 0.0, 3.0]), Some((a, [1.0, 1.0, 0.0, 3.0])));
    }

    #[test]
    fn dragging_a_handle_along_its_edge_moves_the_face_by_the_blocks_the_pointer_covered() {
        // one block is 20 pixels to the right on screen
        assert!((drag_to_blocks([20.0, 0.0], [60.0, 5.0]) - 3.0).abs() < 1e-6);
        assert!((drag_to_blocks([20.0, 0.0], [-10.0, 0.0]) + 0.5).abs() < 1e-6);
        // an axis pointing at the camera cannot be dragged
        assert_eq!(drag_to_blocks([0.0, 0.0], [10.0, 10.0]), 0.0);
        // fractions add up over frames
        let mut p = pick();
        p.from = (0, 10, 0);
        p.to = (3, 12, 3);
        let mut acc = 0.0;
        for _ in 0..5 {
            acc += drag_to_blocks([20.0, 0.0], [10.0, 0.0]);
            let whole = acc.trunc() as i32;
            if whole != 0 {
                acc -= whole as f32;
                p.nudge(Face::XMax, whole);
            }
        }
        assert_eq!(p.normalized().1 .0, 3 + 2);
    }

    #[test]
    fn the_overlay_draws_headless_in_every_stage() {
        let ctx = egui::Context::default();
        let mut p = pick();
        p.open = true;
        p.picking = true;
        let cam = Camera::framing(CamMode::Orbit, 64.0);
        let solid = |_: i32, y: i32, _: i32| y < 64;
        for stage in 0..3 {
            match stage {
                1 => p.click((10, 63, 10)),
                2 => p.click((14, 66, 12)),
                _ => {}
            }
            crate::ui_pages::test_frame(&ctx, |ui| {
                let rect = ui.available_rect_before_wrap();
                let f = Frame { rect, mvp: cam.mvp(rect.width().max(1.0) / rect.height().max(1.0)), anchor: (0, 0), bias: 0, lo: [0.0; 3], hi: [64.0, 128.0, 64.0], solid: &solid };
                draw(&ui.painter_at(rect), &p, &f, Some((12, 63, 11)));
            });
        }
        assert_eq!(p.stage, Stage::Adjust);
    }
}
