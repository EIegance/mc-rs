//! The FXAA pass (F2): reads the world image the frame was drawn into (`AaCtx::scene`) and writes the anti-aliased picture into the frame's
//! colour image. Recorded by the emulator when the world ends; the shader is `shaders/fxaa.wgsl`.

use std::collections::HashMap;
use std::sync::Arc;

use ash::vk;

use crate::device::Device;
use crate::error::{VkCtx, VkError};
use crate::shaders::fxaa_spirv;

/// FXAA 3.11's shipped "default" tuning: how much the sub-pixel aliasing is blended, the relative edge threshold and the dark-area minimum.
pub const SUBPIX: f32 = 0.75;
pub const EDGE_THRESHOLD: f32 = 0.166;
pub const EDGE_THRESHOLD_MIN: f32 = 0.0833;

/// The push-constant block of `fxaa.wgsl` (24 bytes used).
pub fn push_bytes(extent: vk::Extent2D) -> [u8; 24] {
    let vals = [1.0 / extent.width.max(1) as f32, 1.0 / extent.height.max(1) as f32, SUBPIX, EDGE_THRESHOLD, EDGE_THRESHOLD_MIN, 0.0];
    let mut out = [0u8; 24];
    for (i, v) in vals.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    out
}

pub struct Fxaa {
    device: Arc<Device>,
    shader: vk::ShaderModule,
    set_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    pool: vk::DescriptorPool,
    set: vk::DescriptorSet,
    sampler: vk::Sampler,
    /// The view the descriptor set currently names (the scene image is made again on a resize).
    bound_view: vk::ImageView,
    pipelines: HashMap<i32, vk::Pipeline>,
}

