//! The native particle pass on a device (VK12): synthetic frames with a known answer, read back from the replay target, with the Khronos
//! validation layer on (0 errors, 0 warnings, leaks at destruction included). The look gate against OpenGL's pictures is
//! `examples/part_replay.rs` on dumps of the `part_*` scenes. Needs a Vulkan device: on the GCP VM that is Mesa lavapipe.
//!
//! Skipping works as in `tests/frame.rs`: a machine with no Vulkan skips with a `SKIPPED` line unless it is expected to have one
//! (`MC_VK_REQUIRE=1`, or a lavapipe ICD file installed).

use std::sync::Arc;

use render_vk::device::Device;
use render_vk::instance::Counters;
use render_vk::particles::data::{self, Batch, Fog, FogMode, FrameState, Instance, RunBlend, Shape, TextureSlot, View};
use render_vk::particles::replay::Replay;
use render_vk::{Instance as VkInstance, VkError};

const W: u32 = 64;
const H: u32 = 48;

fn vulkan_required() -> bool {
    std::env::var("MC_VK_REQUIRE").is_ok_and(|v| v == "1")
        || ["/usr/share/vulkan/icd.d/lvp_icd.json", "/etc/vulkan/icd.d/lvp_icd.json"].iter().any(|p| std::path::Path::new(p).exists())
}

struct Env {
    device: Arc<Device>,
    counters: Arc<Counters>,
}

/// A device with validation on, or None (skip) on a machine without Vulkan.
fn env() -> Option<Env> {
    let instance = match VkInstance::new(true) {
        Ok(i) => Arc::new(i),
        Err(e @ (VkError::Load(_) | VkError::NoDevice | VkError::ValidationUnavailable(_) | VkError::Unsupported(_))) => {
            assert!(!vulkan_required(), "Vulkan is required here but unusable: {e}");
            eprintln!("SKIPPED: {e}");
            return None;
        }
        Err(e) => panic!("instance: {e}"),
    };
    let counters = instance.counters();
    match Device::new(instance, None) {
        Ok(device) => Some(Env { device, counters }),
        Err(e @ (VkError::NoDevice | VkError::Missing(_))) => {
            assert!(!vulkan_required(), "Vulkan is required here but unusable: {e}");
            eprintln!("SKIPPED: {e}");
            None
        }
        Err(e) => panic!("device: {e}"),
    }
}

impl Env {
    fn finish(self) {
        let counters = self.counters.clone();
        drop(self);
        assert_eq!((counters.errors(), counters.warnings()), (0, 0), "{:?}", counters.messages());
    }
}

// ----- matrices (column major, OpenGL's)

type M = [f32; 16];

fn mul(a: &M, b: &M) -> M {
    std::array::from_fn(|i| {
        let (col, row) = (i / 4, i % 4);
        (0..4).map(|k| a[k * 4 + row] * b[col * 4 + k]).sum()
    })
}

fn rotate(deg: f32, x: f32, y: f32, z: f32) -> M {
    let (s, c) = (deg.to_radians().sin(), deg.to_radians().cos());
    let n = (x * x + y * y + z * z).sqrt();
    let (x, y, z) = (x / n, y / n, z / n);
    let t = 1.0 - c;
    [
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
    ]
}

fn perspective(fovy: f32, aspect: f32, n: f32, f: f32) -> M {
    let c = 1.0 / (fovy.to_radians() / 2.0).tan();
    let mut m = [0.0; 16];
    m[0] = c / aspect;
    m[5] = c;
    m[10] = (f + n) / (n - f);
    m[11] = -1.0;
    m[14] = 2.0 * f * n / (n - f);
    m
}

/// The game's camera: `rotate(pitch, 1, 0, 0)` then `rotate(yaw + 180, 0, 1, 0)`; the billboard vectors as `Camera.setup`.
fn camera(yaw: f32, pitch: f32) -> (M, View) {
    let mv = mul(&rotate(pitch, 1.0, 0.0, 0.0), &rotate(yaw + 180.0, 0.0, 1.0, 0.0));
    let pi = std::f32::consts::PI;
    let (dx, dz) = ((yaw * pi / 180.0).cos(), (yaw * pi / 180.0).sin());
    let view = View { dx, dy: (pitch * pi / 180.0).cos(), dz, forwards: -dz * (pitch * pi / 180.0).sin(), sideways: dx * (pitch * pi / 180.0).sin() };
    (mv, view)
}

