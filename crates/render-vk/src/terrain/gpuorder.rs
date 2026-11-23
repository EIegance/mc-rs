//! The blended translucent pass on the GPU, in the game's order (slice SOD-7, `docs/research/SODIUM_PLAN.md` T12 / SOD-7).
//!
//! VK11's culling (`gpucull`) appends the commands of a region with an atomic counter, so their order is whatever the invocations reach first. The
//! opaque and the depth-only pass do not care. The blended layer does: its picture is the order of the game's list (`sortedChunks`, near to far,
//! vanilla's `DistanceChunkSorter`), and a section is never sorted inside (1.6.4 does not; the look depends on it). So the commands are made by an
//! **ordered compaction** (a prefix sum over the list) in three small dispatches (`terrain_order.wgsl`):
//!
//! 1. one invocation per list entry tests the section as `gpucull` does and flags "draws something"; an inclusive scan of the flags inside the
//!    workgroup gives each entry its rank in the group, and the group its total;
//! 2. one workgroup scans the group totals;
//! 3. each drawing entry writes its command at its place among the drawing entries of the list.
//!
//! One vertex buffer serves one region, so the list is cut into **segments**, the runs of entries in one region (the CPU knows the region of every
//! entry; it does not know which entries the frustum culls). A segment's commands are packed from the list index its segment starts at, and the
//! last entry of the segment writes the segment's count at that index: the CPU records one `vkCmdDrawIndexedIndirectCount` per segment with fixed
//! offsets (`first * 20` and `first * 4`) and a maximum of the segment's length. The draws run in list order, each segment's commands in list
//! order, so the blend order is the game's, across region arenas.
//!
//! A translucent layer makes one command per section (no facing buckets are dropped: the pass does not cull faces), so the compaction counts
//! sections. The tests compare the commands with `gpucull::reference_section` in the list's order.

use ash::vk;
use gpu_allocator::MemoryLocation;

use super::draw::DrawCmd;
use super::gpu::Buf;
use super::gpucull::{CullPass, GpuCull, MAX_PASSES, UNIFORM_BYTES};
use crate::device::Device;
use crate::error::{VkCtx, VkError};

/// Entries of a workgroup of the flag and scatter dispatches (the shader's `GROUP`).
pub const GROUP: u32 = 128;
/// Bytes between the uniform blocks of the passes of a frame.
const UNIFORM_STRIDE: u64 = 256;
/// Bytes of a command of the buffer.
const CMD_BYTES: u64 = super::draw::CMD_SIZE as u64;
/// Words of a list entry.
pub const LIST_WORDS: usize = 3;
/// Entries of a segment at most (its draw's `maxDrawCount`; the device's `maxDrawIndirectCount` is at least this).
pub const MAX_SEGMENT: u32 = super::draw::MAX_COUNT as u32;
/// Bytes of an entry's scratch record (four words).
const SCRATCH_BYTES: u64 = 16;

/// A run of list entries in one vertex buffer (the arenas of several regions can share one: `slab`), one `vkCmdDrawIndexedIndirectCount`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Segment {
    /// The list index of its first entry: where its commands are packed from and where its count is written.
    pub first: u32,
    /// Its entries.
    pub len: u32,
    /// The slot of the region the segment began in (`Book::region_in_slot`).
    pub region_slot: u32,
    /// The vertex buffer of the entries (a region's own arena, or the slab it lies in).
    pub arena: vk::Buffer,
}

/// The list the compute passes read: [`LIST_WORDS`] words per entry (the section's table slot, the list index its segment starts at, the vertex
/// its region's arena starts at in the segment's buffer) and the segments.
#[derive(Debug, Default)]
pub struct OrderedList {
    pub words: Vec<u32>,
    pub segments: Vec<Segment>,
}

impl OrderedList {
    pub fn clear(&mut self) {
        self.words.clear();
        self.segments.clear();
    }

