//! TAAU (AA-2), offscreen, validation layer on (0 errors, 0 warnings, leaks at destruction included). Needs a Vulkan device: on the VM that is
//! Mesa lavapipe. Skipping works as in `tests/aa.rs`.
//!
//! The world is drawn with a jittered projection between `Emu::world_begin(percent, AaMode::Taau)` and `Emu::world_end`, the frame's camera is
//! told with `Emu::taau_camera`. The pictures are small (128 x 96) flat-coloured triangles at different depths on black.

#![cfg(feature = "gl-stub")]

use std::sync::{Arc, Mutex};

use render_gl::gl::{self, GlApi};
use render_vk::emu::taau::{self, CameraFrame, TaauFrame};
use render_vk::emu::world_target::Upscaler;
use render_vk::emu::{Emu, EmuOptions};
use render_vk::instance::Counters;
use render_vk::post::AaMode;
use render_vk::{PresentWant, Renderer, RendererOptions, VkError};

const W: u32 = 128;
const H: u32 = 96;

fn vulkan_required() -> bool {
    std::env::var("MC_VK_REQUIRE").is_ok_and(|v| v == "1")
        || ["/usr/share/vulkan/icd.d/lvp_icd.json", "/etc/vulkan/icd.d/lvp_icd.json"].iter().any(|p| std::path::Path::new(p).exists())
}

struct Rig {
    r: Arc<Mutex<Renderer>>,
    emu: Arc<Emu>,
    counters: Arc<Counters>,
}

fn perspective(fov_deg: f32, aspect: f32, n: f32, f: f32) -> [f32; 16] {
    let t = 1.0 / (fov_deg.to_radians() / 2.0).tan();
    let mut m = [0f32; 16];
    m[0] = t / aspect;
    m[5] = t;
    m[10] = (f + n) / (n - f);
    m[11] = -1.0;
    m[14] = 2.0 * f * n / (n - f);
    m
}

/// A rotation about the y axis (column-major).
fn rot_y(deg: f32) -> [f32; 16] {
    let (s, c) = deg.to_radians().sin_cos();
    let mut m = [0f32; 16];
    m[0] = c;
    m[2] = -s;
    m[5] = 1.0;
    m[8] = s;
    m[10] = c;
    m[15] = 1.0;
    m
}

impl Rig {
    fn new() -> Option<Rig> {
        // (MC_TEST_NO_VALIDATION=1: a machine without the layer, to look at the numbers; the VM runs with it)
        let opts = RendererOptions { validation: std::env::var_os("MC_TEST_NO_VALIDATION").is_none(), gpu_timer: false, want: PresentWant::Vsync, hdr: false };
        let mut r = match Renderer::new_offscreen(W, H, &opts) {
            Ok(r) => r,
            Err(e @ (VkError::Load(_) | VkError::NoDevice | VkError::ValidationUnavailable(_) | VkError::Unsupported(_))) => {
                assert!(!vulkan_required(), "Vulkan is required here but unusable: {e}");
                eprintln!("SKIPPED: {e}");
                return None;
            }
            Err(e) => panic!("renderer: {e}"),
        };
        let counters = r.device().instance().counters();
        let terrain = Arc::new(render_vk::terrain::Terrain::new(r.device().clone()).expect("terrain"));
        r.set_world_pass(terrain);
        let r = Arc::new(Mutex::new(r));
        let emu = Arc::new(Emu::with_options(&r, EmuOptions::default()).expect("the emulator"));
        r.lock().unwrap().set_client(emu.clone());
        Some(Rig { r, emu, counters })
    }

    fn finish(self) {
        let Rig { r, emu, counters } = self;
        drop(r);
        drop(emu);
        assert_eq!((counters.errors(), counters.warnings()), (0, 0), "{:?}", counters.messages());
    }