fn lightmap_white() -> [u32; 256] {
    [0xFFFF_FFFF; 256]
}

fn state(yaw: f32, pitch: f32) -> FrameState {
    let (modelview, view) = camera(yaw, pitch);
    FrameState {
        modelview,
        projection: perspective(70.0, W as f32 / H as f32, 0.05, 256.0),
        view,
        fog: Fog::OFF,
        lightmap: lightmap_white(),
        current_light: 0,
    }
}

/// Where a camera-relative point lands: pixel x, pixel y (row 0 at the top) and the pass' depth.
fn project(s: &FrameState, p: [f32; 3]) -> (f32, f32, f32) {
    let eye = data::mul_point(&s.modelview, p);
    let clip = data::mul_point(&s.projection, [eye[0], eye[1], eye[2]]);
    let r = data::reverse_z(clip);
    let (nx, ny) = (clip[0] / clip[3], clip[1] / clip[3]);
    ((nx + 1.0) / 2.0 * W as f32, (1.0 - ny) / 2.0 * H as f32, r[2] / r[3])
}

fn px(f: &render_vk::Frame, x: f32, y: f32) -> [u8; 4] {
    f.pixel(x as u32, y as u32)
}

fn near(a: [u8; 4], b: [u8; 3], tol: u8) -> bool {
    (0..3).all(|i| a[i].abs_diff(b[i]) <= tol)
}

const BG: [u8; 4] = [10, 20, 30, 255];

fn background() -> Vec<u8> {
    BG.iter().copied().cycle().take((W * H * 4) as usize).collect()
}

/// A 2 x 2 texture: red green / blue yellow.
fn quad_texture() -> (u32, u32, Vec<u8>) {
    (2, 2, vec![255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 0, 255])
}

fn replay(e: &Env) -> Replay {
    let mut r = Replay::new(&e.device, W, H).expect("replay");
    let (w, h, rgba) = quad_texture();
    r.pass.upload_texture(TextureSlot::Sheet, w, h, &rgba, false).expect("texture");
    r
}

/// The upright 2 x 2 image of a billboard drawn like `Particle.render` (uv u1 v1 / u1 v0 / u0 v0 / u0 v1 for the corners).
fn sheet_billboard(pos: [f32; 3], half: f32, color: [u8; 4], light: Option<i32>) -> Instance {
    Instance::new(pos, half, [1.0, 0.0, 0.0, 1.0], color, light, Shape::Billboard)
}

fn one(inst: Instance) -> Batch {
    let mut b = Batch::default();
    b.push(TextureSlot::Sheet, inst);
    b
}

#[test]
fn a_billboard_shows_its_texture_upright_and_leaves_the_rest_alone() {
    let Some(e) = env() else { return };
    let mut r = replay(&e);
    let s = state(0.0, 0.0);
    let inst = sheet_billboard([0.0, 0.0, 5.0], 1.0, [255, 255, 255, 255], Some(0));
    let (frame, stats) = r.render(&background(), None, &s, &one(inst)).expect("render");
    assert_eq!((stats.draws, stats.instances, stats.skipped_runs), (1, 1, 0));
    let (cx, cy, _) = project(&s, [0.0, 0.0, 5.0]);
    let (ex, _, _) = project(&s, [1.0, 0.0, 5.0]);
    let q = (cx - ex).abs() / 2.0; // a quarter of the quad's width in pixels
    assert!(q > 2.0, "the quad is {q} px per quarter");
    // top-left red, top-right green, bottom-left blue, bottom-right yellow (the texture as stored, not mirrored, not flipped)
    assert!(near(px(&frame, cx - q, cy - q), [255, 0, 0], 0), "{:?}", px(&frame, cx - q, cy - q));
    assert!(near(px(&frame, cx + q, cy - q), [0, 255, 0], 0), "{:?}", px(&frame, cx + q, cy - q));
    assert!(near(px(&frame, cx - q, cy + q), [0, 0, 255], 0), "{:?}", px(&frame, cx - q, cy + q));
    assert!(near(px(&frame, cx + q, cy + q), [255, 255, 0], 0), "{:?}", px(&frame, cx + q, cy + q));
    // outside the quad
    for (x, y) in [(1.0, 1.0), (W as f32 - 2.0, H as f32 - 2.0), (cx + 4.0 * q, cy)] {
        assert_eq!(px(&frame, x, y)[..3], BG[..3], "background at ({x}, {y})");
    }
    drop(r);
    e.finish();
}

