//! The native entity path (N1) on a device, offscreen: the same model parts drawn once as display lists through the emulator (what
//! `entity_path=emulated` does) and once as instances of registered meshes must give the same picture, lit by the fixed-function lights with
//! colour material, textured, with a lightmap on unit 1. The validation layer must see nothing (0 errors, 0 warnings, leaks at destruction
//! included). Needs a Vulkan device: on the GCP VM that is Mesa lavapipe; a machine without Vulkan skips with a `SKIPPED` line unless it is
//! expected to have one (`MC_VK_REQUIRE=1`, or a lavapipe ICD file installed).

#![cfg(feature = "gl-stub")]
#![allow(clippy::too_many_arguments)]

use std::sync::{Arc, Mutex};

use render_gl::gl::{self, GlApi};
use render_vk::caps::BINDLESS_IMAGES;
use render_vk::emu::{Emu, EmuOptions};
use render_vk::entities::MeshBuilder;
use render_vk::instance::Counters;
use render_vk::{PresentWant, Renderer, RendererOptions, TierRequest, VkError};

/// `MC_EMU_THREAD=1`: the emulators of these tests run threaded (`emu_thread`; the VM runs the suite both ways).
fn emu_thread() -> bool {
    std::env::var("MC_EMU_THREAD").is_ok_and(|v| v.trim() == "1")
}

fn vulkan_required() -> bool {
    std::env::var("MC_VK_REQUIRE").is_ok_and(|v| v == "1")
        || ["/usr/share/vulkan/icd.d/lvp_icd.json", "/etc/vulkan/icd.d/lvp_icd.json"].iter().any(|p| std::path::Path::new(p).exists())
}

/// One way of running the entity path: the tier asked for, and whether a bindless batch is drawn by one indirect call (else one direct draw per run).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Mode {
    tier: TierRequest,
    indirect: bool,
}

struct Rig {
    r: Arc<Mutex<Renderer>>,
    emu: Arc<Emu>,
    counters: Arc<Counters>,
    w: usize,
    h: usize,
}

impl Rig {
    /// A rig whose emulator runs the baseline tier or (where the device has descriptor indexing) the modern one.
    fn new(mode: Mode, w: u32, h: u32) -> Option<Rig> {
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
        let emu = Arc::new(Emu::with_options(&r, EmuOptions { tier: mode.tier, entity_indirect: mode.indirect, thread: emu_thread(), ..EmuOptions::default() }).expect("the emulator"));
        r.lock().unwrap().set_client(emu.clone());
        Some(Rig { r, emu, counters, w: w as usize, h: h as usize })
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

    fn stat(&self, f: impl FnOnce(&render_vk::emu::profile::Totals) -> u64) -> u64 {
        self.emu.run(|| 0, |i| f(i.prof.totals_mut()))
    }

    fn finish(self) {
        let Rig { r, emu, counters, .. } = self;
        drop(r);
        drop(emu);
        assert_eq!((counters.errors(), counters.warnings()), (0, 0), "{:?}", counters.messages());
    }
}

/// A texture of `w x h` RGBA pixels, nearest filtering, bound on the active unit.
fn texture(e: &Emu, w: i32, h: i32, pixels: &[u8]) -> u32 {
    let mut name = [0u32; 1];
    unsafe {
        e.GenTextures(1, name.as_mut_ptr());
        e.BindTexture(gl::TEXTURE_2D, name[0]);
        e.TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MIN_FILTER, gl::NEAREST as i32);
        e.TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MAG_FILTER, gl::NEAREST as i32);
        e.TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_WRAP_S, gl::CLAMP as i32);
        e.TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_WRAP_T, gl::CLAMP as i32);
        e.PixelStorei(gl::UNPACK_ALIGNMENT, 1);
        e.TexImage2D(gl::TEXTURE_2D, 0, gl::RGBA as i32, w, h, 0, gl::RGBA, gl::UNSIGNED_BYTE, pixels.as_ptr() as *const _);
    }
    name[0]
}

type Quad = ([[f32; 3]; 4], [[f32; 2]; 4], [i8; 3]);

/// A small "model part": three quads facing +z, +x and up, with texture coordinates over a 2 x 2 texture.
fn part_quads() -> Vec<Quad> {
    vec![
        ([[-1.0, -1.0, 1.0], [1.0, -1.0, 1.0], [1.0, 1.0, 1.0], [-1.0, 1.0, 1.0]], [[0.0, 0.0], [0.5, 0.0], [0.5, 0.5], [0.0, 0.5]], [0, 0, 127]),
        ([[1.0, -1.0, 1.0], [1.0, -1.0, -1.0], [1.0, 1.0, -1.0], [1.0, 1.0, 1.0]], [[0.5, 0.0], [1.0, 0.0], [1.0, 0.5], [0.5, 0.5]], [127, 0, 0]),
        ([[-1.0, 1.0, 1.0], [1.0, 1.0, 1.0], [1.0, 1.0, -1.0], [-1.0, 1.0, -1.0]], [[0.0, 0.5], [0.5, 0.5], [0.5, 1.0], [0.0, 1.0]], [0, 127, 0]),
    ]
}

/// Compiles the quads as the game's `ModelPart.compile` does (normal per quad, texture coordinate and vertex per corner).
fn compile_list(e: &Emu, id: u32, quads: &[Quad]) {
    unsafe {
        e.NewList(id, gl::COMPILE);
        for (pos, uv, n) in quads {
            e.Begin(gl::QUADS);
            e.Normal3b(n[0], n[1], n[2]);
            for k in 0..4 {
                e.TexCoord2f(uv[k][0], uv[k][1]);
                e.Vertex3f(pos[k][0], pos[k][1], pos[k][2]);
            }
            e.End();
        }
        e.EndList();
    }
}

fn register_mesh(e: &Emu, quads: &[Quad]) -> u32 {
    let mut m = MeshBuilder::new();
    for (pos, uv, n) in quads {
        m.quad(*pos, *uv, *n);
    }
    let leaves = m.leaves();
    let id = e.entity_register(m.finish(), leaves);
    assert_ne!(id, u32::MAX);
    id
}