    /// Entries in the list.
    pub fn len(&self) -> usize {
        self.words.len() / LIST_WORDS
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// Starts a segment (its vertices are in `arena`; `region_slot` is the region of its first entry); the entries pushed from now on belong to it.
    pub fn open(&mut self, region_slot: u32, arena: vk::Buffer) {
        self.segments.push(Segment { first: self.len() as u32, len: 0, region_slot, arena });
    }

    /// Whether the open segment can take another entry in vertex buffer `arena`: it is that buffer and not at [`MAX_SEGMENT`] entries.
    pub fn open_takes(&self, arena: vk::Buffer) -> bool {
        self.segments.last().is_some_and(|g| g.arena == arena && g.len < MAX_SEGMENT)
    }

    /// Adds the section in table slot `slot` (its region's arena starts at vertex `base` of the segment's buffer) to the open segment.
    pub fn push(&mut self, slot: u32, base: u32) {
        let seg = self.segments.last_mut().expect("a segment is open before an entry is pushed");
        self.words.push(slot);
        self.words.push(seg.first);
        self.words.push(base);
        seg.len += 1;
    }
}

/// What recording a pass left for its draws.
#[derive(Debug, Clone, Copy)]
pub struct OrderedBufs {
    pub cmds: vk::Buffer,
    pub counts: vk::Buffer,
}

/// The buffers one pass of one frame slot uses.
#[derive(Default)]
struct PassBufs {
    list: Option<Buf>,
    scratch: Option<Buf>,
    sums: Option<Buf>,
    counts: Option<Buf>,
    cmds: Option<Buf>,
    set: vk::DescriptorSet,
}

#[derive(Default)]
struct SlotBufs {
    uniforms: Option<Buf>,
    passes: Vec<PassBufs>,
}

/// The three compute pipelines and the per-frame-slot buffers of the ordered translucent pass.
pub struct GpuOrder {
    shader: vk::ShaderModule,
    set_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    /// `cs_flag`, `cs_scan`, `cs_scatter`.
    pipelines: [vk::Pipeline; 3],
    pool: vk::DescriptorPool,
    slots: Vec<SlotBufs>,
    /// Commands and counts in host-visible memory so the tests can read them.
    readback: bool,
}

impl GpuOrder {
    pub fn new(dev: &Device) -> Result<GpuOrder, VkError> {
        let d = dev.raw();
        let words = crate::shaders::terrain_order_spirv();
        let shader = unsafe { d.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&words), None) }.ctx("vkCreateShaderModule")?;
        let mut me = GpuOrder {
            shader,
            set_layout: vk::DescriptorSetLayout::null(),
            layout: vk::PipelineLayout::null(),
            pipelines: [vk::Pipeline::null(); 3],
            pool: vk::DescriptorPool::null(),
            slots: Vec::new(),
            readback: false,
        };
        if let Err(e) = me.init(dev) {
            me.destroy(dev);
            return Err(e);
        }
        Ok(me)
    }

    fn init(&mut self, dev: &Device) -> Result<(), VkError> {
        let d = dev.raw();
        let storage = |binding: u32| vk::DescriptorSetLayoutBinding::default().binding(binding).descriptor_type(vk::DescriptorType::STORAGE_BUFFER).descriptor_count(1).stage_flags(vk::ShaderStageFlags::COMPUTE);
        let bindings = [
            storage(0),
            storage(1),
            storage(2),
            storage(3),
            storage(4),
            storage(5),
            vk::DescriptorSetLayoutBinding::default().binding(6).descriptor_type(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC).descriptor_count(1).stage_flags(vk::ShaderStageFlags::COMPUTE),
        ];
        self.set_layout = unsafe { d.create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings), None) }.ctx("vkCreateDescriptorSetLayout")?;
        let layouts = [self.set_layout];
        self.layout = unsafe { d.create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default().set_layouts(&layouts), None) }.ctx("vkCreatePipelineLayout")?;
        for (i, name) in [c"cs_flag", c"cs_scan", c"cs_scatter"].into_iter().enumerate() {
            let stage = vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::COMPUTE).module(self.shader).name(name);
            let info = [vk::ComputePipelineCreateInfo::default().stage(stage).layout(self.layout)];
            self.pipelines[i] = unsafe { d.create_compute_pipelines(dev.pipeline_cache(), &info, None) }.map_err(|(_, e)| VkError::Vk("vkCreateComputePipelines", e))?[0];
        }
        let max_sets = (MAX_PASSES * 4) as u32;
        let sizes = [
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::STORAGE_BUFFER).descriptor_count(6 * max_sets),
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC).descriptor_count(max_sets),
        ];
        self.pool = unsafe { d.create_descriptor_pool(&vk::DescriptorPoolCreateInfo::default().max_sets(max_sets).pool_sizes(&sizes), None) }.ctx("vkCreateDescriptorPool")?;
        Ok(())
    }

    /// Commands and counts live in host-visible memory from now on (new buffers; the tests read them back).
    pub fn set_readback(&mut self, on: bool) {
        self.readback = on;
    }

    /// Records the three dispatches of pass number `index` of the frame slot `slot` into `cmd` (outside any rendering scope) over `list` and
    /// makes the commands visible to the indirect draws. Returns the buffers the draws read.
    #[allow(clippy::too_many_arguments)]
    pub fn record(&mut self, dev: &Device, cmd: vk::CommandBuffer, slot: usize, index: usize, cull_table: vk::Buffer, pass: &CullPass, list: &OrderedList) -> Result<OrderedBufs, VkError> {
        while self.slots.len() <= slot {
            self.slots.push(SlotBufs::default());
        }
        let n = list.len() as u64;
        let groups = n.div_ceil(u64::from(GROUP)).max(1);
        let gpu_loc = if self.readback { MemoryLocation::CpuToGpu } else { MemoryLocation::GpuOnly };
        let s = &mut self.slots[slot];
        GpuCull::ensure(&mut s.uniforms, dev, "terrain order uniforms", UNIFORM_STRIDE * MAX_PASSES as u64, vk::BufferUsageFlags::UNIFORM_BUFFER, MemoryLocation::CpuToGpu)?;
        while s.passes.len() <= index {
            s.passes.push(PassBufs::default());
        }
        let p = &mut s.passes[index];
        let storage = vk::BufferUsageFlags::STORAGE_BUFFER;
        GpuCull::ensure(&mut p.list, dev, "terrain order list", (n * 4 * LIST_WORDS as u64).max(16), storage, MemoryLocation::CpuToGpu)?;
        GpuCull::ensure(&mut p.scratch, dev, "terrain order scratch", (n * SCRATCH_BYTES).max(16), storage, MemoryLocation::GpuOnly)?;
        GpuCull::ensure(&mut p.sums, dev, "terrain order sums", groups * 4, storage, MemoryLocation::GpuOnly)?;
        GpuCull::ensure(&mut p.counts, dev, "terrain order counts", (n * 4).max(16), storage | vk::BufferUsageFlags::INDIRECT_BUFFER, gpu_loc)?;
        GpuCull::ensure(&mut p.cmds, dev, "terrain order commands", (n * CMD_BYTES).max(16), storage | vk::BufferUsageFlags::INDIRECT_BUFFER, gpu_loc)?;
        if let Some(m) = p.list.as_mut().and_then(Buf::mapped) {
            for (i, v) in list.words.iter().enumerate() {
                m[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
        let uniform_at = index as u64 * UNIFORM_STRIDE;
        if let Some(m) = s.uniforms.as_mut().and_then(Buf::mapped) {
            let at = uniform_at as usize;
            m[at..at + UNIFORM_BYTES].copy_from_slice(&pass.to_bytes());
        }
        if let Some(b) = s.uniforms.as_ref() {
            b.flush(dev);
        }
        let p = &mut s.passes[index];
        if let Some(b) = p.list.as_ref() {
            b.flush(dev);
        }
        if p.set == vk::DescriptorSet::null() {
            let layouts = [self.set_layout];
            let sets = unsafe { dev.raw().allocate_descriptor_sets(&vk::DescriptorSetAllocateInfo::default().descriptor_pool(self.pool).set_layouts(&layouts)) }.ctx("vkAllocateDescriptorSets")?;
            p.set = sets[0];
        }
        let handle = |b: &Option<Buf>| b.as_ref().map_or(vk::Buffer::null(), |b| b.buffer);
        let handles = [cull_table, handle(&p.list), handle(&p.scratch), handle(&p.sums), handle(&p.cmds), handle(&p.counts)];
        // (written every time: a buffer that was destroyed and made again can get the handle the old one had, so comparing handles would miss it)
        {
            let infos: Vec<[vk::DescriptorBufferInfo; 1]> = handles.iter().map(|&b| [vk::DescriptorBufferInfo::default().buffer(b).range(vk::WHOLE_SIZE)]).collect();
            let uniform_info = [vk::DescriptorBufferInfo::default().buffer(s.uniforms.as_ref().map_or(vk::Buffer::null(), |b| b.buffer)).range(UNIFORM_BYTES as u64)];
            let mut writes = Vec::with_capacity(7);
            for (i, w) in infos.iter().enumerate() {
                writes.push(vk::WriteDescriptorSet::default().dst_set(p.set).dst_binding(i as u32).descriptor_type(vk::DescriptorType::STORAGE_BUFFER).buffer_info(w));
            }
            writes.push(vk::WriteDescriptorSet::default().dst_set(p.set).dst_binding(6).descriptor_type(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC).buffer_info(&uniform_info));
            unsafe { dev.raw().update_descriptor_sets(&writes, &[]) };
        }
        let d = dev.raw();
        let between = vk::MemoryBarrier::default().src_access_mask(vk::AccessFlags::SHADER_WRITE).dst_access_mask(vk::AccessFlags::SHADER_READ | vk::AccessFlags::SHADER_WRITE);
        unsafe {
            let before = vk::MemoryBarrier::default().src_access_mask(vk::AccessFlags::HOST_WRITE).dst_access_mask(vk::AccessFlags::SHADER_READ | vk::AccessFlags::SHADER_WRITE);
            d.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::HOST, vk::PipelineStageFlags::COMPUTE_SHADER, vk::DependencyFlags::empty(), &[before], &[], &[]);
            d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::COMPUTE, self.layout, 0, &[p.set], &[uniform_at as u32]);
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, self.pipelines[0]);
            d.cmd_dispatch(cmd, groups as u32, 1, 1);
            d.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::COMPUTE_SHADER, vk::PipelineStageFlags::COMPUTE_SHADER, vk::DependencyFlags::empty(), &[between], &[], &[]);
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, self.pipelines[1]);
            d.cmd_dispatch(cmd, 1, 1, 1);
            d.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::COMPUTE_SHADER, vk::PipelineStageFlags::COMPUTE_SHADER, vk::DependencyFlags::empty(), &[between], &[], &[]);
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, self.pipelines[2]);
            d.cmd_dispatch(cmd, groups as u32, 1, 1);
            let after = vk::MemoryBarrier::default().src_access_mask(vk::AccessFlags::SHADER_WRITE).dst_access_mask(vk::AccessFlags::INDIRECT_COMMAND_READ);
            d.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::COMPUTE_SHADER, vk::PipelineStageFlags::DRAW_INDIRECT, vk::DependencyFlags::empty(), &[after], &[], &[]);
        }
        Ok(OrderedBufs { cmds: handles[4], counts: handles[5] })
    }

    /// The commands pass `index` of frame slot `slot` made (only with [`GpuOrder::set_readback`], once the frame is done): per segment, its commands
    /// in the order they are drawn.
    pub fn read_back(&mut self, slot: usize, index: usize, segments: &[Segment]) -> Vec<Vec<DrawCmd>> {
        let Some(p) = self.slots.get_mut(slot).and_then(|s| s.passes.get_mut(index)) else { return Vec::new() };
        let word = |m: &[u8], i: usize| u32::from_le_bytes(m[i * 4..i * 4 + 4].try_into().unwrap_or_default());
        let counts: Vec<u32> = match p.counts.as_mut().and_then(Buf::mapped) {
            Some(m) => segments.iter().map(|s| word(m, s.first as usize).min(s.len)).collect(),
            None => return Vec::new(),
        };
        let Some(m) = p.cmds.as_mut().and_then(Buf::mapped) else { return Vec::new() };
        segments
            .iter()
            .zip(counts)
            .map(|(s, n)| {
                (0..n)
                    .map(|c| {
                        let w = (s.first + c) as usize * 5;
                        DrawCmd { index_count: word(m, w), vertex_offset: word(m, w + 3) as i32, first_instance: word(m, w + 4) }
                    })
                    .collect()
            })
            .collect()
    }

    /// Frees every Vulkan object (the device is idle or the frames are done).
    pub fn destroy(&mut self, dev: &Device) {
        let d = dev.raw();
        for s in &mut self.slots {
            if let Some(b) = s.uniforms.as_mut() {
                b.destroy(dev);
            }
            for p in &mut s.passes {
                for b in [p.list.as_mut(), p.scratch.as_mut(), p.sums.as_mut(), p.counts.as_mut(), p.cmds.as_mut()].into_iter().flatten() {
                    b.destroy(dev);
                }
            }
        }
        self.slots.clear();
        unsafe {
            if self.pool != vk::DescriptorPool::null() {
                d.destroy_descriptor_pool(self.pool, None);
            }
            for p in &mut self.pipelines {
                if *p != vk::Pipeline::null() {
                    d.destroy_pipeline(*p, None);
                    *p = vk::Pipeline::null();
                }
            }
            if self.layout != vk::PipelineLayout::null() {
                d.destroy_pipeline_layout(self.layout, None);
            }
            if self.set_layout != vk::DescriptorSetLayout::null() {
                d.destroy_descriptor_set_layout(self.set_layout, None);
            }
            if self.shader != vk::ShaderModule::null() {
                d.destroy_shader_module(self.shader, None);
            }
        }
        self.pool = vk::DescriptorPool::null();
        self.layout = vk::PipelineLayout::null();
        self.set_layout = vk::DescriptorSetLayout::null();
        self.shader = vk::ShaderModule::null();
    }
}

