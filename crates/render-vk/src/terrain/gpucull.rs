//! GPU-driven culling of the native terrain (slice VK11, `docs/CLIENT_PERF_VULKAN.md` D4 and 6.1b): a compute pass that reads the game's
//! list of sections for a pass, tests each section against the frustum, drops the facing buckets that face away, and writes the
//! `VkDrawIndexedIndirectCommand`s and a count per region; the draw is `vkCmdDrawIndexedIndirectCount` over each region's segment.
//!
//! What the GPU sees. Per section a **cull entry** of 36 words (`terrain_cull.wgsl` documents the layout): the origin, the LOD, and per layer
//! the first vertex, the region slot, the plane bounds of the buckets, the vertex bounds and the quads per bucket. The CPU writes it when the
//! section is uploaded (the draw table the vertex shader reads is unchanged). The **list** is the game's list of the pass, filtered on the
//! CPU to the sections that have the pass' layer and are in the arena (one byte read each): the game's decision, occlusion culling included
//! (C1), stays the game's. A **region** has a segment of the command buffer of `runs * sections` commands (a section makes at most four
//! commands in the opaque layer: runs of buckets between the back-facing ones) and a counter; the counters are zeroed with `vkCmdFillBuffer`
//! before the dispatch.
//!
//! Order. The commands of a region come out in whatever order the invocations reach the counter. That only matters for the opaque and
//! the depth-only layer, whose picture does not depend on the order (equal depths between different sections do not occur: sections are
//! disjoint boxes). The blended translucent pass, whose order is vanilla's back-to-front, is `gpuorder`'s (SOD-7: an ordered compaction)
//! or, with that off, VK10's CPU path.
//!
//! The functions here without Vulkan (the packing of the cull entry, the pass' uniform block and [`reference_section`], the shader's maths in
//! Rust, `f32` operation for operation) are unit-tested against VK10's CPU path.

use ash::vk;
use gpu_allocator::MemoryLocation;

use super::book::{LayerShape, Place, RegionKey, LAYERS};
use super::draw::DrawCmd;
use super::gpu::Buf;
use super::octree::Frustum;
use super::pass::{self, PassParams};
use super::vertex::{bucket_facing, BUCKETS};
use crate::device::Device;
use crate::error::{VkCtx, VkError};

/// Words of a section's cull entry: a header (origin x y z, lod) and [`LAYERS`] layers of [`LAYER_WORDS`].
pub const ENTRY_WORDS: usize = 4 + LAYERS * LAYER_WORDS;
pub const ENTRY_BYTES: usize = ENTRY_WORDS * 4;
pub const LAYER_WORDS: usize = 9 + BUCKETS;
/// Bytes of the pass' uniform block (`CullPass` of the shader).
pub const UNIFORM_BYTES: usize = 6 * 16 + 4 * 16;
/// Bytes between the uniform blocks of the passes of a frame (the largest `minUniformBufferOffsetAlignment` Vulkan allows).
const UNIFORM_STRIDE: u64 = 256;
/// Bytes of a command of the buffer.
const CMD_BYTES: u64 = super::draw::CMD_SIZE as u64;
/// Most commands one section makes in a layer with the seven cut-out buckets: they leave at most four runs.
pub const MAX_RUNS: u32 = 4;

/// Most commands one section makes over the buckets `buckets`: runs of drawn buckets between skipped ones, so one more than half of them.
pub fn max_runs(buckets: &std::ops::Range<usize>) -> u32 {
    (buckets.len() as u32).div_ceil(2).max(1)
}
/// The only level of detail drawn today (the section table's `lod` field is honoured by both draw paths; a coarser mesh is another upload
/// of a key with `lod > 0`, which no pass asks for yet).
pub const DRAWN_LOD: u8 = 0;
/// Passes of a frame the culling serves (the terrain's own limit).
pub const MAX_PASSES: usize = 32;
/// Invocations of a workgroup (the shader's `workgroup_size`).
pub const GROUP_SIZE: u32 = 64;

/// Blocks beyond a plane before a section counts as outside (the CPU octree's [`super::octree::MARGIN`]).
pub const CULL_MARGIN: f32 = 0.25;
/// Blocks of slack before a bucket counts as back-facing ([`super::draw::BACK_MARGIN`]).
pub const BACK_MARGIN: f32 = 0.05;
/// Around the vertex bounds (the octree's section slack).
pub const SECTION_SLACK: f32 = 0.01;
/// The shader scales a section by 1.000001 about its centre.
pub const SECTION_SCALE: f32 = 1.000001;

/// A layer of a cull entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayerEntry {
    /// The first vertex of the layer in its region's arena.
    pub first: u32,
    /// The region's slot (`Book::region_slots`).
    pub region: u32,
    pub planes: [i16; 6],
    pub bounds_min: [i16; 3],
    pub bounds_max: [i16; 3],
    pub quads: [u32; BUCKETS],
}

impl LayerEntry {
    pub fn of(shape: &LayerShape, place: Place, region_slot: u32) -> LayerEntry {
        LayerEntry { first: place.first, region: region_slot, planes: shape.planes, bounds_min: shape.bounds_min, bounds_max: shape.bounds_max, quads: shape.bucket_quads }
    }
}

fn pair(a: i16, b: i16) -> u32 {
    u32::from(a as u16) | u32::from(b as u16) << 16
}

/// The cull entry of a section: `origin` (blocks), its LOD and its layers (None: the layer draws nothing, all zero).
pub fn pack_entry(origin: [i32; 3], lod: u8, layers: [Option<&LayerEntry>; LAYERS]) -> [u32; ENTRY_WORDS] {
    let mut e = [0u32; ENTRY_WORDS];
    e[0] = origin[0] as u32;
    e[1] = origin[1] as u32;
    e[2] = origin[2] as u32;
    e[3] = u32::from(lod);
    for (l, layer) in layers.iter().enumerate() {
        let Some(c) = layer else { continue };
        let w = &mut e[4 + l * LAYER_WORDS..4 + (l + 1) * LAYER_WORDS];
        w[0] = c.first;
        w[1] = c.region;
        w[2] = pair(c.planes[0], c.planes[1]);
        w[3] = pair(c.planes[2], c.planes[3]);
        w[4] = pair(c.planes[4], c.planes[5]);
        w[5] = pair(c.bounds_min[0], c.bounds_min[1]);
        w[6] = pair(c.bounds_min[2], 0);
        w[7] = pair(c.bounds_max[0], c.bounds_max[1]);
        w[8] = pair(c.bounds_max[2], 0);
        w[9..9 + BUCKETS].copy_from_slice(&c.quads);
    }
    e
}