/// The state of the game's entity pass, as far as these parts use it: a perspective-free view, depth test, two lights, colour material,
/// the texture on unit 0, a lightmap on unit 1 through a texture matrix, alpha test.
fn setup_scene(rig: &Rig) {
    let e = &rig.emu;
    let tex: Vec<u8> = (0..16)
        .flat_map(|i| {
            let (x, y) = (i % 4, i / 4);
            let v = 80 + 40 * ((x + y) % 4) as u8;
            [v, 255 - v, 128 + 20 * (x as u8), 255]
        })
        .collect();
    // a lightmap with a gradient (the lightmap coordinate (block, sky) picks a texel through the matrix below)
    let lm: Vec<u8> = (0..16 * 16).flat_map(|i| [(i % 16 * 16) as u8, (i / 16 * 16) as u8, 200, 255]).collect();
    unsafe {
        e.Viewport(0, 0, rig.w as i32, rig.h as i32);
        e.MatrixMode(gl::PROJECTION);
        e.LoadIdentity();
        e.Ortho(-8.0, 8.0, -8.0, 8.0, -20.0, 20.0);
        e.MatrixMode(gl::MODELVIEW);
        e.LoadIdentity();
        e.ClearColor(0.1, 0.2, 0.3, 1.0);
        e.ClearDepth(1.0);
        e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
        e.Enable(gl::DEPTH_TEST);
        e.DepthFunc(gl::LEQUAL);
        e.Enable(gl::ALPHA_TEST);
        e.AlphaFunc(gl::GREATER, 0.1);
        // unit 1: the lightmap, 16 x 16 over the coordinates 8 .. 248 as the game's `enableLightmap` sets it up
        e.ActiveTexture(gl::TEXTURE1);
        texture(e, 16, 16, &lm);
        e.Enable(gl::TEXTURE_2D);
        e.MatrixMode(gl::TEXTURE);
        e.LoadIdentity();
        e.Scalef(0.003_906_25, 0.003_906_25, 0.003_906_25);
        e.Translatef(8.0, 8.0, 8.0);
        e.MatrixMode(gl::MODELVIEW);
        e.ActiveTexture(gl::TEXTURE0);
        texture(e, 4, 4, &tex);
        e.Enable(gl::TEXTURE_2D);
        // RenderHelper.enableStandardItemLighting
        e.Enable(gl::LIGHTING);
        e.Enable(gl::LIGHT0);
        e.Enable(gl::LIGHT0 + 1);
        e.Enable(gl::COLOR_MATERIAL);
        e.ColorMaterial(gl::FRONT_AND_BACK, gl::AMBIENT_AND_DIFFUSE);
        e.Enable(0x803A); // GL_RESCALE_NORMAL
        e.PushMatrix();
        e.Rotatef(-30.0, 0.0, 1.0, 0.0);
        e.Rotatef(165.0, 1.0, 0.0, 0.0);
        e.Lightfv(gl::LIGHT0, gl::POSITION, [0.2f32, 1.0, -0.7, 0.0].as_ptr());
        e.Lightfv(gl::LIGHT0 + 1, gl::POSITION, [-0.2f32, 1.0, 0.7, 0.0].as_ptr());
        e.PopMatrix();
        e.Lightfv(gl::LIGHT0, gl::DIFFUSE, [0.6f32, 0.6, 0.6, 1.0].as_ptr());
        e.Lightfv(gl::LIGHT0, gl::AMBIENT, [0.0f32, 0.0, 0.0, 1.0].as_ptr());
        e.Lightfv(gl::LIGHT0, gl::SPECULAR, [0.0f32, 0.0, 0.0, 1.0].as_ptr());
        e.Lightfv(gl::LIGHT0 + 1, gl::DIFFUSE, [0.6f32, 0.6, 0.6, 1.0].as_ptr());
        e.Lightfv(gl::LIGHT0 + 1, gl::AMBIENT, [0.0f32, 0.0, 0.0, 1.0].as_ptr());
        e.Lightfv(gl::LIGHT0 + 1, gl::SPECULAR, [0.0f32, 0.0, 0.0, 1.0].as_ptr());
        e.LightModelfv(gl::LIGHT_MODEL_AMBIENT, [0.4f32, 0.4, 0.4, 1.0].as_ptr());
    }
}

/// Draws the part six times at different places and turns, each with its own colour and lightmap coordinate; `draw` is the part's draw.
fn six_parts(rig: &Rig, draw: &dyn Fn()) {
    let e = &rig.emu;
    for i in 0..6 {
        let f = i as f32;
        unsafe {
            e.PushMatrix();
            e.Translatef(-5.0 + (f % 3.0) * 5.0, 4.0 - (f / 3.0).floor() * 8.0, f * 0.5);
            e.Rotatef(20.0 + f * 31.0, 0.3, 1.0, 0.1);
            e.Scalef(1.0 + 0.1 * f, 1.0 + 0.1 * f, 1.0 + 0.1 * f);
            e.Color4f(1.0 - 0.15 * f, 0.6 + 0.05 * f, 0.9, 1.0);
            e.MultiTexCoord2f(gl::TEXTURE1, 16.0 * f + 20.0, 220.0 - 24.0 * f);
        }
        draw();
        unsafe { e.PopMatrix() };
    }
}

/// The current normal and texture coordinate, as `glGetFloatv` gives them.
fn current(e: &Emu) -> ([f32; 3], [f32; 4]) {
    let (mut n, mut t) = ([0f32; 3], [0f32; 4]);
    unsafe {
        e.GetFloatv(gl::CURRENT_NORMAL, n.as_mut_ptr());
        e.GetFloatv(gl::CURRENT_TEXTURE_COORDS, t.as_mut_ptr());
    }
    (n, t)
}

fn max_diff(a: &[u8], b: &[u8]) -> (u8, usize) {
    let mut worst = 0u8;
    let mut differing = 0;
    for (x, y) in a.iter().zip(b) {
        let d = x.abs_diff(*y);
        worst = worst.max(d);
        differing += usize::from(d > 0);
    }
    (worst, differing)
}

fn instanced_parts_give_the_emulated_lists_picture_on(tier: Mode) {
    let Some(rig) = Rig::new(tier, 96, 96) else { return };
    let e = &rig.emu;
    rig.begin();
    setup_scene(&rig);
    let quads = part_quads();
    compile_list(e, 7, &quads);
    let mesh = register_mesh(e, &quads);
    // the emulated picture
    six_parts(&rig, &|| unsafe { e.CallList(7) });
    let emulated = rig.read();
    let left_by_the_list = current(e);
    // the same scene again with the instanced parts (a clear in between: the depth must start over)
    unsafe {
        e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
        // (the current normal and coordinate the emulated pass left must not be what the native one is checked against)
        e.Normal3f(0.0, 0.0, 1.0);
        e.TexCoord2f(0.0, 0.0);
    }
    let (b0, i0, d0) = (rig.stat(|t| t.entity_batches), rig.stat(|t| t.entity_instances), rig.stat(|t| t.entity_draws));
    six_parts(&rig, &|| e.entity_draw(mesh, 6));
    let native = rig.read();
    // a part's list leaves the last quad's normal and the last vertex' coordinate as the current ones: the next draw that sets none is lit with them
    assert_eq!(current(e), left_by_the_list);
    assert_ne!(left_by_the_list.0, [0.0, 0.0, 1.0]);
    let (batches, instances, draws) = (rig.stat(|t| t.entity_batches) - b0, rig.stat(|t| t.entity_instances) - i0, rig.stat(|t| t.entity_draws) - d0);
    let lit = emulated.chunks(4).filter(|p| p[..3] != [26, 51, 77]).count();
    assert!(lit > 1500, "the scene must show the parts ({lit} pixels)");
    let (worst, differing) = max_diff(&emulated, &native);
    assert!(worst <= 1, "the instanced picture differs from the emulated one by {worst} at {differing} bytes");
    // one batch: nothing in between (colour, lightmap coordinate and the matrices do not end it), six parts of one mesh in six runs of one
    assert_eq!((batches, instances), (1, 6), "the six parts are one batch");
    assert_eq!(draws, 1, "the six instances of one mesh in a row are one instanced draw");
    rig.end();
    rig.finish();
}

