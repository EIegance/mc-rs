//! One 3D view's GPU scene (ST-VK): the chunk meshes in vertex arenas, the compute culling, the draws, the far field and the x-ray volume.
//!
//! **Meshes.** A chunk's opaque and see-through meshes (16-byte vertices, 6 per quad) are copied into big storage buffers (slabs of 4 M vertices, placed by
//! [`SlabSet`]); the vertex shader pulls them with `vertex_index`, so there is no vertex format and one draw can cover any range. Each frame the CPU writes
//! one 32-byte record per chunk (its box in render space and its range); `cs_cull` tests the boxes against the frustum and appends the indirect draws of
//! the visible ones to a command buffer whose count the draw reads (`vkCmdDrawIndirectCount`). A device without multi-draw indirect, or `MC_STUDIO_CPU_CULL=1`,
//! draws the CPU-culled list one chunk at a time instead.
//!
//! **Sync.** The frame's first command is a barrier that waits for every earlier frame's reads before the copies begin, so a region freed and handed out again
//! in the same frame is never overwritten under a draw that still reads it.
//!
//! **See-through meshes** are drawn per chunk from the far chunks to the near ones; the quads of a chunk are sorted again (CPU, a few chunks a frame) when the eye
//! has moved.

use std::collections::HashMap;
use std::sync::Arc;

use ash::vk;

use super::arena::{Place, SlabSet};
use super::far::FarField;
use super::pipes::Pipes;
use super::proj;
use super::util::{self, GpuBuffer, HostBuffer, Image, Stage};
use super::xray::Volume;
use super::pipes::{DEPTH_FORMAT, VIEW_FORMAT};
use super::{AtlasUpload, QueueItem, SceneParams, SceneQueue};
use crate::device::Device;
use crate::error::VkError;
use crate::particles::{Fog, FogMode, FrameState, ParticlePass, TextureSlot};

/// Vertices per slab (64 MiB).
pub const SLAB_VERTS: u32 = 1 << 22;
pub const MAX_SLABS: usize = 16;
/// Chunk records per slab.
pub const REC_CAP: usize = 4096;
/// Bytes of mesh a frame stages at most.
pub const UPLOAD_BUDGET: usize = 24 << 20;
/// Chunks whose see-through quads are sorted again per frame at most.
pub const RESORT_PER_FRAME: usize = 6;
const VERTEX_BYTES: u64 = 16;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Rec {
    bmin: [f32; 3],
    first: u32,
    bmax: [f32; 3],
    count: u32,
}

/// The uniform block of `studio_scene.wgsl` (and the far and x-ray shaders).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Globals {
    pub mvp: [f32; 16],
    pub inv_mvp: [f32; 16],
    pub planes: [[f32; 4]; 6],
    pub eye: [f32; 4],
    pub fog: [f32; 4],
    pub fog_color: [f32; 4],
    pub sky_top: [f32; 4],
    pub sky_horizon: [f32; 4],
    pub misc: [f32; 4],
    pub screen: [f32; 4],
    pub counts: [u32; 4],
}

/// The particles' lightmap (ARGB, index = sky * 16 + block) for a day light of `daylight` (0 to 1), and the light coordinate of a particle without its own
/// (full sky light). Block light is not dimmed, so an emissive particle stays bright at night.
pub fn particle_light(daylight: f32) -> ([u32; 256], u32) {
    let mut map = [0u32; 256];
    for sky in 0..16usize {
        for block in 0..16usize {
            let v = (block as f32 / 15.0).max(sky as f32 / 15.0 * daylight.clamp(0.0, 1.0));
            let c = (v * 255.0 + 0.5) as u32;
            map[sky * 16 + block] = 0xFF00_0000 | c << 16 | c << 8 | c;
        }
    }
    (map, 15 << 20)
}

/// What a fully dark picture multiplies the colours with (the shaders carry the same three numbers).
pub const NIGHT: [f32; 3] = [0.2, 0.22, 0.34];

/// The sky's top and horizon colours.
pub fn sky_colors(dark: bool, gradient: bool, flat: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    if !gradient {
        (flat, flat)
    } else if dark {
        ([0.07, 0.085, 0.12], [0.14, 0.165, 0.21])
    } else {
        ([0.33, 0.52, 0.85], [0.72, 0.83, 0.94])
    }
}

/// The frame's uniform block for `p` on a `size` view.
pub fn build_globals(p: &SceneParams, size: [u32; 2]) -> Globals {
    let vk = proj::gl_to_vk(&p.mvp);
    let (mut top, mut horizon) = sky_colors(p.dark, p.look.sky, p.flat_sky);
    // ATM-5: a previewed atmosphere's haze takes the place of the Studio's (and tints the horizon); none = exactly the old values
    let atmos = p.atmos_fog.filter(|_| p.look.fog && p.fog.is_some());
    let mut fog_rgb = horizon;
    let fog = match (atmos, p.fog.filter(|_| p.look.fog)) {
        (Some(a), _) => {
            fog_rgb = a.color;
            for (h, c) in horizon.iter_mut().zip(a.color) {
                *h += (c - *h) * a.sky_tint.clamp(0.0, 1.0);
            }
            [a.start, a.end, a.strength.clamp(0.0, 1.0), 1.0]
        }
        (None, Some((s, e))) => [s, e, if p.dark { 0.55 } else { 0.8 }, 1.0],
        (None, None) => [0.0, 1.0, 0.0, 0.0],
    };
    // ATM-5: the time of day. At night the sky, the haze and (in the shaders, `misc.z`) the terrain take the game's cold dark blue; 0 is exactly the day
    let k = p.darkness.clamp(0.0, 1.0);
    if k > 0.0 {
        let dim = |c: [f32; 3]| [0, 1, 2].map(|i| c[i] * (1.0 - k + NIGHT[i] * k));
        top = dim(top);
        horizon = dim(horizon);
        fog_rgb = dim(fog_rgb);
    }
    let ghost = p.ore_view && p.look.ore_ghost;
    Globals {
        mvp: vk,
        inv_mvp: proj::invert(&vk),
        planes: proj::frustum_planes(&vk),
        eye: [p.eye[0], p.eye[1], p.eye[2], 0.0],
        fog,
        fog_color: [fog_rgb[0], fog_rgb[1], fog_rgb[2], 1.0],
        sky_top: [top[0], top[1], top[2], 1.0],
        sky_horizon: [horizon[0], horizon[1], horizon[2], 1.0],
        misc: [p.look.sun as u32 as f32, ghost as u32 as f32, k, 0.0],
        screen: [size[0] as f32, size[1] as f32, 0.0, 0.0],
        counts: [0; 4],
    }
}

