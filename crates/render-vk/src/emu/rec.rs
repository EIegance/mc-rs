//! Recording: what a GL draw, clear, upload or read-back becomes in the frame's command buffers. `FrameState` is the frame in progress
//! (its context, whether a rendering scope is open, what is bound); `Inner`'s methods here are called by the GL commands in `calls.rs`.
//!
//! One rendering scope covers the frame. A texture upload to a texture the frame has already sampled ends it, copies, and the next draw
//! begins another scope with `LOAD` ops (GL's ordering: the earlier draws saw the old pixels); an upload to a texture not yet used goes to
//! the frame's `upload_cmd`, which runs before the draws. Between frames an upload is queued and flushed when the next frame begins.

use std::sync::Arc;

use ash::vk;

use super::draw::{build_uniform, quad_index_count, usable_vertices, Push, PUSH_SIZE, UB_SIZE};
use super::gpu::{Dead, Gpu};
use super::pipeline::{blend_equation, write_mask_flags, DynState, PipelineKey, Prim};
use super::profile::Profile;
use super::state::{GlState, VertexInputs, VERTEX_STRIDE};
use super::texture::{convert_rows, Source};
use super::{Inner, PendingUpload};
use crate::device::Device;
use crate::error::VkError;
use crate::frame::FrameCtx;

/// What is bound on the command buffer right now (a new recording starts with nothing).
#[derive(Default)]
pub struct Bound {
    pipeline: vk::Pipeline,
    ubo: Option<(vk::DescriptorSet, u32)>,
    tex: [vk::DescriptorSet; 2],
    vbuf: vk::Buffer,
    ibuf: vk::Buffer,
    dynst: Option<DynState>,
    viewport: Option<[f32; 4]>,
    scissor: bool,
    push: Option<[u8; PUSH_SIZE]>,
}

/// The frame between `begin_frame` and `end_frame`.
pub struct FrameState {
    pub ctx: FrameCtx,
    /// A rendering scope is open on `ctx.cmd`.
    pub rendering: bool,
    pub bound: Bound,
    /// The uniform block last written to the ring, and where.
    last_ub: Option<[u8; UB_SIZE]>,
    ub_loc: Option<(vk::Buffer, u32)>,
}

impl FrameState {
    pub fn new(ctx: FrameCtx) -> FrameState {
        FrameState { ctx, rendering: false, bound: Bound::default(), last_ub: None, ub_loc: None }
    }

    /// Starts a rendering scope on the colour and depth targets: the first of the frame clears (colour black, depth 0 = far), the later
    /// ones keep what is there.
    pub fn begin_rendering(&mut self, device: &Device, load: bool) {
        let op = if load { vk::AttachmentLoadOp::LOAD } else { vk::AttachmentLoadOp::CLEAR };
        let color = [vk::RenderingAttachmentInfo::default()
            .image_view(self.ctx.color_view)
            .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            .load_op(op)
            .store_op(vk::AttachmentStoreOp::STORE)
            .clear_value(vk::ClearValue { color: vk::ClearColorValue { float32: [0.0, 0.0, 0.0, 1.0] } })];
        let depth = vk::RenderingAttachmentInfo::default()
            .image_view(self.ctx.depth_view)
            .image_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
            .load_op(op)
            // (kept: a scope that ends for a texture upload or a read-back continues with the depth it had)
            .store_op(vk::AttachmentStoreOp::STORE)
            .clear_value(vk::ClearValue { depth_stencil: vk::ClearDepthStencilValue { depth: 0.0, stencil: 0 } });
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
    }

    /// Sets the viewport (GL's origin is bottom-left: the viewport is flipped with a negative height, which also keeps GL's winding) and
    /// the full-target scissor. `false` for an empty viewport (nothing can be drawn).
    fn apply_viewport(&mut self, device: &Device, vp: Option<[i32; 4]>) -> bool {
        let ext = self.ctx.extent;
        let [x, y, w, h] = vp.unwrap_or([0, 0, ext.width as i32, ext.height as i32]);
        if w <= 0 || h <= 0 {
            return false;
        }
        let v = [x as f32, ext.height as f32 - y as f32, w as f32, -(h as f32)];
        // SAFETY: `ctx.cmd` is recording; the pipelines have viewport and scissor dynamic
        unsafe {
            if self.bound.viewport != Some(v) {
                device.raw().cmd_set_viewport(
                    self.ctx.cmd,
                    0,
                    &[vk::Viewport { x: v[0], y: v[1], width: v[2], height: v[3], min_depth: 0.0, max_depth: 1.0 }],
                );
                self.bound.viewport = Some(v);
            }
            if !self.bound.scissor {
                device.raw().cmd_set_scissor(self.ctx.cmd, 0, &[vk::Rect2D { offset: vk::Offset2D { x: 0, y: 0 }, extent: ext }]);
                self.bound.scissor = true;
            }
        }
        true
    }

