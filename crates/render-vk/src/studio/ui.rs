//! The egui painter (ST-VK): egui's textures and meshes recorded into the frame's colour target. The maths is egui_glow's on a non-sRGB framebuffer (gamma-space
//! blending of premultiplied colours); the pipeline reads epaint's 20-byte vertices directly.

use std::collections::HashMap;
use std::sync::Arc;

use ash::vk;
use gpu_allocator::MemoryLocation;

use super::util::{self, HostBuffer, Image, PipeBuilder};
use super::{TexSet, UiDraw, UiFrame, UiVertex, VIEW_KEY_BASE};
use crate::device::Device;
use crate::error::{VkCtx, VkError};
use crate::shaders;

const MAX_SETS: u32 = 1024;

struct Tex {
    image: Image,
    set: vk::DescriptorSet,
    linear: bool,
    size: [u32; 2],
}

struct ViewTex {
    set: vk::DescriptorSet,
    view: vk::ImageView,
}

struct SlotBuffers {
    vertices: HostBuffer,
    indices: HostBuffer,
}

enum Retired {
    Tex(Tex),
    Set(vk::DescriptorSet),
    /// (kept alive until the frames that read them are done; never read)
    Staging(#[allow(dead_code)] HostBuffer),
    Buffers(#[allow(dead_code)] SlotBuffers),
}

pub struct UiPainter {
    device: Arc<Device>,
    shader: vk::ShaderModule,
    set_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    pool: vk::DescriptorPool,
    samplers: [vk::Sampler; 2],
    pipelines: HashMap<i32, vk::Pipeline>,
    textures: HashMap<u64, Tex>,
    views: HashMap<u64, ViewTex>,
    buffers: Vec<Option<SlotBuffers>>,
    /// (frame serial when it was retired, the object): freed once the frames that could use it are done.
    graveyard: Vec<(u64, Retired)>,
    fif: usize,
}

/// The pixel rectangle `(x, y, w, h)` of a clip rectangle in points on a `size`-pixel target, or `None` when nothing of it is on screen.
pub fn scissor(clip: [f32; 4], ppp: f32, size: [u32; 2]) -> Option<(i32, i32, u32, u32)> {
    let x0 = (clip[0] * ppp).round().clamp(0.0, size[0] as f32) as i32;
    let y0 = (clip[1] * ppp).round().clamp(0.0, size[1] as f32) as i32;
    let x1 = (clip[2] * ppp).round().clamp(0.0, size[0] as f32) as i32;
    let y1 = (clip[3] * ppp).round().clamp(0.0, size[1] as f32) as i32;
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    Some((x0, y0, (x1 - x0) as u32, (y1 - y0) as u32))
}

impl UiPainter {
    pub fn new(device: &Arc<Device>, fif: usize) -> Result<UiPainter, VkError> {
        let shader = util::shader_module(device, &shaders::studio_ui_spirv())?;
        let set_layout = util::set_layout(device, &[(vk::DescriptorType::SAMPLED_IMAGE, vk::ShaderStageFlags::FRAGMENT), (vk::DescriptorType::SAMPLER, vk::ShaderStageFlags::FRAGMENT)])?;
        let layouts = [set_layout];
        let ranges = [vk::PushConstantRange::default().stage_flags(vk::ShaderStageFlags::VERTEX).offset(0).size(8)];
        let layout = unsafe { device.raw().create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default().set_layouts(&layouts).push_constant_ranges(&ranges), None) }.ctx("vkCreatePipelineLayout")?;
        let pool = util::pool(device, MAX_SETS, &[(vk::DescriptorType::SAMPLED_IMAGE, MAX_SETS), (vk::DescriptorType::SAMPLER, MAX_SETS)], true)?;
        let samplers = [util::sampler(device, false, false, 1.0, false)?, util::sampler(device, true, false, 1.0, false)?];
        Ok(UiPainter {
            device: device.clone(),
            shader,
            set_layout,
            layout,
            pool,
            samplers,
            pipelines: HashMap::new(),
            textures: HashMap::new(),
            views: HashMap::new(),
            buffers: (0..fif).map(|_| None).collect(),
            graveyard: Vec::new(),
            fif,
        })
    }

    fn pipeline(&mut self, format: vk::Format) -> Result<vk::Pipeline, VkError> {
        if let Some(p) = self.pipelines.get(&format.as_raw()) {
            return Ok(*p);
        }
        let bindings = [vk::VertexInputBindingDescription::default().binding(0).stride(std::mem::size_of::<UiVertex>() as u32).input_rate(vk::VertexInputRate::VERTEX)];
        let attrs = [
            vk::VertexInputAttributeDescription::default().location(0).binding(0).format(vk::Format::R32G32_SFLOAT).offset(0),
            vk::VertexInputAttributeDescription::default().location(1).binding(0).format(vk::Format::R32G32_SFLOAT).offset(8),
            vk::VertexInputAttributeDescription::default().location(2).binding(0).format(vk::Format::R8G8B8A8_UNORM).offset(16),
        ];
        let p = PipeBuilder {
            device: &self.device,
            layout: self.layout,
            module: self.shader,
            vs: c"vs_main",
            fs: c"fs_main",
            color_format: format,
            depth_format: None,
            blend: Some(true),
            color_write: true,
            depth_test: false,
            depth_write: false,
            vertex_input: Some((&bindings, &attrs)),
        }
        .build()?;
        self.pipelines.insert(format.as_raw(), p);
        Ok(p)
    }

    fn retire(&mut self, serial: u64, r: Retired) {
        self.graveyard.push((serial, r));
    }

    /// A frame starts: what was retired by frames that are complete now is freed (frames up to `serial - fif` are).
    pub fn begin_frame(&mut self, serial: u64) {
        let done = serial.saturating_sub(self.fif as u64);
        let mut keep = Vec::new();
        for (s, r) in std::mem::take(&mut self.graveyard) {
            if s <= done {
                if let Retired::Set(set) = r {
                    // SAFETY: no pending frame uses the set
                    unsafe { self.device.raw().free_descriptor_sets(self.pool, &[set]).ok() };
                } else if let Retired::Tex(t) = r {
                    // SAFETY: as above
                    unsafe { self.device.raw().free_descriptor_sets(self.pool, &[t.set]).ok() };
                }
            } else {
                keep.push((s, r));
            }
        }
        self.graveyard = keep;
    }

    fn make_set(&self, view: vk::ImageView, linear: bool) -> Result<vk::DescriptorSet, VkError> {
        let set = util::alloc_set(&self.device, self.pool, self.set_layout)?;
        util::write_image(&self.device, set, 0, vk::DescriptorType::SAMPLED_IMAGE, view, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL, vk::Sampler::null());
        util::write_sampler(&self.device, set, 1, self.samplers[linear as usize]);
        Ok(set)
    }

    /// Records egui's texture changes into `cmd` (outside a rendering scope).
    pub fn apply_textures(&mut self, cmd: vk::CommandBuffer, serial: u64, sets: &[TexSet], frees: &[u64]) -> Result<(), VkError> {
        for id in frees {
            if let Some(t) = self.textures.remove(id) {
                self.retire(serial, Retired::Tex(t));
            }
        }
        if sets.is_empty() {
            return Ok(());
        }
        let total: usize = sets.iter().map(|s| s.rgba.len().next_multiple_of(16)).sum();
        let mut staging = HostBuffer::new(&self.device, total as u64, vk::BufferUsageFlags::TRANSFER_SRC, MemoryLocation::CpuToGpu, "ui texture staging")?;
        let mut at = 0u64;
        for s in sets {
            let whole = s.pos.is_none();
            let expected = (s.size[0] as usize) * (s.size[1] as usize) * 4;
            if s.rgba.len() != expected || s.size[0] == 0 || s.size[1] == 0 {
                continue;
            }
            let fits = |t: &Tex| t.size == s.size && t.linear == s.linear;
            if whole && self.textures.get(&s.id).is_some_and(|t| !fits(t)) {
                if let Some(old) = self.textures.remove(&s.id) {
                    self.retire(serial, Retired::Tex(old));
                }
            }
            let fresh = !self.textures.contains_key(&s.id);
            if fresh {
                if !whole {
                    continue;
                }
                let image = Image::new(
                    &self.device,
                    vk::Extent2D { width: s.size[0], height: s.size[1] },
                    vk::Format::R8G8B8A8_UNORM,
                    vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST,
                    vk::ImageAspectFlags::COLOR,
                    1,
                    1,
                    "ui texture",
                )?;
                let set = self.make_set(image.view, s.linear)?;
                self.textures.insert(s.id, Tex { image, set, linear: s.linear, size: s.size });
            }
            let tex = &self.textures[&s.id];
            let old = if fresh { vk::ImageLayout::UNDEFINED } else { vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL };
            util::transition(&self.device, cmd, &tex.image, old, vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::PipelineStageFlags::FRAGMENT_SHADER, vk::AccessFlags::SHADER_READ, vk::PipelineStageFlags::TRANSFER, vk::AccessFlags::TRANSFER_WRITE);
            staging.write(at, &s.rgba)?;
            let off = s.pos.unwrap_or([0, 0]);
            let region = [vk::BufferImageCopy::default()
                .buffer_offset(at)
                .image_subresource(vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).layer_count(1))
                .image_offset(vk::Offset3D { x: off[0] as i32, y: off[1] as i32, z: 0 })
                .image_extent(vk::Extent3D { width: s.size[0], height: s.size[1], depth: 1 })];
            // SAFETY: `cmd` is recording outside a rendering scope; the image is in TRANSFER_DST_OPTIMAL and the patch lies inside it (egui's rule)
            unsafe { self.device.raw().cmd_copy_buffer_to_image(cmd, staging.buffer, tex.image.image, vk::ImageLayout::TRANSFER_DST_OPTIMAL, &region) };
            util::transition(
                &self.device,
                cmd,
                &tex.image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                vk::PipelineStageFlags::TRANSFER,
                vk::AccessFlags::TRANSFER_WRITE,
                vk::PipelineStageFlags::FRAGMENT_SHADER,
                vk::AccessFlags::SHADER_READ,
            );
            at += s.rgba.len().next_multiple_of(16) as u64;
        }
        self.retire(serial, Retired::Staging(staging));
        Ok(())
    }

