//! FSR 1 and Sharp Bilinear (LOWEND-4): the world drawn into a smaller target and stretched over the frame by EASU + RCAS (`Upscaler::Fsr`) or by
//! RCAS over bilinear taps (`Upscaler::SharpBilinear`), the GUI native. Offscreen, with the validation layer on (0 errors, 0 warnings, leaks at
//! destruction included). Needs a Vulkan device: on the VM that is Mesa lavapipe. Skipping works as in `tests/emu.rs`.

#![cfg(feature = "gl-stub")]

use std::sync::{Arc, Mutex};

use render_gl::gl::{self, GlApi};
use render_vk::emu::world_target::Upscaler;
use render_vk::emu::{Emu, EmuOptions};
use render_vk::instance::Counters;
use render_vk::post::AaMode;
use render_vk::{PresentWant, Renderer, RendererOptions, VkError};

fn emu_thread() -> bool {
    std::env::var("MC_EMU_THREAD").is_ok_and(|v| v.trim() == "1")
}

fn vulkan_required() -> bool {
    std::env::var("MC_VK_REQUIRE").is_ok_and(|v| v == "1")
        || ["/usr/share/vulkan/icd.d/lvp_icd.json", "/etc/vulkan/icd.d/lvp_icd.json"].iter().any(|p| std::path::Path::new(p).exists())
}

struct Pixels {
    w: usize,
    h: usize,
    rgba: Vec<u8>,
}

impl Pixels {
    /// GL's layout: row 0 is the bottom.
    fn at(&self, x: usize, y: usize) -> [u8; 4] {
        let i = (y * self.w + x) * 4;
        [self.rgba[i], self.rgba[i + 1], self.rgba[i + 2], self.rgba[i + 3]]
    }
}

struct Rig {
    r: Arc<Mutex<Renderer>>,
    emu: Arc<Emu>,
    counters: Arc<Counters>,
    w: usize,
    h: usize,
}

impl Rig {
    fn new(w: u32, h: u32, thread: bool) -> Option<Rig> {
        let opts = RendererOptions { validation: true, gpu_timer: false, want: PresentWant::Vsync, hdr: false };
        let r = match Renderer::new_offscreen(w, h, &opts) {
            Ok(r) => r,
            Err(e @ (VkError::Load(_) | VkError::NoDevice | VkError::ValidationUnavailable(_) | VkError::Unsupported(_))) => {
                assert!(!vulkan_required(), "Vulkan is required here but unusable: {e}");
                eprintln!("SKIPPED: {e}");
                return None;
            }
            Err(e) => panic!("renderer: {e}"),
        };
        let counters = r.device().instance().counters();
        let r = Arc::new(Mutex::new(r));
        let emu = Arc::new(Emu::with_options(&r, EmuOptions { thread: thread || emu_thread(), ..EmuOptions::default() }).expect("the emulator"));
        r.lock().unwrap().set_client(emu.clone());
        Some(Rig { r, emu, counters, w: w as usize, h: h as usize })
    }

    fn begin(&self) {
        assert!(self.r.lock().unwrap().begin_frame().expect("begin_frame"));
    }

    fn end(&self) {
        self.r.lock().unwrap().end_frame().expect("end_frame");
    }

    fn read(&self) -> Pixels {
        let mut buf = vec![0u8; self.w * self.h * 4];
        unsafe {
            self.emu.PixelStorei(gl::PACK_ALIGNMENT, 1);
            self.emu.ReadPixels(0, 0, self.w as i32, self.h as i32, gl::RGBA, gl::UNSIGNED_BYTE, buf.as_mut_ptr() as *mut _);
        }
        Pixels { w: self.w, h: self.h, rgba: buf }
    }

    /// What the game does at the top of the world and of the GUI: the full-window viewport, a y-up projection of one unit a pixel, a black clear.
    fn setup_2d(&self) {
        let e = &self.emu;
        unsafe {
            e.Viewport(0, 0, self.w as i32, self.h as i32);
            e.MatrixMode(gl::PROJECTION);
            e.LoadIdentity();
            e.Ortho(0.0, self.w as f64, 0.0, self.h as f64, -10.0, 10.0);
            e.MatrixMode(gl::MODELVIEW);
            e.LoadIdentity();
            e.ClearColor(0.0, 0.0, 0.0, 1.0);
            e.ClearDepth(1.0);
            e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
        }
    }

