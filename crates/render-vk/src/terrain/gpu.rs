//! Small Vulkan helpers of the terrain: buffers with their memory, host-visible flushing, the vertex layout, one-off barriers.

use ash::vk;
use gpu_allocator::vulkan::Allocation;
use gpu_allocator::MemoryLocation;

use crate::device::Device;
use crate::error::{VkCtx, VkError};

/// A buffer with its memory.
pub struct Buf {
    pub buffer: vk::Buffer,
    alloc: Option<Allocation>,
    pub size: u64,
}

impl Buf {
    pub fn new(dev: &Device, name: &str, size: u64, usage: vk::BufferUsageFlags, location: MemoryLocation) -> Result<Buf, VkError> {
        let size = size.max(16);
        let buffer = unsafe { dev.raw().create_buffer(&vk::BufferCreateInfo::default().size(size).usage(usage), None) }.ctx("vkCreateBuffer")?;
        let req = unsafe { dev.raw().get_buffer_memory_requirements(buffer) };
        let alloc = match dev.allocate(name, req, location, true) {
            Ok(a) => a,
            Err(e) => {
                unsafe { dev.raw().destroy_buffer(buffer, None) };
                return Err(e);
            }
        };
        if let Err(e) = unsafe { dev.raw().bind_buffer_memory(buffer, alloc.memory(), alloc.offset()) } {
            unsafe { dev.raw().destroy_buffer(buffer, None) };
            dev.free(alloc);
            return Err(VkError::Vk("vkBindBufferMemory", e));
        }
        Ok(Buf { buffer, alloc: Some(alloc), size })
    }

    /// The mapped bytes of a host-visible buffer.
    pub fn mapped(&mut self) -> Option<&mut [u8]> {
        self.alloc.as_mut().and_then(|a| a.mapped_slice_mut())
    }

    /// Makes host writes visible to the device on memory that is not coherent (a no-op on coherent memory).
    pub fn flush(&self, dev: &Device) {
        let Some(a) = self.alloc.as_ref() else { return };
        if a.memory_properties().contains(vk::MemoryPropertyFlags::HOST_COHERENT) {
            return;
        }
        let atom = dev.instance().caps().limits.non_coherent_atom_size.max(1);
        let off = a.offset() / atom * atom;
        let range = vk::MappedMemoryRange::default().memory(unsafe { a.memory() }).offset(off).size(vk::WHOLE_SIZE);
        let _ = unsafe { dev.raw().flush_mapped_memory_ranges(&[range]) };
    }

    /// Makes device writes visible to the host on memory that is not coherent (a no-op on coherent memory).
    pub fn invalidate(&self, dev: &Device) {
        let Some(a) = self.alloc.as_ref() else { return };
        if a.memory_properties().contains(vk::MemoryPropertyFlags::HOST_COHERENT) {
            return;
        }
        let atom = dev.instance().caps().limits.non_coherent_atom_size.max(1);
        let off = a.offset() / atom * atom;
        let range = vk::MappedMemoryRange::default().memory(unsafe { a.memory() }).offset(off).size(vk::WHOLE_SIZE);
        let _ = unsafe { dev.raw().invalidate_mapped_memory_ranges(&[range]) };
    }

    pub fn destroy(&mut self, dev: &Device) {
        if self.buffer != vk::Buffer::null() {
            unsafe { dev.raw().destroy_buffer(self.buffer, None) };
            self.buffer = vk::Buffer::null();
        }
        if let Some(a) = self.alloc.take() {
            dev.free(a);
        }
    }
}

/// The stride of a compact vertex.
pub const STRIDE: u32 = super::vertex::VERTEX_SIZE as u32;

pub fn vertex_bindings() -> [vk::VertexInputBindingDescription; 1] {
    [vk::VertexInputBindingDescription::default().binding(0).stride(STRIDE).input_rate(vk::VertexInputRate::VERTEX)]
}

/// Position (x, y, z and the light bytes read as a fourth lane), light, uv, colour: see `vertex.rs`.
pub fn vertex_attributes() -> [vk::VertexInputAttributeDescription; 4] {
    [
        vk::VertexInputAttributeDescription::default().location(0).binding(0).format(vk::Format::R16G16B16A16_SINT).offset(0),
        vk::VertexInputAttributeDescription::default().location(1).binding(0).format(vk::Format::R8G8_UINT).offset(6),
        vk::VertexInputAttributeDescription::default().location(2).binding(0).format(vk::Format::R16G16_UINT).offset(8),
        vk::VertexInputAttributeDescription::default().location(3).binding(0).format(vk::Format::R8G8B8A8_UNORM).offset(12),
    ]
}

pub fn color_range() -> vk::ImageSubresourceRange {
    color_range_levels(1)
}

/// The colour aspect of the first `levels` mip levels.
pub fn color_range_levels(levels: u32) -> vk::ImageSubresourceRange {
    vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::COLOR).level_count(levels).layer_count(1)
}

/// An image layout transition for a sampled texture of `levels` mip levels that is updated by transfers.
pub fn image_barrier(
    image: vk::Image,
    old: vk::ImageLayout,
    new: vk::ImageLayout,
    src_access: vk::AccessFlags,
    dst_access: vk::AccessFlags,
    levels: u32,
) -> vk::ImageMemoryBarrier<'static> {
    vk::ImageMemoryBarrier::default()
        .old_layout(old)
        .new_layout(new)
        .src_access_mask(src_access)
        .dst_access_mask(dst_access)
        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .image(image)
        .subresource_range(color_range_levels(levels))
}

/// Rounds `n` up to a multiple of 16 (the offsets of staged data).
pub fn align16(n: u64) -> u64 {
    n.div_ceil(16) * 16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_attributes_cover_the_sixteen_bytes_of_a_vertex_without_overlap() {
        let a = vertex_attributes();
        assert_eq!(STRIDE, 16);
        // x, y, z (+ the light bytes read as a fourth lane), light, uv, colour
        assert_eq!(a.iter().map(|a| a.offset).collect::<Vec<_>>(), vec![0, 6, 8, 12]);
        assert_eq!(a[0].format, vk::Format::R16G16B16A16_SINT);
    }

    #[test]
    fn align16_rounds_up() {
        assert_eq!([0, 1, 15, 16, 17, 64].map(align16), [0, 16, 16, 16, 32, 64]);
    }
}
