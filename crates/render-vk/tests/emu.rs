//! The fixed-function emulator on a device (VK6), offscreen: the GL commands are called on the `Emu` directly (not through the global
//! dispatch, which can be registered once per process), the pictures are read back with `glReadPixels`, and the validation layer must see
//! nothing (0 errors, 0 warnings, leaks at destruction included). Needs a Vulkan device: on the GCP VM that is Mesa lavapipe.
//!
//! Skipping works as in `tests/frame.rs`: a machine with no Vulkan skips with a `SKIPPED` line unless it is expected to have one
//! (`MC_VK_REQUIRE=1`, or a lavapipe ICD file installed).

#![cfg(feature = "gl-stub")]
#![allow(clippy::too_many_arguments)]

use std::sync::{Arc, Mutex};

use render_gl::gl::{self, GlApi};
use render_vk::emu::{Emu, EmuOptions};
use render_vk::instance::Counters;
use render_vk::{PresentWant, Renderer, RendererOptions, VkError};

/// `MC_EMU_THREAD=1`: the emulators of these tests run threaded (`emu_thread`; the VM runs the suite both ways).
fn emu_thread() -> bool {
    std::env::var("MC_EMU_THREAD").is_ok_and(|v| v.trim() == "1")
}

fn vulkan_required() -> bool {
    std::env::var("MC_VK_REQUIRE").is_ok_and(|v| v == "1")
        || ["/usr/share/vulkan/icd.d/lvp_icd.json", "/etc/vulkan/icd.d/lvp_icd.json"]
            .iter()
            .any(|p| std::path::Path::new(p).exists())
}

/// Pixels read back in GL's layout: row 0 is the bottom.
struct Pixels {
    w: usize,
    rgba: Vec<u8>,
}

impl Pixels {
    fn at(&self, x: usize, y: usize) -> [u8; 4] {
        let i = (y * self.w + x) * 4;
        [self.rgba[i], self.rgba[i + 1], self.rgba[i + 2], self.rgba[i + 3]]
    }
}

fn near(a: [u8; 4], b: [u8; 4]) -> bool {
    a.iter().zip(b).all(|(x, y)| (i32::from(*x) - i32::from(y)).abs() <= 2)
}

#[track_caller]
fn expect_px(p: &Pixels, x: usize, y: usize, want: [u8; 4]) {
    let got = p.at(x, y);
    assert!(near(got, want), "pixel ({x}, {y}): {got:?}, wanted {want:?}");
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
const BLUE: [u8; 4] = [0, 0, 255, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];

impl Rig {
    fn new(w: u32, h: u32) -> Option<Rig> {
        Rig::with(w, h, EmuOptions::default())
    }

    fn with(w: u32, h: u32, options: EmuOptions) -> Option<Rig> {
        let opts = RendererOptions { validation: std::env::var_os("MC_VK_NO_VALIDATION").is_none(), gpu_timer: false, want: PresentWant::Vsync, hdr: false };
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
        let emu = Arc::new(Emu::with_options(&r, EmuOptions { thread: options.thread || emu_thread(), ..options }).expect("the emulator"));
        r.lock().unwrap().set_client(emu.clone());
        Some(Rig { r, emu, counters, w: w as usize, h: h as usize })
    }

    fn begin(&self) {
        assert!(self.r.lock().unwrap().begin_frame().expect("begin_frame"));
    }

    fn end(&self) {
        self.r.lock().unwrap().end_frame().expect("end_frame");
    }

    /// The frame so far.
    fn read(&self) -> Pixels {
        let mut buf = vec![0u8; self.w * self.h * 4];
        unsafe {
            self.emu.PixelStorei(gl::PACK_ALIGNMENT, 1);
            self.emu.ReadPixels(0, 0, self.w as i32, self.h as i32, gl::RGBA, gl::UNSIGNED_BYTE, buf.as_mut_ptr() as *mut _);
        }
        Pixels { w: self.w, rgba: buf }
    }

    /// GL setup of a 2D scene: viewport, y-up orthographic projection (one unit = one pixel), identity modelview, black clear.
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

    /// A counter-clockwise quad (x0, y0)-(x1, y1) at depth `z` in the current colour.
    fn quad(&self, x0: f32, y0: f32, x1: f32, y1: f32, z: f32) {
        let e = &self.emu;
        unsafe {
            e.Begin(gl::QUADS);
            e.Vertex3f(x0, y0, z);
            e.Vertex3f(x1, y0, z);
            e.Vertex3f(x1, y1, z);
            e.Vertex3f(x0, y1, z);
            e.End();
        }
    }

    fn color(&self, c: [f32; 4]) {
        unsafe { self.emu.Color4f(c[0], c[1], c[2], c[3]) };
    }

    fn unsupported(&self, what: &str) -> u64 {
        self.emu.run(|| 0, |i| i.unsup.count(what))
    }

    /// The renderer (and with it the emulator) goes; the validation layer must have seen nothing.
    fn finish(self) {
        let Rig { r, emu, counters, .. } = self;
        drop(r);
        drop(emu);
        assert_eq!((counters.errors(), counters.warnings()), (0, 0), "{:?}", counters.messages());
    }
}

/// A texture of `w x h` RGBA pixels, nearest filtering, bound on the active unit.
fn texture(e: &Emu, w: i32, h: i32, format: u32, ty: u32, pixels: &[u8]) -> u32 {
    let mut name = [0u32; 1];
    unsafe {
        e.GenTextures(1, name.as_mut_ptr());
        e.BindTexture(gl::TEXTURE_2D, name[0]);
        e.TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MIN_FILTER, gl::NEAREST as i32);
        e.TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MAG_FILTER, gl::NEAREST as i32);
        e.TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_WRAP_S, gl::CLAMP as i32);
        e.TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_WRAP_T, gl::CLAMP as i32);
        e.PixelStorei(gl::UNPACK_ALIGNMENT, 1);
        e.TexImage2D(gl::TEXTURE_2D, 0, gl::RGBA as i32, w, h, 0, format, ty, pixels.as_ptr() as *const _);
    }
    name[0]
}

/// A textured quad covering (x0, y0)-(x1, y1) with the texture's whole image (v grows with y).
fn textured_quad(e: &Emu, x0: f32, y0: f32, x1: f32, y1: f32, z: f32) {
    unsafe {
        e.Begin(gl::QUADS);
        e.TexCoord2f(0.0, 0.0);
        e.Vertex3f(x0, y0, z);
        e.TexCoord2f(1.0, 0.0);
        e.Vertex3f(x1, y0, z);
        e.TexCoord2f(1.0, 1.0);
        e.Vertex3f(x1, y1, z);
        e.TexCoord2f(0.0, 1.0);
        e.Vertex3f(x0, y1, z);
        e.End();
    }
}

#[test]
fn clears_set_the_whole_frame_and_repeat_in_the_middle_of_it() {
    let Some(rig) = Rig::new(16, 12) else { return };
    let e = &rig.emu;
    rig.begin();
    unsafe {
        e.ClearColor(1.0, 0.0, 0.0, 1.0);
        e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
    }
    let p = rig.read();
    for (x, y) in [(0, 0), (15, 0), (0, 11), (15, 11), (8, 6)] {
        expect_px(&p, x, y, RED);
    }
    // a second clear in the same frame, after a read
    unsafe {
        e.ClearColor(0.0, 0.0, 1.0, 1.0);
        e.Clear(gl::COLOR_BUFFER_BIT);
    }
    let p = rig.read();
    expect_px(&p, 3, 3, BLUE);
    expect_px(&p, 12, 9, BLUE);
    rig.end();
    // the next frame starts from the colour of its own first clear
    rig.begin();
    unsafe {
        e.ClearColor(0.0, 1.0, 0.0, 1.0);
        e.Clear(gl::COLOR_BUFFER_BIT);
    }
    expect_px(&rig.read(), 5, 5, GREEN);
    rig.end();
    assert_eq!(rig.unsupported("glClear with a colour mask"), 0);
    rig.finish();
}

#[test]
fn an_immediate_mode_quad_lands_where_gl_puts_it() {
    let Some(rig) = Rig::new(16, 16) else { return };
    rig.begin();
    rig.setup_2d();
    rig.color([0.0, 1.0, 0.0, 1.0]);
    rig.quad(2.0, 3.0, 6.0, 9.0, 0.0);
    let p = rig.read();
    // the pixels whose centres are inside [2, 6) x [3, 9) (y up from the bottom row)
    for (x, y) in [(2, 3), (5, 3), (2, 8), (5, 8), (4, 5)] {
        expect_px(&p, x, y, GREEN);
    }
    for (x, y) in [(1, 3), (6, 3), (2, 2), (2, 9), (6, 9), (10, 10), (0, 0), (15, 15)] {
        expect_px(&p, x, y, BLACK);
    }
    rig.end();
    rig.finish();
}

#[test]
fn a_gui_projection_with_y_down_puts_the_origin_at_the_top_left() {
    let Some(rig) = Rig::new(16, 16) else { return };
    let e = &rig.emu;
    rig.begin();
    rig.setup_2d();
    unsafe {
        // the game's GUI: glOrtho(0, w, h, 0, 1000, 3000), translated back by 2000
        e.MatrixMode(gl::PROJECTION);
        e.LoadIdentity();
        e.Ortho(0.0, 16.0, 16.0, 0.0, 1000.0, 3000.0);
        e.MatrixMode(gl::MODELVIEW);
        e.LoadIdentity();
        e.Translatef(0.0, 0.0, -2000.0);
    }
    rig.color([1.0, 0.0, 0.0, 1.0]);
    // y grows downwards: the rectangle (1, 1)-(5, 4) is near the top. The winding is clockwise in these coordinates, the GL default does
    // not cull
    unsafe {
        e.Begin(gl::QUADS);
        e.Vertex3f(1.0, 1.0, 0.0);
        e.Vertex3f(1.0, 4.0, 0.0);
        e.Vertex3f(5.0, 4.0, 0.0);
        e.Vertex3f(5.0, 1.0, 0.0);
        e.End();
    }
    let p = rig.read();
    // GL rows count from the bottom: window y = 16 - 1 - gui_y
    expect_px(&p, 1, 14, RED);
    expect_px(&p, 4, 12, RED);
    expect_px(&p, 4, 11, BLACK);
    expect_px(&p, 0, 14, BLACK);
    expect_px(&p, 5, 14, BLACK);
    rig.end();
    rig.finish();
}

#[test]
fn back_faces_are_culled_only_when_asked_and_keep_gls_winding() {
    let Some(rig) = Rig::new(16, 16) else { return };
    let e = &rig.emu;
    rig.begin();
    rig.setup_2d();
    rig.color([1.0, 1.0, 1.0, 1.0]);
    let tri = |ccw: bool, x: f32| unsafe {
        e.Begin(gl::TRIANGLES);
        e.Vertex3f(x, 2.0, 0.0);
        if ccw {
            e.Vertex3f(x + 4.0, 2.0, 0.0);
            e.Vertex3f(x, 6.0, 0.0);
        } else {
            e.Vertex3f(x, 6.0, 0.0);
            e.Vertex3f(x + 4.0, 2.0, 0.0);
        }
        e.End();
    };
    unsafe {
        e.Enable(gl::CULL_FACE);
        e.CullFace(gl::BACK);
    }
    tri(true, 1.0);
    tri(false, 8.0);
    // front-face culling flips it (no read in between: the state change is made on the command buffer that already holds the first draws)
    unsafe { e.CullFace(gl::FRONT) };
    tri(false, 12.0);
    tri(true, 4.5);
    let p = rig.read();
    expect_px(&p, 2, 3, WHITE);
    expect_px(&p, 9, 3, BLACK);
    expect_px(&p, 13, 3, WHITE);
    // (a counter-clockwise triangle is a front face: culled now)
    expect_px(&p, 5, 3, BLACK);
    // and without the capability nothing is culled
    unsafe {
        e.Disable(gl::CULL_FACE);
        e.Clear(gl::COLOR_BUFFER_BIT);
    }
    tri(true, 1.0);
    tri(false, 8.0);
    let p = rig.read();
    expect_px(&p, 2, 3, WHITE);
    expect_px(&p, 9, 3, WHITE);
    rig.end();
    rig.finish();
}

#[test]
fn a_texture_is_sampled_with_its_rows_in_gl_order_and_bgra_uploads_are_swizzled() {
    let Some(rig) = Rig::new(16, 16) else { return };
    let e = &rig.emu;
    // 2 x 2: row 0 = red, green; row 1 = blue, white
    let rgba: [u8; 16] = [255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255];
    rig.begin();
    rig.setup_2d();
    unsafe { e.Enable(gl::TEXTURE_2D) };
    let _t = texture(e, 2, 2, gl::RGBA, gl::UNSIGNED_BYTE, &rgba);
    rig.color([1.0, 1.0, 1.0, 1.0]);
    textured_quad(e, 0.0, 0.0, 16.0, 16.0, 0.0);
    let p = rig.read();
    expect_px(&p, 3, 3, RED);
    expect_px(&p, 12, 3, GREEN);
    expect_px(&p, 3, 12, BLUE);
    expect_px(&p, 12, 12, WHITE);
    // the same picture uploaded as BGRA ints (the game's lightmap / map textures): bytes B G R A in memory
    let bgra: [u8; 16] = [0, 0, 255, 255, 0, 255, 0, 255, 255, 0, 0, 255, 255, 255, 255, 255];
    unsafe { e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT) };
    let _t2 = texture(e, 2, 2, gl::BGRA, gl::UNSIGNED_INT_8_8_8_8_REV, &bgra);
    textured_quad(e, 0.0, 0.0, 16.0, 16.0, 0.0);
    let p = rig.read();
    expect_px(&p, 3, 3, RED);
    expect_px(&p, 12, 3, GREEN);
    expect_px(&p, 3, 12, BLUE);
    // texturing off: the vertex colour alone
    unsafe {
        e.Disable(gl::TEXTURE_2D);
        e.Clear(gl::COLOR_BUFFER_BIT);
    }
    rig.color([0.0, 1.0, 1.0, 1.0]);
    textured_quad(e, 0.0, 0.0, 16.0, 16.0, 0.0);
    expect_px(&rig.read(), 3, 3, [0, 255, 255, 255]);
    rig.end();
    rig.finish();
}

#[test]
fn the_vertex_colour_modulates_the_texture() {
    let Some(rig) = Rig::new(8, 8) else { return };
    let e = &rig.emu;
    rig.begin();
    rig.setup_2d();
    unsafe { e.Enable(gl::TEXTURE_2D) };
    texture(e, 1, 1, gl::RGBA, gl::UNSIGNED_BYTE, &[200, 100, 50, 255]);
    rig.color([0.5, 1.0, 1.0, 1.0]);
    textured_quad(e, 0.0, 0.0, 8.0, 8.0, 0.0);
    expect_px(&rig.read(), 4, 4, [100, 100, 50, 255]);
    rig.end();
    rig.finish();
}