    fn read(&self) -> Vec<u8> {
        let mut buf = vec![0u8; (W * H * 4) as usize];
        unsafe {
            self.emu.PixelStorei(gl::PACK_ALIGNMENT, 1);
            self.emu.ReadPixels(0, 0, W as i32, H as i32, gl::RGBA, gl::UNSIGNED_BYTE, buf.as_mut_ptr() as *mut _);
        }
        buf
    }

    /// The camera and the scene: a red triangle 6 blocks away, a green one behind it, a blue one farther, seen through a 70 degree projection
    /// moved by `ndc` and a view turned by `yaw` degrees.
    fn scene(&self, ndc: [f32; 2], yaw: f32) {
        self.scene_dx(ndc, yaw, 0.0);
    }

    /// [`Rig::scene`] with the red triangle moved by `dx` blocks to the right.
    fn scene_dx(&self, ndc: [f32; 2], yaw: f32, dx: f32) {
        let e = &self.emu;
        let proj = perspective(70.0, W as f32 / H as f32, 0.05, 256.0);
        let mv = rot_y(yaw);
        let tri = |c: [f32; 3], z: f32, pts: [[f32; 2]; 3]| unsafe {
            e.Color4f(c[0], c[1], c[2], 1.0);
            e.Begin(gl::TRIANGLES);
            for p in pts {
                e.Vertex3f(p[0], p[1], z);
            }
            e.End();
        };
        unsafe {
            e.Viewport(0, 0, W as i32, H as i32);
            e.MatrixMode(gl::PROJECTION);
            e.LoadIdentity();
            e.Translatef(ndc[0], ndc[1], 0.0);
            e.MultMatrixf(proj.as_ptr());
            e.MatrixMode(gl::MODELVIEW);
            e.LoadIdentity();
            e.MultMatrixf(mv.as_ptr());
            e.ClearColor(0.0, 0.0, 0.0, 1.0);
            e.ClearDepth(1.0);
            e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
            e.Enable(gl::DEPTH_TEST);
            e.DepthFunc(gl::LEQUAL);
            e.Disable(gl::TEXTURE_2D);
            e.Disable(gl::CULL_FACE);
        }
        tri([1.0, 0.0, 0.0], -6.0, [[-3.0 + dx, -2.5], [1.5 + dx, -1.8], [-1.0 + dx, 2.2]]);
        tri([0.0, 1.0, 0.0], -9.0, [[-1.0, -3.0], [5.0, -2.0], [2.5, 3.5]]);
        tri([0.2, 0.4, 1.0], -14.0, [[-8.0, -4.0], [9.0, -4.5], [0.5, 6.0]]);
    }
}

fn camera(yaw: f32, jitter: [f32; 2], cut: bool) -> TaauFrame {
    TaauFrame {
        camera: CameraFrame { proj: perspective(70.0, W as f32 / H as f32, 0.05, 256.0), mv: rot_y(yaw), pos: [0.0; 3] },
        jitter,
        sharpness: 0.0,
        cut,
    }
}

/// A frame of the temporal upscaler at `percent` per cent: the jitter of frame `index`, the view turned by `yaw`; the renderer is told the camera
/// of `told_yaw`. The picture after the world.
fn taau_frame(rig: &Rig, percent: u32, index: u64, yaw: f32, told_yaw: f32) -> Vec<u8> {
    let size = render_vk::emu::world_target::world_extent((W, H), percent);
    let j = taau::jitter(index, percent);
    let ndc = taau::jitter_ndc(j, size);
    assert!(rig.r.lock().unwrap().begin_frame().expect("begin_frame"));
    rig.emu.world_begin(percent, AaMode::Taau);
    rig.scene(ndc, yaw);
    rig.emu.taau_camera(camera(told_yaw, j, false));
    rig.emu.world_end(Upscaler::Bilinear);
    let p = rig.read();
    rig.r.lock().unwrap().end_frame().expect("end_frame");
    p
}