struct SlabSlot {
    recs: HostBuffer,
    cmds: GpuBuffer,
    counter: GpuBuffer,
    set1: vk::DescriptorSet,
}

struct Slab {
    vbuf: GpuBuffer,
    slots: Vec<SlabSlot>,
    /// Per frame slot: the records written for it.
    rec_count: Vec<u32>,
    /// Chunk key -> record index of the frame being prepared.
    rec_index: HashMap<(i32, i32), u32>,
}

struct Heap {
    book: SlabSet,
    slabs: Vec<Slab>,
}

#[derive(Clone, Copy, Debug)]
struct Placed {
    slab: u32,
    first: u32,
    count: u32,
}

#[derive(Default)]
struct Chunk {
    opaque: Option<Placed>,
    trans: Option<Placed>,
    /// The see-through quads on the CPU, kept for the sort.
    trans_cpu: Vec<[u32; 4]>,
    sorted_for: Option<[f32; 3]>,
    y: (f32, f32),
}

pub struct Scene {
    device: Arc<Device>,
    pipes: Arc<Pipes>,
    pub queue: Arc<SceneQueue>,
    fif: usize,
    pool: vk::DescriptorPool,
    globals: Vec<HostBuffer>,
    /// Per frame slot: the set with the nearest-filtered atlas and the one with the mip-mapped atlas.
    set0: Vec<[vk::DescriptorSet; 2]>,
    atlas: Image,
    opaque: Heap,
    trans: Heap,
    chunks: HashMap<(i32, i32), Chunk>,
    far: Option<FarField>,
    volume: Option<Volume>,
    gpu_cull: bool,
    /// The frame being prepared.
    planes: [[f32; 4]; 6],
    visible_opaque: Vec<(i32, i32)>,
    /// Far to near.
    visible_trans: Vec<(i32, i32)>,
    last_uploaded: usize,
    /// ATM-5: the game's particle pass in forward-Z mode (made when a frame first has particles) and the revision of the textures it holds.
    particles: Option<ParticlePass>,
    particle_rev: Option<u64>,
}

impl Scene {
    pub fn new(device: &Arc<Device>, pipes: &Arc<Pipes>, queue: Arc<SceneQueue>, fif: usize) -> Result<Scene, VkError> {
        use vk::DescriptorType as D;
        let sets = (fif * 2 + MAX_SLABS * 2 * fif) as u32;
        let pool = util::pool(
            device,
            sets,
            &[(D::UNIFORM_BUFFER, (fif * 2) as u32), (D::SAMPLED_IMAGE, (fif * 2) as u32), (D::SAMPLER, (fif * 2) as u32), (D::STORAGE_BUFFER, (MAX_SLABS * 2 * fif * 4) as u32)],
            false,
        )?;
        let mut globals = Vec::new();
        for _ in 0..fif {
            globals.push(HostBuffer::new(device, std::mem::size_of::<Globals>() as u64, vk::BufferUsageFlags::UNIFORM_BUFFER, gpu_allocator::MemoryLocation::CpuToGpu, "studio globals")?);
        }
        let atlas = dummy_atlas(device)?;
        let mut set0 = Vec::new();
        for g in &globals {
            let mut pair = [vk::DescriptorSet::null(); 2];
            for (i, sampler) in [pipes.atlas_nearest, pipes.atlas_mips].into_iter().enumerate() {
                let set = util::alloc_set(device, pool, pipes.set0_layout)?;
                util::write_buffer(device, set, 0, D::UNIFORM_BUFFER, g.buffer, g.size);
                util::write_image(device, set, 1, D::SAMPLED_IMAGE, atlas.view, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL, vk::Sampler::null());
                util::write_sampler(device, set, 2, sampler);
                pair[i] = set;
            }
            set0.push(pair);
        }
        let gpu_cull = device.has_indirect_draws() && std::env::var_os("MC_STUDIO_CPU_CULL").is_none_or(|v| v == "0");
        Ok(Scene {
            device: device.clone(),
            pipes: pipes.clone(),
            queue,
            fif,
            pool,
            globals,
            set0,
            atlas,
            opaque: Heap { book: SlabSet::new(SLAB_VERTS, MAX_SLABS), slabs: Vec::new() },
            trans: Heap { book: SlabSet::new(SLAB_VERTS, MAX_SLABS), slabs: Vec::new() },
            chunks: HashMap::new(),
            far: None,
            volume: None,
            gpu_cull,
            planes: [[0.0; 4]; 6],
            visible_opaque: Vec::new(),
            visible_trans: Vec::new(),
            last_uploaded: 0,
            particles: None,
            particle_rev: None,
        })
    }

    pub fn id(&self) -> u64 {
        self.queue.id()
    }

    pub fn uses_gpu_cull(&self) -> bool {
        self.gpu_cull
    }

