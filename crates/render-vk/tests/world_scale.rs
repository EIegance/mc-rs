//! Render Scale (LOWEND-2): the world drawn into a smaller target and stretched over the frame, the GUI drawn on the frame itself afterwards.
//! Offscreen, with the validation layer on (0 errors, 0 warnings, leaks at destruction included). Needs a Vulkan device: on the VM that is
//! Mesa lavapipe. Skipping works as in `tests/emu.rs`.

#![cfg(feature = "gl-stub")]

use std::sync::{Arc, Mutex};

use render_gl::gl::{self, GlApi};
use render_vk::emu::world_target::Upscaler;
use render_vk::emu::{Emu, EmuOptions};
use render_vk::instance::Counters;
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
    rgba: Vec<u8>,
}

impl Pixels {
    /// GL's layout: row 0 is the bottom.
    fn at(&self, x: usize, y: usize) -> [u8; 4] {
        let i = (y * self.w + x) * 4;
        [self.rgba[i], self.rgba[i + 1], self.rgba[i + 2], self.rgba[i + 3]]
    }
}

#[track_caller]
fn expect_px(p: &Pixels, x: usize, y: usize, want: [u8; 4]) {
    let got = p.at(x, y);
    assert!(got.iter().zip(want).all(|(a, b)| (i32::from(*a) - i32::from(b)).abs() <= 2), "pixel ({x}, {y}): {got:?}, wanted {want:?}");
}

struct Rig {
    r: Arc<Mutex<Renderer>>,
    emu: Arc<Emu>,
    counters: Arc<Counters>,
    w: usize,
    h: usize,
}

const BLACK: [u8; 4] = [0, 0, 0, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];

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
        Pixels { w: self.w, rgba: buf }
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

    fn finish(self) {
        let Rig { r, emu, counters, .. } = self;
        drop(r);
        drop(emu);
        assert_eq!((counters.errors(), counters.warnings()), (0, 0), "{:?}", counters.messages());
    }
}

fn nearest_scene(thread: bool) {
    let Some(rig) = Rig::new(32, 32, thread) else { return };
    rig.begin();
    rig.setup_2d();
    rig.emu.world_begin(50, render_vk::post::AaMode::Off);
    rig.setup_2d();
    // frame units 7.25..11.75: the world target (16 x 16) covers 3.625..5.875, so its texels 4 and 5 have their centres inside (no centre on an
    // edge: nothing for the rasteriser's tie rules to decide)
    rig.quad([0.0, 1.0, 0.0], 7.25, 7.25, 11.75, 11.75);
    rig.emu.world_end(Upscaler::Nearest);
    // the GUI, on the frame itself: a white column one pixel wide
    rig.setup_2d_gui();
    rig.quad([1.0, 1.0, 1.0], 20.0, 0.0, 21.0, 32.0);
    let p = rig.read();
    // nearest: the green is 2 x 2 blocks, frame pixels 8..=11 (texels 4 and 5 doubled); a native draw would have started at pixel 7
    for y in [8, 9, 10, 11] {
        for x in [8, 9, 10, 11] {
            expect_px(&p, x, y, GREEN);
        }
    }
    for (x, y) in [(7, 9), (12, 9), (9, 7), (9, 12), (7, 7), (0, 0), (31, 31), (15, 15)] {
        expect_px(&p, x, y, BLACK);
    }
    // the GUI is native: one pixel wide, not two
    for y in [0, 15, 31] {
        expect_px(&p, 19, y, BLACK);
        expect_px(&p, 20, y, WHITE);
        expect_px(&p, 21, y, BLACK);
    }
    rig.end();
    // a second frame at the same scale reuses the targets; a third at another scale makes them again
    for percent in [50, 75, 25] {
        rig.begin();
        rig.setup_2d();
        rig.emu.world_begin(percent, render_vk::post::AaMode::Off);
        rig.setup_2d();
        rig.quad([1.0, 0.0, 0.0], 0.0, 0.0, 32.0, 32.0);
        rig.emu.world_end(Upscaler::Nearest);
        let p = rig.read();
        for (x, y) in [(0, 0), (31, 31), (16, 16), (0, 31), (31, 0)] {
            expect_px(&p, x, y, RED);
        }
        rig.end();
    }
    rig.finish();
}

impl Rig {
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
}

#[test]
fn nearest_draws_blocks_and_the_gui_stays_native() {
    nearest_scene(false);
}

#[test]
fn nearest_on_the_render_thread() {
    nearest_scene(true);
}

#[test]
fn bilinear_blends_across_the_edge_and_keeps_the_inside() {
    let Some(rig) = Rig::new(32, 32, false) else { return };
    rig.begin();
    rig.setup_2d();
    rig.emu.world_begin(50, render_vk::post::AaMode::Off);
    rig.setup_2d();
    // world texels 2..=5 (frame units 4..12)
    rig.quad([0.0, 1.0, 0.0], 4.0, 4.0, 12.0, 12.0);
    rig.emu.world_end(Upscaler::Bilinear);
    let p = rig.read();
    for (x, y) in [(6, 6), (7, 8), (9, 9)] {
        expect_px(&p, x, y, GREEN);
    }
    // the pixel left of the edge samples between the black texel 1 and the green texel 2
    let edge = p.at(4, 8);
    assert!(edge[1] > 60 && edge[1] < 220, "the edge is a blend: {edge:?}");
    expect_px(&p, 0, 0, BLACK);
    expect_px(&p, 31, 31, BLACK);
    rig.end();
    rig.finish();
}

#[test]
fn a_line_keeps_its_width_on_the_frame() {
    let Some(rig) = Rig::new(32, 32, false) else { return };
    rig.begin();
    rig.setup_2d();
    rig.emu.world_begin(50, render_vk::post::AaMode::Off);
    rig.setup_2d();
    rig.color_line();
    rig.emu.world_end(Upscaler::Nearest);
    let p = rig.read();
    // 2 px wide on the frame: two rows, and the neighbours are black
    let reds = (0..32).filter(|&y| p.at(10, y) == RED || p.at(10, y)[0] > 250).count();
    assert_eq!(reds, 2, "rows of the line in column 10");
    rig.end();
    rig.finish();
}

impl Rig {
    fn color_line(&self) {
        let e = &self.emu;
        unsafe {
            e.Color4f(1.0, 0.0, 0.0, 1.0);
            e.LineWidth(2.0);
            e.Begin(gl::LINES);
            e.Vertex3f(0.0, 17.0, 0.0);
            e.Vertex3f(32.0, 17.0, 0.0);
            e.End();
        }
    }
}

#[test]
fn a_hundred_per_cent_records_nothing_and_a_missing_end_is_harmless() {
    let Some(rig) = Rig::new(16, 16, false) else { return };
    rig.begin();
    rig.setup_2d();
    rig.emu.world_begin(100, render_vk::post::AaMode::Off);
    rig.quad([0.0, 1.0, 0.0], 2.0, 2.0, 6.0, 6.0);
    // an end with no begin does nothing
    rig.emu.world_end(Upscaler::Bilinear);
    let p = rig.read();
    expect_px(&p, 3, 3, GREEN);
    expect_px(&p, 8, 8, BLACK);
    rig.end();
    // a frame that begins the world scope and never ends it
    rig.begin();
    rig.setup_2d();
    rig.emu.world_begin(50, render_vk::post::AaMode::Off);
    rig.quad([0.0, 1.0, 0.0], 2.0, 2.0, 6.0, 6.0);
    rig.end();
    rig.finish();
}
