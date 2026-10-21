//! Native passes inside the GL emulator's frame (VK7b): the terrain and the particles are recorded where the game draws them, between emulated
//! draws, over the same reverse-Z depth buffer, with the Khronos validation layer on (0 errors, 0 warnings, leaks at destruction included).
//! Needs a Vulkan device: on the GCP VM that is Mesa lavapipe. Skipping works as in `tests/frame.rs`.

#![cfg(feature = "gl-stub")]

use std::sync::{Arc, Mutex};

use render_gl::gl::{self, GlApi};
use render_vk::emu::{Emu, EmuOptions};
use render_vk::instance::Counters;
use render_vk::particles::{Batch, Fog as PFog, FrameState, Instance, ParticlePass, Shape, TextureSlot, View};
use render_vk::terrain::{compact, CompactLayer, Fog, FogMode, PassParams, Terrain};
use render_vk::{PresentWant, Renderer, RendererOptions, VkError};

const W: u32 = 128;
const H: u32 = 96;
const WHITE: u32 = 0xFFFF_FFFF;

/// `MC_EMU_THREAD=1`: the emulators of these tests run threaded (`emu_thread`; the VM runs the suite both ways).
fn emu_thread() -> bool {
    std::env::var("MC_EMU_THREAD").is_ok_and(|v| v.trim() == "1")
}

fn vulkan_required() -> bool {
    std::env::var("MC_VK_REQUIRE").is_ok_and(|v| v == "1")
        || ["/usr/share/vulkan/icd.d/lvp_icd.json", "/etc/vulkan/icd.d/lvp_icd.json"].iter().any(|p| std::path::Path::new(p).exists())
}

struct Rig {
    r: Arc<Mutex<Renderer>>,
    emu: Arc<Emu>,
    terrain: Arc<Terrain>,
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

const IDENTITY: [f32; 16] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
const CAM: (f64, f64, f64) = (8.0, 8.0, 30.0);
const RED_UV: [f32; 2] = [0.25, 0.25];
const GREEN_UV: [f32; 2] = [0.75, 0.25];

impl Rig {
    fn new() -> Option<Rig> {
        Rig::new_with(false)
    }

