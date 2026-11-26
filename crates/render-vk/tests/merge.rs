//! Merged draws (N2 / N5): the same GL work drawn with the emulator's merging off (one draw per GL draw, every GL call) and on (glyphs and
//! tesselator batches handed over whole, draws under one state merged, display-list draws merged when compiled) gives the same picture, byte
//! for byte, with fewer draws. Offscreen, read back with `glReadPixels`, the validation layer must see nothing. Needs a Vulkan device (lavapipe
//! on the VM); skips like `tests/emu.rs`.

#![cfg(feature = "gl-stub")]

use std::sync::{Arc, Mutex};

use render_gl::gl::{self, GlApi};
use render_vk::emu::gui::TessFlags;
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

struct Rig {
    r: Arc<Mutex<Renderer>>,
    emu: Arc<Emu>,
    counters: Arc<Counters>,
    w: usize,
    h: usize,
}

const W: u32 = 64;
const H: u32 = 48;

impl Rig {
    fn with(options: EmuOptions) -> Option<Rig> {
        let opts = RendererOptions { validation: true, gpu_timer: false, want: PresentWant::Vsync, hdr: false };
        let r = match Renderer::new_offscreen(W, H, &opts) {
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
        Some(Rig { r, emu, counters, w: W as usize, h: H as usize })
    }

    fn begin(&self) {
        assert!(self.r.lock().unwrap().begin_frame().expect("begin_frame"));
    }

    fn end(&self) {
        self.r.lock().unwrap().end_frame().expect("end_frame");
    }

    fn read(&self) -> Vec<u8> {
        let mut buf = vec![0u8; self.w * self.h * 4];
        unsafe {
            self.emu.PixelStorei(gl::PACK_ALIGNMENT, 1);
            self.emu.ReadPixels(0, 0, self.w as i32, self.h as i32, gl::RGBA, gl::UNSIGNED_BYTE, buf.as_mut_ptr() as *mut _);
        }
        buf
    }

    /// The GUI's projection (y down, one unit a pixel), blending on, a grey clear.
    fn setup_gui(&self) {
        let e = &self.emu;
        unsafe {
            e.Viewport(0, 0, W as i32, H as i32);
            e.MatrixMode(gl::PROJECTION);
            e.LoadIdentity();
            e.Ortho(0.0, f64::from(W), f64::from(H), 0.0, 1000.0, 3000.0);
            e.MatrixMode(gl::MODELVIEW);
            e.LoadIdentity();
            e.Translatef(0.0, 0.0, -2000.0);
            e.ClearColor(0.2, 0.3, 0.4, 1.0);
            e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
            e.Disable(gl::DEPTH_TEST);
            e.Disable(gl::CULL_FACE);
            e.Enable(gl::BLEND);
            e.BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
            e.Enable(gl::ALPHA_TEST);
            e.AlphaFunc(gl::GREATER, 0.1);
            e.Enable(gl::TEXTURE_2D);
        }
    }

    /// Draws so far (all tags).
    fn draws(&self) -> u64 {
        self.emu.run(|| 0, |i| (0..10).map(|t| i.prof.counters(t).draws).sum())
    }

    fn batches(&self) -> u64 {
        self.emu.run(|| 0, |i| i.prof.totals_mut().merge_batches)
    }

    fn finish(self) {
        let Rig { r, emu, counters, .. } = self;
        drop(r);
        drop(emu);
        assert_eq!((counters.errors(), counters.warnings()), (0, 0), "{:?}", counters.messages());
    }
}

const MERGE_OFF: EmuOptions = EmuOptions { static_blend: false, profile_every: None, tier: render_vk::TierRequest::Auto, entity_indirect: false, merge_draws: false, merge_lists: false, thread: false, pipeline: false };

fn merge_on() -> EmuOptions {
    EmuOptions { merge_draws: true, merge_lists: true, ..MERGE_OFF }
}

/// A 16 x 16 texture of a fixed pseudo-random pattern with transparent and half-transparent texels, nearest filtering.
fn texture(e: &Emu, seed: u32) -> u32 {
    let mut px = Vec::with_capacity(16 * 16 * 4);
    let mut x = seed.wrapping_mul(2654435761).wrapping_add(1);
    for _ in 0..256 {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        let a = match x % 4 {
            0 => 0,
            1 => 128,
            _ => 255,
        };
        px.extend_from_slice(&[(x >> 8) as u8, (x >> 16) as u8, (x >> 24) as u8, a]);
    }
    let mut name = [0u32; 1];
    unsafe {
        e.GenTextures(1, name.as_mut_ptr());
        e.BindTexture(gl::TEXTURE_2D, name[0]);
        e.TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MIN_FILTER, gl::NEAREST as i32);
        e.TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MAG_FILTER, gl::NEAREST as i32);
        e.PixelStorei(gl::UNPACK_ALIGNMENT, 1);
        e.TexImage2D(gl::TEXTURE_2D, 0, gl::RGBA as i32, 16, 16, 0, gl::RGBA, gl::UNSIGNED_BYTE, px.as_ptr() as *const _);
    }
    name[0]
}

