//! Anti-aliasing of the world (F2), offscreen, validation layer on (0 errors, 0 warnings, leaks at destruction included). Needs a Vulkan device: on the
//! GCP VM that is Mesa lavapipe (4 samples at most: a request for 2 or 8 gets 4 there). Skipping works as in `tests/frame.rs`.
//!
//! The world is what is drawn between `Emu::world_begin` and `Emu::world_done`; the GUI after it is never anti-aliased. The pictures are small and made of
//! flat colours on black, so an anti-aliased edge is a pixel that is neither.

#![cfg(feature = "gl-stub")]

use std::sync::{Arc, Mutex};

use render_gl::gl::{self, GlApi};
use render_vk::emu::{Emu, EmuOptions};
use render_vk::instance::Counters;
use render_vk::post::AaMode;
use render_vk::terrain::{compact, CompactLayer, Fog, FogMode, PassParams, Terrain};
use render_vk::{PresentWant, Renderer, RendererOptions, VkError};

const W: u32 = 128;
const H: u32 = 96;
const WHITE: u32 = 0xFFFF_FFFF;

fn vulkan_required() -> bool {
    std::env::var("MC_VK_REQUIRE").is_ok_and(|v| v == "1")
        || ["/usr/share/vulkan/icd.d/lvp_icd.json", "/etc/vulkan/icd.d/lvp_icd.json"].iter().any(|p| std::path::Path::new(p).exists())
}

struct Rig {
    r: Arc<Mutex<Renderer>>,
    emu: Arc<Emu>,
    terrain: Arc<Terrain>,
    counters: Arc<Counters>,
    /// The mode the device gave.
    got: AaMode,
}

impl Rig {
    /// The world of the frame starts (the bracket the client makes): drawn at 100 % with the rig's mode.
    fn world_begin(&self) {
        self.emu.world_begin(100, self.got);
    }

    fn world_done(&self) {
        self.emu.world_end(render_vk::emu::world_target::Upscaler::Nearest);
    }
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

const IDENTITY: [f32; 16] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];

impl Rig {
    /// A renderer with the anti-aliasing `mode`; None (skipped) without a Vulkan device.
    fn new(mode: AaMode) -> Option<Rig> {
        let opts = RendererOptions { validation: true, gpu_timer: false, want: PresentWant::Vsync, hdr: false };
        let mut r = match Renderer::new_offscreen(W, H, &opts) {
            Ok(r) => r,
            Err(e @ (VkError::Load(_) | VkError::NoDevice | VkError::ValidationUnavailable(_) | VkError::Unsupported(_))) => {
                assert!(!vulkan_required(), "Vulkan is required here but unusable: {e}");
                eprintln!("SKIPPED: {e}");
                return None;
            }
            Err(e) => panic!("renderer: {e}"),
        };
        let got = render_vk::post::effective(mode, r.device().instance().caps());
        let counters = r.device().instance().counters();
        let terrain = Arc::new(Terrain::new(r.device().clone()).expect("terrain"));
        r.set_world_pass(terrain.clone());
        // the atlas: 32 x 32. Tile (0, 0), 16 x 16: its left half red and opaque, its right half transparent. Tile (1, 0): opaque green.
        let mut rgba = vec![0u8; 32 * 32 * 4];
        for y in 0..16usize {
            for x in 0..32usize {
                let c: [u8; 4] = match x {
                    0..=7 => [255, 0, 0, 255],
                    16..=31 => [0, 255, 0, 255],
                    _ => [0, 0, 0, 0],
                };
                rgba[(y * 32 + x) * 4..(y * 32 + x) * 4 + 4].copy_from_slice(&c);
            }
        }
        terrain.set_atlas(32, 32, rgba);
        let r = Arc::new(Mutex::new(r));
        let emu = Arc::new(Emu::with_options(&r, EmuOptions::default()).expect("the emulator"));
        r.lock().unwrap().set_client(emu.clone());
        Some(Rig { r, emu, terrain, counters, got })
    }

    fn begin(&self) {
        assert!(self.r.lock().unwrap().begin_frame().expect("begin_frame"));
    }

    fn end(&self) {
        self.r.lock().unwrap().end_frame().expect("end_frame");
    }

    fn read(&self) -> Vec<u8> {
        let mut buf = vec![0u8; (W * H * 4) as usize];
        unsafe {
            self.emu.PixelStorei(gl::PACK_ALIGNMENT, 1);
            self.emu.ReadPixels(0, 0, W as i32, H as i32, gl::RGBA, gl::UNSIGNED_BYTE, buf.as_mut_ptr() as *mut _);
        }
        buf
    }

    /// GL setup of a 2D scene: viewport, y-up orthographic projection (one unit = one pixel), black clear.
    fn setup_2d(&self) {
        let e = &self.emu;
        unsafe {
            e.Viewport(0, 0, W as i32, H as i32);
            e.MatrixMode(gl::PROJECTION);
            e.LoadIdentity();
            e.Ortho(0.0, f64::from(W), 0.0, f64::from(H), -10.0, 10.0);
            e.MatrixMode(gl::MODELVIEW);
            e.LoadIdentity();
            e.ClearColor(0.0, 0.0, 0.0, 1.0);
            e.ClearDepth(1.0);
            e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
            e.Disable(gl::TEXTURE_2D);
        }
    }

    /// A triangle in the current colour.
    fn triangle(&self, a: [f32; 2], b: [f32; 2], c: [f32; 2]) {
        let e = &self.emu;
        unsafe {
            e.Begin(gl::TRIANGLES);
            for p in [a, b, c] {
                e.Vertex3f(p[0], p[1], 0.0);
            }
            e.End();
        }
    }

