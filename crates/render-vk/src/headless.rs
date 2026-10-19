//! The headless renderer: an offscreen `R8G8B8A8_UNORM` colour target plus a reverse-Z `D32_SFLOAT` depth target, dynamic
//! rendering, one pipeline (the `tri.wgsl` shader with a push constant) and a readback of the colour image. No window, no
//! swapchain: it proves the instance / device / allocator / shader chain end to end and is what the lavapipe test drives.
//!
//! Reverse-Z (`docs/CLIENT_PERF_VULKAN.md` D3): depth is cleared to 0 and the test is `GREATER`, so a larger clip z is nearer.

use ash::vk;
use gpu_allocator::vulkan::{Allocation, AllocationCreateDesc, AllocationScheme, Allocator, AllocatorCreateDesc};
use gpu_allocator::MemoryLocation;

use crate::error::{VkCtx, VkError};
use crate::instance::Instance;
use crate::shaders::{tri_spirv, TriPush};

pub const COLOR_FORMAT: vk::Format = vk::Format::R8G8B8A8_UNORM;
pub const DEPTH_FORMAT: vk::Format = vk::Format::D32_SFLOAT;
/// Clear colour of the target (opaque black).
pub const CLEAR_COLOR: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

#[derive(Debug, Clone, Copy, Default)]
pub struct HeadlessOptions {
    /// Use `VK_KHR_dynamic_rendering` (the extension) even when the device is Vulkan 1.3 (the baseline path of 1.2 devices).
    pub force_khr_dynamic_rendering: bool,
}

/// A read-back frame: tightly packed RGBA8, row 0 at the top.
#[derive(Debug, Clone)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Frame {
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        assert!(x < self.width && y < self.height, "pixel ({x}, {y}) outside {}x{}", self.width, self.height);
        let i = ((y * self.width + x) * 4) as usize;
        [self.rgba[i], self.rgba[i + 1], self.rgba[i + 2], self.rgba[i + 3]]
    }
}

struct Target {
    image: vk::Image,
    view: vk::ImageView,
    alloc: Option<Allocation>,
}

pub struct Headless<'i> {
    instance: &'i Instance,
    device: ash::Device,
    khr: Option<ash::khr::dynamic_rendering::Device>,
    queue: vk::Queue,
    allocator: Option<Allocator>,
    pool: vk::CommandPool,
    cmd: vk::CommandBuffer,
    fence: vk::Fence,
    color: Target,
    depth: Target,
    readback: vk::Buffer,
    readback_alloc: Option<Allocation>,
    shader: vk::ShaderModule,
    layout: vk::PipelineLayout,
    pipeline: vk::Pipeline,
    extent: vk::Extent2D,
    coherent_atom: u64,
}

impl<'i> Headless<'i> {
    pub fn new(instance: &'i Instance, width: u32, height: u32) -> Result<Headless<'i>, VkError> {
        Headless::with_options(instance, width, height, HeadlessOptions::default())
    }

    pub fn with_options(
        instance: &'i Instance,
        width: u32,
        height: u32,
        options: HeadlessOptions,
    ) -> Result<Headless<'i>, VkError> {
        let caps = instance.caps();
        if !caps.api_version.at_least(1, 2) {
            return Err(VkError::Missing("Vulkan 1.2"));
        }
        if !caps.features.dynamic_rendering {
            return Err(VkError::Missing("dynamic rendering"));
        }
        if !caps.formats.d32_sfloat_depth {
            return Err(VkError::Missing("a D32_SFLOAT depth attachment"));
        }
        let family = caps
            .queues
            .families
            .iter()
            .find(|f| f.graphics)
            .map(|f| f.index)
            .ok_or(VkError::NoDevice)?;
        let core13 = caps.api_version.at_least(1, 3) && instance.api_version() >= vk::API_VERSION_1_3;
        let use_khr = options.force_khr_dynamic_rendering || !core13;

        // ---- device ----
        let priorities = [1.0f32];
        let queue_info = [vk::DeviceQueueCreateInfo::default().queue_family_index(family).queue_priorities(&priorities)];
        let mut f13 = vk::PhysicalDeviceVulkan13Features::default().dynamic_rendering(true);
        let mut fdr = vk::PhysicalDeviceDynamicRenderingFeatures::default().dynamic_rendering(true);
        let khr_ext = [ash::khr::dynamic_rendering::NAME.as_ptr()];
        let mut dci = vk::DeviceCreateInfo::default().queue_create_infos(&queue_info);
        if use_khr {
            dci = dci.enabled_extension_names(&khr_ext).push_next(&mut fdr);
        } else {
            dci = dci.push_next(&mut f13);
        }
        let device = unsafe { instance.raw().create_device(instance.physical_device(), &dci, None) }
            .ctx("vkCreateDevice")?;
        let khr = use_khr.then(|| ash::khr::dynamic_rendering::Device::new(instance.raw(), &device));
        let queue = unsafe { device.get_device_queue(family, 0) };

        let mut me = Headless {
            instance,
            device,
            khr,
            queue,
            allocator: None,
            pool: vk::CommandPool::null(),
            cmd: vk::CommandBuffer::null(),
            fence: vk::Fence::null(),
            color: Target { image: vk::Image::null(), view: vk::ImageView::null(), alloc: None },
            depth: Target { image: vk::Image::null(), view: vk::ImageView::null(), alloc: None },
            readback: vk::Buffer::null(),
            readback_alloc: None,
            shader: vk::ShaderModule::null(),
            layout: vk::PipelineLayout::null(),
            pipeline: vk::Pipeline::null(),
            extent: vk::Extent2D { width, height },
            coherent_atom: caps.limits.non_coherent_atom_size.max(1),
        };
        // Any error from here on drops `me`, which destroys whatever was created so far (null handles are skipped).
        me.init(family)?;
        Ok(me)
    }

