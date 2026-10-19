//! Host-visible buffers the emulator writes during a frame: a bump allocator over a list of mapped chunks, one ring per frame in flight and
//! purpose (vertices, uniform blocks, texture staging). A ring is reset when its frame slot comes round again (the renderer has waited for
//! that slot's fence by then), so nothing is freed during the run; a chunk is added when a frame needs more than it has had before.

use ash::vk;
use gpu_allocator::vulkan::Allocation;
use gpu_allocator::MemoryLocation;

use crate::device::Device;
use crate::error::{VkCtx, VkError};

/// A buffer with its memory.
pub struct Buffer {
    pub buffer: vk::Buffer,
    pub alloc: Option<Allocation>,
    pub size: u64,
}

impl Buffer {
    pub fn new(device: &Device, name: &str, size: u64, usage: vk::BufferUsageFlags, location: MemoryLocation) -> Result<Buffer, VkError> {
        let buffer = unsafe {
            device.raw().create_buffer(&vk::BufferCreateInfo::default().size(size).usage(usage).sharing_mode(vk::SharingMode::EXCLUSIVE), None)
        }
        .ctx("vkCreateBuffer")?;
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
        Ok(Buffer { buffer, alloc: Some(alloc), size })
    }

    /// The persistently mapped memory (null for device-local buffers).
    pub fn mapped(&self) -> *mut u8 {
        self.alloc.as_ref().and_then(|a| a.mapped_ptr()).map_or(std::ptr::null_mut(), |p| p.as_ptr() as *mut u8)
    }

    pub fn destroy(&mut self, device: &Device) {
        if self.buffer != vk::Buffer::null() {
            unsafe { device.raw().destroy_buffer(self.buffer, None) };
            self.buffer = vk::Buffer::null();
        }
        if let Some(a) = self.alloc.take() {
            device.free(a);
        }
    }
}

/// Rounds `v` up to a multiple of `align` (a power of two or any positive value).
pub fn align_up(v: u64, align: u64) -> u64 {
    if align <= 1 {
        v
    } else {
        v.div_ceil(align) * align
    }
}

/// A bump allocator over `cap` bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bump {
    pub cap: u64,
    pub off: u64,
}

impl Bump {
    /// The offset of `size` bytes aligned to `align`, or `None` when they do not fit in what is left.
    pub fn alloc(&mut self, size: u64, align: u64) -> Option<u64> {
        let at = align_up(self.off, align);
        let end = at.checked_add(size)?;
        if end > self.cap {
            return None;
        }
        self.off = end;
        Some(at)
    }
}

/// Where an allocation of a ring is.
#[derive(Clone, Copy, Debug)]
pub struct RingSlice {
    pub buffer: vk::Buffer,
    pub chunk: usize,
    pub offset: u64,
    /// Where to write (`size` bytes, valid until the ring is reset).
    pub ptr: *mut u8,
}

pub struct Ring {
    name: &'static str,
    usage: vk::BufferUsageFlags,
    chunk_size: u64,
    pub chunks: Vec<Buffer>,
    bumps: Vec<Bump>,
    cur: usize,
}

impl Ring {
    pub fn new(name: &'static str, usage: vk::BufferUsageFlags, chunk_size: u64) -> Ring {
        Ring { name, usage, chunk_size, chunks: Vec::new(), bumps: Vec::new(), cur: 0 }
    }

    /// Starts the ring over (its previous contents are no longer in use).
    pub fn reset(&mut self) {
        self.cur = 0;
        for b in &mut self.bumps {
            b.off = 0;
        }
    }

    pub fn total_bytes(&self) -> u64 {
        self.chunks.iter().map(|c| c.size).sum()
    }

    /// `size` bytes at `align` in the current chunk, the next one that fits, or a new chunk. `Err` when a new chunk cannot be made.
    pub fn alloc(&mut self, device: &Device, size: u64, align: u64) -> Result<RingSlice, VkError> {
        while self.cur < self.chunks.len() {
            if let Some(off) = self.bumps[self.cur].alloc(size, align) {
                return Ok(self.slice(self.cur, off));
            }
            // the rest of this chunk is left; a later chunk may be larger
            if self.cur + 1 < self.chunks.len() && self.chunks[self.cur + 1].size >= size {
                self.cur += 1;
            } else {
                break;
            }
        }
        let want = size.max(self.chunk_size);
        let chunk = Buffer::new(device, self.name, want, self.usage, MemoryLocation::CpuToGpu)?;
        // (inserted after the current one so the chunks keep the order they are used in)
        let at = if self.chunks.is_empty() { 0 } else { self.cur + 1 };
        self.chunks.insert(at, chunk);
        self.bumps.insert(at, Bump { cap: want, off: 0 });
        self.cur = at;
        let off = self.bumps[at].alloc(size, align).ok_or_else(|| VkError::Alloc(format!("{}: {size} bytes do not fit a new chunk", self.name)))?;
        Ok(self.slice(at, off))
    }

    fn slice(&self, chunk: usize, offset: u64) -> RingSlice {
        let base = self.chunks[chunk].mapped();
        // SAFETY: the chunk is mapped for its whole size and `offset` is inside it
        let ptr = if base.is_null() { base } else { unsafe { base.add(offset as usize) } };
        RingSlice { buffer: self.chunks[chunk].buffer, chunk, offset, ptr }
    }

    pub fn destroy(&mut self, device: &Device) {
        for c in &mut self.chunks {
            c.destroy(device);
        }
        self.chunks.clear();
        self.bumps.clear();
        self.cur = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn align_up_rounds_to_multiples() {
        assert_eq!(align_up(0, 256), 0);
        assert_eq!(align_up(1, 256), 256);
        assert_eq!(align_up(256, 256), 256);
        assert_eq!(align_up(257, 64), 320);
        assert_eq!(align_up(5, 0), 5);
        assert_eq!(align_up(5, 1), 5);
        assert_eq!(align_up(10, 3), 12);
    }

    #[test]
    fn bump_allocations_are_aligned_and_do_not_overlap() {
        let mut b = Bump { cap: 1000, off: 0 };
        assert_eq!(b.alloc(10, 32), Some(0));
        assert_eq!(b.alloc(10, 32), Some(32));
        assert_eq!(b.alloc(100, 1), Some(42));
        assert_eq!(b.off, 142);
        assert_eq!(b.alloc(8, 64), Some(192));
    }

    #[test]
    fn bump_refuses_what_does_not_fit_and_keeps_its_place() {
        let mut b = Bump { cap: 100, off: 0 };
        assert_eq!(b.alloc(60, 1), Some(0));
        assert_eq!(b.alloc(50, 1), None);
        assert_eq!(b.off, 60);
        // alignment padding counts
        assert_eq!(b.alloc(40, 64), None);
        assert_eq!(b.alloc(36, 64), Some(64));
        // the exact end fits
        assert_eq!(Bump { cap: 64, off: 0 }.alloc(64, 1), Some(0));
        // an overflowing size does not wrap
        assert_eq!(Bump { cap: 64, off: 0 }.alloc(u64::MAX, 1), None);
    }

    #[test]
    fn a_reset_ring_starts_over() {
        let mut r = Ring::new("test", vk::BufferUsageFlags::VERTEX_BUFFER, 1024);
        // (no chunks yet: reset only rewinds)
        r.reset();
        assert_eq!(r.total_bytes(), 0);
        r.bumps.push(Bump { cap: 10, off: 7 });
        r.cur = 0;
        r.reset();
        assert_eq!(r.bumps[0].off, 0);
        assert_eq!(r.cur, 0);
    }
}