    fn color(&self, c: [f32; 3]) {
        unsafe { self.emu.Color4f(c[0], c[1], c[2], 1.0) };
    }

    fn finish(self) {
        let Rig { r, emu, terrain, counters, .. } = self;
        // (the terrain and the emulator hold the device: they go before the leak report of the instance's destruction)
        drop(r);
        drop(emu);
        drop(terrain);
        assert_eq!((counters.errors(), counters.warnings()), (0, 0), "{:?}", counters.messages());
    }
}

fn px(p: &[u8], x: u32, y: u32) -> [u8; 4] {
    // (row 0 of a GL read is the bottom)
    let i = (((H - 1 - y) * W + x) * 4) as usize;
    [p[i], p[i + 1], p[i + 2], p[i + 3]]
}

/// A pixel of an edge: some red, but neither none nor all of it.
fn is_soft(p: [u8; 4]) -> bool {
    p[0] > 8 && p[0] < 247
}

/// The soft red pixels of the left half of the picture (x < 64).
fn soft_left(p: &[u8]) -> usize {
    (0..H).flat_map(|y| (0..64).map(move |x| (x, y))).filter(|&(x, y)| is_soft(px(p, x, y))).count()
}

/// The soft red pixels of the right half of the picture (x >= 64).
fn soft_right(p: &[u8]) -> usize {
    (0..H).flat_map(|y| (64..W).map(move |x| (x, y))).filter(|&(x, y)| is_soft(px(p, x, y))).count()
}

/// The world: a red triangle with a slanted edge in the left half. The GUI: the same triangle in the right half.
fn two_triangles(rig: &Rig, brackets: bool) -> Vec<u8> {
    rig.begin();
    rig.setup_2d();
    if brackets {
        rig.world_begin();
        rig.setup_2d();
    }
    rig.color([1.0, 0.0, 0.0]);
    rig.triangle([4.0, 4.0], [58.0, 10.0], [20.0, 90.0]);
    if brackets {
        rig.world_done();
    }
    rig.triangle([68.0, 4.0], [122.0, 10.0], [84.0, 90.0]);
    let p = rig.read();
    rig.end();
    p
}

#[test]
fn without_anti_aliasing_the_brackets_change_nothing() {
    let Some(off) = Rig::new(AaMode::Off) else { return };
    assert_eq!(off.got, AaMode::Off);
    let plain = two_triangles(&off, false);
    let bracketed = two_triangles(&off, true);
    assert_eq!(plain, bracketed, "world_begin / world_done are no-ops while the mode is off");
    // both triangles have hard edges
    assert_eq!((soft_left(&plain), soft_right(&plain)), (0, 0));
    assert!(px(&plain, 27, 60)[0] == 255 && px(&plain, 91, 60)[0] == 255 && px(&plain, 110, 15)[0] == 0);
    off.finish();
}

#[test]
fn msaa_smooths_the_edges_of_the_world_and_leaves_the_gui_alone() {
    for want in [AaMode::Msaa(2), AaMode::Msaa(4), AaMode::Msaa(8)] {
        let Some(rig) = Rig::new(want) else { return };
        let AaMode::Msaa(n) = rig.got else { panic!("{want:?}: the device gave {:?}", rig.got) };
        assert!((2..=8).contains(&n), "{want:?} gave {n} samples");
        let p = two_triangles(&rig, true);
        let (world, gui) = (soft_left(&p), soft_right(&p));
        assert!(world > 40, "{want:?}: only {world} soft pixels along the slanted edges of the world's triangle");
        assert_eq!(gui, 0, "{want:?}: the GUI's triangle must have hard edges");
        // the inside is the colour, exactly, and the outside the clear colour
        assert_eq!(px(&p, 27, 60)[..3], [255, 0, 0]);
        assert_eq!(px(&p, 1, 60)[..3], [0, 0, 0]);
        // the GUI's triangle is where it is
        assert_eq!(px(&p, 91, 60)[..3], [255, 0, 0]);
        // a second frame (the targets are reused: the clear and the barriers hold)
        let q = two_triangles(&rig, true);
        assert_eq!(p, q, "{want:?}: the second frame differs");
        rig.finish();
    }
}

#[test]
fn msaa_asks_the_device_for_what_it_can_do() {
    let Some(rig) = Rig::new(AaMode::Msaa(8)) else { return };
    let caps_mask = rig.r.lock().unwrap().device().instance().caps().limits.framebuffer_sample_counts;
    let want = render_vk::post::clamp_samples(8, caps_mask);
    assert_eq!(rig.got, if want >= 2 { AaMode::Msaa(want) } else { AaMode::Off });
    rig.finish();
}

#[test]
fn fxaa_smooths_the_edges_of_the_world_and_leaves_the_gui_alone() {
    let Some(rig) = Rig::new(AaMode::Fxaa) else { return };
    assert_eq!(rig.got, AaMode::Fxaa);
    let p = two_triangles(&rig, true);
    let (world, gui) = (soft_left(&p), soft_right(&p));
    assert!(world > 40, "only {world} soft pixels along the slanted edges of the world's triangle");
    assert_eq!(gui, 0, "the GUI's triangle must have hard edges");
    // flat areas are untouched
    assert_eq!(px(&p, 27, 60)[..3], [255, 0, 0]);
    assert_eq!(px(&p, 1, 60)[..3], [0, 0, 0]);
    assert_eq!(px(&p, 110, 15)[..3], [0, 0, 0]);
    assert_eq!(px(&p, 91, 60)[..3], [255, 0, 0]);
    let q = two_triangles(&rig, true);
    assert_eq!(p, q, "the second frame differs");
    rig.finish();
}