/// A frame of the same scene without the temporal upscaler: at 100 % straight to the frame, below it through the world target and `up`.
fn plain_frame(rig: &Rig, percent: u32, yaw: f32, up: Upscaler) -> Vec<u8> {
    assert!(rig.r.lock().unwrap().begin_frame().expect("begin_frame"));
    rig.emu.world_begin(percent, AaMode::Off);
    rig.scene([0.0; 2], yaw);
    rig.emu.world_end(up);
    let p = rig.read();
    rig.r.lock().unwrap().end_frame().expect("end_frame");
    p
}

/// `MC_TEST_DUMP=<dir>`: writes a picture as raw RGBA (bottom row first) for a look with the eyes.
fn dump(name: &str, p: &[u8]) {
    if let Some(dir) = std::env::var_os("MC_TEST_DUMP") {
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(std::path::Path::new(&dir).join(format!("{name}.rgba")), p);
    }
}

fn px(p: &[u8], x: u32, y: u32) -> [u8; 4] {
    let i = (((H - 1 - y) * W + x) * 4) as usize;
    [p[i], p[i + 1], p[i + 2], p[i + 3]]
}

/// The mean absolute difference of the colour channels, in levels of 255.
fn mae(a: &[u8], b: &[u8]) -> f64 {
    assert_eq!(a.len(), b.len());
    let (mut sum, mut n) = (0u64, 0u64);
    for (pa, pb) in a.chunks(4).zip(b.chunks(4)) {
        for c in 0..3 {
            sum += u64::from(pa[c].abs_diff(pb[c]));
            n += 1;
        }
    }
    sum as f64 / n as f64
}

/// The root mean square difference of the colour channels, in levels of 255 (large errors count more: a staircase edge).
fn rmse(a: &[u8], b: &[u8]) -> f64 {
    let (mut sum, mut n) = (0f64, 0u64);
    for (pa, pb) in a.chunks(4).zip(b.chunks(4)) {
        for c in 0..3 {
            let d = f64::from(pa[c]) - f64::from(pb[c]);
            sum += d * d;
            n += 1;
        }
    }
    (sum / n as f64).sqrt()
}

/// Pixels that are neither the background nor a colour of the scene: the soft pixels of an anti-aliased edge (a blend of two colours).
fn soft_pixels(p: &[u8]) -> usize {
    let pure = [[0u8, 0, 0], [255, 0, 0], [0, 255, 0], [51, 102, 255]];
    p.chunks(4).filter(|q| !pure.iter().any(|c| (0..3).all(|k| q[k].abs_diff(c[k]) <= 6))).count()
}

#[test]
fn taau_a_still_camera_converges_to_smooth_edges_and_exact_flat_colours() {
    let Some(rig) = Rig::new() else { return };
    let plain = plain_frame(&rig, 100, 0.0, Upscaler::Nearest);
    assert_eq!(soft_pixels(&plain), 0, "the reference has hard edges");
    let mut last = Vec::new();
    for i in 0..24 {
        last = taau_frame(&rig, 100, i, 0.0, 0.0);
    }
    let soft = soft_pixels(&last);
    assert!(soft > 60, "only {soft} soft pixels along the edges after 24 frames");
    // flat areas are exact, and the background too
    for (x, y) in [(60, 60), (10, 60), (110, 20), (64, 5)] {
        let (a, b) = (px(&plain, x, y), px(&last, x, y));
        assert!((0..3).all(|k| a[k].abs_diff(b[k]) <= 2), "({x}, {y}): {a:?} vs {b:?}");
    }
    // the picture is stable: the next frames (other jitter phases) differ little
    let next = taau_frame(&rig, 100, 24, 0.0, 0.0);
    let flicker = mae(&last, &next);
    assert!(flicker < 1.5, "the converged picture changes by {flicker} levels a frame");
    // and it is close to the reference (the same scene, only the edges are smoothed)
    let off = mae(&plain, &last);
    assert!(off < 3.0, "{off} levels from the unfiltered picture");
    rig.finish();
}

