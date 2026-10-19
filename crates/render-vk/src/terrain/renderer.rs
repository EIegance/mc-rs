//! The native terrain renderer (VK9, `docs/CLIENT_PERF_VULKAN.md` D4): region arenas, a staging upload per frame, the GPU section table and
//! per-section draws in the order the game gives them.
//!
//! The game thread calls [`Terrain::upload_section`], [`Terrain::remove_section`] and [`Terrain::queue_pass`] while it plays; nothing
//! touches the GPU then. The frame (`Renderer::submit`) calls the [`WorldPass`] hooks: `record_transfers` copies the staged vertices into
//! the arenas (growing or creating them), updates the atlas and the lightmap and makes the index buffer big enough; `record_draws` draws
//! every queued pass with one `vkCmdDrawIndexed` per section (`first_instance` = the section's table slot, which the vertex shader turns
//! into the section's origin). Frees are deferred by the frames in flight.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use ash::vk;
use gpu_allocator::MemoryLocation;

use super::book::{Book, Place, RegionKey, SectionKey, LAYERS};
use super::gpu::{self, align16, Buf};
use super::pass::{self, PassParams};
use super::vertex::{CompactLayer, VERTEX_SIZE};
use crate::device::{Device, Target};
use crate::error::{VkCtx, VkError};
use crate::frame::{PassTarget, WorldPass};

/// Passes a frame can record (more are dropped with one warning).
const MAX_PASSES: usize = 32;
/// Bytes between the pass uniform blocks of a slot's buffer (the largest `minUniformBufferOffsetAlignment` Vulkan allows).
const UNIFORM_STRIDE: u64 = 256;
/// Bytes of a section table entry (`SectionEntry` of `terrain.wgsl`).
pub const TABLE_ENTRY_SIZE: usize = 32;
const INITIAL_TABLE_ENTRIES: usize = 4096;
const INITIAL_INDEX_QUADS: u32 = 16384;
const LIGHTMAP_FORMAT: vk::Format = vk::Format::R8G8B8A8_UNORM;
const ATLAS_FORMAT: vk::Format = vk::Format::R8G8B8A8_UNORM;

/// What the terrain did, for the F3 screen and the tests.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TerrainStats {
    pub sections: usize,
    pub regions: usize,
    /// Vertices in use by the live sections, and the arenas' capacity in vertices, over both layers.
    pub live_vertices: u64,
    pub capacity_vertices: u64,
    /// The last frame's work.
    pub passes: u32,
    pub draws: u32,
    pub uploaded_bytes: u64,
    /// Totals since the start.
    pub total_uploaded_bytes: u64,
    pub total_draws: u64,
}

struct Pending {
    slot: u32,
    layer: usize,
    first: u32,
    data: Arc<CompactLayer>,
}

struct QueuedPass {
    params: PassParams,
    draws: Vec<u32>,
}

struct AtlasState {
    target: Target,
    extent: (u32, u32),
    /// The whole image to upload (a new atlas), else sprite rectangles.
    full: Option<Vec<u8>>,
    regions: Vec<AtlasRegion>,
    /// The image has been uploaded once, so it is in `SHADER_READ_ONLY_OPTIMAL`.
    ready: bool,
}

struct AtlasRegion {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    rgba: Vec<u8>,
}

struct PhysArena {
    buf: Buf,
    /// The buffer's size in vertices.
    capacity: u32,
}

#[derive(Default)]
struct SlotRes {
    staging: Option<Buf>,
    uniforms: Option<Buf>,
    set: vk::DescriptorSet,
}

/// Things to destroy once the frames that may use them are done.
enum Retired {
    Buf(Buf),
    Target(Target),
}

struct Inner {
    dev: Arc<Device>,
    book: Book,
    phys: HashMap<(RegionKey, usize), PhysArena>,
    pending: Vec<Pending>,
    atlas: Option<AtlasState>,
    lightmap: Target,
    light_pixels: [u32; 256],
    light_uploaded: Option<[u32; 256]>,
    light_ready: bool,
    table: Buf,
    table_entries: usize,
    index_buf: Option<Buf>,
    index_quads: u32,
    /// The most quads in one layer of any section, uploaded or not yet.
    max_quads: u32,
    slots: Vec<SlotRes>,
    passes: Vec<QueuedPass>,
    pipelines: HashMap<(u8, vk::Format), vk::Pipeline>,
    set_layout: vk::DescriptorSetLayout,
    pipeline_layout: vk::PipelineLayout,
    pool: vk::DescriptorPool,
    shader: vk::ShaderModule,
    atlas_sampler: vk::Sampler,
    light_sampler: vk::Sampler,
    retired: VecDeque<(u64, Retired)>,
    submitted: u64,
    frames_in_flight: usize,
    started: Instant,
    stats: TerrainStats,
    warned: bool,
}

/// The pipeline variant of a pass: 0 opaque and cut-out, 1 translucent, 2 translucent depth only.
fn variant(layer: usize, depth_only: bool) -> u8 {
    match (layer, depth_only) {
        (0, _) => 0,
        (_, false) => 1,
        (_, true) => 2,
    }
}

/// A native terrain: share it between the sink (`upload_section`, `queue_pass`) and the renderer (`Renderer::set_world_pass`).
pub struct Terrain {
    inner: Mutex<Inner>,
}

