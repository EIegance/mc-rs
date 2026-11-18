//! Recording: what a GL draw, clear, upload or read-back becomes in the frame's command buffers. `FrameState` is the frame in progress
//! (its context, whether a rendering scope is open, what is bound); `Inner`'s methods here are called by the GL commands in `calls.rs`.
//!
//! One rendering scope covers the frame. A texture upload to a texture the frame has already sampled ends it, copies, and the next draw
//! begins another scope with `LOAD` ops (GL's ordering: the earlier draws saw the old pixels); an upload to a texture not yet used goes to
//! the frame's `upload_cmd`, which runs before the draws. Between frames an upload is queued and flushed when the next frame begins.

use std::sync::Arc;

use ash::vk;
use gpu_allocator::MemoryLocation;

use super::draw::{build_uniform, build_uniform_with, quad_index_count, usable_vertices, Push, PUSH_SIZE, UB_SIZE};
use super::flat;
use super::glenum as g;
use super::gpu::{Dead, Gpu, QueuedCopy};
use super::lines::{self, LineParams};
use super::list::{DisplayList, DrawOp};
use super::matrix::Mat4;
use super::merge::{canonical_push, expand_into, joinable, Bound as MergeBound, Cur as MergeCur, MergeState, MAX_BATCH};
use super::pipeline::{write_mask_bits, write_mask_flags, blend_equation, BlendKey, DynState, PipelineKey, Prim};
use super::profile::Profile;
use super::ring::Buffer;
use super::state::{VertexInputs, FLAGS_NOT_IN_CLIP_SPACE, FLAG_SOLID, OFF_COLOR, VERTEX_STRIDE};
use super::texture::{convert_rows, Source};
use super::{Inner, PendingUpload};
use crate::device::Device;
use crate::error::VkError;
use crate::frame::FrameCtx;

/// What is bound on the command buffer right now (a new recording starts with nothing).
#[derive(Default)]
pub struct Bound {
    pub(crate) pipeline: vk::Pipeline,
    pub(crate) ubo: Option<(vk::DescriptorSet, u32)>,
    pub(crate) tex: [vk::DescriptorSet; 2],
    /// Set 3, the entity instances (N1).
    pub(crate) inst: vk::DescriptorSet,
    /// Set 4, the frame's bindless texture table (N1c, modern tier).
    pub(crate) bindless: vk::DescriptorSet,
    pub(crate) vbuf: vk::Buffer,
    pub(crate) ibuf: vk::Buffer,
    dynst: Option<DynState>,
    viewport: Option<([f32; 4], bool)>,
    scissor: bool,
    pub(crate) push: Option<[u8; PUSH_SIZE]>,
}

/// The multisampled targets a world scope draws into (F2): the scopes of the world resolve them into `FrameState.ctx`'s colour image.
#[derive(Clone, Copy, Debug)]
pub struct MsaaScope {
    pub samples: u8,
    pub color_view: vk::ImageView,
    pub depth_view: vk::ImageView,
    /// The world has begun a scope already (the next one keeps what the targets hold instead of clearing).
    pub started: bool,
}

/// The frame between `begin_frame` and `end_frame`.
pub struct FrameState {
    pub ctx: FrameCtx,
    /// A rendering scope is open on `ctx.cmd`.
    pub rendering: bool,
    /// The multisampled world (F2, `Inner::world_begin` .. `world_end`); None in every other case.
    pub msaa: Option<MsaaScope>,
    pub bound: Bound,
    /// The uniform block last written to the ring, and where.
    last_ub: Option<[u8; UB_SIZE]>,
    ub_loc: Option<(vk::Buffer, u32)>,
    /// The one written before it, and where (EP2: draws that alternate between two states, a mob's parts and its shadow, the parts and a
    /// name tag, bind the two blocks again instead of writing a copy each time).
    prev_ub: Option<([u8; UB_SIZE], (vk::Buffer, u32))>,
    /// The descriptor set of the last uniform ring chunk bound.
    ubo_set: Option<(vk::Buffer, vk::DescriptorSet)>,
    /// Render Scale (LOWEND-2): the world target is bound in place of the frame's (`ctx` is the target's; the frame's own is in here).
    pub world: Option<super::world_target::WorldScope>,
    /// IGPU-5: the texture uploads for `upload_cmd` (textures this frame has not sampled yet), recorded together by [`FrameState::flush_uploads`] at the end of the frame.
    pub(crate) upload_queue: Vec<QueuedCopy>,
    /// IGPU-2: the frame's targets have not been cleared yet: no scope is open until the first command needs one. A whole-target `glClear` of the colour
    /// and the depth then becomes the scope's `CLEAR` load ops (no `vkCmdClearAttachments`); any other first command opens it with the black / far clear the
    /// frame always began with.
    pub(crate) fresh: bool,
    /// A world scope (render scale / anti-aliasing targets) was begun in this frame: a second one must not make its targets again (the
    /// command buffer being recorded already uses the images and descriptor sets a wait for the device does not cover).
    pub world_used: bool,
}

impl FrameState {
    /// Records the queued texture uploads on the frame's `upload_cmd` with one barrier before them and one after (IGPU-5). Counts the uploads' barriers.
    pub(crate) fn flush_uploads(&mut self, device: &Device, prof: &mut Profile) {
        if self.upload_queue.is_empty() {
            return;
        }
        Gpu::record_copies(device, self.ctx.upload_cmd, &self.upload_queue);
        prof.totals_mut().upload_barriers += 2;
        self.upload_queue.clear();
    }
}

/// The binding steps every draw goes through (the plain draw and the entity batches), on the frame's command buffer.
impl FrameState {
    /// Binds the uniform block `ub`: a new slice of the ring when it differs from the last one written.
    pub(crate) fn bind_uniform(&mut self, gpu: &mut Gpu, prof: &mut Profile, ub: &[u8; UB_SIZE]) -> Result<(), VkError> {
        let dev = Arc::clone(&gpu.device);
        let slot = self.ctx.slot;
        if self.last_ub.as_ref() != Some(ub) || self.ub_loc.is_none() {
            if let (Some((prev, loc)), Some(last), Some(last_loc)) = (self.prev_ub.as_ref(), self.last_ub, self.ub_loc) {
                if prev == ub {
                    // (the block before the last one: still in the ring, where it was written this frame)
                    let loc = *loc;
                    self.prev_ub = Some((last, last_loc));
                    self.last_ub = Some(*ub);
                    self.ub_loc = Some(loc);
                    return self.bind_ub_loc(gpu, prof);
                }
            }
            let sl = gpu.slots[slot].uniform.alloc(&dev, gpu.ubo_stride, gpu.ubo_stride)?;
            if sl.ptr.is_null() {
                return Err(VkError::Alloc("the uniform ring is not mapped".into()));
            }
            // SAFETY: the slice is `ubo_stride >= UB_SIZE` writable bytes
            unsafe { std::ptr::copy_nonoverlapping(ub.as_ptr(), sl.ptr, UB_SIZE) };
            if let (Some(last), Some(last_loc)) = (self.last_ub, self.ub_loc) {
                self.prev_ub = Some((last, last_loc));
            }
            self.last_ub = Some(*ub);
            self.ub_loc = Some((sl.buffer, sl.offset as u32));
        }
        self.bind_ub_loc(gpu, prof)
    }

