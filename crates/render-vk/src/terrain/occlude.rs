//! Two-phase GPU occlusion culling of the opaque terrain (`vk_gpu_occlusion`; `docs/decisions/pending/gpu-occlusion.md`), on top of the game's own
//! section graph and the frustum / facing tests of `gpucull`.
//!
//! The frame of an opaque pass:
//!
//! 1. **Split** (compute, before the rendering scope). Every section of the game's list that passes the frustum test goes to list A (draw first) or list B
//!    (candidates). A is the sections that were *seen* last time (a flag per table slot, `seen`), and those whose box is too big (over a quarter of the
//!    screen) or reaches the near plane, which the raster could not judge. The rest are candidates, each with its box (the vertex bounds, grown by a block).
//! 2. **Phase 1**: `gpucull`'s compute pass over list A, and its draws.
//! 3. **Boxes**: the candidates' boxes are drawn against the depth phase 1 left, with the early depth test forced and no writes; a box with a passing
//!    fragment sets its candidate's flag. A box that passes nowhere lies wholly behind drawn terrain, so every fragment of the section would fail the depth
//!    test: leaving it out cannot change the picture.
//! 4. **Resolve** (compute, between two rendering scopes: the flags must reach the compute pass, which cannot run inside one): the flagged candidates
//!    form list C and get their `seen` flag.
//! 5. **Phase 2**: `gpucull`'s compute pass over list C, and its draws, in the reopened scope.
//! 6. Every [`RETEST_SEEN_EVERY`] frames the seen sections lose their flag in the split and their boxes are drawn against the final depth, which gives the
//!    flag back to those still visible: a section that went behind a hill leaves list A.
//!
//! Whatever `seen` says, the picture is the one without the culling; it only decides how much of the work phase 1 does and how many boxes there are.
//! The result of each frame (sections and quads in A, B and C) is copied into a small host buffer and read when the frame slot is used again: the
//! [`Controller`] switches the culling off while it hides under a tenth of the quads and probes again every [`PROBE_EVERY`] frames.

use std::collections::HashMap;

use ash::vk;
use gpu_allocator::MemoryLocation;

use super::gpu::Buf;
use super::gpucull::{CullPass, GpuCull, MAX_PASSES};
use super::pass;
use crate::device::Device;
use crate::error::{VkCtx, VkError};
use crate::frame::PassTarget;

/// Bytes of one uniform block (`OccPass` of the shaders): the cull block (160), the clip matrix (64), the culling's knobs (16) and the flags (16).
pub const UNIFORM_BYTES: usize = 256;
/// Bytes between two blocks (the largest `minUniformBufferOffsetAlignment` Vulkan allows). A pass uses two: the candidates' raster and the retest's.
const BLOCK_STRIDE: u64 = 256;
/// Blocks a box is grown by on every side, so the raster's depths (which differ from the terrain's by the rounding of another matrix chain) never decide.
pub const EXPAND: f32 = 1.0;
/// The share of the screen above which a box counts as seen without the raster.
pub const SCREEN_SHARE: f32 = 0.25;
/// Fewest sections a pass lists for the culling to run (`OcclusionMode::Auto`): under that the boxes (the extra compute pass, the box raster, the split of the
/// scope) cost more than the sections they hide. GPU-COST-1: 1000 (was 256): on the RTX at 2560x1440 the culling costs 0.03-0.08 ms more than it saves up to
/// about 1600 listed sections (render distance 24) and wins 0.5 ms at 2800 (render distance 32); the picture is the same either way (the culling is exact).
/// `MC_OCC_MIN_LIST=n` overrides it (the A/B of `gpucost_survey.py`; 256 is the old value).
pub const MIN_LIST: usize = 1000;

/// [`MIN_LIST`], or the `MC_OCC_MIN_LIST` diagnostic (read once).
fn min_list() -> usize {
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| std::env::var("MC_OCC_MIN_LIST").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(MIN_LIST))
}
/// Frames between two retests of the seen sections.
pub const RETEST_SEEN_EVERY: u64 = 8;
/// Frames the culling stays off before it probes again.
pub const PROBE_EVERY: u32 = 64;
/// The share of the listed quads the culling must hide to stay on.
pub const MIN_HIDDEN: f32 = 0.10;
/// Frames of results the verdict averages over, and the fewest it needs.
const WINDOW: usize = 8;
const MIN_SAMPLES: usize = 4;
/// Results ignored after the culling comes on (the seen flags are still being made).
const WARM: u32 = 2;
/// Words of the control buffer: see `terrain_occlude.wgsl`.
const CTL_WORDS: usize = 16;
const CTL_BYTES: u64 = (CTL_WORDS * 4) as u64;
/// The control buffer at the start of a frame: the two indirect draws of the boxes (36 vertices, no instance yet), zero counters, and the draw count 1.
const CTL_INIT: [u32; CTL_WORDS] = [36, 0, 0, 0, 36, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0];
/// The bytes of a box (`Box` of the shaders).
const BOX_BYTES: u64 = 32;

