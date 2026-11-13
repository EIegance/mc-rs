//! Small Vulkan helpers of the studio host (ST-VK): device-local buffers, images with layers and mips, layout barriers and the pipeline pieces every pass
//! repeats. The mapped host buffer is `particles::tex::HostBuffer`.

use std::sync::Arc;

use ash::vk;
use gpu_allocator::vulkan::Allocation;
use gpu_allocator::MemoryLocation;

use crate::device::Device;
use crate::error::{VkCtx, VkError};

pub use crate::particles::tex::HostBuffer;

/// A device-local buffer.
pub struct GpuBuffer {
    device: Arc<Device>,
    pub buffer: vk::Buffer,
    alloc: Option<Allocation>,
    pub size: u64,
}

impl GpuBuffer {
    pub fn new(device: &Arc<Device>, size: u64, usage: vk::BufferUsageFlags, name: &str) -> Result<GpuBuffer, VkError> {
        let size = size.max(16);
        let buffer = unsafe { device.raw().create_buffer(&vk::BufferCreateInfo::default().size(size).usage(usage), None) }.ctx("vkCreateBuffer")?;
        let req = unsafe { device.raw().get_buffer_memory_requirements(buffer) };
        let alloc = match device.allocate(name, req, MemoryLocation::GpuOnly, true) {
            Ok(a) => a,
            Err(e) => {
                unsafe { device.raw().destroy_buffer(buffer, None) };
                return Err(e);
            }
        };
        if let Err(e) = unsafe { device.raw().bind_buffer_memory(buffer, alloc.memory(), alloc.offset()) } {
            unsafe { device.raw().destroy_buffer(buffer, None) };
            device.free(alloc);
            return Err(VkError::Vk("vkBindBufferMemory", e));
        }
        Ok(GpuBuffer { device: device.clone(), buffer, alloc: Some(alloc), size })
    }
}

impl Drop for GpuBuffer {
    fn drop(&mut self) {
        unsafe { self.device.raw().destroy_buffer(self.buffer, None) };
        if let Some(a) = self.alloc.take() {
            self.device.free(a);
        }
    }
}

/// A 2D image (or array of layers) with its memory and one view over all layers and mips.
pub struct Image {
    device: Arc<Device>,
    pub image: vk::Image,
    pub view: vk::ImageView,
    alloc: Option<Allocation>,
    pub extent: vk::Extent2D,
    pub format: vk::Format,
    pub layers: u32,
    pub mips: u32,
    pub aspect: vk::ImageAspectFlags,
}

impl Image {
    /// A 2D image; its view is an array view when it has more than one layer.
    #[allow(clippy::too_many_arguments)]
    pub fn new(device: &Arc<Device>, extent: vk::Extent2D, format: vk::Format, usage: vk::ImageUsageFlags, aspect: vk::ImageAspectFlags, layers: u32, mips: u32, name: &str) -> Result<Image, VkError> {
        Self::create(device, extent, format, usage, aspect, layers, mips, name, layers > 1)
    }

    /// [`Image::new`] with an array view whatever the layer count (a shader that reads a `texture_2d_array` needs one even for a single layer).
    #[allow(clippy::too_many_arguments)]
    pub fn new_array(device: &Arc<Device>, extent: vk::Extent2D, format: vk::Format, usage: vk::ImageUsageFlags, aspect: vk::ImageAspectFlags, layers: u32, mips: u32, name: &str) -> Result<Image, VkError> {
        Self::create(device, extent, format, usage, aspect, layers, mips, name, true)
    }

    #[allow(clippy::too_many_arguments)]
    fn create(
        device: &Arc<Device>,
        extent: vk::Extent2D,
        format: vk::Format,
        usage: vk::ImageUsageFlags,
        aspect: vk::ImageAspectFlags,
        layers: u32,
        mips: u32,
        name: &str,
        array_view: bool,
    ) -> Result<Image, VkError> {
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(vk::Extent3D { width: extent.width.max(1), height: extent.height.max(1), depth: 1 })
            .mip_levels(mips.max(1))
            .array_layers(layers.max(1))
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(usage)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED);
        let image = unsafe { device.raw().create_image(&info, None) }.ctx("vkCreateImage")?;
        let req = unsafe { device.raw().get_image_memory_requirements(image) };
        let alloc = match device.allocate(name, req, MemoryLocation::GpuOnly, false) {
            Ok(a) => a,
            Err(e) => {
                unsafe { device.raw().destroy_image(image, None) };
                return Err(e);
            }
        };
        if let Err(e) = unsafe { device.raw().bind_image_memory(image, alloc.memory(), alloc.offset()) } {
            unsafe { device.raw().destroy_image(image, None) };
            device.free(alloc);
            return Err(VkError::Vk("vkBindImageMemory", e));
        }
        let view_type = if array_view { vk::ImageViewType::TYPE_2D_ARRAY } else { vk::ImageViewType::TYPE_2D };
        let view_info = vk::ImageViewCreateInfo::default().image(image).view_type(view_type).format(format).subresource_range(
            vk::ImageSubresourceRange::default().aspect_mask(aspect).level_count(mips.max(1)).layer_count(layers.max(1)),
        );
        let view = match unsafe { device.raw().create_image_view(&view_info, None) } {
            Ok(v) => v,
            Err(e) => {
                unsafe { device.raw().destroy_image(image, None) };
                device.free(alloc);
                return Err(VkError::Vk("vkCreateImageView", e));
            }
        };
        Ok(Image { device: device.clone(), image, view, alloc: Some(alloc), extent, format, layers: layers.max(1), mips: mips.max(1), aspect })
    }

    pub fn range(&self) -> vk::ImageSubresourceRange {
        vk::ImageSubresourceRange::default().aspect_mask(self.aspect).level_count(self.mips).layer_count(self.layers)
    }
}

