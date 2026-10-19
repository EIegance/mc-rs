//! The fishing-line fix (client performance / Vulkan track, slice VK-R; **not vanilla**, an extension behind the `rod_fix` graphics key).
//!
//! 1.6.4 draws the line of a fishing bobber from an approximate place: in the first person view a fixed offset `(-0.5, 0.03, 0.8)` turned
//! by the thrower's angles and swing (it ignores the FOV, the aspect ratio, the view bobbing and where the hand really is), in the third
//! person view and for other players a fixed offset from the body at the body yaw (it ignores sneaking, riding and the arm's swing).
//! With `rod_fix` on the line leaves the rod's tip as it is drawn:
//!
//! - first person: the tip of the sprite is carried through the hand pass's matrices (`game/hand.rs`: `rod_hand_matrix`), then from the
//!   hand's projection into the world pass's (the same place on the screen and the same depth, whatever the two FOVs);
//! - third person and other players: `equipment_render::render_held` reads the model-view matrix at the item (the arm's transform).
//!
//! Both end as a point in the world pass's view space, kept as a camera-relative world point ([`set_tip`]) under the thrower's entity id.
//! The bobber's line is queued while the entities are drawn ([`queue_line`]) and drawn when the batch ends (`entity_render::end`), once
//! every model has said where its rod is. A thrower whose rod was not drawn (another item in hand, the model out of the view) keeps the
//! vanilla origin. With the key off nothing here runs.

use std::cell::RefCell;
use std::collections::HashMap;

/// A column-major 4x4 matrix as OpenGL keeps it (`M = M * T` for each call).
pub type Mat = [f64; 16];

pub const IDENTITY: Mat = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];

/// `M * B`.
pub fn mul(a: &Mat, b: &Mat) -> Mat {
    let mut r = [0f64; 16];
    for col in 0..4 {
        for row in 0..4 {
            r[col * 4 + row] = a[row] * b[col * 4] + a[4 + row] * b[col * 4 + 1] + a[8 + row] * b[col * 4 + 2] + a[12 + row] * b[col * 4 + 3];
        }
    }
    r
}

/// `glTranslatef(x, y, z)`.
pub fn translate(m: &Mat, x: f32, y: f32, z: f32) -> Mat {
    let mut r = *m;
    let (x, y, z) = (x as f64, y as f64, z as f64);
    for row in 0..4 {
        r[12 + row] += m[row] * x + m[4 + row] * y + m[8 + row] * z;
    }
    r
}

/// `glScalef(x, y, z)`.
pub fn scale(m: &Mat, x: f32, y: f32, z: f32) -> Mat {
    let mut r = *m;
    for (col, k) in [x as f64, y as f64, z as f64].into_iter().enumerate() {
        for row in 0..4 {
            r[col * 4 + row] *= k;
        }
    }
    r
}

/// `glRotatef(angle degrees, x, y, z)` (the axis normalised, as the drivers do).
pub fn rotate(m: &Mat, angle: f32, x: f32, y: f32, z: f32) -> Mat {
    let (x, y, z) = (x as f64, y as f64, z as f64);
    let len = (x * x + y * y + z * z).sqrt();
    let (x, y, z) = if len == 0.0 || len == 1.0 { (x, y, z) } else { (x / len, y / len, z / len) };
    let rad = angle as f64 * std::f64::consts::PI / 180.0;
    let (s, c) = (rad.sin(), rad.cos());
    let t = 1.0 - c;
    let r = [
        x * x * t + c,
        y * x * t + z * s,
        z * x * t - y * s,
        0.0,
        x * y * t - z * s,
        y * y * t + c,
        z * y * t + x * s,
        0.0,
        x * z * t + y * s,
        y * z * t - x * s,
        z * z * t + c,
        0.0,
        0.0,
        0.0,
        0.0,
        1.0,
    ];
    mul(m, &r)
}