pub fn entry_bytes(e: &[u32; ENTRY_WORDS]) -> [u8; ENTRY_BYTES] {
    let mut b = [0u8; ENTRY_BYTES];
    for (i, w) in e.iter().enumerate() {
        b[i * 4..i * 4 + 4].copy_from_slice(&w.to_le_bytes());
    }
    b
}

/// What the compute pass reads about the pass (the `CullPass` block of the shader).
#[derive(Debug, Clone, PartialEq)]
pub struct CullPass {
    /// The frustum's six planes, inward and normalised, relative to the camera.
    pub planes: [[f32; 4]; 6],
    pub cam_floor: [i32; 3],
    pub cam_frac: [f32; 3],
    /// The eye in the camera-relative space when the back-facing test applies.
    pub eye: Option<[f32; 3]>,
    pub list_len: u32,
    /// The only LOD this pass draws (0 today).
    pub lod: u32,
    /// The most quads in a section's layer the index buffer covers.
    pub index_quads: u32,
    pub layer: u32,
    /// The buckets of the layer this pass draws (SOD-10: the cut-out ones, the solid ones, or all).
    pub buckets: std::ops::Range<usize>,
    /// GP-4 T-1: the list is a bitmap over the table slots ([`ListSrc::Mask`]), one invocation per slot up to `list_len`; set where the pass is prepared.
    pub table_scan: bool,
}

impl CullPass {
    /// The pass' block from the game's parameters. `bucket_test`: drop the back-facing buckets (the opaque layer, when the eye is known).
    pub fn new(params: &PassParams, frustum: &Frustum, bucket_test: bool, list_len: u32, index_quads: u32) -> CullPass {
        let (cam_floor, cam_frac) = pass::split_camera(params.cam);
        let eye = if bucket_test { pass::eye_position(&params.model_view).map(|e| e.map(|v| v as f32)) } else { None };
        CullPass {
            planes: frustum.planes().map(|p| p.map(|v| v as f32)),
            cam_floor,
            cam_frac,
            eye,
            list_len,
            lod: u32::from(DRAWN_LOD),
            index_quads,
            layer: params.layer as u32,
            buckets: super::draw::CUTOUT_BUCKETS,
            table_scan: false,
        }
    }

    /// The same pass over other buckets (the solid ones, or all).
    pub fn with_buckets(mut self, buckets: std::ops::Range<usize>) -> CullPass {
        self.buckets = buckets;
        self
    }

    /// The bytes of the uniform block (std140: six `vec4` planes, then the camera, the eye and the counts, each a `vec4`).
    pub fn to_bytes(&self) -> [u8; UNIFORM_BYTES] {
        let mut b = [0u8; UNIFORM_BYTES];
        let mut at = 0;
        let mut put = |w: u32| {
            b[at..at + 4].copy_from_slice(&w.to_le_bytes());
            at += 4;
        };
        for p in &self.planes {
            for v in p {
                put(v.to_bits());
            }
        }
        for v in self.cam_floor {
            put(v as u32);
        }
        // (w: the first bucket and the end of the range)
        put(self.buckets.start as u32 | (self.buckets.end as u32) << 8);
        for v in self.cam_frac {
            put(v.to_bits());
        }
        // (the w of `cam_frac` carries the list's kind: 1 = a bitmap over the table slots; the shader reads it with `bitcast<u32>`)
        put(u32::from(self.table_scan));
        let (eye, flag) = match self.eye {
            Some(e) => (e, 1.0f32),
            None => ([0.0; 3], 0.0),
        };
        for v in eye {
            put(v.to_bits());
        }
        put(flag.to_bits());
        for v in [self.list_len, self.lod, self.index_quads, self.layer] {
            put(v);
        }
        b
    }
}

fn lo16(w: u32) -> f32 {
    ((w << 16) as i32 >> 16) as f32
}

fn hi16(w: u32) -> f32 {
    (w as i32 >> 16) as f32
}

/// What the shader does for one section of the list, in Rust: `None` when it makes no command (another LOD, no quads, out of the
/// frustum, every bucket facing away), else the region slot and the commands in the order the shader writes them.
pub fn reference_section(pass: &CullPass, slot: u32, entry: &[u32; ENTRY_WORDS]) -> Option<(u32, Vec<DrawCmd>)> {
    if entry[3] != pass.lod {
        return None;
    }
    let l = 4 + pass.layer as usize * LAYER_WORDS;
    let q = &entry[l + 9..l + 9 + BUCKETS];
    let total = q[pass.buckets.clone()].iter().fold(0u32, |a, &b| a.wrapping_add(b));
    if total == 0 || total > pass.index_quads {
        return None;
    }
    let region = entry[l + 1];
    let o = [0, 1, 2].map(|a| (entry[a] as i32).wrapping_sub(pass.cam_floor[a]) as f32 - pass.cam_frac[a]);
    let (w5, w6, w7, w8) = (entry[l + 5], entry[l + 6], entry[l + 7], entry[l + 8]);
    let bmin = [lo16(w5), hi16(w5), lo16(w6)];
    let bmax = [lo16(w7), hi16(w7), lo16(w8)];
    let lo = [0, 1, 2].map(|a| o[a] + bmin[a] * (1.0 / 1024.0) - SECTION_SLACK);
    let hi = [0, 1, 2].map(|a| o[a] + bmax[a] * (1.0 / 1024.0) + SECTION_SLACK);
    if section_outside(&pass.planes, lo, hi) {
        return None;
    }
    let eye = pass.eye.map(|e| [0, 1, 2].map(|a| e[a] - o[a]));
    let mut runs: Vec<(u32, u32)> = Vec::new();
    let (mut run_start, mut run_len) = (0u32, 0u32);
    let mut at = q[..pass.buckets.start].iter().fold(0u32, |a, &b| a.wrapping_add(b));
    for b in pass.buckets.clone() {
        let c = q[b];
        if c == 0 {
            continue;
        }
        let mut drawn = true;
        // (a solid bucket shares its facing's plane bound)
        let f = bucket_facing(b);
        if let (Some(eye), true) = (eye, f < 6) {
            let a = f % 3;
            let word = entry[l + 2 + f / 2];
            let raw = if f & 1 == 1 { hi16(word) } else { lo16(word) };
            let plane = (raw * (1.0 / 1024.0) - 8.0) * SECTION_SCALE + 8.0;
            drawn = if f < 3 { eye[a] >= plane - BACK_MARGIN } else { eye[a] <= plane + BACK_MARGIN };
        }
        if drawn {
            if run_len > 0 {
                run_len += c;
            } else {
                run_start = at;
                run_len = c;
            }
        } else if run_len > 0 {
            runs.push((run_start, run_len));
            run_len = 0;
        }
        at += c;
    }
    if run_len > 0 {
        runs.push((run_start, run_len));
    }
    if runs.is_empty() {
        return None;
    }
    let first = entry[l];
    Some((region, runs.into_iter().map(|(s, n)| DrawCmd { index_count: n * 6, vertex_offset: first.wrapping_add(s.wrapping_mul(4)) as i32, first_instance: slot }).collect()))
}

