//! Native entities (N1, `docs/CLIENT_PERF_VULKAN.md` 6.1a): the model parts of mobs, players' armour layers and block entities drawn as
//! instances of a part mesh instead of as a display list each, through the emulator's own state.
//!
//! - **Meshes** ([`mesh`]): a part's boxes as vertices in the tesselator's layout, in a device arena, uploaded at the first draw (the same
//!   vertices the emulator's display list of the part holds, one quad each; a test compares the bytes).
//! - **Instances** ([`instance`]): per drawn part the modelview rows, the normal matrix, the current colour and lightmap coordinate: 128 bytes
//!   in a per-frame storage buffer. `vs_inst` of `emu.wgsl` reads them by `instance_index`.
//! - **Batches** ([`batch`]): the parts drawn one after another under the same GL state share one pipeline / uniform block / texture binding and
//!   are drawn by one `vkCmdDrawIndexed` per run of one mesh. The state is the emulator's ([`batch::Prep`] is built by the functions a plain draw
//!   uses), so lighting, colour material, the lightmap, blending, depth function, texture generation (the enchantment glint) and fog all work
//!   as they do for an emulated part. A batch ends at the first part under another state, and before anything else the emulator records (any
//!   other draw, a clear, a texture write, a native pass, the end of the frame), so the order of everything drawn is the game's.
//!
//! - **Part matrices** ([`mstack`], N1b): the model code's push / translate / rotate / scale / pop around its parts, computed by a native stack
//!   that starts from the emulator's modelview (read once per region) and gives each part its modelview ([`Emu::entity_draw_at`]), so those
//!   calls never reach the emulator.
//!
//! - **Bindless textures** (N1c, modern tier, `vk_tier`): the texture of a part is not part of the batch's state. Each part's instance carries an
//!   image index and a sampler index into the frame's tables (`crate::bindless`, set 4), so the parts of entities with other textures join the
//!   batch (`PipelineKey::bindless`: the entry points of the `emu_bindless` module). Only a state that really differs (blend, depth function,
//!   texture matrix, the lightmap ...) or another command ends a batch, as before, so the order of everything drawn is the game's. A table
//!   that is full, or the baseline tier, gives the per-texture batches of N1. A bindless batch is drawn by one `vkCmdDrawIndexed` per run of one
//!   mesh, or (`EmuOptions::entity_indirect`) by one `vkCmdDrawIndexedIndirect`.
//!
//! - **GPU pose** (E2, `vk_gpu_pose`, [`pose`] / [`tape`]): the part matrices of a region are not multiplied on the render thread; the ops go to a per-frame
//!   tape and a compute pass before the frame's draws fills the rows and the normal matrix of the tagged records. Off, none of this runs.
//!
//! The batch's state is tracked by the emulator's epoch: [`crate::emu::Emu::run`] counts every command that may change what a draw looks like;
//! the pure ones (colour, normal, texture coordinates, vertices, modelview transforms and queries: `run_pure`) do not. A part under an unchanged
//! epoch joins the batch without looking at the state; under a new epoch its [`batch::Prep`] is compared with the batch's and only a difference
//! ends the batch.

pub mod batch;
pub mod instance;
pub mod mesh;
pub mod mstack;
pub mod pose;
pub mod tape;
pub mod walk;
#[cfg(test)]
mod walk_tests;

use std::sync::Arc;
use std::time::Instant;

use ash::vk;
use gpu_allocator::MemoryLocation;

use self::batch::{batchable, calls_into, indirect_command, runs_into, Call, Prep, Run, INDIRECT_STRIDE, PART_INPUTS};
use self::instance::{is_affine, write_tagged, Instance, INSTANCE_SIZE};
use self::mesh::ArenaPlan;
use crate::emu::glenum as g;
use crate::emu::matrix::Mat4;
use crate::emu::pipeline::Prim;
use crate::emu::rec::VertexSource;
use crate::emu::ring::Buffer;
use crate::emu::state::VERTEX_STRIDE;
use crate::emu::{Emu, Inner};
use crate::device::Device;
use crate::error::VkError;

pub use self::mesh::{Leaves, MeshBuilder};

/// Bytes of one arena chunk (a mesh is a few kilobytes; the parts of a run fill one or two chunks).
const ARENA_CHUNK: u64 = 4 << 20;

/// A mesh registered with the emulator.
struct Mesh {
    chunk: usize,
    /// Byte offset in the chunk.
    offset: u64,
    vertices: u32,
    /// What a draw leaves in the GL state (the current normal and texture coordinate); `None` for a mesh that stands for vertex-array draws
    /// (N3's item meshes: a tesselator batch sets neither).
    leaves: Option<Leaves>,
    /// The vertices until the mesh is uploaded (at its first draw with a frame in progress).
    pending: Option<Vec<u8>>,
}

