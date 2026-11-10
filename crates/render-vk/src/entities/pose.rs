//! E2: GPU entity posing (`vk_gpu_pose`, `docs/extensions/perf/E2-GPU-POSE-PLAN.md`). The render thread stops multiplying part matrices: the ops of a
//! model region go to the frame's pose tape ([`super::tape`]), the instance record of each part carries the tape index of its matrix, and one compute
//! dispatch recorded into the frame's upload command buffer fills the rows and the normal matrix of every tagged record before the frame's draws.
//!
//! - [`Pose`] (CPU, no Vulkan): the region's state on the tape. At the outermost region's begin the switch is read; a region finishes as it began. The
//!   *root track*: while no `push` is open the ops are also applied to the CPU stack (`PartMatrices`, a few translates), so the matrix the region writes back to
//!   the emulator at its end is the very bits the CPU path leaves, and a push starts a new tape chain from a literal copy of that matrix (chains stay
//!   short). Inside a push the CPU does no arithmetic. A non-finite argument leaves the tape for the rest of the region: the stack is rebuilt with the
//!   evaluator and the CPU goes on.
//! - A part drawn on the tape is a tagged record ([`super::instance::write_tagged`]); a draw whose state is not batchable, or whose chain is longer than the
//!   shader takes, is evaluated by the CPU ([`super::tape::Tape::eval`], the same bits as the CPU path) and written whole.
//! - [`PoseGpu`] (Vulkan): the pipeline, its sets, and [`Inner::pose_dispatch`] (before every submit of the frame: `end_frame`, the mid-frame read-back).
//!   A failed dispatch expands every tagged record of the frame on the CPU with the evaluator, so no tagged record ever reaches a draw.
//! - Check mode (`MC_GFX_VK_GPU_POSE_CHECK=1`): the CPU also computes today's record of every tagged part; when the slot's frame is done the two are
//!   compared (rows in ulps, the normal matrix in absolute error) and the figures printed; a row over 4 ulp or a normal over 1e-5 panics.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Arc;

use ash::vk;

use super::instance::{Instance, INSTANCE_SIZE};
use super::mstack::{PartMatrices, RegionOp, LIMIT};
use super::tape::{Tape, NONE, TAG};
use crate::device::Device;
use crate::emu::matrix::Mat4;
use crate::emu::Inner;
use crate::error::{VkCtx, VkError};

/// `vk_gpu_pose` (the client sets it at start and live; `MC_EMU_GPU_POSE=0|1`, the bench tools' variable, wins).
static ENABLED: AtomicBool = AtomicBool::new(false);
/// 0: not read yet, 1: off, 2: on (`MC_GFX_VK_GPU_POSE_CHECK`).
static CHECK: AtomicU8 = AtomicU8::new(0);

pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