/// How the culling is used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OcclusionMode {
    /// Not at all (the GPU culling's draws as before).
    #[default]
    Off,
    /// On the passes that list enough sections, and only while it hides enough ([`Controller`]).
    Auto,
    /// On every opaque pass of the GPU culling, whatever it hides (the tests and the `MC_GFX_DIFF` harness).
    Always,
}

impl OcclusionMode {
    /// `MC_VK_TERRAIN_OCCLUSION`: `0` off, `1` while it hides enough, `always`; None when it is not set or not understood. It wins over the client's option
    /// (the bench tools use it).
    pub fn from_env() -> Option<OcclusionMode> {
        match std::env::var("MC_VK_TERRAIN_OCCLUSION").ok()?.trim() {
            "0" => Some(OcclusionMode::Off),
            "1" => Some(OcclusionMode::Auto),
            "always" => Some(OcclusionMode::Always),
            _ => None,
        }
    }
}

/// Decides, from the results of the frames, whether the culling runs.
#[derive(Debug, Clone)]
pub struct Controller {
    on: bool,
    warm: u32,
    samples: Vec<f32>,
    off_frames: u32,
}

impl Default for Controller {
    fn default() -> Self {
        Controller { on: true, warm: WARM, samples: Vec::new(), off_frames: 0 }
    }
}

impl Controller {
    /// Called once per frame that has a pass the culling could serve: whether the frame uses it. While it is off every [`PROBE_EVERY`]th frame turns it on
    /// again for a verdict.
    pub fn begin_frame(&mut self) -> bool {
        if !self.on {
            self.off_frames += 1;
            if self.off_frames >= PROBE_EVERY {
                *self = Controller::default();
            }
        }
        self.on
    }

    /// The result of a frame that used the culling: the quads it left out of the draw and the quads the pass listed. A result that arrives after the culling
    /// went off is ignored; the first few after it came on are too.
    pub fn observe(&mut self, hidden: u64, total: u64) {
        if !self.on || total == 0 {
            return;
        }
        if self.warm > 0 {
            self.warm -= 1;
            return;
        }
        self.samples.push(hidden as f32 / total as f32);
        if self.samples.len() > WINDOW {
            self.samples.remove(0);
        }
        if self.samples.len() >= MIN_SAMPLES && self.samples.iter().sum::<f32>() / (self.samples.len() as f32) < MIN_HIDDEN {
            self.on = false;
            self.off_frames = 0;
            self.samples.clear();
        }
    }

    /// Whether the culling is on now.
    pub fn is_on(&self) -> bool {
        self.on
    }
}

/// What the frames have shown (the sums over the results read so far, and the last one).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OccStats {
    /// Passes the culling served, and the results read.
    pub passes: u64,
    pub results: u64,
    /// Sums of the results: sections drawn first (list A), candidates (list B), candidates that were visible (list C), and the quads of each.
    pub first: u64,
    pub candidates: u64,
    pub visible: u64,
    pub quads_first: u64,
    pub quads_candidates: u64,
    pub quads_visible: u64,
    /// The last result.
    pub last_first: u32,
    pub last_candidates: u32,
    pub last_visible: u32,
    pub last_quads_first: u32,
    pub last_quads_candidates: u32,
    pub last_quads_visible: u32,
    /// The controller says the culling is on.
    pub on: bool,

}

impl OccStats {
    /// Quads the culling left out of the draw, of all the quads the passes listed (0..=1; 0 without a result).
    pub fn hidden_share(&self) -> f64 {
        let total = self.quads_first + self.quads_candidates;
        if total == 0 {
            return 0.0;
        }
        self.quads_candidates.saturating_sub(self.quads_visible) as f64 / total as f64
    }
}

/// What a recorded pass needs afterwards (the draws of the boxes, the resolve).
#[derive(Debug, Clone, Copy)]
pub struct OccPass {
    set: vk::DescriptorSet,
    ctl: vk::Buffer,
    readback: vk::Buffer,
    /// List A, the sections drawn first, and list C, the candidates that were visible: `cap` entries each, the tail `0xFFFF_FFFF`.
    pub list_a: vk::Buffer,
    pub list_c: vk::Buffer,
    pub cap: u32,
    /// The seen sections are tested again this frame.
    pub retest: bool,
    box_pipeline: vk::Pipeline,
    uniform_at: [u32; 2],
}

/// What an opaque pass keeps from its recording for its draws: the culling's handles and the prepared compute pass of phase 2.
#[derive(Debug, Clone, Copy)]
pub struct OccPlan {
    pub pass: OccPass,
    pub phase2: super::gpucull::Prepared,
}