/// `M * (p, 1)`.
pub fn point(m: &Mat, p: [f64; 3]) -> [f64; 3] {
    let mut out = [0f64; 3];
    for (row, o) in out.iter_mut().enumerate() {
        *o = m[row] * p[0] + m[4 + row] * p[1] + m[8 + row] * p[2] + m[12 + row];
    }
    out
}

/// The inverse of a matrix (Gauss-Jordan with partial pivoting); None when it is singular.
pub fn invert(m: &Mat) -> Option<Mat> {
    // (row-major work copy next to the identity)
    let mut a = [[0f64; 8]; 4];
    for r in 0..4 {
        for c in 0..4 {
            a[r][c] = m[c * 4 + r];
        }
        a[r][4 + r] = 1.0;
    }
    for col in 0..4 {
        let pivot = (col..4).max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))?;
        if a[pivot][col].abs() < 1e-12 {
            return None;
        }
        a.swap(col, pivot);
        let d = a[col][col];
        for v in a[col].iter_mut() {
            *v /= d;
        }
        let pivot_row = a[col];
        for (r, row) in a.iter_mut().enumerate() {
            let f = row[col];
            if r != col && f != 0.0 {
                for (v, p) in row.iter_mut().zip(pivot_row.iter()) {
                    *v -= f * p;
                }
            }
        }
    }
    let mut out = [0f64; 16];
    for r in 0..4 {
        for c in 0..4 {
            out[c * 4 + r] = a[r][4 + c];
        }
    }
    Some(out)
}

/// The fishing rod's item id; the stick (280) is what the third person model holds while a bobber is out (`PlayerRenderer.renderMore`).
pub const ROD: i32 = 346;
pub const STICK: i32 = 280;

/// The tip of a held rod or stick in the item sprite's own coordinates (`ItemInHandRenderer.render`'s extrusion: x and y in 0..1, x
/// mirrored, the picture half way through its 1/16 depth). The picture is 16 x 16 pixels with the item running up to the right: the rod
/// (`fishing_rod_cast` / `fishing_rod_uncast`) ends in row 1 and the stick in row 2, both in columns 13 and 14, so the axis ends on the
/// edge between them: pixel (14, 1.5) and (14, 2.5). Other items have no tip.
pub fn sprite_tip(item: i32) -> Option<[f64; 3]> {
    let row = match item {
        ROD => 1.5,
        STICK => 2.5,
        _ => return None,
    };
    Some([1.0 - 14.0 / 16.0, 1.0 - row / 16.0, -0.03125])
}

/// The tip of a held rod or stick in the space `item_in_hand` starts in: the sprite's own transform of `ItemInHandRenderer.render`
/// (`translate(-0.0, -0.3, 0)`, scale 1.5, `rotate(50, y)`, `rotate(335, z)`, `translate(-0.9375, -0.0625, 0)`) applied to
/// [`sprite_tip`]. None for any other item.
pub fn item_tip(item: i32) -> Option<[f64; 3]> {
    let m = translate(&IDENTITY, -0.0, -0.3, 0.0);
    let m = scale(&m, 1.5, 1.5, 1.5);
    let m = rotate(&m, 50.0, 0.0, 1.0, 0.0);
    let m = rotate(&m, 335.0, 0.0, 0.0, 1.0);
    let m = translate(&m, -0.9375, -0.0625, 0.0);
    Some(point(&m, sprite_tip(item)?))
}

/// A point of the hand pass's view space in the world pass's view space: the same place on the screen and the same depth. The two
/// passes' projections differ only by their FOV (`GameRenderer.getFov(tickDelta, false)` for the hand, with the options and the speed for
/// the world): a view-space point `(x, y, z)` lands at `(x, y) * cot(fov / 2) / -z` (the aspect ratio is the same).
pub fn hand_to_world_view(p: [f64; 3], hand_fov: f32, world_fov: f32) -> [f64; 3] {
    let k = (world_fov as f64 * std::f64::consts::PI / 360.0).tan() / (hand_fov as f64 * std::f64::consts::PI / 360.0).tan();
    [p[0] * k, p[1] * k, p[2]]
}