/// The font's glyph `i` at (x, y): its strip vertices `[x, y, z, u, v]` (slanted when `italic`), as `font.rs` computes them.
fn glyph(i: usize, x: f32, y: f32, italic: bool) -> [[f32; 5]; 4] {
    let u = (i % 4 * 4) as f32;
    let v = (i / 4 % 4 * 4) as f32;
    let w = 3.99f32 + (i % 3) as f32;
    let slant = if italic { 1.0f32 } else { 0.0 };
    [
        [x + slant, y, 0.0, u / 16.0, v / 16.0],
        [x - slant, y + 7.99, 0.0, u / 16.0, (v + 7.99) / 16.0],
        [x + w - 1.0 + slant, y, 0.0, (u + w - 1.0) / 16.0, v / 16.0],
        [x + w - 1.0 - slant, y + 7.99, 0.0, (u + w - 1.0) / 16.0, (v + 7.99) / 16.0],
    ]
}

/// A glyph as the GL calls make it (the GL sink of the client).
fn glyph_gl(e: &Emu, page: u32, v: &[[f32; 5]; 4]) {
    unsafe {
        e.BindTexture(gl::TEXTURE_2D, page);
        e.Begin(gl::TRIANGLE_STRIP);
        for p in v {
            e.TexCoord2f(p[3], p[4]);
            e.Vertex3f(p[0], p[1], p[2]);
        }
        e.End();
    }
}

/// Text in lines with shadows, colour codes, italics, a second page, a translate and a blend change in the middle: what the font and the GUI
/// do. `native`: the glyphs go through `Emu::gui_glyph`.
fn text(rig: &Rig, pages: [u32; 2], native: bool) {
    let e = &rig.emu;
    let draw = |page: u32, v: &[[f32; 5]; 4]| {
        if native {
            e.gui_glyph(page, v, 2);
        } else {
            glyph_gl(e, page, v);
        }
    };
    for line in 0..5 {
        let y = 1.0 + line as f32 * 9.0;
        for shadow in [true, false] {
            let off = if shadow { 1.0 } else { 0.0 };
            unsafe { e.Color4f(if shadow { 0.25 } else { 1.0 }, 0.25 * line as f32, 1.0, 0.9) };
            for i in 0..14 {
                if i == 7 && !shadow {
                    // a colour code
                    unsafe { e.Color4f(0.33, 1.0, 0.33, 0.9) };
                }
                let page = pages[usize::from(line == 3 && i % 5 == 0)];
                draw(page, &glyph(i + line * 3, 1.0 + off + i as f32 * 4.5, y + off, line == 2 && i > 9));
            }
        }
        if line == 1 {
            unsafe {
                e.PushMatrix();
                e.Translatef(0.5, 0.0, 0.0);
            }
        }
        if line == 4 {
            unsafe { e.BlendFunc(gl::ONE, gl::ONE) };
            draw(pages[0], &glyph(1, 30.0, 20.0, false));
            unsafe {
                e.BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
                e.PopMatrix();
            }
        }
    }
}

#[test]
fn glyphs_handed_over_whole_and_merged_draw_the_picture_of_the_gl_calls() {
    let mut pics = Vec::new();
    for native in [false, true] {
        let Some(rig) = Rig::with(if native { merge_on() } else { MERGE_OFF }) else { return };
        let pages = [texture(&rig.emu, 1), texture(&rig.emu, 2)];
        rig.begin();
        rig.setup_gui();
        let before = rig.draws();
        text(&rig, pages, native);
        let pic = rig.read();
        let draws = rig.draws() - before;
        rig.end();
        let batches = rig.batches();
        pics.push((pic, draws, batches));
        rig.finish();
    }
    let (off, on) = (&pics[0], &pics[1]);
    assert!(off.0 == on.0, "the merged glyphs draw another picture");
    // 141 glyphs: one draw each without merging; with it a batch ends only at a colour, page, matrix or blend change
    assert_eq!(off.1, 141);
    assert_eq!(off.2, 0);
    assert!(on.1 < 40 && on.1 == on.2, "{} draws, {} batches", on.1, on.2);
}