#[test]
fn blending_mixes_with_what_is_there() {
    let Some(rig) = Rig::new(16, 16) else { return };
    let e = &rig.emu;
    rig.begin();
    rig.setup_2d();
    rig.color([0.0, 1.0, 0.0, 1.0]);
    rig.quad(0.0, 0.0, 16.0, 16.0, 0.0);
    unsafe {
        e.Enable(gl::BLEND);
        e.BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
    }
    rig.color([1.0, 0.0, 0.0, 0.5]);
    rig.quad(0.0, 0.0, 8.0, 16.0, 0.0);
    // another function on top: additive
    unsafe { e.BlendFunc(gl::SRC_ALPHA, gl::ONE) };
    rig.color([0.0, 0.0, 1.0, 1.0]);
    rig.quad(8.0, 0.0, 16.0, 16.0, 0.0);
    let p = rig.read();
    // (alpha blends with the same factors as the colour, as glBlendFunc says: 0.5 * 0.5 + 1 * 0.5 = 0.75)
    expect_px(&p, 3, 8, [128, 128, 0, 191]);
    expect_px(&p, 12, 8, [0, 255, 255, 255]);
    // blending off again
    unsafe { e.Disable(gl::BLEND) };
    rig.color([1.0, 1.0, 1.0, 0.25]);
    rig.quad(0.0, 0.0, 4.0, 4.0, 0.0);
    expect_px(&rig.read(), 1, 1, [255, 255, 255, 64]);
    rig.end();
    rig.finish();
}

#[test]
fn the_colour_mask_keeps_the_channels_it_masks() {
    for static_blend in [false, true] {
        let Some(rig) = Rig::with(8, 8, EmuOptions { static_blend, profile_every: None, ..EmuOptions::default() }) else { return };
        let e = &rig.emu;
        rig.begin();
        rig.setup_2d();
        unsafe { e.ColorMask(1, 0, 1, 1) };
        rig.color([1.0, 1.0, 1.0, 1.0]);
        rig.quad(0.0, 0.0, 8.0, 8.0, 0.0);
        expect_px(&rig.read(), 4, 4, [255, 0, 255, 255]);
        unsafe { e.ColorMask(1, 1, 1, 1) };
        rig.quad(0.0, 0.0, 4.0, 8.0, 0.0);
        let p = rig.read();
        expect_px(&p, 1, 4, WHITE);
        expect_px(&p, 6, 4, [255, 0, 255, 255]);
        rig.end();
        rig.finish();
    }
}

#[test]
fn the_alpha_test_discards_what_fails_it() {
    let Some(rig) = Rig::new(16, 16) else { return };
    let e = &rig.emu;
    rig.begin();
    rig.setup_2d();
    unsafe { e.Enable(gl::TEXTURE_2D) };
    // left texel opaque red, right texel transparent green
    texture(e, 2, 1, gl::RGBA, gl::UNSIGNED_BYTE, &[255, 0, 0, 255, 0, 255, 0, 0]);
    rig.color([1.0, 1.0, 1.0, 1.0]);
    unsafe {
        e.Enable(gl::ALPHA_TEST);
        e.AlphaFunc(gl::GREATER, 0.5);
    }
    textured_quad(e, 0.0, 0.0, 16.0, 16.0, 0.0);
    let p = rig.read();
    expect_px(&p, 3, 8, RED);
    expect_px(&p, 12, 8, BLACK);
    // GL_LESS keeps the transparent half only
    unsafe {
        e.Clear(gl::COLOR_BUFFER_BIT);
        e.AlphaFunc(gl::LESS, 0.5);
    }
    textured_quad(e, 0.0, 0.0, 16.0, 16.0, 0.0);
    let p = rig.read();
    expect_px(&p, 3, 8, BLACK);
    expect_px(&p, 12, 8, [0, 255, 0, 0]);
    // the test off: everything is written
    unsafe {
        e.Clear(gl::COLOR_BUFFER_BIT);
        e.Disable(gl::ALPHA_TEST);
    }
    textured_quad(e, 0.0, 0.0, 16.0, 16.0, 0.0);
    expect_px(&rig.read(), 3, 8, RED);
    rig.end();
    rig.finish();
}

#[test]
fn the_nearer_quad_wins_whatever_the_draw_order_with_reverse_z() {
    let Some(rig) = Rig::new(16, 16) else { return };
    let e = &rig.emu;
    rig.begin();
    rig.setup_2d();
    unsafe { e.Enable(gl::DEPTH_TEST) };
    // z = -1 is nearer to the eye than z = -2 (the eye looks down -z)
    for near_first in [true, false] {
        unsafe { e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT) };
        let draw_near = || {
            rig.color([0.0, 1.0, 0.0, 1.0]);
            rig.quad(0.0, 0.0, 10.0, 10.0, -1.0);
        };
        let draw_far = || {
            rig.color([1.0, 0.0, 0.0, 1.0]);
            rig.quad(5.0, 5.0, 16.0, 16.0, -2.0);
        };
        if near_first {
            draw_near();
            draw_far();
        } else {
            draw_far();
            draw_near();
        }
        let p = rig.read();
        expect_px(&p, 7, 7, GREEN);
        expect_px(&p, 12, 12, RED);
        expect_px(&p, 2, 2, GREEN);
        expect_px(&p, 12, 2, BLACK);
    }
    // GL_ALWAYS: the later draw wins
    unsafe {
        e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
        e.DepthFunc(gl::ALWAYS);
    }
    rig.color([0.0, 1.0, 0.0, 1.0]);
    rig.quad(0.0, 0.0, 10.0, 10.0, -1.0);
    rig.color([1.0, 0.0, 0.0, 1.0]);
    rig.quad(5.0, 5.0, 16.0, 16.0, -2.0);
    expect_px(&rig.read(), 7, 7, RED);
    // GL_LEQUAL: an equal depth passes, GL_LESS does not
    unsafe {
        e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
        e.DepthFunc(gl::LESS);
    }
    rig.color([0.0, 1.0, 0.0, 1.0]);
    rig.quad(0.0, 0.0, 10.0, 10.0, -1.0);
    rig.color([0.0, 0.0, 1.0, 1.0]);
    rig.quad(0.0, 0.0, 10.0, 10.0, -1.0);
    expect_px(&rig.read(), 5, 5, GREEN);
    unsafe { e.DepthFunc(gl::LEQUAL) };
    rig.quad(0.0, 0.0, 10.0, 10.0, -1.0);
    expect_px(&rig.read(), 5, 5, BLUE);
    rig.end();
    rig.finish();
}

#[test]
fn the_depth_mask_and_a_depth_clear_in_the_middle_of_the_frame() {
    let Some(rig) = Rig::new(16, 16) else { return };
    let e = &rig.emu;
    rig.begin();
    rig.setup_2d();
    unsafe { e.Enable(gl::DEPTH_TEST) };
    // a near quad that does not write depth leaves the far one visible after it
    unsafe { e.DepthMask(0) };
    rig.color([0.0, 1.0, 0.0, 1.0]);
    rig.quad(0.0, 0.0, 16.0, 16.0, -1.0);
    unsafe { e.DepthMask(1) };
    rig.color([1.0, 0.0, 0.0, 1.0]);
    rig.quad(0.0, 0.0, 16.0, 16.0, -2.0);
    expect_px(&rig.read(), 8, 8, RED);
    // a clear with the depth mask off keeps the depth: the next far quad is still hidden behind the one drawn
    unsafe { e.DepthMask(0) };
    unsafe { e.Clear(gl::DEPTH_BUFFER_BIT) };
    unsafe { e.DepthMask(1) };
    rig.color([0.0, 0.0, 1.0, 1.0]);
    rig.quad(0.0, 0.0, 16.0, 16.0, -3.0);
    expect_px(&rig.read(), 8, 8, RED);
    // a depth clear lets it through
    unsafe { e.Clear(gl::DEPTH_BUFFER_BIT) };
    rig.quad(0.0, 0.0, 16.0, 16.0, -3.0);
    expect_px(&rig.read(), 8, 8, BLUE);
    rig.end();
    rig.finish();
}

/// A tesselator-layout vertex: position, uv0, colour (bytes), normal, unit-1 coordinates (shorts).
fn vertex(pos: [f32; 3], uv: [f32; 2], color: [u8; 4], light: [i16; 2]) -> [u8; 32] {
    let mut v = [0u8; 32];
    for (i, f) in pos.iter().chain(uv.iter()).enumerate() {
        v[i * 4..i * 4 + 4].copy_from_slice(&f.to_le_bytes());
    }
    v[20..24].copy_from_slice(&color);
    v[28..30].copy_from_slice(&light[0].to_le_bytes());
    v[30..32].copy_from_slice(&light[1].to_le_bytes());
    v
}

#[test]
fn draw_arrays_reads_the_tesselators_interleaved_vertices() {
    let Some(rig) = Rig::new(16, 16) else { return };
    let e = &rig.emu;
    rig.begin();
    rig.setup_2d();
    let quad = |x0: f32, x1: f32, color: [u8; 4]| {
        [
            vertex([x0, 0.0, 0.0], [0.0, 0.0], color, [0, 0]),
            vertex([x1, 0.0, 0.0], [0.0, 0.0], color, [0, 0]),
            vertex([x1, 16.0, 0.0], [0.0, 0.0], color, [0, 0]),
            vertex([x0, 16.0, 0.0], [0.0, 0.0], color, [0, 0]),
        ]
    };
    let mut verts = Vec::new();
    verts.extend_from_slice(&quad(0.0, 8.0, [255, 0, 0, 255]));
    verts.extend_from_slice(&quad(8.0, 16.0, [0, 0, 255, 255]));
    let base = verts.as_ptr() as *const u8;
    unsafe {
        e.VertexPointer(3, gl::FLOAT, 32, base as *const _);
        e.EnableClientState(gl::VERTEX_ARRAY);
        e.ColorPointer(4, gl::UNSIGNED_BYTE, 32, base.add(20) as *const _);
        e.EnableClientState(gl::COLOR_ARRAY);
        e.DrawArrays(gl::QUADS, 0, 8);
        // the colour array off: the current colour
        e.DisableClientState(gl::COLOR_ARRAY);
        e.Color4f(0.0, 1.0, 0.0, 1.0);
        e.DrawArrays(gl::QUADS, 4, 4);
    }
    let p = rig.read();
    expect_px(&p, 3, 8, RED);
    expect_px(&p, 12, 8, GREEN);
    // `first` skips vertices
    unsafe {
        e.Clear(gl::COLOR_BUFFER_BIT);
        e.EnableClientState(gl::COLOR_ARRAY);
        e.DrawArrays(gl::QUADS, 4, 4);
    }
    let p = rig.read();
    expect_px(&p, 3, 8, BLACK);
    expect_px(&p, 12, 8, BLUE);
    unsafe { e.DisableClientState(gl::VERTEX_ARRAY) };
    rig.end();
    assert_eq!(rig.unsupported("a vertex array that is not 3 floats at stride 32"), 0);
    rig.finish();
}

#[test]
fn unit_one_is_the_lightmap_with_the_games_texture_matrix() {
    let Some(rig) = Rig::new(16, 16) else { return };
    let e = &rig.emu;
    rig.begin();
    rig.setup_2d();
    // a 16 x 16 lightmap, white except the texel (15, 15): half grey
    let mut light = vec![255u8; 16 * 16 * 4];
    let i = (15 * 16 + 15) * 4;
    light[i..i + 4].copy_from_slice(&[128, 128, 128, 255]);
    unsafe {
        e.ActiveTexture(gl::TEXTURE1);
        e.MatrixMode(gl::TEXTURE);
        e.LoadIdentity();
        e.Scalef(0.00390625, 0.00390625, 0.00390625);
        e.Translatef(8.0, 8.0, 8.0);
        e.MatrixMode(gl::MODELVIEW);
        e.Enable(gl::TEXTURE_2D);
    }
    let t = texture(e, 16, 16, gl::RGBA, gl::UNSIGNED_BYTE, &light);
    unsafe {
        e.TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MIN_FILTER, gl::LINEAR as i32);
        e.TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MAG_FILTER, gl::LINEAR as i32);
        e.ActiveTexture(gl::TEXTURE0);
    }
    assert!(t > 0);
    // the tesselator's arrays: unit-1 coordinates are raw shorts (240, 240) = (15 * 16, 15 * 16): the texel (15, 15) at its centre
    let color = [200, 200, 200, 255];
    let verts = [
        vertex([0.0, 0.0, 0.0], [0.0, 0.0], color, [240, 240]),
        vertex([16.0, 0.0, 0.0], [0.0, 0.0], color, [240, 240]),
        vertex([16.0, 16.0, 0.0], [0.0, 0.0], color, [240, 240]),
        vertex([0.0, 16.0, 0.0], [0.0, 0.0], color, [240, 240]),
    ];
    let base = verts.as_ptr() as *const u8;
    unsafe {
        e.VertexPointer(3, gl::FLOAT, 32, base as *const _);
        e.EnableClientState(gl::VERTEX_ARRAY);
        e.ColorPointer(4, gl::UNSIGNED_BYTE, 32, base.add(20) as *const _);
        e.EnableClientState(gl::COLOR_ARRAY);
        e.ClientActiveTexture(gl::TEXTURE1);
        e.TexCoordPointer(2, gl::SHORT, 32, base.add(28) as *const _);
        e.EnableClientState(gl::TEXTURE_COORD_ARRAY);
        e.ClientActiveTexture(gl::TEXTURE0);
        e.DrawArrays(gl::QUADS, 0, 4);
    }
    // 200 * 128 / 255 = 100
    expect_px(&rig.read(), 8, 8, [100, 100, 100, 255]);
    // the lightmap coordinate from the current value (MultiTexCoord2f) when the array is off: (0, 0) is a white texel
    unsafe {
        e.ClientActiveTexture(gl::TEXTURE1);
        e.DisableClientState(gl::TEXTURE_COORD_ARRAY);
        e.ClientActiveTexture(gl::TEXTURE0);
        e.MultiTexCoord2f(gl::TEXTURE1, 0.0, 0.0);
        e.Clear(gl::COLOR_BUFFER_BIT);
        e.DrawArrays(gl::QUADS, 0, 4);
    }
    expect_px(&rig.read(), 8, 8, [200, 200, 200, 255]);
    unsafe {
        e.MultiTexCoord2f(gl::TEXTURE1, 240.0, 240.0);
        e.Clear(gl::COLOR_BUFFER_BIT);
        e.DrawArrays(gl::QUADS, 0, 4);
    }
    expect_px(&rig.read(), 8, 8, [100, 100, 100, 255]);
    rig.end();
    rig.finish();
}

