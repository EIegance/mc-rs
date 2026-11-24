//! TAAU, the client's side (AA-2; **not vanilla**, Rust-only, Vulkan renderer, off by default): the `taau` value of the `upscaler` option.
//!
//! The renderer (`render_vk::emu::taau`, `render_vk::post::taau`) draws the world into the render-scale target with a jittered projection and
//! rebuilds the output from the frames before. This module is what the game needs for it:
//! - [`begin_frame`] / [`end_frame`] bracket the frame's world: they pick the jitter (a Halton sequence over the frames) that
//!   `Game::render_world` puts into the projection ([`jitter_ndc`]; [`project`] for the passes that take the projection as a value);
//! - [`camera`] tells the renderer the frame's camera once it is set up (the projection without the jitter, the model-view, the position)
//!   and whether the view changed in a way no motion explains (another dimension, the F5 view);
//! - the hand is drawn after the world, at the window's size and without a jitter (`Game::render_deferred_hand`): it moves with the camera, so
//!   the camera's motion vectors would smear it.
//!
//! Off (any other upscaler, or the OpenGL renderer) none of this runs and the frame is the frame of before the option existed.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

/// What the world of this frame is drawn with.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Frame {
    /// The jitter, in pixels of the world target.
    jitter: [f32; 2],
    /// The same in clip space.
    ndc: [f32; 2],
    /// The frame's position in the jitter sequence (the LOD's level crossfade moves its dither with it).
    index: u64,
}

/// A camera: projection, model-view, position.
type CameraState = ([f32; 16], [f32; 16], (f64, f64, f64));

/// The interpolated positions of the entities by id: the frame before's and this frame's.
type SeenPositions = (HashMap<u64, (f64, f64, f64)>, HashMap<u64, (f64, f64, f64)>);

/// Counts the TAAU frames (the position in the jitter sequence).
static FRAMES: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static FRAME: Cell<Option<Frame>> = const { Cell::new(None) };
    /// The view (dimension, perspective) of the last frame that told the renderer its camera.
    static VIEW: Cell<Option<(i32, i32)>> = const { Cell::new(None) };
    /// The frame's camera (projection without the jitter, model-view, position), for the rectangles of the entities.
    static CAMERA: Cell<Option<CameraState>> = const { Cell::new(None) };
    /// The camera of the frame before (what the history was drawn with): the entities' motion is in its clip space.
    static PREV_CAMERA: Cell<Option<([f32; 16], [f32; 16])>> = const { Cell::new(None) };
    /// The movers of the entities drawn this frame (`render_vk::post::taau::Mover`).
    static MOVERS: RefCell<Vec<[f32; 12]>> = const { RefCell::new(Vec::new()) };
    /// Where each entity drawn in the frame before was (its interpolated position), by id, and where the entities drawn in this one are.
    static SEEN: RefCell<SeenPositions> = RefCell::new((HashMap::new(), HashMap::new()));
}

/// Blocks added round an entity's box for the range of depth its pixels have: models stick out of their hit boxes (arms, held items, wings).
const DEPTH_MARGIN: f64 = 0.15;

/// An entity farther than this many blocks from where it was in the frame before (a teleport) has no motion vector.
const MAX_STEP: f64 = 4.0;

/// Blocks added round an entity's box: models stick out of their hit boxes (arms, held items, wings), and the draw lags the box by a frame.
const BOX_MARGIN: f64 = 0.6;