    fn new_slab(&mut self, trans: bool) -> Result<(), VkError> {
        use vk::DescriptorType as D;
        let usage = vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST;
        let vbuf = GpuBuffer::new(&self.device, SLAB_VERTS as u64 * VERTEX_BYTES, usage, "studio vertices")?;
        let mut slots = Vec::new();
        for _ in 0..self.fif {
            let recs = HostBuffer::new(&self.device, (REC_CAP * std::mem::size_of::<Rec>()) as u64, vk::BufferUsageFlags::STORAGE_BUFFER, gpu_allocator::MemoryLocation::CpuToGpu, "studio chunk records")?;
            let cmds = GpuBuffer::new(&self.device, (REC_CAP * 16) as u64, vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::INDIRECT_BUFFER | vk::BufferUsageFlags::TRANSFER_DST, "studio draw commands")?;
            let counter = GpuBuffer::new(&self.device, 16, vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::INDIRECT_BUFFER | vk::BufferUsageFlags::TRANSFER_DST, "studio draw count")?;
            let set1 = util::alloc_set(&self.device, self.pool, self.pipes.scene_set1_layout)?;
            util::write_buffer(&self.device, set1, 0, D::STORAGE_BUFFER, vbuf.buffer, vbuf.size);
            util::write_buffer(&self.device, set1, 1, D::STORAGE_BUFFER, recs.buffer, recs.size);
            util::write_buffer(&self.device, set1, 2, D::STORAGE_BUFFER, cmds.buffer, cmds.size);
            util::write_buffer(&self.device, set1, 3, D::STORAGE_BUFFER, counter.buffer, counter.size);
            slots.push(SlabSlot { recs, cmds, counter, set1 });
        }
        let slab = Slab { vbuf, slots, rec_count: vec![0; self.fif], rec_index: HashMap::new() };
        let heap = if trans { &mut self.trans } else { &mut self.opaque };
        heap.slabs.push(slab);
        heap.book.add_slab();
        Ok(())
    }

    /// A range for `n` vertices in the opaque or the see-through heap, adding a slab when needed; `None` when the heap cannot hold it.
    fn place(&mut self, trans: bool, n: u32) -> Result<Option<Placed>, VkError> {
        loop {
            let heap = if trans { &mut self.trans } else { &mut self.opaque };
            match heap.book.alloc(n) {
                Place::At { slab, first } => return Ok(Some(Placed { slab, first, count: n })),
                Place::NewSlab => self.new_slab(trans)?,
                Place::TooBig | Place::Full => return Ok(None),
            }
        }
    }

    fn release(&mut self, c: &Chunk) {
        if let Some(p) = c.opaque {
            self.opaque.book.free(p.slab, p.first, p.count);
        }
        if let Some(p) = c.trans {
            self.trans.book.free(p.slab, p.first, p.count);
        }
    }

    fn copy_to(&self, cmd: vk::CommandBuffer, stage: &Stage, src: u64, trans: bool, p: Placed, bytes: u64) {
        let heap = if trans { &self.trans } else { &self.opaque };
        let slab = &heap.slabs[p.slab as usize];
        let region = [vk::BufferCopy::default().src_offset(src).dst_offset(p.first as u64 * VERTEX_BYTES).size(bytes)];
        // SAFETY: `cmd` is recording outside a rendering scope; the regions lie inside the staging buffer and the slab
        unsafe { self.device.raw().cmd_copy_buffer(cmd, stage.buf.buffer, slab.vbuf.buffer, &region) };
    }

    /// Stages one chunk's meshes; `Ok(false)` when the staging buffer has no room for them now.
    fn upload_chunk(&mut self, cmd: vk::CommandBuffer, stage: &mut Stage, key: (i32, i32), opaque: &[u8], trans: &[u8], y: (f32, f32)) -> Result<bool, VkError> {
        let need = (opaque.len() + trans.len() + 32) as u64;
        if need > stage.room() {
            return Ok(false);
        }
        if let Some(old) = self.chunks.remove(&key) {
            self.release(&old);
        }
        let mut chunk = Chunk { y, ..Chunk::default() };
        for (is_trans, bytes) in [(false, opaque), (true, trans)] {
            let n = (bytes.len() / VERTEX_BYTES as usize) as u32;
            if n == 0 {
                continue;
            }
            let Some(p) = self.place(is_trans, n)? else {
                self.queue.report(|s| s.error = Some(format!("the 3D view's mesh memory is full (chunk {}, {})", key.0, key.1)));
                continue;
            };
            let used = &bytes[..n as usize * VERTEX_BYTES as usize];
            let Some(at) = stage.push(used)? else { return Ok(false) };
            self.copy_to(cmd, stage, at, is_trans, p, used.len() as u64);
            if is_trans {
                chunk.trans = Some(p);
                chunk.trans_cpu = used.as_chunks::<16>().0.iter().map(|v| [0, 4, 8, 12].map(|o| u32::from_le_bytes([v[o], v[o + 1], v[o + 2], v[o + 3]]))).collect();
            } else {
                chunk.opaque = Some(p);
            }
        }
        if chunk.opaque.is_some() || chunk.trans.is_some() {
            self.chunks.insert(key, chunk);
        }
        Ok(true)
    }

