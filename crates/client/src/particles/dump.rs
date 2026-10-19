//! `MC_PART_DUMP=<dir>` (a `vulkan` build, GL selected): the GL particle path as usual, plus a file `<dir>/part_dump.bin` per frame that drew
//! particles (the last frame's stays): the picture and the depth buffer before the particle pass, the picture after OpenGL's pass, the
//! matrices, fog and lightmap of the pass, the instances and the textures. `render-vk`'s `part_replay` draws the same instances with the
//! native pass over the same "before" picture and compares with the "after" one: the look gate of VK12, one frame, one state.

use super::fx::ViewVectors;
use super::sink::{GlParticleSink, LayerBatch, ParticleInstance, ParticleSink};
use super::vk_sink::{convert, layer_slot, own_slot};
use crate::atlas::Atlas;
use crate::Ctx;
use render_gl::gl;
use render_vk::particles::replay::{Dump, DumpTexture};
use render_vk::particles::{Batch, Fog, FogMode, FrameState, TextureSlot, View};
use std::path::PathBuf;

/// What the sink read from GL when the frame's first particle call came.
struct Before {
    width: u32,
    height: u32,
    picture: Vec<u8>,
    depth: Vec<f32>,
    state: FrameState,
}

pub struct DumpSink {
    inner: GlParticleSink,
    dir: PathBuf,
    batch: Batch,
    view: Option<View>,
    before: Option<Before>,
    textures: Vec<DumpTexture>,
    frames_written: u64,
}

impl DumpSink {
    pub fn new(dir: PathBuf) -> DumpSink {
        let _ = std::fs::create_dir_all(&dir);
        DumpSink { inner: GlParticleSink, dir, batch: Batch::default(), view: None, before: None, textures: Vec::new(), frames_written: 0 }
    }

    fn have(&self, slot: TextureSlot) -> bool {
        self.textures.iter().any(|t| t.slot == slot)
    }

    fn add_texture(&mut self, slot: TextureSlot, width: u32, height: u32, rgba: Vec<u8>) {
        if !self.have(slot) {
            self.textures.push(DumpTexture { slot, width, height, linear: false, rgba });
        }
    }

    fn note_view(&mut self, v: ViewVectors) {
        self.view = Some(View { dx: v.dx, dy: v.dy, dz: v.dz, forwards: v.forwards, sideways: v.sideways });
    }

    /// Reads the GL state and the framebuffer once per frame, at the first particle call.
    fn ensure_before(&mut self) {
        if self.before.is_some() {
            return;
        }
        self.before = read_before();
    }
}

fn get_f(pname: u32, n: usize) -> Vec<f32> {
    let mut v = vec![0f32; n.max(4)];
    unsafe { gl::GetFloatv(pname, v.as_mut_ptr()) };
    v.truncate(n);
    v
}

fn get_i(pname: u32) -> i32 {
    let mut v = [0i32; 4];
    unsafe { gl::GetIntegerv(pname, v.as_mut_ptr()) };
    v[0]
}

fn flip_rows<T: Copy>(src: &[T], width: usize, height: usize) -> Vec<T> {
    let mut out = Vec::with_capacity(src.len());
    for y in (0..height).rev() {
        out.extend_from_slice(&src[y * width..(y + 1) * width]);
    }
    out
}

fn read_picture(width: u32, height: u32) -> Vec<u8> {
    let mut px = vec![0u8; width as usize * height as usize * 4];
    let pack = get_i(gl::PACK_ALIGNMENT);
    unsafe {
        gl::PixelStorei(gl::PACK_ALIGNMENT, 1);
        gl::ReadPixels(0, 0, width as i32, height as i32, gl::RGBA, gl::UNSIGNED_BYTE, px.as_mut_ptr() as *mut _);
        gl::PixelStorei(gl::PACK_ALIGNMENT, pack);
    }
    // (alpha is whatever the framebuffer has: the compare ignores it)
    flip_rows(&px, width as usize * 4, height as usize)
}

