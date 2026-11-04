//! A LOD pass in a frame of its own (L3's test and bench harness): an offscreen colour and a reverse-Z depth target, the game's atlas stood in
//! by an image of the caller's, the opaque and the water layer recorded over a cleared background, the colour read back. The shape of
//! `particles::replay::Replay`.

use std::sync::Arc;

use ash::vk;
use gpu_allocator::MemoryLocation;

use super::{DrawParams, LodRenderer, LodStats};
use crate::device::{Device, Target};
use crate::error::VkError;
use crate::headless::Frame;
use crate::particles::tex::{one_time_submit, HostBuffer, SampledImage};

/// The colour format of the replay target (RGBA bytes, so a readback needs no swizzle).
pub const REPLAY_FORMAT: vk::Format = vk::Format::R8G8B8A8_UNORM;

pub struct LodReplay {
    device: Arc<Device>,
    pub lod: LodRenderer,
    atlas: Option<SampledImage>,
    generation: u64,
    color: Target,
    depth: Target,
    extent: vk::Extent2D,
    serial: u64,
}

fn barrier(image: vk::Image, range: vk::ImageSubresourceRange, old: vk::ImageLayout, new: vk::ImageLayout, src: vk::AccessFlags, dst: vk::AccessFlags) -> vk::ImageMemoryBarrier<'static> {
    vk::ImageMemoryBarrier::default()
        .old_layout(old)
        .new_layout(new)
        .src_access_mask(src)
        .dst_access_mask(dst)
        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .image(image)
        .subresource_range(range)
}

impl LodReplay {
    pub fn new(device: &Arc<Device>, width: u32, height: u32) -> Result<LodReplay, VkError> {
        let extent = vk::Extent2D { width, height };
        let color = device.create_target(
            extent,
            REPLAY_FORMAT,
            vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC,
            vk::ImageAspectFlags::COLOR,
            "lod replay colour",
        )?;
        let depth = device.create_target(extent, crate::frame::DEPTH_FORMAT, vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT, vk::ImageAspectFlags::DEPTH, "lod replay depth")?;
        Ok(LodReplay { device: device.clone(), lod: LodRenderer::new(device)?, atlas: None, generation: 0, color, depth, extent, serial: 0 })
    }

    pub fn extent(&self) -> (u32, u32) {
        (self.extent.width, self.extent.height)
    }

    /// The image the pass samples as the game's atlas (RGBA, row 0 at the top).
    pub fn set_atlas(&mut self, width: u32, height: u32, rgba: &[u8]) -> Result<(), VkError> {
        unsafe {
            let _ = self.device.raw().device_wait_idle();
        }
        self.atlas = Some(SampledImage::from_rgba(&self.device, width, height, rgba, false)?);
        self.generation += 1;
        Ok(())
    }

    /// Clears to `background` (colour) and far depth, records the opaque layer and then the water layer, and reads the colour back.
    pub fn render(&mut self, background: [f32; 4], p: &DrawParams<'_>) -> Result<(Frame, [LodStats; 2]), VkError> {
        self.run(background, p, 1).map(|(f, s, _)| (f, s))
    }

    /// `iterations` frames of the two layers in one submission: the CPU milliseconds of each `record` pair (sorted) and the milliseconds the whole
    /// submission took on the wall clock per frame (the GPU time on a real device; software rasterisation under lavapipe).
    pub fn bench(&mut self, background: [f32; 4], p: &DrawParams<'_>, iterations: usize) -> Result<(Vec<f64>, f64), VkError> {
        let (_, _, times) = self.run(background, p, iterations.max(1))?;
        let mut cpu = times.0;
        cpu.sort_by(|a, b| a.total_cmp(b));
        Ok((cpu, times.1))
    }