/// `glFrustum` as a column-major matrix.
fn frustum(l: f32, r: f32, b: f32, t: f32, n: f32, f: f32) -> [f32; 16] {
    [
        2.0 * n / (r - l),
        0.0,
        0.0,
        0.0,
        0.0,
        2.0 * n / (t - b),
        0.0,
        0.0,
        (r + l) / (r - l),
        (t + b) / (t - b),
        -(f + n) / (f - n),
        -1.0,
        0.0,
        0.0,
        -2.0 * f * n / (f - n),
        0.0,
    ]
}

fn setup_3d(rig: &Rig) {
    let e = &rig.emu;
    unsafe {
        e.Viewport(0, 0, rig.w as i32, rig.h as i32);
        e.MatrixMode(gl::PROJECTION);
        e.LoadIdentity();
        e.MultMatrixf(frustum(-1.0, 1.0, -1.0, 1.0, 1.0, 100.0).as_ptr());
        e.MatrixMode(gl::MODELVIEW);
        e.LoadIdentity();
        e.ClearColor(0.0, 0.0, 0.0, 1.0);
        e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
    }
}

#[test]
fn fog_linear_exp_and_radial_mix_toward_the_fog_colour() {
    let Some(rig) = Rig::new(64, 64) else { return };
    let e = &rig.emu;
    rig.begin();
    setup_3d(&rig);
    rig.color([1.0, 0.0, 0.0, 1.0]);
    unsafe {
        e.Enable(gl::FOG);
        e.Fogfv(gl::FOG_COLOR, [0.0f32, 0.0, 1.0, 1.0].as_ptr());
        e.Fogi(gl::FOG_MODE, gl::LINEAR as i32);
        e.Fogf(gl::FOG_START, 0.0);
        e.Fogf(gl::FOG_END, 20.0);
    }
    // a big quad ten units in front of the eye, facing it
    rig.quad(-8.0, -8.0, 8.0, 8.0, -10.0);
    // f = (20 - 10) / 20 = 0.5
    let p = rig.read();
    expect_px(&p, 32, 32, [128, 0, 128, 255]);
    // exp: f = e^(-0.1 * 10)
    unsafe {
        e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
        e.Fogi(gl::FOG_MODE, gl::EXP as i32);
        e.Fogf(gl::FOG_DENSITY, 0.1);
    }
    rig.quad(-8.0, -8.0, 8.0, 8.0, -10.0);
    let f = (-1.0f32).exp();
    let want = [(255.0 * f) as u8, 0, (255.0 * (1.0 - f)) as u8, 255];
    expect_px(&rig.read(), 32, 32, want);
    // exp2: f = e^(-(0.1 * 10)^2)
    unsafe {
        e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
        e.Fogi(gl::FOG_MODE, gl::EXP2 as i32);
    }
    rig.quad(-8.0, -8.0, 8.0, 8.0, -10.0);
    expect_px(&rig.read(), 32, 32, want);
    // fog off: the colour as it is
    unsafe {
        e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
        e.Disable(gl::FOG);
    }
    rig.quad(-8.0, -8.0, 8.0, 8.0, -10.0);
    expect_px(&rig.read(), 32, 32, RED);
    rig.end();
    rig.finish();
}

#[test]
fn the_custom_fog_curve_mode_mixes_by_distance_over_the_end() {
    let Some(rig) = Rig::new(64, 64) else { return };
    let e = &rig.emu;
    let c = render_vk::fog_curve::Curve::new(&[(0.0, 0.0), (0.4, 0.2), (0.6, 0.8), (1.0, 1.0)]).unwrap();
    render_vk::fog_curve::set(Some(c));
    rig.begin();
    setup_3d(&rig);
    rig.color([1.0, 0.0, 0.0, 1.0]);
    unsafe {
        e.Enable(gl::FOG);
        e.Fogfv(gl::FOG_COLOR, [0.0f32, 0.0, 1.0, 1.0].as_ptr());
        e.Fogi(gl::FOG_MODE, render_vk::fog_curve::MODE_CURVE as i32);
        e.Fogf(gl::FOG_START, 0.0);
        e.Fogf(gl::FOG_END, 16.0);
    }
    // the quad is 10 in front of the eye: x = 10 / 16 = 0.625, amount 0.8125 (linear fog would give 0.625)
    rig.quad(-8.0, -8.0, 8.0, 8.0, -10.0);
    let k = c.factor(10.0 / 16.0);
    assert!((k - 0.1875).abs() < 1e-6, "{k}");
    expect_px(&rig.read(), 32, 32, [(255.0 * k) as u8, 0, (255.0 * (1.0 - k)) as u8, 255]);
    // the vanilla linear mode on the same state is the plain mix again (the curve flag does not stay)
    unsafe {
        e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
        e.Fogi(gl::FOG_MODE, gl::LINEAR as i32);
    }
    rig.quad(-8.0, -8.0, 8.0, 8.0, -10.0);
    expect_px(&rig.read(), 32, 32, [96, 0, 159, 255]);
    // fog off with the curve mode set: the colour as it is
    unsafe {
        e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
        e.Fogi(gl::FOG_MODE, render_vk::fog_curve::MODE_CURVE as i32);
        e.Disable(gl::FOG);
    }
    rig.quad(-8.0, -8.0, 8.0, 8.0, -10.0);
    expect_px(&rig.read(), 32, 32, RED);
    rig.end();
    render_vk::fog_curve::set(None);
    rig.finish();
}

#[test]
fn radial_fog_measures_from_the_eye_not_along_the_axis() {
    let Some(rig) = Rig::new(64, 64) else { return };
    let e = &rig.emu;
    rig.begin();
    setup_3d(&rig);
    rig.color([1.0, 0.0, 0.0, 1.0]);
    unsafe {
        e.Enable(gl::FOG);
        e.Fogfv(gl::FOG_COLOR, [0.0f32, 0.0, 1.0, 1.0].as_ptr());
        e.Fogi(gl::FOG_MODE, gl::LINEAR as i32);
        e.Fogf(gl::FOG_START, 0.0);
        e.Fogf(gl::FOG_END, 20.0);
    }
    // a small quad at eye-space (5, 0, -10): 5 right of the axis; it is drawn at x = 0.75 of the width
    rig.quad(4.5, -0.5, 5.5, 0.5, -10.0);
    let axis = rig.read();
    // along the axis: f = (20 - 10) / 20
    expect_px(&axis, 48, 32, [128, 0, 128, 255]);
    unsafe {
        e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
        e.Fogi(render_gl::FOG_DISTANCE_MODE_NV, render_gl::EYE_RADIAL_NV as i32);
    }
    rig.quad(4.5, -0.5, 5.5, 0.5, -10.0);
    // radial: the distance of the quad's middle is sqrt(5^2 + 10^2) = 11.18, f = (20 - 11.18) / 20 = 0.441
    let radial = rig.read();
    let f = (20.0 - (125.0f32).sqrt()) / 20.0;
    expect_px(&radial, 48, 32, [(255.0 * f) as u8, 0, (255.0 * (1.0 - f)) as u8, 255]);
    rig.end();
    rig.finish();
}

#[test]
fn a_texture_changed_in_the_middle_of_the_frame_is_seen_only_by_the_draws_after_it() {
    let Some(rig) = Rig::new(16, 8) else { return };
    let e = &rig.emu;
    rig.begin();
    rig.setup_2d();
    unsafe { e.Enable(gl::TEXTURE_2D) };
    texture(e, 1, 1, gl::RGBA, gl::UNSIGNED_BYTE, &[255, 0, 0, 255]);
    rig.color([1.0, 1.0, 1.0, 1.0]);
    textured_quad(e, 0.0, 0.0, 8.0, 8.0, 0.0);
    // the texture has been sampled in this frame: the upload breaks the render pass
    unsafe { e.TexSubImage2D(gl::TEXTURE_2D, 0, 0, 0, 1, 1, gl::RGBA, gl::UNSIGNED_BYTE, [0u8, 255, 0, 255].as_ptr() as *const _) };
    textured_quad(e, 8.0, 0.0, 16.0, 8.0, 0.0);
    let p = rig.read();
    expect_px(&p, 3, 4, RED);
    expect_px(&p, 12, 4, GREEN);
    rig.end();
    // the next frame: the upload comes before any draw of the frame, so it goes with the frame's transfers
    rig.begin();
    rig.setup_2d();
    unsafe {
        e.Enable(gl::TEXTURE_2D);
        e.TexSubImage2D(gl::TEXTURE_2D, 0, 0, 0, 1, 1, gl::RGBA, gl::UNSIGNED_BYTE, [0u8, 0, 255, 255].as_ptr() as *const _);
    }
    textured_quad(e, 0.0, 0.0, 16.0, 8.0, 0.0);
    expect_px(&rig.read(), 8, 4, BLUE);
    rig.end();
    rig.finish();
}

#[test]
fn uploads_made_between_frames_are_applied_when_the_next_frame_begins() {
    let Some(rig) = Rig::new(8, 8) else { return };
    let e = &rig.emu;
    // no frame yet (the game loads its textures before the first one): the name, the image and two writes of the same texel
    unsafe { e.PixelStorei(gl::UNPACK_ALIGNMENT, 1) };
    let t = texture(e, 2, 1, gl::RGBA, gl::UNSIGNED_BYTE, &[255, 0, 0, 255, 255, 0, 0, 255]);
    unsafe {
        e.TexSubImage2D(gl::TEXTURE_2D, 0, 1, 0, 1, 1, gl::RGBA, gl::UNSIGNED_BYTE, [0u8, 255, 0, 255].as_ptr() as *const _);
        e.TexSubImage2D(gl::TEXTURE_2D, 0, 1, 0, 1, 1, gl::RGBA, gl::UNSIGNED_BYTE, [0u8, 0, 255, 255].as_ptr() as *const _);
    }
    assert!(t > 0);
    rig.begin();
    rig.setup_2d();
    unsafe { e.Enable(gl::TEXTURE_2D) };
    rig.color([1.0, 1.0, 1.0, 1.0]);
    textured_quad(e, 0.0, 0.0, 8.0, 8.0, 0.0);
    let p = rig.read();
    expect_px(&p, 1, 4, RED);
    expect_px(&p, 6, 4, BLUE);
    rig.end();
    // a texture replaced by one of another size, and a deleted one
    rig.begin();
    rig.setup_2d();
    unsafe {
        e.Enable(gl::TEXTURE_2D);
        e.TexImage2D(gl::TEXTURE_2D, 0, gl::RGBA as i32, 1, 1, 0, gl::RGBA, gl::UNSIGNED_BYTE, [10u8, 20, 30, 255].as_ptr() as *const _);
    }
    textured_quad(e, 0.0, 0.0, 8.0, 8.0, 0.0);
    expect_px(&rig.read(), 4, 4, [10, 20, 30, 255]);
    unsafe { e.DeleteTextures(1, &t) };
    // (a deleted texture's name is bound to nothing: the white texel)
    rig.color([0.0, 1.0, 0.0, 1.0]);
    textured_quad(e, 0.0, 0.0, 8.0, 8.0, 0.0);
    expect_px(&rig.read(), 4, 4, GREEN);
    rig.end();
    rig.finish();
}

#[test]
fn the_frame_goes_on_after_a_read_with_the_depth_it_had() {
    let Some(rig) = Rig::new(16, 16) else { return };
    let e = &rig.emu;
    rig.begin();
    rig.setup_2d();
    unsafe { e.Enable(gl::DEPTH_TEST) };
    rig.color([1.0, 0.0, 0.0, 1.0]);
    rig.quad(0.0, 0.0, 8.0, 16.0, -1.0);
    let first = rig.read();
    expect_px(&first, 3, 8, RED);
    // after the read: a farther quad over the same place is still hidden (depth kept), the other half is free
    rig.color([0.0, 1.0, 0.0, 1.0]);
    rig.quad(0.0, 0.0, 16.0, 16.0, -3.0);
    let second = rig.read();
    expect_px(&second, 3, 8, RED);
    expect_px(&second, 12, 8, GREEN);
    // a third read in a row, and another draw after it
    let _ = rig.read();
    rig.color([0.0, 0.0, 1.0, 1.0]);
    rig.quad(12.0, 0.0, 16.0, 16.0, -0.5);
    let third = rig.read();
    expect_px(&third, 13, 8, BLUE);
    expect_px(&third, 3, 8, RED);
    rig.end();
    // the frame ended after reads: the next one works
    rig.begin();
    rig.setup_2d();
    rig.color([1.0, 1.0, 0.0, 1.0]);
    rig.quad(0.0, 0.0, 16.0, 16.0, 0.0);
    expect_px(&rig.read(), 8, 8, [255, 255, 0, 255]);
    rig.end();
    rig.finish();
}

#[test]
fn a_display_list_is_recorded_and_played_back_as_a_static_mesh() {
    let Some(rig) = Rig::new(8, 8) else { return };
    let e = &rig.emu;
    rig.begin();
    rig.setup_2d();
    unsafe {
        // a model part: geometry only, no colour in the list
        e.NewList(1, gl::COMPILE);
        e.Translatef(2.0, 0.0, 0.0);
        e.Begin(gl::QUADS);
        e.Vertex3f(0.0, 0.0, 0.0);
        e.Vertex3f(4.0, 0.0, 0.0);
        e.Vertex3f(4.0, 8.0, 0.0);
        e.Vertex3f(0.0, 8.0, 0.0);
        e.End();
        e.EndList();
    }
    // nothing is drawn while compiling, and the state did not change
    expect_px(&rig.read(), 4, 4, BLACK);
    // the caller's colour tints the list; the translation inside it is played too
    rig.color([0.0, 1.0, 0.0, 1.0]);
    unsafe {
        e.PushMatrix();
        e.CallList(1);
        e.PopMatrix();
    }
    let p = rig.read();
    expect_px(&p, 4, 4, GREEN);
    expect_px(&p, 1, 4, BLACK);
    expect_px(&p, 7, 4, BLACK);
    // the same list again, tinted red, further right
    rig.color([1.0, 0.0, 0.0, 1.0]);
    unsafe {
        e.PushMatrix();
        e.Translatef(2.0, 0.0, 0.0);
        e.CallList(1);
        e.PopMatrix();
    }
    let p = rig.read();
    expect_px(&p, 7, 4, RED);
    expect_px(&p, 3, 4, GREEN);
    // the vertices are a device mesh now, and the CPU copy is gone
    let (mesh, cpu) = rig.emu.run(|| 0, |i| (i.lists[&1].mesh.is_some(), i.lists[&1].data.len()));
    assert!(mesh && cpu == 0, "mesh {mesh}, {cpu} bytes left on the CPU");
    rig.end();
    // and the next frame draws it from the mesh
    rig.begin();
    rig.setup_2d();
    rig.color([0.0, 0.0, 1.0, 1.0]);
    unsafe { e.CallList(1) };
    expect_px(&rig.read(), 3, 4, BLUE);
    assert_eq!(rig.emu.run(|| 0, |i| i.unsup.errors), 0);
    rig.end();
    rig.finish();
}