#[test]
fn a_billboard_follows_a_turned_camera() {
    // yaw 90: the game looks along -x; the particle at (-5, 0, 0) is dead ahead
    let Some(e) = env() else { return };
    let mut r = replay(&e);
    let s = state(90.0, 0.0);
    let (cx, cy, _) = project(&s, [-5.0, 0.0, 0.0]);
    assert!((cx - W as f32 / 2.0).abs() < 0.5 && (cy - H as f32 / 2.0).abs() < 0.5, "({cx}, {cy})");
    let inst = sheet_billboard([-5.0, 0.0, 0.0], 1.0, [255, 255, 255, 255], Some(0));
    let (frame, stats) = r.render(&background(), None, &s, &one(inst)).expect("render");
    assert_eq!(stats.instances, 1);
    let f = px(&frame, cx - 2.0, cy - 2.0);
    assert!(near(f, [255, 0, 0], 0), "top left of the quad {f:?}");
    let g = px(&frame, cx + 2.0, cy + 2.0);
    assert!(near(g, [255, 255, 0], 0), "bottom right of the quad {g:?}");
    drop(r);
    e.finish();
}

#[test]
fn a_pitched_camera_keeps_the_quad_facing_it() {
    // looking down 40 degrees: the vectors tilt the quad towards the camera; its centre is still where the matrices say
    let Some(e) = env() else { return };
    let mut r = replay(&e);
    let s = state(0.0, 40.0);
    let target = [0.0, -3.0, 4.0];
    let (cx, cy, _) = project(&s, target);
    let inst = sheet_billboard(target, 0.8, [255, 255, 255, 255], Some(0));
    let (frame, _) = r.render(&background(), None, &s, &one(inst)).expect("render");
    let p = px(&frame, cx, cy);
    assert_ne!(p[..3], BG[..3], "the quad covers its centre ({cx}, {cy})");
    // the four texels are all present around the centre
    let mut seen = std::collections::BTreeSet::new();
    for dy in [-3.0f32, 3.0] {
        for dx in [-3.0f32, 3.0] {
            seen.insert(px(&frame, cx + dx, cy + dy)[..3].to_vec());
        }
    }
    assert_eq!(seen.len(), 4, "{seen:?}");
    drop(r);
    e.finish();
}

#[test]
fn alpha_blends_over_the_background_and_a_nearly_clear_texel_is_discarded() {
    let Some(e) = env() else { return };
    let mut r = replay(&e);
    let s = state(0.0, 0.0);
    let (cx, cy, _) = project(&s, [0.0, 0.0, 5.0]);
    let q = 3.0;
    // alpha 128: result = bg + (src - bg) * 128 / 255 (src = the red texel)
    let inst = sheet_billboard([0.0, 0.0, 5.0], 1.0, [255, 255, 255, 128], Some(0));
    let (frame, _) = r.render(&background(), None, &s, &one(inst)).expect("render");
    let a = 128.0 / 255.0;
    let want = [0, 1, 2].map(|i| (f32::from(BG[i]) * (1.0 - a) + [255.0, 0.0, 0.0][i] * a).round() as u8);
    let got = px(&frame, cx - q, cy - q);
    assert!(near(got, want, 2), "blend {got:?} vs {want:?}");
    // alpha 1: the alpha test (GREATER 1/255) drops it, so the background stays exactly
    let faint = sheet_billboard([0.0, 0.0, 5.0], 1.0, [255, 255, 255, 1], Some(0));
    let (frame, _) = r.render(&background(), None, &s, &one(faint)).expect("render");
    assert_eq!(px(&frame, cx - q, cy - q), BG);
    // alpha 2 passes
    let two = sheet_billboard([0.0, 0.0, 5.0], 1.0, [255, 255, 255, 2], Some(0));
    let (frame, _) = r.render(&background(), None, &s, &one(two)).expect("render");
    assert_ne!(px(&frame, cx - q, cy - q), BG);
    drop(r);
    e.finish();
}