/// A point or an offset.
pub type Xyz = (f64, f64, f64);

/// A queued line: who throws, where the bobber is (camera-relative) and the vanilla origin's offset from the bobber (the fallback).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub thrower: u64,
    pub d: (f64, f64, f64),
    pub vanilla: (f64, f64, f64),
}

#[derive(Default)]
struct State {
    /// The rod tips drawn this batch: entity id -> a camera-relative world point.
    tips: HashMap<u64, [f64; 3]>,
    lines: Vec<Line>,
    /// The entity whose model is being drawn (set by the entity renderer before it draws the item in the hand).
    holder: Option<u64>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// Whether the fix is on (the `rod_fix` graphics key).
pub fn enabled() -> bool {
    crate::gfx_options::rod_fix()
}

/// A new batch of entities: nothing queued.
pub fn begin() {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.lines.clear();
        s.holder = None;
    });
}

/// The batch is done: the queued lines as (the bobber's camera-relative place, the origin's offset from it) with the tips known now
/// (a thrower with no tip keeps the vanilla origin), and a clean slate.
pub fn take_lines() -> Vec<(Xyz, Xyz)> {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let lines = std::mem::take(&mut s.lines);
        let tips = std::mem::take(&mut s.tips);
        s.holder = None;
        lines.iter().map(|l| (l.d, offset(l, tips.get(&l.thrower)))).collect()
    })
}

/// A line's origin as an offset from its bobber: the tip's (rounded to `float` as vanilla rounds the difference), else the vanilla one.
/// (Vanilla measures from the bobber's place raised by 0.25 - `var33 = y + 0.25` - and adds the 0.25 back to every vertex.)
pub fn offset(l: &Line, tip: Option<&[f64; 3]>) -> (f64, f64, f64) {
    match tip {
        Some(t) => ((t[0] - l.d.0) as f32 as f64, (t[1] - (l.d.1 + 0.25)) as f32 as f64, (t[2] - l.d.2) as f32 as f64),
        None => l.vanilla,
    }
}

/// Queues the line of a bobber (drawn by [`take_lines`]'s caller at the end of the batch).
pub fn queue_line(thrower: u64, d: (f64, f64, f64), vanilla: (f64, f64, f64)) {
    STATE.with(|s| s.borrow_mut().lines.push(Line { thrower, d, vanilla }));
}

/// The entity whose model draws next.
pub fn set_holder(id: Option<u64>) {
    STATE.with(|s| s.borrow_mut().holder = id);
}

/// A point of the world pass's view space (the camera's model-view matrix applied) as a camera-relative world point; None when the
/// camera's matrix is not known or singular.
pub fn view_to_relative(eye: [f64; 3]) -> Option<[f64; 3]> {
    let (_, mv) = crate::cam_matrix::current()?;
    let inv = invert(&mv.map(|v| v as f64))?;
    Some(point(&inv, eye))
}

/// Records a rod's tip given as a point of the world pass's view space, for the entity with that id.
pub fn set_tip(id: u64, eye: [f64; 3]) {
    if let Some(rel) = view_to_relative(eye) {
        STATE.with(|s| s.borrow_mut().tips.insert(id, rel));
    }
}