impl Fxaa {
    pub fn new(device: &Arc<Device>) -> Result<Fxaa, VkError> {
        let d = device.raw();
        let mut me = Fxaa {
            device: device.clone(),
            shader: vk::ShaderModule::null(),
            set_layout: vk::DescriptorSetLayout::null(),
            layout: vk::PipelineLayout::null(),
            pool: vk::DescriptorPool::null(),
            set: vk::DescriptorSet::null(),
            sampler: vk::Sampler::null(),
            bound_view: vk::ImageView::null(),
            pipelines: HashMap::new(),
        };
        // (on an error from here `Drop` destroys what exists)
        let spirv = fxaa_spirv();
        me.shader = unsafe { d.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&spirv), None) }.ctx("vkCreateShaderModule")?;
        let bindings = [
            vk::DescriptorSetLayoutBinding::default().binding(0).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).descriptor_count(1).stage_flags(vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default().binding(1).descriptor_type(vk::DescriptorType::SAMPLER).descriptor_count(1).stage_flags(vk::ShaderStageFlags::FRAGMENT),
        ];
        me.set_layout = unsafe { d.create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings), None) }
            .ctx("vkCreateDescriptorSetLayout")?;
        let layouts = [me.set_layout];
        let ranges = [vk::PushConstantRange::default().stage_flags(vk::ShaderStageFlags::FRAGMENT).offset(0).size(24)];
        me.layout = unsafe { d.create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default().set_layouts(&layouts).push_constant_ranges(&ranges), None) }
            .ctx("vkCreatePipelineLayout")?;
        let sizes = [
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::SAMPLED_IMAGE).descriptor_count(1),
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::SAMPLER).descriptor_count(1),
        ];
        me.pool = unsafe { d.create_descriptor_pool(&vk::DescriptorPoolCreateInfo::default().max_sets(1).pool_sizes(&sizes), None) }
            .ctx("vkCreateDescriptorPool")?;
        me.set = unsafe { d.allocate_descriptor_sets(&vk::DescriptorSetAllocateInfo::default().descriptor_pool(me.pool).set_layouts(&layouts)) }
            .ctx("vkAllocateDescriptorSets")?[0];
        // bilinear: the algorithm moves its lookup by sub-texel steps and relies on the filter
        me.sampler = unsafe {
            d.create_sampler(
                &vk::SamplerCreateInfo::default()
                    .mag_filter(vk::Filter::LINEAR)
                    .min_filter(vk::Filter::LINEAR)
                    .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
                    .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                    .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                    .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE),
                None,
            )
        }
        .ctx("vkCreateSampler")?;
        let samp = [vk::DescriptorImageInfo::default().sampler(me.sampler)];
        let w = vk::WriteDescriptorSet::default().dst_set(me.set).dst_binding(1).descriptor_type(vk::DescriptorType::SAMPLER).image_info(&samp);
        unsafe { d.update_descriptor_sets(&[w], &[]) };
        Ok(me)
    }

    fn pipeline(&mut self, color_format: vk::Format) -> Result<vk::Pipeline, VkError> {
        if let Some(p) = self.pipelines.get(&color_format.as_raw()) {
            return Ok(*p);
        }
        let stages = [
            vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::VERTEX).module(self.shader).name(c"vs_main"),
            vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::FRAGMENT).module(self.shader).name(c"fs_main"),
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
        let formats = [color_format];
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
        let p = unsafe { self.device.raw().create_graphics_pipelines(vk::PipelineCache::null(), &info, None) }
            .map_err(|(_, e)| VkError::Vk("vkCreateGraphicsPipelines", e))?[0];
        self.pipelines.insert(color_format.as_raw(), p);
        Ok(p)
    }

    /// Records the pass on `cmd` (outside any rendering scope): `scene` (in `COLOR_ATTACHMENT_OPTIMAL`, just drawn) is read and the result
    /// replaces the whole of `color_view` (in `COLOR_ATTACHMENT_OPTIMAL`, which it is left in). The caller binds its own state again afterwards.
    pub fn record(
        &mut self,
        cmd: vk::CommandBuffer,
        color_format: vk::Format,
        color_view: vk::ImageView,
        scene: (vk::Image, vk::ImageView),
        extent: vk::Extent2D,
    ) -> Result<(), VkError> {
        let pipeline = self.pipeline(color_format)?;
        let dev = self.device.clone();
        let d = dev.raw();
        if self.bound_view != scene.1 {
            // (the images of earlier frames that used the old view are complete: a resize waits for the device)
            let image = [vk::DescriptorImageInfo::default().image_view(scene.1).image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
            let w = vk::WriteDescriptorSet::default().dst_set(self.set).dst_binding(0).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).image_info(&image);
            unsafe { d.update_descriptor_sets(&[w], &[]) };
            self.bound_view = scene.1;
        }
        let range = vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::COLOR).level_count(1).layer_count(1);
        let to_read = vk::ImageMemoryBarrier::default()
            .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
            .src_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
            .dst_access_mask(vk::AccessFlags::SHADER_READ)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(scene.0)
            .subresource_range(range);
        // what the pass writes is read by the GUI's `LOAD` (and its blending) in the next scope
        let colour_after = vk::MemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
            .dst_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_READ | vk::AccessFlags::COLOR_ATTACHMENT_WRITE);
        let att = [vk::RenderingAttachmentInfo::default()
            .image_view(color_view)
            .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            // (every pixel is written)
            .load_op(vk::AttachmentLoadOp::DONT_CARE)
            .store_op(vk::AttachmentStoreOp::STORE)];
        let info = vk::RenderingInfo::default().render_area(vk::Rect2D { offset: vk::Offset2D { x: 0, y: 0 }, extent }).layer_count(1).color_attachments(&att);
        let viewport = vk::Viewport { x: 0.0, y: 0.0, width: extent.width as f32, height: extent.height as f32, min_depth: 0.0, max_depth: 1.0 };
        // SAFETY: `cmd` is recording outside a rendering scope; every object is alive until the frame is done
        unsafe {
            d.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                vk::PipelineStageFlags::FRAGMENT_SHADER | vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                vk::DependencyFlags::empty(),
                &[colour_after],
                &[],
                &[to_read],
            );
            dev.cmd_begin_rendering(cmd, &info);
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, pipeline);
            d.cmd_set_viewport(cmd, 0, &[viewport]);
            d.cmd_set_scissor(cmd, 0, &[vk::Rect2D { offset: vk::Offset2D { x: 0, y: 0 }, extent }]);
            d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, self.layout, 0, &[self.set], &[]);
            d.cmd_push_constants(cmd, self.layout, vk::ShaderStageFlags::FRAGMENT, 0, &push_bytes(extent));
            d.cmd_draw(cmd, 3, 1, 0, 0);
            dev.cmd_end_rendering(cmd);
            d.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                vk::DependencyFlags::empty(),
                &[colour_after],
                &[],
                &[],
            );
        }
        Ok(())
    }

    /// Releases every Vulkan object (the device is idle or the frames that used them are done).
    pub fn destroy(&mut self) {
        let d = self.device.raw();
        // SAFETY: nothing recorded or in flight uses these objects any more (the caller waited for the device)
        unsafe {
            for (_, p) in self.pipelines.drain() {
                d.destroy_pipeline(p, None);
            }
            if self.sampler != vk::Sampler::null() {
                d.destroy_sampler(self.sampler, None);
                self.sampler = vk::Sampler::null();
            }
            if self.pool != vk::DescriptorPool::null() {
                d.destroy_descriptor_pool(self.pool, None);
                self.pool = vk::DescriptorPool::null();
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

impl Drop for Fxaa {
    fn drop(&mut self) {
        self.destroy();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_push_block_has_the_texel_size_and_the_tuning_in_the_order_the_shader_reads() {
        let b = push_bytes(vk::Extent2D { width: 800, height: 400 });
        let f = |i: usize| f32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap());
        assert_eq!([f(0), f(1)], [1.0 / 800.0, 1.0 / 400.0]);
        assert_eq!([f(2), f(3), f(4)], [0.75, 0.166, 0.0833]);
        // a zero-sized target does not divide by zero
        assert!(f32::from_le_bytes(push_bytes(vk::Extent2D { width: 0, height: 0 })[0..4].try_into().unwrap()).is_finite());
    }
}
