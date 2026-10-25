//! The cached fancy clouds (SOD-20, `docs/research/SODIUM_GAPS.md` row 6): `renderFancyClouds` builds 64 cells of faces from the camera and the time,
//! every frame, as tesselator batches (about 5 600 vertices a pass). The geometry only changes with the camera in a few numbers: the scroll (a
//! fraction of a cell on each axis, the integer part of the texture offset), the camera height and the colour. So the mesh is made once, with the
//! scroll left out, and a vertex stage (`vs_cloud` of `emu.wgsl`) adds it with the same `f32` operations in the same order.
//!
//! - **The mesh** ([`Mesh`], four variants: with and without the underside and the top, which `renderFancyClouds` decides by the camera height):
//!   the vertices in the order the original writes them (cell by cell, `var28` outside, then bottom, top, -x, +x, -z, +z), in the tesselator's 32
//!   bytes. The position holds the cell's corner (x, z) and the vertex kind; the texture coordinate holds the products `(corner + offset) * 0.00390625`
//!   (made here, on the CPU: a multiplication in the shader could be fused with the addition after it); the unit-1 slot holds the offsets inside the cell.
//! - **The colour** is four bytes a vertex in a second stream written each frame (a run of the same colour per face group, [`Mesh::runs`]): the
//!   vertex fetch converts them as it converts every other colour, which a table of floats in the shader would not promise.
//! - **The draw** ([`CloudParams`]): the scroll and the camera height in the push constants, one draw of the mesh per pass (the game makes two:
//!   depth only, then colour).
//! - **[`reference`]** is the CPU twin of the vertex stage: the bytes the tesselator batch of the original holds for the same numbers. It is the
//!   fallback when the state is one the shader does not do (lighting, texture generation ...), and the test's measure.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use ash::vk;

use super::draw::Push;
use super::pipeline::{PipelineKey, Prim};
use super::state::VertexInputs;
use super::rec::VertexSource;
use super::{Emu, Inner};
use crate::emu::ring::Buffer;
use crate::error::VkError;

/// `renderFancyClouds`: the cell is 8 x 8 (`var24`), the grid 8 x 8 cells (`var25` = 4 each way).
pub const CELL: i32 = 8;
const HALF: i32 = 4;
/// The clouds' thickness (`var5`).
const THICK: f32 = 4.0;
/// The gap that keeps the +x and +z faces off the next cell's (`var26`).
const EPS: f32 = 9.765625E-4;
/// The texture scale (`var41`).
const UV_SCALE: f32 = 0.00390625;
/// The colour's alpha, as the original's `color(r, g, b, 0.8F)` makes it.
const ALPHA: f32 = 0.8;

/// Kind of the y coordinate: `y`, `y + 4`, `y + 4 - eps`.
const Y_PLAIN: u8 = 0;
const Y_TOP_EDGE: u8 = 1;
const Y_TOP_FACE: u8 = 2;
/// Kind of x and z: `v + offset`, or `(v + offset + 1) - eps`.
const AXIS_PLAIN: u8 = 0;
const AXIS_FAR: u8 = 1;

/// The colour groups: the underside, the top, the faces along z (the -x and +x faces), the faces along x.
pub const SHADES: usize = 4;
const SHADE_BOTTOM: u8 = 0;
const SHADE_TOP: u8 = 1;
const SHADE_X: u8 = 2;
const SHADE_Z: u8 = 3;

/// The numbers one frame's clouds are made from, as `renderFancyClouds` has them after its double arithmetic.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CloudParams {
    /// The underside is drawn (`var12 > -var5 - 1`).
    pub bottom: bool,
    /// The top is drawn (`var12 <= var5 + 1`).
    pub top: bool,
    /// The scroll inside the cell, x and z (`var22`, `var23`).
    pub scroll: [f32; 2],
    /// The height of the clouds relative to the camera (`var12`).
    pub y: f32,
    /// The integer part of the texture offset, u and v (`var37`, `var39`).
    pub uv: [f32; 2],
    /// The colours of the four groups, packed as the tesselator packs them (red in the lowest byte).
    pub colors: [u32; SHADES],
}