/// The batch in progress.
struct Cur {
    prep: Prep,
    /// `Inner::epoch` when the last part joined.
    epoch: u64,
    /// The profile tag in force when the first part was drawn.
    tag: usize,
    /// A bindless batch (`prep.key.bindless`): the texture of the part drawn now, as its entries in the frame's tables (zero otherwise).
    /// The batch's `prep` has the texture of unit 0 left out.
    tx: [u32; 2],
}

/// What the emulator keeps for the native entity path.
pub struct EntityState {
    meshes: Vec<Mesh>,
    plan: ArenaPlan,
    chunks: Vec<Option<Buffer>>,
    cur: Option<Cur>,
    /// Per instance of the batch in progress, its mesh; and the instance records (128 bytes each).
    ids: Vec<u32>,
    bytes: Vec<u8>,
    /// The runs of the batch being recorded (kept between batches: a batch is recorded every few parts, and allocating its runs each time
    /// cost more than the rest of the recording's CPU work).
    run_buf: Vec<Run>,
    /// The same for the calls of a bindless batch's indirect commands.
    call_buf: Vec<Call>,
    /// Why batches ended, in words, with counts (only while profiling; printed at shutdown).
    pub(crate) why: std::collections::HashMap<String, u64>,
    /// `MC_EMU_ENTITY_BATCH=0`: every part is recorded at once (debugging: the pictures of the batched and the unbatched path must be the same).
    unbatched: bool,
    /// A bindless batch is drawn by one `vkCmdDrawIndexedIndirect` (`EmuOptions::entity_indirect`) instead of one `vkCmdDrawIndexed` per run.
    pub(crate) indirect: bool,
    /// The instance buffer of the last batch and its descriptor set (a frame's batches mostly sit in one ring chunk).
    inst_set: Option<(vk::Buffer, vk::DescriptorSet)>,
    /// E2: the pose tape, the region's state on it, and the ranges of tagged records of the frame.
    pub(crate) pose: pose::Pose,
}

/// Entity batches drawn since the start, and those of them drawn by one indirect call (`MC_GFX_DIFF=entity_indirect` shows that the switch did something).
static BATCHES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static INDIRECT_BATCHES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// (entity batches drawn, of them drawn by one indirect call) since the start of the process.
pub fn batch_counts() -> (u64, u64) {
    (BATCHES.load(std::sync::atomic::Ordering::Relaxed), INDIRECT_BATCHES.load(std::sync::atomic::Ordering::Relaxed))
}

impl Default for EntityState {
    fn default() -> Self {
        EntityState::new()
    }
}

impl EntityState {
    pub fn new() -> EntityState {
        EntityState { meshes: Vec::new(), plan: ArenaPlan::new(ARENA_CHUNK), chunks: Vec::new(), cur: None, ids: Vec::new(), bytes: Vec::new(), run_buf: Vec::new(), call_buf: Vec::new(), why: Default::default(), indirect: false, inst_set: None, pose: pose::Pose::new(), unbatched: std::env::var("MC_EMU_ENTITY_BATCH").is_ok_and(|v| v.trim() == "0") }
    }

    /// Forgets the batch in progress (the emulator shuts down).
    pub fn drop_batch(&mut self) {
        self.cur = None;
        self.ids.clear();
        self.bytes.clear();
        self.pose.batch_tagged = 0;
        self.pose.pending_check.clear();
    }

    /// Releases the arena (the device is idle).
    pub fn destroy(&mut self, device: &Device) {
        Inner::pose_destroy(self, device);
        for c in self.chunks.drain(..).flatten() {
            let mut c = c;
            c.destroy(device);
        }
        self.meshes.clear();
    }

    /// Meshes registered so far.
    pub fn mesh_count(&self) -> usize {
        self.meshes.len()
    }

    /// Parts waiting in the batch in progress.
    pub fn pending_parts(&self) -> usize {
        self.ids.len()
    }
}

impl Inner {
    /// Registers a mesh of whole quads (`vertices`: 32-byte tesselator vertices, four to a quad) and gives its handle. The device copy is made
    /// at its first draw. `u32::MAX` for a mesh with no quad.
    pub fn entity_register(&mut self, vertices: Vec<u8>, leaves: Leaves) -> u32 {
        self.entity_register_leaving(vertices, Some(leaves))
    }