    fn upload_atlas(&mut self, cmd: vk::CommandBuffer, stage: &mut Stage, a: &AtlasUpload) -> Result<(), VkError> {
        let mips = a.levels.len() as u32;
        if mips == 0 || a.layers == 0 || a.tile == 0 {
            return Ok(());
        }
        let img = Image::new_array(
            &self.device,
            vk::Extent2D { width: a.tile, height: a.tile },
            vk::Format::R8G8B8A8_UNORM,
            vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST,
            vk::ImageAspectFlags::COLOR,
            a.layers,
            mips,
            "studio atlas",
        )?;
        let mut regions = Vec::new();
        for (k, px) in a.levels.iter().enumerate() {
            let s = (a.tile >> k).max(1);
            if px.len() != (s * s * 4 * a.layers) as usize {
                return Ok(());
            }
            let Some(at) = stage.push(px)? else { return Ok(()) };
            regions.push(
                vk::BufferImageCopy::default()
                    .buffer_offset(at)
                    .image_subresource(vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).mip_level(k as u32).base_array_layer(0).layer_count(a.layers))
                    .image_extent(vk::Extent3D { width: s, height: s, depth: 1 }),
            );
        }
        util::transition(&self.device, cmd, &img, vk::ImageLayout::UNDEFINED, vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::PipelineStageFlags::TOP_OF_PIPE, vk::AccessFlags::empty(), vk::PipelineStageFlags::TRANSFER, vk::AccessFlags::TRANSFER_WRITE);
        // SAFETY: `cmd` is recording outside a rendering scope; the image is in TRANSFER_DST_OPTIMAL
        unsafe { self.device.raw().cmd_copy_buffer_to_image(cmd, stage.buf.buffer, img.image, vk::ImageLayout::TRANSFER_DST_OPTIMAL, &regions) };
        util::transition(
            &self.device,
            cmd,
            &img,
            vk::ImageLayout::TRANSFER_DST_OPTIMAL,
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            vk::PipelineStageFlags::TRANSFER,
            vk::AccessFlags::TRANSFER_WRITE,
            vk::PipelineStageFlags::FRAGMENT_SHADER,
            vk::AccessFlags::SHADER_READ,
        );
        // The old atlas may still be sampled by a frame in flight: wait for the device, then point every set at the new image.
        // SAFETY: the device handle is valid; the wait only blocks this thread
        unsafe { self.device.raw().device_wait_idle() }.map_err(|e| VkError::Vk("vkDeviceWaitIdle", e))?;
        for pair in &self.set0 {
            for set in pair {
                util::write_image(&self.device, *set, 1, vk::DescriptorType::SAMPLED_IMAGE, img.view, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL, vk::Sampler::null());
            }
        }
        self.atlas = img;
        Ok(())
    }

    /// Takes the queue's work, stages it into `cmd` (the frame's upload buffer, outside any rendering scope), sorts the see-through quads, tests the chunks
    /// against the frustum and writes the frame's globals and chunk records for `slot`.
    pub fn prepare(&mut self, cmd: vk::CommandBuffer, slot: usize, stage: &mut Stage, p: &SceneParams, size: [u32; 2]) -> Result<(), VkError> {
        if let Some(a) = self.queue.take_atlas() {
            self.upload_atlas(cmd, stage, &a)?;
        }
        let (clear, ups) = self.queue.take_far();
        if clear {
            if let Some(f) = self.far.as_mut() {
                f.clear();
            }
        }
        if !ups.is_empty() {
            if self.far.is_none() {
                self.far = Some(FarField::new(&self.device, &self.pipes, self.fif)?);
            }
            if let Some(f) = self.far.as_mut() {
                if FarField::staging_bytes(&ups) <= stage.room() {
                    f.apply(cmd, &mut stage.buf, &mut stage.cursor, &ups)?;
                } else {
                    // (no room this frame: the levels go back to the queue for the next)
                    for u in ups {
                        self.queue.push_far(u);
                    }
                }
            }
        }
        let start = stage.cursor;
        let items = self.queue.take_items(|bytes| ((stage.cursor - start) as usize + bytes) < UPLOAD_BUDGET && (stage.cursor as usize + bytes) < stage.capacity() as usize / 2);
        let mut rest = items.into_iter();
        let mut deferred: Vec<QueueItem> = Vec::new();
        while let Some(item) = rest.next() {
            match item {
                QueueItem::Chunk { cx, cz, opaque, trans, y_range } => {
                    if !self.upload_chunk(cmd, stage, (cx, cz), &opaque, &trans, y_range)? {
                        if stage.cursor == 0 {
                            self.queue.report(|s| s.error = Some(format!("chunk {cx}, {cz} is too big to upload")));
                            continue;
                        }
                        deferred.push(QueueItem::Chunk { cx, cz, opaque, trans, y_range });
                        deferred.extend(rest.by_ref());
                        break;
                    }
                }
                QueueItem::Keep(x0, z0, x1, z1) => {
                    let gone: Vec<(i32, i32)> = self.chunks.keys().filter(|k| k.0 < x0 || k.0 > x1 || k.1 < z0 || k.1 > z1).copied().collect();
                    for k in gone {
                        if let Some(c) = self.chunks.remove(&k) {
                            self.release(&c);
                        }
                    }
                    if let Some(v) = self.volume.as_mut() {
                        let ops = v.map.keep(x0, z0, x1, z1);
                        if Volume::staging_bytes(&ops) <= stage.room() {
                            v.apply(cmd, &mut stage.buf, &mut stage.cursor, &ops)?;
                        }
                    }
                }
                QueueItem::Volume(setup) => {
                    if self.volume.as_ref().is_none_or(|v| v.map.setup() != setup) {
                        // (the old buffers may be in flight)
                        // SAFETY: the device handle is valid
                        unsafe { self.device.raw().device_wait_idle() }.map_err(|e| VkError::Vk("vkDeviceWaitIdle", e))?;
                        self.volume = Some(Volume::new(&self.device, &self.pipes, setup)?);
                    }
                }
                QueueItem::VolumeChunk(c) => {
                    if let Some(v) = self.volume.as_mut() {
                        let ops = v.map.set_chunk(&c);
                        if Volume::staging_bytes(&ops) <= stage.room() {
                            v.apply(cmd, &mut stage.buf, &mut stage.cursor, &ops)?;
                        } else if stage.cursor > 0 {
                            deferred.push(QueueItem::VolumeChunk(c));
                            deferred.extend(rest.by_ref());
                            break;
                        }
                    }
                }
            }
        }
        if !deferred.is_empty() {
            self.queue.requeue_front(deferred);
        }
        self.last_uploaded = (stage.cursor - start) as usize;

        // -- the frame's view
        let g = build_globals(p, size);
        self.planes = g.planes;
        self.cull_cpu(p);
        self.resort(cmd, stage, p)?;
        self.write_frame(slot, &g, p)?;

        let (resident, triangles) = (self.chunks.len(), self.chunks.values().map(|c| (c.opaque.map_or(0, |p| p.count) + c.trans.map_or(0, |p| p.count)) as usize / 3).sum::<usize>());
        let (drawn, uploaded) = (self.visible_opaque.len(), self.last_uploaded);
        let (bricks, dropped) = self.volume.as_ref().map_or((0, 0), |v| (v.map.live(), v.map.dropped));
        let pending = self.queue.pending();
        self.queue.report(|s| {
            s.drawn = drawn;
            s.resident = resident;
            s.triangles = triangles;
            s.uploaded_bytes = uploaded;
            s.volume_bricks = bricks;
            s.volume_dropped = dropped;
        });
        self.queue.set_wants_repaint(pending > 0);
        Ok(())
    }

    fn origin(key: (i32, i32), anchor: (i32, i32)) -> (f32, f32) {
        ((key.0 * 16 - anchor.0) as f32, (key.1 * 16 - anchor.1) as f32)
    }

    /// The chunks inside the frustum (the CPU mirror of the GPU test), and the see-through ones far to near.
    fn cull_cpu(&mut self, p: &SceneParams) {
        self.visible_opaque.clear();
        let mut trans: Vec<(f32, (i32, i32))> = Vec::new();
        for (key, c) in &self.chunks {
            let (ox, oz) = Self::origin(*key, p.anchor);
            let (min, max) = ([ox - 0.5, c.y.0 - 0.5, oz - 0.5], [ox + 16.5, c.y.1 + 0.5, oz + 16.5]);
            if proj::aabb_outside(&self.planes, min, max) {
                continue;
            }
            if c.opaque.is_some() {
                self.visible_opaque.push(*key);
            }
            if c.trans.is_some() {
                let mid = [ox + 8.0, (c.y.0 + c.y.1) * 0.5, oz + 8.0];
                let d = [mid[0] - p.eye[0], mid[1] - p.eye[1], mid[2] - p.eye[2]];
                trans.push((d[0] * d[0] + d[1] * d[1] + d[2] * d[2], *key));
            }
        }
        trans.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal).then(a.1.cmp(&b.1)));
        self.visible_trans = trans.into_iter().map(|t| t.1).collect();
    }

    /// Sorts the see-through quads of the nearest chunks again when the eye has moved, and stages the result.
    fn resort(&mut self, cmd: vk::CommandBuffer, stage: &mut Stage, p: &SceneParams) -> Result<(), VkError> {
        let ghost = p.ore_view && p.look.ore_ghost;
        if ghost || p.xray.is_some() {
            return Ok(());
        }
        let mut done = 0;
        let order: Vec<(i32, i32)> = self.visible_trans.iter().rev().copied().collect();
        for key in order {
            if done >= RESORT_PER_FRAME {
                break;
            }
            let (ox, oz) = Self::origin(key, p.anchor);
            let Some(c) = self.chunks.get_mut(&key) else { continue };
            let Some(placed) = c.trans else { continue };
            if c.trans_cpu.len() < 12 {
                continue;
            }
            let moved = c.sorted_for.is_none_or(|e| {
                let d = [e[0] - p.eye[0], e[1] - p.eye[1], e[2] - p.eye[2]];
                let dist = ((ox + 8.0 - p.eye[0]).powi(2) + (oz + 8.0 - p.eye[2]).powi(2)).sqrt();
                d[0] * d[0] + d[1] * d[1] + d[2] * d[2] > (0.5f32.max(dist * 0.01)).powi(2)
            });
            if !moved {
                continue;
            }
            let bytes = c.trans_cpu.len() * 16;
            if (bytes as u64 + 16) > stage.room() {
                break;
            }
            let eye16 = [(p.eye[0] - ox) * 16.0, p.eye[1] * 16.0, (p.eye[2] - oz) * 16.0];
            proj::sort_quads_back_to_front(&mut c.trans_cpu, eye16);
            c.sorted_for = Some(p.eye);
            let raw: Vec<u8> = c.trans_cpu.iter().flat_map(|v| v.iter().flat_map(|w| w.to_le_bytes())).collect();
            let Some(at) = stage.push(&raw)? else { break };
            self.copy_to(cmd, stage, at, true, placed, raw.len() as u64);
            done += 1;
        }
        Ok(())
    }

    fn write_frame(&mut self, slot: usize, g: &Globals, p: &SceneParams) -> Result<(), VkError> {
        // SAFETY: `Globals` is repr(C) plain f32 / u32 data without padding (all fields are multiples of 16 bytes)
        let bytes = unsafe { std::slice::from_raw_parts(g as *const Globals as *const u8, std::mem::size_of::<Globals>()) };
        self.globals[slot].write(0, bytes)?;
        for trans in [false, true] {
            let heap = if trans { &mut self.trans } else { &mut self.opaque };
            for (si, slab) in heap.slabs.iter_mut().enumerate() {
                slab.rec_index.clear();
                let mut recs: Vec<Rec> = Vec::new();
                for (key, c) in &self.chunks {
                    let Some(pl) = (if trans { c.trans } else { c.opaque }) else { continue };
                    if pl.slab as usize != si || recs.len() >= REC_CAP {
                        continue;
                    }
                    let (ox, oz) = Self::origin(*key, p.anchor);
                    slab.rec_index.insert(*key, recs.len() as u32);
                    recs.push(Rec { bmin: [ox, c.y.0, oz], first: pl.first, bmax: [ox + 16.0, c.y.1, oz + 16.0], count: pl.count });
                }
                slab.rec_count[slot] = recs.len() as u32;
                if !recs.is_empty() {
                    slab.slots[slot].recs.write(0, util::bytes_of(&recs))?;
                }
            }
        }
        Ok(())
    }

    fn set0_for(&self, slot: usize, mips: bool) -> vk::DescriptorSet {
        self.set0[slot][mips as usize]
    }

    /// The culling compute pass for the opaque heap (outside a rendering scope).
    pub fn record_cull(&mut self, cmd: vk::CommandBuffer, slot: usize, p: &SceneParams) {
        if !self.gpu_cull {
            return;
        }
        let d = self.device.raw();
        let counted = self.device.has_indirect_count();
        let set0 = self.set0_for(slot, p.look.mips);
        for slab in &self.opaque.slabs {
            let n = slab.rec_count[slot];
            if n == 0 {
                continue;
            }
            let s = &slab.slots[slot];
            // SAFETY: `cmd` is recording outside a rendering scope; every buffer and set is alive for the frame
            unsafe {
                d.cmd_fill_buffer(cmd, s.counter.buffer, 0, 4, 0);
                if !counted {
                    d.cmd_fill_buffer(cmd, s.cmds.buffer, 0, n as u64 * 16, 0);
                }
            }
            util::memory_barrier(&self.device, cmd, vk::PipelineStageFlags::TRANSFER, vk::AccessFlags::TRANSFER_WRITE, vk::PipelineStageFlags::COMPUTE_SHADER, vk::AccessFlags::SHADER_READ | vk::AccessFlags::SHADER_WRITE);
            // SAFETY: as above
            unsafe {
                d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, self.pipes.cull);
                d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::COMPUTE, self.pipes.scene_layout, 0, &[set0, s.set1], &[]);
                d.cmd_push_constants(cmd, self.pipes.scene_layout, vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT | vk::ShaderStageFlags::COMPUTE, 0, &n.to_le_bytes());
                d.cmd_dispatch(cmd, n.div_ceil(64), 1, 1);
            }
            util::memory_barrier(&self.device, cmd, vk::PipelineStageFlags::COMPUTE_SHADER, vk::AccessFlags::SHADER_WRITE, vk::PipelineStageFlags::DRAW_INDIRECT, vk::AccessFlags::INDIRECT_COMMAND_READ);
        }
    }

    fn push_pass(&self, cmd: vk::CommandBuffer, pass: u32) {
        // SAFETY: `cmd` is recording
        unsafe {
            self.device.raw().cmd_push_constants(cmd, self.pipes.scene_layout, vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT | vk::ShaderStageFlags::COMPUTE, 0, &pass.to_le_bytes());
        }
    }

    fn draw_opaque(&self, cmd: vk::CommandBuffer, slot: usize, pipeline: vk::Pipeline, pass: u32) {
        let d = self.device.raw();
        let counted = self.device.has_indirect_count();
        // SAFETY: `cmd` is recording inside the scene's rendering scope; the pipeline matches its attachments
        unsafe { d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, pipeline) };
        self.push_pass(cmd, pass);
        for (si, slab) in self.opaque.slabs.iter().enumerate() {
            let n = slab.rec_count[slot];
            if n == 0 {
                continue;
            }
            let s = &slab.slots[slot];
            // SAFETY: as above; the commands were written by this frame's culling pass
            unsafe {
                d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, self.pipes.scene_layout, 1, &[s.set1], &[]);
                if self.gpu_cull {
                    if counted {
                        d.cmd_draw_indirect_count(cmd, s.cmds.buffer, 0, s.counter.buffer, 0, n, 16);
                    } else {
                        d.cmd_draw_indirect(cmd, s.cmds.buffer, 0, n, 16);
                    }
                } else {
                    for key in &self.visible_opaque {
                        let Some(c) = self.chunks.get(key) else { continue };
                        let Some(pl) = c.opaque else { continue };
                        if pl.slab as usize != si {
                            continue;
                        }
                        if let Some(idx) = slab.rec_index.get(key) {
                            d.cmd_draw(cmd, pl.count, 1, pl.first, *idx);
                        }
                    }
                }
            }
        }
    }

    fn draw_trans(&self, cmd: vk::CommandBuffer, slot: usize, pipeline: vk::Pipeline, pass: u32, near_to_far: bool) {
        let d = self.device.raw();
        // SAFETY: `cmd` is recording inside the scene's rendering scope
        unsafe { d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, pipeline) };
        self.push_pass(cmd, pass);
        let mut bound: Option<u32> = None;
        let keys: Box<dyn Iterator<Item = &(i32, i32)>> = if near_to_far { Box::new(self.visible_trans.iter().rev()) } else { Box::new(self.visible_trans.iter()) };
        for key in keys {
            let Some(c) = self.chunks.get(key) else { continue };
            let Some(pl) = c.trans else { continue };
            let slab = &self.trans.slabs[pl.slab as usize];
            let Some(idx) = slab.rec_index.get(key) else { continue };
            // SAFETY: as above
            unsafe {
                if bound != Some(pl.slab) {
                    d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, self.pipes.scene_layout, 1, &[slab.slots[slot].set1], &[]);
                    bound = Some(pl.slab);
                }
                d.cmd_draw(cmd, pl.count, 1, pl.first, *idx);
            }
        }
    }

    /// Draws the sky, the terrain and the far field inside the scene's rendering scope (colour and depth cleared, viewport and scissor set).
    pub fn record_world(&mut self, cmd: vk::CommandBuffer, slot: usize, p: &SceneParams, extent: vk::Extent2D) -> Result<(), VkError> {
        let d = self.device.raw();
        let set0 = self.set0_for(slot, p.look.mips);
        // the sky
        // SAFETY: `cmd` is recording inside a rendering scope that matches the pipelines
        unsafe {
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, self.pipes.sky);
            d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, self.pipes.scene_layout, 0, &[set0], &[]);
        }
        self.push_pass(cmd, 0);
        // SAFETY: as above
        unsafe { d.cmd_draw(cmd, 3, 1, 0, 0) };
        let ghost = p.ore_view && p.look.ore_ghost;
        if ghost {
            // the whole world as one fresnel ghost layer, then the nearest solid things (the ores) on top of it
            self.draw_trans(cmd, slot, self.pipes.ghost_pre, 2, true);
            self.draw_trans(cmd, slot, self.pipes.ghost_col, 3, true);
            self.clear_depth(cmd, extent);
            self.draw_opaque(cmd, slot, self.pipes.opaque, 0);
        } else if p.xray.is_some() {
            // the terrain as a ghost, the volume is drawn over it afterwards
            self.draw_opaque(cmd, slot, self.pipes.ghost_pre, 2);
            self.draw_opaque(cmd, slot, self.pipes.ghost_col, 3);
        } else {
            self.draw_opaque(cmd, slot, self.pipes.opaque, 0);
            if let (Some(far), Some(f)) = (p.far.as_ref(), self.far.as_mut()) {
                // (the far field's layout shares set 0's layout; it binds the set again)
                f.record(cmd, set0, slot, p, far)?;
            }
            self.draw_trans(cmd, slot, self.pipes.trans, 1, false);
        }
        Ok(())
    }

    /// ATM-5: makes the particle pass when a frame first has particles and uploads their textures when they are new (before the scene's rendering scope: the
    /// upload runs its own submit). A failure is reported in the scene's stats and the particles are left out.
    pub fn prepare_particles(&mut self, p: &SceneParams) {
        let Some(sp) = p.particles.as_ref() else { return };
        if self.particles.is_none() {
            match ParticlePass::new_forward(&self.device, VIEW_FORMAT, DEPTH_FORMAT, self.fif) {
                Ok(pass) => self.particles = Some(pass),
                Err(e) => {
                    self.queue.report(|s| s.error = Some(format!("the particle pass: {e}")));
                    return;
                }
            }
        }
        let (Some(pass), Some(t)) = (self.particles.as_mut(), sp.textures.as_ref()) else { return };
        if self.particle_rev == Some(t.rev) {
            return;
        }
        self.particle_rev = Some(t.rev);
        for (slot, tex) in [(TextureSlot::Sheet, &t.sheet), (TextureSlot::Content, &t.content)] {
            if let Some((w, h, rgba)) = tex {
                if let Err(e) = pass.upload_texture(slot, *w, *h, rgba, false) {
                    self.queue.report(|s| s.error = Some(format!("a particle texture: {e}")));
                }
            }
        }
    }

    /// ATM-5: the previewed particles over the finished scene, inside its rendering scope (depth tested against the terrain, never written). The haze is the
    /// frame's own (linear, radial), the lightmap is the time of day: sky light scaled by the daylight, block light as it is.
    pub fn record_particles(&mut self, cmd: vk::CommandBuffer, slot: usize, p: &SceneParams, extent: vk::Extent2D) -> Result<(), VkError> {
        if (p.ore_view && p.look.ore_ghost) || p.xray.is_some() {
            return Ok(());
        }
        let (Some(sp), Some(pass)) = (p.particles.as_ref(), self.particles.as_mut()) else { return Ok(()) };
        let g = build_globals(p, [extent.width, extent.height]);
        let fog = if g.fog[3] > 0.5 {
            Fog { mode: FogMode::Linear, start: g.fog[0], end: g.fog[1].max(g.fog[0] + 1.0), density: 1.0, color: [g.fog_color[0], g.fog_color[1], g.fog_color[2], 1.0], radial: true }
        } else {
            Fog::OFF
        };
        let (lightmap, current_light) = particle_light(1.0 - p.darkness.clamp(0.0, 1.0));
        let state = FrameState { modelview: sp.view, projection: sp.proj, view: sp.billboard, fog, lightmap, current_light };
        pass.record(cmd, slot, extent, &state, &sp.batch)?;
        Ok(())
    }

    fn clear_depth(&self, cmd: vk::CommandBuffer, extent: vk::Extent2D) {
        let att = [vk::ClearAttachment::default().aspect_mask(vk::ImageAspectFlags::DEPTH).clear_value(vk::ClearValue { depth_stencil: vk::ClearDepthStencilValue { depth: 1.0, stencil: 0 } })];
        let rect = [vk::ClearRect { rect: vk::Rect2D { offset: vk::Offset2D { x: 0, y: 0 }, extent }, base_array_layer: 0, layer_count: 1 }];
        // SAFETY: `cmd` is recording inside a rendering scope with a depth attachment
        unsafe { self.device.raw().cmd_clear_attachments(cmd, &att, &rect) };
    }

    /// Whether the frame has a volume to draw over the scene.
    pub fn xray_wanted(&self, p: &SceneParams) -> bool {
        p.xray.is_some() && self.volume.as_ref().is_some_and(|v| v.map.live() > 0)
    }

    /// Draws the x-ray volume (in its own rendering scope on the scene colour).
    pub fn record_xray(&mut self, cmd: vk::CommandBuffer, slot: usize, p: &SceneParams) {
        if let (Some(x), Some(v)) = (p.xray.as_ref(), self.volume.as_ref()) {
            v.record(cmd, self.set0_for(slot, p.look.mips), p, x);
        }
    }
}

