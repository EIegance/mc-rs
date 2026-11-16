//! The SMAA 1x passes (F3): the world image is read by three full-screen passes (`shaders/smaa.wgsl`, a port of the reference SMAA.hlsl, HIGH preset)
//! and the anti-aliased picture is written into the image the next step reads. The area and search textures of the algorithm (`smaa_area.bin`,
//! 160 x 560 RG8, and `smaa_search.bin`, 64 x 16 R8: the reference's `AreaTex.h` and `SearchTex.h`, MIT licence, `SMAA_LICENSE.txt`) are
//! compiled into the library and uploaded once. The edge and blending-weight images are kept per frame slot at the size of the world image.

use std::sync::Arc;

use ash::vk;
use gpu_allocator::MemoryLocation;

use crate::device::{Device, Target};
use crate::error::{VkCtx, VkError};
use crate::particles::tex::{one_time_submit, HostBuffer};
use crate::shaders::smaa_spirv;

/// The area texture (`AREATEX_WIDTH` x `AREATEX_HEIGHT` of R8G8, rows from the top).
pub static AREA_TEX: &[u8] = include_bytes!("smaa_area.bin");
pub const AREA_SIZE: (u32, u32) = (160, 560);
/// The search texture (`SEARCHTEX_WIDTH` x `SEARCHTEX_HEIGHT` of R8).
pub static SEARCH_TEX: &[u8] = include_bytes!("smaa_search.bin");
pub const SEARCH_SIZE: (u32, u32) = (64, 16);

/// The most frame slots the pass keeps resources for.
const MAX_SLOTS: usize = 8;

/// The push-constant block: 1 / width, 1 / height, width, height.
pub fn push_bytes(extent: vk::Extent2D) -> [u8; 16] {
    let (w, h) = (extent.width.max(1) as f32, extent.height.max(1) as f32);
    let vals = [1.0 / w, 1.0 / h, w, h];
    let mut out = [0u8; 16];
    for (i, v) in vals.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    out
}

#[derive(Default)]
struct Slot {
    extent: vk::Extent2D,
    edges: Option<Target>,
    blend: Option<Target>,
    /// The descriptor sets of the three passes (edges, weights, blend), and the view of the world image they name.
    sets: [vk::DescriptorSet; 3],
    /// (the view, the world-target generation it was written at)
    bound_src: (vk::ImageView, u64),
}

pub struct Smaa {
    device: Arc<Device>,
    shader: vk::ShaderModule,
    set_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    pool: vk::DescriptorPool,
    sampler_point: vk::Sampler,
    sampler_linear: vk::Sampler,
    area: Target,
    search: Target,
    /// The pipelines of the edges pass (RG8), the weights pass (RGBA8) and the blend pass (by the target's colour format).
    edges_pipe: vk::Pipeline,
    weights_pipe: vk::Pipeline,
    blend_pipes: Vec<(i32, vk::Pipeline)>,
    slots: Vec<Slot>,
}

fn uploaded(device: &Arc<Device>, extent: (u32, u32), format: vk::Format, bytes: &[u8], name: &str) -> Result<Target, VkError> {
    let target = device.create_target(
        vk::Extent2D { width: extent.0, height: extent.1 },
        format,
        vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST,
        vk::ImageAspectFlags::COLOR,
        name,
    )?;
    let mut staging = HostBuffer::new(device, bytes.len() as u64, vk::BufferUsageFlags::TRANSFER_SRC, MemoryLocation::CpuToGpu, "smaa staging")?;
    staging.write(0, bytes)?;
    let image = target.image;
    one_time_submit(device, |cmd| unsafe {
        let range = vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::COLOR).level_count(1).layer_count(1);
        let to_dst = vk::ImageMemoryBarrier::default()
            .old_layout(vk::ImageLayout::UNDEFINED)
            .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .dst_access_mask(vk::AccessFlags::TRANSFER_WRITE)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(image)
            .subresource_range(range);
        device.raw().cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::TOP_OF_PIPE, vk::PipelineStageFlags::TRANSFER, vk::DependencyFlags::empty(), &[], &[], &[to_dst]);
        let region = vk::BufferImageCopy::default()
            .image_subresource(vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).layer_count(1))
            .image_extent(vk::Extent3D { width: extent.0, height: extent.1, depth: 1 });
        device.raw().cmd_copy_buffer_to_image(cmd, staging.buffer, image, vk::ImageLayout::TRANSFER_DST_OPTIMAL, &[region]);
        let to_read = vk::ImageMemoryBarrier::default()
            .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
            .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
            .dst_access_mask(vk::AccessFlags::SHADER_READ)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(image)
            .subresource_range(range);
        device.raw().cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::TRANSFER, vk::PipelineStageFlags::FRAGMENT_SHADER, vk::DependencyFlags::empty(), &[], &[], &[to_read]);
    })?;
    Ok(target)
}

