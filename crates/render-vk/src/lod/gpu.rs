//! LOD slice L4: the Vulkan objects of the GPU-driven pass (the three compute pipelines of `shaders/lod_cull.wgsl`, the section table and the per-pass
//! buffers). The logic that decides what goes in the table is `Inner` in `mod.rs`; the maths is `cull.rs`.
//!
//! A pass is recorded into the frame's upload command buffer (outside any rendering scope). Everything a frame in flight reads is changed only by
//! commands of the frame that follows it in the queue, behind a barrier: the table by a staged copy, the per-pass buffers by the fill and the dispatches.

use std::sync::Arc;

use ash::vk;
use gpu_allocator::MemoryLocation;

use super::cull::{self, CullPass, CTL_CAND_BOXES, CTL_STATS, CTL_WORDS, CULL_UNIFORM_BYTES, CULL_UNIFORM_STRIDE, ENTRY_BYTES, MAX_COMMANDS, MAX_SECTIONS, NODE_CAP};
use std::collections::HashMap;
use crate::device::Device;
use crate::error::{VkCtx, VkError};
use crate::particles::tex::HostBuffer;
use crate::terrain::gpu::Buf;

/// Frame slots (each has a set of buffers per layer).
pub const SLOTS: usize = 4;

/// LOD-G1: what the second phase of the opaque pass of a frame slot needs besides the first phase's buffers (the sets also hold the shared flags and boxes).
#[derive(Clone, Copy)]
struct HizRes {
    ctl2: vk::Buffer,
    cmds2: vk::Buffer,
    cand_vis: vk::Buffer,
    set2: vk::DescriptorSet,
}

/// What a pass counted: `(sections tested, drawn, quads drawn, quads of the drawn sections before the face culling, occlusion candidates, candidates drawn)`.
pub type PassStats = (u32, u32, u32, u32, u32, u32);

/// The buffers of one pass of one frame slot.
struct PassRes {
    binof: Buf,
    ctl: Buf,
    cmds: Buf,
    set: vk::DescriptorSet,
    /// The pass' stats (tested, visible, quads drawn, quads before the face culling), copied after the dispatches.
    stats: HostBuffer,
    /// The whole control buffer and the command buffer (tests only, [`Gpu::set_readback`]).
    full: Option<HostBuffer>,
    /// The opaque layer's second phase (LOD-G1); None on the water's passes.
    hiz: Option<HizRes>,
    /// The last `record` was a two-phase pass (the stats hold the second phase's words) and the groups its dispatches use.
    hiz_used: bool,
    groups: u32,
}

pub struct Gpu {
    device: Arc<Device>,
    shader: vk::ShaderModule,
    set_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    pool: vk::DescriptorPool,
    pipelines: [vk::Pipeline; 3],
    /// The section table (device memory); the graphics set reads it too.
    pub table: Buf,
    /// The ready-node hash (device memory), copied from its staging area like the table.
    nodes: Buf,
    node_staging: HostBuffer,
    staging: HostBuffer,
    uniform: HostBuffer,
    passes: Vec<PassRes>,
    full_readback: bool,
    /// LOD-G1: the flags of the slots that were seen (shared by all passes; the device runs the frames in order), buffers of the second phase, the box raster.
    seen: vk::Buffer,
    seen_ready: bool,
    extra: Vec<Buf>,
    box_shader: vk::ShaderModule,
    box_pipes: HashMap<(i32, u32), vk::Pipeline>,
    hiz_ok: bool,
}

/// The SPIR-V of `shaders/lod_cull.wgsl` (entry points `cs_cull`, `cs_scan`, `cs_scatter`).
pub fn cull_spirv() -> Vec<u32> {
    include_bytes!(concat!(env!("OUT_DIR"), "/lod_cull.spv")).as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect()
}

/// The SPIR-V of `shaders/lod_hiz.wgsl` (entry points `vs_box`, `fs_box`).
pub fn hiz_spirv() -> Vec<u32> {
    include_bytes!(concat!(env!("OUT_DIR"), "/lod_hiz.spv")).as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect()
}

fn mem_barrier(src: vk::AccessFlags, dst: vk::AccessFlags) -> vk::MemoryBarrier<'static> {
    vk::MemoryBarrier::default().src_access_mask(src).dst_access_mask(dst)
}

