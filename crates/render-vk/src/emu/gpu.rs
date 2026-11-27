//! The Vulkan objects the emulator keeps for the whole run: descriptor layouts and pools, the pipeline layout and cache, samplers, the
//! textures, the shared quad index buffer, the per-frame rings and the graveyard of objects that frames in flight may still use.

use std::collections::HashMap;
use std::sync::Arc;

use ash::vk;
use gpu_allocator::MemoryLocation;

use super::draw::{quad_indices, PUSH_SIZE, UB_SIZE};
use super::pipeline::{create_pipeline, create_shader_module, FxMap, PipelineCache, PipelineKey};
use super::rec::CopyRegion;
use super::ring::{align_up, Buffer, Ring};
use super::texture::{SamplerKey, TexImage, Texture};
use crate::bindless::Bindless;
use crate::device::{Device, Target};
use crate::error::{VkCtx, VkError};
use crate::shaders::{emu_bindless_spirv, emu_spirv};

/// A texture upload waiting for its frame's `upload_cmd` (IGPU-5): the copy of `rect` (x, y, w, h) from `buffer` at `offset` into `image`.
#[derive(Clone, Copy, Debug)]
pub struct QueuedCopy {
    pub image: vk::Image,
    /// The image is written for the first time (its layout is `UNDEFINED`).
    pub first: bool,
    pub rect: (u32, u32, u32, u32),
    pub buffer: vk::Buffer,
    pub offset: u64,
}

/// Whether two (x, y, w, h) rectangles share a texel.
pub fn rects_overlap(a: (u32, u32, u32, u32), b: (u32, u32, u32, u32)) -> bool {
    a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
}


/// The texture format of every emulated texture.
pub const TEX_FORMAT: vk::Format = vk::Format::R8G8B8A8_UNORM;

/// Quads the shared index buffer holds at first (grown by doubling when a draw needs more).
const FIRST_QUAD_CAPACITY: usize = 16384;

/// What a frame slot owns.
pub struct SlotRings {
    pub vertex: Ring,
    pub uniform: Ring,
    pub staging: Ring,
    /// The instance records of the native entity path (N1), read as a dynamic storage buffer.
    pub inst: Ring,
    /// The indirect draw commands of the bindless entity batches (N1c).
    pub indirect: Ring,
    /// The pose tape of the frame, read by the expand pass (E2).
    pub pose: Ring,
}

/// Sets one descriptor pool of the emulator holds.
const POOL_SETS: u32 = 512;

/// The pool to allocate a set from: the newest with room (`live[i] < cap`) that is not in `skip`. Sets freed in older pools are used
/// again, so texture changes (a map texture evicted, a skin, a resource reload) do not make a pool per `cap` of them for ever.
fn pick_pool(live: &[u32], cap: u32, skip: &[usize]) -> Option<usize> {
    (0..live.len()).rev().find(|i| live[*i] < cap && !skip.contains(i))
}

/// Something retired while frames that may still use it are in flight.
pub enum Dead {
    Target(Target),
    Buffer(Buffer),
    Sets(Vec<vk::DescriptorSet>),
}

pub struct Gpu {
    pub device: Arc<Device>,
    /// Blend enable / equation and colour write mask are dynamic (extended dynamic state 3).
    pub dyn_blend: bool,
    /// The distance between two uniform blocks in the ring (`UB_SIZE` rounded up to `minUniformBufferOffsetAlignment`).
    pub ubo_stride: u64,
    pub max_image_dimension: u32,
    pub set_layout_ubo: vk::DescriptorSetLayout,
    pub set_layout_tex: vk::DescriptorSetLayout,
    /// Set 3: the entity instances (one storage buffer, the whole chunk of the instance ring; a draw's `firstInstance` says where its records are).
    pub set_layout_inst: vk::DescriptorSetLayout,
    pub layout: vk::PipelineLayout,
    module: vk::ShaderModule,
    /// The modern tier's module (`emu_bindless`), made with [`Bindless`].
    module_bindless: Option<vk::ShaderModule>,
    /// The modern tier's texture table (set 4); `None` on the baseline tier.
    pub bindless: Option<Bindless>,
    pub pipelines: PipelineCache,
    samplers: FxMap<SamplerKey, vk::Sampler>,
    pools: Vec<vk::DescriptorPool>,
    /// Sets live in each of `pools` (a freed set's slot is used again: see `pick_pool`).
    pool_live: Vec<u32>,
    /// The pool each descriptor set came from (a set is freed against its own pool).
    set_pool: HashMap<u64, usize>,
    pub textures: FxMap<u32, Texture>,
    /// The 1x1 white texture drawn with when `GL_TEXTURE_2D` is off or the bound name has no image.
    pub white: Texture,
    /// The uniform ring chunks' descriptor sets, by chunk buffer.
    ubo_sets: FxMap<u64, vk::DescriptorSet>,
    /// The same for the instance ring chunks (the range is the chunk's size).
    inst_sets: FxMap<u64, vk::DescriptorSet>,
    pub quad_ib: Buffer,
    pub quad_capacity: usize,
    /// The cached fancy-cloud meshes by variant (SOD-20, `emu::cloud`): made at the first draw that needs one, kept until the device goes.
    pub cloud_meshes: [Option<super::cloud::GpuMesh>; 4],
    pub slots: Vec<SlotRings>,
    oneshot_pool: vk::CommandPool,
    pub dead: Vec<(u64, Dead)>,
    next_generation: u64,
}