fn read_before() -> Option<Before> {
    let mut vp = [0i32; 4];
    unsafe { gl::GetIntegerv(gl::VIEWPORT, vp.as_mut_ptr()) };
    let (width, height) = (vp[2].max(0) as u32, vp[3].max(0) as u32);
    if width == 0 || height == 0 {
        return None;
    }
    let picture = read_picture(width, height);
    let mut depth = vec![0f32; width as usize * height as usize];
    let pack = get_i(gl::PACK_ALIGNMENT);
    unsafe {
        gl::PixelStorei(gl::PACK_ALIGNMENT, 1);
        gl::ReadPixels(0, 0, width as i32, height as i32, gl::DEPTH_COMPONENT, gl::FLOAT, depth.as_mut_ptr() as *mut _);
        gl::PixelStorei(gl::PACK_ALIGNMENT, pack);
    }
    // the pass' reverse-Z: one minus OpenGL's depth (0 = nothing drawn there, as the cleared buffer)
    let depth: Vec<f32> = flip_rows(&depth, width as usize, height as usize).into_iter().map(|d| 1.0 - d).collect();
    let mv = get_f(gl::MODELVIEW_MATRIX, 16);
    let proj = get_f(gl::PROJECTION_MATRIX, 16);
    let fog_on = unsafe { gl::IsEnabled(gl::FOG) } != 0;
    let mode = match get_i(gl::FOG_MODE) as u32 {
        gl::LINEAR => FogMode::Linear,
        gl::EXP => FogMode::Exp,
        _ => FogMode::Exp2,
    };
    let fog_color = get_f(gl::FOG_COLOR, 4);
    let radial = render_gl::has_nv_fog_distance() && get_i(render_gl::FOG_DISTANCE_MODE_NV) as u32 == render_gl::EYE_RADIAL_NV;
    let fog = Fog {
        mode: if fog_on { mode } else { FogMode::Off },
        start: get_f(gl::FOG_START, 1)[0],
        end: get_f(gl::FOG_END, 1)[0],
        density: get_f(gl::FOG_DENSITY, 1)[0],
        color: [fog_color[0], fog_color[1], fog_color[2], fog_color[3]],
        radial,
    };
    // unit 1: the lightmap texture's pixels and the current texture coordinate (what a vertex without its own gets)
    let mut lightmap = [0u32; 256];
    let current;
    unsafe {
        gl::ActiveTexture(gl::TEXTURE1);
        gl::GetTexImage(gl::TEXTURE_2D, 0, gl::BGRA, gl::UNSIGNED_INT_8_8_8_8_REV, lightmap.as_mut_ptr() as *mut _);
        gl::ClientActiveTexture(gl::TEXTURE1);
        let c = get_f(gl::CURRENT_TEXTURE_COORDS, 4);
        gl::ClientActiveTexture(gl::TEXTURE0);
        gl::ActiveTexture(gl::TEXTURE0);
        current = ((c[1] as i32 as u32 & 0xFFFF) << 16) | (c[0] as i32 as u32 & 0xFFFF);
    }
    let arr = |v: Vec<f32>| -> [f32; 16] { std::array::from_fn(|i| v[i]) };
    let state = FrameState {
        modelview: arr(mv),
        projection: arr(proj),
        view: View { dx: 0.0, dy: 0.0, dz: 0.0, forwards: 0.0, sideways: 0.0 },
        fog,
        lightmap,
        current_light: current,
    };
    Some(Before { width, height, picture, depth, state })
}

impl ParticleSink for DumpSink {
    fn begin_layer(&mut self, ctx: &mut Ctx, layer: usize, atlas_tex: u32, atlas: &Atlas) {
        self.ensure_before();
        self.inner.begin_layer(ctx, layer, atlas_tex, atlas);
        match layer {
            0 => {
                if !self.have(TextureSlot::Sheet) {
                    if let Some(img) = ctx.res.get("textures/particle/particles.png").ok().and_then(|b| render_gl::Image::decode_png(&b).ok()) {
                        self.add_texture(TextureSlot::Sheet, img.width, img.height, img.rgba);
                    }
                }
            }
            1 if !self.have(TextureSlot::Blocks) => {
                let img = atlas.first_frames_image();
                self.add_texture(TextureSlot::Blocks, img.width, img.height, img.rgba);
            }
            _ => {}
        }
    }

    fn draw_layer(&mut self, ctx: &mut Ctx, batch: &LayerBatch) {
        self.note_view(batch.view);
        let slot = layer_slot(batch.layer);
        if slot == TextureSlot::Items && !self.have(TextureSlot::Items) {
            if let Some((a, _)) = ctx.atlases[1].as_ref() {
                let img = a.first_frames_image();
                self.add_texture(TextureSlot::Items, img.width, img.height, img.rgba);
            }
        }
        for inst in batch.instances {
            self.batch.push(slot, convert(inst));
        }
        self.inner.draw_layer(ctx, batch);
    }

    fn end_layer(&mut self, ctx: &mut Ctx, layer: usize) {
        self.inner.end_layer(ctx, layer);
    }

    fn draw_lit(&mut self, ctx: &mut Ctx, texture: Option<&'static str>, view: ViewVectors, inst: Option<&ParticleInstance>) {
        self.ensure_before();
        self.note_view(view);
        if let (Some(path), Some(inst)) = (texture, inst) {
            if let Some(slot) = own_slot(path) {
                if !self.have(slot) {
                    if let Some(img) = ctx.res.get(path).ok().and_then(|b| render_gl::Image::decode_png(&b).ok()) {
                        self.add_texture(slot, img.width, img.height, img.rgba);
                    }
                }
                self.batch.push(slot, convert(inst));
            }
        }
        self.inner.draw_lit(ctx, texture, view, inst);
    }

    fn flush(&mut self, _ctx: &mut Ctx) {
        let before = self.before.take();
        let batch = std::mem::take(&mut self.batch);
        let (Some(b), Some(view)) = (before, self.view.take()) else { return };
        if batch.is_empty() {
            return;
        }
        let after = read_picture(b.width, b.height);
        let mut state = b.state;
        state.view = view;
        let dump = Dump { width: b.width, height: b.height, before: b.picture, after, depth: b.depth, state, batch, textures: self.textures.clone() };
        let path = self.dir.join("part_dump.bin");
        match std::fs::write(&path, dump.to_bytes()) {
            Ok(()) => {
                self.frames_written += 1;
                if self.frames_written == 1 || self.frames_written.is_multiple_of(100) {
                    eprintln!("[part-dump] frame {}: {} particles in {} runs -> {}", self.frames_written, dump.batch.len(), dump.batch.runs.len(), path.display());
                }
            }
            Err(e) => eprintln!("[part-dump] cannot write {}: {e}", path.display()),
        }
    }
}
