//! The GPU half of the micro-bench: the private resources, the pipelines and the six tests (`fill`, `blend`, `tex`, `aniso`, `alu`, `bw`). Every
//! test is a closure that records `n` repeats of its work into one command buffer between two timestamps; `timing.rs` decides `n` and takes the minimum.

use std::sync::Arc;
use std::time::Instant;

use ash::vk;
use gpu_allocator::vulkan::Allocation;
use gpu_allocator::MemoryLocation;

use super::timing::{ms_from, Clock};
use super::Plan;
use crate::device::{Device, Target};
use crate::error::{VkCtx, VkError};
use crate::particles::tex::HostBuffer;

const COLOR_FORMAT: vk::Format = vk::Format::R8G8B8A8_UNORM;
/// The threads of the compute test: 4096 groups of 64.
const ALU_GROUPS: u32 = 4096;

/// A device-local storage buffer.
struct GpuBuffer {
    buffer: vk::Buffer,
    alloc: Option<Allocation>,
}

impl GpuBuffer {
    fn new(device: &Device, size: u64, name: &str) -> Result<GpuBuffer, VkError> {
        let info = vk::BufferCreateInfo::default().size(size).usage(vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST);
        let buffer = unsafe { device.raw().create_buffer(&info, None) }.ctx("vkCreateBuffer")?;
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
        Ok(GpuBuffer { buffer, alloc: Some(alloc) })
    }

    fn destroy(&mut self, device: &Device) {
        unsafe { device.raw().destroy_buffer(self.buffer, None) };
        self.buffer = vk::Buffer::null();
        if let Some(a) = self.alloc.take() {
            device.free(a);
        }
    }
}

/// Which pipeline a graphics test draws with.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Raster {
    Opaque,
    Blend,
}

/// Everything the tests need, built once per bench. Dropping it frees it (after the device is idle); [`Gpu::leak`] is for a hang: the GPU may still
/// be running our commands, so nothing is destroyed.
pub struct Gpu {
    device: Arc<Device>,
    extent: vk::Extent2D,
    tex_size: u32,
    buffer_bytes: u64,
    leak: bool,
    color: Target,
    tex: Target,
    sampler_trilinear: vk::Sampler,
    sampler_aniso: vk::Sampler,
    /// Whether the device has anisotropic filtering at all.
    pub has_aniso: bool,
    tex_set_layout: vk::DescriptorSetLayout,
    buf_set_layout: vk::DescriptorSetLayout,
    pool: vk::DescriptorPool,
    tex_sets: [vk::DescriptorSet; 2],
    buf_set: vk::DescriptorSet,
    fill_layout: vk::PipelineLayout,
    tex_layout: vk::PipelineLayout,
    buf_layout: vk::PipelineLayout,
    modules: Vec<vk::ShaderModule>,
    fill_opaque: vk::Pipeline,
    fill_blend: vk::Pipeline,
    tex_pipe: vk::Pipeline,
    alu_pipe: vk::Pipeline,
    bw_pipe: vk::Pipeline,
    noise_pipe: vk::Pipeline,
    buf_a: GpuBuffer,
    buf_b: GpuBuffer,
    query_pool: vk::QueryPool,
    cmd_pool: vk::CommandPool,
    fence: vk::Fence,
    /// Set when a submit was timed by the wall clock.
    pub fence_clock_used: bool,
}

fn module(device: &Device, spirv: &[u32]) -> Result<vk::ShaderModule, VkError> {
    unsafe { device.raw().create_shader_module(&vk::ShaderModuleCreateInfo::default().code(spirv), None) }.ctx("vkCreateShaderModule")
}

/// xorshift noise: every texel differs, so that no compression scheme makes the image cheap to read.
fn noise(bytes: usize) -> Vec<u8> {
    let mut x = 0x9E37_79B9u32;
    let mut out = Vec::with_capacity(bytes);
    while out.len() < bytes {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        out.extend_from_slice(&x.to_le_bytes());
    }
    out.truncate(bytes);
    out
}