#[derive(Default)]
struct PassRes {
    list_in: Option<Buf>,
    list_a: Option<Buf>,
    list_b: Option<Buf>,
    list_c: Option<Buf>,
    boxes_a: Option<Buf>,
    boxes_b: Option<Buf>,
    cand_vis: Option<Buf>,
    ctl: Option<Buf>,
    readback: Option<Buf>,
    set: vk::DescriptorSet,
    /// A frame recorded into these buffers whose result has not been read.
    pending: bool,
}

#[derive(Default)]
struct SlotRes {
    uniforms: Option<Buf>,
    passes: Vec<PassRes>,
}

/// The pipelines and buffers of the culling, made at the first pass that uses it.
pub struct Occlusion {
    cs_module: vk::ShaderModule,
    box_module: vk::ShaderModule,
    set_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    split: vk::Pipeline,
    resolve: vk::Pipeline,
    box_pipelines: HashMap<(vk::Format, u32), vk::Pipeline>,
    pool: vk::DescriptorPool,
    slots: Vec<SlotRes>,
    /// One flag word per table slot: the section was seen (the last time it was tested).
    seen: Option<Buf>,
    controller: Controller,
    frame: Option<u64>,
    frame_on: bool,
    pub stats: OccStats,
}

impl Occlusion {
    pub fn new(dev: &Device) -> Result<Occlusion, VkError> {
        let mut me = Occlusion {
            cs_module: vk::ShaderModule::null(),
            box_module: vk::ShaderModule::null(),
            set_layout: vk::DescriptorSetLayout::null(),
            layout: vk::PipelineLayout::null(),
            split: vk::Pipeline::null(),
            resolve: vk::Pipeline::null(),
            box_pipelines: HashMap::new(),
            pool: vk::DescriptorPool::null(),
            slots: Vec::new(),
            seen: None,
            controller: Controller::default(),
            frame: None,
            frame_on: false,
            stats: OccStats::default(),
        };
        if let Err(e) = me.init(dev) {
            me.destroy(dev);
            return Err(e);
        }
        Ok(me)
    }

