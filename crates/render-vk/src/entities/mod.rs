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
//! The batch's state is tracked by the emulator's epoch: [`crate::emu::Emu::run`] counts every command that may change what a draw looks like;
//! the pure ones (colour, normal, texture coordinates, vertices, modelview transforms and queries: `run_pure`) do not. A part under an unchanged
//! epoch joins the batch without looking at the state; under a new epoch its [`batch::Prep`] is compared with the batch's and only a difference
//! ends the batch.

pub mod batch;
pub mod instance;
pub mod mesh;
pub mod mstack;

use std::sync::Arc;
use std::time::Instant;

use ash::vk;
use gpu_allocator::MemoryLocation;

use self::batch::{batchable, runs_into, Prep, Run, PART_INPUTS};
use self::instance::{is_affine, Instance, INSTANCE_SIZE};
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
    /// What a draw leaves in the GL state (the current normal and texture coordinate).
    leaves: Leaves,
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
    /// `MC_EMU_ENTITY_BATCH=0`: every part is recorded at once (debugging: the pictures of the batched and the unbatched path must be the same).
    unbatched: bool,
}

impl Default for EntityState {
    fn default() -> Self {
        EntityState::new()
    }
}

impl EntityState {
    pub fn new() -> EntityState {
        EntityState { meshes: Vec::new(), plan: ArenaPlan::new(ARENA_CHUNK), chunks: Vec::new(), cur: None, ids: Vec::new(), bytes: Vec::new(), run_buf: Vec::new(), unbatched: std::env::var("MC_EMU_ENTITY_BATCH").is_ok_and(|v| v.trim() == "0") }
    }

    /// Forgets the batch in progress (the emulator shuts down).
    pub fn drop_batch(&mut self) {
        self.cur = None;
        self.ids.clear();
        self.bytes.clear();
    }

    /// Releases the arena (the device is idle).
    pub fn destroy(&mut self, device: &Device) {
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
        if self.ent.meshes[m].pending.is_some() {
            if let Err(e) = self.upload_entity_mesh(m) {
                self.unsup.error("an entity mesh upload", &e);
                return;
            }
        }
        let mv = at.copied().unwrap_or_else(|| *self.st.modelview.top());
        let affine = is_affine(&mv);
        if !affine || !batchable(&self.st) {
            if !affine {
                self.unsupported("a model part under a modelview that is not affine");
            }
            // (the plain draw reads the emulator's modelview: it holds the part's for the length of the draw)
            let saved = at.map(|_| std::mem::replace(self.st.modelview.top_mut(), mv));
            self.draw_part_plain(m);
            if let Some(saved) = saved {
                *self.st.modelview.top_mut() = saved;
            }
            return;
        }
        let epoch = self.epoch;
        if self.ent.cur.as_ref().is_none_or(|c| c.epoch != epoch) {
            let (Some(gpu), Some(frame)) = (self.gpu.as_ref(), self.frame.as_ref()) else { return };
            let prep = Prep::of(&self.st, frame.ctx.color_format, gpu.dyn_blend);
            match self.ent.cur.as_mut() {
                Some(c) if c.prep == prep => c.epoch = epoch,
                _ => {
                    self.flush_entities();
                    self.ent.cur = Some(Cur { prep, epoch, tag: self.tag });
                }
            }
        }
        let st = &self.st;
        let inst = Instance::new(&mv, st.cap(g::LIGHTING), st.color, st.texcoord[1]);
        self.ent.bytes.extend_from_slice(&inst.to_bytes());
        self.ent.ids.push(mesh);
        self.prof.totals_mut().entity_instances += 1;
        self.leave_state(m);
        if self.ent.unbatched {
            self.flush_entities();
        }
    }

    /// What the part's display list leaves behind: the current normal and texture coordinate.
    fn leave_state(&mut self, m: usize) {
        let l = self.ent.meshes[m].leaves;
        self.st.normal = l.normal;
        self.st.texcoord[0] = l.uv;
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
        if let Some(t0) = t0 {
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
        if !frame.apply_viewport(&dev, cur.prep.viewport) {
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
        let set = gpu.inst_set(sl.buffer)?;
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
        frame.bind_textures(gpu, prof, cur.prep.tex)?;
        frame.bind_push(gpu, cur.prep.push.to_bytes());
        if frame.bound.inst != set {
            unsafe { raw.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, gpu.layout, 3, &[set], &[]) };
            frame.bound.inst = set;
        }
        if frame.bound.ibuf != gpu.quad_ib.buffer {
            unsafe { raw.cmd_bind_index_buffer(cmd, gpu.quad_ib.buffer, 0, vk::IndexType::UINT32) };
            frame.bound.ibuf = gpu.quad_ib.buffer;
        }
        for r in &runs {
            let m = &ent.meshes[r.mesh as usize];
            let Some(buffer) = ent.chunks.get(m.chunk).and_then(|c| c.as_ref()).map(|b| b.buffer) else { continue };
            if frame.bound.vbuf != buffer {
                unsafe { raw.cmd_bind_vertex_buffers(cmd, 0, &[buffer], &[0]) };
                frame.bound.vbuf = buffer;
            }
            unsafe { raw.cmd_draw_indexed(cmd, m.vertices / 4 * 6, r.count, 0, (m.offset / VERTEX_STRIDE as u64) as i32, base + r.first_instance) };
            prof.draw(cur.tag, u64::from(m.vertices) * u64::from(r.count));
        }
        let t = prof.totals_mut();
        t.entity_batches += 1;
        t.entity_draws += runs.len() as u64;
        ent.run_buf = runs;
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

    /// Draws a registered mesh under the current GL state. `tag` is the profile tag of the subsystem drawing (`render_gl::emu_tag`).
    pub fn entity_draw(&self, mesh: u32, tag: usize) {
        self.run_pure(|| tag, |i| i.entity_draw(mesh, None));
    }

    /// [`Emu::entity_draw`] under the modelview `at` (a part of a native matrix region: the emulator's own modelview is not the part's).
    pub fn entity_draw_at(&self, mesh: u32, tag: usize, at: &Mat4) {
        self.run_pure(|| tag, |i| i.entity_draw(mesh, Some(at)));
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