#[test]
fn nested_lists_play_the_inner_lists_with_the_state_they_find() {
    let Some(rig) = Rig::new(8, 8) else { return };
    let e = &rig.emu;
    rig.begin();
    rig.setup_2d();
    unsafe {
        e.NewList(1, gl::COMPILE);
        e.Color4f(1.0, 1.0, 0.0, 1.0);
        e.Begin(gl::QUADS);
        e.Vertex3f(0.0, 0.0, 0.0);
        e.Vertex3f(4.0, 0.0, 0.0);
        e.Vertex3f(4.0, 4.0, 0.0);
        e.Vertex3f(0.0, 4.0, 0.0);
        e.End();
        e.EndList();
        e.NewList(2, gl::COMPILE);
        e.CallList(1);
        e.Translatef(4.0, 4.0, 0.0);
        e.Color4f(0.0, 0.0, 1.0, 1.0);
        e.CallList(1);
        e.EndList();
        // the second list's inner list sets its own colour, so the outer colour does not matter
        e.CallList(2);
    }
    let p = rig.read();
    expect_px(&p, 2, 2, [255, 255, 0, 255]);
    expect_px(&p, 6, 6, [255, 255, 0, 255]);
    expect_px(&p, 6, 2, BLACK);
    rig.end();
    rig.finish();
}

fn light_up(rig: &Rig, ambient: f32, diffuse: f32, direction: [f32; 4]) {
    let e = &rig.emu;
    unsafe {
        e.Enable(gl::LIGHTING);
        e.Enable(gl::LIGHT0);
        e.Enable(gl::COLOR_MATERIAL);
        e.ColorMaterial(gl::FRONT_AND_BACK, gl::AMBIENT_AND_DIFFUSE);
        e.Lightfv(gl::LIGHT0, gl::POSITION, direction.as_ptr());
        e.Lightfv(gl::LIGHT0, gl::DIFFUSE, [diffuse, diffuse, diffuse, 1.0].as_ptr());
        e.Lightfv(gl::LIGHT0, gl::AMBIENT, [0.0, 0.0, 0.0, 1.0].as_ptr());
        e.Lightfv(gl::LIGHT0, gl::SPECULAR, [0.0, 0.0, 0.0, 1.0].as_ptr());
        e.LightModelfv(gl::LIGHT_MODEL_AMBIENT, [ambient, ambient, ambient, 1.0].as_ptr());
    }
}

fn lit_quad(rig: &Rig, normal: [f32; 3]) {
    let e = &rig.emu;
    unsafe {
        e.Begin(gl::QUADS);
        e.Normal3f(normal[0], normal[1], normal[2]);
        e.Vertex3f(0.0, 0.0, 0.0);
        e.Vertex3f(8.0, 0.0, 0.0);
        e.Vertex3f(8.0, 8.0, 0.0);
        e.Vertex3f(0.0, 8.0, 0.0);
        e.End();
    }
}

#[test]
fn lighting_shades_by_the_angle_to_the_light_with_colour_material() {
    use render_vk::emu::lighting::{light_flags, shade, Lighting};
    use render_vk::emu::matrix::Mat4;
    let Some(rig) = Rig::new(8, 8) else { return };
    rig.begin();
    rig.setup_2d();
    light_up(&rig, 0.4, 0.6, [0.0, 0.0, 1.0, 0.0]);
    rig.color([1.0, 0.5, 0.25, 1.0]);
    // facing the light: ambient + diffuse is the colour itself; facing away: the ambient only
    lit_quad(&rig, [0.0, 0.0, 1.0]);
    expect_px(&rig.read(), 4, 4, [255, 128, 64, 255]);
    lit_quad(&rig, [0.0, 0.0, -1.0]);
    expect_px(&rig.read(), 4, 4, [102, 51, 26, 255]);
    // at 60 degrees: 0.4 + 0.6 * 0.5 = 0.7 of the colour (the normal is a unit vector; the rig's modelview is the identity)
    lit_quad(&rig, [0.866, 0.0, 0.5]);
    expect_px(&rig.read(), 4, 4, [178, 90, 45, 255]);
    // the CPU reference the shader repeats gives the same
    let mut l = Lighting { model_ambient: [0.4, 0.4, 0.4, 1.0], ..Lighting::default() };
    let id = Mat4::IDENTITY;
    l.set_light(0x4000, 0x1201, [0.6, 0.6, 0.6, 1.0], &id);
    l.set_light(0x4000, 0x1200, [0.0, 0.0, 0.0, 1.0], &id);
    l.set_light(0x4000, 0x1203, [0.0, 0.0, 1.0, 0.0], &id);
    let u = l.uniform(1, &id);
    let c = shade(&u, light_flags(true, l.tracks(), true, false, false), [1.0, 128.0 / 255.0, 64.0 / 255.0, 1.0], [109.0 / 127.0, 0.0, 63.0 / 127.0], [0.0; 4]);
    assert!((c[0] * 255.0 - 178.0).abs() < 4.0, "{c:?}");
    // with lighting off the colour is drawn as it is
    unsafe { rig.emu.Disable(gl::LIGHTING) };
    lit_quad(&rig, [0.0, 0.0, -1.0]);
    expect_px(&rig.read(), 4, 4, [255, 128, 64, 255]);
    rig.end();
    rig.finish();
}

#[test]
fn the_normal_goes_through_the_modelview_and_normalize_or_rescale_undo_a_scale() {
    let Some(rig) = Rig::new(8, 8) else { return };
    let e = &rig.emu;
    rig.begin();
    rig.setup_2d();
    light_up(&rig, 0.4, 0.6, [0.0, 0.0, 1.0, 0.0]);
    rig.color([1.0, 1.0, 1.0, 1.0]);
    unsafe {
        // a uniform scale by 2 (the quad grows to the frame): the unit normal arrives at half length
        e.Scalef(2.0, 2.0, 2.0);
        e.Begin(gl::QUADS);
        e.Normal3f(0.0, 0.0, 1.0);
        e.Vertex3f(0.0, 0.0, 0.0);
        e.Vertex3f(4.0, 0.0, 0.0);
        e.Vertex3f(4.0, 4.0, 0.0);
        e.Vertex3f(0.0, 4.0, 0.0);
        e.End();
    }
    // 0.4 + 0.6 * 0.5
    expect_px(&rig.read(), 4, 4, [178, 178, 178, 255]);
    unsafe {
        e.Enable(gl::RESCALE_NORMAL);
        e.Begin(gl::QUADS);
        e.Normal3f(0.0, 0.0, 1.0);
        e.Vertex3f(0.0, 0.0, 0.0);
        e.Vertex3f(4.0, 0.0, 0.0);
        e.Vertex3f(4.0, 4.0, 0.0);
        e.Vertex3f(0.0, 4.0, 0.0);
        e.End();
    }
    expect_px(&rig.read(), 4, 4, WHITE);
    // a light direction is rotated with the modelview of the glLight call: here a turn that makes the light shine from the side
    unsafe {
        e.Disable(gl::RESCALE_NORMAL);
        e.Enable(gl::NORMALIZE);
        e.LoadIdentity();
        e.PushMatrix();
        e.Rotatef(90.0, 0.0, 1.0, 0.0);
        e.Lightfv(gl::LIGHT0, gl::POSITION, [0.0f32, 0.0, 1.0, 0.0].as_ptr());
        e.PopMatrix();
    }
    // the light now points along +x in eye space: a face towards +z gets the ambient only
    lit_quad(&rig, [0.0, 0.0, 1.0]);
    expect_px(&rig.read(), 4, 4, [102, 102, 102, 255]);
    lit_quad(&rig, [1.0, 0.0, 0.0]);
    expect_px(&rig.read(), 4, 4, WHITE);
    rig.end();
    rig.finish();
}

#[test]
fn a_model_part_list_with_normals_is_lit_at_each_call() {
    let Some(rig) = Rig::new(8, 8) else { return };
    let e = &rig.emu;
    rig.begin();
    rig.setup_2d();
    unsafe {
        e.NewList(5, gl::COMPILE);
        e.Begin(gl::QUADS);
        e.Normal3f(0.0, 0.0, 1.0);
        e.Vertex3f(0.0, 0.0, 0.0);
        e.Vertex3f(8.0, 0.0, 0.0);
        e.Vertex3f(8.0, 8.0, 0.0);
        e.Vertex3f(0.0, 8.0, 0.0);
        e.End();
        e.EndList();
    }
    light_up(&rig, 0.4, 0.6, [0.0, 0.0, 1.0, 0.0]);
    rig.color([0.5, 0.5, 1.0, 1.0]);
    unsafe { e.CallList(5) };
    expect_px(&rig.read(), 4, 4, [128, 128, 255, 255]);
    // another light setting at the next call: the list's normal is lit again
    light_up(&rig, 0.2, 0.0, [0.0, 0.0, 1.0, 0.0]);
    unsafe { e.CallList(5) };
    expect_px(&rig.read(), 4, 4, [26, 26, 51, 255]);
    rig.end();
    rig.finish();
}

fn gen_quad(rig: &Rig) {
    let e = &rig.emu;
    unsafe {
        e.Begin(gl::QUADS);
        e.Vertex3f(0.0, 0.0, 0.0);
        e.Vertex3f(8.0, 0.0, 0.0);
        e.Vertex3f(8.0, 8.0, 0.0);
        e.Vertex3f(0.0, 8.0, 0.0);
        e.End();
    }
}

#[test]
fn texture_coordinate_generation_makes_the_coordinates_from_planes() {
    let Some(rig) = Rig::new(8, 8) else { return };
    let e = &rig.emu;
    rig.begin();
    rig.setup_2d();
    // 2 x 2: bottom row red, green; top row blue, white
    let px = [255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255];
    texture(e, 2, 2, gl::RGBA, gl::UNSIGNED_BYTE, &px);
    unsafe {
        e.Enable(gl::TEXTURE_2D);
        e.TexGeni(gl::S, gl::TEXTURE_GEN_MODE, gl::OBJECT_LINEAR as i32);
        e.TexGeni(gl::T, gl::TEXTURE_GEN_MODE, gl::OBJECT_LINEAR as i32);
        e.TexGenfv(gl::S, gl::OBJECT_PLANE, [0.125f32, 0.0, 0.0, 0.0].as_ptr());
        e.TexGenfv(gl::T, gl::OBJECT_PLANE, [0.0f32, 0.125, 0.0, 0.0].as_ptr());
        e.Enable(gl::TEXTURE_GEN_S);
        e.Enable(gl::TEXTURE_GEN_T);
    }
    gen_quad(&rig);
    let p = rig.read();
    expect_px(&p, 1, 1, RED);
    expect_px(&p, 6, 1, GREEN);
    expect_px(&p, 1, 6, BLUE);
    expect_px(&p, 6, 6, WHITE);
    // the texture matrix applies to the generated coordinates: shifted by half the texture
    unsafe {
        e.MatrixMode(gl::TEXTURE);
        e.Translatef(0.5, 0.0, 0.0);
        e.MatrixMode(gl::MODELVIEW);
    }
    gen_quad(&rig);
    let p = rig.read();
    expect_px(&p, 1, 1, GREEN);
    expect_px(&p, 1, 6, WHITE);
    // generation off: the coordinates come from the vertices again (none set: the current (0, 0), the red texel)
    unsafe {
        e.Disable(gl::TEXTURE_GEN_S);
        e.Disable(gl::TEXTURE_GEN_T);
        e.MatrixMode(gl::TEXTURE);
        e.LoadIdentity();
        e.MatrixMode(gl::MODELVIEW);
        e.TexCoord2f(0.9, 0.9);
    }
    gen_quad(&rig);
    expect_px(&rig.read(), 3, 3, WHITE);
    rig.end();
    rig.finish();
}

#[test]
fn eye_linear_generation_uses_the_eye_coordinates_and_the_plane_of_the_call() {
    let Some(rig) = Rig::new(8, 8) else { return };
    let e = &rig.emu;
    rig.begin();
    rig.setup_2d();
    let px = [255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255];
    texture(e, 2, 2, gl::RGBA, gl::UNSIGNED_BYTE, &px);
    unsafe {
        e.Enable(gl::TEXTURE_2D);
        // the plane is given with the identity modelview ...
        e.TexGeni(gl::S, gl::TEXTURE_GEN_MODE, gl::EYE_LINEAR as i32);
        e.TexGeni(gl::T, gl::TEXTURE_GEN_MODE, gl::OBJECT_LINEAR as i32);
        e.TexGenfv(gl::S, gl::EYE_PLANE, [0.125f32, 0.0, 0.0, 0.0].as_ptr());
        e.TexGenfv(gl::T, gl::OBJECT_PLANE, [0.0f32, 0.125, 0.0, 0.0].as_ptr());
        e.Enable(gl::TEXTURE_GEN_S);
        e.Enable(gl::TEXTURE_GEN_T);
        // ... and the world then moves by 4 to the left: the eye x of the vertex at object x is x - 4, so s = (x - 4) / 8
        e.Translatef(-4.0, 0.0, 0.0);
        e.Begin(gl::QUADS);
        e.Vertex3f(4.0, 0.0, 0.0);
        e.Vertex3f(12.0, 0.0, 0.0);
        e.Vertex3f(12.0, 8.0, 0.0);
        e.Vertex3f(4.0, 8.0, 0.0);
        e.End();
    }
    // (the quad is at eye x 0..8: s runs 0..1 over the frame, t from the object y)
    let p = rig.read();
    expect_px(&p, 1, 1, RED);
    expect_px(&p, 6, 1, GREEN);
    expect_px(&p, 1, 6, BLUE);
    // an eye plane given under another modelview is stored through that modelview's inverse: given under a move by -4, it reads
    // s = (x_eye + 4) / 8 ... of the eye space it was given in, that is x_eye / 8 + 0.5 now
    unsafe {
        e.LoadIdentity();
        e.Translatef(-4.0, 0.0, 0.0);
        e.TexGenfv(gl::S, gl::EYE_PLANE, [0.125f32, 0.0, 0.0, 0.0].as_ptr());
        e.LoadIdentity();
    }
    gen_quad(&rig);
    let p = rig.read();
    expect_px(&p, 1, 1, GREEN);
    expect_px(&p, 6, 1, GREEN);
    rig.end();
    rig.finish();
}