impl Gpu {
    /// `modern`: the bindless entity textures are used (the device has them: [`Device::has_bindless`] and indirect multi-draws).
    pub fn new(device: Arc<Device>, frames_in_flight: usize, allow_dynamic_blend: bool, modern: bool) -> Result<Gpu, VkError> {
        let props = unsafe { device.instance().raw().get_physical_device_properties(device.instance().physical_device()) };
        let ubo_align = props.limits.min_uniform_buffer_offset_alignment.max(1);
        if (props.limits.max_push_constants_size as usize) < PUSH_SIZE {
            return Err(VkError::Missing("64 bytes of push constants"));
        }
        let raw = device.raw();
        let set_layout_ubo = unsafe {
            raw.create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default().bindings(&[vk::DescriptorSetLayoutBinding::default()
                    .binding(0)
                    .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC)
                    .descriptor_count(1)
                    .stage_flags(vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT)]),
                None,
            )
        }
        .ctx("vkCreateDescriptorSetLayout")?;
        let tex_bindings = [
            vk::DescriptorSetLayoutBinding::default()
                .binding(0)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default()
                .binding(1)
                .descriptor_type(vk::DescriptorType::SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
        ];
        let set_layout_tex =
            unsafe { raw.create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&tex_bindings), None) }
                .ctx("vkCreateDescriptorSetLayout")?;
        let set_layout_inst = unsafe {
            raw.create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default().bindings(&[vk::DescriptorSetLayoutBinding::default()
                    .binding(0)
                    .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                    .descriptor_count(1)
                    .stage_flags(vk::ShaderStageFlags::VERTEX)]),
                None,
            )
        }
        .ctx("vkCreateDescriptorSetLayout")?;
        let modern = modern && device.has_bindless() && device.has_indirect_draws();
        let bindless = if modern { Some(Bindless::new(&device, frames_in_flight)?) } else { None };
        let mut layouts = vec![set_layout_ubo, set_layout_tex, set_layout_tex, set_layout_inst];
        if let Some(b) = &bindless {
            layouts.push(b.layout);
        }
        let ranges = [vk::PushConstantRange::default()
            .stage_flags(vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT)
            .offset(0)
            .size(PUSH_SIZE as u32)];
        let layout = unsafe {
            raw.create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default().set_layouts(&layouts).push_constant_ranges(&ranges), None)
        }
        .ctx("vkCreatePipelineLayout")?;
        let module = create_shader_module(&device, &emu_spirv())?;
        let module_bindless = if modern { Some(create_shader_module(&device, &emu_bindless_spirv())?) } else { None };
        let oneshot_pool = unsafe {
            raw.create_command_pool(
                &vk::CommandPoolCreateInfo::default()
                    .queue_family_index(device.family())
                    .flags(vk::CommandPoolCreateFlags::TRANSIENT | vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER),
                None,
            )
        }
        .ctx("vkCreateCommandPool")?;
        let quad_ib = Buffer::new(
            &device,
            "emulator quad indices",
            (FIRST_QUAD_CAPACITY * 6 * 4) as u64,
            vk::BufferUsageFlags::INDEX_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
            MemoryLocation::GpuOnly,
        )?;
        let slots = (0..frames_in_flight)
            .map(|_| SlotRings {
                vertex: Ring::new("emulator vertices", vk::BufferUsageFlags::VERTEX_BUFFER, 4 << 20),
                uniform: Ring::new("emulator uniforms", vk::BufferUsageFlags::UNIFORM_BUFFER, 1 << 20),
                staging: Ring::new("emulator staging", vk::BufferUsageFlags::TRANSFER_SRC, 4 << 20),
                inst: Ring::new("emulator entity instances", vk::BufferUsageFlags::STORAGE_BUFFER, 1 << 20),
                indirect: Ring::new("emulator entity draws", vk::BufferUsageFlags::INDIRECT_BUFFER, 64 << 10),
                pose: Ring::new("emulator pose tape", vk::BufferUsageFlags::STORAGE_BUFFER, 256 << 10),
            })
            .collect();
        let mut gpu = Gpu {
            dyn_blend: allow_dynamic_blend && device.has_dynamic_blend(),
            ubo_stride: align_up(UB_SIZE as u64, ubo_align),
            max_image_dimension: props.limits.max_image_dimension2_d,
            device,
            set_layout_ubo,
            set_layout_tex,
            set_layout_inst,
            layout,
            module,
            module_bindless,
            bindless,
            pipelines: PipelineCache::default(),
            samplers: FxMap::default(),
            pools: Vec::new(),
            pool_live: Vec::new(),
            set_pool: HashMap::new(),
            textures: FxMap::default(),
            white: Texture::new(),
            ubo_sets: FxMap::default(),
            inst_sets: FxMap::default(),
            quad_ib,
            quad_capacity: FIRST_QUAD_CAPACITY,
            cloud_meshes: Default::default(),
            slots,
            oneshot_pool,
            dead: Vec::new(),
            next_generation: 1,
        };
        gpu.fill_quad_indices(FIRST_QUAD_CAPACITY)?;
        // the white texel
        let mut image = gpu.new_image(1, 1)?;
        gpu.upload_now(&mut image, &[255, 255, 255, 255], (0, 0, 1, 1))?;
        gpu.white.image = Some(image);
        Ok(gpu)
    }

    // ---- one-shot work (startup: the index buffer and the white texel) ----

    /// Runs `f` on a command buffer that is submitted and waited for. Only used while the emulator starts up.
    fn oneshot(&self, f: impl FnOnce(vk::CommandBuffer)) -> Result<(), VkError> {
        let d = &self.device;
        let raw = d.raw();
        let cmd = unsafe {
            raw.allocate_command_buffers(
                &vk::CommandBufferAllocateInfo::default()
                    .command_pool(self.oneshot_pool)
                    .level(vk::CommandBufferLevel::PRIMARY)
                    .command_buffer_count(1),
            )
        }
        .ctx("vkAllocateCommandBuffers")?[0];
        let result = (|| {
            unsafe {
                raw.begin_command_buffer(cmd, &vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT))
                    .ctx("vkBeginCommandBuffer")?;
            }
            f(cmd);
            unsafe {
                raw.end_command_buffer(cmd).ctx("vkEndCommandBuffer")?;
                let cmds = [cmd];
                raw.queue_submit(d.queue(), &[vk::SubmitInfo::default().command_buffers(&cmds)], vk::Fence::null()).ctx("vkQueueSubmit")?;
                raw.queue_wait_idle(d.queue()).ctx("vkQueueWaitIdle")
            }
        })();
        unsafe { raw.free_command_buffers(self.oneshot_pool, &[cmd]) };
        result
    }

    fn fill_quad_indices(&mut self, quads: usize) -> Result<(), VkError> {
        let idx = quad_indices(quads);
        let bytes: Vec<u8> = idx.iter().flat_map(|i| i.to_le_bytes()).collect();
        let mut staging = Buffer::new(&self.device, "emulator index staging", bytes.len() as u64, vk::BufferUsageFlags::TRANSFER_SRC, MemoryLocation::CpuToGpu)?;
        let dst = staging.mapped();
        if dst.is_null() {
            staging.destroy(&self.device);
            return Err(VkError::Alloc("the index staging buffer is not mapped".into()));
        }
        // SAFETY: the staging buffer is mapped for `bytes.len()` bytes
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), dst, bytes.len()) };
        let (src, dstb, size) = (staging.buffer, self.quad_ib.buffer, bytes.len() as u64);
        let r = self.oneshot(|cmd| unsafe {
            self.device.raw().cmd_copy_buffer(cmd, src, dstb, &[vk::BufferCopy { src_offset: 0, dst_offset: 0, size }]);
            let barrier = vk::BufferMemoryBarrier::default()
                .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                .dst_access_mask(vk::AccessFlags::INDEX_READ)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .buffer(dstb)
                .size(vk::WHOLE_SIZE);
            self.device.raw().cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::VERTEX_INPUT,
                vk::DependencyFlags::empty(),
                &[],
                &[barrier],
                &[],
            );
        });
        staging.destroy(&self.device);
        r
    }

    /// The index buffer covers `quads` quads (grown by doubling; the old buffer is retired).
    pub fn ensure_quads(&mut self, quads: usize, serial: u64) -> Result<(), VkError> {
        if quads <= self.quad_capacity {
            return Ok(());
        }
        let mut cap = self.quad_capacity;
        while cap < quads {
            cap *= 2;
        }
        let new = Buffer::new(
            &self.device,
            "emulator quad indices",
            (cap * 6 * 4) as u64,
            vk::BufferUsageFlags::INDEX_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
            MemoryLocation::GpuOnly,
        )?;
        let old = std::mem::replace(&mut self.quad_ib, new);
        self.dead.push((serial, Dead::Buffer(old)));
        self.quad_capacity = cap;
        self.fill_quad_indices(cap)
    }

    // ---- textures ----

    pub fn next_generation(&mut self) -> u64 {
        let g = self.next_generation;
        self.next_generation += 1;
        g
    }

    /// A new `width x height` RGBA image (undefined contents, `UNDEFINED` layout).
    pub fn new_image(&mut self, width: u32, height: u32) -> Result<TexImage, VkError> {
        let target = self.device.create_target(
            vk::Extent2D { width, height },
            TEX_FORMAT,
            vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::TRANSFER_SRC,
            vk::ImageAspectFlags::COLOR,
            "emulator texture",
        )?;
        Ok(TexImage { target, width, height, initialized: false, generation: self.next_generation() })
    }

    /// Writes `rgba` (tightly packed, `rect` = x, y, w, h) into `img` and waits (startup only: the white texel).
    fn upload_now(&self, img: &mut TexImage, rgba: &[u8], rect: (u32, u32, u32, u32)) -> Result<(), VkError> {
        let mut staging = Buffer::new(&self.device, "emulator upload staging", rgba.len() as u64, vk::BufferUsageFlags::TRANSFER_SRC, MemoryLocation::CpuToGpu)?;
        let dst = staging.mapped();
        if dst.is_null() {
            staging.destroy(&self.device);
            return Err(VkError::Alloc("the upload staging buffer is not mapped".into()));
        }
        // SAFETY: the staging buffer is mapped for `rgba.len()` bytes
        unsafe { std::ptr::copy_nonoverlapping(rgba.as_ptr(), dst, rgba.len()) };
        let buffer = staging.buffer;
        let r = self.oneshot(|cmd| Self::record_copy(&self.device, cmd, img, rect, buffer, 0));
        staging.destroy(&self.device);
        r
    }

    /// Records the copy of `rect` (x, y, w, h) of tightly packed RGBA from `buffer` at `offset` into the image, with the layout transitions
    /// (`SHADER_READ_ONLY_OPTIMAL` -> `TRANSFER_DST_OPTIMAL` -> back). `cmd` must be outside a rendering scope.
    pub fn record_copy(device: &Device, cmd: vk::CommandBuffer, img: &mut TexImage, rect: (u32, u32, u32, u32), buffer: vk::Buffer, offset: u64) {
        let q = Self::queue_copy(img, rect, buffer, offset);
        Self::record_copies(device, cmd, &[q]);
    }

    /// The copy of `rect` into `img` as a value to record later with [`Gpu::record_copies`] (marks the image as written: the first copy leaves `UNDEFINED`).
    pub fn queue_copy(img: &mut TexImage, rect: (u32, u32, u32, u32), buffer: vk::Buffer, offset: u64) -> QueuedCopy {
        let first = !img.initialized;
        img.initialized = true;
        QueuedCopy { image: img.target.image, first, rect, buffer, offset }
    }

    /// Records `copies` (in order) with ONE barrier before them (every image to `TRANSFER_DST_OPTIMAL`) and ONE after (back to
    /// `SHADER_READ_ONLY_OPTIMAL`) instead of a pair each (IGPU-5: a barrier drains the pipeline on Intel). Two copies that overlap in the same image
    /// get a transfer-to-transfer barrier between them (what the per-copy pairs gave). `cmd` must be outside a rendering scope.
    pub fn record_copies(device: &Device, cmd: vk::CommandBuffer, copies: &[QueuedCopy]) {
        if copies.is_empty() {
            return;
        }
        let range = vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::COLOR).level_count(1).layer_count(1);
        let mut to_dst: Vec<vk::ImageMemoryBarrier> = Vec::new();
        let mut to_read: Vec<vk::ImageMemoryBarrier> = Vec::new();
        let mut seen: Vec<vk::Image> = Vec::new();
        for c in copies {
            if seen.contains(&c.image) {
                continue;
            }
            seen.push(c.image);
            to_dst.push(
                vk::ImageMemoryBarrier::default()
                    .old_layout(if c.first { vk::ImageLayout::UNDEFINED } else { vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL })
                    .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                    .src_access_mask(if c.first { vk::AccessFlags::empty() } else { vk::AccessFlags::SHADER_READ })
                    .dst_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                    .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .image(c.image)
                    .subresource_range(range),
            );
            to_read.push(
                vk::ImageMemoryBarrier::default()
                    .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                    .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                    .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                    .dst_access_mask(vk::AccessFlags::SHADER_READ)
                    .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .image(c.image)
                    .subresource_range(range),
            );
        }
        // SAFETY: `cmd` is recording outside a rendering scope; the images and buffers are alive until the frame that uses them is done
        unsafe {
            let raw = device.raw();
            raw.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::FRAGMENT_SHADER | vk::PipelineStageFlags::TRANSFER | vk::PipelineStageFlags::TOP_OF_PIPE,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &to_dst,
            );
            // the rectangles written since the last transfer barrier
            let mut written: Vec<(vk::Image, (u32, u32, u32, u32))> = Vec::new();
            for c in copies {
                if written.iter().any(|(i, r)| *i == c.image && rects_overlap(*r, c.rect)) {
                    let mb = vk::MemoryBarrier::default().src_access_mask(vk::AccessFlags::TRANSFER_WRITE).dst_access_mask(vk::AccessFlags::TRANSFER_WRITE);
                    raw.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::TRANSFER, vk::PipelineStageFlags::TRANSFER, vk::DependencyFlags::empty(), &[mb], &[], &[]);
                    written.clear();
                }
                written.push((c.image, c.rect));
                let region = vk::BufferImageCopy::default()
                    .buffer_offset(c.offset)
                    .image_subresource(vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).layer_count(1))
                    .image_offset(vk::Offset3D { x: c.rect.0 as i32, y: c.rect.1 as i32, z: 0 })
                    .image_extent(vk::Extent3D { width: c.rect.2, height: c.rect.3, depth: 1 });
                raw.cmd_copy_buffer_to_image(cmd, c.buffer, c.image, vk::ImageLayout::TRANSFER_DST_OPTIMAL, &[region]);
            }
            raw.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::FRAGMENT_SHADER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &to_read,
            );
        }
    }

    /// Records the copy of `size` bytes of `src` (at `offset`) into the device-local buffer `dst`, and the barrier that makes them readable as
    /// vertex attributes by the commands that follow (the frame's draw command buffer runs after this one in the same submission).
    pub fn record_buffer_copy(device: &Device, cmd: vk::CommandBuffer, src: vk::Buffer, offset: u64, dst: vk::Buffer, size: u64) {
        let barrier = vk::BufferMemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
            .dst_access_mask(vk::AccessFlags::VERTEX_ATTRIBUTE_READ)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .buffer(dst)
            .size(vk::WHOLE_SIZE);
        // SAFETY: `cmd` is recording outside a rendering scope; the buffers are alive until the frame that uses them is done
        unsafe {
            let raw = device.raw();
            raw.cmd_copy_buffer(cmd, src, dst, &[vk::BufferCopy { src_offset: offset, dst_offset: 0, size }]);
            raw.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::TRANSFER, vk::PipelineStageFlags::VERTEX_INPUT, vk::DependencyFlags::empty(), &[], &[barrier], &[]);
        }
    }

    /// `glCopyTexSubImage2D`: blits the region `r` of the frame's colour image (GL rows count from the bottom, the image from the top, so
    /// the copy flips) into the texture's image, with the layout changes both need and back. `cmd` must be outside a rendering scope.
    pub fn record_copy_from_frame(device: &Device, cmd: vk::CommandBuffer, color_image: vk::Image, fb_height: i32, img: &mut TexImage, r: CopyRegion) {
        let range = vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::COLOR).level_count(1).layer_count(1);
        let first = !img.initialized;
        let barrier = |image: vk::Image, old: vk::ImageLayout, new: vk::ImageLayout, src: vk::AccessFlags, dst: vk::AccessFlags| {
            vk::ImageMemoryBarrier::default()
                .old_layout(old)
                .new_layout(new)
                .src_access_mask(src)
                .dst_access_mask(dst)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(image)
                .subresource_range(range)
        };
        let before = [
            barrier(color_image, vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL, vk::ImageLayout::TRANSFER_SRC_OPTIMAL, vk::AccessFlags::COLOR_ATTACHMENT_WRITE, vk::AccessFlags::TRANSFER_READ),
            barrier(
                img.target.image,
                if first { vk::ImageLayout::UNDEFINED } else { vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL },
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                if first { vk::AccessFlags::empty() } else { vk::AccessFlags::SHADER_READ },
                vk::AccessFlags::TRANSFER_WRITE,
            ),
        ];
        let after = [
            barrier(
                color_image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                vk::AccessFlags::TRANSFER_READ,
                vk::AccessFlags::COLOR_ATTACHMENT_READ | vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
            ),
            barrier(img.target.image, vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL, vk::AccessFlags::TRANSFER_WRITE, vk::AccessFlags::SHADER_READ),
        ];
        let layers = vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).layer_count(1);
        let (w, h) = r.size;
        let blit = vk::ImageBlit::default()
            .src_subresource(layers)
            // (the first offset is the corner the first row of the copy comes from: the top edge of GL's lowest row)
            .src_offsets([vk::Offset3D { x: r.src.0, y: fb_height - r.src.1, z: 0 }, vk::Offset3D { x: r.src.0 + w, y: fb_height - r.src.1 - h, z: 1 }])
            .dst_subresource(layers)
            .dst_offsets([vk::Offset3D { x: r.dst.0, y: r.dst.1, z: 0 }, vk::Offset3D { x: r.dst.0 + w, y: r.dst.1 + h, z: 1 }]);
        // SAFETY: `cmd` is recording outside a rendering scope; the frame's colour image is in `COLOR_ATTACHMENT_OPTIMAL` and has `TRANSFER_SRC`
        unsafe {
            let raw = device.raw();
            raw.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT | vk::PipelineStageFlags::FRAGMENT_SHADER | vk::PipelineStageFlags::TOP_OF_PIPE,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &before,
            );
            raw.cmd_blit_image(cmd, color_image, vk::ImageLayout::TRANSFER_SRC_OPTIMAL, img.target.image, vk::ImageLayout::TRANSFER_DST_OPTIMAL, &[blit], vk::Filter::NEAREST);
            raw.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::FRAGMENT_SHADER | vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT | vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &after,
            );
        }
        img.initialized = true;
    }

    // ---- samplers, descriptor sets ----

    fn sampler(&mut self, key: SamplerKey) -> Result<vk::Sampler, VkError> {
        if let Some(s) = self.samplers.get(&key) {
            return Ok(*s);
        }
        let filter = |linear: bool| if linear { vk::Filter::LINEAR } else { vk::Filter::NEAREST };
        let info = vk::SamplerCreateInfo::default()
            .min_filter(filter(key.min_linear))
            .mag_filter(filter(key.mag_linear))
            .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
            .address_mode_u(key.wrap_s.vk())
            .address_mode_v(key.wrap_t.vk())
            .address_mode_w(vk::SamplerAddressMode::REPEAT)
            .min_lod(0.0)
            .max_lod(0.0)
            .border_color(vk::BorderColor::FLOAT_TRANSPARENT_BLACK);
        let s = unsafe { self.device.raw().create_sampler(&info, None) }.ctx("vkCreateSampler")?;
        self.samplers.insert(key, s);
        Ok(s)
    }

    fn alloc_set(&mut self, layout: vk::DescriptorSetLayout) -> Result<vk::DescriptorSet, VkError> {
        use ash::vk::Handle;
        let layouts = [layout];
        // (a pool that ran out of one descriptor type before its set count is skipped for this allocation)
        let mut full: Vec<usize> = Vec::new();
        for _ in 0..2 {
            while let Some(p) = pick_pool(&self.pool_live, POOL_SETS, &full) {
                let info = vk::DescriptorSetAllocateInfo::default().descriptor_pool(self.pools[p]).set_layouts(&layouts);
                match unsafe { self.device.raw().allocate_descriptor_sets(&info) } {
                    Ok(v) => {
                        self.set_pool.insert(v[0].as_raw(), p);
                        self.pool_live[p] += 1;
                        return Ok(v[0]);
                    }
                    Err(vk::Result::ERROR_OUT_OF_POOL_MEMORY | vk::Result::ERROR_FRAGMENTED_POOL) => full.push(p),
                    Err(e) => return Err(VkError::Vk("vkAllocateDescriptorSets", e)),
                }
            }
            let sizes = [
                vk::DescriptorPoolSize { ty: vk::DescriptorType::SAMPLED_IMAGE, descriptor_count: 512 },
                vk::DescriptorPoolSize { ty: vk::DescriptorType::SAMPLER, descriptor_count: 512 },
                vk::DescriptorPoolSize { ty: vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC, descriptor_count: 64 },
                vk::DescriptorPoolSize { ty: vk::DescriptorType::STORAGE_BUFFER, descriptor_count: 16 },
            ];
            let pool = unsafe {
                self.device.raw().create_descriptor_pool(
                    &vk::DescriptorPoolCreateInfo::default()
                        .flags(vk::DescriptorPoolCreateFlags::FREE_DESCRIPTOR_SET)
                        .max_sets(POOL_SETS)
                        .pool_sizes(&sizes),
                    None,
                )
            }
            .ctx("vkCreateDescriptorPool")?;
            self.pools.push(pool);
            self.pool_live.push(0);
        }
        Err(VkError::Alloc("no descriptor set could be allocated".into()))
    }

    /// The descriptor set (image + sampler) for texture `name` (0, or one without an image: the white texel) with its current parameters.
    pub fn texture_set(&mut self, name: u32) -> Result<vk::DescriptorSet, VkError> {
        let use_white = !matches!(self.textures.get(&name), Some(t) if t.image.is_some());
        let tex: &Texture = if use_white { &self.white } else { &self.textures[&name] };
        let key = tex.params.sampler_key();
        if let Some((_, s)) = tex.sets.iter().find(|(k, _)| *k == key) {
            return Ok(*s);
        }
        let view = tex.image.as_ref().map(|i| i.target.view).ok_or_else(|| VkError::Alloc("the texture has no image".into()))?;
        let sampler = self.sampler(key)?;
        let set = self.alloc_set(self.set_layout_tex)?;
        let image_info = [vk::DescriptorImageInfo::default().image_view(view).image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let sampler_info = [vk::DescriptorImageInfo::default().sampler(sampler)];
        let writes = [
            vk::WriteDescriptorSet::default().dst_set(set).dst_binding(0).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).image_info(&image_info),
            vk::WriteDescriptorSet::default().dst_set(set).dst_binding(1).descriptor_type(vk::DescriptorType::SAMPLER).image_info(&sampler_info),
        ];
        unsafe { self.device.raw().update_descriptor_sets(&writes, &[]) };
        let tex = if use_white { &mut self.white } else { self.textures.get_mut(&name).expect("checked above") };
        tex.sets.push((key, set));
        Ok(set)
    }

    /// The entries of texture `name` (0, or one without an image: the white texel) in the bindless tables of frame slot `slot`, as
    /// (image index, sampler index), written there if new. The texture counts as used by frame `serial` (as when it is bound). `None` on the
    /// baseline tier, and when a table is full.
    pub fn bindless_texture(&mut self, name: u32, slot: usize, serial: u64) -> Option<[u32; 2]> {
        self.bindless.as_ref()?;
        let use_white = !matches!(self.textures.get(&name), Some(t) if t.image.is_some());
        let tex: &Texture = if use_white { &self.white } else { &self.textures[&name] };
        let img = tex.image.as_ref()?;
        let (key, view, skey) = ((if use_white { 0 } else { name }, img.generation), img.target.view, tex.params.sampler_key());
        if name != 0 {
            if let Some(t) = self.textures.get_mut(&name) {
                t.last_used = serial;
            }
        }
        let sampler = match self.samplers.get(&skey) {
            Some(s) => *s,
            None => self.sampler(skey).ok()?,
        };
        let b = self.bindless.as_mut()?;
        let image = b.image(&self.device, slot, key, view)?;
        let smp = b.sampler(&self.device, slot, skey, sampler)?;
        Some([image, smp])
    }

    /// The descriptor set of a uniform ring chunk (made on first use).
    pub fn ubo_set(&mut self, buffer: vk::Buffer) -> Result<vk::DescriptorSet, VkError> {
        use ash::vk::Handle;
        if let Some(s) = self.ubo_sets.get(&buffer.as_raw()) {
            return Ok(*s);
        }
        let set = self.alloc_set(self.set_layout_ubo)?;
        let info = [vk::DescriptorBufferInfo::default().buffer(buffer).offset(0).range(UB_SIZE as u64)];
        let write = vk::WriteDescriptorSet::default().dst_set(set).dst_binding(0).descriptor_type(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC).buffer_info(&info);
        unsafe { self.device.raw().update_descriptor_sets(&[write], &[]) };
        self.ubo_sets.insert(buffer.as_raw(), set);
        Ok(set)
    }

    /// The descriptor set of an instance ring chunk (made on first use): the whole chunk as a storage buffer.
    pub fn inst_set(&mut self, buffer: vk::Buffer) -> Result<vk::DescriptorSet, VkError> {
        use ash::vk::Handle;
        if let Some(s) = self.inst_sets.get(&buffer.as_raw()) {
            return Ok(*s);
        }
        let set = self.alloc_set(self.set_layout_inst)?;
        let info = [vk::DescriptorBufferInfo::default().buffer(buffer).offset(0).range(vk::WHOLE_SIZE)];
        let write = vk::WriteDescriptorSet::default().dst_set(set).dst_binding(0).descriptor_type(vk::DescriptorType::STORAGE_BUFFER).buffer_info(&info);
        unsafe { self.device.raw().update_descriptor_sets(&[write], &[]) };
        self.inst_sets.insert(buffer.as_raw(), set);
        Ok(set)
    }

    // ---- pipelines ----

    pub fn pipeline(&mut self, key: &PipelineKey) -> Result<vk::Pipeline, VkError> {
        if let Some(p) = self.pipelines.get(key) {
            return Ok(p);
        }
        let module = if key.bindless { self.module_bindless.ok_or(VkError::Missing("the bindless shader module"))? } else { self.module };
        let p = create_pipeline(&self.device, self.layout, module, key, self.dyn_blend)?;
        self.pipelines.insert(*key, p);
        Ok(p)
    }

    // ---- retiring ----

    /// Something a frame up to `serial` may still use is gone from the GL side; it is destroyed once that frame is done.
    pub fn retire(&mut self, serial: u64, what: Dead) {
        self.dead.push((serial, what));
    }

    /// F7: gives back the chunks of this slot's rings that no frame used for a long time (call right after the slot's rings were reset).
    /// The chunk buffers and the descriptor sets keyed by their handles are retired with `serial` (and the sets leave the maps now, so a
    /// reused buffer handle never finds a stale set).
    pub fn trim_rings(&mut self, slot: usize, serial: u64) {
        use ash::vk::Handle;
        let Some(s) = self.slots.get_mut(slot) else { return };
        let vertex = s.vertex.trim();
        let staging = s.staging.trim();
        let uniform = s.uniform.trim();
        let inst = s.inst.trim();
        let mut sets = Vec::new();
        for b in &uniform {
            if let Some(set) = self.ubo_sets.remove(&b.buffer.as_raw()) {
                sets.push(set);
            }
        }
        for b in &inst {
            if let Some(set) = self.inst_sets.remove(&b.buffer.as_raw()) {
                sets.push(set);
            }
        }
        if !sets.is_empty() {
            self.retire(serial, Dead::Sets(sets));
        }
        for b in vertex.into_iter().chain(staging).chain(uniform).chain(inst) {
            self.retire(serial, Dead::Buffer(b));
        }
    }

    /// Frame `serial` begins: everything retired by a frame that has finished (`retired + frames in flight <= serial`) is destroyed.
    pub fn collect(&mut self, serial: u64, frames_in_flight: usize) {
        let keep_from = serial.saturating_sub(frames_in_flight as u64);
        let mut i = 0;
        while i < self.dead.len() {
            if self.dead[i].0 <= keep_from {
                let (_, d) = self.dead.swap_remove(i);
                self.destroy_dead(d);
            } else {
                i += 1;
            }
        }
    }

    fn destroy_dead(&mut self, d: Dead) {
        match d {
            Dead::Target(mut t) => self.device.destroy_target(&mut t),
            Dead::Buffer(mut b) => b.destroy(&self.device),
            Dead::Sets(sets) => self.free_sets(&sets),
        }
    }

    fn free_sets(&mut self, sets: &[vk::DescriptorSet]) {
        use ash::vk::Handle;
        let mut by_pool: HashMap<usize, Vec<vk::DescriptorSet>> = HashMap::new();
        for s in sets {
            if let Some(p) = self.set_pool.remove(&s.as_raw()) {
                if let Some(n) = self.pool_live.get_mut(p) {
                    *n = n.saturating_sub(1);
                }
                by_pool.entry(p).or_default().push(*s);
            }
        }
        for (p, group) in by_pool {
            if let Some(pool) = self.pools.get(p) {
                // (the pool was made with FREE_DESCRIPTOR_SET; a failure leaves the sets to the pool's destruction)
                let _ = unsafe { self.device.raw().free_descriptor_sets(*pool, &group) };
            }
        }
    }

    /// Releases every Vulkan object (the device is idle).
    pub fn destroy(&mut self) {
        for (_, d) in std::mem::take(&mut self.dead) {
            match d {
                Dead::Target(mut t) => self.device.destroy_target(&mut t),
                Dead::Buffer(mut b) => b.destroy(&self.device),
                Dead::Sets(_) => {}
            }
        }
        let names: Vec<u32> = self.textures.keys().copied().collect();
        for n in names {
            if let Some(mut t) = self.textures.remove(&n) {
                if let Some(mut i) = t.image.take() {
                    self.device.destroy_target(&mut i.target);
                }
            }
        }
        if let Some(mut i) = self.white.image.take() {
            self.device.destroy_target(&mut i.target);
        }
        for s in &mut self.slots {
            s.vertex.destroy(&self.device);
            s.uniform.destroy(&self.device);
            s.staging.destroy(&self.device);
            s.inst.destroy(&self.device);
            s.indirect.destroy(&self.device);
            s.pose.destroy(&self.device);
        }
        self.quad_ib.destroy(&self.device);
        for m in self.cloud_meshes.iter_mut().filter_map(Option::as_mut) {
            m.buffer.destroy(&self.device);
        }
        self.pipelines.destroy(&self.device);
        let raw = self.device.raw();
        unsafe {
            for (_, s) in self.samplers.drain() {
                raw.destroy_sampler(s, None);
            }
            // (destroying a pool frees its sets)
            for p in self.pools.drain(..) {
                raw.destroy_descriptor_pool(p, None);
            }
            raw.destroy_command_pool(self.oneshot_pool, None);
            raw.destroy_shader_module(self.module, None);
            if let Some(m) = self.module_bindless.take() {
                raw.destroy_shader_module(m, None);
            }
            raw.destroy_pipeline_layout(self.layout, None);
            raw.destroy_descriptor_set_layout(self.set_layout_ubo, None);
            raw.destroy_descriptor_set_layout(self.set_layout_tex, None);
            raw.destroy_descriptor_set_layout(self.set_layout_inst, None);
        }
        if let Some(mut b) = self.bindless.take() {
            b.destroy(&self.device);
        }
        self.ubo_sets.clear();
        self.inst_sets.clear();
        self.set_pool.clear();
        self.pool_live.clear();
    }
}