/// What the client chose for `vk_gpu_pose`, at start and live; `MC_EMU_GPU_POSE=0|1` wins.
pub fn set_request(on: bool) {
    let env = match std::env::var("MC_EMU_GPU_POSE").ok().as_deref().map(str::trim) {
        Some("0") => Some(false),
        Some("1") => Some(true),
        _ => None,
    };
    set_enabled(env.unwrap_or(on));
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// Parts drawn as tagged records since the start (`MC_GFX_DIFF=vk_gpu_pose` shows that the switch did something).
static TAGGED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn tagged_parts() -> u64 {
    TAGGED.load(Ordering::Relaxed)
}

/// One part was drawn as a tagged record.
#[inline]
pub(crate) fn count_tagged() {
    TAGGED.store(TAGGED.load(Ordering::Relaxed) + 1, Ordering::Relaxed);
}

/// Check mode (see the module comment).
pub fn check_enabled() -> bool {
    match CHECK.load(Ordering::Relaxed) {
        0 => {
            let on = std::env::var("MC_GFX_VK_GPU_POSE_CHECK").is_ok_and(|v| v.trim() == "1");
            CHECK.store(if on { 2 } else { 1 }, Ordering::Relaxed);
            on
        }
        v => v == 2,
    }
}

/// Forces check mode on or off (the tests; the environment variable is read otherwise).
pub fn set_check(on: bool) {
    CHECK.store(if on { 2 } else { 1 }, Ordering::Relaxed);
}

impl crate::emu::Emu {
    /// The figures of check mode so far (the tests).
    pub fn pose_check_stats(&self) -> CheckStats {
        self.run(|| 0, |i| i.ent.pose.stats)
    }
}

/// The buckets of the chain-length histogram (ops between a literal and a part), and their labels.
pub const HIST_LABELS: [&str; 12] = ["0", "1", "2", "3", "4", "5-6", "7-8", "9-12", "13-16", "17-24", "25-32", ">32"];

pub fn hist_bucket(len: u32) -> usize {
    match len {
        0..=4 => len as usize,
        5..=6 => 5,
        7..=8 => 6,
        9..=12 => 7,
        13..=16 => 8,
        17..=24 => 9,
        25..=32 => 10,
        _ => 11,
    }
}

/// A range of instance records (one batch's) in a ring chunk that holds tagged ones.
#[derive(Clone, Copy, Debug)]
pub struct Range {
    pub buffer: vk::Buffer,
    /// The first record's index in the chunk (`byte offset / 128`) and how many follow.
    pub first: u32,
    pub count: u32,
    /// The first record's address (the ring is mapped for the frame's length; an address, not a pointer, so the emulator stays `Send`).
    pub addr: usize,
}

/// What the CPU computed for a tagged record in check mode, and where the record is.
struct CheckRec {
    addr: usize,
    expected: [u32; 24],
}

/// The figures of check mode.
#[derive(Default, Clone, Copy, Debug)]
pub struct CheckStats {
    pub records: u64,
    pub max_row_ulp: u64,
    pub max_nrm_abs: f32,
    pub differing_words: u64,
    pub unexpanded: u64,
}

/// The pose state of the native entity path (a field of [`super::EntityState`]).
pub struct Pose {
    pub tape: Tape,
    on: bool,
    /// Per stack level (`len` entries): the tape node of its matrix and the ops since its literal. Level 0 is the root track: its node is [`NONE`] (the matrix
    /// is the CPU stack's) and `root` caches the literal made of it.
    levels: [u32; LIMIT],
    lens: [u32; LIMIT],
    len: usize,
    root: u32,
    /// Ranges of the frame's batches that hold tagged records, not yet expanded.
    pub ranges: Vec<Range>,
    /// Tagged records in the batch being built, and (check mode) the CPU's records of them by index in the batch.
    pub batch_tagged: u32,
    pub pending_check: Vec<(u32, [u32; 24])>,
    check: Vec<Vec<CheckRec>>,
    pub stats: CheckStats,
    check_frames: u32,
    /// 0: not tried, 1: the pipeline is ready, 2: off for the session.
    gpu_state: u8,
    pub gpu: Option<PoseGpu>,
}

impl Default for Pose {
    fn default() -> Self {
        Pose::new()
    }
}

/// `m`'s op applied to the CPU stack (what the region does without the tape).
fn apply_cpu(m: &mut PartMatrices, op: RegionOp) {
    match op {
        RegionOp::Push => m.push(),
        RegionOp::Pop => m.pop(),
        RegionOp::Translate(x, y, z) => m.translate(x, y, z),
        RegionOp::Rotate(a, x, y, z) => m.rotate(a, x, y, z),
        RegionOp::Scale(x, y, z) => m.scale(x, y, z),
        RegionOp::Begin | RegionOp::End | RegionOp::Draw(_) => unreachable!("not a matrix op"),
    }
}

impl Pose {
    pub fn new() -> Pose {
        Pose {
            tape: Tape::default(),
            on: false,
            levels: [NONE; LIMIT],
            lens: [0; LIMIT],
            len: 1,
            root: NONE,
            ranges: Vec::new(),
            batch_tagged: 0,
            pending_check: Vec::new(),
            check: Vec::new(),
            stats: CheckStats::default(),
            check_frames: 0,
            gpu_state: 0,
            gpu: None,
        }
    }

    /// Whether the region in progress is on the tape.
    #[inline]
    pub fn is_on(&self) -> bool {
        self.on
    }

    /// The outermost region opens on `m` (already entered): on the tape when `want` and the base is affine and finite.
    pub fn open(&mut self, m: &PartMatrices, want: bool) {
        self.on = want && m.is_affine();
        self.len = 1;
        self.levels[0] = NONE;
        self.lens[0] = 0;
        self.root = NONE;
    }

    /// The outermost region closes (`m` has left it). Panics, as the CPU stack does, when a `push` was left open.
    pub fn close(&mut self) {
        if self.on {
            assert_eq!(self.len, 1, "a native matrix region ended with {} unmatched push(es)", self.len - 1);
        }
        self.on = false;
        self.len = 1;
    }

    /// The node of the matrix on top: the literal of the root track while no push is open.
    fn top_node(&mut self, m: &PartMatrices) -> u32 {
        if self.len == 1 {
            if self.root == NONE {
                self.root = self.tape.literal(m.top());
            }
            self.root
        } else {
            self.levels[self.len - 1]
        }
    }

    /// The node and the chain length of a part drawn now (`None` off the tape).
    pub fn draw_node(&mut self, m: &PartMatrices) -> Option<(u32, u32)> {
        if !self.on {
            return None;
        }
        let node = self.top_node(m);
        Some((node, if self.len == 1 { 0 } else { self.lens[self.len - 1] }))
    }

    /// Leaves the tape for the rest of the region: the CPU stack is rebuilt from the tape's nodes.
    fn leave_tape(&mut self, m: &mut PartMatrices) {
        debug_assert!(self.on);
        let mut mats = Vec::with_capacity(self.len);
        mats.push(*m.top());
        for l in 1..self.len {
            mats.push(self.tape.eval(self.levels[l]));
        }
        m.restore(&mats);
        self.on = false;
        self.len = 1;
    }

    /// One of the five matrix ops of a region (`Push`, `Pop`, `Translate`, `Rotate`, `Scale`), on the tape when the region is, else on `m`.
    pub fn op(&mut self, m: &mut PartMatrices, op: RegionOp) {
        if !self.on {
            apply_cpu(m, op);
            return;
        }
        let finite = match op {
            RegionOp::Translate(x, y, z) | RegionOp::Scale(x, y, z) => x.is_finite() && y.is_finite() && z.is_finite(),
            RegionOp::Rotate(a, x, y, z) => a.is_finite() && x.is_finite() && y.is_finite() && z.is_finite(),
            _ => true,
        };
        if !finite {
            self.leave_tape(m);
            apply_cpu(m, op);
            return;
        }
        let top = self.len - 1;
        match op {
            RegionOp::Push => {
                if self.len >= LIMIT {
                    m.overflows += 1;
                } else {
                    let (node, ops) = if self.len == 1 { (self.top_node(m), 0) } else { (self.levels[top], self.lens[top]) };
                    self.levels[self.len] = node;
                    self.lens[self.len] = ops;
                    self.len += 1;
                }
            }
            RegionOp::Pop => {
                if self.len <= 1 {
                    // (counted as the CPU stack counts it)
                    m.pop();
                } else {
                    self.len -= 1;
                }
            }
            RegionOp::Translate(x, y, z) => {
                if self.len == 1 {
                    m.translate(x, y, z);
                    self.root = NONE;
                } else {
                    self.levels[top] = self.tape.xyz(super::tape::TRANSLATE, self.levels[top], x, y, z);
                    self.lens[top] += 1;
                }
            }
            RegionOp::Scale(x, y, z) => {
                if self.len == 1 {
                    m.scale(x, y, z);
                    self.root = NONE;
                } else {
                    self.levels[top] = self.tape.xyz(super::tape::SCALE, self.levels[top], x, y, z);
                    self.lens[top] += 1;
                }
            }
            RegionOp::Rotate(a, x, y, z) => {
                if self.len == 1 {
                    m.rotate(a, x, y, z);
                    self.root = NONE;
                } else {
                    let r = m.rotation(a, x, y, z);
                    self.levels[top] = self.tape.rotate(self.levels[top], &r);
                    self.lens[top] += 1;
                }
            }
            RegionOp::Begin | RegionOp::End | RegionOp::Draw(_) => unreachable!("not a matrix op"),
        }
    }

    /// Check mode: the batch just copied to the ring (its first record at `addr`) holds the tagged records whose CPU records wait in `pending_check`.
    pub fn note_check(&mut self, slot: usize, addr: usize) {
        if self.check.len() <= slot {
            self.check.resize_with(slot + 1, Vec::new);
        }
        for (i, expected) in self.pending_check.drain(..) {
            self.check[slot].push(CheckRec { addr: addr + i as usize * INSTANCE_SIZE, expected });
        }
    }

    /// A new frame: the tape starts over, the slot's check list is compared and cleared.
    pub fn begin_frame(&mut self, slot: usize) {
        self.tape.clear();
        self.root = NONE;
        self.ranges.clear();
        self.batch_tagged = 0;
        self.pending_check.clear();
        if let Some(list) = self.check.get_mut(slot) {
            let list = std::mem::take(list);
            self.verify(&list);
        }
    }

    /// Check mode: the records of a finished frame against what the CPU computed.
    fn verify(&mut self, list: &[CheckRec]) {
        if list.is_empty() {
            return;
        }
        let mut worst_row = 0u64;
        let mut worst_nrm = 0f32;
        let mut differing = 0u64;
        let mut unexpanded = 0u64;
        for rec in list {
            // SAFETY: the address is inside a ring chunk that lives until shutdown, written by the GPU before the frame's fence signalled
            let got: &[u32] = unsafe { std::slice::from_raw_parts(rec.addr as *const u32, 24) };
            if got[23] == TAG {
                unexpanded += 1;
                continue;
            }
            for (i, (&g, &e)) in got.iter().zip(&rec.expected).enumerate() {
                if g != e {
                    differing += 1;
                }
                if i < 12 {
                    worst_row = worst_row.max(ulp_distance(g, e));
                } else {
                    worst_nrm = worst_nrm.max((f32::from_bits(g) - f32::from_bits(e)).abs());
                }
            }
        }
        let s = &mut self.stats;
        s.records += list.len() as u64;
        s.max_row_ulp = s.max_row_ulp.max(worst_row);
        s.max_nrm_abs = s.max_nrm_abs.max(worst_nrm);
        s.differing_words += differing;
        s.unexpanded += unexpanded;
        self.check_frames += 1;
        if self.check_frames % 300 == 1 || worst_row > 4 || worst_nrm > 1e-5 || unexpanded > 0 {
            let s = self.stats;
            eprintln!(
                "[gpu-pose-check] {} records in {} frames: rows max {} ulp, normals max {:.2e}, {} differing words, {} unexpanded (this frame: rows {} ulp, normals {:.2e})",
                s.records, self.check_frames, s.max_row_ulp, s.max_nrm_abs, s.differing_words, s.unexpanded, worst_row, worst_nrm
            );
        }
        assert!(unexpanded == 0, "gpu pose check: {unexpanded} tagged records were never expanded");
        assert!(worst_row <= 4, "gpu pose check: a row is {worst_row} ulp off the CPU's");
        assert!(worst_nrm <= 1e-5, "gpu pose check: a normal matrix is {worst_nrm} off the CPU's");
    }
}

/// The distance in ulps between two f32 bit patterns (0 for +0 / -0; `u64::MAX` for a NaN against a number).
fn ulp_distance(a: u32, b: u32) -> u64 {
    let (fa, fb) = (f32::from_bits(a), f32::from_bits(b));
    if fa.is_nan() || fb.is_nan() {
        return if fa.is_nan() && fb.is_nan() { 0 } else { u64::MAX };
    }
    let ord = |x: u32| -> i64 {
        if x & 0x8000_0000 != 0 {
            -i64::from(x & 0x7FFF_FFFF)
        } else {
            i64::from(x)
        }
    };
    ord(a).abs_diff(ord(b))
}

// ---- Vulkan ----

/// The compute pipeline of the expand pass and its descriptor sets.
pub struct PoseGpu {
    module: vk::ShaderModule,
    set_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    pipeline: vk::Pipeline,
    pool: vk::DescriptorPool,
    /// By (instance chunk, tape chunk).
    sets: HashMap<(u64, u64), vk::DescriptorSet>,
}

/// Bytes of the push constants: first record, count, the tape's word offset, padding.
const PUSH_BYTES: u32 = 16;
const MAX_SETS: u32 = 256;

impl PoseGpu {
    pub fn new(device: &Device) -> Result<PoseGpu, VkError> {
        let d = device.raw();
        let words = crate::shaders::entity_pose_spirv();
        let mut me = PoseGpu {
            module: unsafe { d.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&words), None) }.ctx("vkCreateShaderModule")?,
            set_layout: vk::DescriptorSetLayout::null(),
            layout: vk::PipelineLayout::null(),
            pipeline: vk::Pipeline::null(),
            pool: vk::DescriptorPool::null(),
            sets: HashMap::new(),
        };
        let r = (|| -> Result<(), VkError> {
            let storage = |b: u32| vk::DescriptorSetLayoutBinding::default().binding(b).descriptor_type(vk::DescriptorType::STORAGE_BUFFER).descriptor_count(1).stage_flags(vk::ShaderStageFlags::COMPUTE);
            let bindings = [storage(0), storage(1)];
            me.set_layout = unsafe { d.create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings), None) }.ctx("vkCreateDescriptorSetLayout")?;
            let layouts = [me.set_layout];
            let ranges = [vk::PushConstantRange::default().stage_flags(vk::ShaderStageFlags::COMPUTE).offset(0).size(PUSH_BYTES)];
            me.layout = unsafe { d.create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default().set_layouts(&layouts).push_constant_ranges(&ranges), None) }.ctx("vkCreatePipelineLayout")?;
            let stage = vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::COMPUTE).module(me.module).name(c"cs_main");
            let info = [vk::ComputePipelineCreateInfo::default().stage(stage).layout(me.layout)];
            me.pipeline = unsafe { d.create_compute_pipelines(vk::PipelineCache::null(), &info, None) }.map_err(|(_, e)| VkError::Vk("vkCreateComputePipelines", e))?[0];
            let sizes = [vk::DescriptorPoolSize::default().ty(vk::DescriptorType::STORAGE_BUFFER).descriptor_count(2 * MAX_SETS)];
            me.pool = unsafe { d.create_descriptor_pool(&vk::DescriptorPoolCreateInfo::default().max_sets(MAX_SETS).pool_sizes(&sizes), None) }.ctx("vkCreateDescriptorPool")?;
            Ok(())
        })();
        match r {
            Ok(()) => Ok(me),
            Err(e) => {
                me.destroy(device);
                Err(e)
            }
        }
    }

    /// The set of one (instance chunk, tape chunk) pair, made on first use.
    fn set(&mut self, device: &Device, inst: vk::Buffer, tape: vk::Buffer) -> Result<vk::DescriptorSet, VkError> {
        use ash::vk::Handle;
        let key = (inst.as_raw(), tape.as_raw());
        if let Some(s) = self.sets.get(&key) {
            return Ok(*s);
        }
        let layouts = [self.set_layout];
        let set = unsafe { device.raw().allocate_descriptor_sets(&vk::DescriptorSetAllocateInfo::default().descriptor_pool(self.pool).set_layouts(&layouts)) }
            .map_err(|e| VkError::Vk("vkAllocateDescriptorSets", e))?[0];
        let a = [vk::DescriptorBufferInfo::default().buffer(inst).offset(0).range(vk::WHOLE_SIZE)];
        let b = [vk::DescriptorBufferInfo::default().buffer(tape).offset(0).range(vk::WHOLE_SIZE)];
        let writes = [
            vk::WriteDescriptorSet::default().dst_set(set).dst_binding(0).descriptor_type(vk::DescriptorType::STORAGE_BUFFER).buffer_info(&a),
            vk::WriteDescriptorSet::default().dst_set(set).dst_binding(1).descriptor_type(vk::DescriptorType::STORAGE_BUFFER).buffer_info(&b),
        ];
        unsafe { device.raw().update_descriptor_sets(&writes, &[]) };
        self.sets.insert(key, set);
        Ok(set)
    }

    /// Releases the objects (the device is idle).
    pub fn destroy(&mut self, device: &Device) {
        let d = device.raw();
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
            d.destroy_shader_module(self.module, None);
        }
        self.pool = vk::DescriptorPool::null();
        self.pipeline = vk::Pipeline::null();
        self.layout = vk::PipelineLayout::null();
        self.set_layout = vk::DescriptorSetLayout::null();
        self.sets.clear();
    }
}