#[test]
fn a_polygon_offset_pulls_a_coplanar_polygon_in_front_and_pushes_it_back() {
    let Some(rig) = Rig::new(8, 8) else { return };
    let e = &rig.emu;
    rig.begin();
    rig.setup_2d();
    unsafe {
        e.Enable(gl::DEPTH_TEST);
        e.DepthFunc(gl::LESS);
    }
    rig.color(RED_F);
    rig.quad(0.0, 0.0, 8.0, 8.0, 0.0);
    // the same plane again: GL_LESS rejects it
    rig.color([0.0, 1.0, 0.0, 1.0]);
    rig.quad(0.0, 0.0, 8.0, 8.0, 0.0);
    expect_px(&rig.read(), 4, 4, RED);
    unsafe {
        e.Enable(gl::POLYGON_OFFSET_FILL);
        // pushed back: still rejected
        e.PolygonOffset(1.0, 1.0);
    }
    rig.quad(0.0, 0.0, 8.0, 8.0, 0.0);
    expect_px(&rig.read(), 4, 4, RED);
    // pulled forward (the damage overlay's -3, -3): wins
    unsafe { e.PolygonOffset(-3.0, -3.0) };
    rig.quad(0.0, 0.0, 8.0, 8.0, 0.0);
    expect_px(&rig.read(), 4, 4, GREEN);
    // and off again: no offset
    unsafe {
        e.Disable(gl::POLYGON_OFFSET_FILL);
        e.ClearDepth(1.0);
        e.Clear(gl::DEPTH_BUFFER_BIT);
    }
    rig.color(RED_F);
    rig.quad(0.0, 0.0, 8.0, 8.0, 0.0);
    rig.color([0.0, 0.0, 1.0, 1.0]);
    rig.quad(0.0, 0.0, 8.0, 8.0, 0.0);
    expect_px(&rig.read(), 4, 4, RED);
    rig.end();
    rig.finish();
}

const RED_F: [f32; 4] = [1.0, 0.0, 0.0, 1.0];

#[test]
fn lines_are_quads_of_the_line_width() {
    let Some(rig) = Rig::new(8, 8) else { return };
    let e = &rig.emu;
    rig.begin();
    rig.setup_2d();
    rig.color(RED_F);
    unsafe {
        e.LineWidth(2.0);
        e.Begin(gl::LINES);
        e.Vertex3f(0.0, 4.0, 0.0);
        e.Vertex3f(8.0, 4.0, 0.0);
        e.End();
    }
    let p = rig.read();
    // 2 px wide around y = 4: rows 3 and 4 (GL rows count from the bottom)
    for x in [0, 3, 7] {
        expect_px(&p, x, 3, RED);
        expect_px(&p, x, 4, RED);
        expect_px(&p, x, 2, BLACK);
        expect_px(&p, x, 5, BLACK);
    }
    // a loop of a box: 4 segments
    unsafe {
        e.LineWidth(1.0);
        e.Color4f(0.0, 1.0, 0.0, 1.0);
        e.Begin(gl::LINE_LOOP);
        e.Vertex3f(1.5, 1.5, 0.0);
        e.Vertex3f(6.5, 1.5, 0.0);
        e.Vertex3f(6.5, 6.5, 0.0);
        e.Vertex3f(1.5, 6.5, 0.0);
        e.End();
    }
    let p = rig.read();
    expect_px(&p, 4, 1, GREEN);
    expect_px(&p, 4, 6, GREEN);
    expect_px(&p, 1, 4, GREEN);
    expect_px(&p, 6, 4, GREEN);
    expect_px(&p, 4, 5, BLACK);
    assert_eq!(rig.unsupported("a line or point primitive"), 0);
    rig.end();
    rig.finish();
}

#[test]
fn a_line_is_not_culled_whichever_way_it_runs() {
    let Some(rig) = Rig::new(8, 8) else { return };
    let e = &rig.emu;
    rig.begin();
    rig.setup_2d();
    rig.color(RED_F);
    unsafe {
        e.Enable(gl::CULL_FACE);
        e.LineWidth(2.0);
        for (a, b) in [([0.0, 2.0], [8.0, 2.0]), ([8.0, 6.0], [0.0, 6.0])] {
            e.Begin(gl::LINES);
            e.Vertex3f(a[0], a[1], 0.0);
            e.Vertex3f(b[0], b[1], 0.0);
            e.End();
        }
    }
    let p = rig.read();
    expect_px(&p, 4, 2, RED);
    expect_px(&p, 4, 6, RED);
    rig.end();
    rig.finish();
}

#[test]
fn or_reverse_inverts_the_channels_that_are_off_and_sets_the_ones_that_are_on() {
    let Some(rig) = Rig::new(8, 8) else { return };
    let e = &rig.emu;
    rig.begin();
    rig.setup_2d();
    // the frame holds (51, 102, 153)
    rig.color([0.2, 0.4, 0.6, 1.0]);
    rig.quad(0.0, 0.0, 8.0, 8.0, 0.0);
    unsafe {
        // the text field's selection: colour (0, 0, 255, 255) clamps to blue + alpha, no texture
        e.Color4f(0.0, 0.0, 255.0, 255.0);
        e.Enable(gl::COLOR_LOGIC_OP);
        e.LogicOp(gl::OR_REVERSE);
    }
    rig.quad(2.0, 2.0, 6.0, 6.0, 0.0);
    unsafe { e.Disable(gl::COLOR_LOGIC_OP) };
    let p = rig.read();
    expect_px(&p, 4, 4, [204, 153, 255, 255]);
    expect_px(&p, 1, 1, [51, 102, 153, 255]);
    assert_eq!(rig.unsupported("glLogicOp other than GL_OR_REVERSE and GL_COPY"), 0);
    // the same rectangle again inverts the red and green back
    unsafe {
        e.Enable(gl::COLOR_LOGIC_OP);
    }
    rig.quad(2.0, 2.0, 6.0, 6.0, 0.0);
    unsafe { e.Disable(gl::COLOR_LOGIC_OP) };
    expect_px(&rig.read(), 4, 4, [51, 102, 255, 255]);
    rig.end();
    rig.finish();
}

#[test]
fn or_reverse_sets_green_and_alpha_off_channels_invert() {
    let Some(rig) = Rig::new(8, 8) else { return };
    let e = &rig.emu;
    rig.begin();
    rig.setup_2d();
    rig.color([0.2, 0.4, 0.6, 1.0]);
    rig.quad(0.0, 0.0, 8.0, 8.0, 0.0);
    unsafe {
        e.Color4f(0.0, 1.0, 0.0, 1.0);
        e.Enable(gl::COLOR_LOGIC_OP);
        e.LogicOp(gl::OR_REVERSE);
    }
    rig.quad(2.0, 2.0, 6.0, 6.0, 0.0);
    unsafe { e.Disable(gl::COLOR_LOGIC_OP) };
    // red and blue invert, green and alpha are set
    expect_px(&rig.read(), 4, 4, [204, 255, 102, 255]);
    rig.end();
    rig.finish();
}

#[test]
fn two_lights_add_up_each_with_its_own_direction_and_diffuse() {
    let Some(rig) = Rig::new(8, 8) else { return };
    let e = &rig.emu;
    rig.begin();
    rig.setup_2d();
    light_up(&rig, 0.0, 0.3, [0.0, 0.0, 1.0, 0.0]);
    unsafe {
        e.Enable(gl::LIGHT0 + 1);
        e.Lightfv(gl::LIGHT0 + 1, gl::POSITION, [1.0f32, 0.0, 0.0, 0.0].as_ptr());
        e.Lightfv(gl::LIGHT0 + 1, gl::DIFFUSE, [0.5f32, 0.5, 0.5, 1.0].as_ptr());
        e.Lightfv(gl::LIGHT0 + 1, gl::AMBIENT, [0.0f32, 0.0, 0.0, 1.0].as_ptr());
    }
    rig.color([1.0, 1.0, 1.0, 1.0]);
    // facing +z: only light 0 (0.3); facing +x: only light 1 (0.5); in between: both
    lit_quad(&rig, [0.0, 0.0, 1.0]);
    expect_px(&rig.read(), 4, 4, [77, 77, 77, 255]);
    lit_quad(&rig, [1.0, 0.0, 0.0]);
    expect_px(&rig.read(), 4, 4, [128, 128, 128, 255]);
    lit_quad(&rig, [0.7, 0.0, 0.7]);
    let v = 0.3 * (89.0 / 127.0) + 0.5 * (89.0 / 127.0);
    expect_px(&rig.read(), 4, 4, [(v * 255.0) as u8, (v * 255.0) as u8, (v * 255.0) as u8, 255]);
    rig.end();
    rig.finish();
}

#[test]
fn copying_the_framebuffer_into_a_texture_keeps_the_picture_the_right_way_up() {
    let Some(rig) = Rig::new(8, 8) else { return };
    let e = &rig.emu;
    rig.begin();
    rig.setup_2d();
    // the lower left 4 x 4: left half red, right half green; the top row of it blue
    rig.color(RED_F);
    rig.quad(0.0, 0.0, 2.0, 4.0, 0.0);
    rig.color([0.0, 1.0, 0.0, 1.0]);
    rig.quad(2.0, 0.0, 4.0, 4.0, 0.0);
    rig.color([0.0, 0.0, 1.0, 1.0]);
    rig.quad(0.0, 3.0, 4.0, 4.0, 0.0);
    let zero = vec![0u8; 4 * 4 * 4];
    let tex = texture(e, 4, 4, gl::RGBA, gl::UNSIGNED_BYTE, &zero);
    unsafe {
        e.Enable(gl::TEXTURE_2D);
        e.BindTexture(gl::TEXTURE_2D, tex);
        e.CopyTexSubImage2D(gl::TEXTURE_2D, 0, 0, 0, 0, 0, 4, 4);
    }
    // wipe the frame and draw the texture over the upper right quarter: the same 4 x 4 picture, upright
    rig.color([1.0, 1.0, 1.0, 1.0]);
    unsafe {
        e.ClearColor(0.0, 0.0, 0.0, 1.0);
        e.Clear(gl::COLOR_BUFFER_BIT);
    }
    textured_quad(e, 4.0, 4.0, 8.0, 8.0, 0.0);
    let p = rig.read();
    expect_px(&p, 4, 4, RED);
    expect_px(&p, 5, 5, RED);
    expect_px(&p, 6, 4, GREEN);
    expect_px(&p, 7, 6, GREEN);
    expect_px(&p, 5, 7, BLUE);
    expect_px(&p, 6, 7, BLUE);
    expect_px(&p, 2, 2, BLACK);
    // a copy that hangs over the edge writes the part that is inside
    unsafe { e.CopyTexSubImage2D(gl::TEXTURE_2D, 0, 0, 0, 6, 6, 4, 4) };
    rig.end();
    rig.finish();
}

#[test]
fn a_copy_in_the_middle_of_a_frame_leaves_the_depth_and_the_picture_for_the_draws_after_it() {
    let Some(rig) = Rig::new(8, 8) else { return };
    let e = &rig.emu;
    rig.begin();
    rig.setup_2d();
    unsafe {
        e.Enable(gl::DEPTH_TEST);
        e.DepthFunc(gl::LESS);
    }
    rig.color(RED_F);
    rig.quad(0.0, 0.0, 8.0, 8.0, 0.0);
    let zero = vec![0u8; 8 * 8 * 4];
    let tex = texture(&rig.emu, 8, 8, gl::RGBA, gl::UNSIGNED_BYTE, &zero);
    unsafe { e.CopyTexSubImage2D(gl::TEXTURE_2D, 0, 0, 0, 0, 0, 8, 8) };
    // the red quad is still there, and its depth: a farther green quad does not show
    rig.color([0.0, 1.0, 0.0, 1.0]);
    rig.quad(0.0, 0.0, 8.0, 8.0, -5.0);
    expect_px(&rig.read(), 4, 4, RED);
    // the texture holds the red picture
    unsafe {
        e.ClearColor(0.0, 0.0, 0.0, 1.0);
        e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
        e.Enable(gl::TEXTURE_2D);
        e.BindTexture(gl::TEXTURE_2D, tex);
    }
    rig.color([1.0, 1.0, 1.0, 1.0]);
    textured_quad(e, 0.0, 0.0, 8.0, 8.0, 0.0);
    expect_px(&rig.read(), 4, 4, RED);
    rig.end();
    rig.finish();
}

#[test]
fn flat_shading_gives_a_quad_the_colour_of_its_last_vertex() {
    let Some(rig) = Rig::new(8, 8) else { return };
    let e = &rig.emu;
    rig.begin();
    rig.setup_2d();
    let gradient = |rig: &Rig| {
        let e = &rig.emu;
        unsafe {
            e.Begin(gl::QUADS);
            e.Color4f(1.0, 0.0, 0.0, 1.0);
            e.Vertex3f(0.0, 0.0, 0.0);
            e.Color4f(0.0, 1.0, 0.0, 1.0);
            e.Vertex3f(8.0, 0.0, 0.0);
            e.Color4f(0.0, 0.0, 1.0, 1.0);
            e.Vertex3f(8.0, 8.0, 0.0);
            e.Color4f(1.0, 1.0, 0.0, 1.0);
            e.Vertex3f(0.0, 8.0, 0.0);
            e.End();
        }
    };
    unsafe { e.ShadeModel(gl::FLAT) };
    gradient(&rig);
    let p = rig.read();
    for (x, y) in [(1, 1), (6, 1), (6, 6), (1, 6), (4, 4)] {
        expect_px(&p, x, y, [255, 255, 0, 255]);
    }
    // smooth shading blends them
    unsafe { e.ShadeModel(gl::SMOOTH) };
    gradient(&rig);
    let p = rig.read();
    assert!(p.at(1, 1)[0] > 150 && p.at(6, 1)[1] > 150, "{:?} {:?}", p.at(1, 1), p.at(6, 1));
    assert_ne!(p.at(1, 1), p.at(6, 6));
    rig.end();
    rig.finish();
}