#[test]
fn taau_at_half_scale_the_temporal_upscaler_is_closer_to_the_full_size_picture_than_bilinear() {
    let Some(rig) = Rig::new() else { return };
    // the best picture there is: the full size temporal result
    let mut truth = Vec::new();
    for i in 0..24 {
        truth = taau_frame(&rig, 100, i, 0.0, 0.0);
    }
    let bilinear = plain_frame(&rig, 50, 0.0, Upscaler::Bilinear);
    let mut half = Vec::new();
    for i in 0..48 {
        half = taau_frame(&rig, 50, i, 0.0, 0.0);
    }
    dump("half_truth", &truth);
    dump("half_bilinear", &bilinear);
    dump("half_taau", &half);
    let (b, t) = (rmse(&truth, &bilinear), rmse(&truth, &half));
    eprintln!("half scale: bilinear {b:.3} levels (rms) from the full size picture, TAAU {t:.3}; mean {:.3} / {:.3}", mae(&truth, &bilinear), mae(&truth, &half));
    // (a still picture does not flicker as the jitter moves)
    let next = taau_frame(&rig, 50, 48, 0.0, 0.0);
    let flicker = (mae(&half, &next), rmse(&half, &next));
    eprintln!("half scale: the next frame differs by {:.3} levels (rms {:.3})", flicker.0, flicker.1);
    assert!(t < b * 0.85, "TAAU {t} is not clearly closer than bilinear {b}");
    // the flat areas are right and the edges are anti-aliased
    for (x, y) in [(60, 60), (10, 60), (110, 20)] {
        let (a, c) = (px(&truth, x, y), px(&half, x, y));
        assert!((0..3).all(|k| a[k].abs_diff(c[k]) <= 3), "({x}, {y}): {a:?} vs {c:?}");
    }
    assert!(soft_pixels(&half) > 40);
    rig.finish();
}

#[test]
fn taau_a_panning_camera_with_its_motion_told_does_not_ghost_and_one_told_still_does() {
    let Some(rig) = Rig::new() else { return };
    // the converged picture at the end of the pan, seen standing still
    let end = 6.0;
    let mut still = Vec::new();
    for i in 0..32 {
        still = taau_frame(&rig, 100, i, end, end);
    }
    // the pan: 0.2 degrees a frame towards the same view, with the camera told right
    let mut told = Vec::new();
    let steps = 30;
    for i in 0..steps {
        let yaw = end - 0.2 * (steps - 1 - i) as f32;
        told = taau_frame(&rig, 100, 100 + i as u64, yaw, yaw);
    }
    // and with the camera told wrong: the history is shifted as if the view had not moved
    let mut wrong = Vec::new();
    for i in 0..steps {
        let yaw = end - 0.2 * (steps - 1 - i) as f32;
        wrong = taau_frame(&rig, 100, 200 + i as u64, yaw, end);
    }
    let (good, bad) = (mae(&still, &told), mae(&still, &wrong));
    eprintln!("pan: reprojected {good:.3} levels from the still picture, not reprojected {bad:.3}");
    assert!(good < 2.5, "the panned picture is {good} levels from the still one");
    assert!(bad > good * 1.5, "a wrong camera ({bad}) is not worse than the right one ({good})");
    rig.finish();
}

#[test]
fn taau_without_the_cameras_description_the_world_still_reaches_the_frame() {
    let Some(rig) = Rig::new() else { return };
    for percent in [100, 50] {
        assert!(rig.r.lock().unwrap().begin_frame().expect("begin_frame"));
        rig.emu.world_begin(percent, AaMode::Taau);
        rig.scene([0.0; 2], 0.0);
        rig.emu.world_end(Upscaler::Bilinear);
        let p = rig.read();
        rig.r.lock().unwrap().end_frame().expect("end_frame");
        assert!(px(&p, 40, 55)[0] > 200 || px(&p, 70, 40)[1] > 200, "{percent} %: the world is on the frame");
    }
    rig.finish();
}