    fn init(&mut self, dev: &Device) -> Result<(), VkError> {
        let d = dev.raw();
        let module = |words: Vec<u32>| unsafe { d.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&words), None) }.ctx("vkCreateShaderModule");
        self.cs_module = module(crate::shaders::terrain_occlude_spirv())?;
        self.box_module = module(crate::shaders::terrain_occlude_box_spirv())?;
        let stages = vk::ShaderStageFlags::COMPUTE | vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT;
        let mut bindings: Vec<vk::DescriptorSetLayoutBinding> =
            (0..10).map(|b| vk::DescriptorSetLayoutBinding::default().binding(b).descriptor_type(vk::DescriptorType::STORAGE_BUFFER).descriptor_count(1).stage_flags(stages)).collect();
        bindings.push(vk::DescriptorSetLayoutBinding::default().binding(10).descriptor_type(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC).descriptor_count(1).stage_flags(stages));
        self.set_layout = unsafe { d.create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings), None) }.ctx("vkCreateDescriptorSetLayout")?;
        let layouts = [self.set_layout];
        self.layout = unsafe { d.create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default().set_layouts(&layouts), None) }.ctx("vkCreatePipelineLayout")?;
        let compute = |entry: &'static std::ffi::CStr| -> Result<vk::Pipeline, VkError> {
            let stage = vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::COMPUTE).module(self.cs_module).name(entry);
            let info = [vk::ComputePipelineCreateInfo::default().stage(stage).layout(self.layout)];
            Ok(unsafe { d.create_compute_pipelines(dev.pipeline_cache(), &info, None) }.map_err(|(_, e)| VkError::Vk("vkCreateComputePipelines", e))?[0])
        };
        self.split = compute(c"cs_split")?;
        self.resolve = compute(c"cs_resolve")?;
        let max_sets = (MAX_PASSES * 4) as u32;
        let sizes = [
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::STORAGE_BUFFER).descriptor_count(10 * max_sets),
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC).descriptor_count(max_sets),
        ];
        self.pool = unsafe { d.create_descriptor_pool(&vk::DescriptorPoolCreateInfo::default().max_sets(max_sets).pool_sizes(&sizes), None) }.ctx("vkCreateDescriptorPool")?;
        Ok(())
    }

    /// Whether this frame's pass uses the culling, and then whether the seen sections are retested. `list_len` is the sections the pass lists.
    pub fn decide(&mut self, frame: u64, mode: OcclusionMode, list_len: usize) -> Option<bool> {
        match mode {
            OcclusionMode::Off => return None,
            OcclusionMode::Auto if list_len < min_list() => return None,
            _ => {}
        }
        if self.frame != Some(frame) {
            self.frame = Some(frame);
            self.frame_on = mode == OcclusionMode::Always || self.controller.begin_frame();
        }
        self.stats.on = self.controller.is_on();
        self.frame_on.then_some(frame.is_multiple_of(RETEST_SEEN_EVERY))
    }

    /// The pipeline of the boxes for a target (made once; `begin_pass` makes it before the frame's scope so the scope never needs to).
    fn box_pipeline(&mut self, dev: &Device, target: &PassTarget) -> Result<vk::Pipeline, VkError> {
        let key = (target.color_format, target.samples.as_raw());
        if let Some(p) = self.box_pipelines.get(&key) {
            return Ok(*p);
        }
        let stages = [
            vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::VERTEX).module(self.box_module).name(c"vs_box"),
            vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::FRAGMENT).module(self.box_module).name(c"fs_box"),
        ];
        let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
        let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default().topology(vk::PrimitiveTopology::TRIANGLE_LIST);
        let viewport = vk::PipelineViewportStateCreateInfo::default().viewport_count(1).scissor_count(1);
        let raster = vk::PipelineRasterizationStateCreateInfo::default().polygon_mode(vk::PolygonMode::FILL).cull_mode(vk::CullModeFlags::NONE).front_face(vk::FrontFace::COUNTER_CLOCKWISE).line_width(1.0);
        let multisample = vk::PipelineMultisampleStateCreateInfo::default().rasterization_samples(target.samples);
        // the terrain's test (`glDepthFunc(GL_LEQUAL)` under reverse-Z), and nothing is written
        let depth = vk::PipelineDepthStencilStateCreateInfo::default().depth_test_enable(true).depth_write_enable(false).depth_compare_op(vk::CompareOp::GREATER_OR_EQUAL);
        let blend_att = [vk::PipelineColorBlendAttachmentState::default().blend_enable(false).color_write_mask(vk::ColorComponentFlags::empty())];
        let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_att);
        let dynamic_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
        let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);
        let formats = [target.color_format];
        let mut rendering = vk::PipelineRenderingCreateInfo::default().color_attachment_formats(&formats).depth_attachment_format(crate::frame::DEPTH_FORMAT);
        let info = [vk::GraphicsPipelineCreateInfo::default()
            .push_next(&mut rendering)
            .stages(&stages)
            .vertex_input_state(&vertex_input)
            .input_assembly_state(&input_assembly)
            .viewport_state(&viewport)
            .rasterization_state(&raster)
            .multisample_state(&multisample)
            .depth_stencil_state(&depth)
            .color_blend_state(&blend)
            .dynamic_state(&dynamic)
            .layout(self.layout)];
        let p = unsafe { dev.raw().create_graphics_pipelines(dev.pipeline_cache(), &info, None) }.map_err(|(_, e)| VkError::Vk("vkCreateGraphicsPipelines", e))?[0];
        self.box_pipelines.insert(key, p);
        Ok(p)
    }

    /// The result of the frame that last used pass `index` of frame slot `slot`, if it has not been read: feeds the controller and the statistics.
    fn harvest(&mut self, dev: &Device, slot: usize, index: usize) {
        let Some(p) = self.slots.get_mut(slot).and_then(|s| s.passes.get_mut(index)) else { return };
        if !std::mem::take(&mut p.pending) {
            return;
        }
        // (device writes are visible to the host only after an invalidate on non-coherent memory; without it the host read stale zeros
        // for ever and Auto mode starved)
        if let Some(b) = p.readback.as_ref() {
            b.invalidate(dev);
        }
        let Some(m) = p.readback.as_mut().and_then(Buf::mapped) else { return };
        let word = |m: &[u8], i: usize| u32::from_le_bytes(m[i * 4..i * 4 + 4].try_into().unwrap_or_default());
        let (n_b, n_a, n_c) = (word(m, 5), word(m, 8), word(m, 9));
        let (qa, qb, qc) = (word(m, 10), word(m, 11), word(m, 12));
        m.fill(0);
        // (flushed, so that on non-coherent memory the next frame's copy is not mistaken for a stale result)
        if let Some(b) = p.readback.as_ref() {
            b.flush(dev);
        }
        if qa == 0 && qb == 0 {
            // (the frame did not get as far as the copy)
            return;
        }
        let s = &mut self.stats;
        s.results += 1;
        s.first += u64::from(n_a);
        s.candidates += u64::from(n_b);
        s.visible += u64::from(n_c);
        s.quads_first += u64::from(qa);
        s.quads_candidates += u64::from(qb);
        s.quads_visible += u64::from(qc);
        (s.last_first, s.last_candidates, s.last_visible) = (n_a, n_b, n_c);

        (s.last_quads_first, s.last_quads_candidates, s.last_quads_visible) = (qa, qb, qc);
        self.controller.observe(u64::from(qb.saturating_sub(qc)), u64::from(qa) + u64::from(qb));
        self.stats.on = self.controller.is_on();
    }

    /// Makes the buffers of the pass, writes its inputs and records the split into `cmd` (outside any rendering scope). Returns what the draws need and the
    /// `seen` buffer a growth replaced (the caller retires it: frames in flight may still read it).
    #[allow(clippy::too_many_arguments)]
    pub fn begin_pass(
        &mut self,
        dev: &Device,
        cmd: vk::CommandBuffer,
        slot: usize,
        index: usize,
        target: &PassTarget,
        cull_table: vk::Buffer,
        cull: &CullPass,
        clip: &[f32; 16],
        list: &[u32],
        retest: bool,
        table_entries: usize,
    ) -> Result<(OccPass, Option<Buf>), VkError> {
        self.harvest(dev, slot, index);
        let box_pipeline = self.box_pipeline(dev, target)?;
        let cap = list.len().max(1);
        // the flags: one word per table slot, all clear when the buffer is new
        let seen_bytes = (table_entries.max(1) * 4) as u64;
        let mut old_seen = None;
        let mut seen_new = false;
        if self.seen.as_ref().is_none_or(|b| b.size < seen_bytes) {
            let next = Buf::new(dev, "terrain occlusion seen", seen_bytes, vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST, MemoryLocation::GpuOnly)?;
            old_seen = self.seen.replace(next);
            seen_new = true;
        }
        let seen = self.seen.as_ref().map_or(vk::Buffer::null(), |b| b.buffer);
        let seen_size = self.seen.as_ref().map_or(0, |b| b.size);
        while self.slots.len() <= slot {
            self.slots.push(SlotRes::default());
        }
        let s = &mut self.slots[slot];
        GpuCull::ensure(&mut s.uniforms, dev, "terrain occlusion uniforms", BLOCK_STRIDE * 2 * MAX_PASSES as u64, vk::BufferUsageFlags::UNIFORM_BUFFER, MemoryLocation::CpuToGpu)?;
        while s.passes.len() <= index {
            s.passes.push(PassRes::default());
        }
        let gpu_only = |extra: vk::BufferUsageFlags| vk::BufferUsageFlags::STORAGE_BUFFER | extra;
        let n = cap as u64;
        let p = &mut s.passes[index];
        GpuCull::ensure(&mut p.list_in, dev, "terrain occlusion list", n * 4, gpu_only(vk::BufferUsageFlags::empty()), MemoryLocation::CpuToGpu)?;
        GpuCull::ensure(&mut p.list_a, dev, "terrain occlusion list A", n * 4, gpu_only(vk::BufferUsageFlags::TRANSFER_DST), MemoryLocation::GpuOnly)?;
        GpuCull::ensure(&mut p.list_b, dev, "terrain occlusion list B", n * 4, gpu_only(vk::BufferUsageFlags::empty()), MemoryLocation::GpuOnly)?;
        GpuCull::ensure(&mut p.list_c, dev, "terrain occlusion list C", n * 4, gpu_only(vk::BufferUsageFlags::TRANSFER_DST), MemoryLocation::GpuOnly)?;
        GpuCull::ensure(&mut p.boxes_a, dev, "terrain occlusion boxes A", n * BOX_BYTES, gpu_only(vk::BufferUsageFlags::empty()), MemoryLocation::GpuOnly)?;
        GpuCull::ensure(&mut p.boxes_b, dev, "terrain occlusion boxes B", n * BOX_BYTES, gpu_only(vk::BufferUsageFlags::empty()), MemoryLocation::GpuOnly)?;
        GpuCull::ensure(&mut p.cand_vis, dev, "terrain occlusion flags", n * 4, gpu_only(vk::BufferUsageFlags::TRANSFER_DST), MemoryLocation::GpuOnly)?;
        GpuCull::ensure(
            &mut p.ctl,
            dev,
            "terrain occlusion control",
            CTL_BYTES,
            gpu_only(vk::BufferUsageFlags::INDIRECT_BUFFER | vk::BufferUsageFlags::TRANSFER_DST | vk::BufferUsageFlags::TRANSFER_SRC),
            MemoryLocation::GpuOnly,
        )?;
        if p.readback.is_none() {
            let mut b = Buf::new(dev, "terrain occlusion result", CTL_BYTES, vk::BufferUsageFlags::TRANSFER_DST, MemoryLocation::GpuToCpu)?;
            if let Some(m) = b.mapped() {
                m.fill(0);
            }
            p.readback = Some(b);
        }
        // the host-written inputs: the list and the two uniform blocks
        if let Some(m) = p.list_in.as_mut().and_then(Buf::mapped) {
            for (i, v) in list.iter().enumerate() {
                m[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
        let uniform_base = index as u64 * 2 * BLOCK_STRIDE;
        if let Some(m) = s.uniforms.as_mut().and_then(Buf::mapped) {
            for mode in 0..2u32 {
                let block = uniform_block(cull, clip, retest, mode);
                let at = (uniform_base + u64::from(mode) * BLOCK_STRIDE) as usize;
                m[at..at + UNIFORM_BYTES].copy_from_slice(&block);
            }
        }
        if let Some(b) = s.uniforms.as_ref() {
            b.flush(dev);
        }
        let p = &mut s.passes[index];
        if let Some(b) = p.list_in.as_ref() {
            b.flush(dev);
        }
        // the descriptor set
        if p.set == vk::DescriptorSet::null() {
            let layouts = [self.set_layout];
            let sets = unsafe { dev.raw().allocate_descriptor_sets(&vk::DescriptorSetAllocateInfo::default().descriptor_pool(self.pool).set_layouts(&layouts)) }.ctx("vkAllocateDescriptorSets")?;
            p.set = sets[0];
        }
        let handle = |b: &Option<Buf>| b.as_ref().map_or(vk::Buffer::null(), |b| b.buffer);
        let storage = [
            cull_table,
            handle(&p.list_in),
            seen,
            handle(&p.list_a),
            handle(&p.list_b),
            handle(&p.list_c),
            handle(&p.boxes_a),
            handle(&p.boxes_b),
            handle(&p.ctl),
            handle(&p.cand_vis),
        ];
        {
            let infos: Vec<[vk::DescriptorBufferInfo; 1]> = storage.iter().map(|&b| [vk::DescriptorBufferInfo::default().buffer(b).range(vk::WHOLE_SIZE)]).collect();
            let uniform_info = [vk::DescriptorBufferInfo::default().buffer(s.uniforms.as_ref().map_or(vk::Buffer::null(), |b| b.buffer)).range(UNIFORM_BYTES as u64)];
            let mut writes = Vec::with_capacity(11);
            for (i, w) in infos.iter().enumerate() {
                writes.push(vk::WriteDescriptorSet::default().dst_set(p.set).dst_binding(i as u32).descriptor_type(vk::DescriptorType::STORAGE_BUFFER).buffer_info(w));
            }
            writes.push(vk::WriteDescriptorSet::default().dst_set(p.set).dst_binding(10).descriptor_type(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC).buffer_info(&uniform_info));
            unsafe { dev.raw().update_descriptor_sets(&writes, &[]) };
        }
        let out = OccPass {
            set: p.set,
            ctl: handle(&p.ctl),
            readback: handle(&p.readback),
            list_a: handle(&p.list_a),
            list_c: handle(&p.list_c),
            cap: cap as u32,
            retest,
            box_pipeline,
            uniform_at: [uniform_base as u32, (uniform_base + BLOCK_STRIDE) as u32],
        };
        p.pending = true;
        // record: the clears, then the split
        let d = dev.raw();
        unsafe {
            d.cmd_fill_buffer(cmd, out.list_a, 0, n * 4, u32::MAX);
            d.cmd_fill_buffer(cmd, out.list_c, 0, n * 4, u32::MAX);
            d.cmd_fill_buffer(cmd, handle(&p.cand_vis), 0, n * 4, 0);
            if seen_new {
                d.cmd_fill_buffer(cmd, seen, 0, seen_size, 0);
            }
            let ctl_bytes: Vec<u8> = CTL_INIT.iter().flat_map(|w| w.to_le_bytes()).collect();
            d.cmd_update_buffer(cmd, out.ctl, 0, &ctl_bytes);
            // (the last frame's flags, written by its boxes and its resolve, are read here)
            let before = vk::MemoryBarrier::default()
                .src_access_mask(vk::AccessFlags::TRANSFER_WRITE | vk::AccessFlags::HOST_WRITE | vk::AccessFlags::SHADER_WRITE)
                .dst_access_mask(vk::AccessFlags::SHADER_READ | vk::AccessFlags::SHADER_WRITE);
            d.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TRANSFER | vk::PipelineStageFlags::HOST | vk::PipelineStageFlags::COMPUTE_SHADER | vk::PipelineStageFlags::FRAGMENT_SHADER,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::DependencyFlags::empty(),
                &[before],
                &[],
                &[],
            );
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, self.split);
            d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::COMPUTE, self.layout, 0, &[out.set], &[out.uniform_at[0]]);
            d.cmd_dispatch(cmd, (list.len() as u32).div_ceil(super::gpucull::GROUP_SIZE).max(1), 1, 1);
            // the lists for the next compute pass, and the boxes, the flags and the draw commands for the raster later
            let after = vk::MemoryBarrier::default()
                .src_access_mask(vk::AccessFlags::TRANSFER_WRITE | vk::AccessFlags::SHADER_WRITE)
                .dst_access_mask(vk::AccessFlags::SHADER_READ | vk::AccessFlags::SHADER_WRITE | vk::AccessFlags::INDIRECT_COMMAND_READ);
            d.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TRANSFER | vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::PipelineStageFlags::COMPUTE_SHADER | vk::PipelineStageFlags::DRAW_INDIRECT | vk::PipelineStageFlags::VERTEX_SHADER | vk::PipelineStageFlags::FRAGMENT_SHADER,
                vk::DependencyFlags::empty(),
                &[after],
                &[],
                &[],
            );
        }
        self.stats.passes += 1;
        Ok((out, old_seen))
    }

    /// Draws the boxes of one set (`retest` false: the candidates, true: the seen sections) into the open rendering scope, against the depth there.
    pub fn draw_boxes(&self, dev: &Device, cmd: vk::CommandBuffer, o: &OccPass, retest: bool, viewport: vk::Viewport, scissor: vk::Rect2D) {
        let d = dev.raw();
        unsafe {
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, o.box_pipeline);
            d.cmd_set_viewport(cmd, 0, &[viewport]);
            d.cmd_set_scissor(cmd, 0, &[scissor]);
            d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, self.layout, 0, &[o.set], &[o.uniform_at[usize::from(retest)]]);
            // (an indirect draw with a count: on Mesa's lavapipe a plain `vkCmdDrawIndirect` that follows the terrain's count draws draws nothing, the same
            // fault `emit` in renderer.rs works round; the count, 1, is word 14 of the control buffer)
            d.cmd_draw_indirect_count(cmd, o.ctl, if retest { 0 } else { 16 }, o.ctl, 56, 1, 16);
        }
    }

    /// Records the resolve into `cmd` (outside any rendering scope, after the boxes of the candidates): list C, the seen flags, and the copy of the result.
    pub fn resolve(&self, dev: &Device, cmd: vk::CommandBuffer, o: &OccPass) {
        let d = dev.raw();
        let attachments = vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS | vk::PipelineStageFlags::LATE_FRAGMENT_TESTS | vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT;
        unsafe {
            // what the boxes and phase 1 wrote reaches the compute pass, and the next scope (it loads the attachments the last one stored)
            let b1 = vk::MemoryBarrier::default()
                .src_access_mask(vk::AccessFlags::SHADER_WRITE | vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE | vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
                .dst_access_mask(
                    vk::AccessFlags::SHADER_READ
                        | vk::AccessFlags::SHADER_WRITE
                        | vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_READ
                        | vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE
                        | vk::AccessFlags::COLOR_ATTACHMENT_READ
                        | vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
                );
            d.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::FRAGMENT_SHADER | attachments,
                vk::PipelineStageFlags::COMPUTE_SHADER | attachments,
                vk::DependencyFlags::empty(),
                &[b1],
                &[],
                &[],
            );
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, self.resolve);
            d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::COMPUTE, self.layout, 0, &[o.set], &[o.uniform_at[0]]);
            d.cmd_dispatch(cmd, o.cap.div_ceil(super::gpucull::GROUP_SIZE).max(1), 1, 1);
            let b2 = vk::MemoryBarrier::default()
                .src_access_mask(vk::AccessFlags::SHADER_WRITE)
                .dst_access_mask(vk::AccessFlags::SHADER_READ | vk::AccessFlags::SHADER_WRITE | vk::AccessFlags::TRANSFER_READ);
            d.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::PipelineStageFlags::COMPUTE_SHADER | vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[b2],
                &[],
                &[],
            );
            d.cmd_copy_buffer(cmd, o.ctl, o.readback, &[vk::BufferCopy::default().size(CTL_BYTES)]);
            let b3 = vk::MemoryBarrier::default().src_access_mask(vk::AccessFlags::TRANSFER_WRITE).dst_access_mask(vk::AccessFlags::HOST_READ);
            d.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::TRANSFER, vk::PipelineStageFlags::HOST, vk::DependencyFlags::empty(), &[b3], &[], &[]);
        }
    }

    /// Frees every Vulkan object (the device is idle or the frames are done).
    pub fn destroy(&mut self, dev: &Device) {
        let d = dev.raw();
        for s in &mut self.slots {
            if let Some(b) = s.uniforms.as_mut() {
                b.destroy(dev);
            }
            for p in &mut s.passes {
                for b in [&mut p.list_in, &mut p.list_a, &mut p.list_b, &mut p.list_c, &mut p.boxes_a, &mut p.boxes_b, &mut p.cand_vis, &mut p.ctl, &mut p.readback].into_iter().flatten() {
                    b.destroy(dev);
                }
            }
        }
        self.slots.clear();
        if let Some(mut b) = self.seen.take() {
            b.destroy(dev);
        }
        unsafe {
            for (_, p) in self.box_pipelines.drain() {
                d.destroy_pipeline(p, None);
            }
            if self.pool != vk::DescriptorPool::null() {
                d.destroy_descriptor_pool(self.pool, None);
            }
            for p in [self.split, self.resolve] {
                if p != vk::Pipeline::null() {
                    d.destroy_pipeline(p, None);
                }
            }
            if self.layout != vk::PipelineLayout::null() {
                d.destroy_pipeline_layout(self.layout, None);
            }
            if self.set_layout != vk::DescriptorSetLayout::null() {
                d.destroy_descriptor_set_layout(self.set_layout, None);
            }
            for m in [self.cs_module, self.box_module] {
                if m != vk::ShaderModule::null() {
                    d.destroy_shader_module(m, None);
                }
            }
        }
        self.pool = vk::DescriptorPool::null();
        self.split = vk::Pipeline::null();
        self.resolve = vk::Pipeline::null();
        self.layout = vk::PipelineLayout::null();
        self.set_layout = vk::DescriptorSetLayout::null();
        self.cs_module = vk::ShaderModule::null();
        self.box_module = vk::ShaderModule::null();
    }
}