    /// [`Inner::entity_register`] for a mesh that stands for a vertex-array draw: it leaves the current normal and texture coordinate as they
    /// were (`None`), as a tesselator batch does.
    pub fn entity_register_leaving(&mut self, vertices: Vec<u8>, leaves: Option<Leaves>) -> u32 {
        let quad = 4 * VERTEX_STRIDE;
        if vertices.is_empty() || !vertices.len().is_multiple_of(quad) {
            return u32::MAX;
        }
        let place = self.ent.plan.place(vertices.len() as u64);
        let id = self.ent.meshes.len() as u32;
        self.ent.meshes.push(Mesh { chunk: place.chunk, offset: place.offset, vertices: (vertices.len() / VERTEX_STRIDE) as u32, leaves, pending: Some(vertices) });
        id
    }

    /// Draws mesh `mesh` (a handle of [`Inner::entity_register`]) under the current GL state: the modelview as it is, the current colour and
    /// lightmap coordinate. The part joins the batch in progress, or starts one.
    ///
    /// `at`: the modelview of the part when the caller keeps the matrices itself (N1b: [`mstack`]); the emulator's own is used otherwise.
    pub fn entity_draw(&mut self, mesh: u32, at: Option<&Mat4>) {
        self.draw_part(mesh, at, tape::NONE);
    }

    /// [`Inner::entity_draw`]; `node` (not [`tape::NONE`]): the part's matrix is that node of the pose tape (E2) and `at` is not given.
    fn draw_part(&mut self, mesh: u32, at: Option<&Mat4>, node: u32) {
        let m = mesh as usize;
        if m >= self.ent.meshes.len() {
            return;
        }
        if self.comp.is_some() {
            self.unsupported("a model part inside a display list");
            return;
        }
        if self.gpu.is_none() || self.frame.is_none() {
            self.unsup.dropped_without_frame += 1;
            return;
        }
        // (the merged draws so far come first)
        self.flush_merge();
        if self.ent.meshes[m].pending.is_some() {
            if let Err(e) = self.upload_entity_mesh(m) {
                self.unsup.error("an entity mesh upload", &e);
                return;
            }
        }
        let on_tape = node != tape::NONE;
        let batch_ok = batchable(&self.st);
        // (a part on the tape has its matrix made by the GPU unless the plain draw needs it now; a tape matrix is affine by construction)
        let mv: Option<Mat4> = if on_tape {
            (!batch_ok).then(|| self.ent.pose.tape.eval(node))
        } else {
            Some(at.copied().unwrap_or_else(|| *self.st.modelview.top()))
        };
        let affine = mv.as_ref().is_none_or(is_affine);
        if !affine || !batch_ok {
            if !affine {
                self.unsupported("a model part under a modelview that is not affine");
            }
            let mv = mv.expect("the plain draw's matrix");
            // (the plain draw reads the emulator's modelview: it holds the part's for the length of the draw)
            let saved = (at.is_some() || on_tape).then(|| std::mem::replace(self.st.modelview.top_mut(), mv));
            self.draw_part_plain(m);
            if let Some(saved) = saved {
                *self.st.modelview.top_mut() = saved;
            }
            return;
        }
        let epoch = self.epoch;
        if self.ent.cur.as_ref().is_none_or(|c| c.epoch != epoch) {
            let t_prep = self.prof.enabled.then(Instant::now);
            let (Some(gpu), Some(frame)) = (self.gpu.as_mut(), self.frame.as_ref()) else { return };
            let mut prep = Prep::of(&self.st, frame.ctx.color_format, gpu.dyn_blend);
            prep.key = prep.key.with_samples(frame.samples());
            // modern tier: the texture is the instance's (an index in the frame's table), so parts with other textures stay in the batch
            let tx = gpu.bindless_texture(prep.tex[0], frame.ctx.slot, frame.ctx.serial);
            if tx.is_some() {
                prep.tex[0] = 0;
                prep.key = prep.key.bindless();
            }
            let tx = tx.unwrap_or([0; 2]);
            if let Some(t) = t_prep {
                let tot = self.prof.totals_mut();
                tot.entity_prep_ns += t.elapsed().as_nanos() as u64;
                tot.entity_preps += 1;
            }
            match self.ent.cur.as_mut() {
                Some(c) if c.prep == prep => {
                    c.epoch = epoch;
                    c.tx = tx;
                }
                _ => {
                    if self.prof.enabled {
                        if let Some(c) = self.ent.cur.as_ref() {
                            let why = c.prep.differing(&prep);
                            *self.ent.why.entry(c.prep.describe_difference(&prep)).or_default() += 1;
                            let t = self.prof.totals_mut();
                            t.entity_end_state += 1;
                            for (n, d) in t.entity_end_prep.iter_mut().zip(why) {
                                *n += u64::from(d);
                            }
                        }
                    }
                    self.flush_entities();
                    self.ent.cur = Some(Cur { prep, epoch, tag: self.tag, tx });
                }
            }
        }
        let tx = self.ent.cur.as_ref().map_or([0; 2], |c| c.tx);
        let st = &self.st;
        if on_tape {
            // E2: the record carries the tape index; the GPU makes its matrices before the frame's draws (`pose_dispatch`)
            let lit = st.cap(g::LIGHTING);
            let t0 = self.prof.enabled.then(crate::emu::profile::tick);
            write_tagged(&mut self.ent.bytes, node, lit, st.color, st.texcoord[1], tx);
            if pose::check_enabled() {
                let mv = self.ent.pose.tape.eval(node);
                self.ent.pose.pending_check.push((self.ent.ids.len() as u32, pose::expected_words(&mv, lit)));
            }
            self.ent.pose.batch_tagged += 1;
            pose::count_tagged();
            self.ent.ids.push(mesh);
            self.prof.totals_mut().entity_instances += 1;
            if let Some(t0) = t0 {
                let t = self.prof.totals_mut();
                t.gpu_pose_parts += 1;
                t.inst_write_ticks += crate::emu::profile::tick().wrapping_sub(t0);
            }
            self.leave_state(m);
            if self.ent.unbatched {
                self.flush_entities();
            }
            return;
        }
        let mv = mv.expect("a part off the tape has its matrix");
        let t_new = self.prof.enabled.then(crate::emu::profile::tick);
        let mut inst = Instance::new(&mv, st.cap(g::LIGHTING), st.color, st.texcoord[1]);
        inst.tex = tx;
        let t_write = self.prof.enabled.then(crate::emu::profile::tick);
        inst.write_to(&mut self.ent.bytes);
        self.ent.ids.push(mesh);
        self.prof.totals_mut().entity_instances += 1;
        if let (Some(a), Some(b)) = (t_new, t_write) {
            let (nrm_ticks, nrm_calls) = instance::take_nrm_stats();
            let t = self.prof.totals_mut();
            t.inst_new_ticks += b.wrapping_sub(a);
            t.inst_write_ticks += crate::emu::profile::tick().wrapping_sub(b);
            t.pose_nrm_ticks += nrm_ticks;
            t.pose_nrm_calls += nrm_calls;
            t.pose_parts += 1;
        }
        self.leave_state(m);
        if self.ent.unbatched {
            self.flush_entities();
        }
    }

