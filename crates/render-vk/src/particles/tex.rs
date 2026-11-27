//! Small GPU helpers of the particle pass: a sampled RGBA8 image uploaded through a staging buffer (the particle sheet, the atlases and
//! the two own textures when the emulator's textures are not at hand, and the replay's background), a host-visible mapped buffer, and
//! the one-time command buffer both use.

use std::sync::Arc;

use ash::vk;
use gpu_allocator::vulkan::Allocation;
use gpu_allocator::MemoryLocation;

use crate::device::{Device, Target};
use crate::error::{VkCtx, VkError};

/// A buffer in host-visible memory, mapped for its whole life.
pub struct HostBuffer {
    device: Arc<Device>,
    pub buffer: vk::Buffer,
    alloc: Option<Allocation>,
    pub size: u64,
}

impl HostBuffer {
    /// `location`: `CpuToGpu` for what the GPU reads, `GpuToCpu` for a readback.
    pub fn new(device: &Arc<Device>, size: u64, usage: vk::BufferUsageFlags, location: MemoryLocation, name: &str) -> Result<HostBuffer, VkError> {
        let size = size.max(16);
        let buffer = unsafe { device.raw().create_buffer(&vk::BufferCreateInfo::default().size(size).usage(usage), None) }.ctx("vkCreateBuffer")?;
        let req = unsafe { device.raw().get_buffer_memory_requirements(buffer) };
        let alloc = match device.allocate(name, req, location, true) {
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
        if alloc.mapped_ptr().is_none() {
            unsafe { device.raw().destroy_buffer(buffer, None) };
            device.free(alloc);
            return Err(VkError::Alloc(format!("{name}: the memory is not host mapped")));
        }
        Ok(HostBuffer { device: device.clone(), buffer, alloc: Some(alloc), size })
    }

    /// Copies `data` to `offset` and flushes the range when the memory is not coherent.
    pub fn write(&mut self, offset: u64, data: &[u8]) -> Result<(), VkError> {
        let alloc = self.alloc.as_mut().ok_or_else(|| VkError::Alloc("no buffer memory".into()))?;
        let slice = alloc.mapped_slice_mut().ok_or_else(|| VkError::Alloc("the buffer is not mapped".into()))?;
        let end = offset as usize + data.len();
        slice.get_mut(offset as usize..end).ok_or_else(|| VkError::Alloc("write past the buffer".into()))?.copy_from_slice(data);
        self.flush(offset, data.len() as u64)
    }

    /// Flushes `len` bytes at `offset` when the memory is not coherent: only the atoms they touch while that stays inside the buffer's own memory (LK-5: a
    /// host-visible buffer of 64 MiB written section by section must not flush its whole tail each time), else the rest of the memory.
    fn flush(&self, offset: u64, len: u64) -> Result<(), VkError> {
        let alloc = self.alloc.as_ref().ok_or_else(|| VkError::Alloc("no buffer memory".into()))?;
        if alloc.memory_properties().contains(vk::MemoryPropertyFlags::HOST_COHERENT) {
            return Ok(());
        }
        let atom = self.device.instance().caps().limits.non_coherent_atom_size.max(1);
        let start = alloc.offset() + offset;
        let from = start / atom * atom;
        let end = (start + len).div_ceil(atom) * atom;
        let size = if end <= alloc.offset() + alloc.size() { end - from } else { vk::WHOLE_SIZE };
        let range = vk::MappedMemoryRange::default().memory(unsafe { alloc.memory() }).offset(from).size(size);
        unsafe { self.device.raw().flush_mapped_memory_ranges(&[range]) }.ctx("vkFlushMappedMemoryRanges")
    }

    /// The property flags of the memory the buffer lives in (device-local or system, host visible).
    pub fn memory_flags(&self) -> vk::MemoryPropertyFlags {
        self.alloc.as_ref().map_or(vk::MemoryPropertyFlags::empty(), |a| a.memory_properties())
    }

    /// Copies runs of little-endian words (`(byte offset, words)`) into the mapping and flushes once, whatever their number: no byte copy of the words in
    /// between, one flush call for the whole batch. A run past the buffer is an error; the runs before it are written.
    pub fn write_words<'a>(&mut self, runs: impl IntoIterator<Item = (u64, &'a [u32])>) -> Result<(), VkError> {
        let alloc = self.alloc.as_mut().ok_or_else(|| VkError::Alloc("no buffer memory".into()))?;
        let slice = alloc.mapped_slice_mut().ok_or_else(|| VkError::Alloc("the buffer is not mapped".into()))?;
        let mut first: Option<u64> = None;
        let mut last_end = 0u64;
        let mut failed = false;
        for (offset, words) in runs {
            let end = offset as usize + words.len() * 4;
            let Some(dst) = slice.get_mut(offset as usize..end) else {
                failed = true;
                break;
            };
            for (d, w) in dst.as_chunks_mut::<4>().0.iter_mut().zip(words) {
                d.copy_from_slice(&w.to_le_bytes());
            }
            first = Some(first.map_or(offset, |f| f.min(offset)));
            last_end = last_end.max(end as u64);
        }
        if let Some(offset) = first {
            self.flush(offset, last_end - offset)?;
        }
        if failed {
            return Err(VkError::Alloc("write past the buffer".into()));
        }
        Ok(())
    }

    /// The mapped bytes after the GPU wrote them (a readback); invalidates the range when the memory is not coherent.
    pub fn read(&self, len: usize) -> Result<Vec<u8>, VkError> {
        let alloc = self.alloc.as_ref().ok_or_else(|| VkError::Alloc("no buffer memory".into()))?;
        if !alloc.memory_properties().contains(vk::MemoryPropertyFlags::HOST_COHERENT) {
            let atom = self.device.instance().caps().limits.non_coherent_atom_size.max(1);
            let from = alloc.offset() / atom * atom;
            let range = vk::MappedMemoryRange::default().memory(unsafe { alloc.memory() }).offset(from).size(vk::WHOLE_SIZE);
            unsafe { self.device.raw().invalidate_mapped_memory_ranges(&[range]) }.ctx("vkInvalidateMappedMemoryRanges")?;
        }
        let slice = alloc.mapped_slice().ok_or_else(|| VkError::Alloc("the buffer is not mapped".into()))?;
        Ok(slice.get(..len).ok_or_else(|| VkError::Alloc("read past the buffer".into()))?.to_vec())
    }
}