/// The screen rectangle (uv: x0, y0, x1, y1, y down) of the world box `min`..`max` seen from a camera at `cam` with `proj` and `model_view`;
/// None when it is off the screen. A box that reaches the near plane covers the whole screen (the projection of its corners is not a box then).
pub fn project_box(proj: &[f32; 16], model_view: &[f32; 16], cam: (f64, f64, f64), min: [f64; 3], max: [f64; 3]) -> Option<[f32; 4]> {
    let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
    for corner in 0..8 {
        let p = [
            if corner & 1 == 0 { min[0] } else { max[0] } - cam.0,
            if corner & 2 == 0 { min[1] } else { max[1] } - cam.1,
            if corner & 4 == 0 { min[2] } else { max[2] } - cam.2,
        ];
        // eye = MV * p, clip = P * eye (column-major)
        let eye: [f64; 4] = std::array::from_fn(|r| (0..3).map(|c| f64::from(model_view[c * 4 + r]) * p[c]).sum::<f64>() + f64::from(model_view[12 + r]));
        let clip: [f64; 4] = std::array::from_fn(|r| (0..4).map(|c| f64::from(proj[c * 4 + r]) * eye[c]).sum());
        if clip[3] < 0.05 {
            return Some([0.0, 0.0, 1.0, 1.0]);
        }
        let (x, y) = (clip[0] / clip[3], clip[1] / clip[3]);
        lo = [lo[0].min(x), lo[1].min(y)];
        hi = [hi[0].max(x), hi[1].max(y)];
    }
    // GL clip space (y up) to uv (y down)
    let (x0, x1) = (((lo[0] + 1.0) / 2.0).clamp(0.0, 1.0), ((hi[0] + 1.0) / 2.0).clamp(0.0, 1.0));
    let (y0, y1) = (((1.0 - hi[1]) / 2.0).clamp(0.0, 1.0), ((1.0 - lo[1]) / 2.0).clamp(0.0, 1.0));
    if hi[0] < -1.0 || lo[0] > 1.0 || hi[1] < -1.0 || lo[1] > 1.0 {
        return None;
    }
    Some([x0 as f32, y0 as f32, x1 as f32, y1 as f32])
}

/// The vector a world displacement `delta` of a point whose clip `w` is `w` in the frame now is, in the clip space of the camera `proj`,
/// `model_view` (the one of the frame before): where a point of an entity was is where it is now seen by that camera, minus this. The resolve
/// pass reprojects a pixel's NDC position (a clip position over its `w`), so the vector is over `w` too.
pub fn motion_vector(proj: &[f32; 16], model_view: &[f32; 16], delta: [f64; 3], w: f64) -> [f32; 4] {
    // (the model-view's rotation: a displacement has no translation)
    let eye: [f64; 3] = std::array::from_fn(|r| (0..3).map(|c| f64::from(model_view[c * 4 + r]) * delta[c]).sum());
    std::array::from_fn(|r| ((0..3).map(|c| f64::from(proj[c * 4 + r]) * eye[c]).sum::<f64>() / w) as f32)
}

/// The clip `w` (the distance ahead of the camera) of the world point `p` for a camera at `cam`; the rotation's third row.
pub fn clip_w(model_view: &[f32; 16], cam: (f64, f64, f64), p: [f64; 3]) -> f64 {
    let d = [p[0] - cam.0, p[1] - cam.1, p[2] - cam.2];
    -((0..3).map(|c| f64::from(model_view[c * 4 + 2]) * d[c]).sum::<f64>() + f64::from(model_view[14]))
}

/// The range (low, high) of the values the world target's depth buffer has for the pixels of the box `min`..`max` (reverse-Z: `(1 - ndc z) / 2`,
/// larger is nearer); None when the box reaches the near plane.
pub fn depth_range(proj: &[f32; 16], model_view: &[f32; 16], cam: (f64, f64, f64), min: [f64; 3], max: [f64; 3]) -> Option<(f32, f32)> {
    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
    for corner in 0..8 {
        let p = [
            if corner & 1 == 0 { min[0] } else { max[0] } - cam.0,
            if corner & 2 == 0 { min[1] } else { max[1] } - cam.1,
            if corner & 4 == 0 { min[2] } else { max[2] } - cam.2,
        ];
        let eye: [f64; 4] = std::array::from_fn(|r| (0..3).map(|c| f64::from(model_view[c * 4 + r]) * p[c]).sum::<f64>() + f64::from(model_view[12 + r]));
        let clip: [f64; 4] = std::array::from_fn(|r| (0..4).map(|c| f64::from(proj[c * 4 + r]) * eye[c]).sum());
        if clip[3] < 0.05 {
            return None;
        }
        let n = (1.0 - clip[2] / clip[3]) / 2.0;
        lo = lo.min(n);
        hi = hi.max(n);
    }
    Some((lo as f32, hi as f32))
}

/// An entity moves when its position of this tick is farther than this many blocks from the one of the last tick.
const MOVED: f64 = 1e-3;