impl Drop for Scene {
    fn drop(&mut self) {
        // SAFETY: the device handle is valid; the wait lets the frames in flight finish with the buffers before they are freed
        unsafe {
            let _ = self.device.raw().device_wait_idle();
            self.device.raw().destroy_descriptor_pool(self.pool, None);
        }
    }
}

/// A 1 x 1 white one-layer atlas, so the sets are valid before the real one arrives.
fn dummy_atlas(device: &Arc<Device>) -> Result<Image, VkError> {
    let img = Image::new_array(device, vk::Extent2D { width: 1, height: 1 }, vk::Format::R8G8B8A8_UNORM, vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST, vk::ImageAspectFlags::COLOR, 1, 1, "studio dummy atlas")?;
    let mut staging = HostBuffer::new(device, 16, vk::BufferUsageFlags::TRANSFER_SRC, gpu_allocator::MemoryLocation::CpuToGpu, "studio dummy atlas staging")?;
    staging.write(0, &[255; 4])?;
    crate::particles::tex::one_time_submit(device, |cmd| {
        util::transition(device, cmd, &img, vk::ImageLayout::UNDEFINED, vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::PipelineStageFlags::TOP_OF_PIPE, vk::AccessFlags::empty(), vk::PipelineStageFlags::TRANSFER, vk::AccessFlags::TRANSFER_WRITE);
        let region = [vk::BufferImageCopy::default()
            .image_subresource(vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).layer_count(1))
            .image_extent(vk::Extent3D { width: 1, height: 1, depth: 1 })];
        // SAFETY: `cmd` is recording
        unsafe { device.raw().cmd_copy_buffer_to_image(cmd, staging.buffer, img.image, vk::ImageLayout::TRANSFER_DST_OPTIMAL, &region) };
        util::transition(
            device,
            cmd,
            &img,
            vk::ImageLayout::TRANSFER_DST_OPTIMAL,
            vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            vk::PipelineStageFlags::TRANSFER,
            vk::AccessFlags::TRANSFER_WRITE,
            vk::PipelineStageFlags::FRAGMENT_SHADER,
            vk::AccessFlags::SHADER_READ,
        );
    })?;
    Ok(img)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::Look;

    fn params() -> SceneParams {
        SceneParams {
            mvp: [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 1.0],
            anchor: (0, 0),
            eye: [1.0, 2.0, 3.0],
            ortho: false,
            near_far: (0.3, 500.0),
            fog: Some((100.0, 300.0)),
            look: Look::default(),
            ore_view: false,
            dark: false,
            flat_sky: [0.5, 0.6, 0.8],
            far: None,
            xray: None,
            atmos_fog: None,
            darkness: 0.0,
            particles: None,
        }
    }

    #[test]
    fn the_uniform_block_has_the_size_the_shaders_declare() {
        // 2 matrices (128) + 6 planes (96) + 7 vec4 (112) + counts (16)
        assert_eq!(std::mem::size_of::<Globals>(), 352);
        assert_eq!(std::mem::size_of::<Rec>(), 32);
    }

    #[test]
    fn fog_follows_the_look_and_the_camera() {
        let mut p = params();
        assert_eq!(build_globals(&p, [100, 50]).fog, [100.0, 300.0, 0.8, 1.0]);
        p.dark = true;
        assert_eq!(build_globals(&p, [100, 50]).fog[2], 0.55);
        p.look.fog = false;
        assert_eq!(build_globals(&p, [100, 50]).fog[3], 0.0);
        p.look.fog = true;
        p.fog = None;
        assert_eq!(build_globals(&p, [100, 50]).fog[3], 0.0);
    }

    #[test]
    fn a_previewed_haze_replaces_the_studio_haze_and_tints_the_horizon() {
        let plain = build_globals(&params(), [100, 50]);
        let mut p = params();
        p.atmos_fog = Some(crate::studio::AtmosFog { color: [0.5, 0.4, 0.3], start: 10.0, end: 90.0, strength: 0.6, sky_tint: 0.5 });
        let g = build_globals(&p, [100, 50]);
        assert_eq!(g.fog, [10.0, 90.0, 0.6, 1.0]);
        assert_eq!(g.fog_color[..3], [0.5, 0.4, 0.3]);
        // the horizon is half way from the Studio's to the haze colour; the zenith is untouched
        for i in 0..3 {
            assert!((g.sky_horizon[i] - (plain.sky_horizon[i] + (p.atmos_fog.unwrap().color[i] - plain.sky_horizon[i]) * 0.5)).abs() < 1e-6);
        }
        assert_eq!(g.sky_top, plain.sky_top);
        // the look's fog switch off, or a camera with no haze range (isometric): the Studio's own values, whatever the profile says
        p.look.fog = false;
        assert_eq!(build_globals(&p, [100, 50]).fog[3], 0.0);
        p.look.fog = true;
        p.fog = None;
        let g = build_globals(&p, [100, 50]);
        assert_eq!(g.fog, [0.0, 1.0, 0.0, 0.0]);
        assert_eq!(g.sky_horizon, plain.sky_horizon);
        // no previewed haze: bit-identical to the Studio's
        assert_eq!(build_globals(&params(), [100, 50]).fog, [100.0, 300.0, 0.8, 1.0]);
    }

    #[test]
    fn the_night_darkens_the_sky_and_the_haze_and_the_day_is_unchanged() {
        let day = build_globals(&params(), [100, 50]);
        assert_eq!(day.misc[2], 0.0);
        let mut p = params();
        p.darkness = 1.0;
        let night = build_globals(&p, [100, 50]);
        assert_eq!(night.misc[2], 1.0);
        for (i, n) in NIGHT.into_iter().enumerate() {
            assert!((night.sky_top[i] - day.sky_top[i] * n).abs() < 1e-6);
            assert!((night.sky_horizon[i] - day.sky_horizon[i] * n).abs() < 1e-6);
            assert!((night.fog_color[i] - day.fog_color[i] * n).abs() < 1e-6);
        }
        p.darkness = 0.0;
        let again = build_globals(&p, [100, 50]);
        assert_eq!((again.sky_top, again.sky_horizon, again.fog_color, again.misc), (day.sky_top, day.sky_horizon, day.fog_color, day.misc));
    }

    #[test]
    fn the_particle_lightmap_follows_the_daylight_and_keeps_block_light() {
        let (day, cur) = particle_light(1.0);
        assert_eq!(cur, 15 << 20);
        assert_eq!(day[15 * 16] & 0xFFFFFF, 0xFFFFFF, "full sky light at noon is white");
        let (night, _) = particle_light(0.0);
        assert_eq!(night[15 * 16] & 0xFFFFFF, 0, "sky light at midnight is black");
        assert_eq!(night[15] & 0xFFFFFF, 0xFFFFFF, "block light 15 stays white");
        assert_eq!(day[7 * 16 + 7] & 0xFF000000, 0xFF000000);
    }

    #[test]
    fn the_ghost_cue_and_sun_are_flags_and_the_sky_is_flat_without_the_gradient() {
        let mut p = params();
        let g = build_globals(&p, [640, 480]);
        assert_eq!((g.misc[0], g.misc[1]), (1.0, 0.0));
        assert_eq!(g.screen, [640.0, 480.0, 0.0, 0.0]);
        p.ore_view = true;
        p.look.sun = false;
        let g = build_globals(&p, [640, 480]);
        assert_eq!((g.misc[0], g.misc[1]), (0.0, 1.0));
        p.look.sky = false;
        let g = build_globals(&p, [640, 480]);
        assert_eq!(g.sky_top[..3], g.sky_horizon[..3]);
        assert_eq!(g.sky_top[..3], [0.5, 0.6, 0.8]);
    }

    #[test]
    fn the_planes_in_the_globals_are_those_of_the_vulkan_matrix() {
        let p = params();
        let g = build_globals(&p, [10, 10]);
        assert_eq!(g.planes, proj::frustum_planes(&g.mvp));
        // the x axis is unchanged by the conversion, the y axis is flipped
        assert_eq!(g.mvp[0], 1.0);
        assert_eq!(g.mvp[5], -1.0);
    }
}