    fn init(&mut self, family: u32) -> Result<(), VkError> {
        let device = self.device.clone();
        self.allocator = Some(
            Allocator::new(&AllocatorCreateDesc {
                instance: self.instance.raw().clone(),
                device: device.clone(),
                physical_device: self.instance.physical_device(),
                debug_settings: Default::default(),
                buffer_device_address: false,
                allocation_sizes: Default::default(),
            })
            .map_err(|e| VkError::Alloc(e.to_string()))?,
        );

        self.pool = unsafe {
            device.create_command_pool(
                &vk::CommandPoolCreateInfo::default()
                    .queue_family_index(family)
                    .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER),
                None,
            )
        }
        .ctx("vkCreateCommandPool")?;
        self.cmd = unsafe {
            device.allocate_command_buffers(
                &vk::CommandBufferAllocateInfo::default()
                    .command_pool(self.pool)
                    .level(vk::CommandBufferLevel::PRIMARY)
                    .command_buffer_count(1),
            )
        }
        .ctx("vkAllocateCommandBuffers")?[0];
        self.fence = unsafe { device.create_fence(&vk::FenceCreateInfo::default(), None) }.ctx("vkCreateFence")?;

        self.color = self.create_target(
            COLOR_FORMAT,
            vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC,
            vk::ImageAspectFlags::COLOR,
            "headless color",
        )?;
        self.depth = self.create_target(
            DEPTH_FORMAT,
            vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT,
            vk::ImageAspectFlags::DEPTH,
            "headless depth",
        )?;

        let size = u64::from(self.extent.width) * u64::from(self.extent.height) * 4;
        self.readback = unsafe {
            device.create_buffer(
                &vk::BufferCreateInfo::default().size(size).usage(vk::BufferUsageFlags::TRANSFER_DST),
                None,
            )
        }
        .ctx("vkCreateBuffer")?;
        let req = unsafe { device.get_buffer_memory_requirements(self.readback) };
        let alloc = self.allocate("headless readback", req, MemoryLocation::GpuToCpu, true)?;
        unsafe { device.bind_buffer_memory(self.readback, alloc.memory(), alloc.offset()) }.ctx("vkBindBufferMemory")?;
        self.readback_alloc = Some(alloc);