/// Merges ranges that follow one another in the same chunk (a frame's batches mostly sit in one).
pub fn merged(ranges: &[Range]) -> Vec<Range> {
    let mut out: Vec<Range> = Vec::new();
    for r in ranges {
        match out.last_mut() {
            Some(l) if l.buffer == r.buffer && l.first + l.count == r.first => l.count += r.count,
            _ => out.push(*r),
        }
    }
    out
}

/// Expands every tagged record of `ranges` on the CPU with the evaluator (the fallback of a failed dispatch).
pub fn expand_on_cpu(tape: &Tape, ranges: &[Range]) {
    for r in ranges {
        for i in 0..r.count as usize {
            // SAFETY: the range is `count` records of 128 bytes of a mapped ring chunk, written by this frame's recording and not yet read by the GPU
            let w: &mut [u32] = unsafe { std::slice::from_raw_parts_mut((r.addr + i * INSTANCE_SIZE) as *mut u32, INSTANCE_SIZE / 4) };
            if w[23] != TAG {
                continue;
            }
            let mv = tape.eval(w[0]);
            let lit = w[1] & 1 != 0;
            let rec = Instance::new(&mv, lit, [0.0; 4], [0.0; 2]).to_bytes();
            for (o, c) in w.iter_mut().zip(rec[..96].as_chunks::<4>().0) {
                *o = u32::from_le_bytes(*c);
            }
        }
    }
}

