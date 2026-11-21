//! The studio's frame client (ST-VK): the renderer brackets the frame, this records it. Per frame the UI thread has handed over a [`FrameWork`]; the host
//!
//! 1. stages the UI's texture changes and every view's queued uploads into the frame's upload buffer,
//! 2. renders each requested 3D view into its own images (culling, scene pass, x-ray, finishing pass),
//! 3. paints the UI into the frame's colour target, where the views appear as textured quads.
//!
//! The views' images are reused every frame; the layout transitions at their start carry the execution dependency on the earlier frame's reads.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use ash::vk;

use super::pipes::{Pipes, DEPTH_FORMAT, VIEW_FORMAT};
use super::scene::Scene;
use super::ui::UiPainter;
use super::util::{self, Image, Stage};
use super::{FrameWork, HostStats, ViewportReq};
use crate::device::Device;
use crate::error::VkError;
use crate::frame::{FrameClient, FrameCtx};

/// Bytes of staging per frame slot.
pub const STAGING_BYTES: u64 = 32 << 20;
/// Frames a view's images are kept without being drawn.
const VIEW_IDLE_FRAMES: u64 = 120;

struct ViewTargets {
    size: [u32; 2],
    color: Image,
    depth: Image,
    fin: Image,
    post_set: vk::DescriptorSet,
    last_used: u64,
}

struct Inner {
    device: Arc<Device>,
    pipes: Arc<Pipes>,
    ui: UiPainter,
    fif: usize,
    stages: Vec<Stage>,
    scenes: HashMap<u64, Scene>,
    targets: HashMap<u64, ViewTargets>,
    graveyard: Vec<(u64, ViewTargets)>,
    post_pool: vk::DescriptorPool,
    work: Option<FrameWork>,
    error: Option<String>,
    stats: HostStats,
}

pub struct StudioGpu {
    inner: Mutex<Option<Inner>>,
}

impl StudioGpu {
    pub fn new(device: &Arc<Device>, frames_in_flight: usize) -> Result<Arc<StudioGpu>, VkError> {
        let fif = frames_in_flight.max(1);
        let pipes = Arc::new(Pipes::new(device)?);
        let ui = UiPainter::new(device, fif)?;
        let mut stages = Vec::new();
        for _ in 0..fif {
            stages.push(Stage::new(device, STAGING_BYTES)?);
        }
        let post_pool = util::pool(device, 64, &[(vk::DescriptorType::SAMPLED_IMAGE, 128), (vk::DescriptorType::SAMPLER, 64)], true)?;
        let inner = Inner {
            device: device.clone(),
            pipes,
            ui,
            fif,
            stages,
            scenes: HashMap::new(),
            targets: HashMap::new(),
            graveyard: Vec::new(),
            post_pool,
            work: None,
            error: None,
            stats: HostStats::default(),
        };
        Ok(Arc::new(StudioGpu { inner: Mutex::new(Some(inner)) }))
    }

    /// Hands over the next frame's work (the UI thread, before it begins the frame).
    pub fn submit(&self, work: FrameWork) {
        if let Some(i) = self.inner.lock().unwrap().as_mut() {
            i.work = Some(work);
        }
    }

    /// The last error a frame hit, once.
    pub fn take_error(&self) -> Option<String> {
        self.inner.lock().unwrap().as_mut().and_then(|i| i.error.take())
    }

    pub fn take_stats(&self) -> HostStats {
        self.inner.lock().unwrap().as_mut().map(|i| std::mem::take(&mut i.stats)).unwrap_or_default()
    }

    /// How many 3D scenes (views with a GPU scene) and view image sets exist.
    pub fn counts(&self) -> (usize, usize) {
        self.inner.lock().unwrap().as_ref().map_or((0, 0), |i| (i.scenes.len(), i.targets.len()))
    }
}