#[test]
fn the_depth_buffer_hides_what_is_behind_it_and_is_not_written() {
    let Some(e) = env() else { return };
    let mut r = replay(&e);
    let s = state(0.0, 0.0);
    let (cx, cy, d) = project(&s, [0.0, 0.0, 5.0]);
    // a wall in front of the right half of the screen (larger reverse-Z depth = nearer), nothing on the left
    let wall: Vec<f32> = (0..W * H).map(|i| if (i % W) as f32 >= cx { d + 0.01 } else { 0.0 }).collect();
    let inst = sheet_billboard([0.0, 0.0, 5.0], 1.0, [255, 255, 255, 255], Some(0));
    let (frame, _) = r.render(&background(), Some(&wall), &s, &one(inst)).expect("render");
    assert!(near(px(&frame, cx - 3.0, cy - 3.0), [255, 0, 0], 0), "left half drawn");
    assert_eq!(px(&frame, cx + 3.0, cy - 3.0), BG, "right half hidden by the wall");
    // a wall behind the quad does not hide it
    let behind: Vec<f32> = vec![d - 0.01; (W * H) as usize];
    let (frame, _) = r.render(&background(), Some(&behind), &s, &one(inst)).expect("render");
    assert!(near(px(&frame, cx + 3.0, cy - 3.0), [0, 255, 0], 0));
    // two quads at the same depth, the second drawn over the first: depth is never written, so the later one wins (blend order)
    let mut b = Batch::default();
    b.push(TextureSlot::Sheet, sheet_billboard([0.0, 0.0, 5.0], 1.0, [255, 255, 255, 255], Some(0)));
    b.push(TextureSlot::Sheet, sheet_billboard([0.0, 0.0, 5.0], 1.0, [0, 0, 255, 128], Some(0)));
    let (frame, stats) = r.render(&background(), None, &s, &b).expect("render");
    assert_eq!(stats.draws, 1, "one run, one draw");
    let got = px(&frame, cx - 3.0, cy - 3.0);
    // red texel (255,0,0) first, then (texel red * (0,0,255)) = black at alpha 128/255 over it
    assert!(near(got, [127, 0, 0], 2), "{got:?}");
    drop(r);
    e.finish();
}

#[test]
fn the_lightmap_scales_the_colour_with_the_particles_own_coordinate() {
    let Some(e) = env() else { return };
    let mut r = replay(&e);
    let mut s = state(0.0, 0.0);
    // light level (block 5, sky 10) is the texel (5, 10): colour (100, 150, 200); every other texel is dark grey
    s.lightmap = [0xFF20_2020; 256];
    s.lightmap[10 * 16 + 5] = 0xFF64_96C8;
    s.current_light = 0;
    let (cx, cy, _) = project(&s, [0.0, 0.0, 5.0]);
    let light = (160 << 16) | 80;
    fn white_texel(inst: Instance, r: &mut Replay, s: &FrameState, at: (f32, f32)) -> [u8; 4] {
        // only the top-right texel (green 0,255,0) shows its green channel: the product with the lightmap colour
        let (frame, _) = r.render(&background(), None, s, &one(inst)).expect("render");
        px(&frame, at.0 + 3.0, at.1 - 3.0)
    }
    let at = (cx, cy);
    let lit = white_texel(sheet_billboard([0.0, 0.0, 5.0], 1.0, [255, 255, 255, 255], Some(light)), &mut r, &s, at);
    assert!(near(lit, [0, 150, 0], 1), "texel (5, 10): {lit:?}");
    // the vertex colour multiplies too
    let tinted = white_texel(sheet_billboard([0.0, 0.0, 5.0], 1.0, [128, 128, 128, 255], Some(light)), &mut r, &s, at);
    assert!(near(tinted, [0, 75, 0], 1), "{tinted:?}");
    // halfway between block 5 and 6: the mean of the two texels (the linear filter of unit 1)
    s.lightmap[10 * 16 + 6] = 0xFF00_0000 | (200 << 16) | (50 << 8);
    let mid = white_texel(sheet_billboard([0.0, 0.0, 5.0], 1.0, [255, 255, 255, 255], Some((160 << 16) | 88)), &mut r, &s, at);
    assert!(near(mid, [0, 100, 0], 2), "between texels: {mid:?}");
    // without its own coordinate the frame's current one applies
    s.current_light = light as u32;
    let current = white_texel(Instance::new([0.0, 0.0, 5.0], 1.0, [1.0, 0.0, 0.0, 1.0], [255, 255, 255, 255], None, Shape::Billboard), &mut r, &s, at);
    assert!(near(current, [0, 150, 0], 1), "the current coordinate: {current:?}");
    drop(r);
    e.finish();
}