impl Gpu {
    pub fn new(device: &Arc<Device>) -> Result<Gpu, VkError> {
        let d = device.raw();
        let spirv = cull_spirv();
        let shader = unsafe { d.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&spirv), None) }.ctx("vkCreateShaderModule")?;
        let table = match Buf::new(
            device,
            "lod section table",
            (MAX_SECTIONS * ENTRY_BYTES) as u64,
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
            MemoryLocation::GpuOnly,
        ) {
            Ok(t) => t,
            Err(e) => {
                unsafe { d.destroy_shader_module(shader, None) };
                return Err(e);
            }
        };
        let nodes = match Buf::new(device, "lod ready nodes", (NODE_CAP * 12) as u64, vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST, MemoryLocation::GpuOnly) {
            Ok(t) => t,
            Err(e) => {
                let mut t = table;
                t.destroy(device);
                unsafe { d.destroy_shader_module(shader, None) };
                return Err(e);
            }
        };
        let mut me = Gpu {
            device: device.clone(),
            shader,
            set_layout: vk::DescriptorSetLayout::null(),
            layout: vk::PipelineLayout::null(),
            pool: vk::DescriptorPool::null(),
            pipelines: [vk::Pipeline::null(); 3],
            table,
            nodes,
            node_staging: HostBuffer::new(device, (SLOTS * NODE_CAP * 12) as u64, vk::BufferUsageFlags::TRANSFER_SRC, MemoryLocation::CpuToGpu, "lod node staging")?,
            staging: HostBuffer::new(device, (SLOTS * MAX_SECTIONS * ENTRY_BYTES) as u64, vk::BufferUsageFlags::TRANSFER_SRC, MemoryLocation::CpuToGpu, "lod table staging")?,
            uniform: HostBuffer::new(device, CULL_UNIFORM_STRIDE * (SLOTS * 4) as u64, vk::BufferUsageFlags::UNIFORM_BUFFER, MemoryLocation::CpuToGpu, "lod cull uniforms")?,
            passes: Vec::new(),
            full_readback: false,
            seen: vk::Buffer::null(),
            seen_ready: false,
            extra: Vec::new(),
            box_shader: vk::ShaderModule::null(),
            box_pipes: HashMap::new(),
            hiz_ok: device.has_fragment_stores(),
        };
        if let Err(e) = me.init() {
            me.destroy();
            return Err(e);
        }
        Ok(me)
    }

    /// A device buffer the pass owns (freed with it); returns the handle.
    fn extra_buf(&mut self, name: &str, size: u64, usage: vk::BufferUsageFlags) -> Result<vk::Buffer, VkError> {
        let b = Buf::new(&self.device, name, size, usage, MemoryLocation::GpuOnly)?;
        let h = b.buffer;
        self.extra.push(b);
        Ok(h)
    }

    fn init(&mut self) -> Result<(), VkError> {
        let d = self.device.raw().clone();
        let st = |f: vk::ShaderStageFlags| vk::ShaderStageFlags::COMPUTE | f;
        let storage = |binding: u32, f: vk::ShaderStageFlags| {
            vk::DescriptorSetLayoutBinding::default().binding(binding).descriptor_type(vk::DescriptorType::STORAGE_BUFFER).descriptor_count(1).stage_flags(st(f))
        };
        let none = vk::ShaderStageFlags::empty();
        let bindings = [
            storage(0, none),
            storage(1, none),
            storage(2, none),
            storage(3, none),
            storage(5, none),
            storage(6, vk::ShaderStageFlags::FRAGMENT),
            storage(7, vk::ShaderStageFlags::FRAGMENT),
            storage(8, vk::ShaderStageFlags::VERTEX),
            storage(9, vk::ShaderStageFlags::VERTEX),
            vk::DescriptorSetLayoutBinding::default().binding(4).descriptor_type(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC).descriptor_count(1).stage_flags(st(vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT)),
        ];
        self.set_layout = unsafe { d.create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings), None) }.ctx("vkCreateDescriptorSetLayout")?;
        let layouts = [self.set_layout];
        self.layout = unsafe { d.create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default().set_layouts(&layouts), None) }.ctx("vkCreatePipelineLayout")?;
        for (i, name) in [c"cs_cull", cull::scan_entry().0, c"cs_scatter"].into_iter().enumerate() {
            let stage = vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::COMPUTE).module(self.shader).name(name);
            let info = [vk::ComputePipelineCreateInfo::default().stage(stage).layout(self.layout)];
            self.pipelines[i] = unsafe { d.create_compute_pipelines(self.device.pipeline_cache(), &info, None) }.map_err(|(_, e)| VkError::Vk("vkCreateComputePipelines", e))?[0];
        }
        let n = (SLOTS * 2) as u32;
        // (a second set for each opaque pass: LOD-G1's second phase)
        let sets = n + SLOTS as u32;
        let sizes = [
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::STORAGE_BUFFER).descriptor_count(9 * sets),
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC).descriptor_count(sets),
        ];
        self.pool = unsafe { d.create_descriptor_pool(&vk::DescriptorPoolCreateInfo::default().max_sets(sets).pool_sizes(&sizes), None) }.ctx("vkCreateDescriptorPool")?;
        let usage = vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_SRC | vk::BufferUsageFlags::TRANSFER_DST | vk::BufferUsageFlags::INDIRECT_BUFFER;
        let storage_only = vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST;
        self.seen = self.extra_buf("lod seen flags", (MAX_SECTIONS * 4) as u64, storage_only)?;
        // the flags, candidates and boxes the water's sets point at (they are never written there)
        let mut shared = [(vk::Buffer::null(), vk::Buffer::null(), vk::Buffer::null()); SLOTS];
        for index in 0..n as usize {
            let layer = index % 2;
            let binof = Buf::new(&self.device, "lod slot keys", (MAX_SECTIONS * 4) as u64, usage, MemoryLocation::GpuOnly)?;
            let ctl = Buf::new(&self.device, "lod control", (CTL_WORDS * 4) as u64, usage, MemoryLocation::GpuOnly);
            let ctl = match ctl {
                Ok(c) => c,
                Err(e) => {
                    let mut b = binof;
                    b.destroy(&self.device);
                    return Err(e);
                }
            };
            let cmds = Buf::new(&self.device, "lod commands", MAX_COMMANDS as u64 * cull::CMD_BYTES, usage, MemoryLocation::GpuOnly);
            let cmds = match cmds {
                Ok(c) => c,
                Err(e) => {
                    let (mut a, mut b) = (binof, ctl);
                    a.destroy(&self.device);
                    b.destroy(&self.device);
                    return Err(e);
                }
            };
            let set = unsafe { d.allocate_descriptor_sets(&vk::DescriptorSetAllocateInfo::default().descriptor_pool(self.pool).set_layouts(&layouts)) }.ctx("vkAllocateDescriptorSets")?[0];
            let slot = index / 2;
            let mut hiz = None;
            if layer == 0 {
                let cand_vis = self.extra_buf("lod candidates seen", (MAX_SECTIONS * 4) as u64, storage_only)?;
                let boxes_b = self.extra_buf("lod candidate boxes", (MAX_SECTIONS * 32) as u64, storage_only)?;
                let boxes_a = self.extra_buf("lod retest boxes", (MAX_SECTIONS * 32) as u64, storage_only)?;
                let binof2 = self.extra_buf("lod slot keys 2", (MAX_SECTIONS * 4) as u64, usage)?;
                let ctl2 = self.extra_buf("lod control 2", (CTL_WORDS * 4) as u64, usage)?;
                let cmds2 = self.extra_buf("lod commands 2", MAX_COMMANDS as u64 * cull::CMD_BYTES, usage)?;
                let set2 = unsafe { d.allocate_descriptor_sets(&vk::DescriptorSetAllocateInfo::default().descriptor_pool(self.pool).set_layouts(&layouts)) }.ctx("vkAllocateDescriptorSets")?[0];
                self.write_set(set2, self.table.buffer, binof2, ctl2, cmds2, cand_vis, boxes_b, boxes_a);
                shared[slot] = (cand_vis, boxes_b, boxes_a);
                hiz = Some(HizRes { ctl2, cmds2, cand_vis, set2 });
            }
            let (cand_vis, boxes_b, boxes_a) = shared[slot];
            self.write_set(set, self.table.buffer, binof.buffer, ctl.buffer, cmds.buffer, cand_vis, boxes_b, boxes_a);
            let stats = HostBuffer::new(&self.device, 128, vk::BufferUsageFlags::TRANSFER_DST, MemoryLocation::GpuToCpu, "lod pass stats")?;
            self.passes.push(PassRes { binof, ctl, cmds, set, stats, full: None, hiz, hiz_used: false, groups: 1 });
        }
        Ok(())
    }

    /// Points a pass' descriptor set at its buffers (the table, the ready nodes and the uniform block are the same for all).
    #[allow(clippy::too_many_arguments)]
    fn write_set(&self, set: vk::DescriptorSet, table: vk::Buffer, binof: vk::Buffer, ctl: vk::Buffer, cmds: vk::Buffer, cand_vis: vk::Buffer, boxes_b: vk::Buffer, boxes_a: vk::Buffer) {
        let info = |b: vk::Buffer| [vk::DescriptorBufferInfo::default().buffer(b).offset(0).range(vk::WHOLE_SIZE)];
        let (i0, i1, i2, i3, i5) = (info(table), info(binof), info(ctl), info(cmds), info(self.nodes.buffer));
        let (i6, i7, i8, i9) = (info(self.seen), info(cand_vis), info(boxes_b), info(boxes_a));
        let ub = [vk::DescriptorBufferInfo::default().buffer(self.uniform.buffer).offset(0).range(CULL_UNIFORM_BYTES as u64)];
        fn write_of<'a>(set: vk::DescriptorSet, binding: u32, ty: vk::DescriptorType, i: &'a [vk::DescriptorBufferInfo]) -> vk::WriteDescriptorSet<'a> {
            vk::WriteDescriptorSet::default().dst_set(set).dst_binding(binding).descriptor_type(ty).buffer_info(i)
        }
        let sb = vk::DescriptorType::STORAGE_BUFFER;
        let writes = [
            write_of(set, 0, sb, &i0),
            write_of(set, 1, sb, &i1),
            write_of(set, 2, sb, &i2),
            write_of(set, 3, sb, &i3),
            write_of(set, 4, vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC, &ub),
            write_of(set, 5, sb, &i5),
            write_of(set, 6, sb, &i6),
            write_of(set, 7, sb, &i7),
            write_of(set, 8, sb, &i8),
            write_of(set, 9, sb, &i9),
        ];
        unsafe { self.device.raw().update_descriptor_sets(&writes, &[]) };
    }

    /// Whole control and command buffers are copied to host memory after each pass (the tests read them; new buffers, so call it while idle).
    pub fn set_readback(&mut self, on: bool) -> Result<(), VkError> {
        unsafe {
            let _ = self.device.raw().device_wait_idle();
        }
        self.full_readback = on;
        for p in &mut self.passes {
            p.full = if on {
                Some(HostBuffer::new(&self.device, (CTL_WORDS * 4) as u64 + MAX_COMMANDS as u64 * cull::CMD_BYTES, vk::BufferUsageFlags::TRANSFER_DST, MemoryLocation::GpuToCpu, "lod pass readback")?)
            } else {
                None
            };
        }
        Ok(())
    }

    /// Writes `bytes` into the staging area of frame slot `slot` at `offset`.
    pub fn stage(&mut self, slot: usize, offset: usize, bytes: &[u8]) -> Result<(), VkError> {
        self.staging.write(((slot % SLOTS) * MAX_SECTIONS * ENTRY_BYTES + offset) as u64, bytes)
    }

    /// Writes the ready-node cells' bytes into the node staging area of frame slot `slot`.
    pub fn stage_nodes(&mut self, slot: usize, bytes: &[u8]) -> Result<(), VkError> {
        self.node_staging.write(((slot % SLOTS) * NODE_CAP * 12) as u64, bytes)
    }

    /// The command buffer's and the control buffer's handles of the pass `(slot, layer)`: what the draws read. `second`: the opaque layer's second phase (LOD-G1).
    pub fn draw_buffers(&self, slot: usize, layer: usize, second: bool) -> (vk::Buffer, vk::Buffer) {
        let p = &self.passes[(slot % SLOTS) * 2 + layer];
        match (&p.hiz, second) {
            (Some(h), true) => (h.cmds2, h.ctl2),
            _ => (p.cmds.buffer, p.ctl.buffer),
        }
    }

    /// Whether the opaque layer's two-phase occlusion test can run on this device.
    pub fn hiz_capable(&self) -> bool {
        self.hiz_ok && self.passes.iter().any(|p| p.hiz.is_some())
    }

    /// The pass's stats as of the last copy that finished (both phases of a two-phase pass added up).
    pub fn read_stats(&self, slot: usize, layer: usize) -> PassStats {
        let p = &self.passes[(slot % SLOTS) * 2 + layer];
        match p.stats.read(80) {
            Ok(b) => {
                let w = |i: usize| u32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap());
                if p.hiz_used {
                    // (the candidates are the instance count of the boxes' draw; the second phase's words are 16..20)
                    (w(0), w(1) + w(16 + 1), w(2) + w(16 + 2), w(3) + w(16 + 3), w(5), w(16 + 1))
                } else {
                    (w(0), w(1), w(2), w(3), 0, 0)
                }
            }
            Err(_) => (0, 0, 0, 0, 0, 0),
        }
    }

    /// The control words and the commands of the last finished pass `(slot, layer)` (only with [`Gpu::set_readback`]).
    pub fn read_full(&self, slot: usize, layer: usize) -> Option<(Vec<u32>, Vec<[u32; 4]>)> {
        let p = &self.passes[(slot % SLOTS) * 2 + layer];
        let b = p.full.as_ref()?.read(CTL_WORDS * 4 + MAX_COMMANDS * 16).ok()?;
        let w = |i: usize| u32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap());
        let ctl = (0..CTL_WORDS).map(w).collect();
        let cmds = (0..MAX_COMMANDS).map(|c| [w(CTL_WORDS + c * 4), w(CTL_WORDS + c * 4 + 1), w(CTL_WORDS + c * 4 + 2), w(CTL_WORDS + c * 4 + 3)]).collect();
        Some((ctl, cmds))
    }

    /// Records one pass into `cmd` (outside a rendering scope): the table's staged copies (`copies`, from the staging area of this slot), the zeroed control
    /// buffer, the three dispatches and the barriers that make the commands and the table visible to the draws.
    pub fn record(&mut self, cmd: vk::CommandBuffer, slot: usize, layer: usize, copies: &[vk::BufferCopy], node_copies: &[vk::BufferCopy], pass: &CullPass) -> Result<(), VkError> {
        let slot = slot % SLOTS;
        let index = slot * 2 + layer;
        let two_phase = pass.hiz.phase == 1 && self.passes[index].hiz.is_some();
        let offset = index as u64 * 2 * CULL_UNIFORM_STRIDE;
        self.uniform.write(offset, &pass.to_bytes())?;
        if two_phase {
            // (the second block: the second phase's compute and the retest boxes)
            let mut second = pass.clone();
            second.hiz.phase = 2;
            second.hiz.retest_boxes = true;
            self.uniform.write(offset + CULL_UNIFORM_STRIDE, &second.to_bytes())?;
        }
        let first_use = !self.seen_ready;
        self.seen_ready = true;
        self.passes[index].hiz_used = two_phase;
        self.passes[index].groups = pass.slots.div_ceil(64).max(1);
        let d = self.device.raw();
        let p = &self.passes[index];
        // (the staged copies are made with the buffer the draws of this slot's staging area read from: the caller wrote them before)
        let regions: Vec<vk::BufferCopy> = copies.iter().map(|c| vk::BufferCopy { src_offset: c.src_offset + (slot * MAX_SECTIONS * ENTRY_BYTES) as u64, ..*c }).collect();
        unsafe {
            // earlier frames: their draws read the table and the commands, their dispatches wrote the buffers
            let wait = mem_barrier(
                vk::AccessFlags::SHADER_READ | vk::AccessFlags::SHADER_WRITE | vk::AccessFlags::INDIRECT_COMMAND_READ | vk::AccessFlags::TRANSFER_WRITE | vk::AccessFlags::TRANSFER_READ,
                vk::AccessFlags::TRANSFER_WRITE | vk::AccessFlags::SHADER_READ | vk::AccessFlags::SHADER_WRITE,
            );
            d.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::VERTEX_SHADER | vk::PipelineStageFlags::FRAGMENT_SHADER | vk::PipelineStageFlags::DRAW_INDIRECT | vk::PipelineStageFlags::COMPUTE_SHADER | vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::TRANSFER | vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::DependencyFlags::empty(),
                &[wait],
                &[],
                &[],
            );
            if !regions.is_empty() {
                d.cmd_copy_buffer(cmd, self.staging.buffer, self.table.buffer, &regions);
            }
            if !node_copies.is_empty() {
                let base = (slot * NODE_CAP * 12) as u64;
                let regions: Vec<vk::BufferCopy> = node_copies.iter().map(|c| vk::BufferCopy { src_offset: c.src_offset + base, ..*c }).collect();
                d.cmd_copy_buffer(cmd, self.node_staging.buffer, self.nodes.buffer, &regions);
            }
            // (the control words are zero but the two box draws' vertex counts and the box draws' count, 1: the last words, `CTL_CAND_BOXES..CTL_WORDS`)
            d.cmd_fill_buffer(cmd, p.ctl.buffer, 0, (CTL_CAND_BOXES * 4) as u64, 0);
            let mut boxes = [0u32; CTL_WORDS - CTL_CAND_BOXES];
            boxes[0] = 36;
            boxes[4] = 36;
            boxes[cull::CTL_BOX_COUNT - CTL_CAND_BOXES] = 1;
            let box_bytes: Vec<u8> = boxes.iter().flat_map(|w| w.to_le_bytes()).collect();
            d.cmd_update_buffer(cmd, p.ctl.buffer, (CTL_CAND_BOXES * 4) as u64, box_bytes.as_slice());
            if first_use {
                d.cmd_fill_buffer(cmd, self.seen, 0, (MAX_SECTIONS * 4) as u64, 0);
            }
            if let (true, Some(h)) = (two_phase, p.hiz) {
                d.cmd_fill_buffer(cmd, h.ctl2, 0, (CTL_WORDS * 4) as u64, 0);
                d.cmd_fill_buffer(cmd, h.cand_vis, 0, (MAX_SECTIONS * 4) as u64, 0);
            }
            let to_compute = mem_barrier(vk::AccessFlags::TRANSFER_WRITE, vk::AccessFlags::SHADER_READ | vk::AccessFlags::SHADER_WRITE);
            d.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::TRANSFER, vk::PipelineStageFlags::COMPUTE_SHADER, vk::DependencyFlags::empty(), &[to_compute], &[], &[]);
            d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::COMPUTE, self.layout, 0, &[p.set], &[offset as u32]);
            let groups = pass.slots.div_ceil(64).max(1);
            let between = mem_barrier(vk::AccessFlags::SHADER_WRITE, vk::AccessFlags::SHADER_READ | vk::AccessFlags::SHADER_WRITE);
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, self.pipelines[0]);
            d.cmd_dispatch(cmd, groups, 1, 1);
            d.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::COMPUTE_SHADER, vk::PipelineStageFlags::COMPUTE_SHADER, vk::DependencyFlags::empty(), &[between], &[], &[]);
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, self.pipelines[1]);
            d.cmd_dispatch(cmd, cull::scan_entry().1, 1, 1);
            d.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::COMPUTE_SHADER, vk::PipelineStageFlags::COMPUTE_SHADER, vk::DependencyFlags::empty(), &[between], &[], &[]);
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, self.pipelines[2]);
            d.cmd_dispatch(cmd, groups, 1, 1);
            // the draws read the commands and the counts (indirect), the table (vertex shader); the stats are copied out
            let after = mem_barrier(
                vk::AccessFlags::SHADER_WRITE | vk::AccessFlags::TRANSFER_WRITE,
                vk::AccessFlags::INDIRECT_COMMAND_READ | vk::AccessFlags::SHADER_READ | vk::AccessFlags::TRANSFER_READ,
            );
            d.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::COMPUTE_SHADER | vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::DRAW_INDIRECT | vk::PipelineStageFlags::VERTEX_SHADER | vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[after],
                &[],
                &[],
            );
            d.cmd_copy_buffer(cmd, p.ctl.buffer, p.stats.buffer, &[vk::BufferCopy { src_offset: (CTL_STATS * 4) as u64, dst_offset: 0, size: 64 }]);
            if let Some(full) = &p.full {
                d.cmd_copy_buffer(cmd, p.ctl.buffer, full.buffer, &[vk::BufferCopy { src_offset: 0, dst_offset: 0, size: (CTL_WORDS * 4) as u64 }]);
                d.cmd_copy_buffer(cmd, p.cmds.buffer, full.buffer, &[vk::BufferCopy { src_offset: 0, dst_offset: (CTL_WORDS * 4) as u64, size: MAX_COMMANDS as u64 * cull::CMD_BYTES }]);
            }
            let to_host = mem_barrier(vk::AccessFlags::TRANSFER_WRITE, vk::AccessFlags::HOST_READ);
            d.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::TRANSFER, vk::PipelineStageFlags::HOST, vk::DependencyFlags::empty(), &[to_host], &[], &[]);
        }
        Ok(())
    }

    /// LOD-G1, inside the rendering scope after the first phase' draws: rasters the boxes of the candidates (`retest` false) or of the retest set against the depth
    /// the frame holds. The viewport and scissor the LOD pass set stay.
    pub fn record_boxes(&mut self, cmd: vk::CommandBuffer, slot: usize, layer: usize, color_format: vk::Format, samples: vk::SampleCountFlags, retest: bool) -> Result<(), VkError> {
        let index = (slot % SLOTS) * 2 + layer;
        let pipe = self.box_pipe(color_format, samples)?;
        let p = &self.passes[index];
        let d = self.device.raw();
        let offset = index as u64 * 2 * CULL_UNIFORM_STRIDE + if retest { CULL_UNIFORM_STRIDE } else { 0 };
        let at = if retest { cull::CTL_RETEST_BOXES } else { CTL_CAND_BOXES };
        unsafe {
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, pipe);
            d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, self.layout, 0, &[p.set], &[offset as u32]);
            // (an indirect draw with a count: on Mesa's lavapipe a plain `vkCmdDrawIndirect` that follows the count draws of the pass draws nothing, the same
            // fault the terrain's occlusion boxes work round (terrain/occlude.rs); the count, 1, is the word `CTL_BOX_COUNT`)
            d.cmd_draw_indirect_count(cmd, p.ctl.buffer, (at * 4) as u64, p.ctl.buffer, (cull::CTL_BOX_COUNT * 4) as u64, 1, 16);
        }
        Ok(())
    }

    /// LOD-G1, outside the rendering scope (between the two halves of it): the second phase's three dispatches, for the candidates the boxes lit.
    pub fn record_second(&mut self, cmd: vk::CommandBuffer, slot: usize, layer: usize) {
        let index = (slot % SLOTS) * 2 + layer;
        let p = &self.passes[index];
        let Some(h) = p.hiz else { return };
        let d = self.device.raw();
        let offset = index as u64 * 2 * CULL_UNIFORM_STRIDE + CULL_UNIFORM_STRIDE;
        unsafe {
            // the boxes' fragments wrote `cand_vis`; the scope that ended wrote the attachments the reopened one loads
            let attachments = vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS | vk::PipelineStageFlags::LATE_FRAGMENT_TESTS | vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT;
            let from_boxes = mem_barrier(
                vk::AccessFlags::SHADER_WRITE | vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE | vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
                vk::AccessFlags::SHADER_READ
                    | vk::AccessFlags::SHADER_WRITE
                    | vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_READ
                    | vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE
                    | vk::AccessFlags::COLOR_ATTACHMENT_READ
                    | vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
            );
            d.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::FRAGMENT_SHADER | attachments, vk::PipelineStageFlags::COMPUTE_SHADER | attachments, vk::DependencyFlags::empty(), &[from_boxes], &[], &[]);
            d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::COMPUTE, self.layout, 0, &[h.set2], &[offset as u32]);
            let between = mem_barrier(vk::AccessFlags::SHADER_WRITE, vk::AccessFlags::SHADER_READ | vk::AccessFlags::SHADER_WRITE);
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, self.pipelines[0]);
            d.cmd_dispatch(cmd, p.groups, 1, 1);
            d.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::COMPUTE_SHADER, vk::PipelineStageFlags::COMPUTE_SHADER, vk::DependencyFlags::empty(), &[between], &[], &[]);
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, self.pipelines[1]);
            d.cmd_dispatch(cmd, cull::scan_entry().1, 1, 1);
            d.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::COMPUTE_SHADER, vk::PipelineStageFlags::COMPUTE_SHADER, vk::DependencyFlags::empty(), &[between], &[], &[]);
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, self.pipelines[2]);
            d.cmd_dispatch(cmd, p.groups, 1, 1);
            let after = mem_barrier(
                vk::AccessFlags::SHADER_WRITE | vk::AccessFlags::TRANSFER_WRITE,
                vk::AccessFlags::INDIRECT_COMMAND_READ | vk::AccessFlags::SHADER_READ | vk::AccessFlags::TRANSFER_READ,
            );
            d.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::COMPUTE_SHADER | vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::DRAW_INDIRECT | vk::PipelineStageFlags::VERTEX_SHADER | vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[after],
                &[],
                &[],
            );
            d.cmd_copy_buffer(cmd, h.ctl2, p.stats.buffer, &[vk::BufferCopy { src_offset: (CTL_STATS * 4) as u64, dst_offset: 64, size: 16 }]);
            let to_host = mem_barrier(vk::AccessFlags::TRANSFER_WRITE, vk::AccessFlags::HOST_READ);
            d.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::TRANSFER, vk::PipelineStageFlags::HOST, vk::DependencyFlags::empty(), &[to_host], &[], &[]);
        }
    }

    /// The box raster's pipeline for a target: no vertex input, nothing culled, the LOD pass' depth test without writes, no colour writes.
    fn box_pipe(&mut self, color_format: vk::Format, samples: vk::SampleCountFlags) -> Result<vk::Pipeline, VkError> {
        let key = (color_format.as_raw(), samples.as_raw());
        if let Some(p) = self.box_pipes.get(&key) {
            return Ok(*p);
        }
        let d = self.device.raw().clone();
        if self.box_shader == vk::ShaderModule::null() {
            let spirv = hiz_spirv();
            self.box_shader = unsafe { d.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&spirv), None) }.ctx("vkCreateShaderModule")?;
        }
        let stages = [
            vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::VERTEX).module(self.box_shader).name(c"vs_box"),
            vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::FRAGMENT).module(self.box_shader).name(c"fs_box"),
        ];
        let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
        let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default().topology(vk::PrimitiveTopology::TRIANGLE_LIST);
        let viewport = vk::PipelineViewportStateCreateInfo::default().viewport_count(1).scissor_count(1);
        let raster = vk::PipelineRasterizationStateCreateInfo::default().polygon_mode(vk::PolygonMode::FILL).cull_mode(vk::CullModeFlags::NONE).front_face(vk::FrontFace::COUNTER_CLOCKWISE).line_width(1.0);
        let multisample = vk::PipelineMultisampleStateCreateInfo::default().rasterization_samples(samples);
        let depth_state = vk::PipelineDepthStencilStateCreateInfo::default().depth_test_enable(true).depth_write_enable(false).depth_compare_op(vk::CompareOp::GREATER_OR_EQUAL);
        let blend_att = [vk::PipelineColorBlendAttachmentState::default().color_write_mask(vk::ColorComponentFlags::empty())];
        let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_att);
        let dynamic_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
        let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);
        let color_formats = [color_format];
        let mut rendering = vk::PipelineRenderingCreateInfo::default().color_attachment_formats(&color_formats).depth_attachment_format(crate::frame::DEPTH_FORMAT);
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
        let pipe = unsafe { d.create_graphics_pipelines(self.device.pipeline_cache(), &pci, None) }.map_err(|(_, e)| VkError::Vk("vkCreateGraphicsPipelines", e))?[0];
        self.box_pipes.insert(key, pipe);
        Ok(pipe)
    }

    pub fn destroy(&mut self) {
        let dev = self.device.clone();
        let d = dev.raw();
        unsafe {
            let _ = d.device_wait_idle();
            for (_, p) in self.box_pipes.drain() {
                d.destroy_pipeline(p, None);
            }
            if self.box_shader != vk::ShaderModule::null() {
                d.destroy_shader_module(self.box_shader, None);
                self.box_shader = vk::ShaderModule::null();
            }
            for p in self.pipelines.iter_mut() {
                if *p != vk::Pipeline::null() {
                    d.destroy_pipeline(*p, None);
                    *p = vk::Pipeline::null();
                }
            }
            if self.pool != vk::DescriptorPool::null() {
                d.destroy_descriptor_pool(self.pool, None);
                self.pool = vk::DescriptorPool::null();
            }
            if self.layout != vk::PipelineLayout::null() {
                d.destroy_pipeline_layout(self.layout, None);
                self.layout = vk::PipelineLayout::null();
            }
            if self.set_layout != vk::DescriptorSetLayout::null() {
                d.destroy_descriptor_set_layout(self.set_layout, None);
                self.set_layout = vk::DescriptorSetLayout::null();
            }
            if self.shader != vk::ShaderModule::null() {
                d.destroy_shader_module(self.shader, None);
                self.shader = vk::ShaderModule::null();
            }
        }
        for p in &mut self.passes {
            p.binof.destroy(&dev);
            p.ctl.destroy(&dev);
            p.cmds.destroy(&dev);
        }
        self.passes.clear();
        for mut b in self.extra.drain(..) {
            b.destroy(&dev);
        }
        self.table.destroy(&dev);
        self.nodes.destroy(&dev);
    }
}