    /// Sets the dynamic state that differs from what the command buffer holds.
    fn apply_dyn(&mut self, device: &Device, d: &DynState, dynamic_blend: bool) {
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

/// Everything a draw does in Vulkan.
#[allow(clippy::too_many_arguments)]
fn draw_inner(
    st: &GlState,
    gpu: &mut Gpu,
    frame: &mut FrameState,
    prof: &mut Profile,
    tag: usize,
    prim: Prim,
    a: &DrawArgs<'_>,
    n: usize,
) -> Result<(), VkError> {
    let dev = Arc::clone(&gpu.device);
    let serial = frame.ctx.serial;
    let slot = frame.ctx.slot;
    // the viewport first: an empty one draws nothing
    if !frame.apply_viewport(&dev, st.viewport) {
        return Ok(());
    }
    // vertices into the ring
    let bytes = n * VERTEX_STRIDE;
    let vs = gpu.slots[slot].vertex.alloc(&dev, bytes as u64, VERTEX_STRIDE as u64)?;
    if vs.ptr.is_null() {
        return Err(VkError::Alloc("the vertex ring is not mapped".into()));
    }
    // SAFETY: the ring slice has `bytes` writable bytes and `a.vertices` at least that many (checked by the caller)
    unsafe { std::ptr::copy_nonoverlapping(a.vertices.as_ptr(), vs.ptr, bytes) };
    if prim == Prim::Quads {
        gpu.ensure_quads(n / 4, serial)?;
    }
    if !frame.rendering {
        frame.begin_rendering(&dev, true);
    }
    let cmd = frame.ctx.cmd;
    let raw = dev.raw();

    // pipeline
    let key = PipelineKey::derive(st, frame.ctx.color_format, gpu.dyn_blend);
    let before = gpu.pipelines.created;
    let pipe = gpu.pipeline(&key)?;
    prof.totals_mut().pipelines_built += u64::from(gpu.pipelines.created - before);
    // SAFETY (all the commands below): `cmd` is recording inside a rendering scope and every object is alive until the frame is done
    if frame.bound.pipeline != pipe {
        unsafe { raw.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, pipe) };
        frame.bound.pipeline = pipe;
        prof.totals_mut().pipeline_binds += 1;
    }
    frame.apply_dyn(&dev, &DynState::derive(st, prim), gpu.dyn_blend);

    // uniform block: a new slice of the ring when the matrices or fog changed
    let ub = build_uniform(st);
    if frame.last_ub.as_ref() != Some(&ub) || frame.ub_loc.is_none() {
        let sl = gpu.slots[slot].uniform.alloc(&dev, gpu.ubo_stride, gpu.ubo_stride)?;
        if sl.ptr.is_null() {
            return Err(VkError::Alloc("the uniform ring is not mapped".into()));
        }
        // SAFETY: the slice is `ubo_stride >= UB_SIZE` writable bytes
        unsafe { std::ptr::copy_nonoverlapping(ub.as_ptr(), sl.ptr, UB_SIZE) };
        frame.last_ub = Some(ub);
        frame.ub_loc = Some((sl.buffer, sl.offset as u32));
    }
    if let Some((buffer, offset)) = frame.ub_loc {
        let set = gpu.ubo_set(buffer)?;
        if frame.bound.ubo != Some((set, offset)) {
            unsafe {
                raw.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, gpu.layout, 0, &[set], &[offset]);
            }
            frame.bound.ubo = Some((set, offset));
            prof.totals_mut().uniform_binds += 1;
        }
    }