    /// `gpu`: the terrain makes its opaque draw lists on the GPU (VK11); None (skipped) on a device without `drawIndirectCount`.
    fn new_with(gpu: bool) -> Option<Rig> {
        let opts = RendererOptions { validation: true, gpu_timer: false, want: PresentWant::Vsync };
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
        let terrain = Arc::new(Terrain::new(r.device().clone()).expect("terrain"));
        terrain.set_gpu_culling(gpu);
        if gpu && !terrain.gpu_culling_active() {
            assert!(!vulkan_required(), "drawIndirectCount is required here but missing");
            eprintln!("SKIPPED: no drawIndirectCount");
            return None;
        }
        r.set_world_pass(terrain.clone());
        // the atlas: 32 x 32, quadrants red, green (top row), blue, transparent (bottom row)
        let mut rgba = vec![0u8; 32 * 32 * 4];
        for y in 0..32usize {
            for x in 0..32usize {
                let c: [u8; 4] = match (x / 16, y / 16) {
                    (0, 0) => [255, 0, 0, 255],
                    (1, 0) => [0, 255, 0, 255],
                    (0, 1) => [0, 0, 255, 255],
                    _ => [0, 0, 0, 0],
                };
                rgba[(y * 32 + x) * 4..(y * 32 + x) * 4 + 4].copy_from_slice(&c);
            }
        }
        terrain.set_atlas(32, 32, rgba);
        let r = Arc::new(Mutex::new(r));
        let emu = Arc::new(Emu::with_options(&r, EmuOptions { thread: emu_thread(), ..EmuOptions::default() }).expect("the emulator"));
        r.lock().unwrap().set_client(emu.clone());
        Some(Rig { r, emu, terrain, counters })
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

    /// GL setup of the 3D scene: viewport, the perspective, identity modelview, depth test, black clear.
    fn setup_3d(&self) {
        self.setup_3d_with(&IDENTITY);
    }

    fn setup_3d_with(&self, modelview: &[f32; 16]) {
        let e = &self.emu;
        let proj = perspective(70.0, W as f32 / H as f32, 0.05, 256.0);
        unsafe {
            e.Viewport(0, 0, W as i32, H as i32);
            e.MatrixMode(gl::PROJECTION);
            e.LoadIdentity();
            e.MultMatrixf(proj.as_ptr());
            e.MatrixMode(gl::MODELVIEW);
            e.LoadIdentity();
            e.MultMatrixf(modelview.as_ptr());
            e.ClearColor(0.0, 0.0, 0.0, 1.0);
            e.ClearDepth(1.0);
            e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
            e.Enable(gl::DEPTH_TEST);
            e.DepthFunc(gl::LEQUAL);
        }
    }

    /// An emulated quad of half size `half` round the view axis at camera-relative depth `-dist`, in `rgb`.
    fn gl_quad(&self, half: f32, dist: f32, rgb: [f32; 3]) {
        self.gl_quad_at(half, -dist, rgb);
    }

    /// An emulated quad of half size `half` in the plane `z`.
    fn gl_quad_at(&self, half: f32, z: f32, rgb: [f32; 3]) {
        let e = &self.emu;
        unsafe {
            e.Color4f(rgb[0], rgb[1], rgb[2], 1.0);
            e.Begin(gl::QUADS);
            e.Vertex3f(-half, -half, z);
            e.Vertex3f(half, -half, z);
            e.Vertex3f(half, half, z);
            e.Vertex3f(-half, half, z);
            e.End();
        }
    }

    /// The terrain pass of layer 0 over `handles`, recorded now.
    fn terrain_pass(&self, handles: &[u32]) {
        self.terrain_pass_of(0, handles);
    }

    fn terrain_pass_of(&self, layer: usize, handles: &[u32]) {
        let p = PassParams {
            layer,
            depth_only: false,
            cam: CAM,
            proj: perspective(70.0, W as f32 / H as f32, 0.05, 256.0),
            model_view: IDENTITY,
            fog: Fog { mode: FogMode::Off, start: 0.0, end: 0.0, density: 0.0, color: [0.0; 3], radial: false },
            alpha_ref: 0.1,
            lightmap: [WHITE; 256],
        };
        let t = &self.terrain;
        let done = self.emu.native_pass(|nf| t.draw_pass_in_frame(nf, p, handles));
        assert!(done.is_some(), "a frame is in progress");
    }

    fn finish(self) {
        let Rig { r, emu, terrain, counters } = self;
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

#[track_caller]
fn expect_px(p: &[u8], x: u32, y: u32, want: [u8; 3]) {
    let got = px(p, x, y);
    assert!((0..3).all(|i| (i32::from(got[i]) - i32::from(want[i])).abs() <= 2), "pixel ({x}, {y}): {got:?}, wanted {want:?}");
}

/// A vanilla-layout vertex: position, uv, rgba, lightmap coordinate (block, sky).
fn vert(p: [f32; 3], uv: [f32; 2], rgba: [u8; 4]) -> [u32; 8] {
    [p[0].to_bits(), p[1].to_bits(), p[2].to_bits(), uv[0].to_bits(), uv[1].to_bits(), u32::from_le_bytes(rgba), 0, 0]
}

/// A quad in the plane z = `z`, x and y ranges, facing +z.
fn rect_quad(x: (f32, f32), y: (f32, f32), z: f32, uv: [f32; 2]) -> Option<Arc<CompactLayer>> {
    rect_quad_rgba(x, y, z, uv, [255; 4])
}

fn rect_quad_rgba(x: (f32, f32), y: (f32, f32), z: f32, uv: [f32; 2], rgba: [u8; 4]) -> Option<Arc<CompactLayer>> {
    let words: Vec<u32> = [[x.0, y.0], [x.1, y.0], [x.1, y.1], [x.0, y.1]].iter().flat_map(|c| vert([c[0], c[1], z], uv, rgba)).collect();
    let n = words.len() / 8;
    Some(Arc::new(compact(&words, n as i32, 7, true, true, true)))
}

const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const YELLOW: [u8; 3] = [255, 255, 0];

/// Blue far behind, the terrain's red quad (4 blocks half size, 22 deep: 12.5 px round the middle), a nearer green quad drawn after
/// it and a yellow one behind it drawn after it too.
fn scene_around_a_terrain_pass(rig: &Rig, handle: u32) {
    rig.gl_quad(30.0, 40.0, [0.0, 0.0, 1.0]);
    rig.terrain_pass(&[handle]);
    rig.gl_quad(1.0, 10.0, [0.0, 1.0, 0.0]);
    rig.gl_quad(8.0, 30.0, [1.0, 1.0, 0.0]);
}

fn check_scene_around_a_terrain_pass(p: &[u8]) {
    // the middle: the nearer emulated quad over the terrain
    expect_px(p, 64, 48, GREEN);
    // between the green quad (7 px) and the terrain quad's edge (12.5 px): the terrain over the earlier blue and the later, farther yellow
    expect_px(p, 74, 48, RED);
    expect_px(p, 64, 48 - 10, RED);
    // between the terrain quad (12.5 px) and the yellow quad's edge (18 px): the later quad over the blue one behind it
    expect_px(p, 64 + 15, 48, YELLOW);
    // beyond the yellow quad: only the blue one; the corners are the clear colour
    expect_px(p, 64 + 22, 48, BLUE);
    expect_px(p, 1, 1, [0, 0, 0]);
}

fn a_terrain_pass_sits_among_the_emulated_draws_with_their_depth_body(gpu: bool) {
    let Some(rig) = Rig::new_with(gpu) else { return };
    let h = rig.terrain.upload_section((0, 0, 0), 0, [rect_quad((4.0, 12.0), (4.0, 12.0), 8.0, RED_UV), None]);
    assert!(h[0] != 0, "{h:?}");
    rig.begin();
    rig.setup_3d();
    scene_around_a_terrain_pass(&rig, h[0]);
    check_scene_around_a_terrain_pass(&rig.read());
    rig.end();
    // the next frame again (the cursors and the slots start over)
    rig.begin();
    rig.setup_3d();
    scene_around_a_terrain_pass(&rig, h[0]);
    check_scene_around_a_terrain_pass(&rig.read());
    rig.end();
    rig.finish();
}

#[test]
fn a_terrain_pass_sits_among_the_emulated_draws_with_their_depth() {
    a_terrain_pass_sits_among_the_emulated_draws_with_their_depth_body(false);
}

#[test]
fn a_terrain_pass_sits_among_the_emulated_draws_with_their_depth_with_the_gpu_culling() {
    a_terrain_pass_sits_among_the_emulated_draws_with_their_depth_body(true);
}

fn passes_after_a_mid_frame_readback_draw_over_what_was_read_body(gpu: bool) {
    let Some(rig) = Rig::new_with(gpu) else { return };
    let a = rig.terrain.upload_section((0, 0, 0), 0, [rect_quad((4.0, 12.0), (4.0, 12.0), 8.0, RED_UV), None]);
    // a second section to the right, nearer
    let b = rig.terrain.upload_section((1, 0, 0), 0, [rect_quad((0.5, 2.5), (4.0, 12.0), 12.0, GREEN_UV), None]);
    rig.begin();
    rig.setup_3d();
    rig.terrain_pass(&[a[0]]);
    let first = rig.read();
    expect_px(&first, 64, 48, RED);
    // the second section is not in the picture yet: where it will be it is the clear colour
    let x_green = 100;
    expect_px(&first, x_green, 48, [0, 0, 0]);
    rig.terrain_pass(&[b[0]]);
    let second = rig.read();
    expect_px(&second, 64, 48, RED);
    expect_px(&second, x_green, 48, GREEN);
    // each pass drew once: the second recording starts after the first pass
    let st = rig.terrain.stats();
    assert_eq!((st.passes, st.draws), (2, 2));
    rig.end();
    rig.finish();
}

#[test]
fn passes_after_a_mid_frame_readback_draw_over_what_was_read() {
    passes_after_a_mid_frame_readback_draw_over_what_was_read_body(false);
}

#[test]
fn passes_after_a_mid_frame_readback_draw_over_what_was_read_with_the_gpu_culling() {
    passes_after_a_mid_frame_readback_draw_over_what_was_read_body(true);
}

fn a_section_uploaded_after_the_first_pass_of_the_frame_is_drawn_the_next_frame_body(gpu: bool) {
    let Some(rig) = Rig::new_with(gpu) else { return };
    let a = rig.terrain.upload_section((0, 0, 0), 0, [rect_quad((4.0, 12.0), (4.0, 12.0), 8.0, RED_UV), None]);
    rig.begin();
    rig.setup_3d();
    rig.terrain_pass(&[a[0]]);
    // uploaded now: its vertices are not in the arena yet, so a pass that names it skips it
    let b = rig.terrain.upload_section((1, 0, 0), 0, [rect_quad((0.5, 2.5), (4.0, 12.0), 12.0, GREEN_UV), None]);
    rig.terrain_pass(&[a[0], b[0]]);
    let x_green = 100;
    let p = rig.read();
    expect_px(&p, 64, 48, RED);
    expect_px(&p, x_green, 48, [0, 0, 0]);
    // the first pass drew `a`; the second drew `a` and skipped `b`
    let st = rig.terrain.stats();
    assert_eq!((st.passes, st.draws), (2, 2));
    rig.end();
    rig.begin();
    rig.setup_3d();
    rig.terrain_pass(&[a[0], b[0]]);
    let p = rig.read();
    expect_px(&p, 64, 48, RED);
    expect_px(&p, x_green, 48, GREEN);
    rig.end();
    rig.finish();
}

#[test]
fn a_section_uploaded_after_the_first_pass_of_the_frame_is_drawn_the_next_frame() {
    a_section_uploaded_after_the_first_pass_of_the_frame_is_drawn_the_next_frame_body(false);
}

#[test]
fn a_section_uploaded_after_the_first_pass_of_the_frame_is_drawn_the_next_frame_with_the_gpu_culling() {
    a_section_uploaded_after_the_first_pass_of_the_frame_is_drawn_the_next_frame_body(true);
}

fn a_translucent_pass_is_blended_once_whatever_passes_come_after_it_body(gpu: bool) {
    let Some(rig) = Rig::new_with(gpu) else { return };
    let a = rig.terrain.upload_section((0, 0, 0), 0, [rect_quad((4.0, 12.0), (4.0, 12.0), 8.0, RED_UV), None]);
    // a red quad at half alpha in the translucent layer, to the right
    let t = rig.terrain.upload_section((1, 0, 0), 0, [None, rect_quad_rgba((0.5, 2.5), (4.0, 12.0), 12.0, RED_UV, [255, 255, 255, 128])]);
    assert!(t[0] == 0 && t[1] != 0, "{t:?}");
    rig.begin();
    rig.setup_3d();
    rig.terrain_pass(&[a[0]]);
    rig.terrain_pass_of(1, &[t[1]]);
    // an opaque pass after it: the passes already drawn are not drawn again
    rig.terrain_pass(&[a[0]]);
    let p = rig.read();
    expect_px(&p, 64, 48, RED);
    // half of the red over the black clear colour, once (twice would be three quarters)
    expect_px(&p, 100, 48, [128, 0, 0]);
    rig.end();
    rig.finish();
}

#[test]
fn a_translucent_pass_is_blended_once_whatever_passes_come_after_it() {
    a_translucent_pass_is_blended_once_whatever_passes_come_after_it_body(false);
}

#[test]
fn a_translucent_pass_is_blended_once_whatever_passes_come_after_it_with_the_gpu_culling() {
    a_translucent_pass_is_blended_once_whatever_passes_come_after_it_body(true);
}

#[test]
fn a_native_pass_without_a_frame_is_refused() {
    let Some(rig) = Rig::new() else { return };
    assert!(rig.emu.native_pass(|_| ()).is_none());
    rig.begin();
    assert!(rig.emu.native_pass(|_| 7).is_some_and(|v| v == 7));
    rig.end();
    assert!(rig.emu.native_pass(|_| ()).is_none());
    rig.finish();
}

#[test]
fn particles_sit_among_the_emulated_draws_with_their_depth() {
    let Some(rig) = Rig::new() else { return };
    let mut pass = {
        let r = rig.r.lock().unwrap();
        ParticlePass::new(r.device(), r.color_format(), render_vk::frame::DEPTH_FORMAT, r.frames_in_flight()).expect("particle pass")
    };
    // a 2 x 2 texture: red green / blue yellow
    pass.upload_texture(TextureSlot::Sheet, 2, 2, &[255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 0, 255], false).expect("texture");
    // the game's camera at yaw 0 and pitch 0: a half turn about y (it looks along +z)
    let half_turn: [f32; 16] = [-1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
    let state = FrameState {
        modelview: half_turn,
        projection: perspective(70.0, W as f32 / H as f32, 0.05, 256.0),
        // yaw 0, pitch 0 of `Camera.setup`: the billboard faces +z
        view: View { dx: 1.0, dy: 1.0, dz: 0.0, forwards: 0.0, sideways: 0.0 },
        fog: PFog::OFF,
        lightmap: [WHITE; 256],
        current_light: 0,
    };
    let mut batch = Batch::default();
    // camera-relative, 10 deep, half size 2: about 14 px either side of the middle
    batch.push(TextureSlot::Sheet, Instance::new([0.0, 0.0, 10.0], 2.0, [1.0, 0.0, 0.0, 1.0], [255; 4], Some(0), Shape::Billboard));
    rig.begin();
    rig.setup_3d_with(&half_turn);
    // far behind the particle
    rig.gl_quad_at(30.0, 40.0, [0.0, 0.0, 1.0]);
    let done = rig.emu.native_pass(|nf| pass.record(nf.cmd, nf.target.slot, nf.target.extent, &state, &batch));
    assert!(matches!(done, Some(Ok(_))), "{done:?}");
    // a small nearer quad over the middle of the particle, drawn after it
    rig.gl_quad_at(0.5, 5.0, [1.0, 0.0, 1.0]);
    let p = rig.read();
    // the quarters of the particle's texture, upright
    expect_px(&p, 64 - 9, 48 - 9, RED);
    expect_px(&p, 64 + 9, 48 - 9, GREEN);
    expect_px(&p, 64 - 9, 48 + 9, BLUE);
    expect_px(&p, 64 + 9, 48 + 9, YELLOW);
    // the emulated quad nearer than the particle covers its middle
    expect_px(&p, 64, 48, [255, 0, 255]);
    // outside the particle the blue quad behind it
    expect_px(&p, 64 + 30, 48, BLUE);
    rig.end();
    drop(pass);
    rig.finish();
}