#[test]
fn linear_fog_mixes_towards_the_fog_colour_by_depth() {
    let Some(e) = env() else { return };
    let mut r = replay(&e);
    let mut s = state(0.0, 0.0);
    s.fog = Fog { mode: FogMode::Linear, start: 0.0, end: 10.0, density: 0.0, color: [0.0, 0.0, 1.0, 1.0], radial: false };
    let (cx, cy, _) = project(&s, [0.0, 0.0, 5.0]);
    // |eye z| = 5 of 10: half way; the red texel (255, 0, 0) mixes with the blue fog colour
    let inst = sheet_billboard([0.0, 0.0, 5.0], 1.0, [255, 255, 255, 255], Some(0));
    let (frame, _) = r.render(&background(), None, &s, &one(inst)).expect("render");
    let got = px(&frame, cx - 3.0, cy - 3.0);
    assert!(near(got, [128, 0, 128], 3), "{got:?}");
    // beyond the end: the fog colour alone
    let far = sheet_billboard([0.0, 0.0, 20.0], 3.0, [255, 255, 255, 255], Some(0));
    let (cx2, cy2, _) = project(&s, [0.0, 0.0, 20.0]);
    let (frame, _) = r.render(&background(), None, &s, &one(far)).expect("render");
    assert!(near(px(&frame, cx2 - 3.0, cy2 - 3.0), [0, 0, 255], 1), "{:?}", px(&frame, cx2 - 3.0, cy2 - 3.0));
    // exp2 fog: e^-(0.1 * 5)^2 = 0.7788 of the colour
    s.fog = Fog { mode: FogMode::Exp2, density: 0.1, ..s.fog };
    let (frame, _) = r.render(&background(), None, &s, &one(inst)).expect("render");
    let k = (-(0.5f32 * 0.5)).exp();
    let want = [(255.0 * k).round() as u8, 0, (255.0 * (1.0 - k)).round() as u8];
    assert!(near(px(&frame, cx - 3.0, cy - 3.0), want, 3), "{:?} vs {want:?}", px(&frame, cx - 3.0, cy - 3.0));
    // radial: a point off the axis is farther than its depth
    s.fog = Fog { mode: FogMode::Linear, start: 0.0, end: 10.0, density: 0.0, color: [0.0, 0.0, 1.0, 1.0], radial: true };
    let off = sheet_billboard([3.0, 0.0, 4.0], 0.5, [255, 255, 255, 255], Some(0));
    let (ox, oy, _) = project(&s, [3.0, 0.0, 4.0]);
    let (frame, _) = r.render(&background(), None, &s, &one(off)).expect("render");
    let got = px(&frame, ox - 1.0, oy - 1.0);
    // distance 5 exactly (3-4-5): the same half way mix as before
    assert!(near(got, [128, 0, 128], 4), "{got:?}");
    drop(r);
    e.finish();
}

/// The fog curve is process-global (`fog_curve::set`): the tests that set one take turns.
static CURVE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// PT9-FOGCURVE: the shader's binary search lands on the CPU twin's segment for curves of every length (2, 5, 16 points: the padding
/// points repeat the last one), at depths before the first point, on the points, between them and past the last.
#[test]
fn the_curve_search_matches_the_cpu_twin_for_short_and_full_curves() {
    let _turn = CURVE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(e) = env() else { return };
    let mut r = replay(&e);
    let mut s = state(0.0, 0.0);
    s.fog = Fog { mode: FogMode::Curve, start: 0.0, end: 10.0, density: 0.0, color: [0.0, 0.0, 1.0, 1.0], radial: false };
    let full: Vec<(f32, f32)> = (0..16).map(|i| (0.06 * i as f32 + 0.05, if i % 2 == 0 { 0.1 } else { 0.1 + 0.05 * i as f32 })).collect();
    let curves: [Vec<(f32, f32)>; 3] = [vec![(0.3, 0.1), (0.8, 0.9)], vec![(0.2, 0.0), (0.35, 0.5), (0.5, 0.25), (0.7, 1.0), (0.9, 0.5)], full];
    for pts in curves {
        let c = render_vk::fog_curve::Curve::new(&pts).unwrap();
        render_vk::fog_curve::set(Some(c));
        // depths in tenths of the far distance, a few of them exactly on a point
        for d in [1.5f32, 2.0, 2.5, 3.0, 3.5, 4.0, 5.0, 5.75, 6.5, 7.0, 8.0, 9.5, 9.9] {
            let (cx, cy, _) = project(&s, [0.0, 0.0, d]);
            let inst = sheet_billboard([0.0, 0.0, d], 1.0, [255, 255, 255, 255], Some(0));
            let (frame, _) = r.render(&background(), None, &s, &one(inst)).expect("render");
            let k = c.factor(d / 10.0);
            let got = px(&frame, cx - 1.5, cy - 1.5);
            assert!(near(got, [(255.0 * k).round() as u8, 0, (255.0 * (1.0 - k)).round() as u8], 3), "{} points, depth {d}: {got:?} want k {k}", pts.len());
        }
    }
    render_vk::fog_curve::set(None);
    drop(r);
    e.finish();
}