impl Inner {
    fn ensure_targets(&mut self, serial: u64, req: &ViewportReq) -> Result<(), VkError> {
        let size = [req.size[0].max(1), req.size[1].max(1)];
        if self.targets.get(&req.key).is_some_and(|t| t.size == size) {
            if let Some(t) = self.targets.get_mut(&req.key) {
                t.last_used = serial;
            }
            return Ok(());
        }
        if let Some(old) = self.targets.remove(&req.key) {
            self.graveyard.push((serial, old));
        }
        let extent = vk::Extent2D { width: size[0], height: size[1] };
        let color = Image::new(&self.device, extent, VIEW_FORMAT, vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED, vk::ImageAspectFlags::COLOR, 1, 1, "studio view colour")?;
        let depth = Image::new(&self.device, extent, DEPTH_FORMAT, vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT | vk::ImageUsageFlags::SAMPLED, vk::ImageAspectFlags::DEPTH, 1, 1, "studio view depth")?;
        let fin = Image::new(&self.device, extent, VIEW_FORMAT, vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED, vk::ImageAspectFlags::COLOR, 1, 1, "studio view final")?;
        let post_set = util::alloc_set(&self.device, self.post_pool, self.pipes.post_set_layout)?;
        util::write_image(&self.device, post_set, 0, vk::DescriptorType::SAMPLED_IMAGE, color.view, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL, vk::Sampler::null());
        util::write_image(&self.device, post_set, 1, vk::DescriptorType::SAMPLED_IMAGE, depth.view, vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL, vk::Sampler::null());
        util::write_sampler(&self.device, post_set, 2, self.pipes.linear_sampler);
        self.targets.insert(req.key, ViewTargets { size, color, depth, fin, post_set, last_used: serial });
        Ok(())
    }

    fn retire_idle(&mut self, serial: u64, alive: &[u64]) {
        let idle: Vec<u64> = self.targets.iter().filter(|(k, t)| !alive.contains(k) && serial.saturating_sub(t.last_used) > VIEW_IDLE_FRAMES).map(|(k, _)| *k).collect();
        for k in idle {
            if let Some(t) = self.targets.remove(&k) {
                self.graveyard.push((serial, t));
            }
        }
        let done = serial.saturating_sub(self.fif as u64);
        let mut keep = Vec::new();
        for (s, t) in std::mem::take(&mut self.graveyard) {
            if s <= done {
                // SAFETY: the frames that could sample the images are complete
                unsafe { self.device.raw().free_descriptor_sets(self.post_pool, &[t.post_set]).ok() };
            } else {
                keep.push((s, t));
            }
        }
        self.graveyard = keep;
        // a scene nobody queues to any more is dropped
        self.scenes.retain(|_, s| Arc::strong_count(&s.queue) > 1);
    }