    /// [`Inner::entity_draw`], timed when the profile is on.
    /// One queued op of a native matrix region (`emu_thread`): what the GL thread's `PartMatrices` and the emulator's calls would have done
    /// with it, in the same order - `entity_region_begin` / `_end`, the stack's ops inside a taken region, the GL matrix commands (`call_mv`)
    /// outside one, `entity_draw` / `entity_draw_at`.
    pub fn region_op(&mut self, op: mstack::RegionOp) {
        use mstack::RegionOp as Op;
        let active = self.regions.m.is_active();
        match op {
            Op::Begin => {
                if active {
                    self.regions.m.nest();
                    self.regions.taken.push(true);
                } else if self.comp.is_none() && self.st.matrix_mode == g::MODELVIEW {
                    let base = *self.st.modelview.top();
                    self.regions.m.enter(base);
                    self.regions.taken.push(true);
                    // E2: the switch is read here, once; the region finishes as it began
                    let want = self.pose_ready();
                    self.ent.pose.open(&self.regions.m, want);
                } else {
                    self.regions.taken.push(false);
                }
            }
            Op::End => {
                if self.regions.taken.pop() == Some(true) {
                    if let Some(m) = self.regions.m.leave() {
                        *self.st.modelview.top_mut() = m;
                    }
                    if !self.regions.m.is_active() {
                        self.ent.pose.close();
                        if self.prof.enabled {
                            let (calls, misses) = self.regions.m.take_rot_stats();
                            let t = self.prof.totals_mut();
                            t.pose_rot_calls += u64::from(calls);
                            t.pose_rot_misses += u64::from(misses);
                        }
                    }
                }
            }
            Op::Draw(mesh) => {
                if active {
                    if let Some((node, len)) = self.ent.pose.draw_node(&self.regions.m) {
                        self.pose_draw(mesh, node, len);
                    } else {
                        let at = *self.regions.m.top();
                        self.timed_entity_draw(mesh, Some(&at));
                    }
                } else {
                    self.timed_entity_draw(mesh, None);
                }
            }
            _ if active => {
                let t0 = self.prof.enabled.then(crate::emu::profile::tick);
                let on_tape = self.ent.pose.is_on();
                self.ent.pose.op(&mut self.regions.m, op);
                if let Some(t0) = t0 {
                    let dt = crate::emu::profile::tick().wrapping_sub(t0);
                    let t = self.prof.totals_mut();
                    if on_tape {
                        t.gpu_pose_tape_ticks += dt;
                    } else {
                        t.pose_math_ticks += dt;
                        t.pose_ops += 1;
                    }
                }
            }
            _ => {
                // (`Emu::call_mv`: a state change unless the matrix is the modelview)
                if self.st.matrix_mode != g::MODELVIEW {
                    self.epoch += 1;
                }
                match op {
                    Op::Push => self.c_push_matrix(),
                    Op::Pop => self.c_pop_matrix(),
                    Op::Translate(x, y, z) => self.c_translate(x, y, z),
                    Op::Rotate(a, x, y, z) => self.c_rotate(a, x, y, z),
                    Op::Scale(x, y, z) => self.c_scale(x, y, z),
                    Op::Begin | Op::End | Op::Draw(_) => unreachable!(),
                }
            }
        }
    }