#[test]
fn the_custom_fog_curve_mixes_by_the_coordinate_over_the_far_distance() {
    let _turn = CURVE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(e) = env() else { return };
    let mut r = replay(&e);
    let mut s = state(0.0, 0.0);
    s.fog = Fog { mode: FogMode::Curve, start: 0.0, end: 8.0, density: 0.0, color: [0.0, 0.0, 1.0, 1.0], radial: false };
    let (cx, cy, _) = project(&s, [0.0, 0.0, 5.0]);
    let inst = sheet_billboard([0.0, 0.0, 5.0], 1.0, [255, 255, 255, 255], Some(0));
    // |eye z| = 5 of 8: x = 0.625 on a steep curve: amount 0.8 + 0.0625 * 0.2 = 0.8125 (linear fog would give 0.625)
    let c = render_vk::fog_curve::Curve::new(&[(0.0, 0.0), (0.4, 0.2), (0.6, 0.8), (1.0, 1.0)]).unwrap();
    render_vk::fog_curve::set(Some(c));
    let (frame, _) = r.render(&background(), None, &s, &one(inst)).expect("render");
    let k = c.factor(0.625);
    assert!((k - 0.1875).abs() < 1e-6, "{k}");
    let got = px(&frame, cx - 3.0, cy - 3.0);
    assert!(near(got, [(255.0 * k).round() as u8, 0, (255.0 * (1.0 - k)).round() as u8], 3), "{got:?}");
    assert!((s.fog.factor(5.0) - k).abs() < 1e-6);
    // the same state with the linear mode is the vanilla mix
    s.fog = Fog { mode: FogMode::Linear, ..s.fog };
    let (frame, _) = r.render(&background(), None, &s, &one(inst)).expect("render");
    assert!(near(px(&frame, cx - 3.0, cy - 3.0), [96, 0, 159], 3), "{:?}", px(&frame, cx - 3.0, cy - 3.0));
    render_vk::fog_curve::set(None);
    drop(r);
    e.finish();
}

#[test]
fn the_footprint_lies_flat_and_is_seen_from_above_only() {
    let Some(e) = env() else { return };
    let mut r = Replay::new(&e.device, W, H).expect("replay");
    r.pass.upload_texture(TextureSlot::Footprint, 1, 1, &[255, 255, 255, 255], false).expect("texture");
    let foot = |y: f32| {
        let mut b = Batch::default();
        b.push(TextureSlot::Footprint, Instance::new([0.0, y, 0.0], 0.5, [0.0, 1.0, 0.0, 1.0], [255, 0, 0, 255], None, Shape::Ground));
        b
    };
    // looking straight down at a footprint 3 below: visible
    let s = state(0.0, 90.0);
    let mut s = s;
    s.current_light = 0;
    let (cx, cy, _) = project(&s, [0.0, -3.0, 0.0]);
    let (frame, stats) = r.render(&background(), None, &s, &foot(-3.0)).expect("render");
    assert_eq!(stats.instances, 1);
    assert!(near(px(&frame, cx, cy), [255, 0, 0], 0), "seen from above {:?}", px(&frame, cx, cy));
    // looking straight up at one 3 above: the back of the quad, culled as GL's face culling did
    let up = state(0.0, -90.0);
    let (ux, uy, _) = project(&up, [0.0, 3.0, 0.0]);
    let (frame, _) = r.render(&background(), None, &up, &foot(3.0)).expect("render");
    assert_eq!(px(&frame, ux, uy), BG, "seen from below");
    drop(r);
    e.finish();
}