/// A quad as the GL calls make it (the GL sink of the client: an item's sprite in a slot).
fn quad_gl(e: &Emu, v: &[[f32; 5]; 4]) {
    unsafe {
        e.Begin(gl::QUADS);
        for p in v {
            e.TexCoord2f(p[3], p[4]);
            e.Vertex3f(p[0], p[1], p[2]);
        }
        e.End();
    }
}

/// Slots in a row: a sprite quad each under the page bound, a colour per slot, a lighting toggle and a texture change between rows.
#[test]
fn quads_handed_over_whole_draw_the_picture_of_the_gl_calls() {
    let mut pics = Vec::new();
    for native in [false, true] {
        let Some(rig) = Rig::with(if native { merge_on() } else { MERGE_OFF }) else { return };
        let pages = [texture(&rig.emu, 4), texture(&rig.emu, 5)];
        let e = &rig.emu;
        rig.begin();
        rig.setup_gui();
        let before = rig.draws();
        for row in 0..3 {
            unsafe { e.BindTexture(gl::TEXTURE_2D, pages[row % 2]) };
            for slot in 0..6 {
                let (x, y) = (1.0 + slot as f32 * 10.0, 1.0 + row as f32 * 14.0);
                let (u0, u1) = (0.125 * (slot % 4) as f32, 0.125 * (slot % 4) as f32 + 0.125);
                let q = [[x, y + 12.0, 0.0, u0, 0.75], [x + 12.0, y + 12.0, 0.0, u1, 0.75], [x + 12.0, y, 0.0, u1, 0.25], [x, y, 0.0, u0, 0.25]];
                if slot % 3 == 0 {
                    unsafe { e.Color4f(1.0 - 0.1 * slot as f32, 0.7, 0.4 + 0.1 * row as f32, 1.0) };
                }
                if native {
                    e.gui_quad(&q, 1);
                } else {
                    quad_gl(e, &q);
                }
            }
        }
        // the last coordinate is left as the GL calls leave it
        let mut t = [0f32; 4];
        unsafe { e.GetFloatv(gl::CURRENT_TEXTURE_COORDS, t.as_mut_ptr()) };
        assert_eq!(t[..2], [0.125, 0.25][..]);
        let pic = rig.read();
        let draws = rig.draws() - before;
        rig.end();
        pics.push((pic, draws));
        rig.finish();
    }
    assert!(pics[0].0 == pics[1].0, "the quads handed over whole draw another picture");
    assert_eq!(pics[0].1, 18);
    // a draw ends at a colour change (every third slot) or a texture change
    assert!(pics[1].1 <= 6, "{} draws", pics[1].1);
}

/// `n` quads of the tesselator's layout in a row, each 6 x 10 pixels at x = 2 + 5 i (overlapping their neighbour), coloured per vertex.
fn tess_quads(n: usize, y: f32, seed: u8) -> Vec<u32> {
    let mut out = Vec::new();
    for i in 0..n {
        let x0 = 2.0 + 5.0 * i as f32;
        for (k, (x, yy)) in [(x0, y), (x0, y + 10.0), (x0 + 6.0, y + 10.0), (x0 + 6.0, y)].into_iter().enumerate() {
            let c = [seed.wrapping_mul(37).wrapping_add(i as u8 * 50), (k as u8) * 60, 255 - i as u8 * 20, 140 + k as u8 * 20];
            let words = [x.to_bits(), yy.to_bits(), 0f32.to_bits(), (k as f32 * 0.25).to_bits(), 0.5f32.to_bits(), u32::from_le_bytes(c), 0, 0];
            out.extend_from_slice(&words);
        }
    }
    out
}

/// `TessBuffer::draw`'s GL calls.
fn tess_gl(e: &Emu, mode: u32, data: &[u32], count: i32, f: TessFlags) {
    let base = data.as_ptr() as *const u8;
    unsafe {
        if f.textured {
            e.TexCoordPointer(2, gl::FLOAT, 32, base.add(12) as *const _);
            e.EnableClientState(gl::TEXTURE_COORD_ARRAY);
        }
        if f.colored {
            e.ColorPointer(4, gl::UNSIGNED_BYTE, 32, base.add(20) as *const _);
            e.EnableClientState(gl::COLOR_ARRAY);
        }
        e.VertexPointer(3, gl::FLOAT, 32, base as *const _);
        e.EnableClientState(gl::VERTEX_ARRAY);
        e.DrawArrays(mode, 0, count);
        e.DisableClientState(gl::VERTEX_ARRAY);
        if f.textured {
            e.DisableClientState(gl::TEXTURE_COORD_ARRAY);
        }
        if f.colored {
            e.DisableClientState(gl::COLOR_ARRAY);
        }
    }
}