fn sampler(device: &Device, filter: vk::Filter) -> Result<vk::Sampler, VkError> {
    let info = vk::SamplerCreateInfo::default()
        .mag_filter(filter)
        .min_filter(filter)
        .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
        .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
        .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
        .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE);
    unsafe { device.raw().create_sampler(&info, None) }.ctx("vkCreateSampler")
}

impl Smaa {
    pub fn new(device: &Arc<Device>) -> Result<Smaa, VkError> {
        let d = device.raw();
        let mut me = Smaa {
            device: device.clone(),
            shader: vk::ShaderModule::null(),
            set_layout: vk::DescriptorSetLayout::null(),
            layout: vk::PipelineLayout::null(),
            pool: vk::DescriptorPool::null(),
            sampler_point: vk::Sampler::null(),
            sampler_linear: vk::Sampler::null(),
            area: Target::null(),
            search: Target::null(),
            edges_pipe: vk::Pipeline::null(),
            weights_pipe: vk::Pipeline::null(),
            blend_pipes: Vec::new(),
            slots: (0..MAX_SLOTS).map(|_| Slot::default()).collect(),
        };
        // (on an error from here `Drop` destroys what exists)
        let spirv = smaa_spirv();
        me.shader = unsafe { d.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&spirv), None) }.ctx("vkCreateShaderModule")?;
        let mut bindings: Vec<vk::DescriptorSetLayoutBinding> = (0..4)
            .map(|b| vk::DescriptorSetLayoutBinding::default().binding(b).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).descriptor_count(1).stage_flags(vk::ShaderStageFlags::FRAGMENT))
            .collect();
        for b in 4..6 {
            bindings.push(vk::DescriptorSetLayoutBinding::default().binding(b).descriptor_type(vk::DescriptorType::SAMPLER).descriptor_count(1).stage_flags(vk::ShaderStageFlags::FRAGMENT));
        }
        me.set_layout = unsafe { d.create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings), None) }.ctx("vkCreateDescriptorSetLayout")?;
        let layouts = [me.set_layout];
        let ranges = [vk::PushConstantRange::default().stage_flags(vk::ShaderStageFlags::FRAGMENT).offset(0).size(16)];
        me.layout = unsafe { d.create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default().set_layouts(&layouts).push_constant_ranges(&ranges), None) }.ctx("vkCreatePipelineLayout")?;
        let sets = 3 * MAX_SLOTS as u32;
        let sizes = [
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::SAMPLED_IMAGE).descriptor_count(4 * sets),
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::SAMPLER).descriptor_count(2 * sets),
        ];
        me.pool = unsafe { d.create_descriptor_pool(&vk::DescriptorPoolCreateInfo::default().max_sets(sets).pool_sizes(&sizes), None) }.ctx("vkCreateDescriptorPool")?;
        me.sampler_point = sampler(device, vk::Filter::NEAREST)?;
        me.sampler_linear = sampler(device, vk::Filter::LINEAR)?;
        me.area = uploaded(device, AREA_SIZE, vk::Format::R8G8_UNORM, AREA_TEX, "smaa area")?;
        me.search = uploaded(device, SEARCH_SIZE, vk::Format::R8_UNORM, SEARCH_TEX, "smaa search")?;
        me.edges_pipe = me.pipeline(c"fs_edges", vk::Format::R8G8_UNORM)?;
        me.weights_pipe = me.pipeline(c"fs_weights", vk::Format::R8G8B8A8_UNORM)?;
        Ok(me)
    }

    fn pipeline(&self, entry: &std::ffi::CStr, format: vk::Format) -> Result<vk::Pipeline, VkError> {
        let stages = [
            vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::VERTEX).module(self.shader).name(c"vs_main"),
            vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::FRAGMENT).module(self.shader).name(entry),
        ];
        let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
        let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default().topology(vk::PrimitiveTopology::TRIANGLE_LIST);
        let viewport = vk::PipelineViewportStateCreateInfo::default().viewport_count(1).scissor_count(1);
        let raster = vk::PipelineRasterizationStateCreateInfo::default().polygon_mode(vk::PolygonMode::FILL).cull_mode(vk::CullModeFlags::NONE).front_face(vk::FrontFace::COUNTER_CLOCKWISE).line_width(1.0);
        let multisample = vk::PipelineMultisampleStateCreateInfo::default().rasterization_samples(vk::SampleCountFlags::TYPE_1);
        let blend_att = [vk::PipelineColorBlendAttachmentState::default().blend_enable(false).color_write_mask(vk::ColorComponentFlags::RGBA)];
        let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_att);
        let states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
        let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&states);
        let formats = [format];
        let mut rendering = vk::PipelineRenderingCreateInfo::default().color_attachment_formats(&formats);
        let info = [vk::GraphicsPipelineCreateInfo::default()
            .push_next(&mut rendering)
            .stages(&stages)
            .vertex_input_state(&vertex_input)
            .input_assembly_state(&input_assembly)
            .viewport_state(&viewport)
            .rasterization_state(&raster)
            .multisample_state(&multisample)
            .color_blend_state(&blend)
            .dynamic_state(&dynamic)
            .layout(self.layout)];
        Ok(unsafe { self.device.raw().create_graphics_pipelines(self.device.pipeline_cache(), &info, None) }.map_err(|(_, e)| VkError::Vk("vkCreateGraphicsPipelines", e))?[0])
    }

    fn blend_pipeline(&mut self, format: vk::Format) -> Result<vk::Pipeline, VkError> {
        if let Some((_, p)) = self.blend_pipes.iter().find(|(f, _)| *f == format.as_raw()) {
            return Ok(*p);
        }
        let p = self.pipeline(c"fs_blend", format)?;
        self.blend_pipes.push((format.as_raw(), p));
        Ok(p)
    }

    /// Makes the slot's edge and blend images and descriptor sets for `extent` and `src` (the world image's view).
    fn prepare_slot(&mut self, slot: usize, extent: vk::Extent2D, src: vk::ImageView) -> Result<(), VkError> {
        let dev = self.device.clone();
        let d = dev.raw();
        let s = slot % MAX_SLOTS;
        if self.slots[s].extent != extent || self.slots[s].edges.is_none() {
            // (the frames in flight, the one being recorded included, may still read the old images: they go when those are done)
            if let Some(t) = self.slots[s].edges.take() {
                dev.retire_target(t);
            }
            if let Some(t) = self.slots[s].blend.take() {
                dev.retire_target(t);
            }
            let usage = vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED;
            self.slots[s].edges = Some(dev.create_target(extent, vk::Format::R8G8_UNORM, usage, vk::ImageAspectFlags::COLOR, "smaa edges")?);
            self.slots[s].blend = Some(dev.create_target(extent, vk::Format::R8G8B8A8_UNORM, usage, vk::ImageAspectFlags::COLOR, "smaa weights")?);
            self.slots[s].extent = extent;
            self.slots[s].bound_src = (vk::ImageView::null(), 0);
        }
        if self.slots[s].sets[0] == vk::DescriptorSet::null() {
            let layouts = [self.set_layout; 3];
            let sets = unsafe { d.allocate_descriptor_sets(&vk::DescriptorSetAllocateInfo::default().descriptor_pool(self.pool).set_layouts(&layouts)) }.ctx("vkAllocateDescriptorSets")?;
            self.slots[s].sets = [sets[0], sets[1], sets[2]];
            self.slots[s].bound_src = (vk::ImageView::null(), 0);
        }
        let (edges_view, blend_view) = match (&self.slots[s].edges, &self.slots[s].blend) {
            (Some(e), Some(b)) => (e.view, b.view),
            _ => return Err(VkError::Missing("the SMAA images")),
        };
        // (a descriptor set is rewritten on a change of the world image only: the commands of an earlier frame may still use it otherwise)
        {
            let key = (src, super::world_generation());
            if self.slots[s].bound_src != key {
                let sets = self.slots[s].sets;
                let read = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
                let area = self.area.view;
                let search = self.search.view;
                // (pass, [A, B, area, search]): the unused bindings name the area image, which is valid
                let plan: [(usize, [vk::ImageView; 4]); 3] = [(0, [src, area, area, area]), (1, [edges_view, area, area, search]), (2, [src, blend_view, area, area])];
                for (pass, views) in plan {
                    let infos: Vec<[vk::DescriptorImageInfo; 1]> = views.iter().map(|v| [vk::DescriptorImageInfo::default().image_view(*v).image_layout(read)]).collect();
                    let samplers = [[vk::DescriptorImageInfo::default().sampler(self.sampler_point)], [vk::DescriptorImageInfo::default().sampler(self.sampler_linear)]];
                    let mut writes: Vec<vk::WriteDescriptorSet> = Vec::new();
                    for (b, info) in infos.iter().enumerate() {
                        writes.push(vk::WriteDescriptorSet::default().dst_set(sets[pass]).dst_binding(b as u32).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).image_info(info));
                    }
                    for (i, info) in samplers.iter().enumerate() {
                        writes.push(vk::WriteDescriptorSet::default().dst_set(sets[pass]).dst_binding(4 + i as u32).descriptor_type(vk::DescriptorType::SAMPLER).image_info(info));
                    }
                    unsafe { d.update_descriptor_sets(&writes, &[]) };
                }
                self.slots[s].bound_src = key;
            }
        }
        Ok(())
    }

    /// Records the three passes on `cmd` (outside any rendering scope): `src_view` (an image in `SHADER_READ_ONLY_OPTIMAL`, the world just drawn) is
    /// filtered into `dst_view` (an image in `COLOR_ATTACHMENT_OPTIMAL`, which it is left in). The caller binds its own state again afterwards.
    pub fn record(&mut self, cmd: vk::CommandBuffer, slot: usize, color_format: vk::Format, src_view: vk::ImageView, dst_view: vk::ImageView, extent: vk::Extent2D) -> Result<(), VkError> {
        self.prepare_slot(slot, extent, src_view)?;
        let blend_pipe = self.blend_pipeline(color_format)?;
        let dev = self.device.clone();
        let d = dev.raw();
        let s = slot % MAX_SLOTS;
        let sl = &self.slots[s];
        let (Some(edges), Some(blend)) = (&sl.edges, &sl.blend) else { return Err(VkError::Missing("the SMAA images")) };
        let range = vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::COLOR).level_count(1).layer_count(1);
        let barrier = |image: vk::Image, from: vk::ImageLayout, to: vk::ImageLayout, src: vk::AccessFlags, dst: vk::AccessFlags| {
            vk::ImageMemoryBarrier::default()
                .old_layout(from)
                .new_layout(to)
                .src_access_mask(src)
                .dst_access_mask(dst)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(image)
                .subresource_range(range)
        };
        let viewport = vk::Viewport { x: 0.0, y: 0.0, width: extent.width as f32, height: extent.height as f32, min_depth: 0.0, max_depth: 1.0 };
        let scissor = vk::Rect2D { offset: vk::Offset2D { x: 0, y: 0 }, extent };
        let push = push_bytes(extent);
        let pass = |view: vk::ImageView, pipe: vk::Pipeline, set: vk::DescriptorSet| unsafe {
            let att = [vk::RenderingAttachmentInfo::default()
                .image_view(view)
                .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                // (every pixel is written)
                .load_op(vk::AttachmentLoadOp::DONT_CARE)
                .store_op(vk::AttachmentStoreOp::STORE)];
            let info = vk::RenderingInfo::default().render_area(scissor).layer_count(1).color_attachments(&att);
            dev.cmd_begin_rendering(cmd, &info);
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, pipe);
            d.cmd_set_viewport(cmd, 0, &[viewport]);
            d.cmd_set_scissor(cmd, 0, &[scissor]);
            d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, self.layout, 0, &[set], &[]);
            d.cmd_push_constants(cmd, self.layout, vk::ShaderStageFlags::FRAGMENT, 0, &push);
            d.cmd_draw(cmd, 3, 1, 0, 0);
            dev.cmd_end_rendering(cmd);
        };
        let attach = vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL;
        let read = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
        let fs = vk::PipelineStageFlags::FRAGMENT_SHADER;
        let co = vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT;
        let colour_after = vk::MemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
            .dst_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_READ | vk::AccessFlags::COLOR_ATTACHMENT_WRITE | vk::AccessFlags::SHADER_READ);
        // SAFETY: `cmd` is recording outside a rendering scope; every object is alive until the frame is done
        unsafe {
            // (the images of the last use of this slot were read by a fragment shader: nothing is kept)
            d.cmd_pipeline_barrier(
                cmd,
                fs,
                co,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[
                    barrier(edges.image, vk::ImageLayout::UNDEFINED, attach, vk::AccessFlags::SHADER_READ, vk::AccessFlags::COLOR_ATTACHMENT_WRITE),
                    barrier(blend.image, vk::ImageLayout::UNDEFINED, attach, vk::AccessFlags::SHADER_READ, vk::AccessFlags::COLOR_ATTACHMENT_WRITE),
                ],
            );
        }
        pass(edges.view, self.edges_pipe, sl.sets[0]);
        // SAFETY: as above
        unsafe { d.cmd_pipeline_barrier(cmd, co, fs, vk::DependencyFlags::empty(), &[], &[], &[barrier(edges.image, attach, read, vk::AccessFlags::COLOR_ATTACHMENT_WRITE, vk::AccessFlags::SHADER_READ)]) };
        pass(blend.view, self.weights_pipe, sl.sets[1]);
        // SAFETY: as above
        unsafe { d.cmd_pipeline_barrier(cmd, co, fs, vk::DependencyFlags::empty(), &[], &[], &[barrier(blend.image, attach, read, vk::AccessFlags::COLOR_ATTACHMENT_WRITE, vk::AccessFlags::SHADER_READ)]) };
        pass(dst_view, blend_pipe, sl.sets[2]);
        // SAFETY: as above
        unsafe { d.cmd_pipeline_barrier(cmd, co, co | fs, vk::DependencyFlags::empty(), &[colour_after], &[], &[]) };
        Ok(())
    }

    /// Releases every Vulkan object (the device is idle or the frames that used them are done).
    pub fn destroy(&mut self) {
        let dev = self.device.clone();
        let d = dev.raw();
        // SAFETY: nothing recorded or in flight uses these objects any more (the caller waited for the device)
        unsafe {
            let _ = d.device_wait_idle();
            for s in &mut self.slots {
                if let Some(mut t) = s.edges.take() {
                    dev.destroy_target(&mut t);
                }
                if let Some(mut t) = s.blend.take() {
                    dev.destroy_target(&mut t);
                }
            }
            dev.destroy_target(&mut self.area);
            dev.destroy_target(&mut self.search);
            for (_, p) in self.blend_pipes.drain(..) {
                d.destroy_pipeline(p, None);
            }
            for p in [&mut self.edges_pipe, &mut self.weights_pipe] {
                if *p != vk::Pipeline::null() {
                    d.destroy_pipeline(*p, None);
                    *p = vk::Pipeline::null();
                }
            }
            if self.pool != vk::DescriptorPool::null() {
                d.destroy_descriptor_pool(self.pool, None);
                self.pool = vk::DescriptorPool::null();
            }
            for s in [&mut self.sampler_point, &mut self.sampler_linear] {
                if *s != vk::Sampler::null() {
                    d.destroy_sampler(*s, None);
                    *s = vk::Sampler::null();
                }
            }
            if self.layout != vk::PipelineLayout::null() {
                d.destroy_pipeline_layout(self.layout, None);
                self.layout = vk::PipelineLayout::null();
            }
            if self.set_layout != vk::DescriptorSetLayout::null() {
                d.destroy_descriptor_set_layout(self.set_layout, None);
                self.set_layout = vk::DescriptorSetLayout::null();
            }
            if self.shader != vk::ShaderModule::null() {
                d.destroy_shader_module(self.shader, None);
                self.shader = vk::ShaderModule::null();
            }
        }
    }
}

impl Drop for Smaa {
    fn drop(&mut self) {
        self.destroy();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tables_have_the_sizes_of_the_reference_textures() {
        assert_eq!(AREA_TEX.len(), (AREA_SIZE.0 * AREA_SIZE.1 * 2) as usize);
        assert_eq!(SEARCH_TEX.len(), (SEARCH_SIZE.0 * SEARCH_SIZE.1) as usize);
        // the first non-zero byte of AreaTex.h (row 0, texel 16: 0x1f in the 34th byte) and the search texture's corners
        assert_eq!(AREA_TEX[33], 0x1f);
        assert_eq!(SEARCH_TEX[0], 0xfe);
    }

    #[test]
    fn the_push_block_is_the_texel_size_then_the_size() {
        let b = push_bytes(vk::Extent2D { width: 800, height: 400 });
        let f = |i: usize| f32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap());
        assert_eq!([f(0), f(1), f(2), f(3)], [1.0 / 800.0, 1.0 / 400.0, 800.0, 400.0]);
    }
}