#[test]
fn runs_keep_their_order_and_a_missing_texture_skips_its_run() {
    let Some(e) = env() else { return };
    let mut r = replay(&e);
    r.pass.upload_texture(TextureSlot::Items, 1, 1, &[0, 255, 255, 255], false).expect("texture");
    let s = state(0.0, 0.0);
    let (cx, cy, _) = project(&s, [0.0, 0.0, 5.0]);
    let mut b = Batch::default();
    // the Blocks slot has no texture: its run is skipped; the items quad (cyan) draws over the sheet quad (the 2 x 2 texture)
    b.push(TextureSlot::Sheet, sheet_billboard([0.0, 0.0, 5.0], 1.0, [255, 255, 255, 255], Some(0)));
    b.push(TextureSlot::Blocks, sheet_billboard([2.0, 0.0, 5.0], 1.0, [255, 255, 255, 255], Some(0)));
    b.push(TextureSlot::Items, sheet_billboard([0.0, 0.0, 5.0], 0.5, [255, 255, 255, 255], Some(0)));
    assert!(!r.pass.has_texture(TextureSlot::Blocks) && r.pass.has_texture(TextureSlot::Items));
    let (frame, stats) = r.render(&background(), None, &s, &b).expect("render");
    assert_eq!((stats.draws, stats.instances, stats.skipped_runs), (2, 2, 1));
    assert!(near(px(&frame, cx, cy), [0, 255, 255], 0), "the later run is on top {:?}", px(&frame, cx, cy));
    let (ex, ey, _) = project(&s, [-0.9, 0.9, 5.0]);
    assert!(near(px(&frame, ex, ey), [0, 255, 0], 0) || near(px(&frame, ex, ey), [255, 0, 0], 0), "the sheet quad is still there at its corner {:?}", px(&frame, ex, ey));
    // an empty batch records nothing
    let (frame, stats) = r.render(&background(), None, &s, &Batch::default()).expect("render");
    assert_eq!(stats.draws, 0);
    assert_eq!(px(&frame, cx, cy), BG);
    drop(r);
    e.finish();
}

#[test]
fn many_particles_grow_the_instance_buffer_and_all_of_them_draw() {
    let Some(e) = env() else { return };
    let mut r = Replay::new(&e.device, W, H).expect("replay");
    r.pass.upload_texture(TextureSlot::Sheet, 1, 1, &[255, 255, 255, 255], false).expect("texture");
    let s = state(0.0, 0.0);
    // 9000 quads, each over the centre of one pixel (the grid repeats about three times), at 8 blocks: more than the first buffer's 4096
    let tan = (35.0f32).to_radians().tan();
    let mut b = Batch::default();
    for i in 0..9000u32 {
        let (x, y) = ((i % W) as f32 + 0.5, ((i / W) % H) as f32 + 0.5);
        let (ex, ey) = ((x / W as f32 * 2.0 - 1.0) * (W as f32 / H as f32) * tan * 8.0, (1.0 - y / H as f32 * 2.0) * tan * 8.0);
        // (the game's camera at yaw 0 looks along +z: world x = -eye x)
        b.push(TextureSlot::Sheet, Instance::new([-ex, ey, 8.0], 0.13, [0.0, 1.0, 0.0, 1.0], [255, 255, 255, 255], Some(0), Shape::Billboard));
    }
    let (frame, stats) = r.render(&background(), None, &s, &b).expect("render");
    assert_eq!((stats.draws, stats.instances), (1, 9000));
    assert_eq!(stats.bytes, 9000 * Instance::SIZE as u64);
    let lit = frame.rgba.as_chunks::<4>().0.iter().filter(|p| p[..3] == [255, 255, 255]).count();
    assert_eq!(lit, (W * H) as usize, "every pixel is covered");
    // a second, smaller frame reuses the buffer
    let (_, stats) = r.render(&background(), None, &s, &one(sheet_billboard([0.0, 0.0, 5.0], 1.0, [255, 255, 255, 255], Some(0)))).expect("render");
    assert_eq!(stats.instances, 1);
    drop(r);
    e.finish();
}