/// Whether the box `lo..hi` (camera-relative) lies beyond one plane by more than [`CULL_MARGIN`]: the shader's frustum test.
pub fn section_outside(planes: &[[f32; 4]; 6], lo: [f32; 3], hi: [f32; 3]) -> bool {
    planes.iter().any(|p| {
        let far = [0, 1, 2].map(|a| if p[a] >= 0.0 { hi[a] } else { lo[a] });
        p[3] + p[0] * far[0] + p[1] * far[1] + p[2] * far[2] < -CULL_MARGIN
    })
}

/// A region's segment of the command buffer (`RegionInfo` of the shader): the first command and the room.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RegionInfo {
    pub base: u32,
    pub cap: u32,
}

/// The segments of the regions: `room[r]` commands for region slot `r`, one after the other. Returns the infos and the total.
pub fn layout_regions(room: &[u32]) -> (Vec<RegionInfo>, u32) {
    let mut total = 0u32;
    let infos = room
        .iter()
        .map(|&cap| {
            let i = RegionInfo { base: total, cap };
            total += cap;
            i
        })
        .collect();
    (infos, total)
}

/// One region's draw: its arena, the segment of commands and its counter.
#[derive(Debug, Clone, Copy)]
pub struct RegionDraw {
    pub arena: vk::Buffer,
    pub cmd_offset: u64,
    pub count_offset: u64,
    pub cap: u32,
    pub region_slot: u32,
}

/// What recording a pass' culling left for its draws.
#[derive(Debug, Clone, Default)]
pub struct PassPlan {
    pub cmds: vk::Buffer,
    pub counts: vk::Buffer,
    pub regions: Vec<RegionDraw>,
    /// Sections the compute pass was given.
    pub listed: u32,
    /// Regions whose box the CPU found outside the frustum (their draws are left out).
    pub regions_out: u32,
    /// The segment of every region slot and the region in it (what the tests read the commands back with).
    pub infos: Vec<RegionInfo>,
    pub keys: Vec<Option<RegionKey>>,
    /// Made by the ordered translucent pass (`gpuorder`): `regions` are its segments, in the order they are drawn, and a later pass of the frame with the same
    /// list and camera draws the same commands.
    pub ordered: bool,
    /// The occlusion culling's second phase, when this opaque pass has one (see `occlude`): the plan above is phase 1.
    pub occ: Option<super::occlude::OccPlan>,
    /// For an ordered plan: the number of the pass whose buffers hold the commands (a pass that shares the plan of an earlier one has another number).
    pub made_by: usize,
}