        // ---- pipeline ----
        let words = tri_spirv();
        self.shader = unsafe { device.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&words), None) }
            .ctx("vkCreateShaderModule")?;
        let ranges = [vk::PushConstantRange::default()
            .stage_flags(vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT)
            .offset(0)
            .size(TriPush::SIZE)];
        if self.instance.caps().limits.max_push_constants_size < TriPush::SIZE {
            return Err(VkError::Missing("32 bytes of push constants"));
        }
        self.layout = unsafe {
            device.create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default().push_constant_ranges(&ranges), None)
        }
        .ctx("vkCreatePipelineLayout")?;

        let stages = [
            vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::VERTEX)
                .module(self.shader)
                .name(c"vs_main"),
            vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::FRAGMENT)
                .module(self.shader)
                .name(c"fs_main"),
        ];
        let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
        let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default().topology(vk::PrimitiveTopology::TRIANGLE_LIST);
        let viewport = vk::PipelineViewportStateCreateInfo::default().viewport_count(1).scissor_count(1);
        let raster = vk::PipelineRasterizationStateCreateInfo::default()
            .polygon_mode(vk::PolygonMode::FILL)
            .cull_mode(vk::CullModeFlags::NONE)
            .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
            .line_width(1.0);
        let multisample =
            vk::PipelineMultisampleStateCreateInfo::default().rasterization_samples(vk::SampleCountFlags::TYPE_1);
        // reverse-Z: clear 0, nearer = larger
        let depth_state = vk::PipelineDepthStencilStateCreateInfo::default()
            .depth_test_enable(true)
            .depth_write_enable(true)
            .depth_compare_op(vk::CompareOp::GREATER);
        let blend_att = [vk::PipelineColorBlendAttachmentState::default().color_write_mask(vk::ColorComponentFlags::RGBA)];
        let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_att);
        let dynamic_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
        let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);
        let color_formats = [COLOR_FORMAT];
        let mut rendering = vk::PipelineRenderingCreateInfo::default()
            .color_attachment_formats(&color_formats)
            .depth_attachment_format(DEPTH_FORMAT);
        let pci = [vk::GraphicsPipelineCreateInfo::default()
            .push_next(&mut rendering)
            .stages(&stages)
            .vertex_input_state(&vertex_input)
            .input_assembly_state(&input_assembly)
            .viewport_state(&viewport)
            .rasterization_state(&raster)
            .multisample_state(&multisample)
            .depth_stencil_state(&depth_state)
            .color_blend_state(&blend)
            .dynamic_state(&dynamic)
            .layout(self.layout)];
        self.pipeline = unsafe { device.create_graphics_pipelines(vk::PipelineCache::null(), &pci, None) }
            .map_err(|(_, e)| VkError::Vk("vkCreateGraphicsPipelines", e))?[0];
        Ok(())
    }

    fn allocate(
        &mut self,
        name: &str,
        requirements: vk::MemoryRequirements,
        location: MemoryLocation,
        linear: bool,
    ) -> Result<Allocation, VkError> {
        self.allocator
            .as_mut()
            .ok_or_else(|| VkError::Alloc("no allocator".into()))?
            .allocate(&AllocationCreateDesc {
                name,
                requirements,
                location,
                linear,
                allocation_scheme: AllocationScheme::GpuAllocatorManaged,
            })
            .map_err(|e| VkError::Alloc(e.to_string()))
    }

    fn create_target(
        &mut self,
        format: vk::Format,
        usage: vk::ImageUsageFlags,
        aspect: vk::ImageAspectFlags,
        name: &str,
    ) -> Result<Target, VkError> {
        let device = self.device.clone();
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(vk::Extent3D { width: self.extent.width, height: self.extent.height, depth: 1 })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(usage)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED);
        let image = unsafe { device.create_image(&info, None) }.ctx("vkCreateImage")?;
        let mut target = Target { image, view: vk::ImageView::null(), alloc: None };
        // `target` is returned to the caller only when complete; on error free what exists
        let req = unsafe { device.get_image_memory_requirements(image) };
        let alloc = match self.allocate(name, req, MemoryLocation::GpuOnly, false) {
            Ok(a) => a,
            Err(e) => {
                unsafe { device.destroy_image(image, None) };
                return Err(e);
            }
        };
        let bound = unsafe { device.bind_image_memory(image, alloc.memory(), alloc.offset()) };
        target.alloc = Some(alloc);
        if let Err(e) = bound {
            self.destroy_target(&mut target);
            return Err(VkError::Vk("vkBindImageMemory", e));
        }
        let view_info = vk::ImageViewCreateInfo::default()
            .image(image)
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(format)
            .subresource_range(
                vk::ImageSubresourceRange::default().aspect_mask(aspect).level_count(1).layer_count(1),
            );
        match unsafe { device.create_image_view(&view_info, None) } {
            Ok(v) => target.view = v,
            Err(e) => {
                self.destroy_target(&mut target);
                return Err(VkError::Vk("vkCreateImageView", e));
            }
        }
        Ok(target)
    }

    fn destroy_target(&mut self, t: &mut Target) {
        unsafe {
            if t.view != vk::ImageView::null() {
                self.device.destroy_image_view(t.view, None);
                t.view = vk::ImageView::null();
            }
            if t.image != vk::Image::null() {
                self.device.destroy_image(t.image, None);
                t.image = vk::Image::null();
            }
        }
        if let (Some(a), Some(al)) = (t.alloc.take(), self.allocator.as_mut()) {
            let _ = al.free(a);
        }
    }

    /// True when rendering goes through `VK_KHR_dynamic_rendering` (forced, or a device below Vulkan 1.3); false for core 1.3.
    pub fn uses_khr_dynamic_rendering(&self) -> bool {
        self.khr.is_some()
    }

    pub fn extent(&self) -> (u32, u32) {
        (self.extent.width, self.extent.height)
    }

    /// Clears the targets (colour `CLEAR_COLOR`, depth 0), draws one triangle per push block in order, and reads the colour
    /// image back.
    pub fn render(&mut self, draws: &[TriPush]) -> Result<Frame, VkError> {
        let d = &self.device;
        let cmd = self.cmd;
        let full = vk::Rect2D { offset: vk::Offset2D { x: 0, y: 0 }, extent: self.extent };
        unsafe {
            d.reset_command_buffer(cmd, vk::CommandBufferResetFlags::empty()).ctx("vkResetCommandBuffer")?;
            d.begin_command_buffer(
                cmd,
                &vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
            )
            .ctx("vkBeginCommandBuffer")?;

            let color_range = vk::ImageSubresourceRange::default()
                .aspect_mask(vk::ImageAspectFlags::COLOR)
                .level_count(1)
                .layer_count(1);
            let depth_range = color_range.aspect_mask(vk::ImageAspectFlags::DEPTH);
            let to_color = vk::ImageMemoryBarrier::default()
                .old_layout(vk::ImageLayout::UNDEFINED)
                .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .dst_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(self.color.image)
                .subresource_range(color_range);
            d.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TOP_OF_PIPE,
                vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_color],
            );
            let to_depth = vk::ImageMemoryBarrier::default()
                .old_layout(vk::ImageLayout::UNDEFINED)
                .new_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
                .dst_access_mask(
                    vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_READ | vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE,
                )
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(self.depth.image)
                .subresource_range(depth_range);
            d.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TOP_OF_PIPE,
                vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS | vk::PipelineStageFlags::LATE_FRAGMENT_TESTS,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_depth],
            );

            let color_att = [vk::RenderingAttachmentInfo::default()
                .image_view(self.color.view)
                .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .load_op(vk::AttachmentLoadOp::CLEAR)
                .store_op(vk::AttachmentStoreOp::STORE)
                .clear_value(vk::ClearValue { color: vk::ClearColorValue { float32: CLEAR_COLOR } })];
            let depth_att = vk::RenderingAttachmentInfo::default()
                .image_view(self.depth.view)
                .image_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
                .load_op(vk::AttachmentLoadOp::CLEAR)
                .store_op(vk::AttachmentStoreOp::DONT_CARE)
                .clear_value(vk::ClearValue { depth_stencil: vk::ClearDepthStencilValue { depth: 0.0, stencil: 0 } });
            let rendering = vk::RenderingInfo::default()
                .render_area(full)
                .layer_count(1)
                .color_attachments(&color_att)
                .depth_attachment(&depth_att);
            match &self.khr {
                Some(k) => k.cmd_begin_rendering(cmd, &rendering),
                None => d.cmd_begin_rendering(cmd, &rendering),
            }
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, self.pipeline);
            d.cmd_set_viewport(
                cmd,
                0,
                &[vk::Viewport {
                    x: 0.0,
                    y: 0.0,
                    width: self.extent.width as f32,
                    height: self.extent.height as f32,
                    min_depth: 0.0,
                    max_depth: 1.0,
                }],
            );
            d.cmd_set_scissor(cmd, 0, &[full]);
            for draw in draws {
                d.cmd_push_constants(
                    cmd,
                    self.layout,
                    vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                    0,
                    &draw.to_bytes(),
                );
                d.cmd_draw(cmd, 3, 1, 0, 0);
            }
            match &self.khr {
                Some(k) => k.cmd_end_rendering(cmd),
                None => d.cmd_end_rendering(cmd),
            }

            let to_src = vk::ImageMemoryBarrier::default()
                .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .new_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                .src_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
                .dst_access_mask(vk::AccessFlags::TRANSFER_READ)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(self.color.image)
                .subresource_range(color_range);
            d.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_src],
            );
            let region = vk::BufferImageCopy::default()
                .image_subresource(
                    vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).layer_count(1),
                )
                .image_extent(vk::Extent3D { width: self.extent.width, height: self.extent.height, depth: 1 });
            d.cmd_copy_image_to_buffer(
                cmd,
                self.color.image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                self.readback,
                &[region],
            );
            let to_host = vk::BufferMemoryBarrier::default()
                .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                .dst_access_mask(vk::AccessFlags::HOST_READ)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .buffer(self.readback)
                .offset(0)
                .size(vk::WHOLE_SIZE);
            d.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::HOST,
                vk::DependencyFlags::empty(),
                &[],
                &[to_host],
                &[],
            );
            d.end_command_buffer(cmd).ctx("vkEndCommandBuffer")?;

            d.reset_fences(&[self.fence]).ctx("vkResetFences")?;
            let cmds = [cmd];
            d.queue_submit(self.queue, &[vk::SubmitInfo::default().command_buffers(&cmds)], self.fence)
                .ctx("vkQueueSubmit")?;
            d.wait_for_fences(&[self.fence], true, u64::MAX).ctx("vkWaitForFences")?;
        }

        let alloc = self.readback_alloc.as_ref().ok_or_else(|| VkError::Alloc("no readback".into()))?;
        if !alloc.memory_properties().contains(vk::MemoryPropertyFlags::HOST_COHERENT) {
            let off = alloc.offset() / self.coherent_atom * self.coherent_atom;
            let range = vk::MappedMemoryRange::default().memory(unsafe { alloc.memory() }).offset(off).size(vk::WHOLE_SIZE);
            unsafe { self.device.invalidate_mapped_memory_ranges(&[range]) }.ctx("vkInvalidateMappedMemoryRanges")?;
        }
        let len = (self.extent.width * self.extent.height * 4) as usize;
        let rgba = alloc
            .mapped_slice()
            .ok_or_else(|| VkError::Alloc("readback buffer is not mapped".into()))?
            .get(..len)
            .ok_or_else(|| VkError::Alloc("readback buffer too small".into()))?
            .to_vec();
        Ok(Frame { width: self.extent.width, height: self.extent.height, rgba })
    }
}