#[test]
fn a_rotated_billboard_matches_the_cpu_reference_corner_by_corner() {
    // ATM-2: the quad turned by 0.7 rad in its plane; each corner's texel is where `data::corners` says the corner is
    let Some(e) = env() else { return };
    let mut r = replay(&e);
    let s = state(0.0, 0.0);
    let inst = sheet_billboard([0.0, 0.0, 5.0], 1.0, [255, 255, 255, 255], Some(0)).with_rotation(0.7);
    let (frame, stats) = r.render(&background(), None, &s, &one(inst)).expect("render");
    assert_eq!(stats.instances, 1);
    let corners = data::corners(&inst, &s.view);
    let (cx, cy, _) = project(&s, [0.0, 0.0, 5.0]);
    let tex = [[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 0]];
    for (i, c) in corners.iter().enumerate() {
        let (px_, py_, _) = project(&s, *c);
        // 30 % of the way from the corner to the centre lies in the corner's own texel of the 2 x 2 image
        let (x, y) = (px_ + (cx - px_) * 0.3, py_ + (cy - py_) * 0.3);
        let [u, v] = data::corner_uv(&inst, i);
        let want = tex[usize::from(v >= 0.5) * 2 + usize::from(u >= 0.5)];
        assert!(near(px(&frame, x, y), want, 0), "corner {i} at ({x:.1}, {y:.1}): {:?} vs {want:?}", px(&frame, x, y));
    }
    // the unrotated quad is not the same picture (the turn moved the texels)
    let (flat, _) = r.render(&background(), None, &s, &one(sheet_billboard([0.0, 0.0, 5.0], 1.0, [255, 255, 255, 255], Some(0)))).expect("render");
    assert_ne!(frame.rgba, flat.rgba);
    drop(r);
    e.finish();
}

#[test]
fn an_additive_run_adds_source_times_alpha_and_alpha_runs_still_blend() {
    // ATM-2: the additive pipeline (SRC_ALPHA, ONE) and the switch back to the alpha one inside one batch
    let Some(e) = env() else { return };
    let mut r = replay(&e);
    let s = state(0.0, 0.0);
    let (lx, ly, _) = project(&s, [-1.6, 0.0, 5.0]);
    let (rx, ry, _) = project(&s, [1.6, 0.0, 5.0]);
    let (qx, _, _) = project(&s, [0.4, 0.0, 5.0]);
    let q = (qx - project(&s, [0.0, 0.0, 5.0]).0).abs();
    let mut b = Batch::default();
    // an alpha quad on the left, an additive one on the right, both with the red texel at the top left, alpha 128
    b.push_blend(TextureSlot::Sheet, RunBlend::Alpha, sheet_billboard([-1.6, 0.0, 5.0], 1.0, [255, 255, 255, 128], Some(0)));
    b.push_blend(TextureSlot::Sheet, RunBlend::Additive, sheet_billboard([1.6, 0.0, 5.0], 1.0, [255, 255, 255, 128], Some(0)));
    let (frame, stats) = r.render(&background(), None, &s, &b).expect("render");
    assert_eq!((stats.draws, stats.instances), (2, 2));
    let a = 128.0 / 255.0;
    // alpha: bg * (1 - a) + src * a
    let alpha_want = [0, 1, 2].map(|i| (f32::from(BG[i]) * (1.0 - a) + [255.0, 0.0, 0.0][i] * a).round() as u8);
    let got = px(&frame, lx - q, ly - q);
    assert!(near(got, alpha_want, 2), "alpha {got:?} vs {alpha_want:?}");
    // additive: bg + src * a, clamped
    let add_want = [0, 1, 2].map(|i| (f32::from(BG[i]) + [255.0, 0.0, 0.0][i] * a).round().min(255.0) as u8);
    let got = px(&frame, rx - q, ry - q);
    assert!(near(got, add_want, 2), "additive {got:?} vs {add_want:?}");
    // the green texel adds nothing to red and blue: only the green channel moves
    let got = px(&frame, rx + q, ry - q);
    let green = [BG[0], (f32::from(BG[1]) + 255.0 * a).round() as u8, BG[2]];
    assert!(near(got, green, 2), "additive green {got:?} vs {green:?}");
    drop(r);
    e.finish();
}