    /// A part of a region that is on the pose tape (E2): its matrix is `node`, `len` ops after a literal. A chain the shader cannot take is evaluated here.
    fn pose_draw(&mut self, mesh: u32, node: u32, len: u32) {
        let t0 = self.prof.enabled.then(Instant::now);
        if self.prof.enabled {
            let t = self.prof.totals_mut();
            t.gpu_pose_hist[pose::hist_bucket(len)] += 1;
            if len > tape::MAX_CHAIN {
                t.gpu_pose_cpu_parts += 1;
            }
        }
        if len > tape::MAX_CHAIN {
            let mv = self.ent.pose.tape.eval(node);
            self.draw_part(mesh, Some(&mv), tape::NONE);
        } else {
            self.draw_part(mesh, None, node);
        }
        if let Some(t0) = t0 {
            self.prof.totals_mut().entity_draw_ns += t0.elapsed().as_nanos() as u64;
        }
    }

    fn timed_entity_draw(&mut self, mesh: u32, at: Option<&Mat4>) {
        let t0 = self.prof.enabled.then(Instant::now);
        self.entity_draw(mesh, at);
        if let Some(t0) = t0 {
            self.prof.totals_mut().entity_draw_ns += t0.elapsed().as_nanos() as u64;
        }
    }

    /// What the part's display list leaves behind: the current normal and texture coordinate.
    fn leave_state(&mut self, m: usize) {
        if let Some(l) = self.ent.meshes[m].leaves {
            self.st.normal = l.normal;
            self.st.texcoord[0] = l.uv;
        }
    }

    /// A part the batch cannot hold, drawn on its own like the display list of it would be (one draw of the mesh).
    fn draw_part_plain(&mut self, m: usize) {
        self.flush_entities();
        let mesh = &self.ent.meshes[m];
        let Some(buffer) = self.ent.chunks.get(mesh.chunk).and_then(|c| c.as_ref()).map(|b| b.buffer) else { return };
        let (first, n) = ((mesh.offset / VERTEX_STRIDE as u64) as u32, mesh.vertices as usize);
        let (color, uv1) = (self.st.color, self.st.texcoord[1]);
        self.submit(Prim::Quads, VertexSource::Mesh { buffer, first }, n, PART_INPUTS, color, uv1, None);
        self.leave_state(m);
    }

    /// Records the batch in progress into the frame and starts over. Called before the emulator records anything else.
    pub(crate) fn flush_entities(&mut self) {
        let Some(cur) = self.ent.cur.take() else { return };
        if self.ent.ids.is_empty() {
            return;
        }
        let t0 = self.prof.enabled.then(Instant::now);
        if let Err(e) = self.record_entity_batch(&cur) {
            self.unsup.error("an entity batch", &e);
        }
        self.ent.ids.clear();
        self.ent.bytes.clear();
        self.ent.pose.batch_tagged = 0;
        self.ent.pose.pending_check.clear();
        if let Some(t0) = t0 {
            self.prof.totals_mut().entity_flush_ns += t0.elapsed().as_nanos() as u64;
            self.prof.carve_to(cur.tag, t0.elapsed().as_nanos() as u64);
        }
    }