#[test]
fn a_world_that_is_never_closed_still_reaches_the_frame() {
    for mode in [AaMode::Msaa(4), AaMode::Fxaa] {
        let Some(rig) = Rig::new(mode) else { return };
        rig.begin();
        rig.setup_2d();
        rig.world_begin();
        rig.setup_2d();
        rig.color([0.0, 1.0, 0.0]);
        rig.triangle([4.0, 4.0], [124.0, 4.0], [4.0, 90.0]);
        // (no world_done: the end of the frame closes it)
        rig.end();
        // the next frame is a plain one with only a GUI: black with a blue corner
        rig.begin();
        rig.setup_2d();
        rig.color([0.0, 0.0, 1.0]);
        rig.triangle([0.0, 0.0], [10.0, 0.0], [0.0, 10.0]);
        let p = rig.read();
        assert_eq!(px(&p, 1, H - 2)[..3], [0, 0, 255], "{mode:?}");
        assert_eq!(px(&p, 100, 20)[..3], [0, 0, 0], "{mode:?}");
        rig.end();
        rig.finish();
    }
}

#[test]
fn a_texture_changed_in_the_middle_of_the_world_keeps_what_was_drawn() {
    // the upload ends the render pass (the texture was sampled already); the next draw begins another that keeps the multisampled colour
    for mode in [AaMode::Msaa(4), AaMode::Fxaa] {
        let Some(rig) = Rig::new(mode) else { return };
        let e = &rig.emu;
        rig.begin();
        rig.setup_2d();
        rig.world_begin();
        rig.setup_2d();
        let mut name = [0u32; 1];
        unsafe {
            e.Enable(gl::TEXTURE_2D);
            e.GenTextures(1, name.as_mut_ptr());
            e.BindTexture(gl::TEXTURE_2D, name[0]);
            e.TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MIN_FILTER, gl::NEAREST as i32);
            e.TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MAG_FILTER, gl::NEAREST as i32);
            e.PixelStorei(gl::UNPACK_ALIGNMENT, 1);
            e.TexImage2D(gl::TEXTURE_2D, 0, gl::RGBA as i32, 1, 1, 0, gl::RGBA, gl::UNSIGNED_BYTE, [255u8, 0, 0, 255].as_ptr() as *const _);
            e.Color4f(1.0, 1.0, 1.0, 1.0);
        }
        let quad = |x0: f32, x1: f32| unsafe {
            e.Begin(gl::QUADS);
            e.TexCoord2f(0.0, 0.0);
            e.Vertex3f(x0, 0.0, 0.0);
            e.TexCoord2f(1.0, 0.0);
            e.Vertex3f(x1, 0.0, 0.0);
            e.TexCoord2f(1.0, 1.0);
            e.Vertex3f(x1, 96.0, 0.0);
            e.TexCoord2f(0.0, 1.0);
            e.Vertex3f(x0, 96.0, 0.0);
            e.End();
        };
        quad(0.0, 64.0);
        unsafe { e.TexSubImage2D(gl::TEXTURE_2D, 0, 0, 0, 1, 1, gl::RGBA, gl::UNSIGNED_BYTE, [0u8, 255, 0, 255].as_ptr() as *const _) };
        quad(64.0, 128.0);
        rig.world_done();
        let p = rig.read();
        assert_eq!(px(&p, 20, 40)[..3], [255, 0, 0], "{mode:?}: drawn before the upload");
        assert_eq!(px(&p, 100, 40)[..3], [0, 255, 0], "{mode:?}: drawn after the upload");
        rig.end();
        rig.finish();
    }
}

#[test]
fn a_read_in_the_middle_of_a_multisampled_world_sees_the_resolved_picture_and_the_world_goes_on() {
    let Some(rig) = Rig::new(AaMode::Msaa(4)) else { return };
    rig.begin();
    rig.setup_2d();
    rig.world_begin();
    rig.setup_2d();
    rig.color([1.0, 0.0, 0.0]);
    rig.triangle([4.0, 4.0], [58.0, 10.0], [20.0, 90.0]);
    let first = rig.read();
    assert_eq!(px(&first, 27, 60)[..3], [255, 0, 0]);
    assert!(soft_left(&first) > 40, "the part of the world drawn so far is resolved");
    rig.color([0.0, 1.0, 0.0]);
    rig.triangle([68.0, 4.0], [122.0, 10.0], [84.0, 90.0]);
    rig.world_done();
    let second = rig.read();
    assert_eq!(px(&second, 27, 60)[..3], [255, 0, 0], "what was read is still there");
    assert_eq!(px(&second, 91, 60)[..3], [0, 255, 0]);
    rig.end();
    rig.finish();
}

// ---- the terrain: alpha-to-coverage for cut-outs ----

fn vert(p: [f32; 3], uv: [f32; 2], rgba: [u8; 4]) -> [u32; 8] {
    [p[0].to_bits(), p[1].to_bits(), p[2].to_bits(), uv[0].to_bits(), uv[1].to_bits(), u32::from_le_bytes(rgba), 0, 0]
}