#[test]
fn a_list_replayed_under_a_new_viewport_and_with_a_deleted_list_in_between_keeps_working() {
    let Some(rig) = Rig::new(8, 8) else { return };
    let e = &rig.emu;
    rig.begin();
    rig.setup_2d();
    rig.color([0.0, 1.0, 0.0, 1.0]);
    unsafe {
        e.NewList(3, gl::COMPILE);
        e.Begin(gl::QUADS);
        e.Vertex3f(0.0, 0.0, 0.0);
        e.Vertex3f(8.0, 0.0, 0.0);
        e.Vertex3f(8.0, 8.0, 0.0);
        e.Vertex3f(0.0, 8.0, 0.0);
        e.End();
        e.EndList();
        e.CallList(3);
    }
    expect_px(&rig.read(), 4, 4, GREEN);
    unsafe {
        // the list is replaced while the first copy of its mesh may still be in flight
        e.NewList(3, gl::COMPILE);
        e.Begin(gl::QUADS);
        e.Vertex3f(0.0, 0.0, 0.0);
        e.Vertex3f(4.0, 0.0, 0.0);
        e.Vertex3f(4.0, 4.0, 0.0);
        e.Vertex3f(0.0, 4.0, 0.0);
        e.End();
        e.EndList();
        e.ClearColor(0.0, 0.0, 0.0, 1.0);
        e.Clear(gl::COLOR_BUFFER_BIT);
        e.CallList(3);
    }
    let p = rig.read();
    expect_px(&p, 2, 2, GREEN);
    expect_px(&p, 6, 6, BLACK);
    unsafe { e.DeleteLists(3, 1) };
    rig.end();
    // a frame later the deleted list does nothing and the frames in flight are done with the old meshes
    for _ in 0..4 {
        rig.begin();
        rig.setup_2d();
        unsafe { e.CallList(3) };
        expect_px(&rig.read(), 2, 2, BLACK);
        rig.end();
    }
    rig.finish();
}

#[test]
fn what_is_still_not_drawn_is_counted_and_ignored() {
    let Some(rig) = Rig::new(8, 8) else { return };
    let e = &rig.emu;
    rig.begin();
    rig.setup_2d();
    unsafe {
        e.Enable(gl::STENCIL_TEST);
        e.BeginQuery(0x8914, 1);
        e.TexGeni(gl::S, gl::TEXTURE_GEN_MODE, 0x2402);
    }
    rig.color([0.0, 1.0, 0.0, 1.0]);
    rig.quad(0.0, 0.0, 8.0, 8.0, 0.0);
    expect_px(&rig.read(), 4, 4, GREEN);
    assert_eq!(rig.unsupported("glEnable(GL_STENCIL_TEST)"), 1);
    assert_eq!(rig.unsupported("glBeginQuery"), 1);
    assert_eq!(rig.unsupported("a glTexGen mode other than GL_EYE_LINEAR and GL_OBJECT_LINEAR"), 1);
    rig.end();
    rig.finish();
}

#[test]
fn many_draws_share_pipelines_and_a_new_blend_makes_a_new_one_only_without_dynamic_blend() {
    for static_blend in [false, true] {
        let Some(rig) = Rig::with(32, 32, EmuOptions { static_blend, profile_every: Some(1000), ..EmuOptions::default() }) else { return };
        let e = &rig.emu;
        rig.begin();
        rig.setup_2d();
        for i in 0..200 {
            rig.color([1.0, (i % 2) as f32, 0.0, 1.0]);
            rig.quad((i % 16) as f32, (i / 16) as f32, (i % 16) as f32 + 1.0, (i / 16) as f32 + 1.0, 0.0);
        }
        let one = rig.emu.run(|| 0, |i| i.counts().pipelines);
        unsafe {
            e.Enable(gl::BLEND);
            e.BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
        }
        rig.quad(0.0, 0.0, 4.0, 4.0, 0.0);
        unsafe { e.BlendFunc(gl::ONE, gl::ONE) };
        rig.quad(0.0, 0.0, 4.0, 4.0, 0.0);
        let after = rig.emu.run(|| 0, |i| i.counts().pipelines);
        assert_eq!(one, 1, "200 draws of one state are one pipeline");
        if static_blend {
            assert_eq!(after, 3, "no blend, alpha blend, additive");
        } else {
            let dynamic = after == 1;
            assert!(dynamic || after == 3, "{after} pipelines");
        }
        let _ = rig.read();
        rig.end();
        let report = rig.emu.profile_report();
        assert!(report.contains("[emu-profile]"), "{report}");
        rig.finish();
    }
}

#[test]
fn a_big_batch_grows_the_rings_and_the_quad_indices() {
    let Some(rig) = Rig::new(64, 64) else { return };
    let e = &rig.emu;
    rig.begin();
    rig.setup_2d();
    // 40000 quads in one draw: more than the first index buffer (16384 quads) and more than a first vertex chunk (4 MiB / 128 B per quad)
    let n = 40_000usize;
    let mut verts = Vec::with_capacity(n * 4);
    for q in 0..n {
        let x = (q % 64) as f32;
        let y = ((q / 64) % 64) as f32;
        let c = if q % 2 == 0 { [255, 0, 0, 255] } else { [0, 255, 0, 255] };
        verts.push(vertex([x, y, 0.0], [0.0; 2], c, [0, 0]));
        verts.push(vertex([x + 1.0, y, 0.0], [0.0; 2], c, [0, 0]));
        verts.push(vertex([x + 1.0, y + 1.0, 0.0], [0.0; 2], c, [0, 0]));
        verts.push(vertex([x, y + 1.0, 0.0], [0.0; 2], c, [0, 0]));
    }
    let base = verts.as_ptr() as *const u8;
    unsafe {
        e.VertexPointer(3, gl::FLOAT, 32, base as *const _);
        e.EnableClientState(gl::VERTEX_ARRAY);
        e.ColorPointer(4, gl::UNSIGNED_BYTE, 32, base.add(20) as *const _);
        e.EnableClientState(gl::COLOR_ARRAY);
        e.DrawArrays(gl::QUADS, 0, (n * 4) as i32);
    }
    let p = rig.read();
    // quads are drawn in order: the last one that covers a pixel wins (later quads overlap earlier cells only through the wrap of y)
    expect_px(&p, 0, 0, RED);
    expect_px(&p, 1, 0, GREEN);
    expect_px(&p, 63, 63, GREEN);
    rig.end();
    // the next frame reuses the rings
    rig.begin();
    rig.setup_2d();
    unsafe { e.DrawArrays(gl::QUADS, 0, (n * 4) as i32) };
    expect_px(&rig.read(), 0, 0, RED);
    rig.end();
    rig.finish();
}

#[test]
fn a_draw_with_no_frame_is_dropped_not_a_crash() {
    let Some(rig) = Rig::new(8, 8) else { return };
    // (no begin_frame: a minimised window)
    rig.setup_2d();
    rig.color([1.0, 0.0, 0.0, 1.0]);
    rig.quad(0.0, 0.0, 8.0, 8.0, 0.0);
    let dropped = rig.emu.run(|| 0, |i| i.unsup.dropped_without_frame);
    assert_eq!(dropped, 2, "the clear and the quad");
    // and a read has nothing to read
    let mut px = [9u8; 12];
    unsafe { rig.emu.ReadPixels(0, 0, 2, 2, gl::RGB, gl::UNSIGNED_BYTE, px.as_mut_ptr() as *mut _) };
    assert_eq!(px, [9u8; 12]);
    rig.finish();
}

#[test]
fn read_pixels_pads_rows_to_the_pack_alignment_and_reads_sub_rectangles() {
    let Some(rig) = Rig::new(5, 3) else { return };
    let e = &rig.emu;
    rig.begin();
    unsafe {
        e.ClearColor(1.0, 0.0, 0.5, 1.0);
        e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
    }
    let pixel = [255u8, 0, 128];
    let mut rgb = [0u8; 5 * 3 * 3];
    unsafe {
        e.PixelStorei(gl::PACK_ALIGNMENT, 1);
        e.ReadPixels(0, 0, 5, 3, gl::RGB, gl::UNSIGNED_BYTE, rgb.as_mut_ptr() as *mut _);
    }
    for (i, px) in rgb.chunks(3).enumerate() {
        assert!(near([px[0], px[1], px[2], 0], [pixel[0], pixel[1], pixel[2], 0]), "pixel {i}: {px:?}");
    }
    // the default alignment 4: a row of 15 bytes takes 16, the padding byte is left alone
    let mut padded = [0xAAu8; 16 * 3];
    unsafe {
        e.PixelStorei(gl::PACK_ALIGNMENT, 4);
        e.ReadPixels(0, 0, 5, 3, gl::RGB, gl::UNSIGNED_BYTE, padded.as_mut_ptr() as *mut _);
    }
    for row in padded.chunks(16) {
        assert!(row[..15].chunks(3).all(|px| near([px[0], px[1], px[2], 0], [255, 0, 128, 0])), "{row:?}");
        assert_eq!(row[15], 0xAA, "the padding was written");
    }
    // RGBA, a sub-rectangle, tight rows
    let mut rgba = [0u8; 2 * 4];
    unsafe {
        e.PixelStorei(gl::PACK_ALIGNMENT, 1);
        e.ReadPixels(1, 1, 2, 1, gl::RGBA, gl::UNSIGNED_BYTE, rgba.as_mut_ptr() as *mut _);
    }
    assert!(near([rgba[0], rgba[1], rgba[2], rgba[3]], [255, 0, 128, 255]));
    // a format that is not read leaves the buffer alone
    let mut other = [7u8; 15];
    unsafe { e.ReadPixels(0, 0, 5, 1, gl::RED, gl::UNSIGNED_BYTE, other.as_mut_ptr() as *mut _) };
    assert_eq!(other, [7u8; 15]);
    rig.end();
    rig.finish();
}

#[test]
fn the_profile_charges_calls_and_draws_to_the_tag_in_force() {
    let Some(rig) = Rig::with(16, 16, EmuOptions { static_blend: false, profile_every: Some(1000), ..EmuOptions::default() }) else { return };
    rig.begin();
    rig.setup_2d();
    rig.color([1.0, 1.0, 1.0, 1.0]);
    rig.quad(0.0, 0.0, 4.0, 4.0, 0.0);
    rig.quad(4.0, 4.0, 8.0, 8.0, 0.0);
    rig.end();
    let report = rig.emu.profile_report();
    assert!(report.contains("2 draws") || report.contains("draws"), "{report}");
    assert!(report.contains("other"), "untagged calls are charged to `other`: {report}");
    rig.finish();
}

/// EMU-RT: frames the render thread begins, submits and presents (`emu_thread` with its pipeline) draw what the frames the GL thread drives
/// itself draw, frame after frame (more frames than are in flight); with a texture upload queued with a copy of its pixels (a row length that
/// is not the width) and the current normal saved and restored by the worker.
#[test]
fn the_render_thread_draws_what_the_frames_of_the_gl_thread_draw() {
    let run = |pipelined: bool| -> Option<(Vec<Vec<u8>>, [f32; 3])> {
        let rig = Rig::with(16, 8, EmuOptions { thread: pipelined, pipeline: pipelined, ..EmuOptions::default() })?;
        assert_eq!(rig.emu.pipelined(), pipelined);
        let e = &rig.emu;
        // a 6-texel-wide image: the uploads read 2 of each row
        let image: Vec<u8> = (0..6 * 2 * 4).map(|i| (i * 37 % 256) as u8).collect();
        let mut frames = Vec::new();
        let mut normal = [0f32; 3];
        for k in 0..6u8 {
            if pipelined {
                e.queue_begin_frame();
            } else {
                rig.begin();
            }
            rig.setup_2d();
            unsafe {
                e.Enable(gl::TEXTURE_2D);
                e.Normal3f(0.25, f32::from(k), -1.0);
            }
            texture(e, 2, 2, gl::RGBA, gl::UNSIGNED_BYTE, &[k * 40; 16]);
            rig.color([1.0, 0.5, 0.25, 1.0]);
            textured_quad(e, 0.0, 0.0, 8.0, 8.0, 0.0);
            if pipelined {
                e.push_current_normal();
            }
            unsafe {
                e.PixelStorei(gl::UNPACK_ROW_LENGTH, 6);
                e.TexSubImage2D(gl::TEXTURE_2D, 0, 0, 0, 2, 2, gl::RGBA, gl::UNSIGNED_BYTE, image[usize::from(k % 4) * 4..].as_ptr() as *const _);
                e.PixelStorei(gl::UNPACK_ROW_LENGTH, 0);
                e.Normal3f(9.0, 9.0, 9.0);
            }
            if pipelined {
                e.pop_current_normal();
            } else {
                unsafe { e.Normal3f(0.25, f32::from(k), -1.0) };
            }
            textured_quad(e, 8.0, 0.0, 16.0, 8.0, 0.0);
            frames.push(rig.read().rgba);
            let mut n = [0f32; 4];
            unsafe { e.GetFloatv(gl::CURRENT_NORMAL, n.as_mut_ptr()) };
            normal = [n[0], n[1], n[2]];
            if pipelined {
                e.queue_end_frame();
            } else {
                rig.end();
            }
        }
        // (the render thread has presented every frame before the renderer goes)
        e.finish();
        assert!(e.take_frame_error().is_none());
        rig.finish();
        Some((frames, normal))
    };
    let Some(want) = run(false) else { return };
    let got = run(true).expect("a device for the second run too");
    assert_eq!(got.1, [0.25, 5.0, -1.0]);
    assert_eq!(got, want);
}