fn a_state_change_ends_a_batch_and_other_draws_keep_their_place_on(tier: Mode) {
    let Some(rig) = Rig::new(tier, 64, 64) else { return };
    let e = &rig.emu;
    rig.begin();
    setup_scene(&rig);
    let quads = part_quads();
    let mesh = register_mesh(e, &quads);
    compile_list(e, 8, &quads);
    let scene = |native: bool| {
        let part = || {
            if native {
                e.entity_draw(mesh, 6);
            } else {
                unsafe { e.CallList(8) };
            }
        };
        unsafe {
            e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
            e.MatrixMode(gl::TEXTURE);
            e.LoadIdentity();
            e.MatrixMode(gl::MODELVIEW);
            e.Color4f(1.0, 1.0, 1.0, 1.0);
            e.PushMatrix();
            e.Translatef(-3.0, 0.0, 0.0);
            part();
            e.PopMatrix();
            // another texture binding is another batch
            e.Disable(gl::TEXTURE_2D);
            e.PushMatrix();
            e.Translatef(3.0, 0.0, 0.0);
            part();
            e.PopMatrix();
            e.Enable(gl::TEXTURE_2D);
            // a plain draw between two parts: it comes after the first and before the second, and hides what lies behind it
            e.Disable(gl::LIGHTING);
            e.Disable(gl::TEXTURE_2D);
            e.ActiveTexture(gl::TEXTURE1);
            e.Disable(gl::TEXTURE_2D);
            e.ActiveTexture(gl::TEXTURE0);
            e.Color4f(0.0, 1.0, 0.0, 1.0);
            // (no depth test: only the order of the draws decides what shows)
            e.Disable(gl::DEPTH_TEST);
            e.Begin(gl::QUADS);
            e.Vertex3f(-8.0, -1.0, 8.0);
            e.Vertex3f(8.0, -1.0, 8.0);
            e.Vertex3f(8.0, 1.0, 8.0);
            e.Vertex3f(-8.0, 1.0, 8.0);
            e.End();
            e.Enable(gl::DEPTH_TEST);
            e.Enable(gl::TEXTURE_2D);
            e.ActiveTexture(gl::TEXTURE1);
            e.Enable(gl::TEXTURE_2D);
            e.ActiveTexture(gl::TEXTURE0);
            e.Enable(gl::LIGHTING);
            e.Color4f(1.0, 0.5, 0.5, 1.0);
            e.PushMatrix();
            e.Translatef(0.0, 4.5, 0.0);
            part();
            // a texture matrix change (the enchantment glint) between two parts: the second one is another batch
            e.MatrixMode(gl::TEXTURE);
            e.Translatef(0.25, 0.25, 0.0);
            e.MatrixMode(gl::MODELVIEW);
            part();
            e.PopMatrix();
        }
    };
    scene(false);
    let emulated = rig.read();
    let b0 = rig.stat(|t| t.entity_batches);
    scene(true);
    let native = rig.read();
    let batches = rig.stat(|t| t.entity_batches) - b0;
    let (worst, differing) = max_diff(&emulated, &native);
    assert!(worst <= 1, "the instanced picture differs from the emulated one by {worst} at {differing} bytes");
    // the green bar is in front of the parts: its pixels are green
    let at = |x: usize, y: usize| &native[(y * 64 + x) * 4..(y * 64 + x) * 4 + 4];
    assert_eq!(at(32, 32), [0, 255, 0, 255], "the bar covers the middle");
    // ... and it was drawn after the parts left and right of it, which it covers (they were recorded before it)
    assert_eq!(at(20, 32), [0, 255, 0, 255], "the bar is drawn over the first part");
    assert_eq!(at(44, 32), [0, 255, 0, 255], "the bar is drawn over the second part");
    // part 1 | texture off: part 2 | the bar ends the batch; the part after it | a new texture matrix: the last part
    // (the modern tier keeps parts with other textures in one batch: no texture change ends one there)
    let want = if rig.emu.bindless_active() { 3 } else { 4 };
    assert_eq!(batches, want, "a texture change (baseline tier only), a plain draw and a texture matrix change each end a batch");
    rig.end();
    rig.finish();
}

fn parts_drawn_between_frames_are_dropped_and_a_mesh_survives_frames_on(tier: Mode) {
    let Some(rig) = Rig::new(tier, 48, 48) else { return };
    let e = &rig.emu;
    let mesh = register_mesh(e, &part_quads());
    // no frame in progress: nothing is drawn, nothing breaks
    e.entity_draw(mesh, 6);
    assert_eq!(rig.emu.run(|| 0, |i| i.unsup.dropped_without_frame), 1);
    // the mesh is used in two frames: uploaded once
    for _ in 0..2 {
        rig.begin();
        setup_scene(&rig);
        six_parts(&rig, &|| e.entity_draw(mesh, 6));
        rig.end();
    }
    assert_eq!(rig.stat(|t| t.mesh_uploads), 1);
    // a handle that was never made draws nothing
    rig.begin();
    e.entity_draw(12345, 6);
    assert_eq!(register_mesh_empty(e), u32::MAX);
    rig.end();
    rig.finish();
}