impl Inner {
    /// Whether a region that begins now may be posed on the GPU: the switch is on and the pipeline is ready (built at the first need; a device that cannot
    /// run it turns the option off for the session, before any tagged record exists).
    pub(crate) fn pose_ready(&mut self) -> bool {
        if !enabled() {
            return false;
        }
        match self.ent.pose.gpu_state {
            1 => return true,
            2 => return false,
            _ => {}
        }
        let Some(gpu) = self.gpu.as_ref() else { return false };
        let dev = Arc::clone(&gpu.device);
        if !dev.family_compute() {
            self.ent.pose.gpu_state = 2;
            eprintln!("[render-vk] GPU model pose: the queue family cannot run compute work; the part matrices stay on the CPU");
            return false;
        }
        match PoseGpu::new(&dev) {
            Ok(p) => {
                self.ent.pose.gpu = Some(p);
                self.ent.pose.gpu_state = 1;
                true
            }
            Err(e) => {
                self.ent.pose.gpu_state = 2;
                eprintln!("[render-vk] GPU model pose: the compute pipeline could not be made ({e}); the part matrices stay on the CPU");
                false
            }
        }
    }

    /// A new frame (called with the slot's rings reset).
    pub(crate) fn pose_begin_frame(&mut self, slot: usize) {
        if self.ent.pose.check.len() <= slot {
            self.ent.pose.check.resize_with(slot + 1, Vec::new);
        }
        self.ent.pose.begin_frame(slot);
    }

