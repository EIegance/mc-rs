//! Host-visible buffers the emulator writes during a frame: a bump allocator over a list of mapped chunks, one ring per frame in flight and
//! purpose (vertices, uniform blocks, texture staging). A ring is reset when its frame slot comes round again (the renderer has waited for
//! that slot's fence by then); a chunk is added when a frame needs more than it has had before, and a chunk after the first that no frame
//! has used for [`TRIM_AFTER_FRAMES`] resets is given back (`Ring::trim`: a pack reload's one-off 64 MB upload does not stay for the session).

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

/// Resets of a ring (its slot's frames) a chunk after the first may stay unused before it is given back: about 30 s at 60 fps with
/// 3 slots (1800 frames), so a chunk a busy scene needs every few seconds stays.
pub const TRIM_AFTER_FRAMES: u32 = 600;

pub struct Ring {
    name: &'static str,
    usage: vk::BufferUsageFlags,
    chunk_size: u64,
    pub chunks: Vec<Buffer>,
    bumps: Vec<Bump>,
    /// Per chunk: resets since a frame last allocated from it.
    idle: Vec<u32>,
    cur: usize,
}

impl Ring {
    pub fn new(name: &'static str, usage: vk::BufferUsageFlags, chunk_size: u64) -> Ring {
        Ring { name, usage, chunk_size, chunks: Vec::new(), bumps: Vec::new(), idle: Vec::new(), cur: 0 }
    }

    /// Starts the ring over (its previous contents are no longer in use).
    pub fn reset(&mut self) {
        self.cur = 0;
        self.idle.resize(self.bumps.len(), 0);
        for (b, idle) in self.bumps.iter_mut().zip(&mut self.idle) {
            *idle = if b.off > 0 { 0 } else { idle.saturating_add(1) };
            b.off = 0;
        }
    }

    /// Takes out the chunks after the first that were idle for [`TRIM_AFTER_FRAMES`] resets (call right after `reset`, when nothing of
    /// this ring is in use). The caller destroys them (and anything keyed by their buffer handles).
    pub fn trim(&mut self) -> Vec<Buffer> {
        let mut out = Vec::new();
        let mut i = 1;
        while i < self.chunks.len() {
            if self.idle.get(i).copied().unwrap_or(0) >= TRIM_AFTER_FRAMES {
                out.push(self.chunks.remove(i));
                self.bumps.remove(i);
                self.idle.remove(i);
            } else {
                i += 1;
            }
        }
        self.cur = 0;
        out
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
        self.idle.resize(self.bumps.len() - 1, 0);
        self.idle.insert(at, 0);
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
        self.idle.clear();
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

    fn ring_with(sizes: &[u64]) -> Ring {
        let mut r = Ring::new("test", vk::BufferUsageFlags::VERTEX_BUFFER, 1024);
        for &cap in sizes {
            r.chunks.push(Buffer { buffer: vk::Buffer::null(), alloc: None, size: cap });
            r.bumps.push(Bump { cap, off: 0 });
        }
        r
    }

    #[test]
    fn trim_keeps_the_first_chunk_and_drops_an_idle_big_one() {
        let mut r = ring_with(&[1024, 64 << 20, 2048]);
        for n in 0..TRIM_AFTER_FRAMES + 5 {
            // chunk 0 is used every frame, chunk 2 every 100th, the big chunk 1 never again
            r.bumps[0].alloc(16, 1);
            if n % 100 == 0 && r.bumps.len() == 3 {
                r.bumps[2].alloc(16, 1);
            } else if n % 100 == 0 {
                r.bumps[1].alloc(16, 1);
            }
            r.reset();
            let gone = r.trim();
            if n < TRIM_AFTER_FRAMES - 1 {
                assert!(gone.is_empty(), "frame {n}");
            }
            if !gone.is_empty() {
                assert_eq!(gone.len(), 1);
                assert_eq!(gone[0].size, 64 << 20);
            }
        }
        assert_eq!(r.chunks.iter().map(|c| c.size).collect::<Vec<_>>(), [1024, 2048]);
        assert_eq!((r.bumps.len(), r.idle.len()), (2, 2));
        // a ring that never used its first chunk keeps it all the same
        let mut r = ring_with(&[1024]);
        for _ in 0..TRIM_AFTER_FRAMES * 2 {
            r.reset();
            assert!(r.trim().is_empty());
        }
        assert_eq!(r.chunks.len(), 1);
        // an empty ring does not crash
        let mut e = ring_with(&[]);
        e.reset();
        assert!(e.trim().is_empty());
    }
}