    /// The GUI's state: the whole-window viewport again (the game sets it after the world), a fresh projection and a depth clear.
    fn setup_2d_gui(&self) {
        let e = &self.emu;
        unsafe {
            e.Viewport(0, 0, self.w as i32, self.h as i32);
            e.MatrixMode(gl::PROJECTION);
            e.LoadIdentity();
            e.Ortho(0.0, self.w as f64, 0.0, self.h as f64, -10.0, 10.0);
            e.MatrixMode(gl::MODELVIEW);
            e.LoadIdentity();
            e.Clear(gl::DEPTH_BUFFER_BIT);
        }
    }

    fn quad(&self, c: [f32; 3], x0: f32, y0: f32, x1: f32, y1: f32) {
        let e = &self.emu;
        unsafe {
            e.Color4f(c[0], c[1], c[2], 1.0);
            e.Begin(gl::QUADS);
            e.Vertex3f(x0, y0, 0.0);
            e.Vertex3f(x1, y0, 0.0);
            e.Vertex3f(x1, y1, 0.0);
            e.Vertex3f(x0, y1, 0.0);
            e.End();
        }
    }

    /// One frame: `scene` draws the world (in frame units, which the world target scales), `upscaler` stretches it, the picture is read back.
    fn frame(&self, percent: u32, upscaler: Upscaler, scene: impl Fn(&Rig)) -> Pixels {
        self.begin();
        self.setup_2d();
        self.emu.world_begin(percent, AaMode::Off);
        self.setup_2d();
        scene(self);
        self.emu.world_end(upscaler);
        let p = self.read();
        self.end();
        p
    }

    fn finish(self) {
        let Rig { r, emu, counters, .. } = self;
        drop(r);
        drop(emu);
        assert_eq!((counters.errors(), counters.warnings()), (0, 0), "{:?}", counters.messages());
    }
}

const GREEN: [f32; 3] = [0.0, 1.0, 0.0];
const RED: [f32; 3] = [1.0, 0.0, 0.0];
const WHITE: [f32; 3] = [1.0, 1.0, 1.0];

/// How far a pixel is from the wanted colour (the largest channel difference).
fn off(got: [u8; 4], want: [f32; 3]) -> i32 {
    (0..3).map(|i| (i32::from(got[i]) - (want[i] * 255.0).round() as i32).abs()).max().unwrap()
}

#[track_caller]
fn expect_px(p: &Pixels, x: usize, y: usize, want: [f32; 3], tolerance: i32) {
    let got = p.at(x, y);
    assert!(off(got, want) <= tolerance, "pixel ({x}, {y}): {got:?}, wanted {want:?} +-{tolerance}");
}