#[test]
fn tesselator_batches_handed_over_whole_and_merged_draw_the_picture_of_the_gl_calls() {
    let mut pics = Vec::new();
    for native in [false, true] {
        let Some(rig) = Rig::with(if native { merge_on() } else { MERGE_OFF }) else { return };
        let tex = texture(&rig.emu, 3);
        let e = &rig.emu;
        rig.begin();
        rig.setup_gui();
        let f = TessFlags { textured: true, colored: true, has_brightness: false, has_normals: false };
        let before = rig.draws();
        for row in 0..4u8 {
            // slots of one row: one tesselator batch each
            for q in 0..10 {
                let data = tess_quads(1, 1.0 + f32::from(row) * 11.0, row.wrapping_mul(10).wrapping_add(q));
                let shifted: Vec<u32> = data
                    .chunks(8)
                    .flat_map(|v| {
                        let mut v = v.to_vec();
                        v[0] = (f32::from_bits(v[0]) + 5.0 * f32::from(q)).to_bits();
                        v
                    })
                    .collect();
                if native {
                    unsafe { e.tess_draw(gl::QUADS, &shifted, 4, f, 1) };
                } else {
                    tess_gl(e, gl::QUADS, &shifted, 4, f);
                }
            }
            // a row of two quads in one batch, then the texture off for the next row
            let two = tess_quads(2, 1.0 + f32::from(row) * 11.0, 99);
            if native {
                unsafe { e.tess_draw(gl::QUADS, &two, 8, f, 1) };
            } else {
                tess_gl(e, gl::QUADS, &two, 8, f);
            }
            unsafe {
                if row == 1 {
                    e.Disable(gl::TEXTURE_2D);
                } else {
                    e.Enable(gl::TEXTURE_2D);
                    e.BindTexture(gl::TEXTURE_2D, tex);
                }
            }
        }
        let pic = rig.read();
        let draws = rig.draws() - before;
        rig.end();
        pics.push((pic, draws));
        rig.finish();
    }
    assert!(pics[0].0 == pics[1].0, "the merged tesselator batches draw another picture");
    assert_eq!(pics[0].1, 44);
    assert!(pics[1].1 <= 4, "{} draws", pics[1].1);
}

/// A list of `n` tesselator quads, each its own `glDrawArrays` (the sky list's tiles), then a colour and `n` more.
fn sky_list(e: &Emu, n: usize) -> u32 {
    let id = unsafe { e.GenLists(1) };
    unsafe { e.NewList(id, gl::COMPILE) };
    let f = TessFlags { textured: false, colored: false, has_brightness: false, has_normals: false };
    for half in 0..2 {
        for i in 0..n {
            let data = tess_quads(1, 4.0 + 20.0 * half as f32, i as u8);
            let mut data = data;
            for v in data.chunks_mut(8) {
                v[0] = (f32::from_bits(v[0]) + 5.0 * i as f32).to_bits();
            }
            tess_gl(e, gl::QUADS, &data, 4, f);
        }
        unsafe { e.Color4f(0.1, 0.9, 0.2, 0.7) };
    }
    unsafe { e.EndList() };
    id
}

#[test]
fn a_display_list_of_many_quad_draws_is_compiled_into_few_and_draws_the_same_picture() {
    let mut pics = Vec::new();
    for merged in [false, true] {
        let Some(rig) = Rig::with(EmuOptions { merge_lists: merged, ..MERGE_OFF }) else { return };
        let e = &rig.emu;
        let list = sky_list(e, 11);
        rig.begin();
        rig.setup_gui();
        unsafe {
            e.Disable(gl::TEXTURE_2D);
            e.Color4f(0.9, 0.2, 0.3, 0.6);
        }
        let before = rig.draws();
        unsafe {
            e.CallList(list);
            e.Translatef(1.0, 2.0, 0.0);
            e.CallList(list);
        }
        let pic = rig.read();
        let draws = rig.draws() - before;
        rig.end();
        pics.push((pic, draws));
        rig.finish();
    }
    assert!(pics[0].0 == pics[1].0, "the merged list draws another picture");
    // 22 draws per call; merged, the colour between the halves is an op of the list, so two draws per call
    assert_eq!((pics[0].1, pics[1].1), (44, 4));
}
