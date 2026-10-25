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

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};

/// What the world of this frame is drawn with.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Frame {
    /// The jitter, in pixels of the world target.
    jitter: [f32; 2],
    /// The same in clip space.
    ndc: [f32; 2],
}

/// Counts the TAAU frames (the position in the jitter sequence).
static FRAMES: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static FRAME: Cell<Option<Frame>> = const { Cell::new(None) };
    /// The view (dimension, perspective) of the last frame that told the renderer its camera.
    static VIEW: Cell<Option<(i32, i32)>> = const { Cell::new(None) };
}

/// A frame of the temporal upscaler starts: the world is `percent` per cent of a `display`-sized window.
pub fn begin_frame(display: (i32, i32), percent: u8) {
    let n = FRAMES.fetch_add(1, Ordering::Relaxed);
    let (jitter, ndc) = crate::vk_backend::taau_jitter(n, percent, display);
    FRAME.with(|f| f.set(Some(Frame { jitter, ndc })));
}

/// The frame's world is drawn.
pub fn end_frame() {
    FRAME.with(|f| f.set(None));
}

/// Whether a TAAU frame is being drawn.
pub fn active() -> bool {
    FRAME.with(|f| f.get().is_some())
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
            assert_eq!(a, b);
        }
    }
}