/// A quad in the plane z = `z`, x and y ranges, facing +z; `u` and `v` are the texture rectangle.
fn quad_uv(x: (f32, f32), y: (f32, f32), z: f32, u: (f32, f32), v: (f32, f32)) -> Option<Arc<CompactLayer>> {
    let corners = [([x.0, y.0], [u.0, v.1]), ([x.1, y.0], [u.1, v.1]), ([x.1, y.1], [u.1, v.0]), ([x.0, y.1], [u.0, v.0])];
    let words: Vec<u32> = corners.iter().flat_map(|(p, uv)| vert([p[0], p[1], z], *uv, [255; 4])).collect();
    let n = words.len() / 8;
    Some(Arc::new(compact(&words, n as i32, 7, true, true, true)))
}

/// A terrain pass of layer 0 from a camera `dx` blocks to the right of the quads' middle, 6 blocks away.
fn terrain_pass(rig: &Rig, dx: f64, handles: &[u32]) {
    terrain_pass_layer(rig, 0, dx, handles);
}

fn terrain_pass_layer(rig: &Rig, layer: usize, dx: f64, handles: &[u32]) {
    let p = PassParams {
        layer,
        depth_only: false,
        cam: (8.0 + dx, 8.0, 14.0),
        proj: perspective(70.0, W as f32 / H as f32, 0.05, 256.0),
        model_view: IDENTITY,
        fog: Fog { mode: FogMode::Off, start: 0.0, end: 0.0, density: 0.0, color: [0.0; 3], radial: false },
        alpha_ref: 0.1,
        lightmap: [WHITE; 256],
    };
    let t = &rig.terrain;
    let done = rig.emu.native_pass(|nf| t.draw_pass_in_frame(nf, p, handles));
    assert!(done.is_some(), "a frame is in progress");
}

fn setup_3d(rig: &Rig) {
    let e = &rig.emu;
    let proj = perspective(70.0, W as f32 / H as f32, 0.05, 256.0);
    unsafe {
        e.Viewport(0, 0, W as i32, H as i32);
        e.MatrixMode(gl::PROJECTION);
        e.LoadIdentity();
        e.MultMatrixf(proj.as_ptr());
        e.MatrixMode(gl::MODELVIEW);
        e.LoadIdentity();
        e.ClearColor(0.0, 0.0, 0.0, 1.0);
        e.ClearDepth(1.0);
        e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
        e.Enable(gl::DEPTH_TEST);
        e.DepthFunc(gl::LEQUAL);
    }
}

/// One frame of a cut-out quad: 8 blocks wide showing the left 16 texels of the atlas' top row (the red half, then the transparent half), the
/// texel boundary in the middle of the quad. `dx` moves the camera, so the boundary falls inside a pixel. The picture, read after the world.
fn cutout_frame(rig: &Rig, dx: f64) -> Vec<u8> {
    let h = rig.terrain.upload_section((0, 0, 0), 0, [quad_uv((4.0, 12.0), (4.0, 12.0), 8.0, (0.0, 0.5), (0.0, 0.5)), None]);
    assert!(h[0] != 0);
    rig.begin();
    rig.world_begin();
    setup_3d(rig);
    terrain_pass(rig, dx, &[h[0]]);
    rig.world_done();
    let p = rig.read();
    rig.end();
    p
}

/// The pixels of the middle row near the quad's texel boundary.
fn middle_row(p: &[u8]) -> Vec<u8> {
    (50..78).map(|x| px(p, x, 48)[0]).collect()
}

#[test]
fn msaa_gives_the_texel_edge_of_a_cutout_a_soft_pixel_and_without_it_the_edge_is_hard() {
    // the camera is 0.03 blocks left of the middle: the boundary lies about a third of a pixel left of the picture's middle column
    let Some(off) = Rig::new(AaMode::Off) else { return };
    let hard = middle_row(&cutout_frame(&off, -0.03));
    assert!(hard.iter().all(|r| *r == 0 || *r == 255), "alpha test: all or nothing: {hard:?}");
    assert!(hard.contains(&255) && hard.contains(&0), "the boundary is in view: {hard:?}");
    // the boundary is 0.34 of a pixel right of the middle: pixel 63 is red, pixel 64 (whose centre is past it) is not
    assert_eq!((hard[63 - 50], hard[64 - 50]), (255, 0), "{hard:?}");
    off.finish();

    let Some(rig) = Rig::new(AaMode::Msaa(4)) else { return };
    let soft = middle_row(&cutout_frame(&rig, -0.03));
    let in_between: Vec<u8> = soft.iter().copied().filter(|r| *r > 16 && *r < 240).collect();
    assert_eq!(in_between.len(), 1, "one pixel of the boundary column is partly covered: {soft:?}");
    // a quarter of the pixel passes the alpha test at its four places: a quarter of 255 (the sample count may round it)
    assert!((40..=90).contains(&in_between[0]), "about a quarter coverage: {}", in_between[0]);
    // everything else is as hard as before
    assert!(soft.iter().filter(|r| **r != 255 && **r != 0).count() == 1, "{soft:?}");
    // and the quad's red side is the same red
    assert_eq!(soft.first(), Some(&255));
    assert_eq!(soft.last(), Some(&0));
    // a second frame is the same
    let again = middle_row(&cutout_frame(&rig, -0.03));
    assert_eq!(soft, again);
    rig.finish();
}