/// Where a pass' list of sections comes from.
#[derive(Debug, Clone, Copy)]
pub enum ListSrc<'a> {
    /// The game's list, copied into the pass' buffer.
    Host(&'a [u32]),
    /// GP-4 T-1: a bitmap over the table slots (bit `s` of word `s / 32`) copied into the pass' buffer; the compute pass runs one invocation per slot below
    /// `entries` and tests the bit, so no list is made. `entries` is the number of table slots the bitmap covers.
    Mask { words: &'a [u32], entries: u32 },
    /// A buffer a compute pass filled (the occlusion culling's phases): `cap` entries at most, the tail holds `0xFFFF_FFFF` (the shader skips it).
    Gpu { buffer: vk::Buffer, cap: u32 },
}

/// What [`GpuCull::prepare`] made ready for [`GpuCull::dispatch`].
#[derive(Debug, Clone, Copy)]
pub struct Prepared {
    pub cmds: vk::Buffer,
    pub counts: vk::Buffer,
    set: vk::DescriptorSet,
    uniform_at: u64,
    groups: u32,
    regions: u64,
}

/// The buffers one pass of one frame slot uses.
#[derive(Default)]
struct PassBufs {
    list: Option<Buf>,
    infos: Option<Buf>,
    counts: Option<Buf>,
    cmds: Option<Buf>,
    set: vk::DescriptorSet,
    /// The commands/counters of the last recording (tests read them back).
    last_regions: usize,
}

#[derive(Default)]
struct SlotBufs {
    uniforms: Option<Buf>,
    passes: Vec<PassBufs>,
}

/// The compute pipeline and the per-frame-slot buffers of the GPU culling.
pub struct GpuCull {
    shader: vk::ShaderModule,
    set_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    pipeline: vk::Pipeline,
    pool: vk::DescriptorPool,
    slots: Vec<SlotBufs>,
    /// Counters and commands in host-visible memory so the tests can read them (`Terrain::gpu_commands`).
    readback: bool,
}

/// Bytes a buffer of `need` bytes is made with: at least 4 KiB, and a third more than asked for so a growing list does not reallocate each frame.
pub(super) fn grown(need: u64) -> u64 {
    (need + need / 3).max(4096)
}

impl GpuCull {
    pub fn new(dev: &Device) -> Result<GpuCull, VkError> {
        let d = dev.raw();
        let words = crate::shaders::terrain_cull_spirv();
        let shader = unsafe { d.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&words), None) }.ctx("vkCreateShaderModule")?;
        let mut me = GpuCull {
            shader,
            set_layout: vk::DescriptorSetLayout::null(),
            layout: vk::PipelineLayout::null(),
            pipeline: vk::Pipeline::null(),
            pool: vk::DescriptorPool::null(),
            slots: Vec::new(),
            readback: false,
        };
        // (on an error `Drop`-less cleanup is `destroy`: the caller drops the culling with the device idle)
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
            vk::DescriptorSetLayoutBinding::default().binding(5).descriptor_type(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC).descriptor_count(1).stage_flags(vk::ShaderStageFlags::COMPUTE),
        ];
        self.set_layout = unsafe { d.create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings), None) }.ctx("vkCreateDescriptorSetLayout")?;
        let layouts = [self.set_layout];
        self.layout = unsafe { d.create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default().set_layouts(&layouts), None) }.ctx("vkCreatePipelineLayout")?;
        let stage = vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::COMPUTE).module(self.shader).name(c"cs_main");
        let info = [vk::ComputePipelineCreateInfo::default().stage(stage).layout(self.layout)];
        self.pipeline = unsafe { d.create_compute_pipelines(vk::PipelineCache::null(), &info, None) }.map_err(|(_, e)| VkError::Vk("vkCreateComputePipelines", e))?[0];
        let max_sets = (MAX_PASSES * 8) as u32;
        let sizes = [
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::STORAGE_BUFFER).descriptor_count(5 * max_sets),
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC).descriptor_count(max_sets),
        ];
        self.pool = unsafe { d.create_descriptor_pool(&vk::DescriptorPoolCreateInfo::default().max_sets(max_sets).pool_sizes(&sizes), None) }.ctx("vkCreateDescriptorPool")?;
        Ok(())
    }

    /// Counters and commands live in host-visible memory from now on (new buffers; the tests read them back).
    pub fn set_readback(&mut self, on: bool) {
        self.readback = on;
    }

    pub(super) fn ensure(slot: &mut Option<Buf>, dev: &Device, name: &str, need: u64, usage: vk::BufferUsageFlags, loc: MemoryLocation) -> Result<(), VkError> {
        if slot.as_ref().is_some_and(|b| b.size >= need) {
            return Ok(());
        }
        // (this slot's last frame is done: the old buffer can go now)
        if let Some(mut old) = slot.take() {
            old.destroy(dev);
        }
        *slot = Some(Buf::new(dev, name, grown(need), usage, loc)?);
        Ok(())
    }

    /// Records the compute pass of pass number `index` of the frame slot `slot` into `cmd` (outside any rendering scope): zeroes the
    /// counters, dispatches over `list`, and makes the commands visible to the indirect draws. Returns the buffers the draws read.
    #[allow(clippy::too_many_arguments)]
    pub fn record(
        &mut self,
        dev: &Device,
        cmd: vk::CommandBuffer,
        slot: usize,
        index: usize,
        cull_table: vk::Buffer,
        pass: &CullPass,
        list: ListSrc,
        infos: &[RegionInfo],
        total_cmds: u32,
    ) -> Result<(vk::Buffer, vk::Buffer), VkError> {
        let prepared = self.prepare(dev, slot, index, cull_table, pass, list, infos, total_cmds)?;
        self.dispatch(dev, cmd, &prepared);
        Ok((prepared.cmds, prepared.counts))
    }

    /// The first half of [`GpuCull::record`]: the buffers and the descriptor set of pass number `index` of frame slot `slot` made or grown, the host-written
    /// inputs written. Nothing is recorded, so it may run while no command buffer is open (the occlusion culling prepares its second phase with the first).
    /// `index` counts up to `2 * MAX_PASSES`.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare(
        &mut self,
        dev: &Device,
        slot: usize,
        index: usize,
        cull_table: vk::Buffer,
        pass: &CullPass,
        src: ListSrc,
        infos: &[RegionInfo],
        total_cmds: u32,
    ) -> Result<Prepared, VkError> {
        while self.slots.len() <= slot {
            self.slots.push(SlotBufs::default());
        }
        let gpu_loc = if self.readback { MemoryLocation::CpuToGpu } else { MemoryLocation::GpuOnly };
        let s = &mut self.slots[slot];
        Self::ensure(&mut s.uniforms, dev, "terrain cull uniforms", UNIFORM_STRIDE * 2 * MAX_PASSES as u64, vk::BufferUsageFlags::UNIFORM_BUFFER, MemoryLocation::CpuToGpu)?;
        while s.passes.len() <= index {
            s.passes.push(PassBufs::default());
        }
        let p = &mut s.passes[index];
        let regions = infos.len().max(1) as u64;
        match src {
            ListSrc::Host(list) => Self::ensure(&mut p.list, dev, "terrain cull list", (list.len() as u64 * 4).max(16), vk::BufferUsageFlags::STORAGE_BUFFER, MemoryLocation::CpuToGpu)?,
            ListSrc::Mask { words, .. } => Self::ensure(&mut p.list, dev, "terrain cull list", (words.len() as u64 * 4).max(16), vk::BufferUsageFlags::STORAGE_BUFFER, MemoryLocation::CpuToGpu)?,
            ListSrc::Gpu { .. } => {}
        }
        Self::ensure(&mut p.infos, dev, "terrain cull regions", regions * 16, vk::BufferUsageFlags::STORAGE_BUFFER, MemoryLocation::CpuToGpu)?;
        Self::ensure(
            &mut p.counts,
            dev,
            "terrain cull counts",
            regions * 4,
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::INDIRECT_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
            gpu_loc,
        )?;
        Self::ensure(&mut p.cmds, dev, "terrain cull commands", (u64::from(total_cmds) * CMD_BYTES).max(16), vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::INDIRECT_BUFFER, gpu_loc)?;
        p.last_regions = infos.len();
        // the host-written inputs
        let (list_buffer, list_len) = match src {
            ListSrc::Host(list) => {
                if let Some(m) = p.list.as_mut().and_then(Buf::mapped) {
                    for (i, v) in list.iter().enumerate() {
                        m[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
                    }
                }
                (p.list.as_ref().map_or(vk::Buffer::null(), |b| b.buffer), list.len() as u32)
            }
            ListSrc::Mask { words, entries } => {
                if let Some(m) = p.list.as_mut().and_then(Buf::mapped) {
                    for (i, v) in words.iter().enumerate() {
                        m[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
                    }
                }
                (p.list.as_ref().map_or(vk::Buffer::null(), |b| b.buffer), entries)
            }
            ListSrc::Gpu { buffer, cap } => (buffer, cap),
        };
        if let Some(m) = p.infos.as_mut().and_then(Buf::mapped) {
            for (i, r) in infos.iter().enumerate() {
                m[i * 16..i * 16 + 4].copy_from_slice(&r.base.to_le_bytes());
                m[i * 16 + 4..i * 16 + 8].copy_from_slice(&r.cap.to_le_bytes());
            }
        }
        let uniform_at = index as u64 * UNIFORM_STRIDE;
        let mut pass = pass.clone();
        pass.list_len = list_len;
        pass.table_scan = matches!(src, ListSrc::Mask { .. });
        if let Some(m) = s.uniforms.as_mut().and_then(Buf::mapped) {
            let at = uniform_at as usize;
            m[at..at + UNIFORM_BYTES].copy_from_slice(&pass.to_bytes());
        }
        if let Some(b) = s.uniforms.as_ref() {
            b.flush(dev);
        }
        let p = &mut s.passes[index];
        for b in [p.list.as_ref(), p.infos.as_ref()].into_iter().flatten() {
            b.flush(dev);
        }
        // the descriptor set
        if p.set == vk::DescriptorSet::null() {
            let layouts = [self.set_layout];
            let sets = unsafe { dev.raw().allocate_descriptor_sets(&vk::DescriptorSetAllocateInfo::default().descriptor_pool(self.pool).set_layouts(&layouts)) }.ctx("vkAllocateDescriptorSets")?;
            p.set = sets[0];
        }
        let handles = [
            cull_table,
            list_buffer,
            p.infos.as_ref().map_or(vk::Buffer::null(), |b| b.buffer),
            p.counts.as_ref().map_or(vk::Buffer::null(), |b| b.buffer),
            p.cmds.as_ref().map_or(vk::Buffer::null(), |b| b.buffer),
            s.uniforms.as_ref().map_or(vk::Buffer::null(), |b| b.buffer),
        ];
        // (written every time: a buffer that was destroyed and made again can get the handle the old one had, so comparing handles would miss it)
        {
            let info = |b: vk::Buffer| [vk::DescriptorBufferInfo::default().buffer(b).range(vk::WHOLE_SIZE)];
            let infos_w: Vec<[vk::DescriptorBufferInfo; 1]> = handles[..5].iter().map(|&b| info(b)).collect();
            let uniform_info = [vk::DescriptorBufferInfo::default().buffer(handles[5]).range(UNIFORM_BYTES as u64)];
            let mut writes = Vec::with_capacity(6);
            for (i, w) in infos_w.iter().enumerate() {
                writes.push(vk::WriteDescriptorSet::default().dst_set(p.set).dst_binding(i as u32).descriptor_type(vk::DescriptorType::STORAGE_BUFFER).buffer_info(w));
            }
            writes.push(vk::WriteDescriptorSet::default().dst_set(p.set).dst_binding(5).descriptor_type(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC).buffer_info(&uniform_info));
            unsafe { dev.raw().update_descriptor_sets(&writes, &[]) };
        }
        Ok(Prepared { cmds: handles[4], counts: handles[3], set: p.set, uniform_at, groups: list_len.div_ceil(GROUP_SIZE).max(1), regions })
    }

    /// The second half of [`GpuCull::record`]: zeroes the counters, dispatches, and makes the commands visible to the indirect draws (outside a rendering scope).
    /// The barrier before also waits for compute writes (the occlusion culling's list is made by an earlier dispatch).
    pub fn dispatch(&self, dev: &Device, cmd: vk::CommandBuffer, p: &Prepared) {
        let d = dev.raw();
        unsafe {
            d.cmd_fill_buffer(cmd, p.counts, 0, p.regions * 4, 0);
            let before = vk::MemoryBarrier::default()
                .src_access_mask(vk::AccessFlags::TRANSFER_WRITE | vk::AccessFlags::HOST_WRITE | vk::AccessFlags::SHADER_WRITE)
                .dst_access_mask(vk::AccessFlags::SHADER_READ | vk::AccessFlags::SHADER_WRITE);
            d.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TRANSFER | vk::PipelineStageFlags::HOST | vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::DependencyFlags::empty(),
                &[before],
                &[],
                &[],
            );
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, self.pipeline);
            d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::COMPUTE, self.layout, 0, &[p.set], &[p.uniform_at as u32]);
            d.cmd_dispatch(cmd, p.groups, 1, 1);
            let after = vk::MemoryBarrier::default().src_access_mask(vk::AccessFlags::SHADER_WRITE).dst_access_mask(vk::AccessFlags::INDIRECT_COMMAND_READ);
            d.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::COMPUTE_SHADER, vk::PipelineStageFlags::DRAW_INDIRECT, vk::DependencyFlags::empty(), &[after], &[], &[]);
        }
    }

    /// The commands the pass `index` of frame slot `slot` made (only with [`GpuCull::set_readback`], once the frame is done): per region slot,
    /// the commands in the buffer's order.
    pub fn read_back(&mut self, slot: usize, index: usize, infos: &[RegionInfo]) -> Vec<Vec<DrawCmd>> {
        let Some(p) = self.slots.get_mut(slot).and_then(|s| s.passes.get_mut(index)) else { return Vec::new() };
        let counts: Vec<u32> = match p.counts.as_mut().and_then(Buf::mapped) {
            Some(m) => (0..p.last_regions.min(infos.len())).map(|i| u32::from_le_bytes(m[i * 4..i * 4 + 4].try_into().unwrap_or_default())).collect(),
            None => return Vec::new(),
        };
        let Some(m) = p.cmds.as_mut().and_then(Buf::mapped) else { return Vec::new() };
        let word = |m: &[u8], i: usize| u32::from_le_bytes(m[i * 4..i * 4 + 4].try_into().unwrap_or_default());
        counts
            .iter()
            .zip(infos)
            .map(|(&n, info)| {
                (0..n.min(info.cap))
                    .map(|c| {
                        let w = (info.base + c) as usize * 5;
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
                for b in [p.list.as_mut(), p.infos.as_mut(), p.counts.as_mut(), p.cmds.as_mut()].into_iter().flatten() {
                    b.destroy(dev);
                }
            }
        }
        self.slots.clear();
        unsafe {
            if self.pool != vk::DescriptorPool::null() {
                d.destroy_descriptor_pool(self.pool, None);
            }
            if self.pipeline != vk::Pipeline::null() {
                d.destroy_pipeline(self.pipeline, None);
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
        self.pipeline = vk::Pipeline::null();
        self.layout = vk::PipelineLayout::null();
        self.set_layout = vk::DescriptorSetLayout::null();
        self.shader = vk::ShaderModule::null();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terrain::draw::{section_commands, section_eye};
    use crate::terrain::octree::brute_force_visible;

    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }

        fn f(&mut self, lo: f64, hi: f64) -> f64 {
            lo + (hi - lo) * ((self.next() >> 11) as f64 / (1u64 << 53) as f64)
        }

        fn i(&mut self, lo: i64, hi: i64) -> i64 {
            lo + (self.next() % (hi - lo + 1) as u64) as i64
        }
    }

    fn proj(fov: f32, aspect: f32, n: f32, f: f32) -> [f32; 16] {
        let t = 1.0 / (fov.to_radians() / 2.0).tan();
        let mut m = [0f32; 16];
        m[0] = t / aspect;
        m[5] = t;
        m[10] = (f + n) / (n - f);
        m[11] = -1.0;
        m[14] = 2.0 * f * n / (n - f);
        m
    }

    fn look(yaw: f32, pitch: f32) -> [f32; 16] {
        let (sy, cy) = yaw.sin_cos();
        let (sp, cp) = pitch.sin_cos();
        let rx = [[1.0, 0.0, 0.0], [0.0, cp, -sp], [0.0, sp, cp]];
        let ry = [[cy, 0.0, sy], [0.0, 1.0, 0.0], [-sy, 0.0, cy]];
        let mut out = [0f32; 16];
        for r in 0..3 {
            for c in 0..3 {
                out[c * 4 + r] = (0..3).map(|k| rx[r][k] * ry[k][c]).sum();
            }
        }
        out[15] = 1.0;
        out
    }

    fn params(layer: usize, cam: (f64, f64, f64), mv: [f32; 16]) -> PassParams {
        PassParams {
            layer,
            depth_only: false,
            cam,
            proj: proj(70.0, 16.0 / 9.0, 0.05, 256.0),
            model_view: mv,
            fog: pass::Fog { mode: pass::FogMode::Off, start: 0.0, end: 0.0, density: 0.0, color: [0.0; 3], radial: false },
            alpha_ref: 0.1,
            lightmap: [0; 256],
        }
    }

    fn random_shape(rng: &mut Rng, with_planes: bool) -> LayerShape {
        let mut s = LayerShape::default();
        for b in 0..BUCKETS {
            s.bucket_quads[b] = if rng.i(0, 2) == 0 { 0 } else { rng.i(1, 40) as u32 };
        }
        if s.quads() == 0 {
            s.bucket_quads[crate::terrain::vertex::UNDEFINED_BUCKET] = 3;
        }
        for p in &mut s.planes {
            *p = if with_planes { rng.i(0, 16 * 1024) as i16 } else { 0 };
        }
        // bounds inside the section, sometimes a little outside
        for a in 0..3 {
            let lo = rng.i(-1500, 12_000) as i16;
            let hi = lo + rng.i(500, 6000) as i16;
            s.bounds_min[a] = lo;
            s.bounds_max[a] = hi;
        }
        s
    }

    #[test]
    fn a_cull_entry_packs_the_shaders_layout() {
        let l = LayerEntry { first: 77, region: 5, planes: [-1, 2, 3, -4, 5, 16_384], bounds_min: [-2000, 3, -5], bounds_max: [16_000, 32_767, -32_768], quads: [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13] };
        let e = pack_entry([-32, 48, 1_000_000], 2, [Some(&l), None]);
        assert_eq!(e.len(), 4 + 2 * LAYER_WORDS);
        assert_eq!(LAYER_WORDS, 22);
        assert_eq!(e[..4], [(-32i32) as u32, 48, 1_000_000, 2]);
        // layer 0 at word 4: first, region, the planes as i16 pairs, bounds, quads at +9
        assert_eq!(e[4], 77);
        assert_eq!(e[5], 5);
        assert_eq!((lo16(e[6]), hi16(e[6]), lo16(e[7]), hi16(e[7]), lo16(e[8]), hi16(e[8])), (-1.0, 2.0, 3.0, -4.0, 5.0, 16_384.0));
        assert_eq!((lo16(e[9]), hi16(e[9]), lo16(e[10])), (-2000.0, 3.0, -5.0));
        assert_eq!((lo16(e[11]), hi16(e[11]), lo16(e[12])), (16_000.0, 32_767.0, -32_768.0));
        assert_eq!(e[13..26], [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13]);
        // layer 1 absent: zeros
        assert!(e[26..].iter().all(|&w| w == 0));
        let bytes = entry_bytes(&e);
        assert_eq!(bytes.len(), ENTRY_BYTES);
        assert_eq!(u32::from_le_bytes(bytes[12..16].try_into().unwrap()), 2);
    }

    #[test]
    fn the_uniform_block_is_the_shaders_std140_layout() {
        let mut planes = [[0.0f32; 4]; 6];
        for (i, p) in planes.iter_mut().enumerate() {
            *p = [i as f32, 1.0 + i as f32, 2.0, 3.5];
        }
        let c = CullPass { planes, cam_floor: [-3, 4, 5], cam_frac: [0.25, 0.5, 0.75], eye: Some([1.0, 2.0, 3.0]), list_len: 9, lod: 0, index_quads: 100, layer: 1, buckets: 7..13, table_scan: true };
        let b = c.to_bytes();
        let w = |i: usize| u32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap());
        assert_eq!(b.len(), 160);
        assert_eq!(f32::from_bits(w(4 * 2 + 1)), 3.0, "plane 2, y");
        assert_eq!(f32::from_bits(w(23)), 3.5);
        // (the w of `cam_frac`, word 31, says the list is a bitmap over the table slots)
        assert_eq!(w(31), 1);
        assert_eq!((w(24) as i32, w(25), w(26), w(27)), (-3, 4, 5, 7 | 13 << 8), "the camera, then the bucket range in w");
        assert_eq!(f32::from_bits(w(29)), 0.5);
        assert_eq!((f32::from_bits(w(32)), f32::from_bits(w(34)), f32::from_bits(w(35))), (1.0, 3.0, 1.0), "the eye, then w = 1 for the back-facing test");
        assert_eq!((w(36), w(37), w(38), w(39)), (9, 0, 100, 1));
        let off = CullPass { eye: None, ..c };
        assert_eq!(f32::from_bits(off.to_bytes()[35 * 4..35 * 4 + 4].try_into().map(u32::from_le_bytes).unwrap()), 0.0);
    }

    #[test]
    fn regions_get_consecutive_segments() {
        let (infos, total) = layout_regions(&[8, 0, 4]);
        assert_eq!(infos, vec![RegionInfo { base: 0, cap: 8 }, RegionInfo { base: 8, cap: 0 }, RegionInfo { base: 8, cap: 4 }]);
        assert_eq!(total, 12);
        assert_eq!(layout_regions(&[]), (vec![], 0));
    }

    /// Many random sections and cameras: the shader's maths in `f32` makes the commands VK10's CPU path makes (the octree's frustum test
    /// and `section_commands`), except for boxes within a hair of the margins, where the two are free to differ.
    #[test]
    fn the_reference_makes_the_cpu_paths_commands() {
        let mut rng = Rng(0xC0FF_EE11_5EED_0042);
        let (mut drawn, mut culled, mut skipped_runs, mut checked) = (0u32, 0u32, 0u32, 0u32);
        for pose in 0..40 {
            let cam = (rng.f(-200.0, 200.0), rng.f(-10.0, 120.0), rng.f(-200.0, 200.0));
            let mv = look(rng.f(-3.2, 3.2) as f32, rng.f(-1.3, 1.3) as f32);
            let p = params(0, cam, mv);
            let frustum = Frustum::new(&p.proj, &p.model_view);
            // (cut-out, solid and all buckets in turn)
            let buckets = [crate::terrain::draw::CUTOUT_BUCKETS, crate::terrain::draw::SOLID_BUCKETS, crate::terrain::draw::ALL_BUCKETS][pose % 3].clone();
            let cp = CullPass::new(&p, &frustum, true, 0, 1 << 20).with_buckets(buckets.clone());
            let eye = pass::eye_position(&mv).expect("a rotation has an eye");
            for _ in 0..400 {
                let key = (rng.i(-14, 14) as i32, rng.i(0, 7) as i32, rng.i(-14, 14) as i32);
                let shape = random_shape(&mut rng, true);
                let place = Place { first: rng.i(0, 5000) as u32 * 4, count: shape.quads() * 4 };
                let slot = rng.i(0, 9000) as u32;
                let entry = pack_entry([key.0 * 16, key.1 * 16, key.2 * 16], 0, [Some(&LayerEntry::of(&shape, place, 3)), None]);
                let got = reference_section(&cp, slot, &entry);
                // the CPU path: octree box test (f64), then the commands
                let visible = brute_force_visible(&frustum, cam, key, &shape);
                let origin_rel = [f64::from(key.0 * 16) - cam.0, f64::from(key.1 * 16) - cam.1, f64::from(key.2 * 16) - cam.2];
                let eye_local = section_eye(eye, origin_rel);
                // a decision within a hair of a threshold may go either way in f32
                let near_edge = {
                    let lo = [0, 1, 2].map(|a| origin_rel[a] + f64::from(shape.bounds_min[a]) / 1024.0 - 0.01);
                    let hi = [0, 1, 2].map(|a| origin_rel[a] + f64::from(shape.bounds_max[a]) / 1024.0 + 0.01);
                    let out = |d: f64| frustum.classify(lo.map(|v| v - d), hi.map(|v| v + d)) == crate::terrain::octree::Class::Out;
                    let edge_f = out(0.002) != out(-0.002);
                    let edge_b = (0..6).any(|b| {
                        let plane = (f64::from(shape.planes[b]) / 1024.0 - 8.0) * 1.000001 + 8.0;
                        let m = if b < 3 { eye_local[b % 3] - (plane - 0.05) } else { (plane + 0.05) - eye_local[b % 3] };
                        (shape.bucket_quads[crate::terrain::vertex::bucket_of(b, false)] > 0 || shape.bucket_quads[crate::terrain::vertex::bucket_of(b, true)] > 0) && m.abs() < 0.002
                    });
                    edge_f || edge_b
                };
                if near_edge {
                    continue;
                }
                checked += 1;
                let mut want = Vec::new();
                if visible {
                    section_commands(&LayerShape { ..shape }, place.first, slot, Some(eye_local), buckets.clone(), &mut |c| want.push(c));
                }
                match got {
                    Some((region, cmds)) => {
                        assert_eq!(region, 3);
                        assert_eq!(cmds, want, "pose {pose}, section {key:?}");
                        drawn += 1;
                        skipped_runs += u32::from(cmds.len() > 1);
                    }
                    None => {
                        assert!(want.is_empty(), "pose {pose}, section {key:?}: the CPU path draws {want:?}");
                        culled += 1;
                    }
                }
            }
        }
        assert!(checked > 5000 && drawn > 500 && culled > 500 && skipped_runs > 20, "{checked} checked, {drawn} drawn, {culled} culled, {skipped_runs} split");
    }

    #[test]
    fn the_translucent_layer_is_one_command_and_never_skipped_for_facing_away() {
        let mut rng = Rng(7);
        let cam = (8.0, 8.0, -30.0);
        let p = params(1, cam, look(std::f32::consts::PI, 0.0));
        let frustum = Frustum::new(&p.proj, &p.model_view);
        let cp = CullPass::new(&p, &frustum, false, 0, 1 << 20);
        assert_eq!(cp.eye, None);
        let mut shape = random_shape(&mut rng, true);
        // (the translucent layer is not bucketed: all its quads are in the last cut-out bucket)
        let all = shape.quads();
        shape.bucket_quads = crate::terrain::vertex::cutout_buckets([0, 0, 0, 0, 0, 0, all]);
        let l = LayerEntry::of(&shape, Place { first: 40, count: shape.quads() * 4 }, 1);
        let e = pack_entry([0, 0, 0], 0, [None, Some(&l)]);
        let (region, cmds) = reference_section(&cp, 9, &e).expect("in front of the camera");
        assert_eq!((region, cmds.len()), (1, 1));
        assert_eq!(cmds[0], DrawCmd { index_count: shape.quads() * 6, vertex_offset: 40, first_instance: 9 });
    }

    #[test]
    fn another_lod_a_missing_layer_or_too_many_quads_make_nothing() {
        let p = params(0, (8.0, 8.0, 30.0), look(0.0, 0.0));
        let frustum = Frustum::new(&p.proj, &p.model_view);
        let cp = CullPass::new(&p, &frustum, true, 0, 1000);
        let mut shape = LayerShape::default();
        shape.bucket_quads[crate::terrain::vertex::UNDEFINED_BUCKET] = 4;
        shape.bounds_max = [8000; 3];
        let l = LayerEntry::of(&shape, Place { first: 0, count: 16 }, 0);
        let ok = pack_entry([0, 0, 0], 0, [Some(&l), None]);
        assert!(reference_section(&cp, 0, &ok).is_some());
        assert!(reference_section(&cp, 0, &pack_entry([0, 0, 0], 1, [Some(&l), None])).is_none(), "LOD 1 is not this pass'");
        assert!(reference_section(&cp, 0, &pack_entry([0, 0, 0], 0, [None, Some(&l)])).is_none(), "layer 0 is absent");
        let big = CullPass { index_quads: 3, ..cp.clone() };
        assert!(reference_section(&big, 0, &ok).is_none(), "more quads than the index buffer covers");
        assert!(reference_section(&CullPass { lod: 1, ..cp }, 0, &pack_entry([0, 0, 0], 1, [Some(&l), None])).is_some(), "the pass' LOD is the one drawn");
    }

    #[test]
    fn a_section_beyond_the_margin_is_out_and_inside_it_is_in() {
        // the left plane of a camera looking down -z: x >= z * tan(fov/2)*aspect...; use a plain plane x >= 0 (n = +x, d = 0)
        let mut planes = [[0.0f32, 0.0, 0.0, 1.0]; 6];
        planes[0] = [1.0, 0.0, 0.0, 0.0];
        assert!(section_outside(&planes, [-5.0, 0.0, 0.0], [-0.26, 1.0, 1.0]));
        assert!(!section_outside(&planes, [-5.0, 0.0, 0.0], [-0.24, 1.0, 1.0]), "within the quarter block margin");
        assert!(!section_outside(&planes, [-5.0, 0.0, 0.0], [3.0, 1.0, 1.0]));
        // a negative normal tests the low corner
        planes[0] = [-1.0, 0.0, 0.0, 10.0];
        assert!(section_outside(&planes, [10.3, 0.0, 0.0], [20.0, 1.0, 1.0]));
        assert!(!section_outside(&planes, [10.2, 0.0, 0.0], [20.0, 1.0, 1.0]));
    }

    #[test]
    fn a_section_makes_at_most_four_commands() {
        // random eyes and planes skip some buckets and not others; the runs stay four at most
        let shape = LayerShape { bucket_quads: crate::terrain::vertex::cutout_buckets([1; 7]), bounds_max: [16_000; 3], ..LayerShape::default() };
        let mut best = 0;
        let mut rng = Rng(3);
        let p = params(0, (0.0, 0.0, 0.0), look(0.0, 0.0));
        let frustum = Frustum::new(&p.proj, &p.model_view);
        for _ in 0..2000 {
            let mut cp = CullPass::new(&p, &frustum, true, 0, 1 << 20);
            // (the section is at z -64: the eye's z is in the section's frame -20..40 like the other axes)
            cp.eye = Some([rng.f(-20.0, 40.0) as f32, rng.f(-20.0, 40.0) as f32, rng.f(-84.0, -24.0) as f32]);
            cp.planes = [[0.0, 0.0, 0.0, 1.0]; 6];
            let mut s = shape;
            for pl in &mut s.planes {
                *pl = rng.i(0, 20_000) as i16;
            }
            let e = pack_entry([0, 0, -64], 0, [Some(&LayerEntry::of(&s, Place { first: 0, count: 28 }, 0)), None]);
            if let Some((_, cmds)) = reference_section(&cp, 0, &e) {
                best = best.max(cmds.len());
                assert!(cmds.len() <= MAX_RUNS as usize, "{cmds:?}");
                // the commands never overlap and stay inside the section's quads
                let mut end = 0;
                for c in &cmds {
                    assert!(c.vertex_offset as u32 >= end && c.vertex_offset as u32 + c.quads() * 4 <= 28);
                    end = c.vertex_offset as u32 + c.quads() * 4;
                }
            }
        }
        assert!(best >= 3, "the random eyes reached {best} commands");
    }

    #[test]
    fn a_section_makes_at_most_max_runs_commands_over_any_range_of_buckets() {
        assert_eq!((max_runs(&(0..7)), max_runs(&(7..13)), max_runs(&(0..13))), (4, 3, 7));
        let shape = LayerShape { bucket_quads: [1; BUCKETS], bounds_max: [16_000; 3], ..LayerShape::default() };
        let mut rng = Rng(11);
        let p = params(0, (0.0, 0.0, 0.0), look(0.0, 0.0));
        let frustum = Frustum::new(&p.proj, &p.model_view);
        for range in [0..7, 7..13, 0..13] {
            let mut best = 0;
            for _ in 0..3000 {
                let mut cp = CullPass::new(&p, &frustum, true, 0, 1 << 20).with_buckets(range.clone());
                // (the section is at z -64: the eye's z is in the section's frame -20..40 like the other axes)
                cp.eye = Some([rng.f(-20.0, 40.0) as f32, rng.f(-20.0, 40.0) as f32, rng.f(-84.0, -24.0) as f32]);
                cp.planes = [[0.0, 0.0, 0.0, 1.0]; 6];
                let mut s = shape;
                for pl in &mut s.planes {
                    *pl = rng.i(0, 20_000) as i16;
                }
                let e = pack_entry([0, 0, -64], 0, [Some(&LayerEntry::of(&s, Place { first: 0, count: 52 }, 0)), None]);
                if let Some((_, cmds)) = reference_section(&cp, 0, &e) {
                    best = best.max(cmds.len());
                    assert!(cmds.len() <= max_runs(&range) as usize, "{range:?}: {cmds:?}");
                    // the commands stay inside the buckets of the range
                    let (first, last) = (range.start as u32 * 4, range.end as u32 * 4);
                    assert!(cmds.iter().all(|c| c.vertex_offset as u32 >= first && c.vertex_offset as u32 + c.quads() * 4 <= last), "{range:?}: {cmds:?}");
                }
            }
            assert!(best + 1 >= max_runs(&range) as usize, "{range:?}: the random eyes reached {best} commands");
        }
    }
}