    #[allow(clippy::type_complexity)]
    fn run(&mut self, background: [f32; 4], p: &DrawParams<'_>, frames: usize) -> Result<(Frame, [LodStats; 2], (Vec<f64>, f64)), VkError> {
        let (w, h) = (self.extent.width, self.extent.height);
        let px = (w * h) as usize;
        let down = HostBuffer::new(&self.device, (px * 4) as u64, vk::BufferUsageFlags::TRANSFER_DST, MemoryLocation::GpuToCpu, "lod replay readback")?;
        let atlas = self.atlas.as_ref().map(|a| (a.view(), self.generation));
        let (color, depth_t, extent) = (self.color.image, self.depth.image, self.extent);
        let (color_view, depth_view) = (self.color.view, self.depth.view);
        let dev = self.device.clone();
        let lod = &self.lod;
        let mut serial = self.serial;
        let mut stats = [LodStats::default(); 2];
        let mut failed = None;
        let mut cpu = Vec::with_capacity(frames);
        let wall = std::time::Instant::now();
        one_time_submit(&dev, |cmd| unsafe {
            let d = dev.raw();
            let crange = vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::COLOR).level_count(1).layer_count(1);
            let drange = crange.aspect_mask(vk::ImageAspectFlags::DEPTH);
            d.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TOP_OF_PIPE,
                vk::PipelineStageFlags::ALL_COMMANDS,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[
                    barrier(color, crange, vk::ImageLayout::UNDEFINED, vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL, vk::AccessFlags::empty(), vk::AccessFlags::COLOR_ATTACHMENT_WRITE),
                    barrier(depth_t, drange, vk::ImageLayout::UNDEFINED, vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL, vk::AccessFlags::empty(), vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE),
                ],
            );
            let color_att = [vk::RenderingAttachmentInfo::default()
                .image_view(color_view)
                .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .load_op(vk::AttachmentLoadOp::CLEAR)
                .store_op(vk::AttachmentStoreOp::STORE)
                .clear_value(vk::ClearValue { color: vk::ClearColorValue { float32: background } })];
            let depth_att = vk::RenderingAttachmentInfo::default()
                .image_view(depth_view)
                .image_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
                .load_op(vk::AttachmentLoadOp::CLEAR)
                .store_op(vk::AttachmentStoreOp::DONT_CARE)
                .clear_value(vk::ClearValue { depth_stencil: vk::ClearDepthStencilValue { depth: 0.0, stencil: 0 } });
            let rendering = vk::RenderingInfo::default()
                .render_area(vk::Rect2D { offset: vk::Offset2D { x: 0, y: 0 }, extent })
                .layer_count(1)
                .color_attachments(&color_att)
                .depth_attachment(&depth_att);
            for _ in 0..frames {
                serial += 1;
                // (the selection compute passes come first, outside the rendering scope, as the frame's upload command buffer runs them)
                let t = std::time::Instant::now();
                for layer in 0..2 {
                    let mut q = p.clone();
                    q.layer = layer;
                    if let Err(e) = lod.prepare(cmd, 0, serial, &q) {
                        failed = Some(e);
                    }
                }
                let prep = t.elapsed();
                dev.cmd_begin_rendering(cmd, &rendering);
                let t = std::time::Instant::now();
                for (layer, st) in stats.iter_mut().enumerate() {
                    let mut q = p.clone();
                    q.layer = layer;
                    match lod.record(cmd, 0, serial, extent, REPLAY_FORMAT, vk::SampleCountFlags::TYPE_1, &q, atlas) {
                        Ok(s) => *st = s,
                        Err(e) => failed = Some(e),
                    }
                }
                cpu.push((t.elapsed() + prep).as_secs_f64() * 1000.0);
                dev.cmd_end_rendering(cmd);
            }
            d.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[barrier(color, crange, vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL, vk::ImageLayout::TRANSFER_SRC_OPTIMAL, vk::AccessFlags::COLOR_ATTACHMENT_WRITE, vk::AccessFlags::TRANSFER_READ)],
            );
            let region = vk::BufferImageCopy::default()
                .image_subresource(vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).layer_count(1))
                .image_extent(vk::Extent3D { width: w, height: h, depth: 1 });
            d.cmd_copy_image_to_buffer(cmd, color, vk::ImageLayout::TRANSFER_SRC_OPTIMAL, down.buffer, &[region]);
            let to_host = vk::BufferMemoryBarrier::default()
                .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                .dst_access_mask(vk::AccessFlags::HOST_READ)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .buffer(down.buffer)
                .size(vk::WHOLE_SIZE);
            d.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::TRANSFER, vk::PipelineStageFlags::HOST, vk::DependencyFlags::empty(), &[], &[to_host], &[]);
        })?;
        let wall_ms = wall.elapsed().as_secs_f64() * 1000.0 / frames as f64;
        self.serial = serial;
        if let Some(e) = failed {
            return Err(e);
        }
        for (layer, st) in stats.iter_mut().enumerate() {
            // (the numbers the passes counted on the device, now that it is done)
            self.lod.refresh_stats(0, layer, st);
        }
        let rgba = down.read(px * 4)?;
        Ok((Frame { width: w, height: h, rgba }, stats, (cpu, wall_ms)))
    }
}

impl Drop for LodReplay {
    fn drop(&mut self) {
        unsafe {
            let _ = self.device.raw().device_wait_idle();
        }
        self.device.destroy_target(&mut self.color);
        self.device.destroy_target(&mut self.depth);
    }
}