#[test]
fn msaa_leaves_an_opaque_quad_exactly_as_it_is() {
    // tile (1, 0) is opaque green: the whole quad passes with full coverage, no soft pixel in its middle, the colour exact
    let Some(rig) = Rig::new(AaMode::Msaa(4)) else { return };
    let h = rig.terrain.upload_section((0, 0, 0), 0, [quad_uv((4.0, 12.0), (4.0, 12.0), 8.0, (0.5, 1.0), (0.0, 0.5)), None]);
    rig.begin();
    rig.world_begin();
    setup_3d(&rig);
    terrain_pass(&rig, 0.0, &[h[0]]);
    rig.world_done();
    let p = rig.read();
    for (x, y) in [(64, 48), (50, 40), (80, 56), (60, 60)] {
        assert_eq!(px(&p, x, y), [0, 255, 0, px(&p, x, y)[3]], "({x}, {y})");
    }
    // no soft pixel along the middle row inside the quad (its own edges are far to the left and right)
    assert!((26..102).all(|x| px(&p, x, 48)[1] == 255), "{:?}", (26..102).map(|x| px(&p, x, 48)[1]).collect::<Vec<_>>());
    rig.end();
    rig.finish();
}

#[test]
fn emulated_draws_and_the_terrain_share_the_multisampled_depth() {
    // a nearer emulated quad hides the terrain quad behind it in the world, as without anti-aliasing
    let Some(rig) = Rig::new(AaMode::Msaa(4)) else { return };
    let h = rig.terrain.upload_section((0, 0, 0), 0, [quad_uv((4.0, 12.0), (4.0, 12.0), 8.0, (0.5, 1.0), (0.0, 0.5)), None]);
    rig.begin();
    rig.world_begin();
    setup_3d(&rig);
    terrain_pass(&rig, 0.0, &[h[0]]);
    unsafe {
        let e = &rig.emu;
        e.Color4f(0.0, 0.0, 1.0, 1.0);
        e.Begin(gl::QUADS);
        for (x, y) in [(-1.0f32, -1.0f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            e.Vertex3f(x, y, -5.0);
        }
        e.End();
    }
    rig.world_done();
    let p = rig.read();
    assert_eq!(px(&p, 64, 48)[..3], [0, 0, 255], "the nearer emulated quad is in front");
    assert_eq!(px(&p, 80, 48)[..3], [0, 255, 0], "the terrain around it");
    rig.end();
    rig.finish();
}

#[test]
fn a_translucent_terrain_layer_is_blended_not_dithered_by_the_coverage() {
    // layer 1 (water, ice): vertex alpha 128 over black gives half the colour in every pixel; alpha-to-coverage there would halve it again
    for mode in [AaMode::Off, AaMode::Msaa(4)] {
        let Some(rig) = Rig::new(mode) else { return };
        let corners = [[4.0f32, 4.0], [12.0, 4.0], [12.0, 12.0], [4.0, 12.0]];
        let words: Vec<u32> = corners.iter().flat_map(|c| vert([c[0], c[1], 8.0], [0.75, 0.25], [255, 255, 255, 128])).collect();
        let layer = Arc::new(compact(&words, 4, 7, true, true, true));
        let h = rig.terrain.upload_section((0, 0, 0), 0, [None, Some(layer)]);
        rig.begin();
        rig.world_begin();
        setup_3d(&rig);
        terrain_pass_layer(&rig, 1, 0.0, &[h[1]]);
        rig.world_done();
        let p = rig.read();
        let g = px(&p, 64, 48)[1];
        assert!((120..=136).contains(&g), "{mode:?}: half of the green, not a quarter: {g}");
        rig.end();
        rig.finish();
    }
}

#[test]
fn world_begin_twice_and_an_empty_world_leave_the_frame_alone() {
    for mode in [AaMode::Msaa(4), AaMode::Fxaa] {
        let Some(rig) = Rig::new(mode) else { return };
        rig.begin();
        rig.setup_2d();
        rig.world_begin();
        rig.world_begin();
        // nothing is drawn in the world: the frame is what it was before it
        rig.world_done();
        rig.world_done();
        rig.color([0.0, 0.0, 1.0]);
        rig.triangle([0.0, 0.0], [10.0, 0.0], [0.0, 10.0]);
        let p = rig.read();
        assert_eq!(px(&p, 1, H - 2)[..3], [0, 0, 255], "{mode:?}");
        assert_eq!(px(&p, 100, 20)[..3], [0, 0, 0], "{mode:?}");
        rig.end();
        // a world with drawing after a doubled begin
        rig.begin();
        rig.setup_2d();
        rig.world_begin();
        rig.setup_2d();
        rig.world_begin();
        rig.color([1.0, 0.0, 0.0]);
        rig.triangle([4.0, 4.0], [58.0, 10.0], [20.0, 90.0]);
        rig.world_done();
        let p = rig.read();
        assert_eq!(px(&p, 27, 60)[..3], [255, 0, 0], "{mode:?}: the world is there");
        rig.end();
        rig.finish();
    }
}

#[test]
fn the_targets_are_made_again_when_the_size_changes() {
    for mode in [AaMode::Msaa(4), AaMode::Fxaa] {
        let Some(rig) = Rig::new(mode) else { return };
        rig.r.lock().unwrap().resize(64, 48);
        rig.begin();
        let e = &rig.emu;
        unsafe {
            e.Viewport(0, 0, 64, 48);
            e.MatrixMode(gl::PROJECTION);
            e.LoadIdentity();
            e.Ortho(0.0, 64.0, 0.0, 48.0, -10.0, 10.0);
            e.MatrixMode(gl::MODELVIEW);
            e.LoadIdentity();
            e.ClearColor(0.0, 0.0, 0.0, 1.0);
            e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
        }
        rig.world_begin();
        unsafe { e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT) };
        rig.color([0.0, 1.0, 0.0]);
        rig.triangle([2.0, 2.0], [62.0, 2.0], [2.0, 46.0]);
        rig.world_done();
        let mut buf = vec![0u8; 64 * 48 * 4];
        unsafe {
            e.PixelStorei(gl::PACK_ALIGNMENT, 1);
            e.ReadPixels(0, 0, 64, 48, gl::RGBA, gl::UNSIGNED_BYTE, buf.as_mut_ptr() as *mut _);
        }
        // (GL row 0 is the bottom: the triangle's corner is there)
        assert_eq!(buf[(5 * 64 + 5) * 4 + 1], 255, "{mode:?}: the triangle is drawn at the new size");
        assert_eq!(buf[(40 * 64 + 60) * 4 + 1], 0, "{mode:?}: and the far corner is empty");
        rig.end();
        rig.finish();
    }
}