    fn record_entity_batch(&mut self, cur: &Cur) -> Result<(), VkError> {
        let Inner { gpu, frame, prof, ent, unsup, .. } = self;
        let (Some(gpu), Some(frame)) = (gpu.as_mut(), frame.as_mut()) else {
            unsup.dropped_without_frame += 1;
            return Ok(());
        };
        let dev = Arc::clone(&gpu.device);
        let (serial, slot) = (frame.ctx.serial, frame.ctx.slot);
        // an empty viewport draws nothing
        if !frame.apply_viewport(&dev, cur.prep.viewport, cur.prep.dynst.depth_flat) {
            return Ok(());
        }
        // the instance records, into the slot's ring
        let len = ent.bytes.len();
        let sl = gpu.slots[slot].inst.alloc(&dev, len as u64, INSTANCE_SIZE as u64)?;
        if sl.ptr.is_null() {
            return Err(VkError::Alloc("the instance ring is not mapped".into()));
        }
        // SAFETY: the slice is `len` writable bytes
        unsafe { std::ptr::copy_nonoverlapping(ent.bytes.as_ptr(), sl.ptr, len) };
        if ent.pose.batch_tagged > 0 {
            // E2: the records the GPU is to fill before the frame's draws
            let p = &mut ent.pose;
            p.ranges.push(pose::Range { buffer: sl.buffer, first: (sl.offset / INSTANCE_SIZE as u64) as u32, count: (len / INSTANCE_SIZE) as u32, addr: sl.ptr as usize });
            if pose::check_enabled() {
                p.note_check(slot, sl.ptr as usize);
            }
        }
        let set = match ent.inst_set {
            Some((b, s)) if b == sl.buffer => s,
            _ => {
                let s = gpu.inst_set(sl.buffer)?;
                ent.inst_set = Some((sl.buffer, s));
                s
            }
        };
        // (the draws' firstInstance counts from the start of the chunk)
        let base = (sl.offset / INSTANCE_SIZE as u64) as u32;
        let mut runs = std::mem::take(&mut ent.run_buf);
        runs_into(&ent.ids, &mut runs);
        let max_quads = runs.iter().map(|r| ent.meshes[r.mesh as usize].vertices as usize / 4).max().unwrap_or(0);
        gpu.ensure_quads(max_quads, serial)?;
        if !frame.rendering {
            frame.begin_rendering(&dev, true);
        }
        let cmd = frame.ctx.cmd;
        let raw = dev.raw();
        // (GP-0: the batch's GPU time)
        crate::emu::gpass::stamp(&dev, cmd, frame.ctx.upload_cmd, frame.ctx.serial, crate::emu::gpass::Pass::Entities, true);
        let before = gpu.pipelines.created;
        let pipe = gpu.pipeline(&cur.prep.key)?;
        prof.totals_mut().pipelines_built += u64::from(gpu.pipelines.created - before);
        // SAFETY (all the commands below): `cmd` is recording inside a rendering scope and every object is alive until the frame is done
        if frame.bound.pipeline != pipe {
            unsafe { raw.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, pipe) };
            frame.bound.pipeline = pipe;
            prof.totals_mut().pipeline_binds += 1;
        }
        frame.apply_dyn(&dev, &cur.prep.dynst, gpu.dyn_blend);
        frame.bind_uniform(gpu, prof, &cur.prep.ub)?;
        let bindless = cur.prep.key.bindless;
        if bindless {
            // (unit 0 is the instance's: the lightmap is the only texture the batch binds)
            frame.bind_texture_unit(gpu, prof, 1, cur.prep.tex[1])?;
            let table = gpu.bindless.as_ref().ok_or(VkError::Missing("the bindless table"))?.set(slot);
            if frame.bound.bindless != table {
                unsafe { raw.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, gpu.layout, 4, &[table], &[]) };
                frame.bound.bindless = table;
            }
        } else {
            frame.bind_textures(gpu, prof, cur.prep.tex)?;
        }
        frame.bind_push(gpu, cur.prep.push.to_bytes());
        if frame.bound.inst != set {
            unsafe { raw.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, gpu.layout, 3, &[set], &[]) };
            frame.bound.inst = set;
        }
        if frame.bound.ibuf != gpu.quad_ib.buffer {
            unsafe { raw.cmd_bind_index_buffer(cmd, gpu.quad_ib.buffer, 0, vk::IndexType::UINT32) };
            frame.bound.ibuf = gpu.quad_ib.buffer;
        }
        if bindless && ent.indirect {
            // one indirect call for the runs that read one arena chunk (in general all of them): the commands are written to the slot's ring
            let n = runs.len();
            let ring = gpu.slots[slot].indirect.alloc(&dev, n as u64 * u64::from(INDIRECT_STRIDE), 16)?;
            if ring.ptr.is_null() {
                ent.run_buf = runs;
                return Err(VkError::Alloc("the indirect ring is not mapped".into()));
            }
            let cmds = ring.ptr.cast::<vk::DrawIndexedIndirectCommand>();
            for (i, r) in runs.iter().enumerate() {
                let m = &ent.meshes[r.mesh as usize];
                let c = indirect_command(m.vertices, (m.offset / VERTEX_STRIDE as u64) as i32, r, base);
                // SAFETY: the ring slice holds `n` commands (20 bytes each, 16-aligned start: a multiple of 4)
                unsafe { cmds.add(i).write(c) };
                prof.draw(cur.tag, u64::from(m.vertices) * u64::from(r.count));
            }
            let mut calls = std::mem::take(&mut ent.call_buf);
            calls_into(runs.iter().map(|r| ent.meshes[r.mesh as usize].chunk), &mut calls);
            for call in &calls {
                let Some(buffer) = ent.chunks.get(call.chunk).and_then(|c| c.as_ref()).map(|b| b.buffer) else { continue };
                if frame.bound.vbuf != buffer {
                    unsafe { raw.cmd_bind_vertex_buffers(cmd, 0, &[buffer], &[0]) };
                    frame.bound.vbuf = buffer;
                }
                unsafe { raw.cmd_draw_indexed_indirect(cmd, ring.buffer, ring.offset + u64::from(call.first) * u64::from(INDIRECT_STRIDE), call.count, INDIRECT_STRIDE) };
                crate::emu::rt_stats::vkcmd(1);
            }
            prof.totals_mut().entity_vk_draws += calls.len() as u64;
            ent.call_buf = calls;
            prof.totals_mut().entity_indirect_calls += 1;
            INDIRECT_BATCHES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        } else {
            for r in &runs {
                let m = &ent.meshes[r.mesh as usize];
                let Some(buffer) = ent.chunks.get(m.chunk).and_then(|c| c.as_ref()).map(|b| b.buffer) else { continue };
                if frame.bound.vbuf != buffer {
                    unsafe { raw.cmd_bind_vertex_buffers(cmd, 0, &[buffer], &[0]) };
                    frame.bound.vbuf = buffer;
                }
                unsafe { raw.cmd_draw_indexed(cmd, m.vertices / 4 * 6, r.count, 0, (m.offset / VERTEX_STRIDE as u64) as i32, base + r.first_instance) };
                crate::emu::rt_stats::vkcmd(1);
                prof.draw(cur.tag, u64::from(m.vertices) * u64::from(r.count));
                prof.totals_mut().entity_vk_draws += 1;
            }
        }
        let t = prof.totals_mut();
        t.entity_batches += 1;
        t.entity_draws += runs.len() as u64;
        BATCHES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        ent.run_buf = runs;
        crate::emu::gpass::stamp(&dev, cmd, frame.ctx.upload_cmd, frame.ctx.serial, crate::emu::gpass::Pass::Entities, false);
        Ok(())
    }

    /// Makes mesh `m` a part of the device arena: staged in this frame's ring, copied in the frame's upload command buffer (which runs before the
    /// draws), readable as vertices after it.
    fn upload_entity_mesh(&mut self, m: usize) -> Result<(), VkError> {
        let Inner { gpu, frame, prof, ent, .. } = self;
        let (Some(gpu), Some(frame)) = (gpu.as_mut(), frame.as_mut()) else { return Err(VkError::Missing("a frame")) };
        let dev = Arc::clone(&gpu.device);
        let EntityState { meshes, plan, chunks, .. } = ent;
        let mesh = &mut meshes[m];
        let Some(bytes) = mesh.pending.as_ref() else { return Ok(()) };
        while chunks.len() <= mesh.chunk {
            chunks.push(None);
        }
        if chunks[mesh.chunk].is_none() {
            let size = plan.chunk_size(mesh.chunk);
            chunks[mesh.chunk] =
                Some(Buffer::new(&dev, "entity meshes", size, vk::BufferUsageFlags::VERTEX_BUFFER | vk::BufferUsageFlags::TRANSFER_DST, MemoryLocation::GpuOnly)?);
        }
        let dst = chunks[mesh.chunk].as_ref().map(|b| b.buffer).ok_or(VkError::Missing("the arena chunk"))?;
        let len = bytes.len() as u64;
        let sl = gpu.slots[frame.ctx.slot].staging.alloc(&dev, len, 16)?;
        if sl.ptr.is_null() {
            return Err(VkError::Alloc("the staging ring is not mapped".into()));
        }
        // SAFETY: the slice is `len` writable bytes and `bytes` is that long
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), sl.ptr, bytes.len()) };
        let barrier = vk::BufferMemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
            .dst_access_mask(vk::AccessFlags::VERTEX_ATTRIBUTE_READ)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .buffer(dst)
            .offset(mesh.offset)
            .size(len);
        // SAFETY: `upload_cmd` is recording outside a rendering scope; the buffers are alive until the frame that uses them is done
        unsafe {
            let raw = dev.raw();
            raw.cmd_copy_buffer(frame.ctx.upload_cmd, sl.buffer, dst, &[vk::BufferCopy { src_offset: sl.offset, dst_offset: mesh.offset, size: len }]);
            raw.cmd_pipeline_barrier(frame.ctx.upload_cmd, vk::PipelineStageFlags::TRANSFER, vk::PipelineStageFlags::VERTEX_INPUT, vk::DependencyFlags::empty(), &[], &[barrier], &[]);
        }
        mesh.pending = None;
        prof.totals_mut().mesh_uploads += 1;
        prof.totals_mut().uploaded_bytes += len;
        Ok(())
    }
}

