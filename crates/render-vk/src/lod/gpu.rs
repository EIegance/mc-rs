//! LOD slice L4: the Vulkan objects of the GPU-driven pass (the three compute pipelines of `shaders/lod_cull.wgsl`, the section table and the per-pass
//! buffers). The logic that decides what goes in the table is `Inner` in `mod.rs`; the maths is `cull.rs`.
//!
//! A pass is recorded into the frame's upload command buffer (outside any rendering scope). Everything a frame in flight reads is changed only by
//! commands of the frame that follows it in the queue, behind a barrier: the table by a staged copy, the per-pass buffers by the fill and the dispatches.

use std::sync::Arc;

use ash::vk;
use gpu_allocator::MemoryLocation;

use super::cull::{self, CullPass, CTL_STATS, CTL_WORDS, CULL_UNIFORM_BYTES, CULL_UNIFORM_STRIDE, ENTRY_BYTES, MAX_COMMANDS, MAX_SECTIONS, NODE_CAP};
use crate::device::Device;
use crate::error::{VkCtx, VkError};
use crate::particles::tex::HostBuffer;
use crate::terrain::gpu::Buf;

/// Frame slots (each has a set of buffers per layer).
pub const SLOTS: usize = 4;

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
}

/// The SPIR-V of `shaders/lod_cull.wgsl` (entry points `cs_cull`, `cs_scan`, `cs_scatter`).
pub fn cull_spirv() -> Vec<u32> {
    include_bytes!(concat!(env!("OUT_DIR"), "/lod_cull.spv")).as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect()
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
        let nodes = match Buf::new(device, "lod ready nodes", (NODE_CAP * 8) as u64, vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST, MemoryLocation::GpuOnly) {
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
            node_staging: HostBuffer::new(device, (SLOTS * NODE_CAP * 8) as u64, vk::BufferUsageFlags::TRANSFER_SRC, MemoryLocation::CpuToGpu, "lod node staging")?,
            staging: HostBuffer::new(device, (SLOTS * MAX_SECTIONS * ENTRY_BYTES) as u64, vk::BufferUsageFlags::TRANSFER_SRC, MemoryLocation::CpuToGpu, "lod table staging")?,
            uniform: HostBuffer::new(device, CULL_UNIFORM_STRIDE * (SLOTS * 2) as u64, vk::BufferUsageFlags::UNIFORM_BUFFER, MemoryLocation::CpuToGpu, "lod cull uniforms")?,
            passes: Vec::new(),
            full_readback: false,
        };
        if let Err(e) = me.init() {
            me.destroy();
            return Err(e);
        }
        Ok(me)
    }

    fn init(&mut self) -> Result<(), VkError> {
        let d = self.device.raw().clone();
        let storage = |binding: u32| vk::DescriptorSetLayoutBinding::default().binding(binding).descriptor_type(vk::DescriptorType::STORAGE_BUFFER).descriptor_count(1).stage_flags(vk::ShaderStageFlags::COMPUTE);
        let bindings = [
            storage(0),
            storage(1),
            storage(2),
            storage(3),
            storage(5),
            vk::DescriptorSetLayoutBinding::default().binding(4).descriptor_type(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC).descriptor_count(1).stage_flags(vk::ShaderStageFlags::COMPUTE),
        ];
        self.set_layout = unsafe { d.create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings), None) }.ctx("vkCreateDescriptorSetLayout")?;
        let layouts = [self.set_layout];
        self.layout = unsafe { d.create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default().set_layouts(&layouts), None) }.ctx("vkCreatePipelineLayout")?;
        for (i, name) in [c"cs_cull", c"cs_scan", c"cs_scatter"].into_iter().enumerate() {
            let stage = vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::COMPUTE).module(self.shader).name(name);
            let info = [vk::ComputePipelineCreateInfo::default().stage(stage).layout(self.layout)];
            self.pipelines[i] = unsafe { d.create_compute_pipelines(vk::PipelineCache::null(), &info, None) }.map_err(|(_, e)| VkError::Vk("vkCreateComputePipelines", e))?[0];
        }
        let n = (SLOTS * 2) as u32;
        let sizes = [
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::STORAGE_BUFFER).descriptor_count(5 * n),
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC).descriptor_count(n),
        ];
        self.pool = unsafe { d.create_descriptor_pool(&vk::DescriptorPoolCreateInfo::default().max_sets(n).pool_sizes(&sizes), None) }.ctx("vkCreateDescriptorPool")?;
        for _ in 0..n {
            let usage = vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_SRC | vk::BufferUsageFlags::TRANSFER_DST | vk::BufferUsageFlags::INDIRECT_BUFFER;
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
            let info = |b: &Buf| [vk::DescriptorBufferInfo::default().buffer(b.buffer).offset(0).range(b.size)];
            let (i0, i1, i2, i3, i5) = (info(&self.table), info(&binof), info(&ctl), info(&cmds), info(&self.nodes));
            let ub = [vk::DescriptorBufferInfo::default().buffer(self.uniform.buffer).offset(0).range(CULL_UNIFORM_BYTES as u64)];
            fn write_of<'a>(set: vk::DescriptorSet, binding: u32, ty: vk::DescriptorType, i: &'a [vk::DescriptorBufferInfo]) -> vk::WriteDescriptorSet<'a> {
                vk::WriteDescriptorSet::default().dst_set(set).dst_binding(binding).descriptor_type(ty).buffer_info(i)
            }
            let writes = [
                write_of(set, 0, vk::DescriptorType::STORAGE_BUFFER, &i0),
                write_of(set, 1, vk::DescriptorType::STORAGE_BUFFER, &i1),
                write_of(set, 2, vk::DescriptorType::STORAGE_BUFFER, &i2),
                write_of(set, 3, vk::DescriptorType::STORAGE_BUFFER, &i3),
                write_of(set, 4, vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC, &ub),
                write_of(set, 5, vk::DescriptorType::STORAGE_BUFFER, &i5),
            ];
            unsafe { d.update_descriptor_sets(&writes, &[]) };
            let stats = HostBuffer::new(&self.device, 64, vk::BufferUsageFlags::TRANSFER_DST, MemoryLocation::GpuToCpu, "lod pass stats")?;
            self.passes.push(PassRes { binof, ctl, cmds, set, stats, full: None });
        }
        Ok(())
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
        self.node_staging.write(((slot % SLOTS) * NODE_CAP * 8) as u64, bytes)
    }

    /// The command buffer's and the control buffer's handles of the pass `(slot, layer)`: what the draws read.
    pub fn draw_buffers(&self, slot: usize, layer: usize) -> (vk::Buffer, vk::Buffer) {
        let p = &self.passes[(slot % SLOTS) * 2 + layer];
        (p.cmds.buffer, p.ctl.buffer)
    }

    /// The pass's stats as of the last copy that finished: (tested, visible, quads drawn, quads of the visible sections before the face culling).
    pub fn read_stats(&self, slot: usize, layer: usize) -> (u32, u32, u32, u32) {
        let p = &self.passes[(slot % SLOTS) * 2 + layer];
        match p.stats.read(16) {
            Ok(b) => {
                let w = |i: usize| u32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap());
                (w(0), w(1), w(2), w(3))
            }
            Err(_) => (0, 0, 0, 0),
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
        let offset = index as u64 * CULL_UNIFORM_STRIDE;
        self.uniform.write(offset, &pass.to_bytes())?;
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
                vk::PipelineStageFlags::VERTEX_SHADER | vk::PipelineStageFlags::DRAW_INDIRECT | vk::PipelineStageFlags::COMPUTE_SHADER | vk::PipelineStageFlags::TRANSFER,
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
                let base = (slot * NODE_CAP * 8) as u64;
                let regions: Vec<vk::BufferCopy> = node_copies.iter().map(|c| vk::BufferCopy { src_offset: c.src_offset + base, ..*c }).collect();
                d.cmd_copy_buffer(cmd, self.node_staging.buffer, self.nodes.buffer, &regions);
            }
            d.cmd_fill_buffer(cmd, p.ctl.buffer, 0, (CTL_WORDS * 4) as u64, 0);
            let to_compute = mem_barrier(vk::AccessFlags::TRANSFER_WRITE, vk::AccessFlags::SHADER_READ | vk::AccessFlags::SHADER_WRITE);
            d.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::TRANSFER, vk::PipelineStageFlags::COMPUTE_SHADER, vk::DependencyFlags::empty(), &[to_compute], &[], &[]);
            d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::COMPUTE, self.layout, 0, &[p.set], &[offset as u32]);
            let groups = pass.slots.div_ceil(64).max(1);
            let between = mem_barrier(vk::AccessFlags::SHADER_WRITE, vk::AccessFlags::SHADER_READ | vk::AccessFlags::SHADER_WRITE);
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, self.pipelines[0]);
            d.cmd_dispatch(cmd, groups, 1, 1);
            d.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::COMPUTE_SHADER, vk::PipelineStageFlags::COMPUTE_SHADER, vk::DependencyFlags::empty(), &[between], &[], &[]);
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, self.pipelines[1]);
            d.cmd_dispatch(cmd, 1, 1, 1);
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
            d.cmd_copy_buffer(cmd, p.ctl.buffer, p.stats.buffer, &[vk::BufferCopy { src_offset: (CTL_STATS * 4) as u64, dst_offset: 0, size: 16 }]);
            if let Some(full) = &p.full {
                d.cmd_copy_buffer(cmd, p.ctl.buffer, full.buffer, &[vk::BufferCopy { src_offset: 0, dst_offset: 0, size: (CTL_WORDS * 4) as u64 }]);
                d.cmd_copy_buffer(cmd, p.cmds.buffer, full.buffer, &[vk::BufferCopy { src_offset: 0, dst_offset: (CTL_WORDS * 4) as u64, size: MAX_COMMANDS as u64 * cull::CMD_BYTES }]);
            }
            let to_host = mem_barrier(vk::AccessFlags::TRANSFER_WRITE, vk::AccessFlags::HOST_READ);
            d.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::TRANSFER, vk::PipelineStageFlags::HOST, vk::DependencyFlags::empty(), &[to_host], &[], &[]);
        }
        Ok(())
    }

    pub fn destroy(&mut self) {
        let dev = self.device.clone();
        let d = dev.raw();
        unsafe {
            let _ = d.device_wait_idle();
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
        self.table.destroy(&dev);
        self.nodes.destroy(&dev);
    }
}