impl CloudParams {
    /// The parameters of a frame: the height `var12`, the scroll `var22` / `var23`, the texture offset `var37` / `var39` and the cloud colour.
    pub fn new(y: f32, scroll: [f32; 2], uv: [f32; 2], rgb: [f32; 3]) -> CloudParams {
        let shade = |m: f32| pack_color(rgb[0] * m, rgb[1] * m, rgb[2] * m, ALPHA);
        CloudParams {
            bottom: y > -THICK - 1.0,
            top: y <= THICK + 1.0,
            scroll,
            y,
            uv,
            colors: [shade(0.7), pack_color(rgb[0], rgb[1], rgb[2], ALPHA), shade(0.9), shade(0.8)],
        }
    }

    /// Which of the four meshes.
    pub fn variant(&self) -> usize {
        usize::from(self.bottom) | usize::from(self.top) << 1
    }

    /// The push constants of the draw (`vs_cloud` reads the scroll from the normal slot and the texture offset from the coordinate slot).
    pub fn push(&self, base: Push) -> Push {
        Push { uv0: self.uv, normal: [self.scroll[0], self.scroll[1], self.y], ..base }
    }
}

/// `Tesselator.color(r, g, b, a)`: the four bytes as the tesselator packs them.
pub fn pack_color(r: f32, g: f32, b: f32, a: f32) -> u32 {
    let c = |v: f32| ((v * 255.0) as i32).clamp(0, 255) as u32;
    c(a) << 24 | c(b) << 16 | c(g) << 8 | c(r)
}

/// `vk_cached_clouds` (the client sets it at start and live): the clouds are drawn from the cached mesh.
static ENABLED: AtomicBool = AtomicBool::new(false);
static DRAWS: AtomicU64 = AtomicU64::new(0);
static NATIVE: AtomicU64 = AtomicU64::new(0);

/// Sets the switch (read by the client at every frame's clouds).
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