impl Drop for Image {
    fn drop(&mut self) {
        unsafe {
            self.device.raw().destroy_image_view(self.view, None);
            self.device.raw().destroy_image(self.image, None);
        }
        if let Some(a) = self.alloc.take() {
            self.device.free(a);
        }
    }
}

/// One image layout transition with its execution and memory dependency.
#[allow(clippy::too_many_arguments)]
pub fn transition(
    device: &Device,
    cmd: vk::CommandBuffer,
    img: &Image,
    old: vk::ImageLayout,
    new: vk::ImageLayout,
    src_stage: vk::PipelineStageFlags,
    src_access: vk::AccessFlags,
    dst_stage: vk::PipelineStageFlags,
    dst_access: vk::AccessFlags,
) {
    let b = vk::ImageMemoryBarrier::default()
        .old_layout(old)
        .new_layout(new)
        .src_access_mask(src_access)
        .dst_access_mask(dst_access)
        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .image(img.image)
        .subresource_range(img.range());
    // SAFETY: `cmd` is recording; the image is alive
    unsafe { device.raw().cmd_pipeline_barrier(cmd, src_stage, dst_stage, vk::DependencyFlags::empty(), &[], &[], &[b]) };
}

/// A global memory dependency.
pub fn memory_barrier(device: &Device, cmd: vk::CommandBuffer, src_stage: vk::PipelineStageFlags, src: vk::AccessFlags, dst_stage: vk::PipelineStageFlags, dst: vk::AccessFlags) {
    let b = vk::MemoryBarrier::default().src_access_mask(src).dst_access_mask(dst);
    // SAFETY: `cmd` is recording
    unsafe { device.raw().cmd_pipeline_barrier(cmd, src_stage, dst_stage, vk::DependencyFlags::empty(), &[b], &[], &[]) };
}

pub fn shader_module(device: &Device, spirv: &[u32]) -> Result<vk::ShaderModule, VkError> {
    unsafe { device.raw().create_shader_module(&vk::ShaderModuleCreateInfo::default().code(spirv), None) }.ctx("vkCreateShaderModule")
}

/// A descriptor-set layout of single-descriptor bindings `(type, stages)` numbered from 0.
pub fn set_layout(device: &Device, bindings: &[(vk::DescriptorType, vk::ShaderStageFlags)]) -> Result<vk::DescriptorSetLayout, VkError> {
    let b: Vec<vk::DescriptorSetLayoutBinding> = bindings
        .iter()
        .enumerate()
        .map(|(i, (ty, st))| vk::DescriptorSetLayoutBinding::default().binding(i as u32).descriptor_type(*ty).descriptor_count(1).stage_flags(*st))
        .collect();
    unsafe { device.raw().create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&b), None) }.ctx("vkCreateDescriptorSetLayout")
}

pub fn pool(device: &Device, max_sets: u32, sizes: &[(vk::DescriptorType, u32)], free_sets: bool) -> Result<vk::DescriptorPool, VkError> {
    let s: Vec<vk::DescriptorPoolSize> = sizes.iter().map(|(t, n)| vk::DescriptorPoolSize::default().ty(*t).descriptor_count(*n)).collect();
    let flags = if free_sets { vk::DescriptorPoolCreateFlags::FREE_DESCRIPTOR_SET } else { vk::DescriptorPoolCreateFlags::empty() };
    unsafe { device.raw().create_descriptor_pool(&vk::DescriptorPoolCreateInfo::default().max_sets(max_sets).pool_sizes(&s).flags(flags), None) }.ctx("vkCreateDescriptorPool")
}