/// `render_held`'s hook: the model-view matrix `modelview` is current at the item `item` (the arm's transform and the holder's pose);
/// the tip is the sprite's in that space. Does nothing when no model is being drawn for an entity or the item has no tip.
pub fn capture_model_tip(modelview: &[f32; 16], item: i32) {
    let Some(id) = STATE.with(|s| s.borrow().holder) else { return };
    let Some(tip) = item_tip(item) else { return };
    let mv: Mat = modelview.map(|v| v as f64);
    set_tip(id, point(&mv, tip));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: [f64; 3], b: [f64; 3], eps: f64) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() < eps)
    }

    #[test]
    fn the_sprite_tip_is_the_end_of_the_rod_or_the_stick() {
        // pixel column 14 of 16 is mirrored (x = 1 - 14 / 16), row 1.5 from the top is y = 1 - 1.5 / 16, the middle of the 1/16 depth
        assert_eq!(sprite_tip(ROD), Some([0.125, 0.90625, -0.03125]));
        // the stick's picture ends one row lower
        assert_eq!(sprite_tip(STICK), Some([0.125, 0.84375, -0.03125]));
        assert_eq!(sprite_tip(276), None);
        assert_eq!(item_tip(0), None);
    }

    #[test]
    fn the_item_transform_carries_the_tip_where_a_hand_calculation_puts_it() {
        // (-0.8125, 0.84375, -0.03125) after the last translate; rotate(335, z) = rotate(-25 degrees); rotate(50, y); scale 1.5; -0.3 up
        let t = item_tip(ROD).unwrap();
        let (c, s) = ((-25f64).to_radians().cos(), (-25f64).to_radians().sin());
        let (x, y, z) = (-0.8125, 0.84375, -0.03125);
        let (x, y) = (x * c - y * s, x * s + y * c);
        let (c, s) = (50f64.to_radians().cos(), 50f64.to_radians().sin());
        let (x, z) = (x * c + z * s, -x * s + z * c);
        let want = [x * 1.5, y * 1.5 - 0.3, z * 1.5];
        assert!(near(t, want, 1e-6), "{t:?} vs {want:?}");
        assert!(near(t, [-0.402, 1.362, 0.406], 2e-3), "{t:?}");
    }

    #[test]
    fn the_matrix_calls_compose_like_opengl() {
        // translate then rotate: p -> T * R * p
        let m = rotate(&translate(&IDENTITY, 1.0, 2.0, 3.0), 90.0, 0.0, 0.0, 1.0);
        assert!(near(point(&m, [1.0, 0.0, 0.0]), [1.0, 3.0, 3.0], 1e-9));
        // scale applies to what follows
        let m = translate(&scale(&IDENTITY, 2.0, 2.0, 2.0), 1.0, 0.0, 0.0);
        assert!(near(point(&m, [0.0, 0.0, 0.0]), [2.0, 0.0, 0.0], 1e-9));
        // a rotation about y by 90 degrees turns z into x
        assert!(near(point(&rotate(&IDENTITY, 90.0, 0.0, 1.0, 0.0), [0.0, 0.0, 1.0]), [1.0, 0.0, 0.0], 1e-9));
    }

    #[test]
    fn the_inverse_undoes_the_matrix() {
        let m = rotate(&translate(&rotate(&IDENTITY, 33.0, 1.0, 0.0, 0.0), 0.3, -1.2, 4.0), -71.0, 0.0, 1.0, 0.0);
        let inv = invert(&m).unwrap();
        let p = [0.7, -2.5, 3.1];
        assert!(near(point(&inv, point(&m, p)), p, 1e-9));
        assert!(invert(&scale(&IDENTITY, 0.0, 1.0, 1.0)).is_none());
    }

    #[test]
    fn the_hand_projection_maps_to_the_world_projection_keeping_screen_place_and_depth() {
        let p = [0.3, -0.2, -0.8];
        // the same FOV: nothing changes
        assert!(near(hand_to_world_view(p, 70.0, 70.0), p, 1e-12));
        // a narrower world FOV (zoomed in): the point is carried out to the side by the ratio of the cotangents, so it lands at the same
        // NDC with the narrower projection; its depth stays
        let (hand_fov, world_fov) = (70.0f32, 30.0f32);
        let w = hand_to_world_view(p, hand_fov, world_fov);
        assert_eq!(w[2], p[2]);
        let ndc = |q: [f64; 3], fov: f32| (q[0] / -q[2] / (fov as f64 / 2.0).to_radians().tan(), q[1] / -q[2] / (fov as f64 / 2.0).to_radians().tan());
        let (a, b) = (ndc(p, hand_fov), ndc(w, world_fov));
        assert!((a.0 - b.0).abs() < 1e-12 && (a.1 - b.1).abs() < 1e-12, "{a:?} {b:?}");
        // a wider world FOV pulls it in
        assert!(hand_to_world_view(p, 70.0, 110.0)[0] > p[0]);
    }

    #[test]
    fn a_line_without_a_tip_keeps_the_vanilla_origin_and_one_with_a_tip_is_rounded_like_a_float() {
        let l = Line { thrower: 3, d: (1.0, 2.0, 3.0), vanilla: (0.5, -0.25, 0.125) };
        assert_eq!(offset(&l, None), (0.5, -0.25, 0.125));
        let o = offset(&l, Some(&[1.1, 1.5, 3.0]));
        assert_eq!(o.0, (1.1f64 - 1.0) as f32 as f64);
        // (the bobber's y is raised by a quarter: 1.5 - (2.0 + 0.25))
        assert_eq!(o.1, -0.75);
        assert_eq!(o.2, 0.0);
    }

    #[test]
    fn a_model_reports_the_tip_of_its_rod_or_stick_and_nothing_else() {
        // (the world camera's matrix: the identity, so view space and the camera-relative world coincide)
        crate::cam_matrix::begin([0.0; 16]);
        crate::cam_matrix::end();
        assert_eq!(view_to_relative([1.0, 2.0, 3.0]), Some([1.0, 2.0, 3.0]));
        begin();
        STATE.with(|s| s.borrow_mut().tips.clear());
        let id32: [f32; 16] = IDENTITY.map(|v| v as f32);
        // no model being drawn: nothing
        capture_model_tip(&id32, ROD);
        assert!(STATE.with(|s| s.borrow().tips.is_empty()));
        set_holder(Some(5));
        // an item without a tip: nothing
        capture_model_tip(&id32, 276);
        assert!(STATE.with(|s| s.borrow().tips.is_empty()));
        // the rod and the stick: the tip of their sprite, at the model-view matrix's place (a translation of (0, 1, 0))
        let up: [f32; 16] = translate(&IDENTITY, 0.0, 1.0, 0.0).map(|v| v as f32);
        capture_model_tip(&up, ROD);
        let t = item_tip(ROD).unwrap();
        let got = STATE.with(|s| s.borrow().tips.get(&5).copied()).expect("a tip for entity 5");
        assert!(near(got, [t[0], t[1] + 1.0, t[2]], 1e-6), "{got:?}");
        capture_model_tip(&id32, STICK);
        assert!(near(STATE.with(|s| s.borrow().tips[&5]), item_tip(STICK).unwrap(), 1e-6));
        // beginning a batch forgets the holder
        begin();
        STATE.with(|s| s.borrow_mut().tips.clear());
        capture_model_tip(&id32, ROD);
        assert!(STATE.with(|s| s.borrow().tips.is_empty()));
    }

    #[test]
    fn lines_queue_and_tips_are_taken_once() {
        begin();
        STATE.with(|s| s.borrow_mut().tips.clear());
        queue_line(7, (0.0, 0.0, 0.0), (1.0, 1.0, 1.0));
        queue_line(8, (0.0, 0.0, 0.0), (2.0, 2.0, 2.0));
        STATE.with(|s| {
            s.borrow_mut().tips.insert(7, [0.5, 0.0, 0.0]);
        });
        let lines = take_lines();
        assert_eq!(lines, vec![((0.0, 0.0, 0.0), (0.5, -0.25, 0.0)), ((0.0, 0.0, 0.0), (2.0, 2.0, 2.0))]);
        assert!(take_lines().is_empty());
        assert!(STATE.with(|s| s.borrow().tips.is_empty()));
    }
}