#[test]
fn a_world_that_draws_without_clearing_starts_from_the_clear_colour() {
    for mode in [AaMode::Msaa(4), AaMode::Fxaa] {
        let Some(rig) = Rig::new(mode) else { return };
        rig.begin();
        rig.setup_2d();
        rig.world_begin();
        rig.color([1.0, 0.0, 0.0]);
        rig.triangle([4.0, 4.0], [58.0, 10.0], [20.0, 90.0]);
        rig.world_done();
        let p = rig.read();
        assert_eq!(px(&p, 27, 60)[..3], [255, 0, 0], "{mode:?}");
        // (the world's targets start black and opaque, whatever the frame held)
        assert_eq!(px(&p, 100, 20), [0, 0, 0, 255], "{mode:?}");
        rig.end();
        rig.finish();
    }
}

#[test]
#[allow(clippy::single_element_loop)]
fn an_empty_world_keeps_what_the_frame_had() {
    // (only the multisampled world, which draws straight into the frame: the filters and the render scale draw the world into a target of their
    // own that starts black, and a world that draws nothing is that black picture)
    for mode in [AaMode::Msaa(4)] {
        let Some(rig) = Rig::new(mode) else { return };
        rig.begin();
        rig.setup_2d();
        unsafe {
            rig.emu.ClearColor(0.0, 0.5, 0.0, 1.0);
            rig.emu.Clear(gl::COLOR_BUFFER_BIT);
        }
        rig.world_begin();
        rig.world_done();
        let p = rig.read();
        let g = px(&p, 100, 20)[1];
        assert!((126..=129).contains(&g), "{mode:?}: the frame's own clear is still there: {g}");
        rig.end();
        rig.finish();
    }
}

#[test]
fn what_a_world_drew_before_a_second_world_begin_stays() {
    for mode in [AaMode::Msaa(4), AaMode::Fxaa] {
        let Some(rig) = Rig::new(mode) else { return };
        rig.begin();
        rig.setup_2d();
        rig.world_begin();
        rig.setup_2d();
        rig.color([1.0, 0.0, 0.0]);
        rig.triangle([4.0, 4.0], [58.0, 10.0], [20.0, 90.0]);
        rig.world_begin();
        rig.color([0.0, 1.0, 0.0]);
        rig.triangle([68.0, 4.0], [122.0, 10.0], [84.0, 90.0]);
        rig.world_done();
        let p = rig.read();
        assert_eq!(px(&p, 27, 60)[..3], [255, 0, 0], "{mode:?}: the first part");
        assert_eq!(px(&p, 91, 60)[..3], [0, 255, 0], "{mode:?}: the second part");
        rig.end();
        rig.finish();
    }
}

/// `cutout_frame` with the texel boundary horizontal: the quad's texture runs along y. `dy` moves the camera up.
fn cutout_frame_vertical(rig: &Rig, dy: f64) -> Vec<u8> {
    // u (the red half first) grows with the quad's height from its bottom: the red half is the lower one
    let corners = [([4.0f32, 4.0], [0.0f32, 0.0f32]), ([12.0, 4.0], [0.0, 0.5]), ([12.0, 12.0], [0.5, 0.5]), ([4.0, 12.0], [0.5, 0.0])];
    let words: Vec<u32> = corners.iter().flat_map(|(p, uv)| vert([p[0], p[1], 8.0], *uv, [255; 4])).collect();
    let h = rig.terrain.upload_section((0, 0, 0), 0, [Some(Arc::new(compact(&words, 4, 7, true, true, true))), None]);
    rig.begin();
    rig.world_begin();
    setup_3d(rig);
    let p = PassParams {
        layer: 0,
        depth_only: false,
        cam: (8.0, 8.0 + dy, 14.0),
        proj: perspective(70.0, W as f32 / H as f32, 0.05, 256.0),
        model_view: IDENTITY,
        fog: Fog { mode: FogMode::Off, start: 0.0, end: 0.0, density: 0.0, color: [0.0; 3], radial: false },
        alpha_ref: 0.1,
        lightmap: [WHITE; 256],
    };
    let t = &rig.terrain;
    assert!(rig.emu.native_pass(|nf| t.draw_pass_in_frame(nf, p, &[h[0]])).is_some());
    rig.world_done();
    let out = rig.read();
    rig.end();
    out
}