    /// Names the image a 3D view's quads show (`key` is the view's texture key); a changed image gets a new descriptor set.
    pub fn bind_view(&mut self, serial: u64, key: u64, view: vk::ImageView) -> Result<(), VkError> {
        if self.views.get(&key).is_some_and(|v| v.view == view) {
            return Ok(());
        }
        if let Some(old) = self.views.remove(&key) {
            self.retire(serial, Retired::Set(old.set));
        }
        let set = self.make_set(view, true)?;
        self.views.insert(key, ViewTex { set, view });
        Ok(())
    }

    /// Forgets the view images whose keys are not in `alive`.
    pub fn forget_views(&mut self, serial: u64, alive: &[u64]) {
        let gone: Vec<u64> = self.views.keys().filter(|k| !alive.contains(k)).copied().collect();
        for k in gone {
            if let Some(v) = self.views.remove(&k) {
                self.retire(serial, Retired::Set(v.set));
            }
        }
    }

    fn slot_buffers(&mut self, serial: u64, slot: usize, vbytes: u64, ibytes: u64) -> Result<(), VkError> {
        let need = self.buffers[slot].as_ref().is_none_or(|b| b.vertices.size < vbytes || b.indices.size < ibytes);
        if !need {
            return Ok(());
        }
        // grown with headroom, so a steady UI does not reallocate every frame
        let vsize = (vbytes * 2).max(1 << 20);
        let isize = (ibytes * 2).max(1 << 19);
        let fresh = SlotBuffers {
            vertices: HostBuffer::new(&self.device, vsize, vk::BufferUsageFlags::VERTEX_BUFFER, MemoryLocation::CpuToGpu, "ui vertices")?,
            indices: HostBuffer::new(&self.device, isize, vk::BufferUsageFlags::INDEX_BUFFER, MemoryLocation::CpuToGpu, "ui indices")?,
        };
        if let Some(old) = self.buffers[slot].replace(fresh) {
            self.retire(serial, Retired::Buffers(old));
        }
        Ok(())
    }