fn upscalers() -> [(&'static str, Upscaler); 6] {
    [
        ("sharp 50", Upscaler::SharpBilinear(50)),
        ("sharp 100", Upscaler::SharpBilinear(100)),
        ("fsr 0", Upscaler::Fsr(0)),
        ("fsr 50", Upscaler::Fsr(50)),
        ("fsr 100", Upscaler::Fsr(100)),
        ("bilinear", Upscaler::Bilinear),
    ]
}

/// A flat picture stays that colour whatever the upscaler (a kernel's weights sum to one; the sharpening has no neighbour to differ from).
fn flat_scene(thread: bool) {
    let Some(rig) = Rig::new(32, 32, thread) else { return };
    for (name, up) in upscalers() {
        for percent in [50, 75] {
            let p = rig.frame(percent, up, |r| r.quad([0.2, 0.6, 0.9], 0.0, 0.0, 32.0, 32.0));
            for y in 0..32 {
                for x in 0..32 {
                    let got = p.at(x, y);
                    assert!(off(got, [0.2, 0.6, 0.9]) <= 2 && got[3] == 255, "{name} at {percent} %: pixel ({x}, {y}) is {got:?}");
                }
            }
        }
    }
    rig.finish();
}

#[test]
fn a_flat_picture_stays_flat() {
    flat_scene(false);
}

#[test]
fn a_flat_picture_stays_flat_on_the_render_thread() {
    flat_scene(true);
}

/// Where things land: a green block 4 world texels wide (frame x 8..16) in the upper half and a red one 2 texels wide in the lower right; EASU's
/// 12 taps are gathered in a fixed order, and a swapped quad would move or mirror them.
fn placement_scene(thread: bool) {
    let Some(rig) = Rig::new(32, 32, thread) else { return };
    for (name, up) in upscalers() {
        let p = rig.frame(50, up, |r| {
            r.quad(GREEN, 8.0, 20.0, 16.0, 28.0);
            r.quad(RED, 20.0, 4.0, 24.0, 12.0);
        });
        // the inside of the blocks (GL's rows run up from the bottom)
        for (x, y) in [(10, 22), (12, 24), (13, 25), (11, 26)] {
            expect_px(&p, x, y, GREEN, 6);
        }
        for (x, y) in [(21, 6), (22, 8), (22, 9), (21, 10)] {
            expect_px(&p, x, y, RED, 6);
        }
        // the empty parts are black, and the blocks are not mirrored or moved by a texel or more
        for (x, y) in [(2, 2), (29, 29), (2, 29), (29, 2), (12, 12), (22, 22), (4, 24), (18, 24), (12, 18), (12, 30), (17, 8), (27, 8), (22, 2), (22, 14)] {
            expect_px(&p, x, y, [0.0, 0.0, 0.0], 12);
        }
        // the edges lie within a pixel of the block: a pixel two inside is the colour, two outside is black
        // (the first pixel inside an edge is a quarter blend at most: bilinear's 191)
        expect_px(&p, 9, 24, GREEN, 70);
        expect_px(&p, 6, 24, [0.0; 3], 40);
        expect_px(&p, 14, 24, GREEN, 70);
        expect_px(&p, 17, 24, [0.0; 3], 40);
        expect_px(&p, 12, 21, GREEN, 70);
        expect_px(&p, 12, 18, [0.0; 3], 40);
        expect_px(&p, 12, 26, GREEN, 70);
        expect_px(&p, 12, 30, [0.0; 3], 40);
        // no channel that the blocks do not have shows up in the middle of one
        assert!(p.at(12, 24)[0] <= 6 && p.at(12, 24)[2] <= 6, "{name}: {:?}", p.at(12, 24));
        assert!(p.at(22, 8)[1] <= 6 && p.at(22, 8)[2] <= 6, "{name}: {:?}", p.at(22, 8));
    }
    rig.finish();
}

#[test]
fn blocks_land_where_the_world_drew_them() {
    placement_scene(false);
}

#[test]
fn blocks_land_where_the_world_drew_them_on_the_render_thread() {
    placement_scene(true);
}

/// How hard a row steps from the dark grey to the light grey around column `at`: the sum over `at - 4 .. at + 4` of the distance of the red
/// channel from the middle. A softer edge (more pixels in between) has the smaller sum.
fn step_hardness(p: &Pixels, row: usize, at: usize) -> i32 {
    (at - 4..at + 4).map(|x| (i32::from(p.at(x, row)[0]) - 128).abs()).sum()
}

/// EASU and the sharpening make a step harder than bilinear does (RCAS cannot darken a black pixel, so the step is between two greys), and
/// the flat parts on either side stay as they were.
#[test]
fn a_step_is_harder_than_bilinear() {
    let Some(rig) = Rig::new(32, 32, false) else { return };
    let scene = |r: &Rig| {
        r.quad([0.25; 3], 0.0, 0.0, 32.0, 32.0);
        r.quad([0.75; 3], 16.0, 0.0, 32.0, 32.0);
    };
    let bilinear = rig.frame(50, Upscaler::Bilinear, scene);
    let base = step_hardness(&bilinear, 16, 16);
    for (name, up) in upscalers() {
        let p = rig.frame(50, up, scene);
        let hard = step_hardness(&p, 16, 16);
        eprintln!("{name}: hardness {hard} (bilinear {base})");
        if name != "bilinear" {
            assert!(hard > base, "{name}: {hard} is not harder than bilinear's {base}");
        }
        let row: Vec<i32> = (0..32).map(|x| i32::from(p.at(x, 16)[0])).collect();
        assert!(row[..11].iter().all(|v| (v - 64).abs() <= 3), "{name}: {row:?}");
        assert!(row[21..].iter().all(|v| (v - 191).abs() <= 3), "{name}: {row:?}");
    }
    rig.finish();
}

/// A one-texel checkerboard through every upscaler: a mid grey on average (no NaN or inf bands, which would store as 0), alpha 255.
#[test]
fn a_checkerboard_has_no_holes() {
    let Some(rig) = Rig::new(32, 32, false) else { return };
    let scene = |r: &Rig| {
        for ty in 0..16 {
            for tx in 0..16 {
                if (tx + ty) % 2 == 0 {
                    r.quad(WHITE, tx as f32 * 2.0, ty as f32 * 2.0, tx as f32 * 2.0 + 2.0, ty as f32 * 2.0 + 2.0);
                }
            }
        }
    };
    for (name, up) in upscalers() {
        let p = rig.frame(50, up, scene);
        let mut sum = 0u32;
        let mut zeros = 0;
        for y in 0..p.h {
            for x in 0..p.w {
                let px = p.at(x, y);
                assert_eq!(px[3], 255, "{name}");
                sum += u32::from(px[0]) + u32::from(px[1]) + u32::from(px[2]);
                zeros += usize::from(px[0] == 0 && px[1] == 0 && px[2] == 0);
            }
        }
        let mean = sum as f32 / (p.w * p.h * 3) as f32;
        assert!((100.0..156.0).contains(&mean), "{name}: mean {mean}");
        // (a sharpened checkerboard reaches black at the minimum texels' centres; a NaN band would be most of the picture)
        assert!(zeros < p.w * p.h / 2, "{name}: {zeros} black pixels");
    }
    rig.finish();
}

/// Sizes that do not divide, scale changes (the targets are made again), the upscaler switched from frame to frame, a frame that never ends
/// its scope: all with the validation layer on.
#[test]
fn odd_sizes_scale_changes_and_switches_are_clean() {
    let Some(rig) = Rig::new(30, 30, false) else { return };
    let ups = [Upscaler::Fsr(50), Upscaler::Bilinear, Upscaler::Fsr(0), Upscaler::SharpBilinear(30), Upscaler::Fsr(100), Upscaler::Nearest, Upscaler::Fsr(5)];
    for (i, up) in ups.into_iter().enumerate() {
        for percent in [75, 25, 50] {
            let p = rig.frame(percent, up, |r| r.quad([0.9, 0.3, 0.1], 0.0, 0.0, 30.0, 30.0));
            expect_px(&p, 0, 0, [0.9, 0.3, 0.1], 3);
            expect_px(&p, 29, 29, [0.9, 0.3, 0.1], 3);
            expect_px(&p, 15, 15, [0.9, 0.3, 0.1], 3);
            let _ = i;
        }
    }
    // FSR 1 at 100 % with no other pass is no scope at all: the frame is the frame
    let p = rig.frame(100, Upscaler::Fsr(50), |r| r.quad(GREEN, 2.0, 2.0, 6.0, 6.0));
    expect_px(&p, 3, 3, GREEN, 0);
    expect_px(&p, 10, 10, [0.0; 3], 0);
    // a scope that never ends
    rig.begin();
    rig.setup_2d();
    rig.emu.world_begin(50, AaMode::Off);
    rig.quad(GREEN, 2.0, 2.0, 6.0, 6.0);
    rig.end();
    rig.finish();
}

/// The GUI is drawn on the frame itself after the upscale: native size, whatever the upscaler.
#[test]
fn the_gui_stays_native_after_fsr() {
    let Some(rig) = Rig::new(32, 32, false) else { return };
    for (name, up) in upscalers() {
        rig.begin();
        rig.setup_2d();
        rig.emu.world_begin(50, AaMode::Off);
        rig.setup_2d();
        rig.quad(GREEN, 8.0, 8.0, 24.0, 24.0);
        rig.emu.world_end(up);
        rig.setup_2d_gui();
        rig.quad(WHITE, 20.0, 0.0, 21.0, 32.0);
        let p = rig.read();
        rig.end();
        for y in [0, 15, 31] {
            expect_px(&p, 19, y, if y == 15 { GREEN } else { [0.0; 3] }, 12);
            expect_px(&p, 20, y, WHITE, 0);
            // (one pixel wide: the GUI is not stretched)
            assert!(off(p.at(21, y), WHITE) > 100, "{name}: {:?}", p.at(21, y));
        }
    }
    rig.finish();
}