impl Drop for Headless<'_> {
    fn drop(&mut self) {
        unsafe {
            let _ = self.device.device_wait_idle();
        }
        let mut color = Target { image: self.color.image, view: self.color.view, alloc: self.color.alloc.take() };
        let mut depth = Target { image: self.depth.image, view: self.depth.view, alloc: self.depth.alloc.take() };
        self.destroy_target(&mut color);
        self.destroy_target(&mut depth);
        unsafe {
            if self.pipeline != vk::Pipeline::null() {
                self.device.destroy_pipeline(self.pipeline, None);
            }
            if self.layout != vk::PipelineLayout::null() {
                self.device.destroy_pipeline_layout(self.layout, None);
            }
            if self.shader != vk::ShaderModule::null() {
                self.device.destroy_shader_module(self.shader, None);
            }
            if self.readback != vk::Buffer::null() {
                self.device.destroy_buffer(self.readback, None);
            }
        }
        if let (Some(a), Some(al)) = (self.readback_alloc.take(), self.allocator.as_mut()) {
            let _ = al.free(a);
        }
        // the allocator must go before the device
        self.allocator = None;
        unsafe {
            if self.fence != vk::Fence::null() {
                self.device.destroy_fence(self.fence, None);
            }
            if self.pool != vk::CommandPool::null() {
                self.device.destroy_command_pool(self.pool, None);
            }
            self.device.destroy_device(None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[should_panic(expected = "outside")]
    fn frame_pixel_x_out_of_range_panics() {
        let f = Frame { width: 2, height: 2, rgba: vec![0; 16] };
        f.pixel(2, 0);
    }

    #[test]
    #[should_panic(expected = "outside")]
    fn frame_pixel_y_out_of_range_panics() {
        let f = Frame { width: 2, height: 2, rgba: vec![0; 16] };
        f.pixel(0, 2);
    }

    #[test]
    fn frame_pixel_indexing() {
        let f = Frame { width: 2, height: 2, rgba: (0..16).collect() };
        assert_eq!(f.pixel(0, 0), [0, 1, 2, 3]);
        assert_eq!(f.pixel(1, 0), [4, 5, 6, 7]);
        assert_eq!(f.pixel(0, 1), [8, 9, 10, 11]);
        assert_eq!(f.pixel(1, 1), [12, 13, 14, 15]);
    }
}