/// An entity the frame draws and that moves: its box (at the interpolated position and at the positions of the last tick and this one, so the
/// trail is covered) is a rectangle where the pixels at the entity's depth reproject by its own motion since the frame before (its vector in
/// the previous camera's clip space, `motion_vector`), the others by the camera. An entity that was not drawn in the frame before (or jumped)
/// has no vector: the history is not used in its rectangle. One that stands still keeps its history (the variance clip handles the swing of
/// its limbs): a row of standing mobs would otherwise cost the picture round them. Only inside a TAAU frame.
pub fn note_entity(e: &mc_core::entity::Entity, partial: f32) {
    let Some((proj, mv, cam)) = CAMERA.with(|c| c.get()) else { return };
    let b = e.base();
    let here = crate::entity_render::position(e, partial);
    let before = SEEN.with(|s| {
        let mut s = s.borrow_mut();
        s.1.insert(b.id, here);
        s.0.get(&b.id).copied()
    });
    let (a, c) = (crate::entity_render::position(e, 0.0), crate::entity_render::position(e, 1.0));
    if (a.0 - c.0).abs() + (a.1 - c.1).abs() + (a.2 - c.2).abs() <= MOVED {
        return;
    }
    let (half, height) = (f64::from(b.width) / 2.0 + BOX_MARGIN, f64::from(b.height) + BOX_MARGIN);
    let (mut min, mut max) = ([f64::MAX; 3], [f64::MIN; 3]);
    for t in [partial, 0.0, 1.0] {
        let (x, y, z) = crate::entity_render::position(e, t);
        min = [min[0].min(x - half), min[1].min(y - BOX_MARGIN), min[2].min(z - half)];
        max = [max[0].max(x + half), max[1].max(y + height), max[2].max(z + half)];
    }
    let Some(r) = project_box(&proj, &mv, cam, min, max) else { return };
    let mut mover = [r[0], r[1], r[2], r[3], 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let known = before.zip(PREV_CAMERA.with(|c| c.get())).and_then(|(was, (pp, pm))| {
        let delta = [here.0 - was.0, here.1 - was.1, here.2 - was.2];
        if delta.iter().any(|d| d.abs() > MAX_STEP) {
            return None;
        }
        let (half, height) = (f64::from(b.width) / 2.0 + DEPTH_MARGIN, f64::from(b.height) + DEPTH_MARGIN);
        let range = depth_range(
            &proj,
            &mv,
            cam,
            [here.0 - half, here.1 - DEPTH_MARGIN, here.2 - half],
            [here.0 + half, here.1 + height, here.2 + half],
        )?;
        let w = clip_w(&mv, cam, [here.0, here.1 + f64::from(b.height) / 2.0, here.2]);
        (w > 0.05).then_some(())?;
        Some((motion_vector(&pp, &pm, delta, w), range))
    });
    if let Some((v, (lo, hi))) = known {
        mover[4..8].copy_from_slice(&v);
        mover[8] = lo;
        mover[9] = hi;
        mover[10] = 1.0;
    }
    MOVERS.with(|m| m.borrow_mut().push(mover));
}

/// A frame of the temporal upscaler starts: the world is `percent` per cent of a `display`-sized window.
pub fn begin_frame(display: (i32, i32), percent: u8) {
    let n = FRAMES.fetch_add(1, Ordering::Relaxed);
    let (jitter, ndc) = crate::vk_backend::taau_jitter(n, percent, display);
    FRAME.with(|f| f.set(Some(Frame { jitter, ndc, index: n })));
}

/// The frame's world is drawn.
pub fn end_frame() {
    FRAME.with(|f| f.set(None));
    if let Some((proj, mv, _)) = CAMERA.with(|c| c.take()) {
        PREV_CAMERA.with(|c| c.set(Some((proj, mv))));
    }
    SEEN.with(|s| {
        let mut s = s.borrow_mut();
        let now = std::mem::take(&mut s.1);
        s.0 = now;
    });
    let rects = MOVERS.with(|m| std::mem::take(&mut *m.borrow_mut()));
    crate::vk_backend::taau_dynamic(rects);
}

/// Whether a TAAU frame is being drawn.
pub fn active() -> bool {
    FRAME.with(|f| f.get().is_some())
}

/// The index of the TAAU frame being drawn (the position in the jitter sequence); None outside a TAAU frame. Read by the Vulkan terrain sink only (the LOD
/// level crossfade's dither offset).
#[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
pub fn frame_index() -> Option<u64> {
    FRAME.with(|f| f.get()).map(|f| f.index)
}

/// The jitter of the frame being drawn in clip space (x right, y up); None outside a TAAU frame.
pub fn jitter_ndc() -> Option<[f32; 2]> {
    FRAME.with(|f| f.get()).map(|f| f.ndc)
}

/// `proj` with the frame's jitter in it (`T * P`); as it is outside a TAAU frame.
pub fn project(proj: [f32; 16]) -> [f32; 16] {
    match jitter_ndc() {
        Some(ndc) => crate::vk_backend::taau_jitter_projection(&proj, ndc),
        None => proj,
    }
}

/// Whether the view `now` (dimension, perspective) is not the one of the frame before (`before`; None: the first frame), which no camera motion
/// explains: the history of the frame before shows another world, or the camera is somewhere else in it.
pub fn view_changed(before: Option<(i32, i32)>, now: (i32, i32)) -> bool {
    before != Some(now)
}

/// Tells the renderer the camera of the frame being drawn: `proj` without the jitter, `model_view`, the camera's position, and the view
/// (`dimension`, `perspective`) for the cut detection. `sharpness`: the strength in per cent.
pub fn camera(proj: [f32; 16], model_view: [f32; 16], pos: (f64, f64, f64), dimension: i32, perspective: i32, sharpness: u8) {
    let Some(frame) = FRAME.with(|f| f.get()) else { return };
    CAMERA.with(|c| c.set(Some((proj, model_view, pos))));
    let cut = VIEW.with(|v| {
        let cut = view_changed(v.get(), (dimension, perspective));
        v.set(Some((dimension, perspective)));
        cut
    });
    crate::vk_backend::taau_camera(proj, model_view, [pos.0, pos.1, pos.2], frame.jitter, sharpness, cut);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_has_a_jitter_only_between_begin_and_end() {
        end_frame();
        assert!(!active() && jitter_ndc().is_none());
        let p: [f32; 16] = std::array::from_fn(|i| i as f32);
        assert_eq!(project(p), p, "outside a TAAU frame the projection is untouched");
        begin_frame((1920, 1080), 50);
        assert!(active() && jitter_ndc().is_some());
        end_frame();
        assert!(!active() && jitter_ndc().is_none());
    }

    fn perspective(fov_deg: f64, aspect: f64) -> [f32; 16] {
        let f = 1.0 / (fov_deg.to_radians() / 2.0).tan();
        let (n, far) = (0.05, 256.0);
        let mut m = [0f64; 16];
        m[0] = f / aspect;
        m[5] = f;
        m[10] = (far + n) / (n - far);
        m[11] = -1.0;
        m[14] = 2.0 * far * n / (n - far);
        m.map(|v| v as f32)
    }

    const IDENTITY: [f32; 16] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];

    #[test]
    fn a_box_ahead_is_a_rectangle_round_the_middle_of_the_screen() {
        let p = perspective(70.0, 16.0 / 9.0);
        let r = project_box(&p, &IDENTITY, (0.0, 0.0, 0.0), [-1.0, -1.0, -11.0], [1.0, 1.0, -9.0]).unwrap();
        assert!(r[0] < 0.5 && r[2] > 0.5 && r[1] < 0.5 && r[3] > 0.5, "{r:?}");
        // the rectangle is smaller than the screen and symmetric
        assert!(r[2] - r[0] < 0.3 && ((r[0] + r[2]) / 2.0 - 0.5).abs() < 1e-5 && ((r[1] + r[3]) / 2.0 - 0.5).abs() < 1e-5, "{r:?}");
        // above the camera's axis the box is in the upper half of the picture (y is down in uv)
        let up = project_box(&p, &IDENTITY, (0.0, 0.0, 0.0), [-1.0, 3.0, -11.0], [1.0, 5.0, -9.0]).unwrap();
        assert!(up[3] < 0.5, "{up:?}");
        // the same box seen from a camera that moved right is to the left
        let moved = project_box(&p, &IDENTITY, (3.0, 0.0, 0.0), [-1.0, -1.0, -11.0], [1.0, 1.0, -9.0]).unwrap();
        assert!(moved[2] < r[0], "{moved:?} {r:?}");
    }

    #[test]
    fn a_box_behind_is_nothing_and_one_through_the_near_plane_is_the_whole_screen() {
        let p = perspective(70.0, 16.0 / 9.0);
        // (behind the camera: w < 0.05 for every corner: the whole screen is the safe answer for a box that touches the near plane; the box
        // wholly behind has no rectangle only through the far side test)
        assert_eq!(project_box(&p, &IDENTITY, (0.0, 0.0, 0.0), [-1.0, -1.0, -1.0], [1.0, 1.0, 1.0]), Some([0.0, 0.0, 1.0, 1.0]));
        // far off to the side: off the screen
        assert_eq!(project_box(&p, &IDENTITY, (0.0, 0.0, 0.0), [100.0, -1.0, -11.0], [102.0, 1.0, -9.0]), None);
    }

    #[test]
    fn a_displacement_is_the_difference_of_the_clip_positions_it_makes() {
        let p = perspective(70.0, 16.0 / 9.0);
        // the camera turned a bit: the model-view's rotation is part of the vector
        let (s, c) = (0.2f32.sin(), 0.2f32.cos());
        let mut mv = IDENTITY;
        mv[0] = c;
        mv[2] = -s;
        mv[8] = s;
        mv[10] = c;
        let clip = |x: [f64; 3]| -> [f64; 4] {
            let eye: [f64; 4] = std::array::from_fn(|r| (0..3).map(|k| f64::from(mv[k * 4 + r]) * x[k]).sum::<f64>() + f64::from(mv[12 + r]));
            std::array::from_fn(|r| (0..4).map(|k| f64::from(p[k * 4 + r]) * eye[k]).sum())
        };
        let (x, d) = ([1.0, 0.5, -10.0], [0.3, 0.0, -0.2]);
        let (now, was) = (clip(x), clip([x[0] - d[0], x[1] - d[1], x[2] - d[2]]));
        let w = clip_w(&mv, (0.0, 0.0, 0.0), x);
        assert!((w - now[3]).abs() < 1e-5, "w {w} vs {}", now[3]);
        let v = motion_vector(&p, &mv, d, w);
        for k in 0..4 {
            assert!(((now[k] - was[k]) / w - f64::from(v[k])).abs() < 1e-5, "{k}: {now:?} {was:?} {v:?}");
        }
    }

    #[test]
    fn the_depth_range_of_a_box_is_larger_the_nearer_it_is_and_none_at_the_near_plane() {
        let p = perspective(70.0, 16.0 / 9.0);
        let near = depth_range(&p, &IDENTITY, (0.0, 0.0, 0.0), [-1.0, -1.0, -6.0], [1.0, 1.0, -4.0]).unwrap();
        let far = depth_range(&p, &IDENTITY, (0.0, 0.0, 0.0), [-1.0, -1.0, -31.0], [1.0, 1.0, -29.0]).unwrap();
        assert!(near.0 < near.1 && far.0 < far.1);
        assert!(far.1 < near.0, "{far:?} below {near:?}: the nearer box has the larger values");
        assert_eq!(depth_range(&p, &IDENTITY, (0.0, 0.0, 0.0), [-1.0, -1.0, -1.0], [1.0, 1.0, 1.0]), None);
    }

    #[test]
    fn another_dimension_or_view_is_a_cut_and_the_same_one_is_not() {
        assert!(view_changed(None, (0, 0)), "the first frame");
        assert!(!view_changed(Some((0, 0)), (0, 0)));
        assert!(view_changed(Some((0, 0)), (-1, 0)), "the Nether");
        assert!(view_changed(Some((0, 0)), (0, 1)), "F5");
    }

    #[test]
    fn the_jitter_moves_from_frame_to_frame_only_with_the_vulkan_renderer() {
        begin_frame((1920, 1080), 50);
        let a = FRAME.with(|f| f.get()).unwrap();
        end_frame();
        begin_frame((1920, 1080), 50);
        let b = FRAME.with(|f| f.get()).unwrap();
        end_frame();
        if cfg!(feature = "vulkan") {
            assert_ne!(a, b);
            // a half pixel at most, in clip space: 2 / 960 per pixel
            for v in [a, b] {
                assert!(v.ndc[0].abs() <= 1.0 / 960.0 + 1e-6 && v.ndc[1].abs() <= 1.0 / 540.0 + 1e-6, "{v:?}");
            }
        } else {
            assert_eq!((a.jitter, a.ndc), (b.jitter, b.ndc));
        }
    }
}