#[test]
fn a_horizontal_texel_edge_gets_its_soft_pixel_from_all_four_taps() {
    // the boundary runs through a pixel row at 0.7 of its height (camera 0.026 blocks down): of the four taps (at 0.375, 0.125, 0.625 and 0.875 of the
    // row) only the last is on the red side. A tap moved to the middle of the row would miss it and the pixel would be dropped.
    let Some(rig) = Rig::new(AaMode::Msaa(4)) else { return };
    let p = cutout_frame_vertical(&rig, -0.0262);
    let col: Vec<u8> = (36..60).map(|y| px(&p, 64, y)[0]).collect();
    assert!(col.contains(&255) && col.contains(&0), "the boundary is in view: {col:?}");
    let soft: Vec<u8> = col.into_iter().filter(|r| *r > 16 && *r < 240).collect();
    assert_eq!(soft.len(), 1, "one partly covered pixel: {soft:?}");
    assert!((40..=90).contains(&soft[0]), "one tap of four: {soft:?}");
    rig.finish();
}

#[test]
fn smaa_smooths_the_edges_of_the_world_and_leaves_the_gui_alone() {
    let Some(rig) = Rig::new(AaMode::Smaa) else { return };
    assert_eq!(rig.got, AaMode::Smaa);
    let p = two_triangles(&rig, true);
    let (world, gui) = (soft_left(&p), soft_right(&p));
    assert!(world > 40, "only {world} soft pixels along the slanted edges of the world's triangle");
    assert_eq!(gui, 0, "the GUI's triangle must have hard edges");
    // flat areas are untouched
    assert_eq!(px(&p, 27, 60)[..3], [255, 0, 0]);
    assert_eq!(px(&p, 1, 60)[..3], [0, 0, 0]);
    assert_eq!(px(&p, 110, 15)[..3], [0, 0, 0]);
    assert_eq!(px(&p, 91, 60)[..3], [255, 0, 0]);
    // the next frame, with the passes' images and sets already made, is the same
    let q = two_triangles(&rig, true);
    assert_eq!(p, q, "the second frame differs");
    rig.finish();
}

/// The world of `two_triangles` drawn at `percent` of the frame's size with the rig's mode, then stretched over the frame.
fn two_triangles_scaled(rig: &Rig, percent: u32) -> Vec<u8> {
    rig.begin();
    rig.setup_2d();
    rig.emu.world_begin(percent, rig.got);
    rig.setup_2d();
    rig.color([1.0, 0.0, 0.0]);
    rig.triangle([4.0, 4.0], [58.0, 10.0], [20.0, 90.0]);
    rig.world_done();
    rig.triangle([68.0, 4.0], [122.0, 10.0], [84.0, 90.0]);
    let p = rig.read();
    rig.end();
    p
}

#[test]
fn every_mode_composes_with_the_render_scale() {
    for want in [AaMode::Off, AaMode::Msaa(4), AaMode::Fxaa, AaMode::Smaa] {
        let Some(rig) = Rig::new(want) else { return };
        let p = two_triangles_scaled(&rig, 50);
        // the GUI's triangle is at the frame's size and hard
        assert_eq!(soft_right(&p), 0, "{want:?}: the GUI's triangle must have hard edges");
        assert_eq!(px(&p, 91, 60)[..3], [255, 0, 0], "{want:?}");
        // the world's triangle is there, drawn at half size and stretched: its inside is red and its outside black
        assert_eq!(px(&p, 27, 60)[..3], [255, 0, 0], "{want:?}");
        assert_eq!(px(&p, 1, 60)[..3], [0, 0, 0], "{want:?}");
        if want != AaMode::Off {
            assert!(soft_left(&p) > 10, "{want:?}: only {} soft pixels at the world's edges", soft_left(&p));
        } else {
            assert_eq!(soft_left(&p), 0, "{want:?}: hard edges");
        }
        let q = two_triangles_scaled(&rig, 50);
        assert_eq!(p, q, "{want:?}: the second frame differs");
        // and back at 100 % in the same run
        let full = two_triangles_scaled(&rig, 100);
        assert_eq!(px(&full, 27, 60)[..3], [255, 0, 0], "{want:?}");
        rig.finish();
    }
}

#[test]
fn msaa_never_reads_past_the_sprite_at_a_partly_covered_edge() {
    // Tile (1, 0) of the atlas is opaque green and its left neighbour in the atlas (texel column 15) is transparent. The quad's left edge lies 0.19 of a
    // pixel right of the centre of pixel 18: with the texture coordinate taken at the pixel centre it would be extrapolated beyond the sprite and read the
    // transparent texel, so the pixel would be lost (alpha test) instead of partly covered. With centroid interpolation the coordinate stays inside.
    let Some(rig) = Rig::new(AaMode::Msaa(4)) else { return };
    let h = rig.terrain.upload_section((0, 0, 0), 0, [quad_uv((4.0, 12.0), (4.0, 12.0), 8.0, (0.5, 1.0), (0.0, 0.5)), None]);
    rig.begin();
    rig.world_begin();
    setup_3d(&rig);
    terrain_pass(&rig, -0.035, &[h[0]]);
    rig.world_done();
    let p = rig.read();
    rig.end();
    let row: Vec<[u8; 4]> = (12..28).map(|x| px(&p, x, 48)).collect();
    assert!(row.iter().all(|c| c[0] == 0 && c[2] == 0), "only green and black: {row:?}");
    let edge = row.iter().position(|c| c[1] > 0).expect("the quad's edge is in view");
    assert!(row[edge][1] < 255, "the first pixel of the quad is partly covered: {row:?}");
    assert!(row[edge + 1..].iter().all(|c| c[1] == 255), "and the pixels after it are whole: {row:?}");
    rig.finish();
}