    /// Paints `ui` into `color_view` (cleared to `clear`), a `size`-pixel target in `COLOR_ATTACHMENT_OPTIMAL`.
    #[allow(clippy::too_many_arguments)]
    pub fn record(&mut self, cmd: vk::CommandBuffer, serial: u64, slot: usize, format: vk::Format, color_view: vk::ImageView, size: [u32; 2], clear: [f32; 4], ui: &UiFrame) -> Result<(), VkError> {
        let pipeline = self.pipeline(format)?;
        let d = self.device.clone();
        let extent = vk::Extent2D { width: size[0], height: size[1] };
        let att = [vk::RenderingAttachmentInfo::default()
            .image_view(color_view)
            .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .clear_value(vk::ClearValue { color: vk::ClearColorValue { float32: clear } })
            .store_op(vk::AttachmentStoreOp::STORE)];
        let info = vk::RenderingInfo::default().render_area(vk::Rect2D { offset: vk::Offset2D { x: 0, y: 0 }, extent }).layer_count(1).color_attachments(&att);
        let vbytes = (ui.vertices.len() * std::mem::size_of::<UiVertex>()) as u64;
        let ibytes = (ui.indices.len() * 4) as u64;
        if !ui.draws.is_empty() && vbytes > 0 && ibytes > 0 {
            self.slot_buffers(serial, slot, vbytes, ibytes)?;
            let b = self.buffers[slot].as_mut().ok_or(VkError::Missing("ui buffers"))?;
            b.vertices.write(0, util::bytes_of(&ui.vertices))?;
            b.indices.write(0, util::bytes_of(&ui.indices))?;
        }
        // SAFETY: `cmd` is recording outside a rendering scope; the target is in COLOR_ATTACHMENT_OPTIMAL
        unsafe { d.cmd_begin_rendering(cmd, &info) };
        util::set_full_viewport(&d, cmd, extent);
        if !ui.draws.is_empty() && vbytes > 0 && ibytes > 0 {
            let b = self.buffers[slot].as_ref().ok_or(VkError::Missing("ui buffers"))?;
            let push: [u8; 8] = {
                let mut p = [0u8; 8];
                p[..4].copy_from_slice(&ui.size_points[0].max(1.0).to_le_bytes());
                p[4..].copy_from_slice(&ui.size_points[1].max(1.0).to_le_bytes());
                p
            };
            // SAFETY: inside the rendering scope; the buffers and sets live until the frame is done
            unsafe {
                d.raw().cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, pipeline);
                d.raw().cmd_bind_vertex_buffers(cmd, 0, &[b.vertices.buffer], &[0]);
                d.raw().cmd_bind_index_buffer(cmd, b.indices.buffer, 0, vk::IndexType::UINT32);
                d.raw().cmd_push_constants(cmd, self.layout, vk::ShaderStageFlags::VERTEX, 0, &push);
            }
            for draw in &ui.draws {
                self.draw(&d, cmd, draw, ui.pixels_per_point, size);
            }
        }
        // SAFETY: closes the scope opened above
        unsafe { d.cmd_end_rendering(cmd) };
        Ok(())
    }

    fn draw(&self, d: &Device, cmd: vk::CommandBuffer, draw: &UiDraw, ppp: f32, size: [u32; 2]) {
        let Some((x, y, w, h)) = scissor(draw.clip, ppp, size) else { return };
        let set = if draw.texture >= VIEW_KEY_BASE { self.views.get(&draw.texture).map(|v| v.set) } else { self.textures.get(&draw.texture).map(|t| t.set) };
        let Some(set) = set else { return };
        let rect = vk::Rect2D { offset: vk::Offset2D { x, y }, extent: vk::Extent2D { width: w, height: h } };
        // SAFETY: inside the rendering scope with the pipeline bound
        unsafe {
            d.raw().cmd_set_scissor(cmd, 0, &[rect]);
            d.raw().cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, self.layout, 0, &[set], &[]);
            d.raw().cmd_draw_indexed(cmd, draw.index_count, 1, draw.index_start, 0, 0);
        }
    }
}