/// One uniform block (`OccPass` of the shaders). `mode` is the box set the raster reads: 0 the candidates, 1 the seen sections.
pub fn uniform_block(cull: &CullPass, clip: &[f32; 16], retest: bool, mode: u32) -> [u8; UNIFORM_BYTES] {
    let mut b = [0u8; UNIFORM_BYTES];
    b[..super::gpucull::UNIFORM_BYTES].copy_from_slice(&cull.to_bytes());
    for (i, v) in clip.iter().enumerate() {
        b[160 + i * 4..164 + i * 4].copy_from_slice(&v.to_le_bytes());
    }
    for (i, v) in [EXPAND, SCREEN_SHARE, 0.0, 0.0].iter().enumerate() {
        b[224 + i * 4..228 + i * 4].copy_from_slice(&v.to_le_bytes());
    }
    for (i, v) in [u32::from(retest), mode, 0, 0].iter().enumerate() {
        b[240 + i * 4..244 + i * 4].copy_from_slice(&v.to_le_bytes());
    }
    b
}

/// The clip matrix the shaders project the boxes with: the terrain's reverse-Z projection * model-view, for positions relative to the camera.
pub fn clip_of(params: &pass::PassParams) -> [f32; 16] {
    pass::clip_matrix(&params.proj, &params.model_view)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(c: &mut Controller, frames: usize, hidden: u64, total: u64) {
        for _ in 0..frames {
            assert!(c.begin_frame() || !c.is_on());
            c.observe(hidden, total);
        }
    }

    #[test]
    fn it_stays_on_while_it_hides_enough() {
        let mut c = Controller::default();
        run(&mut c, 40, 30, 100);
        assert!(c.is_on());
    }

    #[test]
    fn it_goes_off_when_it_hides_under_a_tenth_and_probes_again_after_64_frames() {
        let mut c = Controller::default();
        // (two results are ignored, then four make the verdict)
        for _ in 0..6 {
            c.observe(5, 100);
        }
        assert!(!c.is_on());
        // off: the frames do not use it until the probe
        let mut frames_off = 0;
        while !c.begin_frame() {
            frames_off += 1;
            assert!(frames_off < 100);
        }
        assert_eq!(frames_off, PROBE_EVERY as usize - 1);
        assert!(c.is_on());
    }

    #[test]
    fn the_first_results_after_it_comes_on_are_ignored() {
        let mut c = Controller::default();
        // two empty frames while the flags are made, then good ones: not off
        c.observe(0, 100);
        c.observe(0, 100);
        run(&mut c, 10, 40, 100);
        assert!(c.is_on());
    }

    #[test]
    fn a_result_that_arrives_after_it_went_off_changes_nothing() {
        let mut c = Controller::default();
        run(&mut c, 12, 0, 100);
        assert!(!c.is_on());
        c.observe(90, 100);
        assert!(!c.is_on());
    }

    #[test]
    fn an_empty_result_is_no_evidence() {
        let mut c = Controller::default();
        run(&mut c, 30, 0, 0);
        assert!(c.is_on());
    }

    #[test]
    fn the_uniform_block_has_the_shaders_layout() {
        let cull = CullPass {
            planes: [[0.0; 4]; 6],
            cam_floor: [0; 3],
            cam_frac: [0.0; 3],
            eye: None,
            list_len: 7,
            lod: 0,
            index_quads: 9,
            layer: 0,
            buckets: 0..13,
        };
        let mut clip = [0.0f32; 16];
        clip[0] = 2.5;
        clip[15] = -1.0;
        let b = uniform_block(&cull, &clip, true, 1);
        let f = |at: usize| f32::from_le_bytes(b[at..at + 4].try_into().unwrap());
        let u = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
        assert_eq!(u(144), 7, "the list length");
        assert_eq!(u(152), 9, "the quads the index buffer covers");
        assert_eq!(f(160), 2.5);
        assert_eq!(f(160 + 60), -1.0);
        assert_eq!((f(224), f(228)), (EXPAND, SCREEN_SHARE));
        assert_eq!((u(240), u(244)), (1, 1));
        assert_eq!(UNIFORM_BYTES as u64, BLOCK_STRIDE);
    }

    #[test]
    fn the_hidden_share_counts_the_quads_the_candidates_lost() {
        let s = OccStats { quads_first: 600, quads_candidates: 400, quads_visible: 150, ..OccStats::default() };
        assert!((s.hidden_share() - 0.25).abs() < 1e-9);
        assert_eq!(OccStats::default().hidden_share(), 0.0);
    }
}