fn a_texture_write_between_two_parts_is_seen_by_the_later_part_only_on(tier: Mode) {
    let Some(rig) = Rig::new(tier, 64, 64) else { return };
    let e = &rig.emu;
    rig.begin();
    setup_scene(&rig);
    // plain white-lit parts over a 2 x 2 red texture, no lightmap
    unsafe {
        e.Disable(gl::LIGHTING);
        e.ActiveTexture(gl::TEXTURE1);
        e.Disable(gl::TEXTURE_2D);
        e.ActiveTexture(gl::TEXTURE0);
        e.Color4f(1.0, 1.0, 1.0, 1.0);
    }
    let red = texture(e, 2, 2, &[255, 0, 0, 255].repeat(4));
    let quads = part_quads();
    compile_list(e, 9, &quads);
    let mesh = register_mesh(e, &quads);
    let green = [0u8, 255, 0, 255].repeat(4);
    let red_px = [255u8, 0, 0, 255].repeat(4);
    let scene = |native: bool| {
        let part = || {
            if native {
                e.entity_draw(mesh, 6);
            } else {
                unsafe { e.CallList(9) };
            }
        };
        unsafe {
            e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
            e.BindTexture(gl::TEXTURE_2D, red);
            // the texture is red for the first part ...
            e.PushMatrix();
            e.Translatef(-4.0, 0.0, 0.0);
            part();
            e.PopMatrix();
            // ... and green for the second: the write must not reach the first one's draw
            e.TexSubImage2D(gl::TEXTURE_2D, 0, 0, 0, 2, 2, gl::RGBA, gl::UNSIGNED_BYTE, green.as_ptr() as *const _);
            e.PushMatrix();
            e.Translatef(4.0, 0.0, 0.0);
            part();
            e.PopMatrix();
        }
    };
    scene(false);
    let emulated = rig.read();
    // (the texture is green now: the red back for the native pass)
    unsafe { e.TexSubImage2D(gl::TEXTURE_2D, 0, 0, 0, 2, 2, gl::RGBA, gl::UNSIGNED_BYTE, red_px.as_ptr() as *const _) };
    scene(true);
    let native = rig.read();
    let (worst, differing) = max_diff(&emulated, &native);
    assert!(worst <= 1, "the instanced picture differs from the emulated one by {worst} at {differing} bytes");
    // left (x = 16 of 64) red, right (x = 48) green
    let at = |x: usize, y: usize| &native[(y * 64 + x) * 4..(y * 64 + x) * 4 + 4];
    let (l, r) = (at(16, 32), at(48, 32));
    assert!(l[0] > 200 && l[1] < 40, "left {l:?}");
    assert!(r[1] > 200 && r[0] < 40, "right {r:?}");
    rig.end();
    rig.finish();
}

fn register_mesh_empty(e: &Emu) -> u32 {
    e.entity_register(Vec::new(), render_vk::entities::Leaves { normal: [0.0; 3], uv: [0.0; 2] })
}

/// The modelview as `glGetFloatv` gives it.
fn modelview(e: &Emu) -> [f32; 16] {
    let mut m = [0f32; 16];
    unsafe { e.GetFloatv(gl::MODELVIEW_MATRIX, m.as_mut_ptr()) };
    m
}

fn a_native_matrix_region_gives_the_picture_and_the_matrix_of_the_gl_calls_on(tier: Mode) {
    use render_vk::entities::mstack::PartMatrices;
    let Some(rig) = Rig::new(tier, 96, 96) else { return };
    let e = &rig.emu;
    rig.begin();
    setup_scene(&rig);
    let quads = part_quads();
    let mesh = register_mesh(e, &quads);
    // the model code around a part: an entity matrix (GL calls), then a model-level region with nested pushes, rotations, a translate and its
    // inverse (not exactly the identity in f32) and several parts, as `Quadruped.render` / `ModelPart.render` do
    let entity = || unsafe {
        e.Translatef(0.3, -0.7, 0.1);
        e.Rotatef(33.0, 0.2, 1.0, 0.0);
        e.Scalef(0.9, 0.9, 0.9);
    };
    let (x, y, z) = (0.37f32, 0.11, -0.29);
    let emulated = || unsafe {
        e.PushMatrix();
        entity();
        for i in 0..4 {
            let f = i as f32;
            e.PushMatrix();
            e.Translatef(-5.0 + f * 3.0, 3.0, f * 0.25);
            e.Rotatef(15.0 + f * 40.0, 0.0, 0.0, 1.0);
            e.Rotatef(5.0 * f, 0.0, 1.0, 0.0);
            e.Color4f(1.0 - 0.2 * f, 0.7, 0.9, 1.0);
            e.entity_draw(mesh, 6);
            e.PopMatrix();
            e.Translatef(x * f, y, z);
            e.Color4f(0.5, 0.5 + 0.1 * f, 1.0, 1.0);
            e.entity_draw(mesh, 6);
            e.Translatef(-x * f, -y, -z);
        }
        let left = modelview(e);
        e.PopMatrix();
        left
    };
    let native = || unsafe {
        e.PushMatrix();
        entity();
        let mut m = PartMatrices::new();
        m.enter(e.entity_region_begin(6).expect("a region on the modelview"));
        for i in 0..4 {
            let f = i as f32;
            m.push();
            m.translate(-5.0 + f * 3.0, 3.0, f * 0.25);
            m.rotate(15.0 + f * 40.0, 0.0, 0.0, 1.0);
            m.rotate(5.0 * f, 0.0, 1.0, 0.0);
            e.Color4f(1.0 - 0.2 * f, 0.7, 0.9, 1.0);
            e.entity_draw_at(mesh, 6, m.top());
            m.pop();
            m.translate(x * f, y, z);
            e.Color4f(0.5, 0.5 + 0.1 * f, 1.0, 1.0);
            e.entity_draw_at(mesh, 6, m.top());
            m.translate(-x * f, -y, -z);
        }
        if let Some(back) = m.leave() {
            e.entity_region_end(6, &back);
        }
        let left = modelview(e);
        e.PopMatrix();
        left
    };
    // the emulator's own matrices (the N1 path), then the native stack's
    let left_emulated = emulated();
    let first = rig.read();
    unsafe { e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT) };
    let left_native = native();
    let second = rig.read();
    let lit = first.chunks(4).filter(|p| p[..3] != [26, 51, 77]).count();
    assert!(lit > 800, "the scene must show the parts ({lit} pixels)");
    assert_eq!(max_diff(&first, &second), (0, 0), "the native matrices give the emulator's picture bit for bit");
    // what the region left in the emulator is what the GL calls left (translate and back is not the identity)
    let bits = |m: &[f32; 16]| m.map(f32::to_bits);
    assert_eq!(bits(&left_native), bits(&left_emulated));
    rig.end();
    rig.finish();
}