impl Emu {
    /// Registers a mesh (see [`Inner::entity_register`]); the handle for [`Emu::entity_draw`].
    pub fn entity_register(&self, vertices: Vec<u8>, leaves: Leaves) -> u32 {
        self.run_pure(|| 0, |i| i.entity_register(vertices, leaves))
    }

    /// [`Emu::entity_register`] for a mesh drawn the way a vertex array is: the draw leaves the current normal and texture coordinate alone.
    pub fn entity_register_plain(&self, vertices: Vec<u8>) -> u32 {
        self.run_pure(|| 0, |i| i.entity_register_leaving(vertices, None))
    }

    /// Draws a registered mesh under the current GL state. `tag` is the profile tag of the subsystem drawing (`render_gl::emu_tag`).
    pub fn entity_draw(&self, mesh: u32, tag: usize) {
        self.post_pure(|| tag, move |i| i.timed_entity_draw(mesh, None));
    }

    /// An op of a native matrix region of a threaded emulator (`emu_thread`), queued: see [`Inner::region_op`]. True when the op waits in this
    /// thread's buffer (SOD-18, `vk_native_model_walk`; see [`walk`]), which a `Begin` tells the caller about the region it opens: the regions it
    /// opens inside need no ops of their own.
    #[inline]
    pub fn region(&self, op: mstack::RegionOp, tag: usize) -> bool {
        // (SOD-18: with `vk_native_model_walk` the ops wait in a buffer of this thread and reach the worker as one command)
        if self.walk_take(op, tag) {
            return true;
        }
        self.region_queued(op, tag);
        false
    }