    /// Before the frame's command buffers are submitted: expands every tagged record of the ranges noted so far, on the GPU (one compute dispatch per
    /// range, recorded into the frame's upload command buffer, which runs before the frame's draws) or, when that fails, on the CPU.
    pub(crate) fn pose_dispatch(&mut self) {
        if self.ent.pose.ranges.is_empty() {
            return;
        }
        let ranges = merged(&std::mem::take(&mut self.ent.pose.ranges));
        let t0 = self.prof.enabled.then(crate::emu::profile::tick);
        let words = self.ent.pose.tape.words.len() as u64;
        if let Err(e) = self.pose_dispatch_gpu(&ranges) {
            self.unsup.error("the GPU model pose", &e);
            expand_on_cpu(&self.ent.pose.tape, &ranges);
        }
        if let Some(t0) = t0 {
            let t = self.prof.totals_mut();
            t.gpu_pose_dispatches += ranges.len() as u64;
            t.gpu_pose_tape_words += words;
            t.gpu_pose_tape_ticks += crate::emu::profile::tick().wrapping_sub(t0);
        }
    }

    fn pose_dispatch_gpu(&mut self, ranges: &[Range]) -> Result<(), VkError> {
        let Inner { gpu, frame, ent, .. } = self;
        let (Some(gpu), Some(frame)) = (gpu.as_mut(), frame.as_ref()) else { return Err(VkError::Missing("a frame")) };
        let dev = Arc::clone(&gpu.device);
        let Some(pg) = ent.pose.gpu.as_mut() else { return Err(VkError::Missing("the pose pipeline")) };
        let bytes = ent.pose.tape.words.len() * 4;
        let sl = gpu.slots[frame.ctx.slot].pose.alloc(&dev, bytes.max(16) as u64, 16)?;
        if sl.ptr.is_null() {
            return Err(VkError::Alloc("the pose tape ring is not mapped".into()));
        }
        // SAFETY: the slice is `bytes` writable bytes of the ring, the tape's words are as many
        unsafe { std::ptr::copy_nonoverlapping(ent.pose.tape.words.as_ptr().cast::<u8>(), sl.ptr, bytes) };
        // (every set is made before the first command is recorded: a failure leaves the command buffer as it was)
        let mut sets = Vec::with_capacity(ranges.len());
        for r in ranges {
            sets.push(pg.set(&dev, r.buffer, sl.buffer)?);
        }
        let cmd = frame.ctx.upload_cmd;
        let raw = dev.raw();
        crate::emu::gpass::stamp(&dev, cmd, cmd, frame.ctx.serial, crate::emu::gpass::Pass::Pose, true);
        // SAFETY (all the commands below): `upload_cmd` is recording outside a rendering scope; the buffers and sets live until the frame is done
        unsafe {
            raw.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, pg.pipeline);
            for (r, set) in ranges.iter().zip(&sets) {
                raw.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::COMPUTE, pg.layout, 0, &[*set], &[]);
                let mut pc = [0u8; PUSH_BYTES as usize];
                for (i, v) in [r.first, r.count, (sl.offset / 4) as u32, 0].into_iter().enumerate() {
                    pc[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
                }
                raw.cmd_push_constants(cmd, pg.layout, vk::ShaderStageFlags::COMPUTE, 0, &pc);
                raw.cmd_dispatch(cmd, r.count.div_ceil(64), 1, 1);
            }
            // the records are read by the vertex stage of the draws that follow (in the frame's other command buffer, later in the same submission)
            let barrier = vk::MemoryBarrier::default().src_access_mask(vk::AccessFlags::SHADER_WRITE).dst_access_mask(vk::AccessFlags::SHADER_READ);
            raw.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::COMPUTE_SHADER, vk::PipelineStageFlags::VERTEX_SHADER, vk::DependencyFlags::empty(), &[barrier], &[], &[]);
        }
        crate::emu::gpass::stamp(&dev, cmd, cmd, frame.ctx.serial, crate::emu::gpass::Pass::Pose, false);
        Ok(())
    }

    /// The pose tape's objects go with the device.
    pub(crate) fn pose_destroy(ent: &mut super::EntityState, device: &Device) {
        if let Some(mut p) = ent.pose.gpu.take() {
            p.destroy(device);
        }
    }
}