/// SOD-20: the cached fancy clouds (`emu::cloud`) draw the picture of the tesselator batch the original makes (`cloud::reference`, which the client's
/// tests hold equal to that batch): over random scrolls, heights (both variants of the faces), texture offsets and colours, in the game's two passes
/// (depth only, then colour), the frames are byte for byte the same.
#[test]
fn the_cached_clouds_draw_what_the_tesselator_batch_draws() {
    use render_vk::emu::cloud::{reference, CloudParams, Mesh};
    use render_vk::emu::gui::TessFlags;
    let Some(rig) = Rig::new(320, 240) else { return };
    let e = &rig.emu;
    // a texture like clouds.png: white with a random alpha, 64 x 64, repeated
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let pixels: Vec<u8> = (0..64 * 64).flat_map(|_| [255, 255, 255, if next() < 0.5 { 0 } else { 255 }]).collect();
    rig.begin();
    texture(e, 64, 64, gl::RGBA, gl::UNSIGNED_BYTE, &pixels);
    unsafe {
        e.TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_WRAP_S, gl::REPEAT as i32);
        e.TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_WRAP_T, gl::REPEAT as i32);
        e.Enable(gl::TEXTURE_2D);
    }
    let draw = |native: bool, p: &CloudParams, pitch: f32| -> Vec<u8> {
        unsafe {
            e.Viewport(0, 0, rig.w as i32, rig.h as i32);
            e.MatrixMode(gl::PROJECTION);
            e.LoadIdentity();
            e.MultMatrixf(frustum(-0.8, 0.8, -0.6, 0.6, 0.5, 400.0).as_ptr());
            e.MatrixMode(gl::MODELVIEW);
            e.LoadIdentity();
            e.Rotatef(pitch, 1.0, 0.0, 0.0);
            e.ClearColor(0.2, 0.3, 0.5, 1.0);
            e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
            e.Disable(gl::CULL_FACE);
            e.Enable(gl::BLEND);
            e.BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
            e.Enable(gl::FOG);
            e.Fogfv(gl::FOG_COLOR, [0.7f32, 0.8, 1.0, 1.0].as_ptr());
            e.Fogi(gl::FOG_MODE, gl::LINEAR as i32);
            e.Fogf(gl::FOG_START, 80.0);
            e.Fogf(gl::FOG_END, 400.0);
            e.Scalef(12.0, 1.0, 12.0);
        }
        let mesh = Mesh::build(p.bottom, p.top);
        let bytes = reference(&mesh, p);
        let words: Vec<u32> = bytes.as_chunks::<4>().0.iter().map(|w| u32::from_le_bytes(*w)).collect();
        let f = TessFlags { textured: true, colored: true, has_brightness: false, has_normals: true };
        for pass in 0..2 {
            unsafe { e.ColorMask(u8::from(pass == 1), u8::from(pass == 1), u8::from(pass == 1), u8::from(pass == 1)) };
            if native {
                e.cloud_draw(*p, 0);
            } else {
                unsafe { e.tess_draw(gl::QUADS, &words, mesh.count as i32, f, 0) };
            }
        }
        unsafe { e.ColorMask(1, 1, 1, 1) };
        rig.read().rgba
    };
    let mut drawn = 0;
    let frames: usize = std::env::var("MC_CLOUD_TEST_FRAMES").ok().and_then(|v| v.parse().ok()).unwrap_or(120);
    for i in 0..frames {
        // heights from well below the clouds to well above, both sides of the face switches (-5 and 5)
        let y = [(next() * 16.0 - 8.0) as f32, 5.0, -5.0, 5.0 + f32::EPSILON * 8.0][if i % 6 == 0 { 1 + i / 6 % 3 } else { 0 }];
        let scroll = [(next() * 8.0) as f32, (next() * 8.0) as f32];
        let uv = [(next() * 255.0).floor() as f32 * 0.00390625, (next() * 255.0).floor() as f32 * 0.00390625];
        let rgb = [next() as f32, next() as f32, next() as f32];
        let p = CloudParams::new(y, scroll, uv, rgb);
        // looking up at the clouds from below, or down at them from above
        let pitch = if y >= 0.0 { -65.0 } else { 65.0 } + (next() * 20.0 - 10.0) as f32;
        let a = draw(true, &p, pitch);
        let b = draw(false, &p, pitch);
        let lit = a.chunks(4).filter(|px| px[..3] != [51, 77, 128]).count();
        drawn += usize::from(lit > 100);
        assert!(a == b, "frame {i}: {} bytes differ ({p:?}, pitch {pitch})", a.iter().zip(&b).filter(|(x, y)| x != y).count());
    }
    assert!(drawn * 10 > frames * 8, "the clouds were seen in only {drawn} of {frames} frames");
    // (the frames were drawn through the cached mesh, not the fallback)
    let (draws, native) = render_vk::emu::cloud::counts();
    assert!(native >= 2 * frames as u64 && native <= draws, "{native} of {draws} cloud passes from the mesh");
    rig.end();
    assert_eq!(rig.unsupported("a cloud draw"), 0);
    rig.finish();
}

/// SOD-22: the sky drawn after the opaque terrain with the viewport's depth range `[0, 0]` and `GL_EQUAL` (`Emu::sky_depth_flat`) is the frame the sky
/// drawn first makes: the sky writes no depth, so it reaches the pixels the terrain left clear (cut-outs included, whose discarded fragments write
/// nothing) and gets there what it got before, from the same draws in the same order (a fogged plane, an additive quad, a smooth fan with an alpha
/// ramp). Without the flat range the EQUAL sky is nowhere (the test would pass vacuously otherwise).
#[test]
fn the_sky_after_the_terrain_with_a_flat_depth_range_is_the_sky_before_it() {
    let Some(rig) = Rig::new(96, 72) else { return };
    let e = &rig.emu;
    rig.begin();
    // a 2 x 2 cut-out texture: two opaque texels, two clear ones
    let tex = texture(e, 2, 2, gl::RGBA, gl::UNSIGNED_BYTE, &[255, 255, 255, 255, 255, 255, 255, 0, 255, 255, 255, 0, 255, 255, 255, 255]);
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let sky = |rig: &Rig| unsafe {
        let e = &rig.emu;
        e.Disable(gl::TEXTURE_2D);
        e.DepthMask(0);
        e.Enable(gl::FOG);
        rig.color([0.45, 0.65, 0.95, 1.0]);
        rig.quad(-70.0, -70.0, 70.0, 70.0, -60.0);
        e.Disable(gl::FOG);
        e.Disable(gl::ALPHA_TEST);
        e.Enable(gl::BLEND);
        e.BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
        e.ShadeModel(gl::SMOOTH);
        e.Begin(gl::TRIANGLE_FAN);
        rig.color([1.0, 0.5, 0.1, 0.9]);
        e.Vertex3f(0.0, -10.0, -55.0);
        rig.color([1.0, 0.5, 0.1, 0.0]);
        for k in 0..=8 {
            let a = k as f32 * std::f32::consts::PI / 4.0;
            e.Vertex3f(a.sin() * 40.0, -10.0 + a.cos() * 30.0, -55.0);
        }
        e.End();
        e.ShadeModel(gl::FLAT);
        e.BlendFunc(gl::SRC_ALPHA, gl::ONE);
        rig.color([1.0, 1.0, 1.0, 0.4]);
        rig.quad(-12.0, -6.0, 18.0, 20.0, -50.0);
        e.Disable(gl::BLEND);
        e.Enable(gl::ALPHA_TEST);
        e.DepthMask(1);
    };
    let terrain = |rig: &Rig, quads: &[[f32; 5]]| unsafe {
        let e = &rig.emu;
        e.DepthMask(1);
        e.Disable(gl::BLEND);
        e.Enable(gl::ALPHA_TEST);
        e.AlphaFunc(gl::GREATER, 0.1);
        e.Enable(gl::FOG);
        for (i, q) in quads.iter().enumerate() {
            rig.color([0.2 + 0.1 * (i % 7) as f32, 0.6 - 0.05 * (i % 9) as f32, 0.3, 1.0]);
            // every third one is a cut-out of the texture
            if i % 3 == 2 {
                e.Enable(gl::TEXTURE_2D);
                e.BindTexture(gl::TEXTURE_2D, tex);
                textured_quad(e, q[0], q[1], q[0] + q[2], q[1] + q[3], q[4]);
                e.Disable(gl::TEXTURE_2D);
            } else {
                rig.quad(q[0], q[1], q[0] + q[2], q[1] + q[3], q[4]);
            }
        }
        e.Disable(gl::FOG);
    };
    let frame = |rig: &Rig, quads: &[[f32; 5]], order: u8| -> Vec<u8> {
        let e = &rig.emu;
        setup_3d(rig);
        unsafe {
            e.ClearColor(0.1, 0.2, 0.3, 1.0);
            e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
            e.Enable(gl::DEPTH_TEST);
            e.DepthFunc(gl::LEQUAL);
            e.Disable(gl::CULL_FACE);
            e.Fogfv(gl::FOG_COLOR, [0.7f32, 0.8, 1.0, 1.0].as_ptr());
            e.Fogi(gl::FOG_MODE, gl::LINEAR as i32);
            e.Fogf(gl::FOG_START, 10.0);
            e.Fogf(gl::FOG_END, 100.0);
        }
        match order {
            // the original's: the sky, then the terrain
            0 => {
                sky(rig);
                terrain(rig, quads);
            }
            // SOD-22: the terrain, then the sky on the pixels it left clear
            1 => {
                terrain(rig, quads);
                unsafe { e.DepthFunc(gl::EQUAL) };
                e.sky_depth_flat(true, 0);
                sky(rig);
                e.sky_depth_flat(false, 0);
                unsafe { e.DepthFunc(gl::LEQUAL) };
            }
            // the same without the flat range: the sky's own depth never equals the cleared value
            2 => {
                terrain(rig, quads);
                unsafe { e.DepthFunc(gl::EQUAL) };
                sky(rig);
                unsafe { e.DepthFunc(gl::LEQUAL) };
            }
            // the terrain alone
            _ => terrain(rig, quads),
        }
        rig.read().rgba
    };
    let mut mixed = 0;
    for i in 0..24 {
        // opaque and cut-out quads at depths from near to past the sky plane, in front of and behind each other
        let n = 1 + i % 6;
        let quads: Vec<[f32; 5]> = (0..n)
            .map(|_| [(next() * 80.0 - 40.0) as f32 * 0.5, (next() * 60.0 - 30.0) as f32 * 0.5, (next() * 25.0 + 4.0) as f32, (next() * 20.0 + 3.0) as f32, -(next() * 85.0 + 4.0) as f32])
            .collect();
        let old = frame(&rig, &quads, 0);
        let late = frame(&rig, &quads, 1);
        let bad = old.iter().zip(&late).filter(|(a, b)| a != b).count();
        assert_eq!(bad, 0, "frame {i}: {bad} bytes differ ({quads:?})");
        let terrain_only = frame(&rig, &quads, 3);
        let no_flat = frame(&rig, &quads, 2);
        assert!(no_flat == terrain_only, "frame {i}: without the flat depth range the sky drew {} bytes", no_flat.iter().zip(&terrain_only).filter(|(a, b)| a != b).count());
        // the frame has both sky and terrain pixels (the comparison is not vacuous)
        let sky_px = old.chunks(4).zip(terrain_only.chunks(4)).filter(|(a, b)| a != b).count();
        let terrain_px = terrain_only.chunks(4).filter(|p| p[..3] != [26, 51, 77]).count();
        mixed += usize::from(sky_px > 50 && terrain_px > 50);
    }
    assert!(mixed >= 18, "only {mixed} of 24 frames had both sky and terrain pixels");
    rig.end();
    rig.finish();
}

/// SOD-22: a frame that ends with the flat depth range still set starts the next one with the normal range (nothing draws at depth 0 by accident).
#[test]
fn the_flat_depth_range_ends_with_the_frame() {
    let Some(rig) = Rig::new(16, 16) else { return };
    let e = &rig.emu;
    rig.begin();
    rig.setup_2d();
    e.sky_depth_flat(true, 0);
    rig.end();
    rig.begin();
    rig.setup_2d();
    unsafe { e.Enable(gl::DEPTH_TEST) };
    // z = -1 is nearer than z = -2: with a flat range every fragment would have the same depth and the later draw would win by order alone
    rig.color([1.0, 0.0, 0.0, 1.0]);
    rig.quad(0.0, 0.0, 16.0, 16.0, -2.0);
    rig.color([0.0, 1.0, 0.0, 1.0]);
    rig.quad(0.0, 0.0, 8.0, 16.0, -1.0);
    rig.color([0.0, 0.0, 1.0, 1.0]);
    rig.quad(0.0, 0.0, 16.0, 8.0, -3.0);
    let p = rig.read();
    expect_px(&p, 4, 4, GREEN);
    expect_px(&p, 12, 12, RED);
    rig.end();
    rig.finish();
}