/// A texture of `w` x 1 texels (nearest filtering) bound to unit 0, the texture state on.
fn strip_texture(rig: &Rig, texels: &[[u8; 4]]) {
    let e = &rig.emu;
    let data: Vec<u8> = texels.iter().flatten().copied().collect();
    let mut name = [0u32; 1];
    unsafe {
        e.Enable(gl::TEXTURE_2D);
        e.GenTextures(1, name.as_mut_ptr());
        e.BindTexture(gl::TEXTURE_2D, name[0]);
        e.TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MIN_FILTER, gl::NEAREST as i32);
        e.TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MAG_FILTER, gl::NEAREST as i32);
        e.PixelStorei(gl::UNPACK_ALIGNMENT, 1);
        e.TexImage2D(gl::TEXTURE_2D, 0, gl::RGBA as i32, texels.len() as i32, 1, 0, gl::RGBA, gl::UNSIGNED_BYTE, data.as_ptr() as *const _);
        e.Color4f(1.0, 1.0, 1.0, 1.0);
    }
}

/// A quad of the full height of the picture from `x0` to `x1` showing the texture coordinates `u0` .. `u1`.
fn strip_quad(rig: &Rig, x0: f32, x1: f32, u0: f32, u1: f32) {
    let e = &rig.emu;
    unsafe {
        e.Begin(gl::QUADS);
        e.TexCoord2f(u0, 0.0);
        e.Vertex3f(x0, 0.0, 0.0);
        e.TexCoord2f(u1, 0.0);
        e.Vertex3f(x1, 0.0, 0.0);
        e.TexCoord2f(u1, 1.0);
        e.Vertex3f(x1, 96.0, 0.0);
        e.TexCoord2f(u0, 1.0);
        e.Vertex3f(x0, 96.0, 0.0);
        e.End();
    }
}

/// F2b: a cut-out texture drawn by the emulator (an item's sprite, a pane): the left texel red, the right one transparent, the texel edge at x = 30.25.
fn emu_cutout_frame(rig: &Rig) -> Vec<u8> {
    rig.begin();
    rig.setup_2d();
    rig.world_begin();
    rig.setup_2d();
    strip_texture(rig, &[[255, 0, 0, 255], [255, 0, 0, 0]]);
    unsafe {
        rig.emu.Enable(gl::ALPHA_TEST);
        rig.emu.AlphaFunc(gl::GREATER, 0.1);
    }
    strip_quad(rig, 10.0, 50.5, 0.0, 1.0);
    rig.world_done();
    let p = rig.read();
    rig.end();
    p
}

#[test]
fn msaa_gives_the_texel_edge_of_an_emulated_cutout_a_soft_pixel_and_without_it_the_edge_is_hard() {
    let Some(off) = Rig::new(AaMode::Off) else { return };
    let p = emu_cutout_frame(&off);
    assert_eq!(px(&p, 29, 48)[..3], [255, 0, 0], "inside the opaque texel");
    assert_eq!(px(&p, 30, 48)[..3], [0, 0, 0], "the pixel whose centre is in the transparent texel is cut");
    assert_eq!(px(&p, 31, 48)[..3], [0, 0, 0]);
    off.finish();
    for want in [AaMode::Msaa(2), AaMode::Msaa(4), AaMode::Msaa(8)] {
        let Some(rig) = Rig::new(want) else { return };
        let p = emu_cutout_frame(&rig);
        assert_eq!(px(&p, 29, 48)[..3], [255, 0, 0], "{want:?}: inside the opaque texel");
        assert!(is_soft(px(&p, 30, 48)), "{want:?}: the edge pixel is partly covered: {:?}", px(&p, 30, 48));
        assert_eq!(px(&p, 31, 48)[..3], [0, 0, 0], "{want:?}: the transparent texel shows nothing");
        // the colour of the transparent texel never shows, and the quad's left edge (a polygon edge at x = 10) is as before
        assert_eq!(px(&p, 20, 48)[..3], [255, 0, 0]);
        assert_eq!(px(&p, 5, 48)[..3], [0, 0, 0]);
        rig.finish();
    }
}

#[test]
fn msaa_never_shows_a_wrong_tile_at_the_seam_of_two_emulated_quads() {
    // Tiles of an atlas: red | blue | green. Two quads meet at x = 40.3: the left shows the red tile, the right the green one. A pixel at the seam is
    // mixed of red and green only; a texture coordinate extrapolated to the pixel centre (outside the quad) would read the blue tile between them.
    for want in [AaMode::Off, AaMode::Msaa(2), AaMode::Msaa(4), AaMode::Msaa(8)] {
        let Some(rig) = Rig::new(want) else { return };
        rig.begin();
        rig.setup_2d();
        rig.world_begin();
        rig.setup_2d();
        strip_texture(&rig, &[[255, 0, 0, 255], [0, 0, 255, 255], [0, 255, 0, 255]]);
        strip_quad(&rig, 10.0, 40.3, 0.0, 1.0 / 3.0);
        strip_quad(&rig, 40.3, 80.0, 2.0 / 3.0, 1.0);
        rig.world_done();
        let p = rig.read();
        rig.end();
        for y in [10, 48, 80] {
            let wrong = (8..82).filter(|&x| px(&p, x, y)[2] != 0).count();
            assert_eq!(wrong, 0, "{want:?}: pixels with blue in row {y}");
        }
        assert_eq!(px(&p, 20, 48)[..3], [255, 0, 0]);
        assert_eq!(px(&p, 60, 48)[..3], [0, 255, 0]);
        rig.finish();
    }
}