pub fn alloc_set(device: &Device, pool: vk::DescriptorPool, layout: vk::DescriptorSetLayout) -> Result<vk::DescriptorSet, VkError> {
    let layouts = [layout];
    Ok(unsafe { device.raw().allocate_descriptor_sets(&vk::DescriptorSetAllocateInfo::default().descriptor_pool(pool).set_layouts(&layouts)) }
        .ctx("vkAllocateDescriptorSets")?[0])
}

/// Writes a buffer descriptor.
pub fn write_buffer(device: &Device, set: vk::DescriptorSet, binding: u32, ty: vk::DescriptorType, buffer: vk::Buffer, size: u64) {
    let info = [vk::DescriptorBufferInfo::default().buffer(buffer).offset(0).range(size)];
    let w = vk::WriteDescriptorSet::default().dst_set(set).dst_binding(binding).descriptor_type(ty).buffer_info(&info);
    // SAFETY: the set is not in use by a pending frame (callers write sets they made this frame, or whose frame slot has been waited for)
    unsafe { device.raw().update_descriptor_sets(&[w], &[]) };
}

/// Writes an image descriptor (`sampler` null for a plain sampled image).
pub fn write_image(device: &Device, set: vk::DescriptorSet, binding: u32, ty: vk::DescriptorType, view: vk::ImageView, layout: vk::ImageLayout, sampler: vk::Sampler) {
    let info = [vk::DescriptorImageInfo::default().image_view(view).image_layout(layout).sampler(sampler)];
    let w = vk::WriteDescriptorSet::default().dst_set(set).dst_binding(binding).descriptor_type(ty).image_info(&info);
    // SAFETY: as `write_buffer`
    unsafe { device.raw().update_descriptor_sets(&[w], &[]) };
}

pub fn write_sampler(device: &Device, set: vk::DescriptorSet, binding: u32, sampler: vk::Sampler) {
    let info = [vk::DescriptorImageInfo::default().sampler(sampler)];
    let w = vk::WriteDescriptorSet::default().dst_set(set).dst_binding(binding).descriptor_type(vk::DescriptorType::SAMPLER).image_info(&info);
    // SAFETY: as `write_buffer`
    unsafe { device.raw().update_descriptor_sets(&[w], &[]) };
}

pub fn sampler(device: &Device, linear: bool, mip_linear: bool, anisotropy: f32, repeat: bool) -> Result<vk::Sampler, VkError> {
    let f = if linear { vk::Filter::LINEAR } else { vk::Filter::NEAREST };
    let mode = if repeat { vk::SamplerAddressMode::REPEAT } else { vk::SamplerAddressMode::CLAMP_TO_EDGE };
    let mut info = vk::SamplerCreateInfo::default()
        .mag_filter(f)
        .min_filter(f)
        .mipmap_mode(if mip_linear { vk::SamplerMipmapMode::LINEAR } else { vk::SamplerMipmapMode::NEAREST })
        .address_mode_u(mode)
        .address_mode_v(mode)
        .address_mode_w(mode)
        .max_lod(if mip_linear { vk::LOD_CLAMP_NONE } else { 0.0 });
    if anisotropy > 1.0 && device.max_anisotropy() > 1.0 {
        info = info.anisotropy_enable(true).max_anisotropy(anisotropy.min(device.max_anisotropy()));
    }
    unsafe { device.raw().create_sampler(&info, None) }.ctx("vkCreateSampler")
}

/// The state every studio graphics pipeline shares: dynamic viewport and scissor, one sample, no culling.
pub struct PipeBuilder<'a> {
    pub device: &'a Device,
    pub layout: vk::PipelineLayout,
    pub module: vk::ShaderModule,
    pub vs: &'static std::ffi::CStr,
    pub fs: &'static std::ffi::CStr,
    pub color_format: vk::Format,
    pub depth_format: Option<vk::Format>,
    /// `None`: opaque. `Some(premultiplied)`: alpha blending (SRC_ALPHA / ONE_MINUS_SRC_ALPHA, or ONE / ONE_MINUS_SRC_ALPHA).
    pub blend: Option<bool>,
    pub color_write: bool,
    pub depth_test: bool,
    pub depth_write: bool,
    pub vertex_input: Option<(&'a [vk::VertexInputBindingDescription], &'a [vk::VertexInputAttributeDescription])>,
}