fn no_region_is_opened_when_the_matrix_calls_are_not_the_modelviews_on(tier: Mode) {
    let Some(rig) = Rig::new(tier, 32, 32) else { return };
    let e = &rig.emu;
    rig.begin();
    assert!(e.entity_region_begin(6).is_some());
    unsafe { e.MatrixMode(gl::PROJECTION) };
    assert!(e.entity_region_begin(6).is_none(), "the calls would change the projection");
    unsafe {
        e.MatrixMode(gl::MODELVIEW);
        e.NewList(31, gl::COMPILE);
    }
    assert!(e.entity_region_begin(6).is_none(), "inside a display list the calls are recorded, not run");
    unsafe { e.EndList() };
    assert!(e.entity_region_begin(6).is_some());
    rig.end();
    rig.finish();
}

/// Every test below runs on the baseline tier and on the modern one (where the device has descriptor indexing; else the baseline again), the
/// modern one with direct draws and with the indirect call.
const TIERS: [Mode; 3] = [
    Mode { tier: TierRequest::Baseline, indirect: false },
    Mode { tier: TierRequest::Auto, indirect: false },
    Mode { tier: TierRequest::Auto, indirect: true },
];

#[test]
fn instanced_parts_give_the_emulated_lists_picture() {
    for tier in TIERS {
        instanced_parts_give_the_emulated_lists_picture_on(tier);
    }
}

#[test]
fn a_state_change_ends_a_batch_and_other_draws_keep_their_place() {
    for tier in TIERS {
        a_state_change_ends_a_batch_and_other_draws_keep_their_place_on(tier);
    }
}

#[test]
fn parts_drawn_between_frames_are_dropped_and_a_mesh_survives_frames() {
    for tier in TIERS {
        parts_drawn_between_frames_are_dropped_and_a_mesh_survives_frames_on(tier);
    }
}

#[test]
fn a_texture_write_between_two_parts_is_seen_by_the_later_part_only() {
    for tier in TIERS {
        a_texture_write_between_two_parts_is_seen_by_the_later_part_only_on(tier);
    }
}

#[test]
fn a_native_matrix_region_gives_the_picture_and_the_matrix_of_the_gl_calls() {
    for tier in TIERS {
        a_native_matrix_region_gives_the_picture_and_the_matrix_of_the_gl_calls_on(tier);
    }
}

#[test]
fn no_region_is_opened_when_the_matrix_calls_are_not_the_modelviews() {
    for tier in TIERS {
        no_region_is_opened_when_the_matrix_calls_are_not_the_modelviews_on(tier);
    }
}

// ---- E2: the part matrices made by the GPU --------------------------------------------------------------------------------------------------------

/// The model code's matrix calls around four pairs of parts as a threaded or plain emulator receives them (`Emu::region`): an entity matrix by GL calls, a
/// region with pushes, translates, rotations, a nested region and a translate and its inverse (not exactly the identity in f32). `tint` darkens the colours
/// (the overlay pass). Returns the modelview the region left.
fn model_region(e: &Emu, mesh: u32, tint: f32) -> [f32; 16] {
    use render_vk::entities::mstack::RegionOp as Op;
    let r = |op: Op| {
        e.region(op, 6);
    };
    unsafe {
        e.PushMatrix();
        e.Translatef(0.3, -0.7, 0.1);
        e.Rotatef(33.0, 0.2, 1.0, 0.0);
        e.Scalef(0.9, 0.9, 0.9);
    }
    r(Op::Begin);
    let (x, y, z) = (0.37f32, 0.11, -0.29);
    for i in 0..4 {
        let f = i as f32;
        r(Op::Push);
        r(Op::Translate(-5.0 + f * 3.0, 3.0, f * 0.25));
        r(Op::Rotate(15.0 + f * 40.0, 0.0, 0.0, 1.0));
        r(Op::Rotate(5.0 * f, 0.0, 1.0, 0.0));
        unsafe { e.Color4f((1.0 - 0.2 * f) * tint, 0.7 * tint, 0.9 * tint, 1.0) };
        r(Op::Draw(mesh));
        // (a child region inside the part's push)
        r(Op::Begin);
        r(Op::Push);
        r(Op::Scale(0.5, 0.5, 0.5));
        r(Op::Translate(1.0, 0.5, 0.0));
        r(Op::Draw(mesh));
        r(Op::Pop);
        r(Op::End);
        r(Op::Pop);
        r(Op::Translate(x * f, y, z));
        unsafe { e.Color4f(0.5 * tint, (0.5 + 0.1 * f) * tint, tint, 1.0) };
        r(Op::Draw(mesh));
        r(Op::Translate(-x * f, -y, -z));
    }
    r(Op::End);
    let left = modelview(e);
    unsafe { e.PopMatrix() };
    left
}

fn gpu_pose_gives_the_cpu_posed_picture_on(tier: Mode) {
    use render_vk::entities::pose;
    let Some(rig) = Rig::new(tier, 96, 96) else { return };
    let e = &rig.emu;
    rig.begin();
    setup_scene(&rig);
    let mesh = register_mesh(e, &part_quads());
    pose::set_check(true);
    let clear = || unsafe { e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT) };
    // the CPU's picture: the part matrices on the emulator thread, then the overlay pass (depth function EQUAL: it draws only where the first pass drew)
    pose::set_enabled(false);
    let tagged0 = pose::tagged_parts();
    let left_cpu = model_region(e, mesh, 1.0);
    let cpu1 = rig.read();
    unsafe { e.DepthFunc(gl::EQUAL) };
    model_region(e, mesh, 0.3);
    let cpu2 = rig.read();
    unsafe { e.DepthFunc(gl::LEQUAL) };
    assert_eq!(pose::tagged_parts(), tagged0, "off, no part is posed on the GPU");
    let lit = cpu1.chunks(4).filter(|p| p[..3] != [26, 51, 77]).count();
    assert!(lit > 800, "the scene must show the parts ({lit} pixels)");
    let overlaid = cpu1.iter().zip(&cpu2).filter(|(a, b)| a != b).count();
    assert!(overlaid > 300, "the EQUAL pass must draw over the first ({overlaid} bytes changed)");
    // the same with the GPU's (each read-back submits the frame so far: the dispatch before it must have filled the records)
    clear();
    pose::set_enabled(true);
    let left_gpu = model_region(e, mesh, 1.0);
    let gpu1 = rig.read();
    unsafe { e.DepthFunc(gl::EQUAL) };
    model_region(e, mesh, 0.3);
    let gpu2 = rig.read();
    unsafe { e.DepthFunc(gl::LEQUAL) };
    pose::set_enabled(false);
    assert!(pose::tagged_parts() - tagged0 >= 24, "the parts were posed on the GPU ({} of them)", pose::tagged_parts() - tagged0);
    // what the region left in the emulator is the CPU's (the root track)
    assert_eq!(left_gpu.map(f32::to_bits), left_cpu.map(f32::to_bits));
    // the pictures: the rows are the CPU's bits (no fused multiply-adds), the normal matrices are f32: a colour may move by one level
    let (worst1, differing1) = max_diff(&cpu1, &gpu1);
    let (worst2, differing2) = max_diff(&cpu2, &gpu2);
    assert!(worst1 <= 1 && differing1 < cpu1.len() / 50, "first pass: {worst1} at {differing1} bytes");
    assert!(worst2 <= 1 && differing2 < cpu2.len() / 50, "overlay pass: {worst2} at {differing2} bytes");
    let overlaid_gpu = gpu1.iter().zip(&gpu2).filter(|(a, b)| a != b).count();
    assert!(overlaid_gpu.abs_diff(overlaid) < overlaid / 20 + 8, "the EQUAL pass keeps its pixels ({overlaid_gpu} against {overlaid})");
    rig.end();
    // more frames, so the check mode compares the records of the frames that finished (it panics on a row over 4 ulp or a normal over 1e-5)
    pose::set_enabled(true);
    for _ in 0..5 {
        rig.begin();
        clear();
        model_region(e, mesh, 1.0);
        rig.end();
    }
    rig.begin();
    let stats = e.pose_check_stats();
    rig.end();
    pose::set_enabled(false);
    pose::set_check(false);
    assert!(stats.records >= 24, "check mode compared {} records", stats.records);
    assert_eq!(stats.unexpanded, 0);
    assert!(stats.max_row_ulp <= 4 && stats.max_nrm_abs <= 1e-5, "{stats:?}");
    rig.finish();
}