impl Drop for HostBuffer {
    fn drop(&mut self) {
        unsafe { self.device.raw().destroy_buffer(self.buffer, None) };
        if let Some(a) = self.alloc.take() {
            self.device.free(a);
        }
    }
}

/// Records `record` into a fresh command buffer, submits it on the device's queue and waits for it.
pub fn one_time_submit(device: &Arc<Device>, record: impl FnOnce(vk::CommandBuffer)) -> Result<(), VkError> {
    let d = device.raw();
    let pool = unsafe {
        d.create_command_pool(&vk::CommandPoolCreateInfo::default().queue_family_index(device.family()).flags(vk::CommandPoolCreateFlags::TRANSIENT), None)
    }
    .ctx("vkCreateCommandPool")?;
    let result = (|| {
        let cmd = unsafe {
            d.allocate_command_buffers(&vk::CommandBufferAllocateInfo::default().command_pool(pool).level(vk::CommandBufferLevel::PRIMARY).command_buffer_count(1))
        }
        .ctx("vkAllocateCommandBuffers")?[0];
        unsafe {
            d.begin_command_buffer(cmd, &vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT)).ctx("vkBeginCommandBuffer")?;
        }
        record(cmd);
        unsafe { d.end_command_buffer(cmd) }.ctx("vkEndCommandBuffer")?;
        let fence = unsafe { d.create_fence(&vk::FenceCreateInfo::default(), None) }.ctx("vkCreateFence")?;
        let cmds = [cmd];
        let submit = [vk::SubmitInfo::default().command_buffers(&cmds)];
        let r = unsafe { d.queue_submit(device.queue(), &submit, fence) }.ctx("vkQueueSubmit").and_then(|()| unsafe { d.wait_for_fences(&[fence], true, crate::frame::FENCE_TIMEOUT_NS) }.ctx("vkWaitForFences"));
        unsafe { d.destroy_fence(fence, None) };
        r
    })();
    unsafe { d.destroy_command_pool(pool, None) };
    result
}

/// An RGBA8 image the fragment shader samples, with a nearest or linear sampler (`GL_TEXTURE_MIN/MAG_FILTER`).
pub struct SampledImage {
    device: Arc<Device>,
    target: Target,
    pub sampler: vk::Sampler,
    pub width: u32,
    pub height: u32,
}

impl SampledImage {
    /// Uploads `rgba` (`width * height * 4` bytes, row 0 at the top) and leaves the image in `SHADER_READ_ONLY_OPTIMAL`.
    pub fn from_rgba(device: &Arc<Device>, width: u32, height: u32, rgba: &[u8], linear: bool) -> Result<SampledImage, VkError> {
        assert_eq!(rgba.len(), width as usize * height as usize * 4, "pixel data does not match the size");
        let extent = vk::Extent2D { width, height };
        let target = device.create_target(
            extent,
            vk::Format::R8G8B8A8_UNORM,
            vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST,
            vk::ImageAspectFlags::COLOR,
            "particle texture",
        )?;
        let mut me = SampledImage { device: device.clone(), target, sampler: vk::Sampler::null(), width, height };
        let mut staging = HostBuffer::new(device, rgba.len() as u64, vk::BufferUsageFlags::TRANSFER_SRC, MemoryLocation::CpuToGpu, "particle texture staging")?;
        staging.write(0, rgba)?;
        let image = me.target.image;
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
                .image_extent(vk::Extent3D { width, height, depth: 1 });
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
        drop(staging);
        me.sampler = make_sampler(device, linear)?;
        Ok(me)
    }

    pub fn view(&self) -> vk::ImageView {
        self.target.view
    }
}

impl Drop for SampledImage {
    fn drop(&mut self) {
        unsafe {
            if self.sampler != vk::Sampler::null() {
                self.device.raw().destroy_sampler(self.sampler, None);
            }
        }
        self.device.destroy_target(&mut self.target);
    }
}

/// A clamped sampler without mipmaps, nearest or linear (`GL_NEAREST` / `GL_LINEAR`).
pub fn make_sampler(device: &Arc<Device>, linear: bool) -> Result<vk::Sampler, VkError> {
    let filter = if linear { vk::Filter::LINEAR } else { vk::Filter::NEAREST };
    let info = vk::SamplerCreateInfo::default()
        .mag_filter(filter)
        .min_filter(filter)
        .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
        .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
        .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
        .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE)
        .max_lod(0.25);
    unsafe { device.raw().create_sampler(&info, None) }.ctx("vkCreateSampler")
}
