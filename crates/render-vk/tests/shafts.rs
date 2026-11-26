//! Light shafts (ATM-7), offscreen, validation layer on (0 errors, 0 warnings, leaks at destruction included). Needs a Vulkan device: on the VM that is Mesa
//! lavapipe. Skipping works as in `tests/aa.rs`, whose rig this one copies.
//!
//! The world is what is drawn between `Emu::world_begin_with` and `Emu::world_end`. The pictures are small: a black sky (the cleared depth) with a flat grey
//! triangle in front of it (the "trees": it writes depth, so the sky test fails there).

#![cfg(feature = "gl-stub")]

use std::sync::{Arc, Mutex};

use render_gl::gl::{self, GlApi};
use render_vk::emu::{Emu, EmuOptions};
use render_vk::instance::Counters;
use render_vk::post::shafts::ShaftParams;
use render_vk::post::AaMode;
use render_vk::terrain::Terrain;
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
    terrain: Arc<Terrain>,
    counters: Arc<Counters>,
}

impl Rig {
    /// A renderer; None (skipped) without a Vulkan device.
    fn new() -> Option<Rig> {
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
        let counters = r.device().instance().counters();
        let terrain = Arc::new(Terrain::new(r.device().clone()).expect("terrain"));
        r.set_world_pass(terrain.clone());
        terrain.set_atlas(32, 32, vec![255u8; 32 * 32 * 4]);
        let r = Arc::new(Mutex::new(r));
        let emu = Arc::new(Emu::with_options(&r, EmuOptions::default()).expect("the emulator"));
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

    /// A triangle in the current colour, writing depth (the depth test is on).
    fn triangle(&self, a: [f32; 2], b: [f32; 2], c: [f32; 2]) {
        let e = &self.emu;
        unsafe {
            e.Enable(gl::DEPTH_TEST);
            e.Begin(gl::TRIANGLES);
            for p in [a, b, c] {
                e.Vertex3f(p[0], p[1], 0.0);
            }
            e.End();
            e.Disable(gl::DEPTH_TEST);
        }
    }

    fn color(&self, c: [f32; 3]) {
        unsafe { self.emu.Color4f(c[0], c[1], c[2], 1.0) };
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

/// The light, near the top of the picture, in the middle.
fn light() -> ShaftParams {
    ShaftParams { light_uv: [0.5, 0.1], color: [1.0, 1.0, 1.0], aspect: W as f32 / H as f32 }
}

/// What a frame of the world does around the shafts.
enum Mode {
    /// No world bracket at all.
    Plain,
    /// The bracket with the shafts not asked for (`shafts: false`) but a request queued: nothing may happen.
    Off,
    /// The bracket with the shafts asked for and no light this frame.
    OnNoLight,
    /// The bracket with the shafts asked for and the light of [`light`].
    On,
}

/// A world of black sky and a grey triangle (`tree`) in the way of the light for the pixels below it.
fn frame(rig: &Rig, mode: &Mode, tree: bool) -> Vec<u8> {
    rig.begin();
    rig.setup_2d();
    match mode {
        Mode::Plain => {}
        Mode::Off => {
            rig.emu.shafts_frame(Some(light()));
            rig.world_begin(false);
        }
        Mode::OnNoLight => {
            rig.emu.shafts_frame(None);
            rig.world_begin(true);
        }
        Mode::On => {
            rig.emu.shafts_frame(Some(light()));
            rig.world_begin(true);
        }
    }
    if !matches!(mode, Mode::Plain) {
        rig.setup_2d();
    }
    if tree {
        rig.color([0.2, 0.2, 0.2]);
        // (GL coordinates, y up: picture rows 19 to 43 from the top, right under the light)
        rig.triangle([24.0, 53.0], [104.0, 53.0], [64.0, 78.0]);
    }
    if !matches!(mode, Mode::Plain) {
        rig.world_done();
    }
    let p = rig.read();
    rig.end();
    p
}

impl Rig {
    fn world_begin(&self, shafts: bool) {
        self.emu.world_begin_with(100, AaMode::Off, shafts);
    }

    fn world_done(&self) {
        self.emu.world_end(render_vk::emu::world_target::Upscaler::Nearest);
    }
}

#[test]
fn with_the_shafts_off_the_frame_is_the_plain_frame() {
    let Some(rig) = Rig::new() else { return };
    let plain = frame(&rig, &Mode::Plain, true);
    // the shafts not asked for: the request is ignored, no world target is brought in
    assert_eq!(plain, frame(&rig, &Mode::Off, true), "a queued request without `shafts` changes nothing");
    // a sanity check of the scene: the triangle is grey, the sky black
    assert_eq!(px(&plain, 64, 30)[..3], [51, 51, 51]);
    assert_eq!(px(&plain, 5, 5)[..3], [0, 0, 0]);
    rig.finish();
}

#[test]
fn the_world_target_with_no_light_this_frame_is_copied_over_the_frame_unchanged() {
    let Some(rig) = Rig::new() else { return };
    let plain = frame(&rig, &Mode::Plain, true);
    let copied = frame(&rig, &Mode::OnNoLight, true);
    assert_eq!(plain, copied, "no light: no pass, and the 1:1 copy of the world target is exact");
    // (the second frame reuses the targets)
    assert_eq!(plain, frame(&rig, &Mode::OnNoLight, true));
    rig.finish();
}

#[test]
fn the_shafts_light_the_sky_near_the_light_and_never_darken_anything() {
    let Some(rig) = Rig::new() else { return };
    let plain = frame(&rig, &Mode::Plain, false);
    let on = frame(&rig, &Mode::On, false);
    let mut brighter = 0;
    for y in 0..H {
        for x in 0..W {
            let (a, b) = (px(&plain, x, y), px(&on, x, y));
            assert!((0..3).all(|c| b[c] >= a[c]), "pixel {x},{y} got darker: {a:?} -> {b:?}");
            if b[0] > a[0] {
                brighter += 1;
            }
        }
    }
    assert!(brighter > (W * H) / 8, "only {brighter} pixels got light");
    // right under the light the sky is bright; the far corner gets the rays too (the whole line to the light is sky) but fainter
    assert!(px(&on, 64, 14)[0] > 50, "{:?}", px(&on, 64, 14));
    assert!(px(&on, 2, 92)[0] < px(&on, 64, 14)[0] / 2, "the far corner: {:?}", px(&on, 2, 92));
    // the light is tinted by its colour: white here, so the channels agree
    let c = px(&on, 64, 14);
    assert!(c[0].abs_diff(c[1]) <= 1 && c[0].abs_diff(c[2]) <= 1, "{c:?}");
    // a second frame is the same picture (the working image is rebuilt, nothing is kept)
    assert_eq!(on, frame(&rig, &Mode::On, false));
    rig.finish();
}

#[test]
fn a_tree_in_front_of_the_light_blocks_the_shafts_behind_it_and_takes_none_itself() {
    let Some(rig) = Rig::new() else { return };
    let open = frame(&rig, &Mode::On, false);
    let shaded = frame(&rig, &Mode::On, true);
    let plain_tree = frame(&rig, &Mode::Plain, true);
    // the pixel under the tree, straight below the light: the rays to it cross the tree
    let (below_open, below_shaded) = (px(&open, 64, 70)[0], px(&shaded, 64, 70)[0]);
    assert!(below_open > below_shaded, "open sky {below_open}, behind the tree {below_shaded}");
    // the tree itself is in front of the air: its grey is the plain frame's, give or take a level of the faint air in front of it
    let (t_on, t_plain) = (px(&shaded, 64, 30), px(&plain_tree, 64, 30));
    assert!((0..3).all(|c| t_on[c].abs_diff(t_plain[c]) <= 2), "tree pixel {t_on:?} against {t_plain:?}");
    rig.finish();
}

#[test]
fn a_light_off_the_picture_still_draws_and_the_validation_layer_has_nothing_to_say() {
    let Some(rig) = Rig::new() else { return };
    rig.begin();
    rig.setup_2d();
    // (a light just beyond the top edge: its rays come in; the frame ends with the scope still open: the end of the frame closes it)
    rig.emu.shafts_frame(Some(ShaftParams { light_uv: [0.3, -0.1], color: [1.0, 0.5, 0.2], aspect: W as f32 / H as f32 }));
    rig.world_begin(true);
    rig.setup_2d();
    rig.end();
    rig.finish();
}