    fn render_view(&mut self, ctx: &FrameCtx, req: &ViewportReq) -> Result<(), VkError> {
        use vk::AccessFlags as A;
        use vk::ImageLayout as L;
        use vk::PipelineStageFlags as S;
        let slot = ctx.slot;
        let cmd = ctx.cmd;
        let extent = vk::Extent2D { width: req.size[0].max(1), height: req.size[1].max(1) };
        let p = &req.params;
        let dev = self.device.clone();
        let d = dev.raw();
        let tr = |img: &Image, old: L, new: L, src: (S, A), dst: (S, A)| util::transition(&dev, cmd, img, old, new, src.0, src.1, dst.0, dst.1);
        let scene = self.scenes.get_mut(&req.queue.id()).ok_or(VkError::Missing("a scene"))?;
        scene.record_cull(cmd, slot, p);
        let t = self.targets.get(&req.key).ok_or(VkError::Missing("view targets"))?;

        // -- the scene
        tr(&t.color, L::UNDEFINED, L::COLOR_ATTACHMENT_OPTIMAL, (S::FRAGMENT_SHADER | S::COLOR_ATTACHMENT_OUTPUT, A::SHADER_READ | A::COLOR_ATTACHMENT_WRITE), (S::COLOR_ATTACHMENT_OUTPUT, A::COLOR_ATTACHMENT_WRITE));
        tr(
            &t.depth,
            L::UNDEFINED,
            L::DEPTH_ATTACHMENT_OPTIMAL,
            (S::FRAGMENT_SHADER | S::LATE_FRAGMENT_TESTS, A::SHADER_READ | A::DEPTH_STENCIL_ATTACHMENT_WRITE),
            (S::EARLY_FRAGMENT_TESTS | S::LATE_FRAGMENT_TESTS, A::DEPTH_STENCIL_ATTACHMENT_READ | A::DEPTH_STENCIL_ATTACHMENT_WRITE),
        );
        scene.prepare_particles(p);
        let clear = p.flat_sky;
        let color_att = [vk::RenderingAttachmentInfo::default()
            .image_view(t.color.view)
            .image_layout(L::COLOR_ATTACHMENT_OPTIMAL)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .clear_value(vk::ClearValue { color: vk::ClearColorValue { float32: [clear[0], clear[1], clear[2], 1.0] } })
            .store_op(vk::AttachmentStoreOp::STORE)];
        let depth_att = vk::RenderingAttachmentInfo::default()
            .image_view(t.depth.view)
            .image_layout(L::DEPTH_ATTACHMENT_OPTIMAL)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .clear_value(vk::ClearValue { depth_stencil: vk::ClearDepthStencilValue { depth: 1.0, stencil: 0 } })
            .store_op(vk::AttachmentStoreOp::STORE);
        let info = vk::RenderingInfo::default().render_area(vk::Rect2D { offset: vk::Offset2D { x: 0, y: 0 }, extent }).layer_count(1).color_attachments(&color_att).depth_attachment(&depth_att);
        // SAFETY: `cmd` is recording outside a rendering scope; the images were moved to their attachment layouts
        unsafe { dev.cmd_begin_rendering(cmd, &info) };
        util::set_full_viewport(&dev, cmd, extent);
        let drawn = scene.record_world(cmd, slot, p, extent).and_then(|()| scene.record_particles(cmd, slot, p, extent));
        // SAFETY: closes the scope opened above
        unsafe { dev.cmd_end_rendering(cmd) };
        drawn?;

        // -- the x-ray over the finished scene
        if scene.xray_wanted(p) {
            util::memory_barrier(&dev, cmd, S::COLOR_ATTACHMENT_OUTPUT, A::COLOR_ATTACHMENT_WRITE, S::COLOR_ATTACHMENT_OUTPUT, A::COLOR_ATTACHMENT_READ | A::COLOR_ATTACHMENT_WRITE);
            let load = [vk::RenderingAttachmentInfo::default().image_view(t.color.view).image_layout(L::COLOR_ATTACHMENT_OPTIMAL).load_op(vk::AttachmentLoadOp::LOAD).store_op(vk::AttachmentStoreOp::STORE)];
            let info = vk::RenderingInfo::default().render_area(vk::Rect2D { offset: vk::Offset2D { x: 0, y: 0 }, extent }).layer_count(1).color_attachments(&load);
            // SAFETY: as above; the scope has no depth attachment, like the x-ray pipeline
            unsafe { dev.cmd_begin_rendering(cmd, &info) };
            util::set_full_viewport(&dev, cmd, extent);
            scene.record_xray(cmd, slot, p);
            // SAFETY: closes the scope opened above
            unsafe { dev.cmd_end_rendering(cmd) };
        }

        // -- the finishing pass into the view's final image
        tr(&t.color, L::COLOR_ATTACHMENT_OPTIMAL, L::SHADER_READ_ONLY_OPTIMAL, (S::COLOR_ATTACHMENT_OUTPUT, A::COLOR_ATTACHMENT_WRITE), (S::FRAGMENT_SHADER, A::SHADER_READ));
        tr(&t.depth, L::DEPTH_ATTACHMENT_OPTIMAL, L::DEPTH_STENCIL_READ_ONLY_OPTIMAL, (S::LATE_FRAGMENT_TESTS, A::DEPTH_STENCIL_ATTACHMENT_WRITE), (S::FRAGMENT_SHADER, A::SHADER_READ));
        tr(&t.fin, L::UNDEFINED, L::COLOR_ATTACHMENT_OPTIMAL, (S::FRAGMENT_SHADER | S::COLOR_ATTACHMENT_OUTPUT, A::SHADER_READ | A::COLOR_ATTACHMENT_WRITE), (S::COLOR_ATTACHMENT_OUTPUT, A::COLOR_ATTACHMENT_WRITE));
        let fin_att = [vk::RenderingAttachmentInfo::default().image_view(t.fin.view).image_layout(L::COLOR_ATTACHMENT_OPTIMAL).load_op(vk::AttachmentLoadOp::DONT_CARE).store_op(vk::AttachmentStoreOp::STORE)];
        let info = vk::RenderingInfo::default().render_area(vk::Rect2D { offset: vk::Offset2D { x: 0, y: 0 }, extent }).layer_count(1).color_attachments(&fin_att);
        let push = post_push(p, extent);
        // SAFETY: as above
        unsafe {
            dev.cmd_begin_rendering(cmd, &info);
            util::set_full_viewport(&dev, cmd, extent);
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, self.pipes.post);
            d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, self.pipes.post_layout, 0, &[t.post_set], &[]);
            d.cmd_push_constants(cmd, self.pipes.post_layout, vk::ShaderStageFlags::FRAGMENT, 0, util::bytes_of(&push));
            d.cmd_draw(cmd, 3, 1, 0, 0);
            dev.cmd_end_rendering(cmd);
        }
        tr(&t.fin, L::COLOR_ATTACHMENT_OPTIMAL, L::SHADER_READ_ONLY_OPTIMAL, (S::COLOR_ATTACHMENT_OUTPUT, A::COLOR_ATTACHMENT_WRITE), (S::FRAGMENT_SHADER, A::SHADER_READ));
        Ok(())
    }

    fn record(&mut self, ctx: &FrameCtx) -> Result<(), VkError> {
        use vk::AccessFlags as A;
        use vk::PipelineStageFlags as S;
        let started = Instant::now();
        let work = self.work.take().unwrap_or_default();
        let slot = ctx.slot;
        let up = ctx.upload_cmd;
        self.ui.begin_frame(ctx.serial);
        self.stages[slot].cursor = 0;

        // Everything earlier frames read must be done before this frame's copies overwrite it.
        util::memory_barrier(&self.device, up, S::ALL_COMMANDS, A::MEMORY_READ | A::MEMORY_WRITE, S::TRANSFER, A::TRANSFER_READ | A::TRANSFER_WRITE);
        self.ui.apply_textures(up, ctx.serial, &work.ui.tex_sets, &work.ui.tex_frees)?;

        let alive: Vec<u64> = work.views.iter().map(|v| v.key).collect();
        let mut drawn: Vec<&ViewportReq> = Vec::new();
        for req in &work.views {
            if req.size[0] == 0 || req.size[1] == 0 {
                continue;
            }
            // (a view that cannot be drawn stays out of the frame: its quad is skipped and the error is reported)
            let one = (|| -> Result<(), VkError> {
                self.ensure_targets(ctx.serial, req)?;
                if !self.scenes.contains_key(&req.queue.id()) {
                    let s = Scene::new(&self.device, &self.pipes, req.queue.clone(), self.fif)?;
                    self.scenes.insert(req.queue.id(), s);
                }
                let (scenes, stages) = (&mut self.scenes, &mut self.stages);
                let scene = scenes.get_mut(&req.queue.id()).ok_or(VkError::Missing("a scene"))?;
                scene.prepare(up, slot, &mut stages[slot], &req.params, req.size)
            })();
            match one {
                Ok(()) => drawn.push(req),
                Err(e) => {
                    req.queue.report(|s| s.error = Some(e.to_string()));
                    self.error = Some(e.to_string());
                }
            }
        }
        util::memory_barrier(
            &self.device,
            up,
            S::TRANSFER,
            A::TRANSFER_WRITE,
            S::VERTEX_SHADER | S::FRAGMENT_SHADER | S::COMPUTE_SHADER | S::DRAW_INDIRECT | S::VERTEX_INPUT | S::TRANSFER,
            A::SHADER_READ | A::INDIRECT_COMMAND_READ | A::UNIFORM_READ | A::VERTEX_ATTRIBUTE_READ | A::INDEX_READ | A::TRANSFER_READ,
        );

        let mut shown = Vec::new();
        for req in drawn {
            match self.render_view(ctx, req) {
                Ok(()) => {
                    if let Some(t) = self.targets.get(&req.key) {
                        self.ui.bind_view(ctx.serial, req.key, t.fin.view)?;
                        shown.push(req.key);
                    }
                }
                Err(e) => {
                    req.queue.report(|s| s.error = Some(e.to_string()));
                    self.error = Some(e.to_string());
                }
            }
        }
        self.ui.forget_views(ctx.serial, &alive);
        self.ui.record(ctx.cmd, ctx.serial, slot, ctx.color_format, ctx.color_view, [ctx.extent.width, ctx.extent.height], work.clear, &work.ui)?;
        self.retire_idle(ctx.serial, &alive);
        self.stats.frames += 1;
        self.stats.record_us += started.elapsed().as_micros() as u64;
        Ok(())
    }
}