    /// [`Emu::region`] when the op is not batched: one queue command.
    #[inline(never)]
    fn region_queued(&self, op: mstack::RegionOp, tag: usize) {
        use mstack::RegionOp as Op;
        // (EMU-RT2: one closure per kind of op, holding only the op's arguments: the push, the pop and the region's ends are one word of the
        // queue, a draw two, a transform three, instead of four each; every word written is a cache line the worker reads)
        match op {
            Op::Begin => self.post_pure(|| tag, |i| i.region_op(Op::Begin)),
            Op::End => self.post_pure(|| tag, |i| i.region_op(Op::End)),
            Op::Push => self.post_pure(|| tag, |i| i.region_op(Op::Push)),
            Op::Pop => self.post_pure(|| tag, |i| i.region_op(Op::Pop)),
            Op::Draw(mesh) => self.post_pure(|| tag, move |i| i.region_op(Op::Draw(mesh))),
            Op::Translate(x, y, z) => self.post_pure(|| tag, move |i| i.region_op(Op::Translate(x, y, z))),
            Op::Scale(x, y, z) => self.post_pure(|| tag, move |i| i.region_op(Op::Scale(x, y, z))),
            Op::Rotate(a, x, y, z) => self.post_pure(|| tag, move |i| i.region_op(Op::Rotate(a, x, y, z))),
        }
    }

    /// [`Emu::entity_draw`] under the modelview `at` (a part of a native matrix region: the emulator's own modelview is not the part's).
    pub fn entity_draw_at(&self, mesh: u32, tag: usize, at: &Mat4) {
        let at = *at;
        self.post_pure(|| tag, move |i| i.timed_entity_draw(mesh, Some(&at)));
    }

    /// Opens a native matrix region: the modelview matrix as the emulator holds it now (the top of the modelview stack), or `None` when the
    /// model code's matrix calls cannot be taken over - the matrix mode is not the modelview (they would change another stack), or a display
    /// list is being compiled (they are recorded, not run).
    pub fn entity_region_begin(&self, tag: usize) -> Option<Mat4> {
        self.run_pure(|| tag, |i| (i.comp.is_none() && i.st.matrix_mode == g::MODELVIEW).then(|| *i.st.modelview.top()))
    }

    /// Closes a native matrix region that changed the matrix: the emulator's modelview becomes `m` (what the same calls would have left).
    pub fn entity_region_end(&self, tag: usize, m: &Mat4) {
        self.run_pure(|| tag, |i| *i.st.modelview.top_mut() = *m);
    }
}