    /// Binds the uniform block at `ub_loc` (its chunk's set at its offset) unless it is bound.
    fn bind_ub_loc(&mut self, gpu: &mut Gpu, prof: &mut Profile) -> Result<(), VkError> {
        let cmd = self.ctx.cmd;
        if let Some((buffer, offset)) = self.ub_loc {
            let set = match self.ubo_set {
                Some((b, s)) if b == buffer => s,
                _ => {
                    let s = gpu.ubo_set(buffer)?;
                    self.ubo_set = Some((buffer, s));
                    s
                }
            };
            if self.bound.ubo != Some((set, offset)) {
                // SAFETY: `cmd` is recording inside a rendering scope; the set and layout are alive
                unsafe {
                    gpu.device.raw().cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, gpu.layout, 0, &[set], &[offset]);
                }
                self.bound.ubo = Some((set, offset));
                prof.totals_mut().uniform_binds += 1;
            }
        }
        Ok(())
    }

    /// Binds the images of texture unit 0 and the lightmap on unit 1 (the white texel where a unit is off: name 0).
    pub(crate) fn bind_textures(&mut self, gpu: &mut Gpu, prof: &mut Profile, tex: [u32; 2]) -> Result<(), VkError> {
        for (unit, &name) in tex.iter().enumerate() {
            self.bind_texture_unit(gpu, prof, unit, name)?;
        }
        Ok(())
    }

    /// Binds the image of texture `name` on unit `unit` (0 or 1).
    pub(crate) fn bind_texture_unit(&mut self, gpu: &mut Gpu, prof: &mut Profile, unit: usize, name: u32) -> Result<(), VkError> {
        let dev = Arc::clone(&gpu.device);
        let (serial, cmd) = (self.ctx.serial, self.ctx.cmd);
        let set = gpu.texture_set(name)?;
        if name != 0 {
            if let Some(t) = gpu.textures.get_mut(&name) {
                t.last_used = serial;
            }
        }
        if self.bound.tex[unit] != set {
            // SAFETY: `cmd` is recording inside a rendering scope; the set and layout are alive
            unsafe {
                dev.raw().cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, gpu.layout, 1 + unit as u32, &[set], &[]);
            }
            self.bound.tex[unit] = set;
            prof.totals_mut().texture_binds += 1;
        }
        Ok(())
    }

    /// Sets the push constants when they differ from what is set.
    pub(crate) fn bind_push(&mut self, gpu: &Gpu, mut pb: [u8; PUSH_SIZE]) {
        // (F2b: a draw into a multisampled target tells the fragment stage its sample count, bits 27..30 of the flag word)
        let samples = self.samples();
        if samples > 1 {
            let flags = u32::from_le_bytes([pb[48], pb[49], pb[50], pb[51]]) | (samples as u32) << super::state::FLAG_SAMPLES_SHIFT;
            pb[48..52].copy_from_slice(&flags.to_le_bytes());
        }
        if self.bound.push != Some(pb) {
            // SAFETY: `ctx.cmd` is recording and the layout has this range for both stages
            unsafe { gpu.device.raw().cmd_push_constants(self.ctx.cmd, gpu.layout, vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT, 0, &pb) };
            self.bound.push = Some(pb);
        }
    }
}

impl FrameState {
    pub fn new(ctx: FrameCtx) -> FrameState {
        FrameState { ctx, rendering: false, msaa: None, bound: Bound::default(), last_ub: None, ub_loc: None, prev_ub: None, ubo_set: None, world: None, world_used: false, upload_queue: Vec::new(), fresh: true }
    }

    /// The sample count of the attachments a draw goes into now: the multisampled world's, else 1.
    pub fn samples(&self) -> u8 {
        self.msaa.map_or(1, |m| m.samples)
    }

    /// Starts a rendering scope on the colour and depth targets: the first of the frame clears (colour black, depth 0 = far), the later
    /// ones keep what is there.
    ///
    /// In a multisampled world the scope draws into the multisampled targets (resolved into the world's colour image when it ends); the first
    /// scope of the world clears them, the later ones keep what they hold.
    pub fn begin_rendering(&mut self, device: &Device, load: bool) {
        // (the frame's first scope clears; see `fresh`)
        let load = load && !self.fresh;
        let load = match &mut self.msaa {
            Some(m) => {
                let l = load && m.started;
                m.started = true;
                l
            }
            None => load,
        };
        let op = if load { vk::AttachmentLoadOp::LOAD } else { vk::AttachmentLoadOp::CLEAR };
        self.begin_rendering_ops(device, op, op);
    }

    /// [`FrameState::begin_rendering`] with a load op for the colour and one for the depth.
    pub fn begin_rendering_ops(&mut self, device: &Device, color_op: vk::AttachmentLoadOp, depth_op: vk::AttachmentLoadOp) {
        self.begin_rendering_values(device, color_op, depth_op, [0.0, 0.0, 0.0, 1.0], 0.0);
    }

    /// The frame's first scope with the game's clear values as its load ops (IGPU-2): `color` as GL gave it, `depth` already reverse-Z.
    pub fn begin_rendering_cleared(&mut self, device: &Device, color: [f32; 4], depth: f32) {
        self.begin_rendering_values(device, vk::AttachmentLoadOp::CLEAR, vk::AttachmentLoadOp::CLEAR, color, depth);
    }