/// What the client chose for `vk_cached_clouds`, at start and live; `MC_EMU_CLOUD_CACHE=0|1` (the bench tools' variable) wins.
pub fn set_request(on: bool) {
    let env = match std::env::var("MC_EMU_CLOUD_CACHE").ok().as_deref().map(str::trim) {
        Some("0") => Some(false),
        Some("1") => Some(true),
        _ => None,
    };
    set_enabled(env.unwrap_or(on));
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// (cloud draws made through this path, of them drawn from the cached mesh) since the start (`MC_GFX_DIFF=vk_cached_clouds` proves it did something).
pub fn counts() -> (u64, u64) {
    (DRAWS.load(Ordering::Relaxed), NATIVE.load(Ordering::Relaxed))
}

impl Emu {
    /// One pass of the fancy clouds (see [`Inner::cloud_draw`]); `tag` is the profile tag of the caller.
    pub fn cloud_draw(&self, p: CloudParams, tag: usize) {
        self.post(|| tag, move |i| i.cloud_draw(&p));
    }
}

/// One vertex of the mesh before it is written.
#[derive(Clone, Copy)]
struct Vert {
    /// The cell's corner (x, z) as `var30` / `var31`.
    corner: [f32; 2],
    /// The offsets inside the cell (the vertex's `a`, in whole units).
    offset: [i16; 2],
    /// Kinds of x, y and z.
    kinds: [u8; 3],
    /// The texture coordinate before the scroll: `(corner + a) * 0.00390625` per axis.
    uv: [f32; 2],
    /// The normal bytes `Tesselator.normal` makes of the face's direction.
    normal: [u8; 3],
    shade: u8,
}

/// The mesh of one variant: the vertices in the tesselator's layout and the colour runs.
pub struct Mesh {
    /// `count` vertices of 32 bytes.
    pub bytes: Vec<u8>,
    pub count: usize,
    /// (colour group, vertices) in the order of the vertices.
    pub runs: Vec<(u8, u32)>,
}

fn normal_bytes(x: f32, y: f32, z: f32) -> [u8; 3] {
    [(x * 127.0) as i8 as u8, (y * 127.0) as i8 as u8, (z * 127.0) as i8 as u8]
}

impl Mesh {
    /// The mesh of the variant: the underside and the top present or not.
    pub fn build(bottom: bool, top: bool) -> Mesh {
        let p = CELL as f32;
        let mut verts: Vec<Vert> = Vec::with_capacity(6000);
        for var28 in (-HALF + 1)..=HALF {
            for var29 in (-HALF + 1)..=HALF {
                let var30 = (var28 * CELL) as f32;
                let var31 = (var29 * CELL) as f32;
                // one vertex: offsets (whole units), kinds of x / y / z, the texture offsets `a` / `b` (f32: some are x + 0.5)
                let mut add = |ox: i32, oz: i32, kx: u8, ky: u8, kz: u8, ua: f32, vb: f32, normal: [u8; 3], shade: u8| {
                    verts.push(Vert {
                        corner: [var30, var31],
                        offset: [ox as i16, oz as i16],
                        kinds: [kx, ky, kz],
                        uv: [(var30 + ua) * UV_SCALE, (var31 + vb) * UV_SCALE],
                        normal,
                        shade,
                    });
                };
                let q = CELL;
                if bottom {
                    let n = normal_bytes(0.0, -1.0, 0.0);
                    add(0, q, AXIS_PLAIN, Y_PLAIN, AXIS_PLAIN, 0.0, p, n, SHADE_BOTTOM);
                    add(q, q, AXIS_PLAIN, Y_PLAIN, AXIS_PLAIN, p, p, n, SHADE_BOTTOM);
                    add(q, 0, AXIS_PLAIN, Y_PLAIN, AXIS_PLAIN, p, 0.0, n, SHADE_BOTTOM);
                    add(0, 0, AXIS_PLAIN, Y_PLAIN, AXIS_PLAIN, 0.0, 0.0, n, SHADE_BOTTOM);
                }
                if top {
                    let n = normal_bytes(0.0, 1.0, 0.0);
                    add(0, q, AXIS_PLAIN, Y_TOP_FACE, AXIS_PLAIN, 0.0, p, n, SHADE_TOP);
                    add(q, q, AXIS_PLAIN, Y_TOP_FACE, AXIS_PLAIN, p, p, n, SHADE_TOP);
                    add(q, 0, AXIS_PLAIN, Y_TOP_FACE, AXIS_PLAIN, p, 0.0, n, SHADE_TOP);
                    add(0, 0, AXIS_PLAIN, Y_TOP_FACE, AXIS_PLAIN, 0.0, 0.0, n, SHADE_TOP);
                }
                if var28 > -1 {
                    let n = normal_bytes(-1.0, 0.0, 0.0);
                    for a in 0..CELL {
                        let ua = a as f32 + 0.5;
                        add(a, q, AXIS_PLAIN, Y_PLAIN, AXIS_PLAIN, ua, p, n, SHADE_X);
                        add(a, q, AXIS_PLAIN, Y_TOP_EDGE, AXIS_PLAIN, ua, p, n, SHADE_X);
                        add(a, 0, AXIS_PLAIN, Y_TOP_EDGE, AXIS_PLAIN, ua, 0.0, n, SHADE_X);
                        add(a, 0, AXIS_PLAIN, Y_PLAIN, AXIS_PLAIN, ua, 0.0, n, SHADE_X);
                    }
                }
                if var28 <= 1 {
                    let n = normal_bytes(1.0, 0.0, 0.0);
                    for a in 0..CELL {
                        let ua = a as f32 + 0.5;
                        add(a, q, AXIS_FAR, Y_PLAIN, AXIS_PLAIN, ua, p, n, SHADE_X);
                        add(a, q, AXIS_FAR, Y_TOP_EDGE, AXIS_PLAIN, ua, p, n, SHADE_X);
                        add(a, 0, AXIS_FAR, Y_TOP_EDGE, AXIS_PLAIN, ua, 0.0, n, SHADE_X);
                        add(a, 0, AXIS_FAR, Y_PLAIN, AXIS_PLAIN, ua, 0.0, n, SHADE_X);
                    }
                }
                if var29 > -1 {
                    let n = normal_bytes(0.0, 0.0, -1.0);
                    for a in 0..CELL {
                        let vb = a as f32 + 0.5;
                        add(0, a, AXIS_PLAIN, Y_TOP_EDGE, AXIS_PLAIN, 0.0, vb, n, SHADE_Z);
                        add(q, a, AXIS_PLAIN, Y_TOP_EDGE, AXIS_PLAIN, p, vb, n, SHADE_Z);
                        add(q, a, AXIS_PLAIN, Y_PLAIN, AXIS_PLAIN, p, vb, n, SHADE_Z);
                        add(0, a, AXIS_PLAIN, Y_PLAIN, AXIS_PLAIN, 0.0, vb, n, SHADE_Z);
                    }
                }
                if var29 <= 1 {
                    let n = normal_bytes(0.0, 0.0, 1.0);
                    for a in 0..CELL {
                        let vb = a as f32 + 0.5;
                        add(0, a, AXIS_PLAIN, Y_TOP_EDGE, AXIS_FAR, 0.0, vb, n, SHADE_Z);
                        add(q, a, AXIS_PLAIN, Y_TOP_EDGE, AXIS_FAR, p, vb, n, SHADE_Z);
                        add(q, a, AXIS_PLAIN, Y_PLAIN, AXIS_FAR, p, vb, n, SHADE_Z);
                        add(0, a, AXIS_PLAIN, Y_PLAIN, AXIS_FAR, 0.0, vb, n, SHADE_Z);
                    }
                }
            }
        }
        let mut bytes = Vec::with_capacity(verts.len() * 32);
        let mut runs: Vec<(u8, u32)> = Vec::new();
        for v in &verts {
            // position slots: corner x, the kind code (y kind + 3 * x kind + 6 * z kind), corner z
            let code = f32::from(v.kinds[1]) + 3.0 * f32::from(v.kinds[0]) + 6.0 * f32::from(v.kinds[2]);
            for f in [v.corner[0], code, v.corner[1], v.uv[0], v.uv[1]] {
                bytes.extend_from_slice(&f.to_le_bytes());
            }
            // the colour slot stays empty: the colour comes from the second stream
            bytes.extend_from_slice(&[0, 0, 0, 0]);
            bytes.extend_from_slice(&v.normal);
            bytes.push(0);
            bytes.extend_from_slice(&v.offset[0].to_le_bytes());
            bytes.extend_from_slice(&v.offset[1].to_le_bytes());
            match runs.last_mut() {
                Some((s, n)) if *s == v.shade => *n += 1,
                _ => runs.push((v.shade, 1)),
            }
        }
        Mesh { count: verts.len(), bytes, runs }
    }

    /// The colour stream of a frame: `count` words, the colour of each vertex's group.
    pub fn colors_into(&self, colors: &[u32; SHADES], out: &mut [u32]) {
        let mut at = 0;
        for &(shade, n) in &self.runs {
            out[at..at + n as usize].fill(colors[shade as usize]);
            at += n as usize;
        }
    }
}

/// What a vertex stage does with the mesh's vertices, on the CPU: the 32 bytes the original's tesselator holds for each vertex of the batch
/// (position, texture coordinates and colour of the frame, the face's normal, no lightmap coordinate). Same operations, same order.
pub fn reference(mesh: &Mesh, p: &CloudParams) -> Vec<u8> {
    let mut out = Vec::with_capacity(mesh.bytes.len());
    let mut colors = vec![0u32; mesh.count];
    mesh.colors_into(&p.colors, &mut colors);
    let f = |b: &[u8], at: usize| f32::from_le_bytes(b[at..at + 4].try_into().unwrap());
    for (i, v) in mesh.bytes.as_chunks::<32>().0.iter().enumerate() {
        let code = f(v, 4) as u32;
        let (yk, xk, zk) = (code % 3, code / 3 % 2, code / 6);
        let off = |at: usize| i16::from_le_bytes([v[at], v[at + 1]]);
        let mut x = (f(v, 0) - p.scroll[0]) + f32::from(off(28));
        if xk == 1 {
            x = (x + 1.0) - EPS;
        }
        let mut z = (f(v, 8) - p.scroll[1]) + f32::from(off(30));
        if zk == 1 {
            z = (z + 1.0) - EPS;
        }
        let mut y = p.y + 0.0;
        if yk >= 1 {
            y = p.y + THICK;
        }
        if yk == 2 {
            y -= EPS;
        }
        for w in [x, y, z, f(v, 12) + p.uv[0], f(v, 16) + p.uv[1]] {
            out.extend_from_slice(&w.to_le_bytes());
        }
        out.extend_from_slice(&colors[i].to_le_bytes());
        out.extend_from_slice(&v[24..28]);
        out.extend_from_slice(&[0, 0, 0, 0]);
    }
    out
}

/// A mesh on the device.
pub struct GpuMesh {
    pub buffer: Buffer,
    pub count: usize,
    pub runs: Vec<(u8, u32)>,
}

/// The colour stream of the frame in progress, kept so the second pass of the clouds uses the first's.
#[derive(Default)]
pub struct CloudState {
    stream: Option<Stream>,
}

struct Stream {
    serial: u64,
    variant: usize,
    colors: [u32; SHADES],
    buffer: vk::Buffer,
    offset: u64,
}

impl Inner {
    /// One pass of the clouds (the draw `renderFancyClouds` makes of its batch): through the state as it is. A state the vertex stage does not do
    /// (lighting, texture generation, flat shading, a logic op, a display list being compiled) gets the vertices the tesselator would have written.
    pub fn cloud_draw(&mut self, p: &CloudParams) {
        let plain = self.comp.is_none()
            && !self.imm.active
            && !self.st.shade_flat
            && !self.st.cap(super::glenum::LIGHTING)
            && !self.st.texgen_on().iter().any(|&on| on)
            && !(self.st.cap(super::glenum::COLOR_LOGIC_OP) && self.st.logic_op != super::glenum::COPY);
        DRAWS.fetch_add(1, Ordering::Relaxed);
        if !plain || self.gpu.is_none() || self.frame.is_none() {
            self.cloud_fallback(p);
            return;
        }
        NATIVE.fetch_add(1, Ordering::Relaxed);
        if let Err(e) = self.cloud_native(p) {
            self.unsup.error("a cloud draw", &e);
        }
    }

    /// The batch as the original makes it, drawn as a tesselator batch.
    fn cloud_fallback(&mut self, p: &CloudParams) {
        let mesh = Mesh::build(p.bottom, p.top);
        let bytes = reference(&mesh, p);
        let words: Vec<u32> = bytes.as_chunks::<4>().0.iter().map(|w| u32::from_le_bytes(*w)).collect();
        let f = super::gui::TessFlags { textured: true, colored: true, has_brightness: false, has_normals: true };
        // SAFETY: `words` holds `mesh.count` vertices of eight words
        unsafe { self.tess_draw(super::glenum::QUADS, &words, mesh.count as i32, f) };
    }

    fn cloud_native(&mut self, p: &CloudParams) -> Result<(), VkError> {
        // (the model parts drawn so far, and the merged draws, come first)
        self.flush_entities();
        self.flush_merge();
        let variant = p.variant();
        let tag = self.tag;
        let Inner { st, gpu, frame, prof, cloud, .. } = self;
        let (Some(gpu), Some(frame)) = (gpu.as_mut(), frame.as_mut()) else { return Ok(()) };
        let dev = std::sync::Arc::clone(&gpu.device);
        // the mesh: made and uploaded at the first draw of the variant (copied in this frame's upload command buffer, before its draws)
        if gpu.cloud_meshes[variant].is_none() {
            let mesh = Mesh::build(p.bottom, p.top);
            let len = mesh.bytes.len() as u64;
            let sl = gpu.slots[frame.ctx.slot].staging.alloc(&dev, len, 16)?;
            if sl.ptr.is_null() {
                return Err(VkError::Alloc("the staging ring is not mapped".into()));
            }
            // SAFETY: the slice is `len` writable bytes
            unsafe { std::ptr::copy_nonoverlapping(mesh.bytes.as_ptr(), sl.ptr, mesh.bytes.len()) };
            let buffer = Buffer::new(&dev, "emulator cloud mesh", len, vk::BufferUsageFlags::VERTEX_BUFFER | vk::BufferUsageFlags::TRANSFER_DST, gpu_allocator::MemoryLocation::GpuOnly)?;
            super::gpu::Gpu::record_buffer_copy(&dev, frame.ctx.upload_cmd, sl.buffer, sl.offset, buffer.buffer, len);
            prof.totals_mut().mesh_uploads += 1;
            prof.totals_mut().uploaded_bytes += len;
            gpu.cloud_meshes[variant] = Some(GpuMesh { buffer, count: mesh.count, runs: mesh.runs });
        }
        let (count, mesh_buffer) = {
            let m = gpu.cloud_meshes[variant].as_ref().expect("made above");
            (m.count, m.buffer.buffer)
        };
        // the colour stream: written once per frame and set of colours
        let serial = frame.ctx.serial;
        let (cbuf, coff) = match cloud.stream.as_ref().filter(|s| s.serial == serial && s.variant == variant && s.colors == p.colors) {
            Some(s) => (s.buffer, s.offset),
            None => {
                let bytes = count as u64 * 4;
                let sl = gpu.slots[frame.ctx.slot].vertex.alloc(&dev, bytes, 4)?;
                if sl.ptr.is_null() {
                    return Err(VkError::Alloc("the vertex ring is not mapped".into()));
                }
                // SAFETY: the slice is `count` writable, 4-aligned words
                let out = unsafe { std::slice::from_raw_parts_mut(sl.ptr as *mut u32, count) };
                let runs = &gpu.cloud_meshes[variant].as_ref().expect("made above").runs;
                let mut at = 0;
                for &(shade, n) in runs {
                    out[at..at + n as usize].fill(p.colors[shade as usize]);
                    at += n as usize;
                }
                cloud.stream = Some(Stream { serial, variant, colors: p.colors, buffer: sl.buffer, offset: sl.offset });
                (sl.buffer, sl.offset)
            }
        };
        // the draw, with the state as `draw` would take it
        let inputs = VertexInputs { color: true, uv0: true, uv1: false, normal: true };
        let blend = super::pipeline::BlendKey::of(st);
        let mask = super::pipeline::write_mask_bits(&st.color_mask);
        let mut dynst = super::pipeline::DynState::derive(st, Prim::Quads);
        dynst.blend = blend;
        dynst.write_mask = mask;
        let mut push = Push::of(st, inputs);
        push.color = st.color;
        push.uv1 = st.texcoord[1];
        let push = p.push(push);
        let ub = super::draw::build_uniform(st);
        let mut tex = [0u32; 2];
        for (unit, t) in tex.iter_mut().enumerate() {
            *t = if st.tex2d[unit] { st.bound[unit] } else { 0 };
        }
        let key = PipelineKey::for_parts(frame.ctx.color_format, blend, mask, gpu.dyn_blend).cloud().with_samples(frame.samples());
        let prepared = super::rec::Prepared { prim: Prim::Quads, n: count, src: VertexSource::Mesh { buffer: mesh_buffer, first: 0 }, key, dynst, ub, push, tex, viewport: st.viewport };
        super::rec::draw_with_stream(gpu, frame, prof, tag, &prepared, (cbuf, coff))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_four_variants_have_the_faces_the_camera_height_decides() {
        // 64 cells; the sides: 5 of 8 cells have a -x face, 5 a +x face, and the same along z; 32 vertices each
        let sides = 4 * 5 * 8 * 32;
        for (bottom, top, caps) in [(false, false, 0), (true, false, 64 * 4), (false, true, 64 * 4), (true, true, 64 * 8)] {
            let m = Mesh::build(bottom, top);
            assert_eq!(m.count, sides + caps, "{bottom} {top}");
            assert_eq!(m.bytes.len(), m.count * 32);
            assert_eq!(m.runs.iter().map(|r| r.1 as usize).sum::<usize>(), m.count);
        }
    }

    #[test]
    fn the_variant_follows_the_camera_height_as_the_original_tests_it() {
        let at = |y: f32| CloudParams::new(y, [0.0; 2], [0.0; 2], [1.0; 3]);
        assert_eq!(at(0.0).variant(), 3);
        assert_eq!((at(-5.0).bottom, at(-5.0).top), (false, true));
        assert_eq!((at(-4.9).bottom, at(-4.9).top), (true, true));
        assert_eq!((at(-5.5).bottom, at(-5.5).top), (false, true));
        assert_eq!((at(5.0).bottom, at(5.0).top), (true, true));
        assert_eq!((at(5.5).bottom, at(5.5).top), (true, false));
        // (the tests are `> -5` and `<= 5`: the edges)
        assert_eq!((at(-5.0).bottom, at(5.0).top), (false, true));
    }

    #[test]
    fn the_colours_are_the_tesselators_bytes() {
        // color(r, g, b, 0.8F): (int)(v * 255.0F) per byte
        assert_eq!(pack_color(1.0, 0.5, 0.0, 0.8), 204 << 24 | 127 << 8 | 255);
        let p = CloudParams::new(0.0, [0.0; 2], [0.0; 2], [0.9, 0.8, 0.7]);
        assert_eq!(p.colors[SHADE_TOP as usize], pack_color(0.9, 0.8, 0.7, 0.8));
        assert_eq!(p.colors[SHADE_BOTTOM as usize], pack_color(0.9 * 0.7, 0.8 * 0.7, 0.7 * 0.7, 0.8));
    }
}