impl Drop for UiPainter {
    fn drop(&mut self) {
        let d = self.device.raw();
        // SAFETY: the host waits for the device before it drops the painter
        unsafe {
            let _ = d.device_wait_idle();
        }
        self.graveyard.clear();
        self.textures.clear();
        self.buffers.clear();
        // SAFETY: nothing is in flight; the pool frees its sets
        unsafe {
            for p in self.pipelines.values() {
                d.destroy_pipeline(*p, None);
            }
            d.destroy_descriptor_pool(self.pool, None);
            for s in self.samplers {
                d.destroy_sampler(s, None);
            }
            d.destroy_pipeline_layout(self.layout, None);
            d.destroy_descriptor_set_layout(self.set_layout, None);
            d.destroy_shader_module(self.shader, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scissor_scales_rounds_and_clamps() {
        assert_eq!(scissor([10.0, 20.0, 110.0, 70.0], 1.0, [800, 600]), Some((10, 20, 100, 50)));
        // at 1.5 points per pixel
        assert_eq!(scissor([10.0, 20.0, 110.0, 70.0], 1.5, [800, 600]), Some((15, 30, 150, 75)));
        // a rectangle partly off the target is cut
        assert_eq!(scissor([-50.0, -5.0, 900.0, 700.0], 1.0, [800, 600]), Some((0, 0, 800, 600)));
        // nothing on screen, or an empty rectangle
        assert_eq!(scissor([900.0, 0.0, 950.0, 10.0], 1.0, [800, 600]), None);
        assert_eq!(scissor([5.0, 5.0, 5.0, 50.0], 1.0, [800, 600]), None);
        assert_eq!(scissor([30.0, 30.0, 10.0, 40.0], 1.0, [800, 600]), None);
    }

    #[test]
    fn the_vertex_layout_is_epaints() {
        assert_eq!(std::mem::size_of::<UiVertex>(), 20);
    }
}