impl PipeBuilder<'_> {
    pub fn build(&self) -> Result<vk::Pipeline, VkError> {
        let stages = [
            vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::VERTEX).module(self.module).name(self.vs),
            vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::FRAGMENT).module(self.module).name(self.fs),
        ];
        let mut vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
        if let Some((b, a)) = self.vertex_input {
            vertex_input = vertex_input.vertex_binding_descriptions(b).vertex_attribute_descriptions(a);
        }
        let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default().topology(vk::PrimitiveTopology::TRIANGLE_LIST);
        let viewport = vk::PipelineViewportStateCreateInfo::default().viewport_count(1).scissor_count(1);
        let raster = vk::PipelineRasterizationStateCreateInfo::default().polygon_mode(vk::PolygonMode::FILL).cull_mode(vk::CullModeFlags::NONE).front_face(vk::FrontFace::COUNTER_CLOCKWISE).line_width(1.0);
        let multisample = vk::PipelineMultisampleStateCreateInfo::default().rasterization_samples(vk::SampleCountFlags::TYPE_1);
        let mask = if self.color_write { vk::ColorComponentFlags::RGBA } else { vk::ColorComponentFlags::empty() };
        let mut att = vk::PipelineColorBlendAttachmentState::default().color_write_mask(mask);
        if let Some(premul) = self.blend {
            let src = if premul { vk::BlendFactor::ONE } else { vk::BlendFactor::SRC_ALPHA };
            att = att
                .blend_enable(true)
                .src_color_blend_factor(src)
                .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
                .color_blend_op(vk::BlendOp::ADD)
                .src_alpha_blend_factor(vk::BlendFactor::ONE)
                .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
                .alpha_blend_op(vk::BlendOp::ADD);
        }
        let atts = [att];
        let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&atts);
        let depth = vk::PipelineDepthStencilStateCreateInfo::default().depth_test_enable(self.depth_test).depth_write_enable(self.depth_write).depth_compare_op(vk::CompareOp::LESS_OR_EQUAL);
        let states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
        let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&states);
        let formats = [self.color_format];
        let mut rendering = vk::PipelineRenderingCreateInfo::default().color_attachment_formats(&formats);
        if let Some(d) = self.depth_format {
            rendering = rendering.depth_attachment_format(d);
        }
        let info = [vk::GraphicsPipelineCreateInfo::default()
            .push_next(&mut rendering)
            .stages(&stages)
            .vertex_input_state(&vertex_input)
            .input_assembly_state(&input_assembly)
            .viewport_state(&viewport)
            .rasterization_state(&raster)
            .multisample_state(&multisample)
            .depth_stencil_state(&depth)
            .color_blend_state(&blend)
            .dynamic_state(&dynamic)
            .layout(self.layout)];
        let p = unsafe { self.device.raw().create_graphics_pipelines(self.device.pipeline_cache(), &info, None) }.map_err(|(_, e)| VkError::Vk("vkCreateGraphicsPipelines", e))?;
        Ok(p[0])
    }
}

/// Sets the dynamic viewport and scissor to a whole `extent`.
pub fn set_full_viewport(device: &Device, cmd: vk::CommandBuffer, extent: vk::Extent2D) {
    let vp = vk::Viewport { x: 0.0, y: 0.0, width: extent.width as f32, height: extent.height as f32, min_depth: 0.0, max_depth: 1.0 };
    // SAFETY: `cmd` is recording
    unsafe {
        device.raw().cmd_set_viewport(cmd, 0, &[vp]);
        device.raw().cmd_set_scissor(cmd, 0, &[vk::Rect2D { offset: vk::Offset2D { x: 0, y: 0 }, extent }]);
    }
}

/// One frame slot's staging buffer: uploads are written at the cursor and copied to their targets by commands of the same frame.
pub struct Stage {
    pub buf: HostBuffer,
    pub cursor: u64,
}

impl Stage {
    pub fn new(device: &Arc<Device>, size: u64) -> Result<Stage, VkError> {
        Ok(Stage { buf: HostBuffer::new(device, size, vk::BufferUsageFlags::TRANSFER_SRC, MemoryLocation::CpuToGpu, "studio staging")?, cursor: 0 })
    }

    pub fn capacity(&self) -> u64 {
        self.buf.size
    }

    pub fn room(&self) -> u64 {
        self.buf.size.saturating_sub(self.cursor)
    }

    /// Writes `bytes` and returns their offset, or `None` when they do not fit.
    pub fn push(&mut self, bytes: &[u8]) -> Result<Option<u64>, VkError> {
        let len = (bytes.len() as u64).next_multiple_of(16);
        if len > self.room() {
            return Ok(None);
        }
        let at = self.cursor;
        self.buf.write(at, bytes)?;
        self.cursor += len;
        Ok(Some(at))
    }
}

/// The bytes of a plain-data slice.
pub fn bytes_of<T: Copy>(v: &[T]) -> &[u8] {
    // SAFETY: the callers pass `repr(C)` types made of 32-bit fields without padding
    unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, std::mem::size_of_val(v)) }
}