    /// [`FrameState::begin_rendering_ops`] with the values a `CLEAR` op clears to.
    fn begin_rendering_values(&mut self, device: &Device, color_op: vk::AttachmentLoadOp, depth_op: vk::AttachmentLoadOp, clear_color: [f32; 4], clear_depth: f32) {
        self.fresh = false;
        let (color_view, depth_view, resolve) = match self.msaa {
            Some(m) => (m.color_view, m.depth_view, true),
            None => (self.ctx.color_view, self.ctx.depth_view, false),
        };
        let mut color_att = vk::RenderingAttachmentInfo::default()
            .image_view(color_view)
            .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            .load_op(color_op)
            .store_op(vk::AttachmentStoreOp::STORE)
            .clear_value(vk::ClearValue { color: vk::ClearColorValue { float32: clear_color } });
        if resolve {
            color_att = color_att
                .resolve_mode(vk::ResolveModeFlags::AVERAGE)
                .resolve_image_view(self.ctx.color_view)
                .resolve_image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL);
        }
        let color = [color_att];
        let depth = vk::RenderingAttachmentInfo::default()
            .image_view(depth_view)
            .image_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
            .load_op(depth_op)
            // (kept: a scope that ends for a texture upload or a read-back continues with the depth it had)
            .store_op(vk::AttachmentStoreOp::STORE)
            .clear_value(vk::ClearValue { depth_stencil: vk::ClearDepthStencilValue { depth: clear_depth, stencil: 0 } });
        let info = vk::RenderingInfo::default()
            .render_area(vk::Rect2D { offset: vk::Offset2D { x: 0, y: 0 }, extent: self.ctx.extent })
            .layer_count(1)
            .color_attachments(&color)
            .depth_attachment(&depth);
        // SAFETY: `ctx.cmd` is recording outside a rendering scope; the views are the frame's targets
        unsafe { device.cmd_begin_rendering(self.ctx.cmd, &info) };
        self.rendering = true;
    }

    pub fn end_rendering(&mut self, device: &Device) {
        if self.fresh && !self.rendering {
            // (whoever ends the scope wants the frame as it is: the frame's clear is part of it)
            self.begin_rendering(device, false);
        }
        if self.rendering {
            // SAFETY: a scope is open on `ctx.cmd`
            unsafe { device.cmd_end_rendering(self.ctx.cmd) };
            self.rendering = false;
        }
    }

    /// The command buffer was begun again (after a read-back): nothing is bound any more.
    pub fn reset_bound(&mut self) {
        self.bound = Bound::default();
        self.last_ub = None;
        self.ub_loc = None;
        self.prev_ub = None;
    }

    /// Sets the viewport (GL's origin is bottom-left: the viewport is flipped with a negative height, which also keeps GL's winding) and
    /// the full-target scissor. `false` for an empty viewport (nothing can be drawn).
    pub(crate) fn apply_viewport(&mut self, device: &Device, vp: Option<[i32; 4]>, flat_depth: bool) -> bool {
        let ext = self.ctx.extent;
        // (Render Scale: the game's viewport is in the window's pixels; the world target has a share of them)
        let native = self.native_extent();
        let [x, y, w, h] = vp.unwrap_or([0, 0, native.width as i32, native.height as i32]);
        if w <= 0 || h <= 0 {
            return false;
        }
        let [x, y, w, h] = if self.world.is_some() { super::world_target::scale_viewport([x, y, w, h], self.percent()) } else { [x, y, w, h] };
        let v = [x as f32, ext.height as f32 - y as f32, w as f32, -(h as f32)];
        // SAFETY: `ctx.cmd` is recording; the pipelines have viewport and scissor dynamic
        unsafe {
            if self.bound.viewport != Some((v, flat_depth)) {
                // (SOD-22: the sky is drawn with depth range [0, 0], which under reverse-Z is the far plane, where the buffer was cleared)
                let max_depth = if flat_depth { 0.0 } else { 1.0 };
                device.raw().cmd_set_viewport(
                    self.ctx.cmd,
                    0,
                    &[vk::Viewport { x: v[0], y: v[1], width: v[2], height: v[3], min_depth: 0.0, max_depth }],
                );
                self.bound.viewport = Some((v, flat_depth));
            }
            if !self.bound.scissor {
                device.raw().cmd_set_scissor(self.ctx.cmd, 0, &[vk::Rect2D { offset: vk::Offset2D { x: 0, y: 0 }, extent: ext }]);
                self.bound.scissor = true;
            }
        }
        true
    }

    /// Sets the dynamic state that differs from what the command buffer holds.
    pub(crate) fn apply_dyn(&mut self, device: &Device, d: &DynState, dynamic_blend: bool) {
        let cmd = self.ctx.cmd;
        let old = self.bound.dynst;
        // SAFETY: `cmd` is recording and the bound pipeline has these states dynamic
        unsafe {
            if old.is_none_or(|o| o.cull != d.cull) {
                device.cmd_set_cull_mode(cmd, d.cull);
            }
            if old.is_none_or(|o| o.depth_test != d.depth_test) {
                device.cmd_set_depth_test_enable(cmd, d.depth_test);
            }
            if old.is_none_or(|o| o.depth_write != d.depth_write) {
                device.cmd_set_depth_write_enable(cmd, d.depth_write);
            }
            if old.is_none_or(|o| o.depth_op != d.depth_op) {
                device.cmd_set_depth_compare_op(cmd, d.depth_op);
            }
            if old.is_none_or(|o| o.topology != d.topology) {
                device.cmd_set_primitive_topology(cmd, d.topology);
            }
            if old.is_none_or(|o| o.bias != d.bias) {
                device.raw().cmd_set_depth_bias(cmd, d.bias[0], 0.0, d.bias[1]);
            }
            if dynamic_blend {
                if old.is_none_or(|o| o.blend.enabled != d.blend.enabled) {
                    device.cmd_set_color_blend_enable(cmd, d.blend.enabled);
                }
                // (the equation is set on the first draw even with blending off: the pipeline has it dynamic)
                if old.is_none_or(|o| o.blend != d.blend) {
                    device.cmd_set_color_blend_equation(cmd, blend_equation(&d.blend));
                }
                if old.is_none_or(|o| o.write_mask != d.write_mask) {
                    device.cmd_set_color_write_mask(cmd, write_mask_flags(d.write_mask));
                }
            }
        }
        self.bound.dynst = Some(*d);
    }
}

/// What a draw needs, besides the GL state.
pub struct DrawArgs<'a> {
    pub mode: u32,
    /// `count` vertices of 32 bytes (the tesselator's layout).
    pub vertices: &'a [u8],
    pub count: usize,
    pub inputs: VertexInputs,
    /// The colour and unit-1 coordinates the vertices do not carry.
    pub color: [f32; 4],
    pub uv1: [f32; 2],
}

/// Where the vertices of a draw are: client bytes (copied into the frame's ring) or a list's static mesh.
#[derive(Clone, Copy)]
pub enum VertexSource<'a> {
    Bytes(&'a [u8]),
    Mesh { buffer: vk::Buffer, first: u32 },
}

/// How a draw differs from "the GL state, as it is".
#[derive(Clone, Copy, Default)]
pub struct Extra {
    /// The vertices are already in clip space (the expanded lines): identity projection and modelview, no fog / lighting / texgen, no culling.
    pub clip_space: bool,
    /// A fixed blend function and colour write mask instead of the state's (the logic-op passes).
    pub blend: Option<(BlendKey, u8)>,
    /// Plain white fragments (the logic-op passes).
    pub solid: bool,
}

/// One draw before the state is turned into pipeline state.
#[derive(Clone, Copy)]
pub struct Emit<'a> {
    pub prim: Prim,
    pub src: VertexSource<'a>,
    pub n: usize,
    pub inputs: VertexInputs,
    pub color: [f32; 4],
    pub uv1: [f32; 2],
    pub extra: Extra,
}