/// The finishing pass's push block (see `studio_post.wgsl`).
pub fn post_push(p: &super::SceneParams, extent: vk::Extent2D) -> [f32; 12] {
    let l = &p.look;
    [
        1.0 / extent.width.max(1) as f32,
        1.0 / extent.height.max(1) as f32,
        l.fxaa as u32 as f32,
        l.outline as u32 as f32,
        p.ortho as u32 as f32,
        p.near_far.0,
        p.near_far.1,
        l.grade as u32 as f32,
        1.07,
        1.12,
        0.18,
        0.0,
    ]
}

impl FrameClient for StudioGpu {
    fn begin_frame(&self, ctx: &FrameCtx) {
        let mut guard = self.inner.lock().unwrap();
        let Some(inner) = guard.as_mut() else { return };
        if let Err(e) = inner.record(ctx) {
            inner.error = Some(e.to_string());
        }
    }

    fn end_frame(&self) {}

    fn shutdown(&self) {
        let mut guard = self.inner.lock().unwrap();
        if let Some(i) = guard.as_ref() {
            // SAFETY: the renderer is being destroyed; nothing else uses the device
            unsafe {
                let _ = i.device.raw().device_wait_idle();
            }
        }
        if let Some(mut i) = guard.take() {
            i.scenes.clear();
            i.graveyard.clear();
            i.targets.clear();
            // SAFETY: the device is idle
            unsafe { i.device.raw().destroy_descriptor_pool(i.post_pool, None) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::{Look, SceneParams};

    fn params(look: Look) -> SceneParams {
        SceneParams { mvp: [0.0; 16], anchor: (0, 0), eye: [0.0; 3], ortho: true, near_far: (200.0, 4000.0), fog: None, look, ore_view: false, dark: false, flat_sky: [0.0; 3], far: None, xray: None, atmos_fog: None, darkness: 0.0, particles: None }
    }

    #[test]
    fn the_post_block_has_the_texel_size_flags_and_clip_planes_in_shader_order() {
        let look = Look { fxaa: true, outline: true, grade: false, ..Look::default() };
        let b = post_push(&params(look), vk::Extent2D { width: 800, height: 400 });
        assert_eq!(&b[..4], &[1.0 / 800.0, 1.0 / 400.0, 1.0, 1.0]);
        assert_eq!(&b[4..8], &[1.0, 200.0, 4000.0, 0.0]);
        assert_eq!(b.len() * 4, 48);
        // a zero-sized view does not divide by zero
        assert!(post_push(&params(Look::default()), vk::Extent2D { width: 0, height: 0 })[0].is_finite());
    }
}