/// The three dispatches' arithmetic on the CPU, kernel by kernel (`terrain_order.wgsl`): `entries[i]` = (the section's index count, 0 when it draws
/// nothing; the list index its segment starts at). Returns the command buffer as (list index of the command, index count) per used position and
/// the count of every segment head. The unit tests compare it with the plain sequential order.
pub fn model(entries: &[(u32, u32)]) -> (Vec<Option<u32>>, Vec<u32>) {
    let n = entries.len();
    let g = GROUP as usize;
    let groups = n.div_ceil(g).max(1);
    // dispatch 1: ranks inside a group, group totals
    let mut rank = vec![0u32; n];
    let mut sums = vec![0u32; groups];
    for (gi, sum) in sums.iter_mut().enumerate() {
        let mut run = 0;
        for i in gi * g..((gi + 1) * g).min(n) {
            rank[i] = run;
            run += u32::from(entries[i].0 != 0);
        }
        *sum = run;
    }
    // dispatch 2: exclusive scan of the totals
    let mut run = 0;
    for s in sums.iter_mut() {
        let v = *s;
        *s = run;
        run += v;
    }
    // dispatch 3: scatter
    let mut cmds = vec![None; n];
    let mut counts = vec![0u32; n];
    for i in 0..n {
        let (count, seg) = (entries[i].0, entries[i].1 as usize);
        let at = sums[i / g] + rank[i];
        let seg_at = sums[seg / g] + rank[seg];
        let draws = u32::from(count != 0);
        if count != 0 {
            cmds[seg + (at - seg_at) as usize] = Some(i as u32);
        }
        if i + 1 == n || entries[i + 1].1 as usize != seg {
            counts[seg] = at + draws - seg_at;
        }
    }
    (cmds, counts)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }
    }

    /// A random list: segments of 1..max_seg entries, each entry drawing with probability `p` per cent.
    fn random_entries(rng: &mut Rng, n: usize, max_seg: u64, p: u64) -> Vec<(u32, u32)> {
        let mut v = Vec::new();
        while v.len() < n {
            let start = v.len() as u32;
            let len = 1 + rng.next() % max_seg;
            for _ in 0..len.min((n - v.len()) as u64) {
                v.push((if rng.next() % 100 < p { 6 * (1 + (rng.next() % 5) as u32) } else { 0 }, start));
            }
        }
        v
    }

    /// The plain sequential order: per segment, the drawing entries in list order.
    fn sequential(entries: &[(u32, u32)]) -> (Vec<Option<u32>>, Vec<u32>) {
        let mut cmds = vec![None; entries.len()];
        let mut counts = vec![0u32; entries.len()];
        let mut i = 0;
        while i < entries.len() {
            let seg = entries[i].1 as usize;
            let mut k = 0;
            while i < entries.len() && entries[i].1 as usize == seg {
                if entries[i].0 != 0 {
                    cmds[seg + k] = Some(i as u32);
                    k += 1;
                }
                i += 1;
            }
            counts[seg] = k as u32;
        }
        (cmds, counts)
    }

    #[test]
    fn the_compaction_is_the_sequential_order_for_every_list_shape() {
        let mut rng = Rng(0x5EED_0007_C0DE_1234);
        for &(n, max_seg, p) in &[(1, 1, 100), (1, 1, 0), (5, 3, 50), (127, 4, 70), (128, 128, 50), (129, 9, 50), (300, 1, 50), (1000, 7, 30), (4097, 40, 60), (20_000, 3, 25), (20_000, 5000, 90)] {
            for _ in 0..3 {
                let e = random_entries(&mut rng, n, max_seg, p);
                assert_eq!(model(&e), sequential(&e), "n {n}, segments up to {max_seg}, {p} %");
            }
        }
    }

    #[test]
    fn a_segment_takes_entries_of_one_buffer_up_to_the_maximum() {
        use ash::vk::Handle;
        let (a, b) = (vk::Buffer::from_raw(1), vk::Buffer::from_raw(2));
        let mut l = OrderedList::default();
        assert!(!l.open_takes(a), "no segment yet");
        l.open(0, a);
        assert!(l.open_takes(a) && !l.open_takes(b));
        for i in 0..MAX_SEGMENT {
            l.push(i, 0);
        }
        assert!(!l.open_takes(a), "full");
        l.open(0, a);
        assert!(l.open_takes(a));
    }

    #[test]
    fn a_list_builder_cuts_segments_where_the_region_changes() {
        let mut l = OrderedList::default();
        l.open(3, vk::Buffer::null());
        l.push(10, 0);
        l.push(11, 0);
        l.open(5, vk::Buffer::null());
        l.push(12, 7);
        l.open(3, vk::Buffer::null());
        l.push(13, 0);
        l.push(14, 0);
        assert_eq!(l.words, vec![10, 0, 0, 11, 0, 0, 12, 2, 7, 13, 3, 0, 14, 3, 0]);
        assert_eq!(l.segments.iter().map(|s| (s.first, s.len, s.region_slot)).collect::<Vec<_>>(), vec![(0, 2, 3), (2, 1, 5), (3, 2, 3)]);
        assert_eq!(l.len(), 5);
        l.clear();
        assert!(l.is_empty() && l.segments.is_empty());
    }
}