/// A draw with everything resolved: pipeline key, dynamic state, uniform block, push constants, the textures to bind.
pub struct Prepared<'a> {
    pub prim: Prim,
    pub n: usize,
    pub src: VertexSource<'a>,
    pub key: PipelineKey,
    pub dynst: DynState,
    pub ub: [u8; UB_SIZE],
    pub push: Push,
    pub tex: [u32; 2],
    pub viewport: Option<[i32; 4]>,
}

/// Everything a draw does in Vulkan.
fn draw_inner(gpu: &mut Gpu, frame: &mut FrameState, prof: &mut Profile, tag: usize, p: &Prepared<'_>) -> Result<(), VkError> {
    draw_inner_with(gpu, frame, prof, tag, p, None)
}

/// A draw of the cached clouds (SOD-20): the mesh is `p.src`, the colours are the second vertex stream (a buffer and the byte offset in it).
pub(crate) fn draw_with_stream(gpu: &mut Gpu, frame: &mut FrameState, prof: &mut Profile, tag: usize, p: &Prepared<'_>, stream: (vk::Buffer, u64)) -> Result<(), VkError> {
    draw_inner_with(gpu, frame, prof, tag, p, Some(stream))
}

fn draw_inner_with(gpu: &mut Gpu, frame: &mut FrameState, prof: &mut Profile, tag: usize, p: &Prepared<'_>, stream: Option<(vk::Buffer, u64)>) -> Result<(), VkError> {
    let dev = Arc::clone(&gpu.device);
    let serial = frame.ctx.serial;
    let slot = frame.ctx.slot;
    let n = p.n;
    // the viewport first: an empty one draws nothing
    if !frame.apply_viewport(&dev, p.viewport, p.dynst.depth_flat) {
        return Ok(());
    }
    // vertices: into the ring, or the list's buffer
    let (vbuf, first_vertex) = match p.src {
        VertexSource::Bytes(bytes) => {
            let len = n * VERTEX_STRIDE;
            let vs = gpu.slots[slot].vertex.alloc(&dev, len as u64, VERTEX_STRIDE as u64)?;
            if vs.ptr.is_null() {
                return Err(VkError::Alloc("the vertex ring is not mapped".into()));
            }
            // SAFETY: the ring slice has `len` writable bytes and `bytes` at least that many (checked by the caller)
            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), vs.ptr, len) };
            (vs.buffer, (vs.offset / VERTEX_STRIDE as u64) as u32)
        }
        VertexSource::Mesh { buffer, first } => (buffer, first),
    };
    if p.prim == Prim::Quads {
        gpu.ensure_quads(n / 4, serial)?;
    }
    if !frame.rendering {
        frame.begin_rendering(&dev, true);
    }
    let cmd = frame.ctx.cmd;
    let raw = dev.raw();

    // pipeline
    let before = gpu.pipelines.created;
    let pipe = gpu.pipeline(&p.key)?;
    prof.totals_mut().pipelines_built += u64::from(gpu.pipelines.created - before);
    // SAFETY (all the commands below): `cmd` is recording inside a rendering scope and every object is alive until the frame is done
    if frame.bound.pipeline != pipe {
        unsafe { raw.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, pipe) };
        frame.bound.pipeline = pipe;
        prof.totals_mut().pipeline_binds += 1;
    }
    frame.apply_dyn(&dev, &p.dynst, gpu.dyn_blend);

    // uniform block: a new slice of the ring when the matrices or fog changed
    frame.bind_uniform(gpu, prof, &p.ub)?;

    // textures: unit 0 and the lightmap on unit 1 (the white texel where GL_TEXTURE_2D is off)
    frame.bind_textures(gpu, prof, p.tex)?;

    // push constants
    frame.bind_push(gpu, p.push.to_bytes());

    // the draw
    if frame.bound.vbuf != vbuf {
        unsafe { raw.cmd_bind_vertex_buffers(cmd, 0, &[vbuf], &[0]) };
        frame.bound.vbuf = vbuf;
    }
    if let Some((buffer, offset)) = stream {
        unsafe { raw.cmd_bind_vertex_buffers(cmd, 1, &[buffer], &[offset]) };
    }
    if p.prim == Prim::Quads {
        if frame.bound.ibuf != gpu.quad_ib.buffer {
            unsafe { raw.cmd_bind_index_buffer(cmd, gpu.quad_ib.buffer, 0, vk::IndexType::UINT32) };
            frame.bound.ibuf = gpu.quad_ib.buffer;
        }
        unsafe { raw.cmd_draw_indexed(cmd, quad_index_count(n), 1, 0, first_vertex as i32, 0) };
    } else {
        unsafe { raw.cmd_draw(cmd, n as u32, 1, first_vertex, 0) };
    }
    prof.draw(tag, n as u64);
    super::rt_stats::vkcmd(1);
    Ok(())
}

/// Records the batch of merged draws `m` holds (one triangle list) and empties it.
fn record_merged(gpu: &mut Gpu, frame: &mut FrameState, prof: &mut Profile, unsup: &mut super::Unsupported, m: &mut MergeState) {
    let Some(cur) = m.cur.take() else { return };
    let n = m.verts.len() / VERTEX_STRIDE;
    if n > 0 {
        let b = &cur.bound;
        let p = Prepared { prim: Prim::Triangles, n, src: VertexSource::Bytes(&m.verts), key: b.key, dynst: b.dynst, ub: b.ub, push: b.push, tex: b.tex, viewport: b.viewport };
        if let Err(err) = draw_inner(gpu, frame, prof, cur.tag, &p) {
            unsup.error("a merged draw", &err);
        }
    }
    m.verts.clear();
}

/// The part of a `glCopyTexSubImage2D` that lies inside both the framebuffer and the texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CopyRegion {
    /// The source's lower-left corner in GL's bottom-left origin.
    pub src: (i32, i32),
    pub size: (i32, i32),
    pub dst: (i32, i32),
}

/// Clips a copy of the framebuffer rectangle `(x, y, w, h)` to texel `(xoff, yoff)` of a texture: what is outside the framebuffer is not
/// written (GL leaves it undefined), and the texture has no room beyond its size. `None` when nothing is left.
pub fn copy_region(rect: (i32, i32, i32, i32), off: (i32, i32), fb: (i32, i32), tex: (i32, i32)) -> Option<CopyRegion> {
    let (x, y, w, h) = rect;
    if w <= 0 || h <= 0 {
        return None;
    }
    let (mut sx, mut sy, mut dx, mut dy) = (x, y, off.0, off.1);
    let (mut cw, mut ch) = (w, h);
    for (s, d, c, fb_size, tex_size) in [(&mut sx, &mut dx, &mut cw, fb.0, tex.0), (&mut sy, &mut dy, &mut ch, fb.1, tex.1)] {
        // before the framebuffer's or the texture's origin: skip what lies there
        let skip = (-*s).max(-*d).max(0);
        *s += skip;
        *d += skip;
        *c -= skip;
        // past the far edges
        *c = (*c).min(fb_size - *s).min(tex_size - *d);
    }
    (cw > 0 && ch > 0).then_some(CopyRegion { src: (sx, sy), size: (cw, ch), dst: (dx, dy) })
}