#[test]
fn the_gpu_posed_parts_give_the_cpu_posed_picture() {
    for tier in TIERS {
        gpu_pose_gives_the_cpu_posed_picture_on(tier);
    }
}

/// N3: the quads of `part_quads` as a tesselator batch (`GL_QUADS`, textured, with normals, no colour: eight words a vertex) and as mesh bytes
/// (a white colour word, a zero lightmap word), the way `item_sink` makes them.
fn item_batch() -> (Vec<u32>, Vec<u8>) {
    let mut words = Vec::new();
    for (pos, uv, n) in part_quads() {
        let normal = u32::from(n[0] as u8) | u32::from(n[1] as u8) << 8 | u32::from(n[2] as u8) << 16;
        for k in 0..4 {
            words.extend_from_slice(&[pos[k][0].to_bits(), pos[k][1].to_bits(), pos[k][2].to_bits(), uv[k][0].to_bits(), uv[k][1].to_bits(), 0, normal, 0]);
        }
    }
    let mut bytes = Vec::new();
    for v in words.chunks(8) {
        for (i, w) in v.iter().enumerate() {
            bytes.extend_from_slice(&match i {
                5 => 0xFFFF_FFFF,
                7 => 0,
                _ => *w,
            }
            .to_le_bytes());
        }
    }
    (words, bytes)
}

fn an_item_mesh_gives_the_vertex_array_picture_and_leaves_the_current_values_on(tier: Mode) {
    use render_vk::emu::gui::TessFlags;
    let Some(rig) = Rig::new(tier, 96, 96) else { return };
    let e = &rig.emu;
    rig.begin();
    setup_scene(&rig);
    let (words, bytes) = item_batch();
    let f = TessFlags { textured: true, colored: false, has_brightness: false, has_normals: true };
    let mesh = e.entity_register_plain(bytes);
    assert_ne!(mesh, u32::MAX);
    // the current values a tesselator batch leaves alone
    unsafe {
        e.Normal3f(0.0, 0.0, 1.0);
        e.TexCoord2f(0.25, 0.75);
    }
    let before = current(e);
    // the batch as the emulator draws it today (a vertex array under the current colour, normal and lightmap coordinate)
    six_parts(&rig, &|| unsafe { e.tess_draw(gl::QUADS, &words, 12, f, 6) });
    let emulated = rig.read();
    assert_eq!(current(e), before);
    unsafe { e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT) };
    let (b0, i0) = (rig.stat(|t| t.entity_batches), rig.stat(|t| t.entity_instances));
    six_parts(&rig, &|| e.entity_draw(mesh, 6));
    let native = rig.read();
    // a mesh made for vertex-array draws leaves the current normal and texture coordinate as they were
    assert_eq!(current(e), before);
    let (batches, instances) = (rig.stat(|t| t.entity_batches) - b0, rig.stat(|t| t.entity_instances) - i0);
    let lit = emulated.chunks(4).filter(|p| p[..3] != [26, 51, 77]).count();
    assert!(lit > 1500, "the scene must show the items ({lit} pixels)");
    let (worst, differing) = max_diff(&emulated, &native);
    assert!(worst <= 1, "the item mesh differs from the vertex-array draw by {worst} at {differing} bytes");
    assert_eq!((batches, instances), (1, 6), "the six items are one batch");
    // the enchantment glint over the slab: unit 0's texture matrix scrolls and turns the coordinates, the light is off, the blend adds
    let glint = |draw: &dyn Fn()| {
        unsafe {
            e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
            e.Disable(gl::LIGHTING);
            e.Enable(gl::BLEND);
            e.BlendFunc(gl::SRC_COLOR, gl::ONE);
            e.MatrixMode(gl::TEXTURE);
            e.PushMatrix();
            e.Scalef(0.125, 0.125, 0.125);
            e.Translatef(1.5, 0.0, 0.0);
            e.Rotatef(-50.0, 0.0, 0.0, 1.0);
            e.MatrixMode(gl::MODELVIEW);
        }
        six_parts(&rig, draw);
        unsafe {
            e.MatrixMode(gl::TEXTURE);
            e.PopMatrix();
            e.MatrixMode(gl::MODELVIEW);
            e.Disable(gl::BLEND);
            e.Enable(gl::LIGHTING);
        }
        rig.read()
    };
    let glint_emulated = glint(&|| unsafe { e.tess_draw(gl::QUADS, &words, 12, f, 6) });
    let glint_native = glint(&|| e.entity_draw(mesh, 6));
    let (worst, differing) = max_diff(&glint_emulated, &glint_native);
    assert!(worst <= 1, "the glint over the item mesh differs from the vertex-array draw by {worst} at {differing} bytes");
    rig.end();
    rig.finish();
}

#[test]
fn an_item_mesh_gives_the_vertex_array_picture_and_leaves_the_current_values() {
    for tier in TIERS {
        an_item_mesh_gives_the_vertex_array_picture_and_leaves_the_current_values_on(tier);
    }
}

/// What one run of a textured scene on a tier gave.
struct Run {
    picture: Vec<u8>,
    bindless: bool,
    batches: u64,
    draws: u64,
    indirect_calls: u64,
}