    // textures: unit 0 and the lightmap on unit 1 (the white texel where GL_TEXTURE_2D is off)
    for unit in 0..2 {
        let name = if st.tex2d[unit] { st.bound[unit] } else { 0 };
        let set = gpu.texture_set(name)?;
        if name != 0 {
            if let Some(t) = gpu.textures.get_mut(&name) {
                t.last_used = serial;
            }
        }
        if frame.bound.tex[unit] != set {
            unsafe {
                raw.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, gpu.layout, 1 + unit as u32, &[set], &[]);
            }
            frame.bound.tex[unit] = set;
            prof.totals_mut().texture_binds += 1;
        }
    }

    // push constants
    let mut push = Push::of(st, a.inputs);
    push.color = a.color;
    push.uv1 = a.uv1;
    let pb = push.to_bytes();
    if frame.bound.push != Some(pb) {
        unsafe { raw.cmd_push_constants(cmd, gpu.layout, vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT, 0, &pb) };
        frame.bound.push = Some(pb);
    }

    // the draw
    if frame.bound.vbuf != vs.buffer {
        unsafe { raw.cmd_bind_vertex_buffers(cmd, 0, &[vs.buffer], &[0]) };
        frame.bound.vbuf = vs.buffer;
    }
    let first_vertex = (vs.offset / VERTEX_STRIDE as u64) as u32;
    if prim == Prim::Quads {
        if frame.bound.ibuf != gpu.quad_ib.buffer {
            unsafe { raw.cmd_bind_index_buffer(cmd, gpu.quad_ib.buffer, 0, vk::IndexType::UINT32) };
            frame.bound.ibuf = gpu.quad_ib.buffer;
        }
        unsafe { raw.cmd_draw_indexed(cmd, quad_index_count(n), 1, 0, first_vertex as i32, 0) };
    } else {
        unsafe { raw.cmd_draw(cmd, n as u32, 1, first_vertex, 0) };
    }
    prof.draw(tag, n as u64);
    Ok(())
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
        let Some(prim) = Prim::of(a.mode) else {
            self.unsupported("a line or point primitive");
            return;
        };
        let n = usable_vertices(prim, a.count as i32).min(a.vertices.len() / VERTEX_STRIDE);
        if n == 0 {
            return;
        }
        let tag = self.tag;
        let Inner { st, gpu, frame, prof, unsup, .. } = self;
        let (Some(gpu), Some(frame)) = (gpu.as_mut(), frame.as_mut()) else {
            unsup.dropped_without_frame += 1;
            return;
        };
        if let Err(e) = draw_inner(st, gpu, frame, prof, tag, prim, &a, n) {
            unsup.error("a draw", &e);
        }
    }

    /// `glClear`: the colour and depth of the whole target, in the middle of the frame (`vkCmdClearAttachments` inside the scope).
    pub(super) fn clear(&mut self, mask: u32) {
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
                    let cmd = if used {
                        frame.end_rendering(&dev);
                        prof.totals_mut().pass_breaks += 1;
                        frame.ctx.cmd
                    } else {
                        frame.ctx.upload_cmd
                    };
                    Gpu::record_copy(&dev, cmd, img, rect, sl.buffer, sl.offset);
                    prof.totals_mut().uploads += 1;
                    prof.totals_mut().uploaded_bytes += bytes as u64;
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
                Gpu::record_copy(&dev, frame.ctx.upload_cmd, img, (p.x, p.y, p.w, p.h), sl.buffer, sl.offset);
                prof.totals_mut().uploads += 1;
                prof.totals_mut().uploaded_bytes += p.rgba.len() as u64;
                Ok(())
            })();
            if let Err(e) = r {
                unsup.error("a queued texture upload", &e);
            }
        }
    }

    /// A texture's image is replaced or the texture is deleted: the old image and its descriptor sets go once the frames that may use them are done.
    pub(super) fn retire_image(&mut self, name: u32, delete: bool) {
        let serial = self.last_serial;
        self.pending.retain(|p| p.name != name);
        let Some(gpu) = self.gpu.as_mut() else { return };
        let Some(tex) = gpu.textures.get_mut(&name) else { return };
        let sets: Vec<vk::DescriptorSet> = tex.sets.drain(..).map(|(_, s)| s).collect();
        let old = tex.image.take();
        tex.last_used = 0;
        if delete {
            gpu.textures.remove(&name);
        }
        if !sets.is_empty() {
            gpu.retire(serial, Dead::Sets(sets));
        }
        if let Some(i) = old {
            gpu.retire(serial, Dead::Target(i.target));
        }
    }

    /// `glReadPixels` of the frame so far (RGB or RGBA bytes, rows bottom-up as GL). The rendering scope ends, the frame is submitted and
    /// waited for, and the frame resumes with `LOAD` ops.
    pub(super) fn read_pixels(&mut self, rect: (i32, i32, i32, i32), bytes_per_pixel: usize, out: &mut [u8], row_bytes: usize) {
        let (x, y, w, h) = rect;
        let Inner { gpu, frame, renderer, unsup, .. } = self;
        let (Some(gpu), Some(frame)) = (gpu.as_mut(), frame.as_mut()) else {
            unsup.warn_once("glReadPixels outside a frame; the buffer is left as it was");
            return;
        };
        let Some(renderer) = renderer.upgrade() else {
            unsup.warn_once("glReadPixels: the renderer is gone");
            return;
        };
        let dev = Arc::clone(&gpu.device);
        frame.end_rendering(&dev);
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