#[cfg(test)]
mod pool_tests {
    use super::pick_pool;

    #[test]
    fn a_pool_with_freed_slots_is_used_again_before_a_new_one_is_made() {
        assert_eq!(pick_pool(&[], 4, &[]), None);
        assert_eq!(pick_pool(&[4, 4], 4, &[]), None, "all full: the caller makes a pool");
        assert_eq!(pick_pool(&[4, 2], 4, &[]), Some(1));
        assert_eq!(pick_pool(&[1, 4], 4, &[]), Some(0), "an older pool whose sets were freed");
        assert_eq!(pick_pool(&[1, 2], 4, &[1]), Some(0), "a pool that ran out of a descriptor type is skipped");
        assert_eq!(pick_pool(&[1, 2], 4, &[0, 1]), None);
    }
}

#[cfg(test)]
mod batch_tests {
    use super::rects_overlap;

    #[test]
    fn rectangles_overlap_only_when_they_share_a_texel() {
        assert!(rects_overlap((0, 0, 16, 16), (8, 8, 16, 16)));
        assert!(rects_overlap((0, 0, 16, 16), (0, 0, 16, 16)));
        assert!(!rects_overlap((0, 0, 16, 16), (16, 0, 16, 16)), "touching edges share no texel");
        assert!(!rects_overlap((0, 0, 16, 16), (0, 16, 16, 16)));
        assert!(!rects_overlap((0, 0, 0, 0), (0, 0, 16, 16)), "an empty rectangle overlaps nothing");
    }
}