/// `parts` parts of one mesh, part `i` under texture `texs[i % texs.len()]`, at its own place, colour and lightmap coordinate: once as
/// display lists, once natively.
fn textured_scene(tier: Mode, w: u32, texs: &dyn Fn(&Emu) -> Vec<u32>, parts: usize, place: &dyn Fn(usize) -> (f32, f32)) -> Option<Run> {
    let rig = Rig::new(tier, w, w)?;
    let e = &rig.emu;
    rig.begin();
    setup_scene(&rig);
    let quads = part_quads();
    compile_list(e, 11, &quads);
    let mesh = register_mesh(e, &quads);
    let texs = texs(e);
    let scene = |native: bool| unsafe {
        e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
        for i in 0..parts {
            let f = i as f32;
            e.BindTexture(gl::TEXTURE_2D, texs[i % texs.len()]);
            e.PushMatrix();
            let (x, y) = place(i);
            e.Translatef(x, y, 0.0);
            e.Rotatef(10.0 + (i % 7) as f32 * 9.0, 0.3, 1.0, 0.1);
            e.Color4f(1.0 - 0.01 * (i % 20) as f32, 0.7 + 0.01 * (i % 9) as f32, 0.9, 1.0);
            e.MultiTexCoord2f(gl::TEXTURE1, 16.0 + f % 13.0 * 14.0, 200.0 - f % 11.0 * 17.0);
            if native {
                e.entity_draw(mesh, 6);
            } else {
                e.CallList(11);
            }
            e.PopMatrix();
        }
    };
    scene(false);
    let emulated = rig.read();
    let (b0, d0, c0) = (rig.stat(|t| t.entity_batches), rig.stat(|t| t.entity_draws), rig.stat(|t| t.entity_indirect_calls));
    scene(true);
    let native = rig.read();
    let run = Run {
        bindless: e.bindless_active(),
        batches: rig.stat(|t| t.entity_batches) - b0,
        draws: rig.stat(|t| t.entity_draws) - d0,
        indirect_calls: rig.stat(|t| t.entity_indirect_calls) - c0,
        picture: native.clone(),
    };
    let (worst, differing) = max_diff(&emulated, &native);
    assert!(worst <= 1, "{tier:?}: the instanced picture differs from the emulated one by {worst} at {differing} bytes");
    rig.end();
    rig.finish();
    Some(run)
}

/// Four 4 x 4 textures with other pictures; the third is filtered linearly and repeats.
fn four_textures(e: &Emu) -> Vec<u32> {
    let names: Vec<u32> = (0..4u32)
        .map(|k| {
            let px: Vec<u8> = (0..16u32).flat_map(|i| [(40 * k + i * 6) as u8, (250 - 50 * k) as u8, (i * 15) as u8, 255]).collect();
            texture(e, 4, 4, &px)
        })
        .collect();
    unsafe {
        e.BindTexture(gl::TEXTURE_2D, names[2]);
        e.TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MIN_FILTER, gl::LINEAR as i32);
        e.TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MAG_FILTER, gl::LINEAR as i32);
        e.TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_WRAP_S, gl::REPEAT as i32);
    }
    names
}

#[test]
fn a_bindless_batch_spans_textures_and_gives_the_baselines_picture() {
    let place = |i: usize| (-6.0 + (i % 4) as f32 * 4.0, 4.0 - (i / 4) as f32 * 8.0);
    let mut runs = Vec::new();
    for tier in TIERS {
        let Some(run) = textured_scene(tier, 96, &four_textures, 8, &place) else { return };
        runs.push(run);
    }
    let (base, direct, indirect) = (&runs[0], &runs[1], &runs[2]);
    assert!(!base.bindless);
    // (lavapipe, which the test machine has, supports descriptor indexing: the modern tier must be what ran)
    assert!(direct.bindless || !vulkan_required(), "the modern tier did not start on a device that is expected to support it");
    let lit = base.picture.chunks(4).filter(|p| p[..3] != [26, 51, 77]).count();
    assert!(lit > 1500, "the scene must show the parts ({lit} pixels)");
    // the baseline tier: the texture changes before every part, so every part is a batch
    assert_eq!((base.batches, base.draws, base.indirect_calls), (8, 8, 0));
    if direct.bindless {
        // one batch; the eight parts of one mesh in a row are one run, drawn by one direct draw or one indirect call
        assert_eq!((direct.batches, direct.draws, direct.indirect_calls), (1, 1, 0));
        assert_eq!((indirect.batches, indirect.draws, indirect.indirect_calls), (1, 1, 1));
    } else {
        assert_eq!((direct.batches, direct.indirect_calls, indirect.batches, indirect.indirect_calls), (8, 0, 8, 0));
    }
    // the same picture, bit for bit
    assert_eq!(max_diff(&base.picture, &direct.picture), (0, 0));
    assert_eq!(max_diff(&base.picture, &indirect.picture), (0, 0));
}

#[test]
fn a_table_that_is_full_falls_back_to_a_batch_per_texture() {
    // a few more textures than the table has places
    const TEXTURES: usize = BINDLESS_IMAGES as usize + 6;
    // 33 columns of cells of 2 x 2 units on a 136 x 136 view (two pixels to the unit)
    let place = |i: usize| (-32.0 + (i % 33) as f32 * 2.0, -31.0 + (i / 33) as f32 * 2.0);
    let many = |e: &Emu| -> Vec<u32> {
        unsafe {
            e.MatrixMode(gl::PROJECTION);
            e.LoadIdentity();
            e.Ortho(-34.0, 34.0, -34.0, 34.0, -20.0, 20.0);
            e.MatrixMode(gl::MODELVIEW);
        }
        (0..TEXTURES as u32).map(|i| texture(e, 1, 1, &[(i * 7 % 256) as u8, (i * 13 % 256) as u8, (i * 29 % 256) as u8, 255])).collect()
    };
    for tier in TIERS {
        let Some(run) = textured_scene(tier, 136, &many, TEXTURES, &place) else { return };
        let lit = run.picture.chunks(4).filter(|p| p[..3] != [26, 51, 77]).count();
        assert!(lit > 2000, "the scene must show the parts ({lit} pixels)");
        if run.bindless {
            // the first textures that fit the table share a batch; each later one is a batch of its own, on the baseline path
            assert_eq!((run.batches, run.indirect_calls), (1 + (TEXTURES as u64 - u64::from(BINDLESS_IMAGES)), u64::from(tier.indirect)), "{tier:?}");
        } else {
            assert_eq!((run.batches, run.indirect_calls), (TEXTURES as u64, 0), "{tier:?}");
        }
    }
}