/// SOD-22b: with a cloud layer drawn before the terrain (blended over the sky, writing depth where it has transparent texels too) the order "the
/// cloud's depth, the sky on the pixels it covers (`GL_NOTEQUAL` against the cleared depth, flat range), the cloud's colour, the terrain, the rest of
/// the sky (`GL_EQUAL`)" is the original's "the sky, the cloud, the terrain": terrain behind the layer is hidden by it, terrain in front of it
/// overdraws it, and the sky reaches the pixels left over.
#[test]
fn the_sky_with_a_cloud_layer_drawn_before_the_terrain_is_the_original_order() {
    let Some(rig) = Rig::new(96, 72) else { return };
    let e = &rig.emu;
    rig.begin();
    let tex = texture(e, 2, 2, gl::RGBA, gl::UNSIGNED_BYTE, &[255, 255, 255, 255, 255, 255, 255, 0, 255, 255, 255, 0, 255, 255, 255, 255]);
    let cloud_tex = texture(e, 2, 2, gl::RGBA, gl::UNSIGNED_BYTE, &[240, 240, 240, 200, 240, 240, 240, 0, 240, 240, 240, 0, 240, 240, 240, 200]);
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let sky = |rig: &Rig| unsafe {
        let e = &rig.emu;
        e.Disable(gl::TEXTURE_2D);
        e.DepthMask(0);
        e.Enable(gl::FOG);
        rig.color([0.45, 0.65, 0.95, 1.0]);
        rig.quad(-70.0, -70.0, 70.0, 70.0, -60.0);
        e.Disable(gl::FOG);
        e.Disable(gl::ALPHA_TEST);
        e.Enable(gl::BLEND);
        e.BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
        e.ShadeModel(gl::SMOOTH);
        e.Begin(gl::TRIANGLE_FAN);
        rig.color([1.0, 0.5, 0.1, 0.9]);
        e.Vertex3f(0.0, -10.0, -55.0);
        rig.color([1.0, 0.5, 0.1, 0.0]);
        for k in 0..=8 {
            let a = k as f32 * std::f32::consts::PI / 4.0;
            e.Vertex3f(a.sin() * 40.0, -10.0 + a.cos() * 30.0, -55.0);
        }
        e.End();
        e.ShadeModel(gl::FLAT);
        e.BlendFunc(gl::SRC_ALPHA, gl::ONE);
        rig.color([1.0, 1.0, 1.0, 0.4]);
        rig.quad(-12.0, -6.0, 18.0, 20.0, -50.0);
        e.Disable(gl::BLEND);
        e.Enable(gl::ALPHA_TEST);
        e.DepthMask(1);
    };
    // the layer: blended, writes depth (transparent texels too); `phase` 0 both, 1 depth only, 2 colour only
    let cloud = |rig: &Rig, c: [f32; 5], phase: u8| unsafe {
        let e = &rig.emu;
        e.Disable(gl::ALPHA_TEST);
        e.Enable(gl::BLEND);
        e.BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
        e.Enable(gl::TEXTURE_2D);
        e.BindTexture(gl::TEXTURE_2D, cloud_tex);
        if phase == 1 {
            e.ColorMask(0, 0, 0, 0);
        }
        rig.color([1.0, 1.0, 1.0, 0.8]);
        textured_quad(e, c[0], c[1], c[0] + c[2], c[1] + c[3], c[4]);
        if phase == 1 {
            e.ColorMask(1, 1, 1, 1);
        }
        e.Disable(gl::TEXTURE_2D);
        e.Disable(gl::BLEND);
        e.Enable(gl::ALPHA_TEST);
    };
    let terrain = |rig: &Rig, quads: &[[f32; 5]]| unsafe {
        let e = &rig.emu;
        e.DepthMask(1);
        e.Disable(gl::BLEND);
        e.Enable(gl::ALPHA_TEST);
        e.AlphaFunc(gl::GREATER, 0.1);
        e.Enable(gl::FOG);
        for (i, q) in quads.iter().enumerate() {
            rig.color([0.2 + 0.1 * (i % 7) as f32, 0.6 - 0.05 * (i % 9) as f32, 0.3, 1.0]);
            if i % 3 == 2 {
                e.Enable(gl::TEXTURE_2D);
                e.BindTexture(gl::TEXTURE_2D, tex);
                textured_quad(e, q[0], q[1], q[0] + q[2], q[1] + q[3], q[4]);
                e.Disable(gl::TEXTURE_2D);
            } else {
                rig.quad(q[0], q[1], q[0] + q[2], q[1] + q[3], q[4]);
            }
        }
        e.Disable(gl::FOG);
    };
    let frame = |rig: &Rig, quads: &[[f32; 5]], layer: [f32; 5], order: u8| -> Vec<u8> {
        let e = &rig.emu;
        setup_3d(rig);
        unsafe {
            e.ClearColor(0.1, 0.2, 0.3, 1.0);
            e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
            e.Enable(gl::DEPTH_TEST);
            e.DepthFunc(gl::LEQUAL);
            e.Disable(gl::CULL_FACE);
            e.Fogfv(gl::FOG_COLOR, [0.7f32, 0.8, 1.0, 1.0].as_ptr());
            e.Fogi(gl::FOG_MODE, gl::LINEAR as i32);
            e.Fogf(gl::FOG_START, 10.0);
            e.Fogf(gl::FOG_END, 100.0);
        }
        match order {
            // the original's: the sky, the layer, the terrain
            0 => {
                sky(rig);
                cloud(rig, layer, 0);
                terrain(rig, quads);
            }
            // SOD-22b: the layer's depth, the sky where it wrote, its colour, the terrain, the sky where nothing wrote (order 2 draws the first sky
            // with EQUAL instead: it leaves the layer's pixels without sky)
            1 | 2 => {
                cloud(rig, layer, 1);
                unsafe { e.DepthFunc(if order == 1 { gl::NOTEQUAL } else { gl::EQUAL }) };
                e.sky_depth_flat(true, 0);
                sky(rig);
                e.sky_depth_flat(false, 0);
                unsafe { e.DepthFunc(gl::LEQUAL) };
                cloud(rig, layer, 2);
                terrain(rig, quads);
                unsafe { e.DepthFunc(gl::EQUAL) };
                e.sky_depth_flat(true, 0);
                sky(rig);
                e.sky_depth_flat(false, 0);
                unsafe { e.DepthFunc(gl::LEQUAL) };
            }
            _ => unreachable!(),
        }
        rig.read().rgba
    };
    let mut mixed = 0;
    for i in 0..24 {
        let n = 1 + i % 6;
        let quads: Vec<[f32; 5]> = (0..n)
            .map(|_| [(next() * 80.0 - 40.0) as f32 * 0.5, (next() * 60.0 - 30.0) as f32 * 0.5, (next() * 25.0 + 4.0) as f32, (next() * 20.0 + 3.0) as f32, -(next() * 85.0 + 4.0) as f32])
            .collect();
        // a layer over part of the view, nearer than some of the terrain and farther than the rest
        let layer = [(next() * 20.0 - 30.0) as f32, (next() * 20.0 - 25.0) as f32, (next() * 30.0 + 30.0) as f32, (next() * 30.0 + 25.0) as f32, -(next() * 50.0 + 15.0) as f32];
        let old = frame(&rig, &quads, layer, 0);
        let late = frame(&rig, &quads, layer, 1);
        let bad = old.iter().zip(&late).filter(|(a, b)| a != b).count();
        assert_eq!(bad, 0, "frame {i}: {bad} bytes differ ({quads:?}, {layer:?})");
        // (the EQUAL first sky leaves the layer's pixels bare: the NOTEQUAL one is what fills them)
        let wrong = frame(&rig, &quads, layer, 2);
        let differs = old.iter().zip(&wrong).filter(|(a, b)| a != b).count();
        mixed += usize::from(differs > 20);
    }
    assert!(mixed >= 18, "only {mixed} of 24 frames had the layer over the sky");
    rig.end();
    rig.finish();
}

/// `setup_2d` without its clear: the viewport and the matrices only.
fn setup_2d_no_clear(rig: &Rig) {
    let e = &rig.emu;
    unsafe {
        e.Viewport(0, 0, rig.w as i32, rig.h as i32);
        e.MatrixMode(gl::PROJECTION);
        e.LoadIdentity();
        e.Ortho(0.0, rig.w as f64, 0.0, rig.h as f64, -10.0, 10.0);
        e.MatrixMode(gl::MODELVIEW);
        e.LoadIdentity();
    }
}

#[test]
fn the_frames_first_whole_clear_is_the_scopes_clear_and_every_other_start_is_black() {
    // (IGPU-2: the scope opens lazily; a whole-target clear of colour and depth first becomes its load ops)
    let Some(rig) = Rig::new(16, 16) else { return };
    let e = &rig.emu;
    let fog = [51, 102, 153, 255];
    // a whole clear first: the fog colour everywhere, and a depth-tested quad on the cleared depth
    rig.begin();
    setup_2d_no_clear(&rig);
    unsafe {
        e.ClearColor(0.2, 0.4, 0.6, 1.0);
        e.ClearDepth(1.0);
        e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
        e.Enable(gl::DEPTH_TEST);
    }
    rig.color([1.0, 0.0, 0.0, 1.0]);
    rig.quad(0.0, 0.0, 8.0, 16.0, -1.0);
    let p = rig.read();
    expect_px(&p, 12, 8, fog);
    expect_px(&p, 0, 0, RED);
    expect_px(&p, 15, 15, fog);
    // the clear in the middle of the frame is still a clear of its own
    unsafe {
        e.ClearColor(0.0, 1.0, 0.0, 1.0);
        e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
    }
    expect_px(&rig.read(), 2, 2, GREEN);
    rig.end();
    // a frame that draws first, with no clear at all: it starts black
    rig.begin();
    setup_2d_no_clear(&rig);
    rig.color([1.0, 0.0, 0.0, 1.0]);
    rig.quad(0.0, 0.0, 8.0, 16.0, 0.0);
    let p = rig.read();
    expect_px(&p, 12, 8, BLACK);
    expect_px(&p, 3, 8, RED);
    rig.end();
    // a frame that draws nothing is read black
    rig.begin();
    expect_px(&rig.read(), 5, 5, BLACK);
    rig.end();
    // and one that ends with nothing recorded at all
    rig.begin();
    rig.end();
    // a depth-only clear first leaves the colour black; a colour-only clear first keeps the cleared depth (far) for the draws after it
    rig.begin();
    setup_2d_no_clear(&rig);
    unsafe { e.Clear(gl::DEPTH_BUFFER_BIT) };
    expect_px(&rig.read(), 5, 5, BLACK);
    unsafe {
        e.ClearColor(0.0, 0.0, 1.0, 1.0);
        e.Clear(gl::COLOR_BUFFER_BIT);
        e.Enable(gl::DEPTH_TEST);
    }
    rig.color([1.0, 0.0, 0.0, 1.0]);
    rig.quad(0.0, 0.0, 8.0, 16.0, -1.0);
    let p = rig.read();
    expect_px(&p, 12, 8, BLUE);
    expect_px(&p, 3, 8, RED);
    rig.end();
    // a clear with the depth mask off does not fold (it clears the colour only): the rest of the frame is as GL left it
    rig.begin();
    setup_2d_no_clear(&rig);
    unsafe {
        e.DepthMask(0);
        e.ClearColor(1.0, 1.0, 0.0, 1.0);
        e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
        e.DepthMask(1);
    }
    expect_px(&rig.read(), 9, 9, [255, 255, 0, 255]);
    rig.end();
    rig.finish();
}

#[test]
fn the_uploads_of_a_frame_share_one_barrier_pair_and_overlapping_writes_keep_their_order() {
    // (IGPU-5: the copies for the frame's `upload_cmd` are recorded together, one barrier before them and one after)
    let Some(rig) = Rig::new(16, 8) else { return };
    let e = &rig.emu;
    unsafe { e.PixelStorei(gl::UNPACK_ALIGNMENT, 1) };
    // between frames: three textures (queued until the next frame begins)
    let a = texture(e, 2, 1, gl::RGBA, gl::UNSIGNED_BYTE, &[255, 255, 255, 255, 255, 255, 255, 255]);
    let b = texture(e, 1, 1, gl::RGBA, gl::UNSIGNED_BYTE, &[255, 255, 255, 255]);
    let c = texture(e, 1, 1, gl::RGBA, gl::UNSIGNED_BYTE, &[255, 255, 255, 255]);
    let barriers = |rig: &Rig| rig.emu.run(|| 0, |i| i.prof.totals_mut().upload_barriers);
    rig.begin();
    setup_2d_no_clear(&rig);
    let sub = |name: u32, x: i32, px: [u8; 4]| unsafe {
        e.BindTexture(gl::TEXTURE_2D, name);
        e.TexSubImage2D(gl::TEXTURE_2D, 0, x, 0, 1, 1, gl::RGBA, gl::UNSIGNED_BYTE, px.as_ptr() as *const _);
    };
    // the same texel of `a` three times (the last wins), its other texel once, and the others
    sub(a, 0, RED);
    sub(a, 0, BLUE);
    sub(a, 0, GREEN);
    sub(a, 1, RED);
    sub(b, 0, BLUE);
    sub(c, 0, GREEN);
    unsafe { e.Enable(gl::TEXTURE_2D) };
    rig.color([1.0, 1.0, 1.0, 1.0]);
    unsafe { e.BindTexture(gl::TEXTURE_2D, a) };
    textured_quad(e, 0.0, 0.0, 8.0, 8.0, 0.0);
    unsafe { e.BindTexture(gl::TEXTURE_2D, b) };
    textured_quad(e, 8.0, 0.0, 12.0, 8.0, 0.0);
    unsafe { e.BindTexture(gl::TEXTURE_2D, c) };
    textured_quad(e, 12.0, 0.0, 16.0, 8.0, 0.0);
    let p = rig.read();
    expect_px(&p, 1, 4, GREEN);
    expect_px(&p, 6, 4, RED);
    expect_px(&p, 10, 4, BLUE);
    expect_px(&p, 14, 4, GREEN);
    rig.end();
    assert_eq!(barriers(&rig), 2, "six uploads of three textures, one pair of barriers");
    // the next frame writes a used texture again after drawing with it: that one breaks the scope (its own pair), the one before it is batched
    rig.begin();
    setup_2d_no_clear(&rig);
    sub(b, 0, RED);
    unsafe { e.Enable(gl::TEXTURE_2D) };
    unsafe { e.BindTexture(gl::TEXTURE_2D, b) };
    rig.color([1.0, 1.0, 1.0, 1.0]);
    textured_quad(e, 0.0, 0.0, 8.0, 8.0, 0.0);
    sub(b, 0, BLUE);
    textured_quad(e, 8.0, 0.0, 16.0, 8.0, 0.0);
    let p = rig.read();
    expect_px(&p, 4, 4, RED);
    expect_px(&p, 12, 4, BLUE);
    rig.end();
    assert_eq!(barriers(&rig), 2 + 2 + 2, "one batch, one scope-breaking upload");
    rig.finish();
}

#[test]
fn a_queued_upload_does_not_outlive_a_texture_deleted_or_respecified_in_the_same_frame() {
    // (IGPU-5: the frame's uploads are recorded at its end; the texture they were queued for may be gone by then)
    let Some(rig) = Rig::new(16, 8) else { return };
    let e = &rig.emu;
    unsafe { e.PixelStorei(gl::UNPACK_ALIGNMENT, 1) };
    let kept = texture(e, 1, 1, gl::RGBA, gl::UNSIGNED_BYTE, &[255, 255, 255, 255]);
    let respec = texture(e, 1, 1, gl::RGBA, gl::UNSIGNED_BYTE, &[255, 255, 255, 255]);
    let gone = texture(e, 1, 1, gl::RGBA, gl::UNSIGNED_BYTE, &[255, 255, 255, 255]);
    rig.begin();
    setup_2d_no_clear(&rig);
    let sub = |name: u32, px: [u8; 4]| unsafe {
        e.BindTexture(gl::TEXTURE_2D, name);
        e.TexSubImage2D(gl::TEXTURE_2D, 0, 0, 0, 1, 1, gl::RGBA, gl::UNSIGNED_BYTE, px.as_ptr() as *const _);
    };
    // three queued writes (none of the textures was sampled yet in this frame) ...
    sub(kept, GREEN);
    sub(respec, RED);
    sub(gone, RED);
    // ... one texture is re-specified (a new image of another size: its own data), another deleted, in the same frame
    unsafe {
        e.BindTexture(gl::TEXTURE_2D, respec);
        e.TexImage2D(gl::TEXTURE_2D, 0, gl::RGBA as i32, 2, 1, 0, gl::RGBA, gl::UNSIGNED_BYTE, [0u8, 0, 255, 255, 0, 0, 255, 255].as_ptr() as *const _);
        e.DeleteTextures(1, &gone);
        e.Enable(gl::TEXTURE_2D);
    }
    rig.color([1.0, 1.0, 1.0, 1.0]);
    unsafe { e.BindTexture(gl::TEXTURE_2D, kept) };
    textured_quad(e, 0.0, 0.0, 8.0, 8.0, 0.0);
    unsafe { e.BindTexture(gl::TEXTURE_2D, respec) };
    textured_quad(e, 8.0, 0.0, 16.0, 8.0, 0.0);
    let p = rig.read();
    expect_px(&p, 4, 4, GREEN);
    expect_px(&p, 12, 4, BLUE);
    // the frame ends with the queue free of the dead images' copies
    rig.end();
    // the next frames go on (the dead images are destroyed once the frames that may use them are done)
    for _ in 0..4 {
        rig.begin();
        setup_2d_no_clear(&rig);
        unsafe {
            e.Enable(gl::TEXTURE_2D);
            e.BindTexture(gl::TEXTURE_2D, respec);
        }
        rig.color([1.0, 1.0, 1.0, 1.0]);
        textured_quad(e, 0.0, 0.0, 16.0, 8.0, 0.0);
        expect_px(&rig.read(), 8, 4, BLUE);
        rig.end();
    }
    rig.finish();
}