/// Check mode's expectation of a tagged record: today's rows and normal matrix, 24 words.
pub fn expected_words(mv: &Mat4, lit: bool) -> [u32; 24] {
    let rec = Instance::new(mv, lit, [0.0; 4], [0.0; 2]).to_bytes();
    let mut w = [0u32; 24];
    for (o, c) in w.iter_mut().zip(rec[..96].as_chunks::<4>().0) {
        *o = u32::from_le_bytes(*c);
    }
    w
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entities::instance::write_tagged;
    use crate::entities::tape::tests::Lcg;

    fn bits(m: &Mat4) -> Vec<u32> {
        m.0.iter().map(|v| v.to_bits()).collect()
    }

    fn same_or_both_nan(a: &Mat4, b: &Mat4) -> bool {
        a.0.iter().zip(&b.0).all(|(x, y)| x.to_bits() == y.to_bits() || (x.is_nan() && y.is_nan()))
    }

    /// A call of the model code.
    fn random_op(g: &mut Lcg, nonfinite: bool) -> RegionOp {
        #[allow(clippy::approx_constant)]
        match g.next() % 9 {
            0 => RegionOp::Push,
            1 => RegionOp::Pop,
            2 | 3 => RegionOp::Translate(g.value() * 0.0625, g.value() * 0.0625, g.value() * 0.0625),
            4 => RegionOp::Scale(g.value(), g.value(), g.value()),
            5 if nonfinite && g.next().is_multiple_of(20) => RegionOp::Translate(f32::INFINITY, 0.0, g.value()),
            6 if nonfinite && g.next().is_multiple_of(20) => RegionOp::Rotate(f32::NAN, 0.0, 1.0, 0.0),
            _ => {
                let axis = match g.next() % 5 {
                    0 => [1.0, 0.0, 0.0],
                    1 => [0.0, 1.0, 0.0],
                    2 => [0.0, 0.0, 1.0],
                    3 => [0.7071, 0.0, 0.7071],
                    _ => [g.value(), g.value(), g.value()],
                };
                RegionOp::Rotate(g.value() * 1.7, axis[0], axis[1], axis[2])
            }
        }
    }

    /// Random region programs: at every draw and at the end the tape's matrix is the CPU stack's, bit for bit.
    fn programs(seed: u64, nonfinite: bool) -> usize {
        let mut g = Lcg(seed);
        let mut draws = 0;
        for round in 0..600 {
            let base = g.base();
            let (mut cpu, mut nat) = (PartMatrices::new(), PartMatrices::new());
            cpu.enter(base);
            nat.enter(base);
            let mut pose = Pose::new();
            pose.open(&nat, true);
            assert!(pose.is_on());
            let n = 5 + (g.next() % 80) as usize;
            for step in 0..n {
                if g.next().is_multiple_of(4) {
                    // a part is drawn here
                    let want = *cpu.top();
                    let got = match pose.draw_node(&nat) {
                        Some((node, len)) => {
                            assert_eq!(pose.tape.chain_len(node), len, "round {round} step {step}");
                            pose.tape.eval(node)
                        }
                        None => *nat.top(),
                    };
                    assert!(same_or_both_nan(&got, &want), "round {round} step {step}: {got:?} vs {want:?}");
                    draws += 1;
                } else {
                    let op = random_op(&mut g, nonfinite);
                    apply_cpu(&mut cpu, op);
                    pose.op(&mut nat, op);
                }
            }
            // close the pushes still open, as a balanced region does
            while cpu.depth_len() > 1 {
                apply_cpu(&mut cpu, RegionOp::Pop);
                pose.op(&mut nat, RegionOp::Pop);
            }
            // (the tape's open pushes are the CPU's: the CPU stack is the reference, so the depths agree)
            let (a, b) = (cpu.leave(), nat.leave());
            pose.close();
            match (a, b) {
                (Some(x), Some(y)) => assert!(same_or_both_nan(&x, &y), "round {round}: the written-back matrix"),
                (None, None) => {}
                (x, y) => panic!("round {round}: write-back {x:?} vs {y:?}"),
            }
            assert_eq!((cpu.underflows, cpu.overflows), (nat.underflows, nat.overflows), "round {round}: GL errors counted");
        }
        draws
    }

    #[test]
    fn the_tape_gives_the_cpu_stacks_matrix_at_every_draw_and_at_the_end() {
        assert!(programs(1, false) > 5000);
    }

    #[test]
    fn a_non_finite_argument_leaves_the_tape_and_the_cpu_goes_on() {
        assert!(programs(2, true) > 5000);
    }

    #[test]
    fn pushes_beyond_the_stack_and_pops_below_it_are_ignored_like_the_cpus() {
        let mut cpu = PartMatrices::new();
        let mut nat = PartMatrices::new();
        cpu.enter(Mat4::scale(2.0, 2.0, 2.0));
        nat.enter(Mat4::scale(2.0, 2.0, 2.0));
        let mut pose = Pose::new();
        pose.open(&nat, true);
        for op in std::iter::once(RegionOp::Pop).chain(std::iter::repeat_n(RegionOp::Push, LIMIT + 3)).chain([RegionOp::Translate(1.0, 2.0, 3.0)]) {
            apply_cpu(&mut cpu, op);
            pose.op(&mut nat, op);
        }
        let node = pose.draw_node(&nat).expect("on").0;
        assert_eq!(bits(&pose.tape.eval(node)), bits(cpu.top()));
        assert_eq!((cpu.underflows, cpu.overflows), (nat.underflows, nat.overflows));
        assert_eq!(nat.overflows, 4);
        for _ in 0..LIMIT - 1 {
            apply_cpu(&mut cpu, RegionOp::Pop);
            pose.op(&mut nat, RegionOp::Pop);
        }
        assert!(cpu.leave().is_none() && nat.leave().is_none());
        pose.close();
    }

    #[test]
    #[should_panic(expected = "unmatched push")]
    fn a_region_left_with_an_open_push_is_a_bug_on_the_tape_too() {
        let mut nat = PartMatrices::new();
        nat.enter(Mat4::IDENTITY);
        let mut pose = Pose::new();
        pose.open(&nat, true);
        pose.op(&mut nat, RegionOp::Push);
        pose.close();
    }

    #[test]
    fn a_region_off_the_tape_is_the_cpu_stack() {
        let mut nat = PartMatrices::new();
        nat.enter(Mat4::IDENTITY);
        let mut pose = Pose::new();
        pose.open(&nat, false);
        assert!(!pose.is_on());
        pose.op(&mut nat, RegionOp::Translate(1.0, 2.0, 3.0));
        assert_eq!(nat.top().0[12..15], [1.0, 2.0, 3.0]);
        assert!(pose.draw_node(&nat).is_none());
        // a projective base is never posed on the tape
        let mut p = Mat4::IDENTITY;
        p.0[11] = -1.0;
        let mut proj = PartMatrices::new();
        proj.enter(p);
        pose.open(&proj, true);
        assert!(!pose.is_on());
    }

    #[test]
    fn the_chains_of_the_parts_of_a_model_stay_short() {
        // a root translate, then parts that push, translate, rotate three times, draw and pop: the chain is the ops since the push
        let mut nat = PartMatrices::new();
        nat.enter(Mat4::translate(5.0, 0.0, 0.0));
        let mut pose = Pose::new();
        pose.open(&nat, true);
        for k in 0..8 {
            pose.op(&mut nat, RegionOp::Translate(0.1 * k as f32, 0.0, 0.0));
            pose.op(&mut nat, RegionOp::Push);
            pose.op(&mut nat, RegionOp::Translate(1.0, 2.0, 3.0));
            for axis in [(0.0, 0.0, 1.0), (0.0, 1.0, 0.0), (1.0, 0.0, 0.0)] {
                pose.op(&mut nat, RegionOp::Rotate(10.0 * (k + 1) as f32, axis.0, axis.1, axis.2));
            }
            let (_, len) = pose.draw_node(&nat).unwrap();
            assert_eq!(len, 4, "part {k}");
            pose.op(&mut nat, RegionOp::Pop);
            pose.op(&mut nat, RegionOp::Translate(-0.1 * k as f32, 0.0, 0.0));
        }
        // (the root track is the CPU's: the root draws share one literal until the root moves)
        let a = pose.draw_node(&nat).unwrap();
        let b = pose.draw_node(&nat).unwrap();
        assert_eq!((a, b), (a, a));
        assert_eq!(a.1, 0);
        let _ = nat.leave();
        pose.close();
    }

    #[test]
    fn ranges_that_follow_one_another_in_a_chunk_are_one_dispatch() {
        let b = vk::Buffer::null();
        let r = |first, count| Range { buffer: b, first, count, addr: 0 };
        let m = merged(&[r(0, 10), r(10, 5), r(20, 4), r(24, 1)]);
        assert_eq!(m.iter().map(|x| (x.first, x.count)).collect::<Vec<_>>(), vec![(0, 15), (20, 5)]);
    }

    #[test]
    fn the_cpu_fallback_fills_exactly_the_tagged_records() {
        let mut tape = Tape::default();
        let l = tape.literal(&Mat4::translate(1.0, 2.0, 3.0));
        let n = tape.xyz(crate::entities::tape::SCALE, l, 2.0, 2.0, 2.0);
        let mut bytes = Vec::new();
        write_tagged(&mut bytes, n, true, [0.5, 0.25, 1.0, 1.0], [240.0, 16.0], [7, 9]);
        Instance::new(&Mat4::scale(3.0, 3.0, 3.0), true, [0.1, 0.2, 0.3, 0.4], [1.0, 2.0]).write_to(&mut bytes);
        let plain = bytes[INSTANCE_SIZE..].to_vec();
        let r = Range { buffer: vk::Buffer::null(), first: 0, count: 2, addr: bytes.as_mut_ptr() as usize };
        expand_on_cpu(&tape, &[r]);
        let want = Instance::new(&tape.eval(n), true, [0.5, 0.25, 1.0, 1.0], [240.0, 16.0]).to_bytes();
        assert_eq!(&bytes[..96], &want[..96], "rows and normals");
        assert_eq!(&bytes[96..INSTANCE_SIZE - 8], &want[96..INSTANCE_SIZE - 8], "colour and lightmap coordinate are the CPU's");
        assert_eq!(&bytes[INSTANCE_SIZE - 8..INSTANCE_SIZE], &[7u32.to_le_bytes(), 9u32.to_le_bytes()].concat()[..], "the texture indices");
        assert_eq!(&bytes[INSTANCE_SIZE..], &plain[..], "a record the CPU wrote whole is left alone");
    }

    #[test]
    fn ulp_distances() {
        assert_eq!(ulp_distance(1.0f32.to_bits(), 1.0f32.to_bits()), 0);
        assert_eq!(ulp_distance(0.0f32.to_bits(), (-0.0f32).to_bits()), 0);
        assert_eq!(ulp_distance(1.0f32.to_bits(), f32::from_bits(1.0f32.to_bits() + 3).to_bits()), 3);
        assert_eq!(ulp_distance(f32::NAN.to_bits(), 1.0f32.to_bits()), u64::MAX);
        assert_eq!(ulp_distance(f32::from_bits(1).to_bits(), (-f32::from_bits(1)).to_bits()), 2);
    }

    #[test]
    fn the_histogram_buckets_cover_every_length() {
        assert_eq!(HIST_LABELS.len(), 12);
        for (len, b) in [(0, 0), (4, 4), (5, 5), (6, 5), (7, 6), (12, 7), (16, 8), (24, 9), (32, 10), (33, 11), (1000, 11)] {
            assert_eq!(hist_bucket(len), b, "{len}");
        }
    }
}