/// How an upload's pixels are given.
pub enum TexData<'a> {
    /// All zero (`glTexImage2D` with no data).
    Zero,
    /// `kind` pixels in client memory, rows `stride` bytes apart.
    Pixels { kind: Source, src: &'a [u8], stride: usize },
}

fn fill_rgba(dst: &mut [u8], w: usize, h: usize, data: &TexData<'_>) {
    match data {
        TexData::Zero => dst.fill(0),
        TexData::Pixels { kind, src, stride } => convert_rows(*kind, src, *stride, w, h, dst),
    }
}

impl Inner {
    /// A draw of `a.count` vertices in `a.mode` with the current state.
    pub(super) fn draw(&mut self, a: DrawArgs<'_>) {
        if lines::is_line_mode(a.mode) {
            self.draw_lines(&a);
            return;
        }
        let Some(prim) = Prim::of(a.mode) else {
            self.unsupported("a point primitive");
            return;
        };
        let n = usable_vertices(prim, a.count as i32).min(a.vertices.len() / VERTEX_STRIDE);
        if n == 0 {
            return;
        }
        let mut bytes = &a.vertices[..n * VERTEX_STRIDE];
        let mut fixed: Vec<u8>;
        if self.st.shade_flat {
            // `GL_FLAT`: a primitive takes the colour (and, for lighting, the normal) of its last vertex
            let (color, normal) = (a.inputs.color, a.inputs.normal && self.st.cap(g::LIGHTING));
            if flat::group_size(a.mode).is_some() {
                if (color || normal) && flat::varies(a.mode, bytes, n, color, normal) {
                    fixed = bytes.to_vec();
                    flat::apply(a.mode, &mut fixed, n, color, normal);
                    bytes = &fixed;
                }
            } else if (color || normal) && flat::chain_varies(bytes, n, color, normal) {
                self.unsupported("glShadeModel(GL_FLAT) on a strip or fan whose vertices differ");
            }
        }
        let first_color = (a.inputs.color && bytes.len() >= OFF_COLOR + 4).then(|| [bytes[OFF_COLOR], bytes[OFF_COLOR + 1], bytes[OFF_COLOR + 2], bytes[OFF_COLOR + 3]]);
        self.submit(prim, VertexSource::Bytes(bytes), n, a.inputs, a.color, a.uv1, first_color);
    }

    /// Lines: one screen-space quad per segment, drawn in clip space.
    fn draw_lines(&mut self, a: &DrawArgs<'_>) {
        let (ext, percent) = match &self.frame {
            Some(f) => (f.native_extent(), f.percent()),
            None => {
                self.unsup.dropped_without_frame += 1;
                return;
            }
        };
        let [_, _, vw, vh] = self.st.viewport.unwrap_or([0, 0, ext.width as i32, ext.height as i32]);
        if vw <= 0 || vh <= 0 {
            return;
        }
        let mvp = self.st.projection.top().mul(self.st.modelview.top());
        // (Render Scale: in the world target the viewport and the width are the share of the frame's, so a line keeps its width on the frame)
        let [_, _, vw, vh] = if percent < 100 { super::world_target::scale_viewport([0, 0, vw, vh], percent) } else { [0, 0, vw, vh] };
        let params = LineParams { mvp, viewport: (vw as f32, vh as f32), width: super::world_target::line_width(self.st.line_width * super::pixel_scale(), percent), flat: self.st.shade_flat };
        let (quads, n) = lines::expand(a.mode, a.vertices, a.count, &params);
        if n == 0 {
            return;
        }
        let e = Emit { prim: Prim::Quads, src: VertexSource::Bytes(&quads), n, inputs: a.inputs, color: a.color, uv1: a.uv1, extra: Extra { clip_space: true, ..Extra::default() } };
        self.emit(e);
    }