#[test]
fn taau_the_gui_after_the_world_is_native_and_not_filtered() {
    let Some(rig) = Rig::new() else { return };
    let e = &rig.emu;
    for i in 0..6u64 {
        let j = taau::jitter(i, 50);
        let ndc = taau::jitter_ndc(j, render_vk::emu::world_target::world_extent((W, H), 50));
        assert!(rig.r.lock().unwrap().begin_frame().expect("begin_frame"));
        rig.emu.world_begin(50, AaMode::Taau);
        rig.scene(ndc, 0.0);
        rig.emu.taau_camera(camera(0.0, j, false));
        rig.emu.world_end(Upscaler::Bilinear);
        unsafe {
            e.MatrixMode(gl::PROJECTION);
            e.LoadIdentity();
            e.Ortho(0.0, f64::from(W), 0.0, f64::from(H), -10.0, 10.0);
            e.MatrixMode(gl::MODELVIEW);
            e.LoadIdentity();
            e.Disable(gl::DEPTH_TEST);
            e.Color4f(1.0, 1.0, 1.0, 1.0);
            e.Begin(gl::TRIANGLES);
            for p in [[100.0f32, 10.0], [120.0, 12.0], [104.0, 40.0]] {
                e.Vertex3f(p[0], p[1], 0.0);
            }
            e.End();
        }
        let p = rig.read();
        rig.r.lock().unwrap().end_frame().expect("end_frame");
        if i == 5 {
            // a hard-edged white triangle: every pixel is white or not white, no blend of the filter
            let pure = p.chunks(4).filter(|q| q[0] == 255 && q[1] == 255 && q[2] == 255).count();
            assert!(pure > 100, "the GUI triangle is there ({pure} white pixels)");
            for y in 10..40 {
                for x in 96..124 {
                    let q = px(&p, x, y);
                    if q[0] > 200 && q[1] > 200 && q[2] > 200 {
                        assert_eq!(q[..3], [255, 255, 255], "({x}, {y})");
                    }
                }
            }
        }
    }
    rig.finish();
}

#[test]
fn taau_a_mover_rectangle_takes_the_new_frame_and_the_rest_keeps_its_history() {
    let Some(rig) = Rig::new() else { return };
    // the history of a still camera (24 frames), then frames whose left half is a mover rectangle
    for i in 0..24 {
        taau_frame(&rig, 100, i, 0.0, 0.0);
    }
    let kept = taau_frame(&rig, 100, 24, 0.0, 0.0);
    let mut inside = Vec::new();
    for i in 25..30u64 {
        let j = taau::jitter(i, 100);
        let ndc = taau::jitter_ndc(j, (W, H));
        assert!(rig.r.lock().unwrap().begin_frame().expect("begin_frame"));
        rig.emu.world_begin(100, AaMode::Taau);
        rig.scene(ndc, 0.0);
        rig.emu.taau_camera(camera(0.0, j, false));
        rig.emu.taau_dynamic(vec![[0.0, 0.0, 0.5, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]]);
        rig.emu.world_end(Upscaler::Bilinear);
        inside = rig.read();
        rig.r.lock().unwrap().end_frame().expect("end_frame");
    }
    // flat colours stay exact in both halves; the right half (history) is as steady as before, the left one is the new frame alone
    for (x, y) in [(10, 60), (60, 60), (110, 20), (30, 5)] {
        let (a, b) = (px(&kept, x, y), px(&inside, x, y));
        assert!((0..3).all(|k| a[k].abs_diff(b[k]) <= 3), "({x}, {y}): {a:?} vs {b:?}");
    }
    let right: Vec<u8> = (0..H).flat_map(|y| (72..W).map(move |x| (x, y))).flat_map(|(x, y)| px(&kept, x, y)).collect();
    let right_now: Vec<u8> = (0..H).flat_map(|y| (72..W).map(move |x| (x, y))).flat_map(|(x, y)| px(&inside, x, y)).collect();
    assert!(mae(&right, &right_now) < 1.0, "the half with history changed by {}", mae(&right, &right_now));
    rig.finish();
}