impl Terrain {
    pub fn new(dev: Arc<Device>) -> Result<Terrain, VkError> {
        Ok(Terrain { inner: Mutex::new(Inner::new(dev)?) })
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Makes a section drawable (`RenderChunk.compile`'s display lists). The layers are the compact vertices (made on a worker or by
    /// `vertex::compact`); an empty or absent layer draws nothing. Returns the handle of each layer: 0 for a layer that draws nothing,
    /// else a number to give back in [`Terrain::queue_pass`] and [`Terrain::remove_section`]. A section already there under `key` is
    /// replaced.
    pub fn upload_section(&self, key: SectionKey, lod: u8, layers: [Option<Arc<CompactLayer>>; LAYERS]) -> [u32; LAYERS] {
        self.lock().upload_section(key, lod, layers)
    }

    /// Removes the section made by `upload_section` (the handles it returned).
    pub fn remove_section(&self, key: SectionKey, handle: [u32; LAYERS]) {
        self.lock().remove_section(key, handle);
    }

    /// The blocks atlas, whole (RGBA, row 0 at the top): a new stitch.
    pub fn set_atlas(&self, width: u32, height: u32, rgba: Vec<u8>) {
        self.lock().set_atlas(width, height, rgba);
    }

    /// A rectangle of the atlas changed (an animated sprite's next frame).
    pub fn atlas_region(&self, x: u32, y: u32, w: u32, h: u32, rgba: Vec<u8>) {
        self.lock().atlas_region(x, y, w, h, rgba);
    }

    /// Queues one pass for the frame: the section handles of `layer`, in the order they are to be drawn (the game's sort order).
    pub fn queue_pass(&self, params: PassParams, draws: &[u32]) {
        self.lock().queue_pass(params, draws);
    }

    pub fn stats(&self) -> TerrainStats {
        self.lock().stats()
    }

    /// The table slot of a section (tests and tools).
    pub fn slot_of(&self, key: SectionKey) -> Option<u32> {
        self.lock().book.slot_of(key)
    }
}

impl Inner {
    fn new(dev: Arc<Device>) -> Result<Inner, VkError> {
        let d = dev.raw();
        let mk_sampler = |filter: vk::Filter, mode: vk::SamplerAddressMode| -> Result<vk::Sampler, VkError> {
            let info = vk::SamplerCreateInfo::default()
                .mag_filter(filter)
                .min_filter(filter)
                .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
                .address_mode_u(mode)
                .address_mode_v(mode)
                .address_mode_w(mode)
                .max_lod(0.0);
            unsafe { d.create_sampler(&info, None) }.ctx("vkCreateSampler")
        };
        // the atlas: nearest, repeat (TextureUtil.uploadImage); the lightmap: linear, clamped (GameRenderer.enableLightMap)
        let atlas_sampler = mk_sampler(vk::Filter::NEAREST, vk::SamplerAddressMode::REPEAT)?;
        let light_sampler = mk_sampler(vk::Filter::LINEAR, vk::SamplerAddressMode::CLAMP_TO_EDGE)?;
        let mut me = Inner {
            book: Book::new(),
            phys: HashMap::new(),
            pending: Vec::new(),
            atlas: None,
            lightmap: Target::null(),
            light_pixels: [0; 256],
            light_uploaded: None,
            light_ready: false,
            table: Buf::new(&dev, "terrain section table", (INITIAL_TABLE_ENTRIES * TABLE_ENTRY_SIZE) as u64, vk::BufferUsageFlags::STORAGE_BUFFER, MemoryLocation::CpuToGpu)?,
            table_entries: INITIAL_TABLE_ENTRIES,
            index_buf: None,
            index_quads: 0,
            max_quads: 0,
            slots: Vec::new(),
            passes: Vec::new(),
            pipelines: HashMap::new(),
            set_layout: vk::DescriptorSetLayout::null(),
            pipeline_layout: vk::PipelineLayout::null(),
            pool: vk::DescriptorPool::null(),
            shader: vk::ShaderModule::null(),
            atlas_sampler,
            light_sampler,
            retired: VecDeque::new(),
            submitted: 0,
            frames_in_flight: 1,
            started: Instant::now(),
            stats: TerrainStats::default(),
            warned: false,
            dev,
        };
        // (on an error from here `Drop` destroys what exists)
        me.init_objects()?;
        Ok(me)
    }

    fn init_objects(&mut self) -> Result<(), VkError> {
        let dev = self.dev.clone();
        let d = dev.raw();
        if let Some(m) = self.table.mapped() {
            m.fill(0);
        }
        self.lightmap = dev.create_target(
            vk::Extent2D { width: 16, height: 16 },
            LIGHTMAP_FORMAT,
            vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST,
            vk::ImageAspectFlags::COLOR,
            "terrain lightmap",
        )?;
        let words = crate::shaders::terrain_spirv();
        self.shader = unsafe { d.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&words), None) }.ctx("vkCreateShaderModule")?;
        let atlas_s = [self.atlas_sampler];
        let light_s = [self.light_sampler];
        let bindings = [
            vk::DescriptorSetLayoutBinding::default().binding(0).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).descriptor_count(1).stage_flags(vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default().binding(1).descriptor_type(vk::DescriptorType::SAMPLER).stage_flags(vk::ShaderStageFlags::FRAGMENT).immutable_samplers(&atlas_s),
            vk::DescriptorSetLayoutBinding::default().binding(2).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).descriptor_count(1).stage_flags(vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default().binding(3).descriptor_type(vk::DescriptorType::SAMPLER).stage_flags(vk::ShaderStageFlags::FRAGMENT).immutable_samplers(&light_s),
            vk::DescriptorSetLayoutBinding::default().binding(4).descriptor_type(vk::DescriptorType::STORAGE_BUFFER).descriptor_count(1).stage_flags(vk::ShaderStageFlags::VERTEX),
            vk::DescriptorSetLayoutBinding::default()
                .binding(5)
                .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT),
        ];
        self.set_layout = unsafe { d.create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings), None) }.ctx("vkCreateDescriptorSetLayout")?;
        let layouts = [self.set_layout];
        self.pipeline_layout = unsafe { d.create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default().set_layouts(&layouts), None) }.ctx("vkCreatePipelineLayout")?;
        let sizes = [
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::SAMPLED_IMAGE).descriptor_count(16),
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::SAMPLER).descriptor_count(16),
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::STORAGE_BUFFER).descriptor_count(8),
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC).descriptor_count(8),
        ];
        self.pool = unsafe { d.create_descriptor_pool(&vk::DescriptorPoolCreateInfo::default().max_sets(8).pool_sizes(&sizes), None) }.ctx("vkCreateDescriptorPool")?;
        Ok(())
    }

    fn tag(&self) -> u64 {
        self.submitted
    }

    fn stats(&self) -> TerrainStats {
        let mut s = self.stats;
        s.sections = self.book.section_count();
        s.regions = self.book.region_count();
        s.live_vertices = 0;
        s.capacity_vertices = 0;
        for (_, r) in self.book.regions() {
            for a in &r.arenas {
                s.live_vertices += u64::from(a.live());
                s.capacity_vertices += u64::from(a.capacity());
            }
        }
        s
    }

    fn retire(&mut self, r: Retired) {
        let tag = self.tag();
        self.retired.push_back((tag, r));
    }

    fn ensure_table(&mut self, slots: usize) {
        if slots <= self.table_entries {
            return;
        }
        let want = slots.max(self.table_entries * 2);
        let mut next = match Buf::new(&self.dev, "terrain section table", (want * TABLE_ENTRY_SIZE) as u64, vk::BufferUsageFlags::STORAGE_BUFFER, MemoryLocation::CpuToGpu) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("[render-vk] terrain: the section table cannot grow: {e}");
                return;
            }
        };
        if let (Some(old), Some(new)) = (self.table.mapped(), next.mapped()) {
            new[..old.len()].copy_from_slice(old);
            new[old.len()..].fill(0);
        }
        let old = std::mem::replace(&mut self.table, next);
        self.table_entries = want;
        self.retire(Retired::Buf(old));
    }

    fn write_entry(&mut self, slot: u32, key: SectionKey, lod: u8, first_drawn: f32, facing: [u8; LAYERS]) {
        let at = slot as usize * TABLE_ENTRY_SIZE;
        let origin = [key.0.wrapping_mul(16), key.1.wrapping_mul(16), key.2.wrapping_mul(16)];
        let mut e = [0u8; TABLE_ENTRY_SIZE];
        for (i, o) in origin.iter().enumerate() {
            e[i * 4..i * 4 + 4].copy_from_slice(&o.to_le_bytes());
        }
        e[12..16].copy_from_slice(&u32::from(lod).to_le_bytes());
        e[16..20].copy_from_slice(&first_drawn.to_le_bytes());
        e[20..24].copy_from_slice(&(u32::from(facing[0]) | u32::from(facing[1]) << 8).to_le_bytes());
        if let Some(m) = self.table.mapped() {
            if let Some(dst) = m.get_mut(at..at + TABLE_ENTRY_SIZE) {
                dst.copy_from_slice(&e);
            }
        }
    }

    fn upload_section(&mut self, key: SectionKey, lod: u8, layers: [Option<Arc<CompactLayer>>; LAYERS]) -> [u32; LAYERS] {
        let layers = layers.map(|l| l.filter(|l| !l.is_empty()));
        let tag = self.tag();
        if layers.iter().all(Option::is_none) {
            if let Some(s) = self.book.slot_of(key) {
                self.book.remove(s, tag);
            }
            return [0; LAYERS];
        }
        let counts = layers.each_ref().map(|l| l.as_ref().map(|l| l.vertex_count()));
        let facing = layers.each_ref().map(|l| l.as_ref().map_or(0, |l| l.facing_mask));
        let first_drawn = self.started.elapsed().as_secs_f32();
        let ins = self.book.insert(key, lod, counts, facing, first_drawn, tag);
        self.ensure_table(self.book.slot_count());
        self.write_entry(ins.slot, key, lod, first_drawn, facing);
        let mut handles = [0; LAYERS];
        for (l, data) in layers.into_iter().enumerate() {
            let Some(data) = data else { continue };
            let place = self.book.section(ins.slot).and_then(|r| r.places[l]).expect("an inserted layer has a place");
            self.max_quads = self.max_quads.max(data.quads);
            self.pending.push(Pending { slot: ins.slot, layer: l, first: place.first, data });
            handles[l] = ins.slot + 1;
        }
        handles
    }

    fn remove_section(&mut self, key: SectionKey, handle: [u32; LAYERS]) {
        let Some(slot) = self.book.slot_of(key) else { return };
        if !handle.iter().any(|&h| h == slot + 1) {
            // (a handle of an earlier upload of this key: the section was replaced since)
            return;
        }
        let tag = self.tag();
        self.book.remove(slot, tag);
    }

    fn set_atlas(&mut self, width: u32, height: u32, rgba: Vec<u8>) {
        assert_eq!(rgba.len() as u64, u64::from(width) * u64::from(height) * 4, "the atlas is RGBA");
        if let Some(a) = self.atlas.as_mut() {
            if a.extent == (width, height) {
                a.full = Some(rgba);
                a.regions.clear();
                return;
            }
        }
        let target = match self.dev.create_target(
            vk::Extent2D { width, height },
            ATLAS_FORMAT,
            vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST,
            vk::ImageAspectFlags::COLOR,
            "terrain atlas",
        ) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("[render-vk] terrain: no atlas image: {e}");
                return;
            }
        };
        if let Some(old) = self.atlas.take() {
            self.retire(Retired::Target(old.target));
        }
        self.atlas = Some(AtlasState { target, extent: (width, height), full: Some(rgba), regions: Vec::new(), ready: false });
    }

    fn atlas_region(&mut self, x: u32, y: u32, w: u32, h: u32, rgba: Vec<u8>) {
        let Some(a) = self.atlas.as_mut() else { return };
        assert_eq!(rgba.len() as u64, u64::from(w) * u64::from(h) * 4, "an atlas rectangle is RGBA");
        assert!(x + w <= a.extent.0 && y + h <= a.extent.1, "the rectangle {x},{y} {w}x{h} is outside the {:?} atlas", a.extent);
        if let Some(full) = a.full.as_mut() {
            // the whole image is still to be uploaded: fold the rectangle into it
            for row in 0..h as usize {
                let dst = ((y as usize + row) * a.extent.0 as usize + x as usize) * 4;
                let src = row * w as usize * 4;
                full[dst..dst + w as usize * 4].copy_from_slice(&rgba[src..src + w as usize * 4]);
            }
            return;
        }
        a.regions.push(AtlasRegion { x, y, w, h, rgba });
    }

    fn queue_pass(&mut self, params: PassParams, draws: &[u32]) {
        self.light_pixels = params.lightmap;
        if self.passes.len() >= MAX_PASSES {
            if !self.warned {
                eprintln!("[render-vk] terrain: more than {MAX_PASSES} passes in a frame; the rest are dropped");
                self.warned = true;
            }
            return;
        }
        self.passes.push(QueuedPass { params, draws: draws.to_vec() });
    }

    // ---- the frame

    fn begin_frame(&mut self, submitted: u64, frames_in_flight: usize) {
        self.submitted = submitted;
        self.frames_in_flight = frames_in_flight.max(1);
        // frames up to this one are done: a free made when `c` frames were submitted is safe from `c - 1 + F` on
        let threshold = (submitted + 1).saturating_sub(self.frames_in_flight as u64);
        for region in self.book.release_upto(threshold) {
            for l in 0..LAYERS {
                if let Some(p) = self.phys.remove(&(region, l)) {
                    let mut buf = p.buf;
                    // (nothing read it any more: every earlier user is done, or it would still hold a section)
                    buf.destroy(&self.dev);
                }
            }
        }
        while let Some((tag, _)) = self.retired.front() {
            if *tag > threshold {
                break;
            }
            match self.retired.pop_front() {
                Some((_, Retired::Buf(mut b))) => b.destroy(&self.dev),
                Some((_, Retired::Target(mut t))) => self.dev.destroy_target(&mut t),
                None => {}
            }
        }
        self.stats.uploaded_bytes = 0;
    }

    fn end_frame(&mut self) {
        self.stats.total_draws += u64::from(self.stats.draws);
        self.passes.clear();
        self.submitted += 1;
    }

    fn ensure_slot(&mut self, slot: usize) -> Result<(), VkError> {
        while self.slots.len() <= slot {
            self.slots.push(SlotRes::default());
        }
        let dev = self.dev.clone();
        let res = &mut self.slots[slot];
        if res.uniforms.is_none() {
            res.uniforms = Some(Buf::new(&dev, "terrain pass uniforms", UNIFORM_STRIDE * MAX_PASSES as u64, vk::BufferUsageFlags::UNIFORM_BUFFER, MemoryLocation::CpuToGpu)?);
        }
        if res.set == vk::DescriptorSet::null() {
            let layouts = [self.set_layout];
            let sets = unsafe { dev.raw().allocate_descriptor_sets(&vk::DescriptorSetAllocateInfo::default().descriptor_pool(self.pool).set_layouts(&layouts)) }.ctx("vkAllocateDescriptorSets")?;
            res.set = sets[0];
        }
        Ok(())
    }

    /// The physical arena of (region, layer), made or grown to the logical capacity. A growth copies the old contents (recorded in `cmd`).
    fn ensure_phys(&mut self, cmd: vk::CommandBuffer, region: RegionKey, layer: usize) -> Result<(), VkError> {
        let Some(r) = self.book.region(region) else { return Ok(()) };
        let want = r.arenas[layer].capacity();
        let have = self.phys.get(&(region, layer)).map_or(0, |p| p.capacity);
        if have >= want {
            return Ok(());
        }
        let buf = Buf::new(
            &self.dev,
            "terrain arena",
            u64::from(want) * VERTEX_SIZE as u64,
            vk::BufferUsageFlags::VERTEX_BUFFER | vk::BufferUsageFlags::TRANSFER_DST | vk::BufferUsageFlags::TRANSFER_SRC,
            MemoryLocation::GpuOnly,
        )?;
        let old = self.phys.insert((region, layer), PhysArena { buf, capacity: want });
        if let Some(old) = old {
            let copy = vk::BufferCopy::default().size(u64::from(old.capacity) * VERTEX_SIZE as u64);
            let new = self.phys.get(&(region, layer)).map_or(vk::Buffer::null(), |p| p.buf.buffer);
            unsafe { self.dev.raw().cmd_copy_buffer(cmd, old.buf.buffer, new, &[copy]) };
            self.retire(Retired::Buf(old.buf));
        }
        Ok(())
    }

    fn ensure_slot_staging(&mut self, slot: usize, bytes: u64) -> Result<(), VkError> {
        let have = self.slots[slot].staging.as_ref().map_or(0, |b| b.size);
        if self.slots[slot].staging.is_some() && have >= bytes {
            return Ok(());
        }
        // (this slot's earlier frame is done: the old buffer can go now)
        if let Some(mut old) = self.slots[slot].staging.take() {
            old.destroy(&self.dev);
        }
        let size = bytes.max(have * 2).max(1 << 20);
        self.slots[slot].staging = Some(Buf::new(&self.dev, "terrain staging", size, vk::BufferUsageFlags::TRANSFER_SRC, MemoryLocation::CpuToGpu)?);
        Ok(())
    }

    fn record_transfers(&mut self, cmd: vk::CommandBuffer, slot: usize) -> Result<(), VkError> {
        self.ensure_slot(slot)?;
        let dev = self.dev.clone();
        let d = dev.raw();

        // what is still alive of the pending uploads
        let book = &self.book;
        self.pending.retain(|p| book.section(p.slot).and_then(|r| r.places[p.layer]).is_some_and(|pl| pl.first == p.first));
        let pending = std::mem::take(&mut self.pending);

        // sizes
        let mut need: u64 = 0;
        for p in &pending {
            need += align16(p.data.bytes.len() as u64);
        }
        let atlas_full = self.atlas.as_ref().and_then(|a| a.full.as_ref()).map_or(0, |f| align16(f.len() as u64));
        let atlas_regions: u64 = self.atlas.as_ref().map_or(0, |a| a.regions.iter().map(|r| align16(r.rgba.len() as u64)).sum());
        let light_dirty = self.light_uploaded != Some(self.light_pixels);
        let index_grow = self.max_quads > self.index_quads;
        let new_index_quads = if index_grow { self.max_quads.max(self.index_quads * 2).max(INITIAL_INDEX_QUADS) } else { self.index_quads };
        let index_bytes = if index_grow { u64::from(new_index_quads) * 24 } else { 0 };
        need += atlas_full + atlas_regions + if light_dirty { 1024 } else { 0 } + index_bytes;
        self.ensure_slot_staging(slot, need)?;

        // arenas first: growth copies the old contents, so it comes before this frame's uploads
        let mut keys: Vec<(RegionKey, usize)> = pending.iter().filter_map(|p| self.book.section(p.slot).map(|r| (r.region, p.layer))).collect();
        keys.sort_unstable();
        keys.dedup();

        // a barrier for everything earlier frames wrote or read in the buffers this one writes
        let mem = vk::MemoryBarrier::default().src_access_mask(vk::AccessFlags::TRANSFER_WRITE).dst_access_mask(vk::AccessFlags::TRANSFER_READ | vk::AccessFlags::TRANSFER_WRITE);
        unsafe {
            d.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TRANSFER | vk::PipelineStageFlags::VERTEX_INPUT | vk::PipelineStageFlags::FRAGMENT_SHADER,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[mem],
                &[],
                &[],
            );
        }
        for (region, layer) in keys {
            self.ensure_phys(cmd, region, layer)?;
        }

        // fill the staging buffer and record the copies
        let staging_buffer = self.slots[slot].staging.as_ref().map_or(vk::Buffer::null(), |b| b.buffer);
        let mut cursor: u64 = 0;
        let mut copies: HashMap<vk::Buffer, Vec<vk::BufferCopy>> = HashMap::new();
        let mut image_copies: Vec<(vk::Image, Vec<vk::BufferImageCopy>, bool)> = Vec::new();
        {
            let Some(stage) = self.slots[slot].staging.as_mut() else { return Ok(()) };
            let mapped = stage.mapped().ok_or(VkError::Missing("a mapped staging buffer"))?;
            for p in &pending {
                let Some(rec) = self.book.section(p.slot) else { continue };
                let Some(arena) = self.phys.get(&(rec.region, p.layer)) else { continue };
                let n = p.data.bytes.len() as u64;
                mapped[cursor as usize..(cursor + n) as usize].copy_from_slice(&p.data.bytes);
                copies.entry(arena.buf.buffer).or_default().push(vk::BufferCopy {
                    src_offset: cursor,
                    dst_offset: u64::from(p.first) * VERTEX_SIZE as u64,
                    size: n,
                });
                cursor += align16(n);
            }
            if let Some(a) = self.atlas.as_mut() {
                let mut regs = Vec::new();
                if let Some(full) = a.full.take() {
                    mapped[cursor as usize..cursor as usize + full.len()].copy_from_slice(&full);
                    regs.push(
                        vk::BufferImageCopy::default()
                            .buffer_offset(cursor)
                            .image_subresource(vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).layer_count(1))
                            .image_extent(vk::Extent3D { width: a.extent.0, height: a.extent.1, depth: 1 }),
                    );
                    cursor += align16(full.len() as u64);
                }
                for r in a.regions.drain(..) {
                    mapped[cursor as usize..cursor as usize + r.rgba.len()].copy_from_slice(&r.rgba);
                    regs.push(
                        vk::BufferImageCopy::default()
                            .buffer_offset(cursor)
                            .image_subresource(vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).layer_count(1))
                            .image_offset(vk::Offset3D { x: r.x as i32, y: r.y as i32, z: 0 })
                            .image_extent(vk::Extent3D { width: r.w, height: r.h, depth: 1 }),
                    );
                    cursor += align16(r.rgba.len() as u64);
                }
                if !regs.is_empty() {
                    image_copies.push((a.target.image, regs, a.ready));
                    a.ready = true;
                }
            }
            if light_dirty {
                mapped[cursor as usize..cursor as usize + 1024].copy_from_slice(&pass::lightmap_rgba(&self.light_pixels));
                image_copies.push((
                    self.lightmap.image,
                    vec![vk::BufferImageCopy::default()
                        .buffer_offset(cursor)
                        .image_subresource(vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).layer_count(1))
                        .image_extent(vk::Extent3D { width: 16, height: 16, depth: 1 })],
                    self.light_ready,
                ));
                cursor += 1024;
                self.light_uploaded = Some(self.light_pixels);
                self.light_ready = true;
            }
            if index_grow {
                let idx = &mut mapped[cursor as usize..(cursor + index_bytes) as usize];
                for q in 0..new_index_quads as usize {
                    let b = (q * 4) as u32;
                    for (i, v) in [b, b + 1, b + 2, b + 2, b + 3, b].into_iter().enumerate() {
                        idx[q * 24 + i * 4..q * 24 + i * 4 + 4].copy_from_slice(&v.to_le_bytes());
                    }
                }
            }
            stage.flush(&dev);
        }
        let index_offset = cursor;
        if index_grow {
            let buf = Buf::new(&dev, "terrain quad indices", index_bytes, vk::BufferUsageFlags::INDEX_BUFFER | vk::BufferUsageFlags::TRANSFER_DST, MemoryLocation::GpuOnly)?;
            if let Some(old) = self.index_buf.replace(buf) {
                self.retire(Retired::Buf(old));
            }
            self.index_quads = new_index_quads;
            let new = self.index_buf.as_ref().map_or(vk::Buffer::null(), |b| b.buffer);
            let copy = vk::BufferCopy::default().src_offset(index_offset).size(index_bytes);
            unsafe { d.cmd_copy_buffer(cmd, staging_buffer, new, &[copy]) };
        }
        let staged = cursor + index_bytes;
        for (buffer, regions) in &copies {
            unsafe { d.cmd_copy_buffer(cmd, staging_buffer, *buffer, regions) };
        }
        // images: into TRANSFER_DST, copy, into SHADER_READ_ONLY
        let mut to_dst = Vec::new();
        let mut to_read = Vec::new();
        for (image, _, ready) in &image_copies {
            let (old, src_access) = if *ready { (vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL, vk::AccessFlags::empty()) } else { (vk::ImageLayout::UNDEFINED, vk::AccessFlags::empty()) };
            to_dst.push(gpu::image_barrier(*image, old, vk::ImageLayout::TRANSFER_DST_OPTIMAL, src_access, vk::AccessFlags::TRANSFER_WRITE));
            to_read.push(gpu::image_barrier(*image, vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL, vk::AccessFlags::TRANSFER_WRITE, vk::AccessFlags::SHADER_READ));
        }
        if !to_dst.is_empty() {
            unsafe {
                d.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::FRAGMENT_SHADER | vk::PipelineStageFlags::TOP_OF_PIPE, vk::PipelineStageFlags::TRANSFER, vk::DependencyFlags::empty(), &[], &[], &to_dst);
                for (image, regions, _) in &image_copies {
                    d.cmd_copy_buffer_to_image(cmd, staging_buffer, *image, vk::ImageLayout::TRANSFER_DST_OPTIMAL, regions);
                }
                d.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::TRANSFER, vk::PipelineStageFlags::FRAGMENT_SHADER, vk::DependencyFlags::empty(), &[], &[], &to_read);
            }
        }
        // the copies into the buffers must finish before the vertex and index fetches
        let mem = vk::MemoryBarrier::default().src_access_mask(vk::AccessFlags::TRANSFER_WRITE).dst_access_mask(vk::AccessFlags::VERTEX_ATTRIBUTE_READ | vk::AccessFlags::INDEX_READ);
        unsafe { d.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::TRANSFER, vk::PipelineStageFlags::VERTEX_INPUT, vk::DependencyFlags::empty(), &[mem], &[], &[]) };
        self.table.flush(&dev);
        self.stats.uploaded_bytes += staged;
        self.stats.total_uploaded_bytes += staged;
        self.write_descriptors(slot);
        Ok(())
    }

    fn write_descriptors(&mut self, slot: usize) {
        let Some(atlas) = self.atlas.as_ref() else { return };
        let res = &self.slots[slot];
        let Some(uniforms) = res.uniforms.as_ref() else { return };
        let atlas_info = [vk::DescriptorImageInfo::default().image_view(atlas.target.view).image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let light_info = [vk::DescriptorImageInfo::default().image_view(self.lightmap.view).image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let table_info = [vk::DescriptorBufferInfo::default().buffer(self.table.buffer).range(vk::WHOLE_SIZE)];
        let uniform_info = [vk::DescriptorBufferInfo::default().buffer(uniforms.buffer).range(pass::UNIFORM_SIZE as u64)];
        let writes = [
            vk::WriteDescriptorSet::default().dst_set(res.set).dst_binding(0).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).image_info(&atlas_info),
            vk::WriteDescriptorSet::default().dst_set(res.set).dst_binding(2).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).image_info(&light_info),
            vk::WriteDescriptorSet::default().dst_set(res.set).dst_binding(4).descriptor_type(vk::DescriptorType::STORAGE_BUFFER).buffer_info(&table_info),
            vk::WriteDescriptorSet::default().dst_set(res.set).dst_binding(5).descriptor_type(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC).buffer_info(&uniform_info),
        ];
        unsafe { self.dev.raw().update_descriptor_sets(&writes, &[]) };
    }

    fn pipeline(&mut self, variant: u8, format: vk::Format) -> Result<vk::Pipeline, VkError> {
        if let Some(p) = self.pipelines.get(&(variant, format)) {
            return Ok(*p);
        }
        let stages = [
            vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::VERTEX).module(self.shader).name(c"vs_main"),
            vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::FRAGMENT).module(self.shader).name(c"fs_main"),
        ];
        let bindings = gpu::vertex_bindings();
        let attributes = gpu::vertex_attributes();
        let vertex_input = vk::PipelineVertexInputStateCreateInfo::default().vertex_binding_descriptions(&bindings).vertex_attribute_descriptions(&attributes);
        let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default().topology(vk::PrimitiveTopology::TRIANGLE_LIST);
        let viewport = vk::PipelineViewportStateCreateInfo::default().viewport_count(1).scissor_count(1);
        // GL: counter-clockwise faces are the front; the pass culls the back faces (layer 0) or nothing (layer 1)
        let raster = vk::PipelineRasterizationStateCreateInfo::default()
            .polygon_mode(vk::PolygonMode::FILL)
            .cull_mode(if variant == 0 { vk::CullModeFlags::BACK } else { vk::CullModeFlags::NONE })
            .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
            .line_width(1.0);
        let multisample = vk::PipelineMultisampleStateCreateInfo::default().rasterization_samples(vk::SampleCountFlags::TYPE_1);
        // `glDepthFunc(GL_LEQUAL)` with reverse-Z: nearer is larger
        let depth = vk::PipelineDepthStencilStateCreateInfo::default().depth_test_enable(true).depth_write_enable(true).depth_compare_op(vk::CompareOp::GREATER_OR_EQUAL);
        let blend_att = [vk::PipelineColorBlendAttachmentState::default()
            .blend_enable(variant == 1)
            .src_color_blend_factor(vk::BlendFactor::SRC_ALPHA)
            .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .color_blend_op(vk::BlendOp::ADD)
            .src_alpha_blend_factor(vk::BlendFactor::SRC_ALPHA)
            .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .alpha_blend_op(vk::BlendOp::ADD)
            .color_write_mask(if variant == 2 { vk::ColorComponentFlags::empty() } else { vk::ColorComponentFlags::RGBA })];
        let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_att);
        let dynamic_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
        let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);
        let formats = [format];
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
            .layout(self.pipeline_layout)];
        let p = unsafe { self.dev.raw().create_graphics_pipelines(vk::PipelineCache::null(), &info, None) }.map_err(|(_, e)| VkError::Vk("vkCreateGraphicsPipelines", e))?[0];
        self.pipelines.insert((variant, format), p);
        Ok(p)
    }

    fn record_draws(&mut self, cmd: vk::CommandBuffer, target: &PassTarget) -> Result<(), VkError> {
        if self.passes.is_empty() {
            return Ok(());
        }
        let ready = self.atlas.as_ref().is_some_and(|a| a.ready) && self.light_ready;
        if !ready {
            return Ok(());
        }
        self.ensure_slot(target.slot)?;
        let dev = self.dev.clone();
        let d = dev.raw();
        // the uniform blocks
        {
            let Some(u) = self.slots[target.slot].uniforms.as_mut() else { return Ok(()) };
            let mapped = u.mapped().ok_or(VkError::Missing("a mapped uniform buffer"))?;
            for (i, p) in self.passes.iter().enumerate() {
                let at = i * UNIFORM_STRIDE as usize;
                mapped[at..at + pass::UNIFORM_SIZE].copy_from_slice(&pass::uniform_bytes(&p.params));
            }
            u.flush(&dev);
        }
        let set = self.slots[target.slot].set;
        let (w, h) = (target.extent.width as f32, target.extent.height as f32);
        // a negative height flips y: clip space is GL's
        let viewport = vk::Viewport { x: 0.0, y: h, width: w, height: -h, min_depth: 0.0, max_depth: 1.0 };
        let scissor = vk::Rect2D { offset: vk::Offset2D { x: 0, y: 0 }, extent: target.extent };
        let index_buffer = self.index_buf.as_ref().map_or(vk::Buffer::null(), |b| b.buffer);
        if index_buffer == vk::Buffer::null() {
            return Ok(());
        }
        let mut calls = 0u32;
        for i in 0..self.passes.len() {
            let (layer, depth_only) = (self.passes[i].params.layer, self.passes[i].params.depth_only);
            let pipeline = self.pipeline(variant(layer, depth_only), target.color_format)?;
            unsafe {
                d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, pipeline);
                d.cmd_set_viewport(cmd, 0, &[viewport]);
                d.cmd_set_scissor(cmd, 0, &[scissor]);
                d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, self.pipeline_layout, 0, &[set], &[(i as u64 * UNIFORM_STRIDE) as u32]);
                d.cmd_bind_index_buffer(cmd, index_buffer, 0, vk::IndexType::UINT32);
            }
            let mut bound = vk::Buffer::null();
            for &handle in &self.passes[i].draws {
                let Some(slot) = handle.checked_sub(1) else { continue };
                let Some(rec) = self.book.section(slot) else { continue };
                let Some(Place { first, count }) = rec.places[layer] else { continue };
                let Some(arena) = self.phys.get(&(rec.region, layer)) else { continue };
                let quads = count / 4;
                if quads > self.index_quads {
                    continue;
                }
                if arena.buf.buffer != bound {
                    bound = arena.buf.buffer;
                    unsafe { d.cmd_bind_vertex_buffers(cmd, 0, &[bound], &[0]) };
                }
                unsafe { d.cmd_draw_indexed(cmd, quads * 6, 1, 0, first as i32, slot) };
                calls += 1;
            }
        }
        // (a frame read back mid-frame records twice: the figures are the last recording's)
        self.stats.passes = self.passes.len() as u32;
        self.stats.draws = calls;
        Ok(())
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        let dev = self.dev.clone();
        unsafe {
            let _ = dev.raw().device_wait_idle();
        }
        for (_, mut p) in self.phys.drain() {
            p.buf.destroy(&dev);
        }
        for (_, r) in self.retired.drain(..) {
            match r {
                Retired::Buf(mut b) => b.destroy(&dev),
                Retired::Target(mut t) => dev.destroy_target(&mut t),
            }
        }
        for s in &mut self.slots {
            if let Some(b) = s.staging.as_mut() {
                b.destroy(&dev);
            }
            if let Some(b) = s.uniforms.as_mut() {
                b.destroy(&dev);
            }
        }
        if let Some(mut b) = self.index_buf.take() {
            b.destroy(&dev);
        }
        self.table.destroy(&dev);
        if let Some(mut a) = self.atlas.take() {
            dev.destroy_target(&mut a.target);
        }
        dev.destroy_target(&mut self.lightmap);
        unsafe {
            let d = dev.raw();
            for (_, p) in self.pipelines.drain() {
                d.destroy_pipeline(p, None);
            }
            if self.pool != vk::DescriptorPool::null() {
                d.destroy_descriptor_pool(self.pool, None);
            }
            if self.pipeline_layout != vk::PipelineLayout::null() {
                d.destroy_pipeline_layout(self.pipeline_layout, None);
            }
            if self.set_layout != vk::DescriptorSetLayout::null() {
                d.destroy_descriptor_set_layout(self.set_layout, None);
            }
            if self.shader != vk::ShaderModule::null() {
                d.destroy_shader_module(self.shader, None);
            }
            d.destroy_sampler(self.atlas_sampler, None);
            d.destroy_sampler(self.light_sampler, None);
        }
    }
}

impl WorldPass for Terrain {
    fn begin_frame(&self, submitted: u64, frames_in_flight: usize) {
        self.lock().begin_frame(submitted, frames_in_flight);
    }

    fn record_transfers(&self, cmd: vk::CommandBuffer, slot: usize) {
        if let Err(e) = self.lock().record_transfers(cmd, slot) {
            eprintln!("[render-vk] terrain: uploads failed: {e}");
        }
    }

    fn record_draws(&self, cmd: vk::CommandBuffer, target: &PassTarget) {
        if let Err(e) = self.lock().record_draws(cmd, target) {
            eprintln!("[render-vk] terrain: draws failed: {e}");
        }
    }

    fn end_frame(&self) {
        self.lock().end_frame();
    }
}