#[test]
fn an_image_that_is_replaced_is_a_new_table_entry_not_a_stale_one() {
    // part 1 under a 2 x 2 red texture; the same name then gets a 4 x 4 green image (another size: another image); part 2
    for tier in TIERS {
        let Some(rig) = Rig::new(tier, 64, 64) else { return };
        let e = &rig.emu;
        rig.begin();
        setup_scene(&rig);
        unsafe {
            e.Disable(gl::LIGHTING);
            e.ActiveTexture(gl::TEXTURE1);
            e.Disable(gl::TEXTURE_2D);
            e.ActiveTexture(gl::TEXTURE0);
            e.Color4f(1.0, 1.0, 1.0, 1.0);
        }
        let name = texture(e, 2, 2, &[255, 0, 0, 255].repeat(4));
        let quads = part_quads();
        compile_list(e, 12, &quads);
        let mesh = register_mesh(e, &quads);
        let green = [0u8, 255, 0, 255].repeat(16);
        let red = [255u8, 0, 0, 255].repeat(4);
        let scene = |native: bool| {
            let part = || {
                if native {
                    e.entity_draw(mesh, 6);
                } else {
                    unsafe { e.CallList(12) };
                }
            };
            unsafe {
                e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
                e.BindTexture(gl::TEXTURE_2D, name);
                e.PushMatrix();
                e.Translatef(-4.0, 0.0, 0.0);
                part();
                e.PopMatrix();
                e.TexImage2D(gl::TEXTURE_2D, 0, gl::RGBA as i32, 4, 4, 0, gl::RGBA, gl::UNSIGNED_BYTE, green.as_ptr() as *const _);
                e.PushMatrix();
                e.Translatef(4.0, 0.0, 0.0);
                part();
                e.PopMatrix();
            }
        };
        scene(false);
        let emulated = rig.read();
        unsafe { e.TexImage2D(gl::TEXTURE_2D, 0, gl::RGBA as i32, 2, 2, 0, gl::RGBA, gl::UNSIGNED_BYTE, red.as_ptr() as *const _) };
        scene(true);
        let native = rig.read();
        let (worst, differing) = max_diff(&emulated, &native);
        assert!(worst <= 1, "{tier:?}: the instanced picture differs from the emulated one by {worst} at {differing} bytes");
        let at = |x: usize, y: usize| &native[(y * 64 + x) * 4..(y * 64 + x) * 4 + 4];
        let (l, r) = (at(16, 32), at(48, 32));
        assert!(l[0] > 200 && l[1] < 40, "{tier:?}: left {l:?}");
        assert!(r[1] > 200 && r[0] < 40, "{tier:?}: right {r:?}");
        rig.end();
        rig.finish();
    }
}

/// What one run of `many_runs_scene` gave.
struct ManyRuns {
    picture: Vec<u8>,
    bindless: bool,
    batches: u64,
    draws: u64,
    indirect_calls: u64,
}

/// `parts` parts alternating between two meshes (so every part is a run of its own: `parts` commands in one bindless batch), as display lists
/// and natively. 4 000 commands are 80 000 bytes, more than the first chunk of the indirect ring (64 KiB): the ring grows inside the frame.
fn many_runs_scene(tier: Mode, parts: usize) -> Option<ManyRuns> {
    let rig = Rig::new(tier, 96, 96)?;
    let e = &rig.emu;
    rig.begin();
    setup_scene(&rig);
    let quads = part_quads();
    let small = &quads[..2];
    compile_list(e, 11, &quads);
    compile_list(e, 12, small);
    let meshes = [register_mesh(e, &quads), register_mesh(e, small)];
    let scene = |native: bool| unsafe {
        e.Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
        for i in 0..parts {
            let f = i as f32;
            e.PushMatrix();
            e.Translatef(-6.0 + (i % 5) as f32 * 3.0, 6.0 - (i / 5 % 5) as f32 * 3.0, -((i % 17) as f32) * 0.1);
            e.Rotatef(10.0 + (i % 7) as f32 * 9.0, 0.3, 1.0, 0.1);
            e.Color4f(1.0 - 0.01 * (i % 20) as f32, 0.7 + 0.01 * (i % 9) as f32, 0.9, 1.0);
            e.MultiTexCoord2f(gl::TEXTURE1, 16.0 + f % 13.0 * 14.0, 200.0 - f % 11.0 * 17.0);
            if native {
                e.entity_draw(meshes[i % 2], 6);
            } else {
                e.CallList(11 + (i % 2) as u32);
            }
            e.PopMatrix();
        }
    };
    scene(false);
    let emulated = rig.read();
    let (b0, d0, c0) = (rig.stat(|t| t.entity_batches), rig.stat(|t| t.entity_draws), rig.stat(|t| t.entity_indirect_calls));
    scene(true);
    let native = rig.read();
    let run = ManyRuns {
        bindless: e.bindless_active(),
        batches: rig.stat(|t| t.entity_batches) - b0,
        draws: rig.stat(|t| t.entity_draws) - d0,
        indirect_calls: rig.stat(|t| t.entity_indirect_calls) - c0,
        picture: native.clone(),
    };
    let (worst, differing) = max_diff(&emulated, &native);
    assert!(worst <= 1, "{tier:?}: the instanced picture differs from the emulated one by {worst} at {differing} bytes");
    rig.end();
    rig.finish();
    Some(run)
}

#[test]
fn four_thousand_runs_in_one_batch_are_one_indirect_call_per_chunk_and_the_same_picture() {
    const PARTS: usize = 4000;
    let mut runs = Vec::new();
    for tier in TIERS {
        let Some(run) = many_runs_scene(tier, PARTS) else { return };
        runs.push(run);
    }
    let (base, direct, indirect) = (&runs[0], &runs[1], &runs[2]);
    let lit = base.picture.chunks(4).filter(|p| p[..3] != [26, 51, 77]).count();
    assert!(lit > 1500, "the scene must show the parts ({lit} pixels)");
    assert!(!base.bindless);
    assert_eq!((base.batches, base.draws, base.indirect_calls), (1, PARTS as u64, 0));
    if direct.bindless {
        // one batch, one run per part: 4 000 direct draws, or one indirect call (commands as many as the runs, in a ring that grew)
        assert_eq!((direct.batches, direct.draws, direct.indirect_calls), (1, PARTS as u64, 0));
        assert_eq!((indirect.batches, indirect.draws, indirect.indirect_calls), (1, PARTS as u64, 1));
    }
    // the same picture, bit for bit
    assert_eq!(max_diff(&base.picture, &direct.picture), (0, 0));
    assert_eq!(max_diff(&base.picture, &indirect.picture), (0, 0));
}