/// The frames of a sequence in which the red triangle slides `step` blocks a frame to the right while the camera stands still (the camera's
/// description says so), at 50 %: `mover` is the entity's description (None: nothing is told about it). Returns the last picture, and the
/// last picture of the same scene drawn natively (no temporal upscaler, 100 %).
fn mover_sequence(rig: &Rig, first: u64, frames: u64, step: f32, mover: Option<render_vk::post::taau::Mover>) -> (Vec<u8>, Vec<u8>) {
    let percent = 50;
    let size = render_vk::emu::world_target::world_extent((W, H), percent);
    let mut last = Vec::new();
    let mut dx = 0.0;
    for i in 0..frames {
        let j = taau::jitter(first + i, percent);
        let ndc = taau::jitter_ndc(j, size);
        dx = step * i as f32;
        assert!(rig.r.lock().unwrap().begin_frame().expect("begin_frame"));
        rig.emu.world_begin(percent, AaMode::Taau);
        rig.scene_dx(ndc, 0.0, dx);
        rig.emu.taau_camera(camera(0.0, j, i == 0));
        if let Some(m) = mover {
            rig.emu.taau_dynamic(vec![m]);
        }
        rig.emu.world_end(Upscaler::Bilinear);
        last = rig.read();
        rig.r.lock().unwrap().end_frame().expect("end_frame");
    }
    assert!(rig.r.lock().unwrap().begin_frame().expect("begin_frame"));
    rig.emu.world_begin(100, AaMode::Off);
    rig.scene_dx([0.0; 2], 0.0, dx);
    rig.emu.world_end(Upscaler::Bilinear);
    let native = rig.read();
    rig.r.lock().unwrap().end_frame().expect("end_frame");
    (last, native)
}

#[test]
fn taau_a_mover_with_its_motion_told_keeps_its_history_a_ghost_without_and_a_rejected_one_is_soft() {
    let Some(rig) = Rig::new() else { return };
    let step = 0.04;
    // the red triangle's pixels: the target depth of an eye depth of 6 blocks (reverse-Z: (1 - ndc z) / 2), the motion of one step in the clip space
    let p = perspective(70.0, W as f32 / H as f32, 0.05, 256.0);
    let ndc_z = (f64::from(p[10]) * -6.0 + f64::from(p[14])) / 6.0;
    let n = ((1.0 - ndc_z) / 2.0) as f32;
    let known: render_vk::post::taau::Mover = [0.0, 0.0, 1.0, 1.0, p[0] * step / 6.0, 0.0, 0.0, 0.0, n * 0.99, n * 1.01, 1.0, 0.0];
    let rejected: render_vk::post::taau::Mover = [0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let (ghost, native) = mover_sequence(&rig, 0, 40, step, None);
    let (told, _) = mover_sequence(&rig, 100, 40, step, Some(known));
    let (reject, _) = mover_sequence(&rig, 200, 40, step, Some(rejected));
    dump("mover_native", &native);
    dump("mover_ghost", &ghost);
    dump("mover_told", &told);
    dump("mover_rejected", &reject);
    let (g, t, r) = (rmse(&ghost, &native), rmse(&told, &native), rmse(&reject, &native));
    eprintln!("mover: rms from the native picture: no information {g:.3}, motion told {t:.3}, history rejected {r:.3}");
    assert!(t < r * 0.95, "the told motion ({t}) is not closer to the native picture than the rejected history ({r})");
    assert!(t < g * 0.85, "the told motion ({t}) is not closer than no information ({g})");
    rig.finish();
}