    /// Draws with the logic op applied (`GL_OR_REVERSE`, the text field's selection: as two plain-white passes, `src | ~dst` per channel being
    /// "set" for the channels where the colour is on and "invert" for the others), or as the state says.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn submit(&mut self, prim: Prim, src: VertexSource<'_>, n: usize, inputs: VertexInputs, color: [f32; 4], uv1: [f32; 2], first_color: Option<[u8; 4]>) {
        if self.st.cap(g::COLOR_LOGIC_OP) && self.st.logic_op != g::COPY {
            if self.st.logic_op == g::OR_REVERSE {
                let c = first_color.map_or(color, |b| b.map(|v| f32::from(v) / 255.0));
                let on = |v: f32| v.clamp(0.0, 1.0) >= 0.5;
                let set = u8::from(on(c[0])) | u8::from(on(c[1])) << 1 | u8::from(on(c[2])) << 2 | u8::from(on(c[3])) << 3;
                let mask = write_mask_bits(&self.st.color_mask);
                let invert = BlendKey { enabled: true, src: g::ONE_MINUS_DST_COLOR, dst: g::ZERO };
                let plain = BlendKey { enabled: false, src: 0, dst: 0 };
                for (blend, m) in [(invert, !set & mask & 0xF), (plain, set & mask)] {
                    if m != 0 {
                        self.emit(Emit { prim, src, n, inputs, color, uv1, extra: Extra { blend: Some((blend, m)), solid: true, ..Extra::default() } });
                    }
                }
                return;
            }
            self.unsupported("glLogicOp other than GL_OR_REVERSE and GL_COPY");
        }
        self.emit(Emit { prim, src, n, inputs, color, uv1, extra: Extra::default() });
    }

    /// Turns the state and `e` into a [`Prepared`] draw and records it (or, with draw merging on, joins it to the batch of draws under the
    /// same state: `merge`).
    fn emit(&mut self, e: Emit<'_>) {
        // (the model parts drawn so far come first)
        self.flush_entities();
        let tag = self.tag;
        let join = self.merge.draws && !e.extra.clip_space && e.extra.blend.is_none() && !e.extra.solid && joinable(e.prim, e.n);
        let epoch = self.epoch;
        let Inner { st, gpu, frame, prof, unsup, merge: mst, .. } = self;
        let (Some(gpu), Some(frame)) = (gpu.as_mut(), frame.as_mut()) else {
            unsup.dropped_without_frame += 1;
            return;
        };
        let (blend, mask) = e.extra.blend.unwrap_or_else(|| (BlendKey::of(st), write_mask_bits(&st.color_mask)));
        let mut dynst = DynState::derive(st, e.prim);
        dynst.blend = blend;
        dynst.write_mask = mask;
        let mut push = Push::of(st, e.inputs);
        push.color = e.color;
        push.uv1 = e.uv1;
        let ub = if e.extra.clip_space {
            dynst.cull = vk::CullModeFlags::NONE;
            push.flags &= !FLAGS_NOT_IN_CLIP_SPACE;
            let [_, _, t0, t1] = st.matrices();
            build_uniform_with(st, [Mat4::IDENTITY, Mat4::IDENTITY, t0, t1])
        } else {
            build_uniform(st)
        };
        let mut tex = [0u32; 2];
        if !e.extra.solid {
            for (unit, t) in tex.iter_mut().enumerate() {
                *t = if st.tex2d[unit] { st.bound[unit] } else { 0 };
            }
        } else {
            push.flags |= FLAG_SOLID;
        }
        let key = PipelineKey::for_parts(frame.ctx.color_format, blend, mask, gpu.dyn_blend).with_samples(frame.samples());
        if let (true, VertexSource::Bytes(bytes)) = (join, e.src) {
            dynst.topology = vk::PrimitiveTopology::TRIANGLE_LIST;
            let bound = MergeBound { key, dynst, ub, push, push_bytes: canonical_push(&push), tex, viewport: st.viewport };
            if !mst.cur.as_ref().is_some_and(|c| c.bound.same(&bound)) {
                record_merged(gpu, frame, prof, unsup, mst);
                mst.cur = Some(MergeCur { bound, tag, epoch, mv: *st.modelview.top(), color: e.color, uv1: e.uv1, inputs: e.inputs });
                prof.totals_mut().merge_batches += 1;
            } else if let Some(c) = mst.cur.as_mut() {
                (c.epoch, c.mv, c.color, c.uv1, c.inputs) = (epoch, *st.modelview.top(), e.color, e.uv1, e.inputs);
            }
            prof.totals_mut().merge_joined += 1;
            expand_into(e.prim, bytes, e.n, &mut mst.verts);
            if mst.verts.len() >= MAX_BATCH * VERTEX_STRIDE {
                record_merged(gpu, frame, prof, unsup, mst);
            }
            return;
        }
        // (the batch of merged draws comes first)
        record_merged(gpu, frame, prof, unsup, mst);
        let p = Prepared { prim: e.prim, n: e.n, src: e.src, key, dynst, ub, push, tex, viewport: st.viewport };
        if let Err(err) = draw_inner(gpu, frame, prof, tag, &p) {
            unsup.error("a draw", &err);
        }
    }

    /// Records the batch of merged draws in progress (`merge`). Called before the emulator records anything else.
    pub(crate) fn flush_merge(&mut self) {
        if self.merge.cur.is_none() {
            return;
        }
        let Inner { gpu, frame, prof, unsup, merge, .. } = self;
        match (gpu.as_mut(), frame.as_mut()) {
            (Some(gpu), Some(frame)) => record_merged(gpu, frame, prof, unsup, merge),
            _ => {
                merge.cur = None;
                merge.verts.clear();
            }
        }
    }

    /// Records whatever is waiting to be batched (the entity parts, the merged draws: at most one of the two is ever pending).
    pub(crate) fn flush_batches(&mut self) {
        self.flush_entities();
        self.flush_merge();
    }

    /// One recorded draw of a list: its vertices are in the list's static mesh (uploaded now if this is the first replay).
    pub(super) fn replay_draw(&mut self, list: &mut DisplayList, d: &DrawOp) {
        let Some(prim) = Prim::of(d.mode) else { return };
        let n = usable_vertices(prim, d.count as i32);
        if n == 0 {
            return;
        }
        if self.gpu.is_none() || self.frame.is_none() {
            self.unsup.dropped_without_frame += 1;
            return;
        }
        if list.mesh.is_none() {
            if let Err(e) = self.upload_mesh(list) {
                self.unsup.error("a display list upload", &e);
                return;
            }
        }
        let Some(mesh) = list.mesh.as_ref() else { return };
        if self.st.shade_flat && d.varies && (d.inputs.color || (d.inputs.normal && self.st.cap(g::LIGHTING))) && flat::group_size(d.mode).is_some() {
            self.unsupported("glShadeModel(GL_FLAT) on a display list whose vertices differ inside a primitive");
        }
        let color = d.color.unwrap_or(self.st.color);
        let uv1 = d.uv1.unwrap_or(self.st.texcoord[1]);
        self.submit(prim, VertexSource::Mesh { buffer: mesh.buffer, first: d.first }, n, d.inputs, color, uv1, None);
    }

    /// Makes the list's vertices a device-local buffer: staged in this frame's ring, copied in the frame's upload command buffer (which runs
    /// before the draws), and dropped from the CPU.
    fn upload_mesh(&mut self, list: &mut DisplayList) -> Result<(), VkError> {
        let Inner { gpu, frame, prof, .. } = self;
        let (Some(gpu), Some(frame)) = (gpu.as_mut(), frame.as_mut()) else { return Err(VkError::Missing("a frame")) };
        let dev = Arc::clone(&gpu.device);
        let bytes = list.data.len();
        if bytes == 0 {
            return Err(VkError::Missing("vertices to upload"));
        }
        let sl = gpu.slots[frame.ctx.slot].staging.alloc(&dev, bytes as u64, 16)?;
        if sl.ptr.is_null() {
            return Err(VkError::Alloc("the staging ring is not mapped".into()));
        }
        // SAFETY: the slice is `bytes` writable bytes
        unsafe { std::ptr::copy_nonoverlapping(list.data.as_ptr(), sl.ptr, bytes) };
        let buffer = Buffer::new(&dev, "emulator list mesh", bytes as u64, vk::BufferUsageFlags::VERTEX_BUFFER | vk::BufferUsageFlags::TRANSFER_DST, MemoryLocation::GpuOnly)?;
        Gpu::record_buffer_copy(&dev, frame.ctx.upload_cmd, sl.buffer, sl.offset, buffer.buffer, bytes as u64);
        list.mesh = Some(buffer);
        list.data = Vec::new();
        prof.totals_mut().mesh_uploads += 1;
        prof.totals_mut().uploaded_bytes += bytes as u64;
        super::rt_stats::upload(bytes as u64);
        Ok(())
    }

    /// `glCopyTexSubImage2D`: the frame so far into the texture `name`. The rendering scope ends for the blit (a flip: GL's rows start at the
    /// bottom) and the next draw begins another with `LOAD` ops.
    pub(super) fn copy_tex_sub_image(&mut self, name: u32, off: (i32, i32), rect: (i32, i32, i32, i32)) {
        self.flush_batches();
        let Inner { gpu, frame, prof, unsup, .. } = self;
        let (Some(gpu), Some(frame)) = (gpu.as_mut(), frame.as_mut()) else {
            unsup.dropped_without_frame += 1;
            return;
        };
        let Some(tex) = gpu.textures.get_mut(&name) else { return };
        if tex.image.is_none() {
            return;
        }
        // (the blit is recorded on `cmd`: a later upload to this texture in the frame must follow it there, not run first from the IGPU-5 queue)
        tex.mark_used(frame.ctx.serial);
        let Some(img) = tex.image.as_mut() else { return };
        let ext = frame.ctx.extent;
        let Some(r) = copy_region(rect, off, (ext.width as i32, ext.height as i32), (img.width as i32, img.height as i32)) else { return };
        let dev = Arc::clone(&gpu.device);
        if frame.rendering {
            super::rt_stats::scope_break();
        }
        frame.end_rendering(&dev);
        prof.totals_mut().pass_breaks += 1;
        Gpu::record_copy_from_frame(&dev, frame.ctx.cmd, frame.ctx.color_image, ext.height as i32, img, r);
    }

    /// `glClear`: the colour and depth of the whole target, in the middle of the frame (`vkCmdClearAttachments` inside the scope).
    pub(super) fn clear(&mut self, mask: u32) {
        self.flush_batches();
        use super::glenum as g;
        if mask & g::STENCIL_BUFFER_BIT != 0 {
            self.unsupported("glClear of the stencil buffer");
        }
        let mut color = mask & g::COLOR_BUFFER_BIT != 0;
        // (GL leaves the depth buffer alone when the depth mask is off)
        let depth = mask & g::DEPTH_BUFFER_BIT != 0 && self.st.depth_mask;
        if color && self.st.color_mask != [true; 4] {
            self.unsupported("glClear with a colour mask");
            color = false;
        }
        if !color && !depth {
            return;
        }
        let Inner { st, gpu, frame, unsup, .. } = self;
        let (Some(gpu), Some(frame)) = (gpu.as_mut(), frame.as_mut()) else {
            unsup.dropped_without_frame += 1;
            return;
        };
        let dev = Arc::clone(&gpu.device);
        if frame.fresh && !frame.rendering && color && depth && frame.msaa.is_none() && frame.world.is_none() {
            // IGPU-2: the frame's first command is a whole-target clear of both: its values are the scope's load ops (the same pixels, no second clear)
            frame.begin_rendering_cleared(&dev, st.clear_color, (1.0 - st.clear_depth).clamp(0.0, 1.0) as f32);
            return;
        }
        if !frame.rendering {
            frame.begin_rendering(&dev, true);
        }
        let mut atts = Vec::with_capacity(2);
        if color {
            atts.push(vk::ClearAttachment {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                color_attachment: 0,
                clear_value: vk::ClearValue { color: vk::ClearColorValue { float32: st.clear_color } },
            });
        }
        if depth {
            // reverse-Z: GL's far (1.0) is stored as 0
            let z = (1.0 - st.clear_depth).clamp(0.0, 1.0) as f32;
            atts.push(vk::ClearAttachment {
                aspect_mask: vk::ImageAspectFlags::DEPTH,
                color_attachment: 0,
                clear_value: vk::ClearValue { depth_stencil: vk::ClearDepthStencilValue { depth: z, stencil: 0 } },
            });
        }
        let rect = vk::ClearRect {
            rect: vk::Rect2D { offset: vk::Offset2D { x: 0, y: 0 }, extent: frame.ctx.extent },
            base_array_layer: 0,
            layer_count: 1,
        };
        // SAFETY: `ctx.cmd` is recording inside a rendering scope
        unsafe { dev.raw().cmd_clear_attachments(frame.ctx.cmd, &atts, &[rect]) };
    }

    /// Writes `w x h` pixels at (`x`, `y`) of texture `name`'s image (which exists). In a frame: staged and recorded (see the module docs);
    /// between frames: queued as RGBA until the next frame begins.
    pub(super) fn write_texture(&mut self, name: u32, rect: (u32, u32, u32, u32), data: TexData<'_>) {
        self.flush_batches();
        let (x, y, w, h) = rect;
        let bytes = w as usize * h as usize * 4;
        if bytes == 0 {
            return;
        }
        let Inner { gpu, frame, prof, unsup, pending, .. } = self;
        let Some(gpu) = gpu.as_mut() else { return };
        let Some(generation) = gpu.textures.get(&name).and_then(|t| t.image.as_ref()).map(|i| i.generation) else {
            return;
        };
        match frame.as_mut() {
            None => {
                let mut rgba = vec![0u8; bytes];
                fill_rgba(&mut rgba, w as usize, h as usize, &data);
                // a newer write of the same or a larger rectangle makes the older one pointless (animated textures are rewritten every tick)
                pending.retain(|p| !(p.name == name && p.generation == generation && p.covered_by(x, y, w, h)));
                pending.push(PendingUpload { name, generation, x, y, w, h, rgba });
            }
            Some(frame) => {
                let dev = Arc::clone(&gpu.device);
                let r = (|| -> Result<(), VkError> {
                    let sl = gpu.slots[frame.ctx.slot].staging.alloc(&dev, bytes as u64, 16)?;
                    if sl.ptr.is_null() {
                        return Err(VkError::Alloc("the staging ring is not mapped".into()));
                    }
                    // SAFETY: the slice is `bytes` writable bytes
                    fill_rgba(unsafe { std::slice::from_raw_parts_mut(sl.ptr, bytes) }, w as usize, h as usize, &data);
                    let Some(tex) = gpu.textures.get_mut(&name) else { return Ok(()) };
                    let used = tex.last_used == frame.ctx.serial;
                    let Some(img) = tex.image.as_mut() else { return Ok(()) };
                    if used {
                        // (a break only when a scope was open: the frame's next draw begins another)
                        if frame.rendering {
                            super::rt_stats::scope_break();
                        }
                        frame.end_rendering(&dev);
                        prof.totals_mut().pass_breaks += 1;
                        prof.totals_mut().upload_barriers += 2;
                        Gpu::record_copy(&dev, frame.ctx.cmd, img, rect, sl.buffer, sl.offset);
                    } else {
                        // (IGPU-5: batched with the frame's other uploads, one barrier pair for all)
                        frame.upload_queue.push(Gpu::queue_copy(img, rect, sl.buffer, sl.offset));
                    }
                    prof.totals_mut().uploads += 1;
                    prof.totals_mut().uploaded_bytes += bytes as u64;
                    super::rt_stats::upload(bytes as u64);
                    Ok(())
                })();
                if let Err(e) = r {
                    unsup.error("a texture upload", &e);
                }
            }
        }
    }

    /// The uploads queued between frames go to the new frame's `upload_cmd`, in order.
    pub(super) fn flush_pending(&mut self) {
        self.flush_batches();
        let Inner { gpu, frame, prof, unsup, pending, .. } = self;
        let (Some(gpu), Some(frame)) = (gpu.as_mut(), frame.as_mut()) else { return };
        if pending.is_empty() {
            return;
        }
        let dev = Arc::clone(&gpu.device);
        for p in pending.drain(..) {
            let r = (|| -> Result<(), VkError> {
                let Some(tex) = gpu.textures.get(&p.name) else { return Ok(()) };
                if tex.image.as_ref().map(|i| i.generation) != Some(p.generation) {
                    return Ok(());
                }
                let sl = gpu.slots[frame.ctx.slot].staging.alloc(&dev, p.rgba.len() as u64, 16)?;
                if sl.ptr.is_null() {
                    return Err(VkError::Alloc("the staging ring is not mapped".into()));
                }
                // SAFETY: the slice is `rgba.len()` writable bytes
                unsafe { std::ptr::copy_nonoverlapping(p.rgba.as_ptr(), sl.ptr, p.rgba.len()) };
                let Some(img) = gpu.textures.get_mut(&p.name).and_then(|t| t.image.as_mut()) else { return Ok(()) };
                frame.upload_queue.push(Gpu::queue_copy(img, (p.x, p.y, p.w, p.h), sl.buffer, sl.offset));
                prof.totals_mut().uploads += 1;
                prof.totals_mut().uploaded_bytes += p.rgba.len() as u64;
                super::rt_stats::upload(p.rgba.len() as u64);
                Ok(())
            })();
            if let Err(e) = r {
                unsup.error("a queued texture upload", &e);
            }
        }
    }

    /// A texture's image is replaced or the texture is deleted: the old image and its descriptor sets go once the frames that may use them are done.
    pub(super) fn retire_image(&mut self, name: u32, delete: bool) {
        self.flush_batches();
        let serial = self.last_serial;
        self.pending.retain(|p| p.name != name);
        let Some(gpu) = self.gpu.as_mut() else { return };
        let Some(tex) = gpu.textures.get_mut(&name) else { return };
        let sets: Vec<vk::DescriptorSet> = tex.sets.drain(..).map(|(_, s)| s).collect();
        let old = tex.image.take();
        // (sampled by a draw this frame: that draw is recorded, so the image must still get its queued copies)
        let used = self.frame.as_ref().is_some_and(|f| tex.last_used == f.ctx.serial);
        tex.last_used = 0;
        if delete {
            gpu.textures.remove(&name);
        }
        if !sets.is_empty() {
            gpu.retire(serial, Dead::Sets(sets));
        }
        if let Some(i) = old {
            // (IGPU-5: the copies this frame queued for the image are pointless now, unless a draw of this frame already samples it:
            // the frame's upload command runs before its draws, and dropping them left that draw an image that was never written)
            if let (false, Some(f)) = (used, self.frame.as_mut()) {
                f.upload_queue.retain(|q| q.image != i.target.image);
            }
            gpu.retire(serial, Dead::Target(i.target));
        }
    }

    /// `glReadPixels` of the frame so far (RGB or RGBA bytes, rows bottom-up as GL). The rendering scope ends, the frame is submitted and
    /// waited for, and the frame resumes with `LOAD` ops.
    pub(super) fn read_pixels(&mut self, rect: (i32, i32, i32, i32), bytes_per_pixel: usize, out: &mut [u8], row_bytes: usize) {
        self.flush_batches();
        // (E2: this submits the frame so far)
        self.pose_dispatch();
        let (x, y, w, h) = rect;
        let Inner { gpu, frame, renderer, unsup, prof, .. } = self;
        let (Some(gpu), Some(frame)) = (gpu.as_mut(), frame.as_mut()) else {
            unsup.warn_once("glReadPixels outside a frame; the buffer is left as it was");
            return;
        };
        let Some(renderer) = renderer.upgrade() else {
            unsup.warn_once("glReadPixels: the renderer is gone");
            return;
        };
        let dev = Arc::clone(&gpu.device);
        if frame.rendering {
            super::rt_stats::scope_break();
        }
        frame.end_rendering(&dev);
        // (the queued uploads are part of what is submitted)
        frame.flush_uploads(&dev, prof);
        let image = match renderer.lock() {
            Ok(mut r) => r.read_frame(),
            Err(_) => Err(VkError::Missing("the renderer lock")),
        };
        // (the command buffer was begun again: nothing is bound on it)
        frame.reset_bound();
        let image = match image {
            Ok(i) => i,
            Err(e) => {
                unsup.warn_once(&format!("glReadPixels: {e}; the buffer is left as it was"));
                return;
            }
        };
        let tight = w as usize * bytes_per_pixel;
        if row_bytes == tight {
            crate::present::gl_rows(&image.rgba, image.width, image.height, (x, y, w, h), bytes_per_pixel, out);
        } else {
            for r in 0..h {
                let dst = &mut out[r as usize * row_bytes..r as usize * row_bytes + tight];
                crate::present::gl_rows(&image.rgba, image.width, image.height, (x, y + r, w, 1), bytes_per_pixel, dst);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_inside_both_is_whole() {
        let r = copy_region((0, 0, 256, 256), (0, 0), (854, 480), (256, 256)).unwrap();
        assert_eq!(r, CopyRegion { src: (0, 0), size: (256, 256), dst: (0, 0) });
        let r = copy_region((10, 20, 4, 5), (1, 2), (100, 100), (16, 16)).unwrap();
        assert_eq!(r, CopyRegion { src: (10, 20), size: (4, 5), dst: (1, 2) });
    }

    #[test]
    fn what_hangs_over_the_framebuffer_is_cut_and_the_destination_moves_with_it() {
        // the left 3 columns and the bottom 2 rows are outside: the copy starts 3 / 2 texels further into the texture
        let r = copy_region((-3, -2, 10, 10), (0, 0), (100, 100), (64, 64)).unwrap();
        assert_eq!(r, CopyRegion { src: (0, 0), size: (7, 8), dst: (3, 2) });
        // past the right / top edge
        let r = copy_region((95, 98, 10, 10), (0, 0), (100, 100), (64, 64)).unwrap();
        assert_eq!(r, CopyRegion { src: (95, 98), size: (5, 2), dst: (0, 0) });
    }

    #[test]
    fn what_does_not_fit_the_texture_is_cut_and_a_negative_offset_skips_source_texels() {
        let r = copy_region((0, 0, 16, 16), (12, 10), (100, 100), (16, 16)).unwrap();
        assert_eq!(r, CopyRegion { src: (0, 0), size: (4, 6), dst: (12, 10) });
        let r = copy_region((5, 5, 8, 8), (-2, -3), (100, 100), (16, 16)).unwrap();
        assert_eq!(r, CopyRegion { src: (7, 8), size: (6, 5), dst: (0, 0) });
    }

    #[test]
    fn an_empty_or_fully_outside_copy_is_nothing() {
        assert_eq!(copy_region((0, 0, 0, 5), (0, 0), (10, 10), (10, 10)), None);
        assert_eq!(copy_region((0, 0, 5, -1), (0, 0), (10, 10), (10, 10)), None);
        assert_eq!(copy_region((20, 0, 5, 5), (0, 0), (10, 10), (10, 10)), None);
        assert_eq!(copy_region((0, 0, 5, 5), (10, 0), (10, 10), (10, 10)), None);
        assert_eq!(copy_region((-9, 0, 5, 5), (0, 0), (10, 10), (10, 10)), None);
    }
}