fn barrier(image: vk::Image, mips: u32, old: vk::ImageLayout, new: vk::ImageLayout, src: vk::AccessFlags, dst: vk::AccessFlags) -> vk::ImageMemoryBarrier<'static> {
    vk::ImageMemoryBarrier::default()
        .old_layout(old)
        .new_layout(new)
        .src_access_mask(src)
        .dst_access_mask(dst)
        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .image(image)
        .subresource_range(vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::COLOR).level_count(mips).layer_count(1))
}

fn push_bytes(words: [u32; 4]) -> [u8; 16] {
    let mut out = [0u8; 16];
    for (i, w) in words.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&w.to_le_bytes());
    }
    out
}

impl Gpu {
    /// Builds the resources and the pipelines (the five pipelines compile in parallel). Nothing is submitted for timing yet.
    pub fn new(device: &Arc<Device>, plan: &Plan) -> Result<Gpu, VkError> {
        let d = device.raw();
        let extent = vk::Extent2D { width: plan.extent.0, height: plan.extent.1 };
        let mut me = Gpu {
            device: device.clone(),
            extent,
            tex_size: plan.tex_size,
            buffer_bytes: plan.buffer_bytes,
            leak: false,
            color: Target::null(),
            tex: Target::null(),
            sampler_trilinear: vk::Sampler::null(),
            sampler_aniso: vk::Sampler::null(),
            has_aniso: device.max_anisotropy() > 1.0,
            tex_set_layout: vk::DescriptorSetLayout::null(),
            buf_set_layout: vk::DescriptorSetLayout::null(),
            pool: vk::DescriptorPool::null(),
            tex_sets: [vk::DescriptorSet::null(); 2],
            buf_set: vk::DescriptorSet::null(),
            fill_layout: vk::PipelineLayout::null(),
            tex_layout: vk::PipelineLayout::null(),
            buf_layout: vk::PipelineLayout::null(),
            modules: Vec::new(),
            fill_opaque: vk::Pipeline::null(),
            fill_blend: vk::Pipeline::null(),
            tex_pipe: vk::Pipeline::null(),
            alu_pipe: vk::Pipeline::null(),
            bw_pipe: vk::Pipeline::null(),
            noise_pipe: vk::Pipeline::null(),
            buf_a: GpuBuffer { buffer: vk::Buffer::null(), alloc: None },
            buf_b: GpuBuffer { buffer: vk::Buffer::null(), alloc: None },
            query_pool: vk::QueryPool::null(),
            cmd_pool: vk::CommandPool::null(),
            fence: vk::Fence::null(),
            fence_clock_used: false,
        };
        // (on an error from here `Drop` destroys what exists: every destroy call takes a null handle)
        me.color = device.create_target(extent, COLOR_FORMAT, vk::ImageUsageFlags::COLOR_ATTACHMENT, vk::ImageAspectFlags::COLOR, "microbench colour")?;
        let mips = 32 - plan.tex_size.leading_zeros();
        me.tex = device.create_target_mips(
            vk::Extent2D { width: plan.tex_size, height: plan.tex_size },
            COLOR_FORMAT,
            vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST,
            vk::ImageAspectFlags::COLOR,
            "microbench texture",
            mips,
        )?;
        me.upload_texture(mips)?;
        me.buf_a = GpuBuffer::new(device, plan.buffer_bytes, "microbench buffer a")?;
        me.buf_b = GpuBuffer::new(device, plan.buffer_bytes, "microbench buffer b")?;
        let (a, b) = (me.buf_a.buffer, me.buf_b.buffer);

        let sampler = |aniso: f32| {
            let mut info = vk::SamplerCreateInfo::default()
                .mag_filter(vk::Filter::LINEAR)
                .min_filter(vk::Filter::LINEAR)
                .mipmap_mode(vk::SamplerMipmapMode::LINEAR)
                .address_mode_u(vk::SamplerAddressMode::REPEAT)
                .address_mode_v(vk::SamplerAddressMode::REPEAT)
                .address_mode_w(vk::SamplerAddressMode::REPEAT)
                .max_lod(16.0);
            if aniso > 1.0 {
                info = info.anisotropy_enable(true).max_anisotropy(aniso);
            }
            unsafe { d.create_sampler(&info, None) }.ctx("vkCreateSampler")
        };
        me.sampler_trilinear = sampler(1.0)?;
        if me.has_aniso {
            me.sampler_aniso = sampler(device.max_anisotropy().min(16.0))?;
        }

        let frag = vk::ShaderStageFlags::FRAGMENT;
        let tex_bindings = [
            vk::DescriptorSetLayoutBinding::default().binding(0).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).descriptor_count(1).stage_flags(frag),
            vk::DescriptorSetLayoutBinding::default().binding(1).descriptor_type(vk::DescriptorType::SAMPLER).descriptor_count(1).stage_flags(frag),
        ];
        me.tex_set_layout = unsafe { d.create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&tex_bindings), None) }.ctx("vkCreateDescriptorSetLayout")?;
        let comp = vk::ShaderStageFlags::COMPUTE;
        let buf_bindings = [
            vk::DescriptorSetLayoutBinding::default().binding(0).descriptor_type(vk::DescriptorType::STORAGE_BUFFER).descriptor_count(1).stage_flags(comp),
            vk::DescriptorSetLayoutBinding::default().binding(1).descriptor_type(vk::DescriptorType::STORAGE_BUFFER).descriptor_count(1).stage_flags(comp),
        ];
        me.buf_set_layout = unsafe { d.create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&buf_bindings), None) }.ctx("vkCreateDescriptorSetLayout")?;
        let frag_push = [vk::PushConstantRange::default().stage_flags(frag).offset(0).size(16)];
        let comp_push = [vk::PushConstantRange::default().stage_flags(comp).offset(0).size(16)];
        me.fill_layout = unsafe { d.create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default().push_constant_ranges(&frag_push), None) }.ctx("vkCreatePipelineLayout")?;
        let tex_layouts = [me.tex_set_layout];
        me.tex_layout = unsafe { d.create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default().set_layouts(&tex_layouts).push_constant_ranges(&frag_push), None) }.ctx("vkCreatePipelineLayout")?;
        let buf_layouts = [me.buf_set_layout];
        me.buf_layout = unsafe { d.create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default().set_layouts(&buf_layouts).push_constant_ranges(&comp_push), None) }.ctx("vkCreatePipelineLayout")?;

        let sizes = [
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::SAMPLED_IMAGE).descriptor_count(2),
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::SAMPLER).descriptor_count(2),
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::STORAGE_BUFFER).descriptor_count(2),
        ];
        me.pool = unsafe { d.create_descriptor_pool(&vk::DescriptorPoolCreateInfo::default().max_sets(3).pool_sizes(&sizes), None) }.ctx("vkCreateDescriptorPool")?;
        let layouts = [me.tex_set_layout, me.tex_set_layout, me.buf_set_layout];
        let sets = unsafe { d.allocate_descriptor_sets(&vk::DescriptorSetAllocateInfo::default().descriptor_pool(me.pool).set_layouts(&layouts)) }.ctx("vkAllocateDescriptorSets")?;
        me.tex_sets = [sets[0], sets[1]];
        me.buf_set = sets[2];
        let image = [vk::DescriptorImageInfo::default().image_view(me.tex.view).image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let samplers = [[vk::DescriptorImageInfo::default().sampler(me.sampler_trilinear)], [vk::DescriptorImageInfo::default().sampler(if me.has_aniso { me.sampler_aniso } else { me.sampler_trilinear })]];
        let bufs = [[vk::DescriptorBufferInfo::default().buffer(a).range(vk::WHOLE_SIZE)], [vk::DescriptorBufferInfo::default().buffer(b).range(vk::WHOLE_SIZE)]];
        let mut writes = Vec::new();
        for (set, sampler) in me.tex_sets.iter().zip(&samplers) {
            writes.push(vk::WriteDescriptorSet::default().dst_set(*set).dst_binding(0).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).image_info(&image));
            writes.push(vk::WriteDescriptorSet::default().dst_set(*set).dst_binding(1).descriptor_type(vk::DescriptorType::SAMPLER).image_info(sampler));
        }
        for (i, buf) in bufs.iter().enumerate() {
            writes.push(vk::WriteDescriptorSet::default().dst_set(me.buf_set).dst_binding(i as u32).descriptor_type(vk::DescriptorType::STORAGE_BUFFER).buffer_info(buf));
        }
        unsafe { d.update_descriptor_sets(&writes, &[]) };

        me.build_pipelines()?;
        // both buffers hold noise (constant data may be compressed and read as bandwidth that is not there)
        {
            let (pipe, layout, set, groups) = (me.noise_pipe, me.buf_layout, me.buf_set, (plan.buffer_bytes / 16 / 256) as u32);
            crate::particles::tex::one_time_submit(device, |cmd| unsafe {
                d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, pipe);
                d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::COMPUTE, layout, 0, &[set], &[]);
                d.cmd_push_constants(cmd, layout, vk::ShaderStageFlags::COMPUTE, 0, &push_bytes([0; 4]));
                d.cmd_dispatch(cmd, groups, 1, 1);
            })?;
        }

        me.query_pool = unsafe { d.create_query_pool(&vk::QueryPoolCreateInfo::default().query_type(vk::QueryType::TIMESTAMP).query_count(2), None) }.ctx("vkCreateQueryPool")?;
        me.cmd_pool = unsafe { d.create_command_pool(&vk::CommandPoolCreateInfo::default().queue_family_index(device.family()), None) }.ctx("vkCreateCommandPool")?;
        me.fence = unsafe { d.create_fence(&vk::FenceCreateInfo::default(), None) }.ctx("vkCreateFence")?;
        Ok(me)
    }

    fn upload_texture(&mut self, mips: u32) -> Result<(), VkError> {
        let size = self.tex_size;
        // one 4 MiB block of noise (at most 512 rows of the top level) serves every level and every strip
        let rows = size.min(512);
        let bytes = size as usize * rows as usize * 4;
        let mut staging = HostBuffer::new(&self.device, bytes as u64, vk::BufferUsageFlags::TRANSFER_SRC, MemoryLocation::CpuToGpu, "microbench noise")?;
        staging.write(0, &noise(bytes))?;
        let (device, image, buffer) = (self.device.clone(), self.tex.image, staging.buffer);
        let d = device.raw();
        crate::particles::tex::one_time_submit(&device, |cmd| unsafe {
            let to_dst = barrier(image, mips, vk::ImageLayout::UNDEFINED, vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::AccessFlags::empty(), vk::AccessFlags::TRANSFER_WRITE);
            d.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::TOP_OF_PIPE, vk::PipelineStageFlags::TRANSFER, vk::DependencyFlags::empty(), &[], &[], &[to_dst]);
            let mut regions = Vec::new();
            for level in 0..mips {
                let side = (size >> level).max(1);
                let strip = side.min(rows);
                let mut y = 0;
                while y < side {
                    regions.push(
                        vk::BufferImageCopy::default()
                            .image_subresource(vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).mip_level(level).layer_count(1))
                            .image_offset(vk::Offset3D { x: 0, y: y as i32, z: 0 })
                            .image_extent(vk::Extent3D { width: side, height: strip.min(side - y), depth: 1 }),
                    );
                    y += strip;
                }
            }
            d.cmd_copy_buffer_to_image(cmd, buffer, image, vk::ImageLayout::TRANSFER_DST_OPTIMAL, &regions);
            let to_read = barrier(image, mips, vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL, vk::AccessFlags::TRANSFER_WRITE, vk::AccessFlags::SHADER_READ);
            d.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::TRANSFER, vk::PipelineStageFlags::FRAGMENT_SHADER, vk::DependencyFlags::empty(), &[], &[], &[to_read]);
        })
    }

    fn build_pipelines(&mut self) -> Result<(), VkError> {
        let fill = module(&self.device, &crate::shaders::microbench_fill_spirv())?;
        self.modules.push(fill);
        let tex = module(&self.device, &crate::shaders::microbench_tex_spirv())?;
        self.modules.push(tex);
        let alu = module(&self.device, &crate::shaders::microbench_alu_spirv())?;
        self.modules.push(alu);
        let bw = module(&self.device, &crate::shaders::microbench_bw_spirv())?;
        self.modules.push(bw);
        let d = self.device.raw();
        let (fill_layout, tex_layout, buf_layout) = (self.fill_layout, self.tex_layout, self.buf_layout);
        let graphics = |m: vk::ShaderModule, layout: vk::PipelineLayout, blend: bool| -> Result<vk::Pipeline, VkError> {
            let stages = [
                vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::VERTEX).module(m).name(c"vs_main"),
                vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::FRAGMENT).module(m).name(c"fs_main"),
            ];
            let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
            let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default().topology(vk::PrimitiveTopology::TRIANGLE_LIST);
            let viewport = vk::PipelineViewportStateCreateInfo::default().viewport_count(1).scissor_count(1);
            let raster = vk::PipelineRasterizationStateCreateInfo::default().polygon_mode(vk::PolygonMode::FILL).cull_mode(vk::CullModeFlags::NONE).front_face(vk::FrontFace::COUNTER_CLOCKWISE).line_width(1.0);
            let multisample = vk::PipelineMultisampleStateCreateInfo::default().rasterization_samples(vk::SampleCountFlags::TYPE_1);
            let att = [vk::PipelineColorBlendAttachmentState::default()
                .blend_enable(blend)
                .src_color_blend_factor(vk::BlendFactor::SRC_ALPHA)
                .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
                .color_blend_op(vk::BlendOp::ADD)
                .src_alpha_blend_factor(vk::BlendFactor::ONE)
                .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
                .alpha_blend_op(vk::BlendOp::ADD)
                .color_write_mask(vk::ColorComponentFlags::RGBA)];
            let blend_state = vk::PipelineColorBlendStateCreateInfo::default().attachments(&att);
            let states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
            let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&states);
            let formats = [COLOR_FORMAT];
            let mut rendering = vk::PipelineRenderingCreateInfo::default().color_attachment_formats(&formats);
            let info = [vk::GraphicsPipelineCreateInfo::default()
                .push_next(&mut rendering)
                .stages(&stages)
                .vertex_input_state(&vertex_input)
                .input_assembly_state(&input_assembly)
                .viewport_state(&viewport)
                .rasterization_state(&raster)
                .multisample_state(&multisample)
                .color_blend_state(&blend_state)
                .dynamic_state(&dynamic)
                .layout(layout)];
            Ok(unsafe { d.create_graphics_pipelines(vk::PipelineCache::null(), &info, None) }.map_err(|(_, e)| VkError::Vk("vkCreateGraphicsPipelines", e))?[0])
        };
        let compute = |m: vk::ShaderModule, layout: vk::PipelineLayout, entry: &'static std::ffi::CStr| -> Result<vk::Pipeline, VkError> {
            let stage = vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::COMPUTE).module(m).name(entry);
            let info = [vk::ComputePipelineCreateInfo::default().stage(stage).layout(layout)];
            Ok(unsafe { d.create_compute_pipelines(vk::PipelineCache::null(), &info, None) }.map_err(|(_, e)| VkError::Vk("vkCreateComputePipelines", e))?[0])
        };
        // (the driver's compile is the slow part, first time on a new driver: the five run side by side)
        let results = std::thread::scope(|s| {
            let a = s.spawn(|| graphics(fill, fill_layout, false));
            let b = s.spawn(|| graphics(fill, fill_layout, true));
            let c = s.spawn(|| graphics(tex, tex_layout, false));
            let e = s.spawn(|| compute(alu, buf_layout, c"cs_main"));
            let g = s.spawn(|| compute(bw, buf_layout, c"cs_fill"));
            let f = compute(bw, buf_layout, c"cs_main");
            let join = |h: std::thread::ScopedJoinHandle<'_, Result<vk::Pipeline, VkError>>| h.join().unwrap_or(Err(VkError::Shader("a pipeline thread panicked".into())));
            [join(a), join(b), join(c), join(e), f, join(g)]
        });
        let mut it = results.into_iter();
        // (keep every pipeline that was made, so that Drop frees it, before reporting the first error)
        let mut first_err = None;
        let mut take = |slot: &mut vk::Pipeline| match it.next() {
            Some(Ok(p)) => *slot = p,
            Some(Err(e)) => {
                first_err.get_or_insert(e);
            }
            None => {}
        };
        take(&mut self.fill_opaque);
        take(&mut self.fill_blend);
        take(&mut self.tex_pipe);
        take(&mut self.alu_pipe);
        take(&mut self.bw_pipe);
        take(&mut self.noise_pipe);
        match first_err {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    /// Records `record` into the one command buffer between two timestamps, submits it and waits (at most `timeout_ms`). Returns the milliseconds the
    /// GPU spent, by the timestamps when the queue has them and by the wall clock otherwise. A timeout leaves the GPU running: the caller must
    /// [`Gpu::leak`].
    fn submit(&mut self, timeout_ms: u64, record: &dyn Fn(vk::CommandBuffer)) -> Result<(f64, Clock), VkError> {
        let dev = self.device.clone();
        let d = dev.raw();
        unsafe {
            d.reset_command_pool(self.cmd_pool, vk::CommandPoolResetFlags::empty()).ctx("vkResetCommandPool")?;
            let cmd = d.allocate_command_buffers(&vk::CommandBufferAllocateInfo::default().command_pool(self.cmd_pool).level(vk::CommandBufferLevel::PRIMARY).command_buffer_count(1)).ctx("vkAllocateCommandBuffers")?[0];
            d.begin_command_buffer(cmd, &vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT)).ctx("vkBeginCommandBuffer")?;
            let stamps = dev.timestamp_valid_bits() > 0;
            if stamps {
                d.cmd_reset_query_pool(cmd, self.query_pool, 0, 2);
                d.cmd_write_timestamp(cmd, vk::PipelineStageFlags::TOP_OF_PIPE, self.query_pool, 0);
            }
            record(cmd);
            if stamps {
                d.cmd_write_timestamp(cmd, vk::PipelineStageFlags::BOTTOM_OF_PIPE, self.query_pool, 1);
            }
            d.end_command_buffer(cmd).ctx("vkEndCommandBuffer")?;
            d.reset_fences(&[self.fence]).ctx("vkResetFences")?;
            let cmds = [cmd];
            let wall = Instant::now();
            d.queue_submit(dev.queue(), &[vk::SubmitInfo::default().command_buffers(&cmds)], self.fence).ctx("vkQueueSubmit")?;
            d.wait_for_fences(&[self.fence], true, timeout_ms * 1_000_000).ctx("vkWaitForFences")?;
            let wall = wall.elapsed();
            let mut ts = [0u64; 2];
            let read = stamps && d.get_query_pool_results(self.query_pool, 0, &mut ts, vk::QueryResultFlags::TYPE_64 | vk::QueryResultFlags::WAIT).is_ok();
            let (ms, clock) = ms_from(read.then_some((ts[0], ts[1])), dev.timestamp_valid_bits(), dev.timestamp_period_ns(), wall);
            if clock == Clock::Fence {
                self.fence_clock_used = true;
            }
            Ok((ms, clock))
        }
    }

    /// Times `n` repeats of one test. `timeout_ms` is the fence wait.
    pub fn run(&mut self, test: &str, n: u32, timeout_ms: u64) -> Result<f64, VkError> {
        let dev = self.device.clone();
        let (w, h) = (self.extent.width, self.extent.height);
        let extent = self.extent;
        let color = &self.color;
        let (color_image, color_view) = (color.image, color.view);
        let size = self.tex_size as f32;
        let pools = (self.tex_sets, self.buf_set);
        let (fill_opaque, fill_blend, tex_pipe, alu_pipe, bw_pipe) = (self.fill_opaque, self.fill_blend, self.tex_pipe, self.alu_pipe, self.bw_pipe);
        let (fill_layout, tex_layout, buf_layout) = (self.fill_layout, self.tex_layout, self.buf_layout);
        let elements = (self.buffer_bytes / 16) as u32;
        let result = match test {
            "fill" | "blend" | "tex" | "aniso_off" | "aniso_on" => {
                let record = |cmd: vk::CommandBuffer| unsafe {
                    let d = dev.raw();
                    let to_att = barrier(color_image, 1, vk::ImageLayout::UNDEFINED, vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL, vk::AccessFlags::empty(), vk::AccessFlags::COLOR_ATTACHMENT_WRITE | vk::AccessFlags::COLOR_ATTACHMENT_READ);
                    d.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::TOP_OF_PIPE, vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT, vk::DependencyFlags::empty(), &[], &[], &[to_att]);
                    let att = [vk::RenderingAttachmentInfo::default()
                        .image_view(color_view)
                        .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                        .load_op(vk::AttachmentLoadOp::DONT_CARE)
                        .store_op(vk::AttachmentStoreOp::STORE)];
                    let info = vk::RenderingInfo::default().render_area(vk::Rect2D { offset: vk::Offset2D { x: 0, y: 0 }, extent }).layer_count(1).color_attachments(&att);
                    dev.cmd_begin_rendering(cmd, &info);
                    d.cmd_set_viewport(cmd, 0, &[vk::Viewport { x: 0.0, y: 0.0, width: w as f32, height: h as f32, min_depth: 0.0, max_depth: 1.0 }]);
                    d.cmd_set_scissor(cmd, 0, &[vk::Rect2D { offset: vk::Offset2D { x: 0, y: 0 }, extent }]);
                    match test {
                        "fill" | "blend" => {
                            let (pipe, alpha) = if test == "fill" { (fill_opaque, 1.0f32) } else { (fill_blend, 0.5f32) };
                            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, pipe);
                            for i in 0..n {
                                let c = (i % 7) as f32 / 7.0;
                                let bytes = push_bytes([c.to_bits(), (1.0 - c).to_bits(), 0.25f32.to_bits(), alpha.to_bits()]);
                                d.cmd_push_constants(cmd, fill_layout, vk::ShaderStageFlags::FRAGMENT, 0, &bytes);
                                d.cmd_draw(cmd, 3, 1, 0, 0);
                            }
                        }
                        _ => {
                            let (mode, set) = if test == "tex" { (0u32, pools.0[0]) } else if test == "aniso_off" { (1, pools.0[0]) } else { (1, pools.0[1]) };
                            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, tex_pipe);
                            d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, tex_layout, 0, &[set], &[]);
                            for i in 0..n {
                                let phase = (i % 13) as f32 * 0.071;
                                d.cmd_push_constants(cmd, tex_layout, vk::ShaderStageFlags::FRAGMENT, 0, &push_bytes([mode, phase.to_bits(), size.to_bits(), 0]));
                                d.cmd_draw(cmd, 3, 1, 0, 0);
                            }
                        }
                    }
                    dev.cmd_end_rendering(cmd);
                };
                self.submit(timeout_ms, &record)
            }
            "alu" => {
                let record = |cmd: vk::CommandBuffer| unsafe {
                    let d = dev.raw();
                    d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, alu_pipe);
                    d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::COMPUTE, buf_layout, 0, &[pools.1], &[]);
                    d.cmd_push_constants(cmd, buf_layout, vk::ShaderStageFlags::COMPUTE, 0, &push_bytes([n, 0.999f32.to_bits(), 0.0001f32.to_bits(), 0]));
                    d.cmd_dispatch(cmd, ALU_GROUPS, 1, 1);
                };
                self.submit(timeout_ms, &record)
            }
            "bw" => {
                let record = |cmd: vk::CommandBuffer| unsafe {
                    let d = dev.raw();
                    d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, bw_pipe);
                    d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::COMPUTE, buf_layout, 0, &[pools.1], &[]);
                    d.cmd_push_constants(cmd, buf_layout, vk::ShaderStageFlags::COMPUTE, 0, &push_bytes([0; 4]));
                    let mem = [vk::MemoryBarrier::default().src_access_mask(vk::AccessFlags::SHADER_WRITE).dst_access_mask(vk::AccessFlags::SHADER_READ | vk::AccessFlags::SHADER_WRITE)];
                    for _ in 0..n {
                        d.cmd_dispatch(cmd, elements / 256, 1, 1);
                        d.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::COMPUTE_SHADER, vk::PipelineStageFlags::COMPUTE_SHADER, vk::DependencyFlags::empty(), &mem, &[], &[]);
                    }
                };
                self.submit(timeout_ms, &record)
            }
            other => Err(VkError::Shader(format!("no micro-bench test {other}"))),
        };
        result.map(|(ms, _)| ms)
    }

    /// Keeps the GPU busy for about `ms` wall milliseconds (full-target fills), so that its clocks are up before the first timed run.
    pub fn ramp(&mut self, ms: f64, timeout_ms: u64) -> Result<(), VkError> {
        let until = Instant::now() + std::time::Duration::from_secs_f64(ms.max(0.0) / 1000.0);
        let mut n = 16;
        while Instant::now() < until {
            let took = self.run("fill", n, timeout_ms)?;
            // (runs of about 4 ms: the loop looks at the clock often enough)
            if took < 2.0 {
                n = (n * 2).min(4096);
            }
        }
        Ok(())
    }

    /// The pixels one fill or texture draw covers.
    pub fn pixels(&self) -> f64 {
        f64::from(self.extent.width) * f64::from(self.extent.height)
    }

    /// FLOPs of one round of the compute test (every invocation does 4 x 8 fused multiply-adds).
    pub fn alu_flops_per_round(&self) -> f64 {
        f64::from(ALU_GROUPS) * 64.0 * 64.0
    }

    /// Bytes one copy of the bandwidth test moves (read and write).
    pub fn bw_bytes_per_copy(&self) -> f64 {
        (self.buffer_bytes / 4096 * 4096) as f64 * 2.0
    }

    /// Gives up the resources without freeing them (a fence timed out: the GPU may still be using them).
    pub fn leak(&mut self) {
        self.leak = true;
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        if self.leak {
            return;
        }
        let dev = self.device.clone();
        let d = dev.raw();
        unsafe {
            let _ = d.device_wait_idle();
            d.destroy_fence(self.fence, None);
            d.destroy_command_pool(self.cmd_pool, None);
            d.destroy_query_pool(self.query_pool, None);
            for p in [self.fill_opaque, self.fill_blend, self.tex_pipe, self.alu_pipe, self.bw_pipe, self.noise_pipe] {
                d.destroy_pipeline(p, None);
            }
            for l in [self.fill_layout, self.tex_layout, self.buf_layout] {
                d.destroy_pipeline_layout(l, None);
            }
            for m in &self.modules {
                d.destroy_shader_module(*m, None);
            }
            d.destroy_descriptor_pool(self.pool, None);
            d.destroy_descriptor_set_layout(self.tex_set_layout, None);
            d.destroy_descriptor_set_layout(self.buf_set_layout, None);
            d.destroy_sampler(self.sampler_trilinear, None);
            d.destroy_sampler(self.sampler_aniso, None);
        }
        self.buf_a.destroy(&dev);
        self.buf_b.destroy(&dev);
        dev.destroy_target(&mut self.tex);
        dev.destroy_target(&mut self.color);
    }
}
