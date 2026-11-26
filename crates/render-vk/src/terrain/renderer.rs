//! The native terrain renderer (VK9, VK10, `docs/CLIENT_PERF_VULKAN.md` D4): region arenas, a staging upload per frame, the GPU section table and
//! the draws of each pass in the order the game gives them.
//!
//! The game thread calls [`Terrain::upload_section`], [`Terrain::remove_section`] and [`Terrain::queue_pass`] while it plays; nothing
//! touches the GPU then. The frame (`Renderer::submit`) calls the [`WorldPass`] hooks: `record_transfers` copies the staged vertices into
//! the arenas (growing or creating them), updates the atlas and the lightmap and makes the index buffer big enough; `record_draws` draws
//! every queued pass. Frees are deferred by the frames in flight.
//!
//! **The draw list (VK10).** For each section of a pass: the region octree drops the sections beyond the frustum (`octree`), the facing
//! buckets that face away from the eye are left out (`draw`), and what remains becomes `VkDrawIndexedIndirectCommand`s (`first_instance` =
//! the section's table slot, which the vertex shader turns into the section's origin) built on the CPU in a per-frame-slot ring. A pass
//! is a few `vkCmdDrawIndexedIndirect` calls, one per run of one region's arena: the opaque layer groups all of a region's sections
//! (the order of opaque sections is not visible), the translucent layer keeps the game's order, where only the runs of one arena are
//! one call. Without `multiDrawIndirect` the same commands are plain `vkCmdDrawIndexed` calls.
//!
//! **GPU culling (VK11, `gpucull`).** With `DrawOptions::gpu_cull` (and `drawIndirectCount` on the device) the opaque and the depth-only pass skip all
//! of that: the game's list is copied (filtered to the live sections that have the layer) into a buffer, a compute pass tests the frustum and
//! the facing buckets and writes the commands and a count per region into buffers of its own, and each region is one
//! `vkCmdDrawIndexedIndirectCount`. The compute pass is recorded outside the rendering scope (`record_transfers`, or the emulator's
//! `upload_cmd`), the draws where the game draws the pass. The blended translucent pass keeps the game's back-to-front order: with
//! `DrawOptions::gpu_translucent` (SOD-7, `gpuorder`) an ordered compaction (a prefix sum over the list) makes its commands in the list's order, else it
//! stays on the CPU path above.
//!
//! Two ways to draw. As the frame's [`WorldPass`] (no emulator: tests, the VK9 frame) the renderer calls `record_transfers` and then
//! `record_draws` once with every queued pass. Inside the GL emulator's frame (VK7b, [`Terrain::draw_pass_in_frame`]) each pass is
//! recorded where the game draws it, among the emulated passes: the first pass of the frame also records the transfers into the frame's
//! `upload_cmd` (which runs before the draws), the later ones only draw. A section uploaded after that first pass waits for the next frame.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use ash::vk;
use gpu_allocator::MemoryLocation;

use super::audit;
use super::book::{Book, LayerShape, Place, RegionKey, SectionKey, INITIAL_PALETTE_WORDS, LAYERS};
use super::check;
use super::draw::{self, DrawCmd, Ring};
use super::gpu::{self, align16, Buf};
use super::gpucull::{self, CullPass, GpuCull, LayerEntry, ListSrc, PassPlan, RegionDraw};
use super::occlude::{self, OccStats, Occlusion, OcclusionMode};
use super::gpuorder::{GpuOrder, OrderedList, Segment, LIST_WORDS};
use super::slab::SlabPlan;
use super::octree::{Class, Frustum, PassCull};
use super::dynlight::DynLights;
use super::pass::{self, PassParams};
use super::solid;
use super::vertex::{self, CompactLayer, PaletteForm, PALETTE_VERTEX_SIZE, VERTEX_SIZE};
use crate::device::{Device, Target};
use crate::error::{VkCtx, VkError};
use crate::frame::{PassTarget, WorldPass};

/// Passes a frame can record (more are dropped with one warning).
const MAX_PASSES: usize = 32;
/// Bytes between the pass uniform blocks of a slot's buffer (the largest `minUniformBufferOffsetAlignment` Vulkan allows).
const UNIFORM_STRIDE: u64 = 2304;
const _: () = assert!(UNIFORM_STRIDE as usize >= pass::UNIFORM_SIZE && UNIFORM_STRIDE.is_multiple_of(256));
/// Bytes of a section table entry (`SectionEntry` of `terrain.wgsl`).
pub const TABLE_ENTRY_SIZE: usize = 32;
const INITIAL_TABLE_ENTRIES: usize = 4096;
/// Bytes of a section's cull entry (`gpucull`), one per table slot.
const CULL_ENTRY_BYTES: usize = gpucull::ENTRY_BYTES;
const INITIAL_INDEX_QUADS: u32 = 16384;
/// The most bytes of section vertices and palettes one frame stages (RENDER-AUDIT); the rest of a burst of uploads goes in the next frames.
const UPLOAD_BUDGET: u64 = 64 << 20;
const LIGHTMAP_FORMAT: vk::Format = vk::Format::R8G8B8A8_UNORM;
const ATLAS_FORMAT: vk::Format = vk::Format::R8G8B8A8_UNORM;
/// SHINE: the emissive mask of the atlas, one byte per texel.
const MASK_FORMAT: vk::Format = vk::Format::R8_UNORM;

/// What the terrain did, for the F3 screen and the tests.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TerrainStats {
    pub sections: usize,
    pub regions: usize,
    /// Vertices in use by the live sections, and the arenas' capacity in vertices, over both layers.
    pub live_vertices: u64,
    pub capacity_vertices: u64,
    /// SOD-5: the bytes the live sections' vertices take on the GPU (`live_vertices` times the stride of the vertex in use) and the bytes of their
    /// palettes (0 with the 28-byte vertex); the stride in use.
    pub vertex_bytes: u64,
    pub palette_bytes: u64,
    pub vertex_stride: u32,
    /// The last frame's work.
    pub passes: u32,
    /// Draw calls (`vkCmdDrawIndexed*`) of the last frame.
    pub draws: u32,
    /// The draw list of the last frame (VK10).
    pub frame: DrawStats,
    pub uploaded_bytes: u64,
    /// GP-6: of `uploaded_bytes`, the bytes written straight into the arenas (unified memory: no staging copy), the last frame's and the total.
    pub direct_bytes: u64,
    pub total_direct_bytes: u64,
    /// The size of the indirect command buffers (all frame slots).
    pub indirect_bytes: u64,
    /// Totals since the start.
    pub total_uploaded_bytes: u64,
    pub total_draws: u64,
    /// Sections the blended translucent passes listed since the start, and those of them whose commands the GPU made in the game's order (SOD-7).
    pub total_translucent_sections: u64,
    pub total_ordered_sections: u64,
    /// Regions the GPU-made opaque passes drew since the start, and those of them drawn nearest first (SOD-15).
    pub total_opaque_regions: u64,
    pub total_sorted_regions: u64,
    /// SOD-10: the opaque passes drawn without the alpha test since the start, the opaque passes the solid quads could not be drawn without it in
    /// (the pass could not be sure), and the quads uploaded to the opaque layer in all and in its solid buckets.
    pub total_solid_passes: u64,
    pub total_solid_refused: u64,
    pub total_opaque_quads: u64,
    pub total_solid_quads: u64,
    /// GFXFIX-3: the dynamic lights of the last frame's passes, and the bytes written for them (the mask words of the section table and the pass blocks' lanes).
    pub dyn_lights: u32,
    pub dyn_bytes: u64,
    /// The occlusion culling's results (`occlude`): zero while it never ran.
    pub occ: OccStats,
}

impl TerrainStats {
    /// Vertex and palette bytes of the live sections per section (SOD-5; 0 without a section).
    pub fn vertex_bytes_per_section(&self) -> f64 {
        if self.sections == 0 {
            return 0.0;
        }
        (self.vertex_bytes + self.palette_bytes) as f64 / self.sections as f64
    }

    /// The lines of the F3 screen about the native terrain's last frame (VK10): sections drawn / listed and culled, regions, draw calls and
    /// commands, quads drawn and skipped, and (SOD-5) the vertex form and its bytes a section.
    pub fn f3_lines(&self) -> [String; 4] {
        let f = &self.frame;
        [
            if f.gpu_passes > 0 {
                format!("VK terrain: {} listed ({} GPU culled passes, {} regions drawn, {} out)", f.listed, f.gpu_passes, f.gpu_regions, f.regions_culled)
            } else {
                format!("VK terrain: {}/{} sections, {} culled, {}/{} regions out", f.drawn, f.listed, f.culled, f.regions_culled, f.regions)
            },
            format!(
                "VK draws: {} calls ({} opaque, {} water, {} water depth), {} commands, {} passes, {:.2} ms",
                f.calls,
                f.opaque_calls,
                f.translucent_calls,
                f.translucent_depth_calls,
                f.commands,
                self.passes,
                f64::from(f.record_us) / 1000.0
            ),
            format!("VK quads: {} drawn, {} back-facing skipped", f.quads_drawn, f.quads_skipped),
            format!(
                "VK vertices: {} B each, {:.0} B a section ({} sections, {:.1} MB, palettes {:.1} MB)",
                self.vertex_stride,
                self.vertex_bytes_per_section(),
                self.sections,
                (self.vertex_bytes + self.palette_bytes) as f64 / 1e6,
                self.palette_bytes as f64 / 1e6
            ),
        ]
    }
}

/// What the draw lists of a frame did (VK10; the figures of the F3 screen), summed over the frame's passes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DrawStats {
    /// Sections the game's lists named that have something to draw in the pass' layer.
    pub listed: u32,
    /// Sections that got at least one draw, and those the frustum culling dropped.
    pub drawn: u32,
    pub culled: u32,
    /// Regions met and regions entirely outside the frustum (their sections cost one box test together).
    pub regions: u32,
    pub regions_culled: u32,
    /// Boxes of the octree and sections tested.
    pub node_tests: u32,
    pub section_tests: u32,
    /// Facing buckets left out as back-facing, and the quads in them.
    pub buckets_skipped: u32,
    pub quads_skipped: u32,
    /// Quads drawn.
    pub quads_drawn: u32,
    /// Indirect commands (or plain draws) and draw calls (`vkCmdDrawIndexed*`).
    pub commands: u32,
    pub calls: u32,
    /// CLI-CPU-SMALL (measure only): the draw calls of `calls` by pass kind: the opaque layer, the blended translucent (water) layer, and its depth-only twin.
    /// The ordered translucent passes break into one call per run of one region's arena, so this is the count a shared arena would cut.
    pub opaque_calls: u32,
    pub translucent_calls: u32,
    pub translucent_depth_calls: u32,
    /// Microseconds the CPU spent recording the frame's terrain passes (uniforms, binds, the draw lists, the draw commands, the culling dispatches).
    pub record_us: u32,
    /// Passes whose commands the GPU made (VK11), the sections it was given, and the region draws (`vkCmdDrawIndexedIndirectCount`) recorded for them.
    /// The GPU does not report how many sections it drew or culled.
    pub gpu_passes: u32,
    pub gpu_listed: u32,
    pub gpu_regions: u32,
}

impl DrawStats {
    fn add(&mut self, o: &DrawStats) {
        self.listed += o.listed;
        self.drawn += o.drawn;
        self.culled += o.culled;
        self.regions += o.regions;
        self.regions_culled += o.regions_culled;
        self.node_tests += o.node_tests;
        self.section_tests += o.section_tests;
        self.buckets_skipped += o.buckets_skipped;
        self.quads_skipped += o.quads_skipped;
        self.quads_drawn += o.quads_drawn;
        self.commands += o.commands;
        self.calls += o.calls;
        self.opaque_calls += o.opaque_calls;
        self.translucent_calls += o.translucent_calls;
        self.translucent_depth_calls += o.translucent_depth_calls;
        self.record_us += o.record_us;
        self.gpu_passes += o.gpu_passes;
        self.gpu_listed += o.gpu_listed;
        self.gpu_regions += o.gpu_regions;
    }
}

/// How the draw lists are made. Every switch only turns an optimisation off (the picture is the same): the tests compare them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DrawOptions {
    /// `vkCmdDrawIndexedIndirect` with the commands in the ring (else one `vkCmdDrawIndexed` per command). Needs `multiDrawIndirect`.
    pub indirect: bool,
    /// Leave out the facing buckets that face away from the eye (opaque layer).
    pub bucket_skip: bool,
    /// Drop the sections beyond the frustum (the region octree).
    pub cull: bool,
    /// Draw the opaque layer region by region instead of in the game's order.
    pub group: bool,
    /// Make the commands of the opaque and the depth-only pass on the GPU (VK11, `gpucull`) and draw them with `vkCmdDrawIndexedIndirectCount`.
    /// Needs `drawIndirectCount`; `bucket_skip` and `cull` then switch the shader's tests, `indirect` and `group` do not matter to those passes.
    pub gpu_cull: bool,
    /// Make the commands of the blended translucent pass on the GPU too, in the game's order (SOD-7, `gpuorder`: a prefix-sum compaction over the
    /// list, no sorting), its depth-only twin too. Needs `drawIndirectCount` but not `gpu_cull` (the opaque pass may stay on the CPU path, whose order
    /// is deterministic: that is how the picture is proven); `cull` switches the frustum test.
    pub gpu_translucent: bool,
    /// Draw the regions of the GPU-made opaque pass (layer 0) nearest first by the distance from the eye to the region's box (SOD-15), so the
    /// depth test rejects hidden fragments early. Without it the regions follow their slots. Only the order of the draws changes. The CPU grouped
    /// pass sorts its groups the same way (a stable sort: equal distances keep the list's order, the first section's place, ghosts included).
    pub front_to_back: bool,
    /// Draw the opaque layer's solid quads (the sections' solid buckets, SOD-10) in a pass of their own, before the cut-out ones, with a fragment
    /// shader without `discard` (early-Z). The meshing workers classify the quads while `solid::split_enabled` (`Terrain::set_solid_split`). Without
    /// it one pass draws every bucket with the alpha test, as always. A pass that cannot be sure the solid quads pass the test (see
    /// `Inner::solid_usable`) draws them with the alpha test too.
    pub solid_split: bool,
}

impl Default for DrawOptions {
    fn default() -> Self {
        DrawOptions { indirect: true, bucket_skip: true, cull: true, group: true, gpu_cull: false, gpu_translucent: false, front_to_back: false, solid_split: false }
    }
}

impl DrawOptions {
    /// The defaults, with `MC_VK_TERRAIN_INDIRECT`, `_BUCKETS`, `_CULL` and `_GROUP` set to `0` turning the switch off, and
    /// `MC_VK_TERRAIN_GPU=1` turning the GPU culling on (the client's `gpu_culling` key does that too: `Terrain::set_gpu_culling`) and
    /// `MC_VK_TERRAIN_GPU_TRANSLUCENT=1` the ordered translucent pass (`Terrain::set_gpu_translucent`) and
    /// `MC_VK_TERRAIN_FRONT_TO_BACK=1` the near-to-far regions of the opaque pass (`Terrain::set_front_to_back`) and
    /// `MC_VK_TERRAIN_SOLID_SPLIT=1` the solid quads without the alpha test (`Terrain::set_solid_split`).
    pub fn from_env() -> DrawOptions {
        let on = |name: &str| std::env::var(name).map_or(true, |v| v.trim() != "0");
        DrawOptions {
            indirect: on("MC_VK_TERRAIN_INDIRECT"),
            bucket_skip: on("MC_VK_TERRAIN_BUCKETS"),
            cull: on("MC_VK_TERRAIN_CULL"),
            group: on("MC_VK_TERRAIN_GROUP"),
            gpu_cull: std::env::var("MC_VK_TERRAIN_GPU").is_ok_and(|v| v.trim() == "1"),
            gpu_translucent: std::env::var("MC_VK_TERRAIN_GPU_TRANSLUCENT").is_ok_and(|v| v.trim() == "1"),
            front_to_back: std::env::var("MC_VK_TERRAIN_FRONT_TO_BACK").is_ok_and(|v| v.trim() == "1"),
            solid_split: std::env::var("MC_VK_TERRAIN_SOLID_SPLIT").is_ok_and(|v| v.trim() == "1"),
        }
    }
}

/// The opaque sections of one region, collected before they are drawn.
#[derive(Default)]
struct Group {
    region: RegionKey,
    buffer: vk::Buffer,
    cmds: Vec<DrawCmd>,
}

/// Reused allocations of the draw list.
#[derive(Default)]
struct Scratch {
    groups: Vec<Group>,
    active: usize,
    run: Vec<DrawCmd>,
    /// The GPU culling's list (table slots) and the room per region slot.
    list: Vec<u32>,
    /// RD80-CPU-3: the queued pass `list` was made for (None: no pass of this frame's queue, or the list was changed since).
    list_for: Option<usize>,
    room: Vec<u32>,
    /// The ordered translucent pass' list and what a pass has found out about each region slot (0 not yet, 1 drawn from `region_arena`, 2 left out).
    ordered: OrderedList,
    region_state: Vec<u8>,
    region_arena: Vec<vk::Buffer>,
    /// (CLI-WATER-DRAWS) the first vertex of the region's arena in `region_arena`'s buffer, per region slot.
    region_base: Vec<u32>,
}

/// A section layer's uploaded mesh and the palette form that went to the GPU for it (SOD-5), as the self-check keeps them.
type CheckedMesh = (Arc<CompactLayer>, Option<Arc<PaletteForm>>);

/// The self-check's state (`MC_VK_TERRAIN_CHECK=N`, `Terrain::set_self_check`).
struct CheckState {
    /// Every this many frames the arenas are copied back and compared.
    every: u64,
    /// The mesh each live (table slot, layer) was uploaded for, and the palette form that went to the GPU (SOD-5).
    data: HashMap<(u32, usize), CheckedMesh>,
    jobs: VecDeque<check::Job>,
    log: check::Log,
}

struct Pending {
    slot: u32,
    layer: usize,
    first: u32,
    data: Arc<CompactLayer>,
    /// The palette form to upload instead of `data.bytes`, with the word offset of its palette (SOD-5; None: the 28-byte vertices).
    form: Option<(Arc<PaletteForm>, u32)>,
    /// The translucent sort's new order of a layer already in its place (`Terrain::resort_section_id`): the old order stays drawable until the copy
    /// (the transfers wait for the earlier frames' reads), so the section is not left out of the frames before it like a new upload.
    resort: bool,
}

impl Pending {
    /// The vertex bytes that go to the arena.
    fn vertex_bytes(&self) -> &[u8] {
        match &self.form {
            Some((f, _)) => &f.vertices,
            None => &self.data.bytes,
        }
    }

    /// The bytes of the palette that go to the palette buffer.
    fn palette_len(&self) -> usize {
        self.form.as_ref().map_or(0, |(f, _)| f.values.len() * 4)
    }
}

struct QueuedPass {
    params: PassParams,
    /// The buckets of the layer this pass draws (SOD-10: the opaque layer may be drawn as a solid and a cut-out pass).
    buckets: std::ops::Range<usize>,
    /// The solid pass: no alpha test (pipeline variant [`VARIANT_SOLID`]).
    solid: bool,
    draws: Vec<u32>,
    /// RD80-CPU-3: the cut-out pass queued right after the solid pass of the same opaque layer: the same draws, so the GPU culling's list (table slots)
    /// the solid pass made is the one this pass needs (see `Scratch::list_for`).
    shares_list: bool,
    /// A translucent colour pass without depth writes (pipeline variant [`VARIANT_NO_DEPTH`]).
    no_depth: bool,
    /// With `no_depth`: the back faces are culled too (the translucent sort, pipeline variant [`VARIANT_SORTED`]).
    cull: bool,
    /// The GPU culling recorded for this pass (VK11): its draws replace the CPU draw list.
    plan: Option<PassPlan>,
}

struct AtlasState {
    target: Target,
    extent: (u32, u32),
    /// The whole image to upload (a new atlas), else sprite rectangles.
    full: Option<Vec<u8>>,
    /// The mip levels below the base the image has (F5; 0 = a plain atlas).
    mips: u32,
    /// How the atlas is cut into tiles: the shader keeps the filter inside the tile (no tile = no clamp), see `terrain.wgsl`.
    tiles: pass::AtlasTiles,
    /// The levels still to be uploaded whole (index = level - 1), like `full`.
    full_mips: Vec<Option<Vec<u8>>>,
    regions: Vec<AtlasRegion>,
    /// The image has been uploaded once, so it is in `SHADER_READ_ONLY_OPTIMAL`.
    ready: bool,
    /// Counts the images made (a new stitch of another size makes a new image).
    generation: u64,
}

struct AtlasRegion {
    /// The mip level (0 = the base).
    level: u32,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    rgba: Vec<u8>,
}

/// The layer whose region arenas are ranges of shared slabs (CLI-WATER-DRAWS: the translucent layer, drawn in the game's order across regions).
const SLAB_LAYER: usize = 1;

struct PhysArena {
    /// The vertex buffer the arena is in: its own (`own`), or the slab `slab` it is a range of.
    buffer: vk::Buffer,
    own: Option<Buf>,
    slab: Option<usize>,
    /// The first vertex of the arena in `buffer` (0 for an arena of its own).
    base: u32,
    /// The buffer's size in vertices.
    capacity: u32,
    /// Bytes a vertex of the buffer takes: [`VERTEX_SIZE`] or [`PALETTE_VERTEX_SIZE`] (the mode the buffer was made in).
    stride: u32,
    /// GP-6: the frame whose command buffer holds the growth copy of the older contents into this buffer (0: none). Until that frame is done a write
    /// from the host could land before the copy and be overwritten by the old bytes, so the uploads of those frames go through the staging copy.
    copy_frame: u64,
}

#[derive(Default)]
struct SlotRes {
    staging: Option<Buf>,
    uniforms: Option<Buf>,
    /// GFXFIX-3: one word per section-table slot, the lights that touch the section (binding 7; written only while the frame has dynamic lights).
    dyn_mask: Option<Buf>,
    set: vk::DescriptorSet,
    /// The indirect commands of the slot's frame.
    ring: Ring,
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
    /// The shared buffers of the [`SLAB_LAYER`]'s arenas (`slab_bufs[n]` is the buffer of slab `n` of `slabs`).
    slabs: SlabPlan,
    slab_bufs: Vec<Option<Buf>>,
    pending: Vec<Pending>,
    atlas: Option<AtlasState>,
    atlas_generation: u64,
    /// SHINE: the atlas' emissive mask (an R8 image of the atlas' size with its own mip levels; always there: a 1 x 1 mask of zeros until the client sends one).
    emis: Option<AtlasState>,
    emis_generation: u64,
    emis_sampler: vk::Sampler,
    /// SHINE: the glow in per cent (0 = off: the shader does not read the mask and its output is what it was without it).
    glow: u8,
    /// HDR (`crate::hdr`): the lift of the emissive texels above paper white in 1/1000 (0 = off: the shader's output is what it was without it).
    hdr_gain: u16,
    lightmap: Target,
    light_pixels: [u32; 256],
    light_uploaded: Option<[u32; 256]>,
    light_ready: bool,
    table: Buf,
    table_entries: usize,
    /// GFXFIX-3: the dynamic lights of the frame being drawn (`Terrain::set_dyn_lights`); None or empty = the shader's output is unchanged.
    dyn_lights: Option<Arc<DynLights>>,
    /// The translucent colour passes queued from now on draw without depth writes (`Terrain::set_translucent_no_depth`: the stained glass frames).
    translucent_no_depth: bool,
    /// The translucent colour passes queued from now on cull the back faces (`Terrain::set_translucent_cull`: the translucent sort).
    translucent_cull: bool,
    /// LOD seam (slice 4): the outer edge of the real terrain in blocks while the distant terrain is drawn (`Terrain::set_seam_rect`); None = no light ramp.
    seam_rect: Option<[f32; 4]>,
    /// The sections' palettes (SOD-5), one buffer for all regions; `pal_capacity` words long.
    pal: Buf,
    pal_capacity: u32,
    /// GP-6: [`PhysArena::copy_frame`] of the palette buffer.
    pal_copy_frame: u64,
    /// GP-6: where the vertex arenas and the palette buffer are made: `CpuToGpu` (device-local host-visible memory, written in place) on unified memory,
    /// else `GpuOnly` (staged copies). A buffer that comes out unmapped is staged whatever this says.
    arena_loc: MemoryLocation,
    /// GP-6: the newest frame known to be done (the last release threshold).
    done_upto: u64,
    /// `vk_vertex_palette` (SOD-5): the sections are uploaded as 16-byte palette vertices. Changing it drops every section (the arenas change their stride).
    palette: bool,
    /// The cull entries (`gpucull`), one per table slot: what the compute pass reads (host-visible, written when a section is uploaded).
    cull_table: Buf,
    /// The GPU culling's pipeline and buffers, made at the first pass that uses it.
    gpu: Option<GpuCull>,
    /// The ordered translucent pass' pipelines and buffers (SOD-7), made at the first pass that uses them.
    order: Option<GpuOrder>,
    /// The GPU culling failed once (a buffer could not be made): the CPU path draws from then on.
    gpu_failed: bool,
    /// The occlusion culling (`occlude`), made at the first opaque pass that uses it.
    occ: Option<Occlusion>,
    occ_mode: OcclusionMode,
    /// The occlusion culling could not be made once: it stays off.
    occ_failed: bool,
    /// `seen` buffers a growth replaced during the frame's culling, retired when it ends (see `cull_passes`).
    occ_retire: Vec<Buf>,
    /// Microseconds spent recording the frame's culling dispatches (added to `DrawStats::record_us`).
    gpu_record_us: u32,
    gpu_readback: bool,
    /// The frame slot the last culling was recorded for (the tests read the commands back from it).
    last_slot: usize,
    /// The plans of the last frame's passes (the tests read the commands back with them).
    last_plans: Vec<Option<PassPlan>>,
    index_buf: Option<Buf>,
    index_quads: u32,
    /// The most quads in one layer of any section, uploaded or not yet.
    max_quads: u32,
    slots: Vec<SlotRes>,
    passes: Vec<QueuedPass>,
    /// The passes of `passes` already recorded into the emulator's frame (`draw_pass_in_frame`).
    drawn: usize,
    /// The transfers of this frame are recorded (`draw_pass_in_frame` does them once, at the first pass).
    transferred: bool,
    /// P-1: the serial of the frame whose transfers are being recorded in the emulator's frame (GPU timestamps round the block; None: the WorldPass flow).
    xfer_serial: Option<u64>,
    /// `record_transfers` is running: what it retires is still read by the frame being recorded (see `retire`).
    recording: bool,
    /// A frame is in progress (`begin_frame` called, `end_frame` not yet): what is freed now may be read by it (see `retire_tag`).
    in_frame: bool,
    /// The self-check (`check`), when on.
    check: Option<CheckState>,
    opts: DrawOptions,
    /// The mask of [`Terrain::ghosts_needed`], shared with the `Terrain`.
    ghost_mask: Arc<AtomicU8>,
    /// `vk_watertight_seams` (not vanilla): the vertices are placed seam-exact, see `pass::uniform_bytes_mode`.
    watertight: bool,
    /// FADE-IN (`chunk_fade_in`, not vanilla): the seconds a new section takes to fade in (0 = off).
    fade_seconds: f32,
    /// A test hook: every section is held at this fade progress (0 = fog, 1 = shown) whatever its age.
    fade_hold: Option<f32>,
    scratch: Scratch,
    /// `MC_VK_TERRAIN_LOG=1`: the draw stats of every 100th frame go to stderr.
    log: bool,
    /// By (variant, colour format, sample count, alpha-to-coverage).
    pipelines: HashMap<(u8, vk::Format, u32, bool), vk::Pipeline>,
    set_layout: vk::DescriptorSetLayout,
    pipeline_layout: vk::PipelineLayout,
    pool: vk::DescriptorPool,
    shader: vk::ShaderModule,
    /// GPUCOST2: the lean module (`terrain_lean.spv`), used while [`Terrain::lean_ok`] (no fade-in, seam ramp, glow or mip levels).
    shader_lean: vk::ShaderModule,
    /// GPUCOST2: the lean module may be used (default on; `MC_CP3_OFF=lean` or [`Terrain::set_lean`] off keeps the full one).
    lean: bool,
    atlas_sampler: vk::Sampler,
    light_sampler: vk::Sampler,
    /// The atlas filter asked for (F5; [`Terrain::set_filter`] changes it, the sampler follows at the next frame's begin).
    filter: TerrainFilter,
    /// The filter `atlas_sampler` (and the descriptor set layout that holds it) was made for.
    built_filter: TerrainFilter,
    /// The anisotropy the atlas sampler uses (1.0 = off).
    anisotropy: f32,
    retired: VecDeque<(u64, Retired)>,
    submitted: u64,
    frames_in_flight: usize,
    started: Instant,
    stats: TerrainStats,
    /// `stats` as the last frame ended (the F3 lines while the passes are recorded on the emulator's worker, EMU-RT2).
    ended_stats: TerrainStats,
    /// The handles of each client id ([`Terrain::upload_section_id`]); index 0 is never given out.
    ids: Vec<[u32; LAYERS]>,
    /// The section each client id was uploaded for (parallel to `ids`; the audit names a lost section by it).
    id_keys: Vec<SectionKey>,
    /// The handles of a pass of client ids, translated (kept between passes to spare the allocation).
    id_scratch: Vec<u32>,
    /// Resident pass lists: the client ids of each slot of the game's window (`Terrain::set_slot_ids`), the ids a bitmap pass names are read from here.
    slot_ids: Vec<[u32; LAYERS]>,
    /// The ids of a bitmap pass (kept between passes to spare the allocation).
    bits_scratch: Vec<u32>,
    warned: bool,
    /// The audit's findings, shared with the [`Terrain`] (`take_audit`) so the client reads them without this lock.
    audit: Arc<Mutex<audit::Shared>>,
    /// The audit does not report lost ids before this frame (every section was dropped on purpose: the vertex form changed).
    audit_quiet_until: u64,
    /// The frame from which uploads have been pending without a break, and whether that was reported.
    pending_since: Option<(u64, bool)>,
    /// The next table slot the audit's stepwise scan of the book looks at, and the sections it has looked at in the pass so far.
    audit_cursor: u32,
    /// (`MC_VK_TERRAIN_LOG`: nanoseconds spent in `audit_frame` / in the id loop of `draw_pass_ids_in_frame`, since the start)
    audit_ns: [u64; 2],
    audit_scanned: u32,
    /// Frames whose transfers failed since the start, and the last error (the passes draw what exists).
    transfer_failures: u64,
}

/// The client ids of a [`Terrain`] (EMU-RT2): handed out and taken back on the game thread when it uploads and removes a section, while the
/// upload itself, which picks the table slot, may run later on the emulator's worker. An id comes back at once: the upload that gets it
/// again runs after the removal that freed it (one command stream).
#[derive(Default)]
struct IdAlloc {
    next: u32,
    free: Vec<u32>,
}

/// The newest tag released when a frame begins with `submitted` frames behind it: the begin has waited for the fence of the frame that used
/// its slot, `frames_in_flight` frames before it (counting from 1: frame `submitted + 1`), so frames up to `submitted + 1 - F` are done.
fn release_threshold(submitted: u64, frames_in_flight: usize) -> u64 {
    (submitted + 1).saturating_sub(frames_in_flight as u64)
}

/// The tag of a free made when `submitted` frames were submitted: the frames up to that one may still read the thing, and when it is made
/// while the next frame is in progress (`in_frame`: between its `begin_frame` and `end_frame`, which is when the game thread uploads and removes
/// sections, and the frame may already have recorded draws of what is freed now) that frame reads it too. P8-4: the frees of the game thread used
/// the tag of the frames submitted, so a table slot or a range freed after the frame's draws were recorded came back one frame too early.
fn retire_tag(submitted: u64, in_frame: bool) -> u64 {
    submitted + u64::from(in_frame)
}

/// The pipeline variant of the solid quads: the opaque layer's, with the fragment shader without the alpha test.
const VARIANT_SOLID: u8 = 3;

/// The pipeline variant of the translucent colour pass without depth writes (stained glass in view): blend on, depth test on, no depth write.
const VARIANT_NO_DEPTH: u8 = 4;

/// The pipeline variant of the translucent sort's colour pass (`translucent_sort`): blend on, depth test on, no depth write, back faces culled.
const VARIANT_SORTED: u8 = 5;

/// The pipeline variant of a pass: 0 opaque and cut-out, 1 translucent, 2 translucent depth only, [`VARIANT_SOLID`] the opaque layer's solid quads.
fn variant(layer: usize, depth_only: bool, solid: bool) -> u8 {
    match (layer, depth_only) {
        (0, _) if solid => VARIANT_SOLID,
        (0, _) => 0,
        (_, false) => 1,
        (_, true) => 2,
    }
}

/// `Terrain::ghost_mask` bits: `gpu_pass` (opaque and depth-only passes) / `ordered_pass` (the translucent passes) are in use.
const GHOST_FREE_CULL: u8 = 1;
const GHOST_FREE_ORDERED: u8 = 2;

/// The ids of the slots whose bits are set (`bits`: little-endian 64-bit words) for `layer`, in the order of the slots; a slot without a table entry or
/// without an id in the layer is left out. `out` is cleared first.
pub fn ids_of_bits(bits: &[u8], table: &[[u32; LAYERS]], layer: usize, out: &mut Vec<u32>) {
    out.clear();
    for (w, word) in bits.chunks(8).enumerate() {
        let mut v = 0u64;
        for (i, b) in word.iter().enumerate() {
            v |= u64::from(*b) << (i * 8);
        }
        while v != 0 {
            let slot = w * 64 + v.trailing_zeros() as usize;
            v &= v - 1;
            if let Some(&id) = table.get(slot).map(|t| &t[layer]) {
                if id != 0 {
                    out.push(id);
                }
            }
        }
    }
}

/// A native terrain: share it between the sink (`upload_section`, `queue_pass`) and the renderer (`Renderer::set_world_pass`).
pub struct Terrain {
    inner: Mutex<Inner>,
    /// CLIENT-PERF-5: which passes the GPU makes without reading the game's ghosts (`GHOST_FREE_*`), kept current by `Inner::publish_ghost_mask`; read by
    /// the game's thread without the lock (the render thread holds it while it records).
    ghost_mask: Arc<AtomicU8>,
    ids: Mutex<IdAlloc>,
    audit: Arc<Mutex<audit::Shared>>,
    /// LOD slice L3: the distant-terrain pass of this device, made on first use (`Terrain::lod`).
    lod: Mutex<Option<Option<Arc<crate::lod::LodRenderer>>>>,
}

/// The most taps of the terrain shader's anisotropic filtering (`atlas_color` in `terrain.wgsl`; the same 16 the options offer).
pub const MAX_ANISOTROPY: f32 = 16.0;

/// The anisotropy the terrain shader uses: the request (0 and 1 are off) limited to [`MAX_ANISOTROPY`]. (The device does not matter: the filtering is done
/// in the fragment shader, tap by tap inside the sprite, not by the sampler, see `atlas_color`.)
fn sampler_anisotropy(requested: u32) -> f32 {
    (requested as f32).clamp(1.0, MAX_ANISOTROPY)
}

/// The atlas sampler for `filter` and the anisotropy the shader uses (1.0 = off): nearest and repeat without mip levels (`TextureUtil.uploadImage`), else
/// [`mipped_atlas_sampler`].
fn make_atlas_sampler(dev: &Device, filter: TerrainFilter) -> Result<(vk::Sampler, f32), VkError> {
    let d = dev.raw();
    if filter.mip_levels == 0 {
        let info = vk::SamplerCreateInfo::default()
            .mag_filter(vk::Filter::NEAREST)
            .min_filter(vk::Filter::NEAREST)
            .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
            .address_mode_u(vk::SamplerAddressMode::REPEAT)
            .address_mode_v(vk::SamplerAddressMode::REPEAT)
            .address_mode_w(vk::SamplerAddressMode::REPEAT)
            .max_lod(0.0);
        return Ok((unsafe { d.create_sampler(&info, None) }.ctx("vkCreateSampler")?, 1.0));
    }
    // with mip levels (F5): nearest magnification (close up it is the same pixel art), linear minification and between levels. The lod range is open:
    // the view limits it to the levels the atlas image has. Anisotropic filtering is the shader's (its taps stay inside their sprite)
    let info = mipped_atlas_sampler();
    Ok((unsafe { d.create_sampler(&info, None) }.ctx("vkCreateSampler")?, sampler_anisotropy(filter.anisotropy)))
}

/// The atlas sampler of a terrain with mip levels (F5): nearest magnification (close up it is the same pixel art), linear minification and between
/// levels, repeat (`TextureUtil.uploadImage`). The lod range is open: the view limits it to the levels the atlas image has. No hardware anisotropy:
/// the hardware's taps run beyond the sprite into its neighbours in the atlas (lines along block edges), so the shader takes them itself.
fn mipped_atlas_sampler() -> vk::SamplerCreateInfo<'static> {
    vk::SamplerCreateInfo::default()
        .mag_filter(vk::Filter::NEAREST)
        .min_filter(vk::Filter::LINEAR)
        .mipmap_mode(vk::SamplerMipmapMode::LINEAR)
        .address_mode_u(vk::SamplerAddressMode::REPEAT)
        .address_mode_v(vk::SamplerAddressMode::REPEAT)
        .address_mode_w(vk::SamplerAddressMode::REPEAT)
        .anisotropy_enable(false)
        .max_anisotropy(1.0)
        .min_lod(0.0)
        .max_lod(vk::LOD_CLAMP_NONE)
}

/// How the terrain atlas is filtered (F5; **not vanilla**: 1.6.4 has no mipmaps). The default is the original's look: one level, nearest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TerrainFilter {
    /// The mip levels below the base that the client builds (0 = off). With levels, the atlas sampler is linear between texels of a minified
    /// level and between levels; magnification stays nearest (close up it is the same pixel art).
    pub mip_levels: u32,
    /// The most samples of anisotropic filtering (0 or 1 = off; capped by the device's limit). Only with `mip_levels > 0`.
    pub anisotropy: u32,
}

impl Terrain {
    pub fn new(dev: Arc<Device>) -> Result<Terrain, VkError> {
        Self::with_filter(dev, TerrainFilter::default())
    }

    /// A terrain whose atlas is filtered as `filter` says (F5). The filter is fixed for the terrain's life (the sampler is part of the
    /// descriptor set layout).
    pub fn with_filter(dev: Arc<Device>, filter: TerrainFilter) -> Result<Terrain, VkError> {
        Self::with_in_place(dev, filter, None)
    }

    /// [`Terrain::with_filter`] with GP-6's in-place arenas decided by the caller (`Some(true)`: arenas in device-local host-visible memory written in
    /// place, `Some(false)`: the staged copies; None: by the device and the `MC_CP3_OFF=gp6` / `MC_GP6_FORCE_UMA=1` switches, see [`crate::uma`]).
    pub fn with_in_place(dev: Arc<Device>, filter: TerrainFilter, in_place: Option<bool>) -> Result<Terrain, VkError> {
        let inner = Inner::new(dev, filter, in_place)?;
        let audit = Arc::clone(&inner.audit);
        let ghost_mask = Arc::clone(&inner.ghost_mask);
        Ok(Terrain { inner: Mutex::new(inner), ghost_mask, ids: Mutex::default(), audit, lod: Mutex::new(None) })
    }

    /// The distant-terrain pass (LOD slice L3) of this terrain's device, made on the first call (None if it cannot be made). It draws with the
    /// terrain's atlas ([`Terrain::atlas_view`]).
    pub fn lod(&self) -> Option<Arc<crate::lod::LodRenderer>> {
        let mut g = self.lod.lock().unwrap_or_else(|e| e.into_inner());
        if g.is_none() {
            let dev = self.lock().dev.clone();
            *g = Some(match crate::lod::LodRenderer::new(&dev) {
                Ok(l) => Some(Arc::new(l)),
                Err(e) => {
                    eprintln!("[render-vk] lod: the distant-terrain pass could not be made: {e}");
                    None
                }
            });
        }
        g.clone().flatten()
    }

    /// LIVE-GFX: another atlas filter. The levels the client is asked to build ([`Terrain::wanted_mip_levels`]) change at once; the sampler (it is part of
    /// the descriptor set layout) is made again when the next frame begins, after the device is idle, so no frame in flight sees the old one go.
    /// The caller uploads the atlas again with the new number of levels (`set_atlas_mipped` / `set_atlas`). Returns whether the filter changed.
    pub fn set_filter(&self, filter: TerrainFilter) -> bool {
        let mut g = self.lock();
        let changed = g.filter != filter;
        g.filter = filter;
        changed
    }

    /// The filter asked for (the one of [`Terrain::with_filter`] or the last [`Terrain::set_filter`]).
    pub fn filter(&self) -> TerrainFilter {
        self.lock().filter
    }

    /// The mip levels the client is asked to build (the filter's; 0 = none).
    pub fn wanted_mip_levels(&self) -> u32 {
        self.lock().filter.mip_levels
    }

    /// The anisotropy the terrain shader uses (1.0 = off): the filter's, at most 16 (not the device's limit: the shader filters, see `atlas_color`).
    pub fn anisotropy_in_use(&self) -> f32 {
        self.lock().anisotropy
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

    /// A client id for an upload ([`Terrain::upload_section_id`]); never 0. Given out by the thread that queues the uploads (EMU-RT2).
    pub fn new_id(&self) -> u32 {
        let mut a = self.ids.lock().unwrap_or_else(|e| e.into_inner());
        a.free.pop().unwrap_or_else(|| {
            a.next += 1;
            a.next
        })
    }

    /// Takes back a client id whose section was removed ([`Terrain::remove_section_id`] queued before any upload that gets it again).
    pub fn free_id(&self, id: u32) {
        if id != 0 {
            self.ids.lock().unwrap_or_else(|e| e.into_inner()).free.push(id);
        }
    }

    /// Whether a layer given to `upload_section` draws something (gets a handle).
    pub fn layer_draws(layer: &Option<Arc<CompactLayer>>) -> bool {
        layer.as_ref().is_some_and(|l| !l.is_empty())
    }

    /// [`Terrain::upload_section`] under a client id (EMU-RT2): the caller's handle of layer `l` is `id` where [`Terrain::layer_draws`] and 0
    /// elsewhere, which it may use in [`Terrain::draw_pass_ids_in_frame`] and [`Terrain::remove_section_id`] before this runs (the upload is
    /// queued with them). `id` 0: a section that draws nothing.
    pub fn upload_section_id(&self, id: u32, key: SectionKey, lod: u8, layers: [Option<Arc<CompactLayer>>; LAYERS]) {
        let mut g = self.lock();
        let handles = g.upload_section(key, lod, layers);
        if id != 0 {
            let i = id as usize;
            if g.ids.len() <= i {
                g.ids.resize(i + 1, [0; LAYERS]);
            }
            if g.id_keys.len() <= i {
                g.id_keys.resize(i + 1, SectionKey::default());
            }
            g.ids[i] = handles;
            g.id_keys[i] = key;
        }
    }

    /// [`Terrain::remove_section`] of the section uploaded under `id`.
    pub fn remove_section_id(&self, key: SectionKey, id: u32) {
        let mut g = self.lock();
        let handle = g.ids.get_mut(id as usize).map_or([0; LAYERS], std::mem::take);
        g.remove_section(key, handle);
    }

    /// The blocks atlas, whole (RGBA, row 0 at the top): a new stitch.
    pub fn set_atlas(&self, width: u32, height: u32, rgba: Vec<u8>) {
        self.lock().set_atlas(width, height, rgba);
    }

    /// SHINE: the emissive mask of the blocks atlas (`levels[0]` the base, R8, `width x height`, then the box-filtered levels): which texels stay bright in the
    /// dark. Sent with every atlas; the shader reads it only while [`Terrain::set_glow`] is above 0.
    pub fn set_emissive_mask(&self, width: u32, height: u32, levels: Vec<Vec<u8>>) {
        self.lock().set_emissive_mask(width, height, levels);
    }

    /// HDR (`docs/extensions/hdr/PLAN.md`): how far the bright parts of the emissive mask's texels go above paper white in the RGBA16F frame, in 1/1000
    /// (0 = off, the terrain is drawn as it was without HDR). Only for a renderer whose frame is the HDR frame.
    pub fn set_hdr_gain(&self, permille: u16) {
        self.lock().hdr_gain = permille.min(8000);
    }

    /// SHINE: the glow in per cent: how far a texel of the emissive mask leaves the lightmap (100 = fully lit, 0 = off: the terrain is drawn as it was without Shine).
    pub fn set_glow(&self, percent: u8) {
        self.lock().glow = percent.min(100);
    }

    /// GPUCOST2: allow (default) or forbid the lean shader module (the tests compare the two; `MC_CP3_OFF=lean` is the run-time switch).
    pub fn set_lean(&self, on: bool) {
        self.lock().lean = on;
    }

    /// GPUCOST2: whether the next draw uses the lean shader module.
    pub fn lean_in_use(&self) -> bool {
        self.lock().lean_ok()
    }

    /// A rectangle of the atlas changed (an animated sprite's next frame).
    pub fn atlas_region(&self, x: u32, y: u32, w: u32, h: u32, rgba: Vec<u8>) {
        self.lock().atlas_region(x, y, w, h, rgba);
    }

    /// The blocks atlas with a mip chain (F5): the base level `rgba`, then `mips[k - 1]` for level `k`, RGBA, `(width >> k) x (height >> k)` texels each.
    /// `tiles` says how the atlas is cut (the shader keeps a minified lookup inside its tile): the default clamps nothing.
    /// Without `mips` this is [`Terrain::set_atlas`].
    pub fn set_atlas_mipped(&self, width: u32, height: u32, rgba: Vec<u8>, tiles: pass::AtlasTiles, mips: Vec<Vec<u8>>) {
        self.lock().set_atlas_mipped(width, height, rgba, tiles, mips);
    }

    /// A rectangle of one level of the mipped atlas changed (level 0 is [`Terrain::atlas_region`]).
    pub fn atlas_mip_region(&self, level: u32, x: u32, y: u32, w: u32, h: u32, rgba: Vec<u8>) {
        self.lock().atlas_mip_region(level, x, y, w, h, rgba);
    }

    /// GFXFIX-3 (dynamic lights, not vanilla): the lights of the passes that follow (None or none = the terrain is lit as before). Sent once a frame, before its passes.
    pub fn set_dyn_lights(&self, lights: Option<Arc<DynLights>>) {
        self.lock().dyn_lights = lights.filter(|l| !l.is_empty());
    }

    /// The translucent colour passes queued from now on (until the next call) blend without writing depth: with stained glass in the frame the layer is
    /// drawn far to near without the depth-only pass (see the game's `WorldRenderer::render_pass`), and a nearer quad must not hide the one behind it.
    pub fn set_translucent_no_depth(&self, on: bool) {
        self.lock().translucent_no_depth = on;
    }

    /// The translucent colour passes queued from now on (until the next call) cull the back faces as well (with [`Terrain::set_translucent_no_depth`]:
    /// the translucent sort's colour pass, whose quads come back to front).
    pub fn set_translucent_cull(&self, on: bool) {
        self.lock().translucent_cull = on;
    }

    /// LOD seam (slice 4, `parts/seam.wgsl`): the outer edge of the chunk columns the exact renderer draws, `[min x, min z, max x, max z]` in blocks, for the passes
    /// that follow (the last chunk's light ramps toward the distant terrain's flat light). `None` (no distant terrain): the passes draw as before.
    pub fn set_seam_rect(&self, rect: Option<[f32; 4]>) {
        self.lock().seam_rect = rect;
    }

    /// The translucent sort: layer 1 of the section uploaded under client id `id` as `key` is now `layer`, the same quads in another order. The
    /// vertices go to the place the layer has (the palette too: the same values); nothing happens when the section was replaced or removed since,
    /// or when the layer is not of the same size.
    pub fn resort_section_id(&self, id: u32, key: SectionKey, layer: Arc<CompactLayer>) {
        let mut g = self.lock();
        let Some(slot) = g.ids.get(id as usize).and_then(|h| h[1].checked_sub(1)) else { return };
        g.resort_layer(slot, key, 1, layer);
    }

    /// Queues one pass for the frame: the section handles of `layer`, in the order they are to be drawn (the game's sort order).
    pub fn queue_pass(&self, params: PassParams, draws: &[u32]) {
        self.lock().queue_pass(params, draws);
    }

    /// Draws a pass now, inside the GL emulator's frame at `nf` (VK7b): queues it, records the frame's transfers if this is the first pass
    /// of the frame, then the pass' draws into `nf.cmd`, which must be inside the rendering scope. The caller binds its own state again.
    pub fn draw_pass_in_frame(&self, nf: &crate::emu::NativeFrame<'_>, params: PassParams, draws: &[u32]) {
        let mut g = self.lock();
        g.queue_pass(params, draws);
        if let Err(e) = g.record_pass_in_frame(nf) {
            eprintln!("[render-vk] terrain: the pass could not be recorded: {e}");
        }
    }

    /// Resident pass lists: the game's window was made again with `reset` slots (none has a section), then the slots `changes` got these client ids (one per
    /// layer, 0 for none), in order. Call it where the uploads are ordered (the emulator's command stream), before the passes that read it.
    pub fn set_slot_ids(&self, reset: Option<usize>, changes: &[(u32, [u32; LAYERS])]) {
        let mut g = self.lock();
        if let Some(n) = reset {
            g.slot_ids.clear();
            g.slot_ids.resize(n, [0; LAYERS]);
        }
        for &(slot, ids) in changes {
            let i = slot as usize;
            if g.slot_ids.len() <= i {
                g.slot_ids.resize(i + 1, [0; LAYERS]);
            }
            g.slot_ids[i] = ids;
        }
    }

    /// [`Terrain::draw_pass_ids_in_frame`] of the slots whose bits are set in `bits` (little-endian 64-bit words, bit `i` of word `i / 64` for slot `i`): the
    /// ids [`Terrain::set_slot_ids`] gave them for the pass' layer, in the order of the slots. A slot that was never given an id draws nothing.
    pub fn draw_pass_bits_in_frame(&self, nf: &crate::emu::NativeFrame<'_>, params: PassParams, bits: &[u8]) {
        let mut ids = {
            let mut g = self.lock();
            let mut ids = std::mem::take(&mut g.bits_scratch);
            ids_of_bits(bits, &g.slot_ids, params.layer, &mut ids);
            ids
        };
        self.draw_pass_ids_in_frame(nf, params, ids.iter().copied());
        ids.clear();
        self.lock().bits_scratch = ids;
    }

    /// [`Terrain::draw_pass_in_frame`] of the sections named by client ids ([`Terrain::upload_section_id`]); an id with nothing in the pass'
    /// layer draws nothing.
    pub fn draw_pass_ids_in_frame(&self, nf: &crate::emu::NativeFrame<'_>, params: PassParams, ids: impl IntoIterator<Item = u32>) {
        let mut g = self.lock();
        let started = g.log.then(Instant::now);
        let mut handles = std::mem::take(&mut g.id_scratch);
        handles.clear();
        // (the audit: the game lists an id only for a section it holds a mesh of, so a listed id that draws nothing is a lost section; Off: no audit work)
        let mode = audit::mode();
        let audited = !params.depth_only && mode != audit::Mode::Off;
        let sample = audit::Sample::new(mode, g.submitted);
        let mut listed = 0u64;
        let mut faults: Vec<(u32, audit::Fault)> = Vec::new();
        handles.extend(ids.into_iter().map(|id| {
            let raw = (id & !GHOST) as usize;
            let h = g.ids.get(raw).map_or(0, |h| h[params.layer]);
            if audited && raw != 0 && sample.hits(raw as u32) {
                listed += 1;
                let key = (g.id_keys.len() > raw).then(|| g.id_keys[raw]);
                if let Some(f) = audit::judge_handle(&g.book, key, h, params.layer) {
                    faults.push((raw as u32, f));
                }
            }
            if h != 0 {
                h | (id & GHOST)
            } else {
                0
            }
        }));
        if audited {
            g.audit_listed(params.layer, listed, &faults);
        }
        if let Some(t) = started {
            g.audit_ns[1] += t.elapsed().as_nanos() as u64;
        }
        g.queue_pass(params, &handles);
        g.id_scratch = handles;
        if let Err(e) = g.record_pass_in_frame(nf) {
            eprintln!("[render-vk] terrain: the pass could not be recorded: {e}");
        }
    }

    /// The atlas image's view and a number that changes when the image is replaced; None until the atlas has been uploaded (the view is in
    /// `SHADER_READ_ONLY_OPTIMAL` whenever a frame draws, see `record_transfers`). The particle pass samples the same pixels.
    pub fn atlas_view(&self) -> Option<(vk::ImageView, u64)> {
        let g = self.lock();
        g.atlas.as_ref().filter(|a| a.ready).map(|a| (a.target.view, a.generation))
    }

    pub fn stats(&self) -> TerrainStats {
        self.lock().stats()
    }

    /// The draw figures (`passes`, `draws`, `frame`) of the last frame that ended: what the F3 lines show while the passes are recorded on the
    /// emulator's worker, which may be in the middle of a frame when the game reads them (EMU-RT2).
    pub fn ended_frame_stats(&self) -> TerrainStats {
        self.lock().ended_stats
    }

    /// How the draw lists are made (VK10).
    pub fn draw_options(&self) -> DrawOptions {
        self.lock().opts
    }

    /// Changes how the draw lists are made, from the next pass on (the tests and tools; the picture does not change).
    pub fn set_draw_options(&self, opts: DrawOptions) {
        let mut g = self.lock();
        g.opts = opts;
        g.publish_ghost_mask();
    }

    /// Seam-exact vertices (`vk_watertight_seams`, not vanilla), from the next pass on: a vertex is placed from its absolute position alone, so the
    /// shared corners of neighbouring sections are bit-identical and the rasteriser leaves no crack between them. Off: the original's chain of matrices.
    pub fn set_watertight(&self, on: bool) {
        self.lock().watertight = on;
    }

    /// FADE-IN (`chunk_fade_in`, not vanilla), from the next pass on: a section made drawable fades in over `seconds` (0 = off, the pass is the one it
    /// always was) from see-through to opaque (the opaque layers are dithered away in proportion, the translucent layer's alpha is scaled; no colour
    /// changes). The time is kept per section from the moment its first mesh was made drawable: a rebuild keeps it (a changed block never fades again),
    /// sections made together fade together, and sections that are already older than `seconds` are not touched when the fade is turned on.
    pub fn set_fade(&self, seconds: f32) {
        let mut t = self.lock();
        t.fade_seconds = if seconds.is_finite() { seconds.max(0.0) } else { 0.0 };
    }

    /// A hook for screenshots (`MC_GFX_CHUNK_FADE_HOLD`): with the fade on, every section is drawn at this progress, 0 (see-through) to 1 (opaque),
    /// whatever its age. None: the clock decides.
    pub fn set_fade_hold(&self, progress: Option<f32>) {
        self.lock().fade_hold = progress.filter(|p| p.is_finite());
    }

    /// The fade now: the seconds (0 = off).
    pub fn fade(&self) -> f32 {
        self.lock().fade_seconds
    }

    /// The 16-byte palette vertex (`vk_vertex_palette`, SOD-5): the layers' x, y, z, u, v are fetched from a per-layer palette in a storage buffer,
    /// exactly the mesher's own `f32` bits, so the picture is the same as with the 28-byte vertex. Changing it drops every section the terrain holds (the
    /// arenas change their stride; a client uploads them again) and tells the meshing workers
    /// ([`vertex::set_palette_encoding`]) which form to make. Call it where the uploads are ordered (the emulator's command stream).
    pub fn set_vertex_palette(&self, on: bool) {
        vertex::set_palette_encoding(on);
        self.lock().set_vertex_palette(on);
    }

    /// Whether the palette vertex is on.
    pub fn vertex_palette(&self) -> bool {
        self.lock().palette
    }

    /// Whether the seam-exact vertices are on.
    pub fn watertight(&self) -> bool {
        self.lock().watertight
    }

    /// Turns the GPU culling (VK11) on or off, from the next pass on. It needs `drawIndirectCount`; without it the CPU path draws.
    pub fn set_gpu_culling(&self, on: bool) {
        let mut g = self.lock();
        g.opts.gpu_cull = on;
        g.publish_ghost_mask();
    }

    /// The two-phase occlusion culling of the opaque terrain (`occlude`), from the next pass on. It needs the GPU culling, `fragmentStoresAndAtomics` and the
    /// emulator's frame; without any of them the pass is drawn as without it. `Auto` runs it while it hides enough, `Always` whatever it hides (the tests).
    /// The picture is the same in every mode.
    pub fn set_occlusion(&self, mode: OcclusionMode) {
        self.lock().occ_mode = mode;
    }

    /// The mode set by [`Terrain::set_occlusion`].
    pub fn occlusion_mode(&self) -> OcclusionMode {
        self.lock().occ_mode
    }

    /// Whether the occlusion culling can run now: a mode other than `Off`, the GPU culling on and usable, a device that lets a fragment shader write a buffer.
    pub fn occlusion_active(&self) -> bool {
        let g = self.lock();
        g.occ_mode != OcclusionMode::Off && g.opts.gpu_cull && !g.gpu_failed && !g.occ_failed && g.dev.has_indirect_count() && g.dev.has_fragment_stores()
    }

    /// Turns the ordered translucent pass on the GPU (SOD-7, `gpuorder`) on or off, from the next pass on. It needs `drawIndirectCount`; without it the
    /// CPU path draws the blended pass. It does not need the GPU culling ([`Terrain::set_gpu_culling`]) of the opaque pass.
    pub fn set_gpu_translucent(&self, on: bool) {
        let mut g = self.lock();
        g.opts.gpu_translucent = on;
        g.publish_ghost_mask();
    }

    /// Draws the regions of the GPU-made opaque pass nearest first (SOD-15), from the next pass on. Only the order of the draws changes.
    pub fn set_front_to_back(&self, on: bool) {
        self.lock().opts.front_to_back = on;
    }

    /// Draws the opaque layer's solid quads without the alpha test (SOD-10), from the next pass on, and has the meshing workers sort them into their own
    /// buckets from now on (sections meshed before keep all their quads in the cut-out ones). Both are only a different way to the same picture.
    pub fn set_solid_split(&self, on: bool) {
        self.lock().opts.solid_split = on;
        solid::set_split_enabled(on);
    }

    /// Whether the translucent passes are made by the GPU now: the switch on, the device able, no failure so far.
    pub fn gpu_translucent_active(&self) -> bool {
        let g = self.lock();
        g.opts.gpu_translucent && !g.gpu_failed && g.dev.has_indirect_count()
    }

    /// CLIENT-PERF-5: whether the pass of `layer` (`depth_only`: fancy water's depth twin) reads the game's *ghosts* (SOD-6, `GHOST`): only the CPU path does, to place its
    /// region groups; the two GPU paths (`gpu_pass`, `ordered_pass`) skip them. False: the game may leave the ghosts out of the list (the picture is the same: they draw
    /// nothing and the GPU's regions are not drawn in the list's order). It turns true again when the GPU path fails (`gpu_failed`) or is switched off. Lock-free.
    pub fn ghosts_needed(&self, layer: usize, depth_only: bool) -> bool {
        let m = self.ghost_mask.load(Ordering::Relaxed);
        let free = if layer == 1 { m & GHOST_FREE_ORDERED != 0 || (depth_only && m & GHOST_FREE_CULL != 0) } else { layer == 0 && m & GHOST_FREE_CULL != 0 };
        !free
    }

    /// Whether the GPU culling is on, usable and has not failed: the opaque and the depth-only passes are made by it.
    pub fn gpu_culling_active(&self) -> bool {
        let g = self.lock();
        g.opts.gpu_cull && !g.gpu_failed && g.dev.has_indirect_count()
    }

    /// Keeps the GPU culling's counters and commands in host-visible memory (from the next buffers made on) so [`Terrain::gpu_commands`] can read
    /// them. For the tests; it slows the draw on a discrete card.
    pub fn set_gpu_readback(&self, on: bool) {
        let mut g = self.lock();
        g.gpu_readback = on;
        if let Some(c) = g.gpu.as_mut() {
            c.set_readback(on);
        }
        if let Some(c) = g.order.as_mut() {
            c.set_readback(on);
        }
    }

    /// The commands the GPU made for pass `pass` of the last frame, per region (keyed by the region), in the buffer's order. Needs
    /// [`Terrain::set_gpu_readback`] set before the frame, and the frame done (a readback).
    pub fn gpu_commands(&self, pass: usize) -> Vec<(RegionKey, Vec<DrawCmd>)> {
        let mut g = self.lock();
        let g = &mut *g;
        let slot = g.last_slot;
        let (Some(Some(plan)), Some(gpu)) = (g.last_plans.get(pass), g.gpu.as_mut()) else { return Vec::new() };
        let per_region = gpu.read_back(slot, pass, &plan.infos);
        per_region.into_iter().enumerate().filter_map(|(rs, cmds)| plan.keys.get(rs).copied().flatten().map(|k| (k, cmds))).collect()
    }

    /// The commands the ordered translucent pass made for pass `pass` of the last frame (needs [`Terrain::set_gpu_readback`] set before the frame,
    /// and the frame done): one entry per segment (a run of the list in one region), in the order the segments are drawn, each with its commands in
    /// the order they are drawn.
    pub fn gpu_commands_ordered(&self, pass: usize) -> Vec<Vec<(RegionKey, DrawCmd)>> {
        let mut g = self.lock();
        let g = &mut *g;
        let slot = g.last_slot;
        let (Some(Some(plan)), Some(order)) = (g.last_plans.get(pass), g.order.as_mut()) else { return Vec::new() };
        let segments: Vec<Segment> = plan
            .regions
            .iter()
            .map(|r| Segment { first: (r.cmd_offset / draw::CMD_SIZE as u64) as u32, len: r.cap, region_slot: r.region_slot, arena: r.arena })
            .collect();
        let per_segment = order.read_back(slot, plan.made_by, &segments);
        // (a segment can hold the sections of many regions: each command's region is its section's, by the table slot in its first instance)
        per_segment.into_iter().map(|cmds| cmds.into_iter().filter_map(|c| g.book.section(c.first_instance).map(|r| (r.region, c))).collect()).collect()
    }

    /// What the ordered translucent pass should make for a pass over `handles`, by the Rust twin of the shader: the commands in the list's order,
    /// each with its region (tests).
    pub fn reference_ordered(&self, params: &PassParams, handles: &[u32]) -> Vec<(RegionKey, DrawCmd)> {
        self.lock().reference_ordered(params, handles)
    }

    /// What the GPU culling should make for a pass over `handles`, computed on the CPU by the shader's Rust twin (tests): per region the commands.
    pub fn reference_commands(&self, params: &PassParams, handles: &[u32]) -> Vec<(RegionKey, Vec<DrawCmd>)> {
        self.lock().reference_commands(params, draw::ALL_BUCKETS, handles)
    }

    /// [`Terrain::reference_commands`] of a pass over the buckets `buckets` of the opaque layer (the solid pass, the cut-out one: SOD-10).
    pub fn reference_commands_of(&self, params: &PassParams, buckets: std::ops::Range<usize>, handles: &[u32]) -> Vec<(RegionKey, Vec<DrawCmd>)> {
        self.lock().reference_commands(params, buckets, handles)
    }

    /// The table slot of a section (tests and tools).
    pub fn slot_of(&self, key: SectionKey) -> Option<u32> {
        self.lock().book.slot_of(key)
    }

    /// Turns the self-check (`check`) on for every `every`th frame (0: off); `MC_VK_TERRAIN_CHECK=N` does the same at the start. Sections made
    /// before it was turned on are not compared (their meshes were not kept).
    pub fn set_self_check(&self, every: u32) {
        let mut g = self.lock();
        g.check = (every > 0).then(|| CheckState { every: u64::from(every), data: HashMap::new(), jobs: VecDeque::new(), log: check::Log::default() });
    }

    /// Tests of the self-check itself: from now on the check expects `mesh` in the range of layer `layer` of the section under `key` (the mesh it
    /// was uploaded with is forgotten), so a mesh that is not what the arena holds must be reported. False: no such section or no check.
    #[doc(hidden)]
    pub fn check_expect(&self, key: SectionKey, layer: usize, mesh: Arc<CompactLayer>) -> bool {
        let mut g = self.lock();
        let Some(slot) = g.book.slot_of(key) else { return false };
        match g.check.as_mut() {
            Some(c) => c.data.insert((slot, layer), (mesh, None)).is_some(),
            None => false,
        }
    }

    /// RENDER-AUDIT: what the audit found since the last call: the sections the game draws that the terrain cannot (to be meshed again) and the lines
    /// for the flight recorder. Takes the audit's own lock only, never the terrain's.
    pub fn take_audit(&self) -> audit::Report {
        self.audit.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    /// RENDER-AUDIT: the audit's counters (the flight recorder prints their changes once a second).
    pub fn audit_summary(&self) -> audit::Summary {
        self.audit.lock().unwrap_or_else(|e| e.into_inner()).summary
    }

    /// The layers uploaded and not yet copied to the GPU (tests).
    #[doc(hidden)]
    pub fn pending_uploads(&self) -> usize {
        self.lock().pending.len()
    }

    /// The violations the self-check has found so far.
    pub fn check_violations(&self) -> u64 {
        self.lock().check.as_ref().map_or(0, |c| c.log.violations)
    }

    /// The first violations' texts.
    pub fn check_messages(&self) -> Vec<String> {
        self.lock().check.as_ref().map(|c| c.log.lines.clone()).unwrap_or_default()
    }

    /// Waits for the device to be idle and compares every arena copy still outstanding (the self-check's last word; tests).
    pub fn check_flush(&self) {
        let mut g = self.lock();
        let dev = g.dev.clone();
        unsafe {
            let _ = dev.raw().device_wait_idle();
        }
        g.check_verify(None);
    }
}

/// Stages the pending bytes of an atlas-like image (the blocks atlas, the emissive mask) in the frame's staging buffer and lists its copies.
fn stage_atlas(a: &mut AtlasState, mapped: &mut [u8], cursor: &mut u64, image_copies: &mut Vec<(vk::Image, Vec<vk::BufferImageCopy>, bool, u32)>) {
    let mut regs = Vec::new();
    let layers = |level: u32| vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR).mip_level(level).layer_count(1);
    // (the base level whole, then the levels whole: a new image gets all of them in its first upload)
    let wholes = a.full.take().into_iter().map(|f| (0u32, f)).chain(a.full_mips.iter_mut().enumerate().filter_map(|(i, f)| f.take().map(|f| (i as u32 + 1, f))));
    for (level, full) in wholes {
        mapped[*cursor as usize..*cursor as usize + full.len()].copy_from_slice(&full);
        regs.push(
            vk::BufferImageCopy::default()
                .buffer_offset(*cursor)
                .image_subresource(layers(level))
                .image_extent(vk::Extent3D { width: (a.extent.0 >> level).max(1), height: (a.extent.1 >> level).max(1), depth: 1 }),
        );
        *cursor += align16(full.len() as u64);
    }
    for r in a.regions.drain(..) {
        mapped[*cursor as usize..*cursor as usize + r.rgba.len()].copy_from_slice(&r.rgba);
        regs.push(
            vk::BufferImageCopy::default()
                .buffer_offset(*cursor)
                .image_subresource(layers(r.level))
                .image_offset(vk::Offset3D { x: r.x as i32, y: r.y as i32, z: 0 })
                .image_extent(vk::Extent3D { width: r.w, height: r.h, depth: 1 }),
        );
        *cursor += align16(r.rgba.len() as u64);
    }
    if !regs.is_empty() {
        image_copies.push((a.target.image, regs, a.ready, a.mips + 1));
        a.ready = true;
    }
}

impl Inner {
    fn new(dev: Arc<Device>, filter: TerrainFilter, in_place: Option<bool>) -> Result<Inner, VkError> {
        let want_in_place = in_place.unwrap_or_else(|| dev.arena_in_place());
        if want_in_place {
            let caps = dev.instance().caps();
            eprintln!("[render-vk] gp6: terrain arenas written in place (device {}, uma {}, device-local host-coherent heap {} MiB)", caps.device_name, caps.memory.uma, caps.memory.device_local_host_coherent_bytes >> 20);
        }
        let arena_loc = crate::uma::arena_location(want_in_place);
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
        let (atlas_sampler, anisotropy) = make_atlas_sampler(&dev, filter)?;
        let light_sampler = mk_sampler(vk::Filter::LINEAR, vk::SamplerAddressMode::CLAMP_TO_EDGE)?;
        // SHINE: the mask: nearest inside a level (up close the texel's edge is the pixel art's; and a linear minification filter read the texels of the
        // NEIGHBOURING sprite at a tile's edge: a white line along the edge of a redstone ore at a distance), linear between the levels, clamped. A texel of
        // a level (at most 8 x 8 atlas texels, `glowed` reads up to level 3) lies inside one tile, so the mask never leaves the sprite.
        let emis_sampler = {
            let info = vk::SamplerCreateInfo::default()
                .mag_filter(vk::Filter::NEAREST)
                .min_filter(vk::Filter::NEAREST)
                .mipmap_mode(vk::SamplerMipmapMode::LINEAR)
                .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                .max_lod(vk::LOD_CLAMP_NONE);
            unsafe { d.create_sampler(&info, None) }.ctx("vkCreateSampler")?
        };
        let mut me = Inner {
            book: Book::new(),
            phys: HashMap::new(),
            slabs: SlabPlan::default(),
            slab_bufs: Vec::new(),
            pending: Vec::new(),
            atlas: None,
            atlas_generation: 0,
            emis: None,
            emis_generation: 0,
            emis_sampler,
            glow: 0,
            hdr_gain: 0,
            lightmap: Target::null(),
            light_pixels: [0; 256],
            light_uploaded: None,
            light_ready: false,
            table: Buf::new(&dev, "terrain section table", (INITIAL_TABLE_ENTRIES * TABLE_ENTRY_SIZE) as u64, vk::BufferUsageFlags::STORAGE_BUFFER, MemoryLocation::CpuToGpu)?,
            table_entries: INITIAL_TABLE_ENTRIES,
            dyn_lights: None,
            translucent_no_depth: false,
            translucent_cull: false,
            seam_rect: None,
            pal: Self::arena_buf(
                &dev,
                arena_loc,
                "terrain palettes",
                u64::from(INITIAL_PALETTE_WORDS) * 4,
                vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST | vk::BufferUsageFlags::TRANSFER_SRC,
            )?,
            pal_capacity: INITIAL_PALETTE_WORDS,
            pal_copy_frame: 0,
            arena_loc,
            done_upto: 0,
            palette: false,
            cull_table: Buf::new(&dev, "terrain cull table", (INITIAL_TABLE_ENTRIES * CULL_ENTRY_BYTES) as u64, vk::BufferUsageFlags::STORAGE_BUFFER, MemoryLocation::CpuToGpu)?,
            gpu: None,
            order: None,
            gpu_failed: false,
            occ: None,
            occ_mode: OcclusionMode::Off,
            occ_failed: false,
            occ_retire: Vec::new(),
            gpu_record_us: 0,
            gpu_readback: false,
            last_slot: 0,
            last_plans: Vec::new(),
            index_buf: None,
            index_quads: 0,
            max_quads: 0,
            slots: Vec::new(),
            passes: Vec::new(),
            drawn: 0,
            transferred: false,
            xfer_serial: None,
            recording: false,
            in_frame: false,
            check: None,
            opts: DrawOptions::from_env(),
            ghost_mask: Arc::new(AtomicU8::new(0)),
            watertight: false,
            fade_seconds: 0.0,
            fade_hold: None,
            scratch: Scratch::default(),
            log: std::env::var_os("MC_VK_TERRAIN_LOG").is_some(),
            pipelines: HashMap::new(),
            set_layout: vk::DescriptorSetLayout::null(),
            pipeline_layout: vk::PipelineLayout::null(),
            pool: vk::DescriptorPool::null(),
            shader: vk::ShaderModule::null(),
            shader_lean: vk::ShaderModule::null(),
            lean: !std::env::var("MC_CP3_OFF").is_ok_and(|v| v.split(',').any(|t| t.trim() == "lean")),
            atlas_sampler,
            light_sampler,
            filter,
            built_filter: filter,
            anisotropy,
            retired: VecDeque::new(),
            submitted: 0,
            frames_in_flight: 1,
            started: Instant::now(),
            stats: TerrainStats::default(),
            ended_stats: TerrainStats::default(),
            ids: vec![[0; LAYERS]],
            id_keys: vec![SectionKey::default()],
            id_scratch: Vec::new(),
            slot_ids: Vec::new(),
            bits_scratch: Vec::new(),
            warned: false,
            audit: Arc::default(),
            audit_quiet_until: 0,
            pending_since: None,
            audit_cursor: 0,
            audit_ns: [0; 2],
            audit_scanned: 0,
            transfer_failures: 0,
            dev,
        };
        // (on an error from here `Drop` destroys what exists)
        me.init_objects()?;
        if let Some(n) = std::env::var("MC_VK_TERRAIN_CHECK").ok().and_then(|v| v.trim().parse::<u64>().ok()).filter(|&n| n > 0) {
            eprintln!("[terrain-check] on: every {n}th frame");
            me.check = Some(CheckState { every: n, data: HashMap::new(), jobs: VecDeque::new(), log: check::Log::default() });
        }
        Ok(me)
    }

    fn init_objects(&mut self) -> Result<(), VkError> {
        let dev = self.dev.clone();
        let d = dev.raw();
        if let Some(m) = self.table.mapped() {
            m.fill(0);
        }
        if let Some(m) = self.cull_table.mapped() {
            m.fill(0);
        }
        self.lightmap = dev.create_target(
            vk::Extent2D { width: 16, height: 16 },
            LIGHTMAP_FORMAT,
            vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST,
            vk::ImageAspectFlags::COLOR,
            "terrain lightmap",
        )?;
        self.set_emissive_mask(1, 1, vec![vec![0u8]]);
        let words = crate::shaders::terrain_spirv();
        self.shader = unsafe { d.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&words), None) }.ctx("vkCreateShaderModule")?;
        let words = crate::shaders::terrain_lean_spirv();
        self.shader_lean = unsafe { d.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&words), None) }.ctx("vkCreateShaderModule")?;
        self.init_set_layouts()
    }

    /// The descriptor set layout (it holds the atlas and the lightmap samplers), the pipeline layout and the pool of the per-slot sets.
    fn init_set_layouts(&mut self) -> Result<(), VkError> {
        let dev = self.dev.clone();
        let d = dev.raw();
        let atlas_s = [self.atlas_sampler];
        let light_s = [self.light_sampler];
        let emis_s = [self.emis_sampler];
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
            vk::DescriptorSetLayoutBinding::default().binding(6).descriptor_type(vk::DescriptorType::STORAGE_BUFFER).descriptor_count(1).stage_flags(vk::ShaderStageFlags::VERTEX),
            vk::DescriptorSetLayoutBinding::default().binding(7).descriptor_type(vk::DescriptorType::STORAGE_BUFFER).descriptor_count(1).stage_flags(vk::ShaderStageFlags::VERTEX),
            // SHINE: the emissive mask and its sampler
            vk::DescriptorSetLayoutBinding::default().binding(8).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).descriptor_count(1).stage_flags(vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default().binding(9).descriptor_type(vk::DescriptorType::SAMPLER).stage_flags(vk::ShaderStageFlags::FRAGMENT).immutable_samplers(&emis_s),
        ];
        self.set_layout = unsafe { d.create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings), None) }.ctx("vkCreateDescriptorSetLayout")?;
        let layouts = [self.set_layout];
        self.pipeline_layout = unsafe { d.create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default().set_layouts(&layouts), None) }.ctx("vkCreatePipelineLayout")?;
        let sizes = [
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::SAMPLED_IMAGE).descriptor_count(24),
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::SAMPLER).descriptor_count(24),
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::STORAGE_BUFFER).descriptor_count(32),
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC).descriptor_count(8),
        ];
        self.pool = unsafe { d.create_descriptor_pool(&vk::DescriptorPoolCreateInfo::default().max_sets(8).pool_sizes(&sizes), None) }.ctx("vkCreateDescriptorPool")?;
        Ok(())
    }

    /// The tag of a free made now (see `retire_tag`).
    fn tag(&self) -> u64 {
        retire_tag(self.submitted, self.in_frame || self.recording)
    }

    fn stats(&self) -> TerrainStats {
        let mut s = self.stats;
        s.indirect_bytes = self.slots.iter().map(|r| r.ring.bytes()).sum();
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
        s.vertex_stride = self.stride();
        s.vertex_bytes = s.live_vertices * u64::from(s.vertex_stride);
        s.palette_bytes = u64::from(self.book.palette_live_words()) * 4;
        if let Some(o) = &self.occ {
            s.occ = o.stats;
        }
        s
    }

    fn retire(&mut self, r: Retired) {
        // (a buffer retired while the frame is being recorded is read by that frame too, the one after the `submitted` ones: it goes when
        // that frame is done, one later than a free made between two frames)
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
        let mut next_cull = match Buf::new(&self.dev, "terrain cull table", (want * CULL_ENTRY_BYTES) as u64, vk::BufferUsageFlags::STORAGE_BUFFER, MemoryLocation::CpuToGpu) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("[render-vk] terrain: the cull table cannot grow: {e}");
                next.destroy(&self.dev);
                return;
            }
        };
        if let (Some(old), Some(new)) = (self.cull_table.mapped(), next_cull.mapped()) {
            new[..old.len()].copy_from_slice(old);
            new[old.len()..].fill(0);
        }
        let old = std::mem::replace(&mut self.table, next);
        let old_cull = std::mem::replace(&mut self.cull_table, next_cull);
        self.table_entries = want;
        self.retire(Retired::Buf(old));
        self.retire(Retired::Buf(old_cull));
    }

    /// The compute culling's entry of the section in `slot` (36 words, `gpucull`).
    fn cull_entry_of(&self, slot: u32, region_slot: u32) -> Option<[u32; gpucull::ENTRY_WORDS]> {
        let rec = self.book.section(slot)?;
        let layers: [Option<LayerEntry>; LAYERS] = std::array::from_fn(|l| rec.places[l].map(|p| LayerEntry::of(&rec.shapes[l], p, region_slot)));
        let origin = [rec.key.0.wrapping_mul(16), rec.key.1.wrapping_mul(16), rec.key.2.wrapping_mul(16)];
        Some(gpucull::pack_entry(origin, rec.lod, [layers[0].as_ref(), layers[1].as_ref()]))
    }

    fn write_cull_entry(&mut self, slot: u32, region_slot: u32) {
        let Some(entry) = self.cull_entry_of(slot, region_slot) else { return };
        let bytes = gpucull::entry_bytes(&entry);
        let at = slot as usize * CULL_ENTRY_BYTES;
        if let Some(dst) = self.cull_table.mapped().and_then(|m| m.get_mut(at..at + CULL_ENTRY_BYTES)) {
            dst.copy_from_slice(&bytes);
        }
    }

    fn write_entry(&mut self, slot: u32, key: SectionKey, lod: u8, first_drawn: f32, facing: [u8; LAYERS], pal: [u32; LAYERS]) {
        let at = slot as usize * TABLE_ENTRY_SIZE;
        let origin = [key.0.wrapping_mul(16), key.1.wrapping_mul(16), key.2.wrapping_mul(16)];
        let mut e = [0u8; TABLE_ENTRY_SIZE];
        for (i, o) in origin.iter().enumerate() {
            e[i * 4..i * 4 + 4].copy_from_slice(&o.to_le_bytes());
        }
        e[12..16].copy_from_slice(&u32::from(lod).to_le_bytes());
        e[16..20].copy_from_slice(&first_drawn.to_le_bytes());
        e[20..24].copy_from_slice(&(u32::from(facing[0]) | u32::from(facing[1]) << 8).to_le_bytes());
        e[24..28].copy_from_slice(&pal[0].to_le_bytes());
        e[28..32].copy_from_slice(&pal[1].to_le_bytes());
        if let Some(m) = self.table.mapped() {
            if let Some(dst) = m.get_mut(at..at + TABLE_ENTRY_SIZE) {
                dst.copy_from_slice(&e);
            }
        }
    }

    fn upload_section(&mut self, key: SectionKey, lod: u8, layers: [Option<Arc<CompactLayer>>; LAYERS]) -> [u32; LAYERS] {
        let layers = layers.map(|l| l.filter(|l| !l.is_empty()));
        let tag = self.tag();
        // (what the section's earlier upload still had to copy is not wanted any more, and its slot may be given to another section: P8-4)
        if let Some(old) = self.book.slot_of(key) {
            self.pending.retain(|p| p.slot != old);
        }
        if layers.iter().all(Option::is_none) {
            if let Some(s) = self.book.slot_of(key) {
                self.book.remove(s, tag);
            }
            return [0; LAYERS];
        }
        let counts = layers.each_ref().map(|l| l.as_ref().map(|l| l.vertex_count()));
        let facing = layers.each_ref().map(|l| l.as_ref().map_or(0, |l| l.facing_mask));
        let shapes = layers.each_ref().map(|l| l.as_ref().map_or_else(LayerShape::default, |l| LayerShape::of(l)));
        if let Some(l) = layers[0].as_ref() {
            self.stats.total_opaque_quads += u64::from(l.quads);
            self.stats.total_solid_quads += u64::from(l.bucket_quads[vertex::SOLID_FIRST..].iter().sum::<u32>());
        }
        // (FADE-IN: a section that is already there keeps the time it was first made drawable, so a rebuild does not fade it again)
        let first_drawn = self.book.first_drawn_for(key, self.started.elapsed().as_secs_f32());
        let ins = self.book.insert(key, lod, counts, shapes, first_drawn, tag);
        self.ensure_table(self.book.slot_count());
        // the palette forms (SOD-5): the worker made them, or they are made here (a layer prepared before the form changed)
        let mut forms: [Option<(Arc<PaletteForm>, u32)>; LAYERS] = [None, None];
        let mut pal_base = [0u32; LAYERS];
        if self.palette {
            for (l, data) in layers.iter().enumerate() {
                let Some(data) = data else { continue };
                let form = data.palette.clone().unwrap_or_else(|| Arc::new(vertex::encode_palette(&data.bytes)));
                let place = self.book.set_palette(ins.slot, l, form.values.len() as u32, tag).expect("the section was just inserted");
                pal_base[l] = form.base_word(place.first);
                forms[l] = Some((form, place.first));
            }
        }
        self.write_entry(ins.slot, key, lod, first_drawn, facing, pal_base);
        self.write_cull_entry(ins.slot, ins.region_slot);
        let mut handles = [0; LAYERS];
        for (l, data) in layers.into_iter().enumerate() {
            if let Some(ck) = self.check.as_mut() {
                match data.as_ref() {
                    Some(d) => ck.data.insert((ins.slot, l), (d.clone(), forms[l].as_ref().map(|f| f.0.clone()))),
                    None => ck.data.remove(&(ins.slot, l)),
                };
            }
            let Some(data) = data else { continue };
            let place = self.book.section(ins.slot).and_then(|r| r.places[l]).expect("an inserted layer has a place");
            self.max_quads = self.max_quads.max(data.quads);
            self.pending.push(Pending { slot: ins.slot, layer: l, first: place.first, data, form: forms[l].take(), resort: false });
            handles[l] = ins.slot + 1;
        }
        handles
    }

    /// [`Terrain::resort_section_id`] of the section in `slot`: false when it is not `key`'s, or the layer does not fit its place.
    fn resort_layer(&mut self, slot: u32, key: SectionKey, l: usize, data: Arc<CompactLayer>) -> bool {
        if self.book.slot_of(key) != Some(slot) {
            return false;
        }
        let Some(rec) = self.book.section(slot) else { return false };
        let Some(place) = rec.places[l] else { return false };
        if data.vertex_count() != place.count {
            return false;
        }
        let form = if self.palette {
            let f = data.palette.clone().unwrap_or_else(|| Arc::new(vertex::encode_palette(&data.bytes)));
            match rec.pal[l] {
                Some(p) if p.count == f.values.len() as u32 => Some((f, p.first)),
                _ => return false,
            }
        } else {
            None
        };
        if let Some(ck) = self.check.as_mut() {
            ck.data.insert((slot, l), (data.clone(), form.as_ref().map(|f| f.0.clone())));
        }
        // (a first upload of the layer that has not been copied yet: this one replaces it and is not drawn before it is copied either)
        let fresh = self.pending.iter().any(|p| p.slot == slot && p.layer == l && !p.resort);
        self.pending.retain(|p| !(p.slot == slot && p.layer == l));
        self.pending.push(Pending { slot, layer: l, first: place.first, data, form, resort: !fresh });
        true
    }

    /// Switches the vertex form (see [`Terrain::set_vertex_palette`]): every section is removed (its ranges come back once the frames in flight are
    /// done), the uploads waiting are dropped and the client ids forget their handles, so a stale removal or draw does nothing.
    fn set_vertex_palette(&mut self, on: bool) {
        if self.palette == on {
            return;
        }
        self.palette = on;
        // (RENDER-AUDIT: every section is gone on purpose; the game meshes them again, so the ids it still lists are not reported for a while)
        self.audit_quiet_until = self.submitted + 240;
        let tag = self.tag();
        let slots: Vec<u32> = self.book.live_sections().map(|(s, _)| s).collect();
        for s in slots {
            self.book.remove(s, tag);
        }
        self.pending.clear();
        for h in self.ids.iter_mut() {
            *h = [0; LAYERS];
        }
        if let Some(ck) = self.check.as_mut() {
            ck.data.clear();
        }
    }

    fn remove_section(&mut self, key: SectionKey, handle: [u32; LAYERS]) {
        let Some(slot) = self.book.slot_of(key) else { return };
        if !handle.iter().any(|&h| h == slot + 1) {
            // (a handle of an earlier upload of this key: the section was replaced since)
            return;
        }
        let tag = self.tag();
        self.pending.retain(|p| p.slot != slot);
        self.book.remove(slot, tag);
    }

    fn set_atlas(&mut self, width: u32, height: u32, rgba: Vec<u8>) {
        self.set_atlas_mipped(width, height, rgba, pass::AtlasTiles::default(), Vec::new());
    }

    /// The bytes of mip level `level` of an atlas `extent` big: `(w >> level) x (h >> level)` RGBA texels (at least 1 x 1).
    fn mip_bytes(extent: (u32, u32), level: u32) -> u64 {
        u64::from((extent.0 >> level).max(1)) * u64::from((extent.1 >> level).max(1)) * 4
    }

    fn set_atlas_mipped(&mut self, width: u32, height: u32, rgba: Vec<u8>, tiles: pass::AtlasTiles, mips: Vec<Vec<u8>>) {
        assert!(tiles.big.len() <= pass::MAX_BIG_TILES, "{} sprites bigger than the tile, the shader has room for {}", tiles.big.len(), pass::MAX_BIG_TILES);
        assert_eq!(rgba.len() as u64, u64::from(width) * u64::from(height) * 4, "the atlas is RGBA");
        for (i, m) in mips.iter().enumerate() {
            assert_eq!(m.len() as u64, Self::mip_bytes((width, height), i as u32 + 1), "mip level {} of the atlas is RGBA, half the size of the one above", i + 1);
        }
        assert!(
            mips.len() < 32 && (width.min(height) >> mips.len()) >= 1,
            "{} mip levels are more than a {width} x {height} atlas has",
            mips.len()
        );
        let count = mips.len() as u32;
        if let Some(a) = self.atlas.as_mut() {
            if a.extent == (width, height) && a.mips == count {
                a.full = Some(rgba);
                a.full_mips = mips.into_iter().map(Some).collect();
                a.tiles = tiles;
                a.regions.clear();
                return;
            }
        }
        let target = match self.dev.create_target_mips(
            vk::Extent2D { width, height },
            ATLAS_FORMAT,
            vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST,
            vk::ImageAspectFlags::COLOR,
            "terrain atlas",
            count + 1,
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
        self.atlas_generation += 1;
        self.atlas = Some(AtlasState {
            target,
            extent: (width, height),
            full: Some(rgba),
            mips: count,
            tiles,
            full_mips: mips.into_iter().map(Some).collect(),
            regions: Vec::new(),
            ready: false,
            generation: self.atlas_generation,
        });
    }

    /// SHINE: the emissive mask, `levels[0]` the base (R8, `width x height`), then `(width >> k) x (height >> k)` for level `k` (at least 1 x 1 each).
    fn set_emissive_mask(&mut self, width: u32, height: u32, mut levels: Vec<Vec<u8>>) {
        assert!(!levels.is_empty() && levels.len() < 32, "a mask has a base level and at most 31 below");
        for (k, l) in levels.iter().enumerate() {
            assert_eq!(l.len() as u64, u64::from((width >> k).max(1)) * u64::from((height >> k).max(1)), "level {k} of the mask is R8, half the size of the one above");
        }
        let base = levels.remove(0);
        let count = levels.len() as u32;
        if let Some(a) = self.emis.as_mut() {
            if a.extent == (width, height) && a.mips == count {
                a.full = Some(base);
                a.full_mips = levels.into_iter().map(Some).collect();
                a.regions.clear();
                return;
            }
        }
        let target = match self.dev.create_target_mips(
            vk::Extent2D { width, height },
            MASK_FORMAT,
            vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST,
            vk::ImageAspectFlags::COLOR,
            "terrain emissive mask",
            count + 1,
        ) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("[render-vk] terrain: no emissive mask image: {e}");
                return;
            }
        };
        if let Some(old) = self.emis.take() {
            self.retire(Retired::Target(old.target));
        }
        self.emis_generation += 1;
        self.emis = Some(AtlasState {
            target,
            extent: (width, height),
            full: Some(base),
            mips: count,
            tiles: pass::AtlasTiles::default(),
            full_mips: levels.into_iter().map(Some).collect(),
            regions: Vec::new(),
            ready: false,
            generation: self.emis_generation,
        });
    }

    fn atlas_region(&mut self, x: u32, y: u32, w: u32, h: u32, rgba: Vec<u8>) {
        self.atlas_mip_region(0, x, y, w, h, rgba);
    }

    fn atlas_mip_region(&mut self, level: u32, x: u32, y: u32, w: u32, h: u32, rgba: Vec<u8>) {
        let Some(a) = self.atlas.as_mut() else { return };
        assert!(level <= a.mips, "level {level} of an atlas with {} mip levels", a.mips);
        assert_eq!(rgba.len() as u64, u64::from(w) * u64::from(h) * 4, "an atlas rectangle is RGBA");
        let level_w = (a.extent.0 >> level).max(1);
        let level_h = (a.extent.1 >> level).max(1);
        assert!(x + w <= level_w && y + h <= level_h, "the rectangle {x},{y} {w}x{h} is outside level {level} ({level_w}x{level_h}) of the {:?} atlas", a.extent);
        let whole = if level == 0 { a.full.as_mut() } else { a.full_mips[level as usize - 1].as_mut() };
        if let Some(full) = whole {
            // the whole level is still to be uploaded: fold the rectangle into it
            for row in 0..h as usize {
                let dst = ((y as usize + row) * level_w as usize + x as usize) * 4;
                let src = row * w as usize * 4;
                full[dst..dst + w as usize * 4].copy_from_slice(&rgba[src..src + w as usize * 4]);
            }
            return;
        }
        a.regions.push(AtlasRegion { level, x, y, w, h, rgba });
    }

    fn queue_pass(&mut self, params: PassParams, draws: &[u32]) {
        self.light_pixels = params.lightmap;
        self.scratch.list_for = None;
        if self.passes.len() >= MAX_PASSES {
            if !self.warned {
                eprintln!("[render-vk] terrain: more than {MAX_PASSES} passes in a frame; the rest are dropped");
                self.warned = true;
            }
            return;
        }
        // SOD-10: the opaque layer as a solid pass and a cut-out pass, solid first (the order of the section's draws that the split keeps, see `solid`)
        if params.layer == 0 && !params.depth_only {
            let usable = self.opts.solid_split && self.solid_usable(&params);
            if self.opts.solid_split && !usable {
                self.stats.total_solid_refused += 1;
            }
            if self.book.solid_quads() > 0 {
                // (sections with solid buckets are drawn in that order whatever the option says; the solid pass has no alpha test only when it is usable.
                // The list is copied for the second pass: a pass owns its draws)
                self.passes.push(QueuedPass { params: params.clone(), buckets: draw::SOLID_BUCKETS, solid: usable, draws: draws.to_vec(), shares_list: false, no_depth: false, cull: false, plan: None });
                if self.passes.len() < MAX_PASSES {
                    self.passes.push(QueuedPass { params, buckets: draw::CUTOUT_BUCKETS, solid: false, draws: draws.to_vec(), shares_list: true, no_depth: false, cull: false, plan: None });
                }
                return;
            }
            self.passes.push(QueuedPass { params, buckets: draw::ALL_BUCKETS, solid: false, draws: draws.to_vec(), shares_list: false, no_depth: false, cull: false, plan: None });
            return;
        }
        let no_depth = self.translucent_no_depth && params.layer == 1 && !params.depth_only;
        let cull = no_depth && self.translucent_cull;
        self.passes.push(QueuedPass { params, buckets: draw::CUTOUT_BUCKETS, solid: false, draws: draws.to_vec(), shares_list: false, no_depth, cull, plan: None });
    }

    /// Whether the fragment shader without `discard` gives the picture of the alpha-tested one for the solid quads in a pass over `params`. The meshing
    /// workers made sure of the quad (texels with alpha 255 at every mip level, vertex alpha 255); the rest is the pass': `texel alpha * vertex alpha *
    /// lightmap alpha = 1` must pass the test (`alpha_ref` below 1, the lightmap's alpha 255) and the atlas' mip levels must keep every tap inside the
    /// sprite (no mip levels, or the tile grid the shader clamps to).
    fn solid_usable(&self, params: &PassParams) -> bool {
        // (not `Less`: a reference that is NaN cannot be trusted either)
        if params.alpha_ref.partial_cmp(&1.0) != Some(std::cmp::Ordering::Less) || params.lightmap.iter().any(|px| px >> 24 != 0xFF) {
            return false;
        }
        self.atlas.as_ref().is_none_or(|a| a.mips == 0 || a.tiles.tile > 0)
    }

    // ---- the frame

    /// LIVE-GFX: the atlas sampler for the filter asked for. It is immutable in the descriptor set layout, so the layout, the pipeline layout, the
    /// pipelines (they were made with that layout) and the pool with the per-slot sets are made again, after the device is idle (the only
    /// frames that could use them are in flight, and the frame that begins has recorded nothing of the terrain yet).
    fn apply_filter(&mut self) -> Result<(), VkError> {
        let dev = self.dev.clone();
        let d = dev.raw();
        unsafe {
            let _ = d.device_wait_idle();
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
            d.destroy_sampler(self.atlas_sampler, None);
        }
        self.pool = vk::DescriptorPool::null();
        self.pipeline_layout = vk::PipelineLayout::null();
        self.set_layout = vk::DescriptorSetLayout::null();
        self.atlas_sampler = vk::Sampler::null();
        // (the sets went with the pool)
        for s in &mut self.slots {
            s.set = vk::DescriptorSet::null();
        }
        self.built_filter = self.filter;
        let (sampler, anisotropy) = make_atlas_sampler(&dev, self.filter)?;
        self.atlas_sampler = sampler;
        self.anisotropy = anisotropy;
        self.init_set_layouts()
    }

    fn begin_frame(&mut self, submitted: u64, frames_in_flight: usize) {
        if self.filter != self.built_filter {
            if let Err(e) = self.apply_filter() {
                eprintln!("[render-vk] terrain: the atlas filter cannot be changed: {e}");
            }
        }
        self.submitted = submitted;
        self.in_frame = true;
        self.frames_in_flight = frames_in_flight.max(1);
        let threshold = release_threshold(submitted, self.frames_in_flight);
        self.release_upto(threshold);
        self.stats.uploaded_bytes = 0;
        self.stats.direct_bytes = 0;
        self.gpu_record_us = 0;
        // (a frame that began but never ended, a minimised window: nothing of it was submitted)
        self.passes.clear();
        self.drawn = 0;
        self.transferred = false;
    }

    /// A frame was skipped (minimised window, no image) and all `submitted` frames are complete: no frame is in progress, and everything
    /// retired up to now is due. Without this the begin of a skipped frame leaves `in_frame` set and the threshold where it was, and the
    /// frees of a world that goes on changing pile up until the window is restored.
    fn idle_release(&mut self, submitted: u64) {
        self.submitted = submitted;
        self.in_frame = false;
        self.release_upto(submitted);
    }

    /// Frees the book ranges, section buffers and retired buffers whose tag is `threshold` or older.
    fn release_upto(&mut self, threshold: u64) {
        self.done_upto = self.done_upto.max(threshold);
        self.check_verify(Some(threshold));
        for region in self.book.release_upto(threshold) {
            for l in 0..LAYERS {
                if let Some(p) = self.phys.remove(&(region, l)) {
                    // (nothing read it any more: every earlier user is done, or it would still hold a section)
                    match (p.own, p.slab) {
                        (Some(mut buf), _) => buf.destroy(&self.dev),
                        (None, Some(slab)) => self.slabs.free_now(slab, p.base, p.capacity),
                        (None, None) => {}
                    }
                }
            }
        }
        for slab in self.slabs.release_upto(threshold) {
            if let Some(mut b) = self.slab_bufs.get_mut(slab).and_then(Option::take) {
                b.destroy(&self.dev);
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
    }

    fn end_frame(&mut self) {
        if self.log && self.submitted.is_multiple_of(100) {
            eprintln!("[terrain-log] frame {} passes {} {:?}", self.submitted, self.stats.passes, self.stats.frame);
            eprintln!("[terrain-log] audit_frame {} ns a frame, id loop {} ns a frame", self.audit_ns[0] / self.submitted.max(1), self.audit_ns[1] / self.submitted.max(1));
            if let Some(o) = &self.occ {
                eprintln!("[terrain-log] occlusion {:?} hidden {:.1} %", o.stats, o.stats.hidden_share() * 100.0);
            }
        }
        self.stats.total_draws += u64::from(self.stats.draws);
        let t = self.log.then(Instant::now);
        self.audit_frame();
        if let Some(t) = t {
            self.audit_ns[0] += t.elapsed().as_nanos() as u64;
        }
        self.ended_stats = self.stats();
        self.last_plans = self.passes.drain(..).map(|p| p.plan).collect();
        self.drawn = 0;
        self.transferred = false;
        self.submitted += 1;
        self.in_frame = false;
    }

    /// One pass inside the emulator's frame: the transfers once per frame, then the passes queued since the last call.
    fn record_pass_in_frame(&mut self, nf: &crate::emu::NativeFrame<'_>) -> Result<(), VkError> {
        if !self.transferred {
            // (RENDER-AUDIT: a failed upload (a buffer that cannot be made) must not blank the terrain: the uploads stay pending and the passes draw
            // what the arenas hold)
            self.xfer_serial = Some(nf.serial);
            if let Err(e) = self.record_transfers(nf.upload_cmd, nf.target.slot) {
                self.note_transfer_failure(&e);
            }
            self.xfer_serial = None;
            self.transferred = true;
        }
        let from = self.drawn;
        self.drawn = self.passes.len();
        // (the culling is compute work: it goes before the rendering scope, into the buffer that runs before the draws)
        self.cull_passes(nf.upload_cmd, nf.target.slot, from..self.passes.len(), Some(&nf.target));
        self.record_range(nf.cmd, &nf.target, from, Some(nf))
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
        // GFXFIX-3: the mask words follow the section table's size (the table only grows)
        let mask_bytes = (self.table_entries * 4) as u64;
        if res.dyn_mask.as_ref().is_none_or(|b| b.size < mask_bytes) {
            let mut next = Buf::new(&dev, "terrain dynamic light masks", mask_bytes, vk::BufferUsageFlags::STORAGE_BUFFER, MemoryLocation::CpuToGpu)?;
            if let Some(m) = next.mapped() {
                m.fill(0);
            }
            if let Some(old) = res.dyn_mask.replace(next) {
                self.retired.push_back((retire_tag(self.submitted, self.in_frame || self.recording), Retired::Buf(old)));
            }
        }
        let res = &mut self.slots[slot];
        if res.set == vk::DescriptorSet::null() {
            let layouts = [self.set_layout];
            let sets = unsafe { dev.raw().allocate_descriptor_sets(&vk::DescriptorSetAllocateInfo::default().descriptor_pool(self.pool).set_layouts(&layouts)) }.ctx("vkAllocateDescriptorSets")?;
            res.set = sets[0];
        }
        Ok(())
    }

    /// The physical arena of (region, layer), made or grown to the logical capacity. A growth copies the old contents (recorded in `cmd`).
    /// Returns whether the contents of an older buffer were copied into a new one (the copy is a transfer write the frame's uploads must wait for).
    fn ensure_phys(&mut self, cmd: vk::CommandBuffer, region: RegionKey, layer: usize) -> Result<bool, VkError> {
        let Some(r) = self.book.region(region) else { return Ok(false) };
        let want = r.arenas[layer].capacity();
        let stride = self.stride();
        let have = self.phys.get(&(region, layer)).filter(|p| p.stride == stride).map_or(0, |p| p.capacity);
        if have >= want {
            return Ok(false);
        }
        let usage = vk::BufferUsageFlags::VERTEX_BUFFER | vk::BufferUsageFlags::TRANSFER_DST | vk::BufferUsageFlags::TRANSFER_SRC;
        let fresh = if layer == SLAB_LAYER {
            let placed = self.slabs.alloc(stride, want);
            if let Some(cap) = placed.new_capacity {
                match Self::arena_buf(&self.dev, self.arena_loc, "terrain slab", u64::from(cap) * u64::from(stride), usage) {
                    Ok(b) => {
                        if self.slab_bufs.len() <= placed.slab {
                            self.slab_bufs.resize_with(placed.slab + 1, || None);
                        }
                        self.slab_bufs[placed.slab] = Some(b);
                    }
                    Err(e) => {
                        self.slabs.forget(placed.slab);
                        return Err(e);
                    }
                }
            }
            let buffer = self.slab_bufs.get(placed.slab).and_then(Option::as_ref).map_or(vk::Buffer::null(), |b| b.buffer);
            PhysArena { buffer, own: None, slab: Some(placed.slab), base: placed.base, capacity: want, stride, copy_frame: 0 }
        } else {
            let buf = Self::arena_buf(&self.dev, self.arena_loc, "terrain arena", u64::from(want) * u64::from(stride), usage)?;
            PhysArena { buffer: buf.buffer, own: Some(buf), slab: None, base: 0, capacity: want, stride, copy_frame: 0 }
        };
        let copy_frame = self.tag();
        let (new, new_base) = (fresh.buffer, fresh.base);
        let old = self.phys.insert((region, layer), fresh);
        let mut copied = false;
        let mut copy_bytes = 0u64;
        if let Some(old) = old {
            // (an arena of the other vertex form holds nothing that is alive: the sections were dropped when the form changed; frames in flight keep reading it)
            if old.stride == stride {
                // (in one slab the two ranges do not overlap: the old one is still allocated)
                let copy = vk::BufferCopy::default().src_offset(u64::from(old.base) * u64::from(stride)).dst_offset(u64::from(new_base) * u64::from(stride)).size(u64::from(old.capacity) * u64::from(stride));
                unsafe { self.dev.raw().cmd_copy_buffer(cmd, old.buffer, new, &[copy]) };
                copied = true;
                copy_bytes = copy.size;
                if let Some(p) = self.phys.get_mut(&(region, layer)) {
                    p.copy_frame = copy_frame;
                }
            }
            match (old.own, old.slab) {
                (Some(buf), _) => self.retire(Retired::Buf(buf)),
                (None, Some(slab)) => {
                    let tag = self.tag();
                    self.slabs.free_after(slab, old.base, old.capacity, tag);
                }
                (None, None) => {}
            }
        }
        // (P-1: a buffer made: the first of a region's layer or a growth with its copy)
        crate::emu::rt_stats::arena_grow(copy_bytes);
        Ok(copied)
    }

    /// The bytes a vertex takes in the arenas now.
    fn stride(&self) -> u32 {
        if self.palette {
            PALETTE_VERTEX_SIZE as u32
        } else {
            VERTEX_SIZE as u32
        }
    }

    /// The palette buffer made as big as the book's logical one (SOD-5); the old contents are copied. Returns whether they were (a transfer write the
    /// frame's uploads must wait for).
    fn ensure_palette(&mut self, cmd: vk::CommandBuffer) -> Result<bool, VkError> {
        let want = self.book.palette_capacity();
        if want <= self.pal_capacity {
            return Ok(false);
        }
        let buf = Self::arena_buf(
            &self.dev,
            self.arena_loc,
            "terrain palettes",
            u64::from(want) * 4,
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST | vk::BufferUsageFlags::TRANSFER_SRC,
        )?;
        self.pal_copy_frame = self.tag();
        let old = std::mem::replace(&mut self.pal, buf);
        let copy = vk::BufferCopy::default().size(u64::from(self.pal_capacity) * 4);
        unsafe { self.dev.raw().cmd_copy_buffer(cmd, old.buffer, self.pal.buffer, &[copy]) };
        self.pal_capacity = want;
        self.retire(Retired::Buf(old));
        Ok(true)
    }

    /// GP-6: an arena buffer in `loc`; when device-local host-visible memory cannot be had (the heap is full) the staged kind (`GpuOnly`).
    fn arena_buf(dev: &Device, loc: MemoryLocation, name: &str, size: u64, usage: vk::BufferUsageFlags) -> Result<Buf, VkError> {
        if matches!(loc, MemoryLocation::GpuOnly) {
            return Buf::new(dev, name, size, usage, loc);
        }
        Buf::new(dev, name, size, usage, loc).or_else(|_| Buf::new(dev, name, size, usage, MemoryLocation::GpuOnly))
    }

    /// GP-6: whether the buffer an arena is in (its own, or its slab's) is host-mapped.
    fn arena_host_mapped(&self, a: &PhysArena) -> bool {
        match a.slab {
            Some(slab) => self.slab_bufs.get(slab).and_then(Option::as_ref).is_some_and(Buf::is_host_mapped),
            None => a.own.as_ref().is_some_and(Buf::is_host_mapped),
        }
    }

    /// GP-6: which parts of an upload are written straight into the arena (vertex bytes, palette words) instead of staged and copied by the GPU.
    /// Only a buffer that is mapped, and not one that a growth copy of this frame or of a frame still in flight writes the old contents into (the copy would
    /// land over bytes written now). A layer re-sorted in its place is staged too: its range is the one the frames in flight draw from, and the GPU copy
    /// waits for their reads (see the barrier in `record_transfers_of`), a host write would not. Every other range is one the book handed out after the
    /// frames that read it were done (`release_upto`), so no frame in flight reads it.
    fn direct_flags(&self, p: &Pending) -> (bool, bool) {
        // (the path is off: a `GpuOnly` buffer can be mapped too, on a device with one memory type, but the staged path is the one that is asked for)
        if p.resort || !matches!(self.arena_loc, MemoryLocation::CpuToGpu) {
            return (false, false);
        }
        let vertices = self
            .book
            .section(p.slot)
            .and_then(|r| self.phys.get(&(r.region, p.layer)))
            .is_some_and(|a| self.arena_host_mapped(a) && a.copy_frame <= self.done_upto);
        let palette = p.form.is_some() && self.pal.is_host_mapped() && self.pal_copy_frame <= self.done_upto;
        (vertices, palette)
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
        self.recording = true;
        let r = self.record_transfers_inner(cmd, slot);
        self.recording = false;
        r
    }

    /// The WorldPass flow: the transfers, then the GPU culling of every pass queued so far (the passes are queued before the frame is submitted).
    fn record_transfers_and_cull(&mut self, cmd: vk::CommandBuffer, slot: usize) -> Result<(), VkError> {
        self.gpu_record_us = 0;
        if let Err(e) = self.record_transfers(cmd, slot) {
            self.note_transfer_failure(&e);
        }
        self.cull_passes(cmd, slot, 0..self.passes.len(), None);
        Ok(())
    }

    fn record_transfers_inner(&mut self, cmd: vk::CommandBuffer, slot: usize) -> Result<(), VkError> {
        self.ensure_slot(slot)?;
        // RENDER-AUDIT: the host-written tables reach the GPU (a no-op on coherent memory) and the frame slot's descriptors name the tables as they are
        // now (a table that grew since this slot's last frame was replaced; the old buffer goes when the frames in flight are done), whatever happens to
        // the uploads below. The cull table was never flushed: on a memory type that is not coherent the compute culling read entries that were not there.
        let dev = self.dev.clone();
        self.table.flush(&dev);
        self.cull_table.flush(&dev);
        self.write_descriptors(slot);
        self.fill_dyn_mask(slot);
        // what is still alive of the pending uploads
        let book = &self.book;
        self.pending.retain(|p| book.section(p.slot).and_then(|r| r.places[p.layer]).is_some_and(|pl| pl.first == p.first));
        let mut pending = std::mem::take(&mut self.pending);
        // RENDER-AUDIT: one frame stages at most UPLOAD_BUDGET bytes of sections (a burst after a teleport or a join could ask for more than a staging
        // buffer of a weak GPU can be, and every frame would then fail the same way); the rest stays pending, is not drawn (see `cull_pass`), and goes
        // in the next frames.
        let keep = audit::within_budget(pending.iter().map(|p| align16(p.vertex_bytes().len() as u64) + align16(p.palette_len() as u64)), UPLOAD_BUDGET);
        let rest = pending.split_off(keep);
        if !rest.is_empty() {
            self.audit.lock().unwrap_or_else(|e| e.into_inner()).summary.deferred_uploads += rest.len() as u64;
        }
        // (P-1: GPU timestamps round the transfer block, when the frame had uploads)
        let stamped = self.xfer_serial.filter(|_| !pending.is_empty() && crate::emu::gpass::enabled());
        if let Some(serial) = stamped {
            crate::emu::gpass::stamp(&self.dev, cmd, cmd, serial, crate::emu::gpass::Pass::Xfer, true);
        }
        let r = self.record_transfers_of(cmd, slot, &pending);
        if let Some(serial) = stamped {
            crate::emu::gpass::stamp(&self.dev, cmd, cmd, serial, crate::emu::gpass::Pass::Xfer, false);
        }
        if r.is_err() {
            // (P8-4: a buffer that could not be made must not lose the uploads of the frame: they are recorded again next frame, the sections' ranges
            // are reserved and would otherwise stay empty until the section is made again)
            pending.extend(rest);
            self.pending = pending;
        } else {
            self.pending = rest;
            self.check_snapshot(cmd);
        }
        r
    }

    /// RENDER-AUDIT: a frame's transfers failed. Counted, shown to the flight recorder and stderr (the first, then every 64th), and the frame goes on.
    fn note_transfer_failure(&mut self, e: &VkError) {
        self.transfer_failures += 1;
        let n = self.transfer_failures;
        let mut a = self.audit.lock().unwrap_or_else(|e| e.into_inner());
        a.summary.transfer_failures = n;
        if n == 1 || n.is_multiple_of(64) {
            let text = format!("transfers failed (#{n}, {} uploads pending, {} sections): {e}", self.pending.len(), self.book.section_count());
            eprintln!("[render-vk] terrain: {text}");
            a.line(text);
        }
    }

    /// RENDER-AUDIT: the game listed `listed` ids in a pass of `layer`; `faults` are the ones that draw nothing (raw client id, fault). A lost section
    /// is reported for a new mesh unless the sections were dropped on purpose a moment ago.
    fn audit_listed(&mut self, layer: usize, listed: u64, faults: &[(u32, audit::Fault)]) {
        let quiet = self.submitted < self.audit_quiet_until;
        let mut a = self.audit.lock().unwrap_or_else(|e| e.into_inner());
        a.summary.listed += listed;
        if faults.is_empty() {
            return;
        }
        a.summary.lost_listed += faults.len() as u64;
        if quiet {
            return;
        }
        for &(id, f) in faults {
            match self.id_keys.get(id as usize).copied().filter(|_| id != 0) {
                Some(key) => a.lose(key, f, Some(layer)),
                None => a.line(format!("listed id {id} (layer {layer}) has no section: {f}")),
            }
        }
    }

    /// RENDER-AUDIT, at the end of every frame: the pending uploads' age and, a step of the book scan (see [`audit::Mode`]: a tiny one every few frames
    /// in Light, a slice every frame in Full). Off: nothing.
    fn audit_frame(&mut self) {
        let mode = audit::mode();
        if mode == audit::Mode::Off {
            return;
        }
        let frame = self.submitted;
        let pending = self.pending.len();
        let mut stuck_line = None;
        if pending == 0 {
            self.pending_since = None;
        } else {
            let (since, reported) = self.pending_since.get_or_insert((frame, false));
            if frame.saturating_sub(*since) >= audit::STUCK_FRAMES && !*reported {
                *reported = true;
                stuck_line = Some(format!("{pending} uploads pending since frame {since} (now {frame}); {} transfer failures so far", self.transfer_failures));
            }
        }
        let since = self.pending_since.map_or(0, |(s, _)| s);
        {
            let mut a = self.audit.lock().unwrap_or_else(|e| e.into_inner());
            a.summary.pending = pending as u32;
            a.summary.pending_frames = if pending == 0 { 0 } else { frame.saturating_sub(since).min(u64::from(u32::MAX)) as u32 };
            if let Some(l) = stuck_line {
                a.summary.stuck += 1;
                a.line(l);
            }
        }
        if self.submitted < self.audit_quiet_until || !audit::step_due(mode, frame) {
            return;
        }
        // (Light: a few slots of the book every few frames; a step of 1/64 of the book in every frame cost the render thread 0.4 ms, so Full's slice is
        // the 1/64 only when the user asks for the whole check)
        let slots = u32::try_from(self.book.slot_count()).unwrap_or(u32::MAX);
        let (from, to, next) = audit::step_of(self.audit_cursor, slots, audit::step_slots(mode, slots));
        self.audit_cursor = next;
        let waiting: std::collections::HashSet<(u32, usize)> = if self.pending.is_empty() { Default::default() } else { self.pending.iter().map(|p| (p.slot, p.layer)).collect() };
        let phys = &self.phys;
        let stride = self.stride();
        let mut faults = audit::check_book_in(&self.book, from, to, |r, l| phys.get(&(r, l)).filter(|p| p.stride == stride).map(|p| p.capacity), |s, l| waiting.contains(&(s, l)));
        // the table entries: the origin and level of detail of each live section, and the cull entry the book would write (rewritten when it differs)
        let mut healed = 0u64;
        let mut fix: Vec<(u32, u32)> = Vec::new();
        let mut scanned = 0u32;
        for (slot, rec) in self.book.live_sections_in(from, to) {
            scanned += 1;
            let at = slot as usize * TABLE_ENTRY_SIZE;
            let entry_ok = self.table.mapped().and_then(|m| m.get(at..at + TABLE_ENTRY_SIZE)).is_some_and(|e| check::entry_matches(e, rec.key, rec.lod));
            if !entry_ok {
                faults.push((rec.key, audit::Fault::BadEntry));
            }
            if let (Some(want), Some(m)) = (self.cull_entry_of(slot, self.book.region_slot_of(slot)), self.cull_table.mapped()) {
                let at = slot as usize * CULL_ENTRY_BYTES;
                if m.get(at..at + CULL_ENTRY_BYTES).is_none_or(|have| have != gpucull::entry_bytes(&want)) {
                    fix.push((slot, self.book.region_slot_of(slot)));
                }
            }
        }
        for (slot, rs) in fix {
            self.write_cull_entry(slot, rs);
            healed += 1;
        }
        if healed > 0 {
            let dev = self.dev.clone();
            self.cull_table.flush(&dev);
        }
        self.audit_scanned += scanned;
        let mut a = self.audit.lock().unwrap_or_else(|e| e.into_inner());
        if next == 0 {
            // (a pass over the whole book is done)
            a.summary.scans += 1;
            a.summary.scanned = self.audit_scanned;
            self.audit_scanned = 0;
        }
        a.summary.book_faults += faults.len() as u64;
        a.summary.entries_healed += healed;
        if healed > 0 {
            a.line(format!("{healed} cull entries differed from the book and were rewritten (frame {frame})"));
        }
        for (key, f) in faults {
            a.lose(key, f, None);
        }
    }

    /// GFXFIX-3: the frame slot's mask words (binding 7): per section-table slot the bits of the lights whose sphere touches the section. Written whole when the
    /// frame has lights (the shader reads nothing otherwise), the sections found through the book from the at most 27 cells each light's sphere touches.
    fn fill_dyn_mask(&mut self, slot: usize) {
        self.stats.dyn_lights = 0;
        self.stats.dyn_bytes = 0;
        let Some(lights) = self.dyn_lights.clone() else { return };
        let dev = self.dev.clone();
        let Some(buf) = self.slots[slot].dyn_mask.as_mut() else { return };
        let Some(m) = buf.mapped() else { return };
        m.fill(0);
        let words = m.len() / 4;
        for i in 0..lights.len() {
            for key in lights.touched_sections(i) {
                let Some(s) = self.book.slot_of(key) else { continue };
                let at = s as usize * 4;
                if (s as usize) < words {
                    let w = u32::from_le_bytes([m[at], m[at + 1], m[at + 2], m[at + 3]]) | 1 << i;
                    m[at..at + 4].copy_from_slice(&w.to_le_bytes());
                }
            }
        }
        let bytes = m.len() as u64;
        buf.flush(&dev);
        self.stats.dyn_lights = lights.len() as u32;
        self.stats.dyn_bytes = bytes + (lights.len() as u64 + 1) * 16;
    }

    fn record_transfers_of(&mut self, cmd: vk::CommandBuffer, slot: usize, pending: &[Pending]) -> Result<(), VkError> {
        let dev = self.dev.clone();
        let d = dev.raw();

        // sizes
        let mut need: u64 = 0;
        let atlas_full = self
            .atlas
            .as_ref()
            .map_or(0, |a| a.full.iter().chain(a.full_mips.iter().flatten()).map(|f| align16(f.len() as u64)).sum());
        let atlas_regions: u64 = self.atlas.as_ref().map_or(0, |a| a.regions.iter().map(|r| align16(r.rgba.len() as u64)).sum());
        let atlas_full = atlas_full + self.emis.as_ref().map_or(0, |a| a.full.iter().chain(a.full_mips.iter().flatten()).map(|f| align16(f.len() as u64)).sum::<u64>());
        let light_dirty = self.light_uploaded != Some(self.light_pixels);
        let index_grow = self.max_quads > self.index_quads;
        let new_index_quads = if index_grow { self.max_quads.max(self.index_quads * 2).max(INITIAL_INDEX_QUADS) } else { self.index_quads };
        let index_bytes = if index_grow { u64::from(new_index_quads) * 24 } else { 0 };
        need += atlas_full + atlas_regions + if light_dirty { 1024 } else { 0 } + index_bytes;

        // arenas first: growth copies the old contents, so it comes before this frame's uploads
        let mut keys: Vec<(RegionKey, usize)> = pending.iter().filter_map(|p| self.book.section(p.slot).map(|r| (r.region, p.layer))).collect();
        keys.sort_unstable();
        keys.dedup();

        // a barrier for everything earlier frames wrote or read in the buffers this one writes
        let mem = vk::MemoryBarrier::default().src_access_mask(vk::AccessFlags::TRANSFER_WRITE).dst_access_mask(vk::AccessFlags::TRANSFER_READ | vk::AccessFlags::TRANSFER_WRITE);
        unsafe {
            d.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TRANSFER | vk::PipelineStageFlags::VERTEX_INPUT | vk::PipelineStageFlags::VERTEX_SHADER | vk::PipelineStageFlags::FRAGMENT_SHADER,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[mem],
                &[],
                &[],
            );
        }
        let mut grown = false;
        for (region, layer) in keys {
            grown |= self.ensure_phys(cmd, region, layer)?;
        }
        grown |= self.ensure_palette(cmd)?;
        if crate::emu::rt_stats::enabled() {
            // (P-1: the vertex memory the arenas hold, for the ARENA-PRESIZE memory check)
            crate::emu::rt_stats::arena_level(self.phys.values().map(|p| u64::from(p.capacity) * u64::from(p.stride)).sum::<u64>() / 1024);
        }
        if grown {
            // P8-4: the growth copy writes the whole old range of the new buffer, which the uploads below overwrite in part (a section made
            // in this frame can sit anywhere in the old capacity): without this barrier the two transfer writes are unordered, and on a GPU
            // that overlaps them the old (empty or stale) bytes can land over the new section: stretched triangles, missing faces
            let mem = vk::MemoryBarrier::default().src_access_mask(vk::AccessFlags::TRANSFER_WRITE).dst_access_mask(vk::AccessFlags::TRANSFER_WRITE);
            unsafe { d.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::TRANSFER, vk::PipelineStageFlags::TRANSFER, vk::DependencyFlags::empty(), &[mem], &[], &[]) };
        }

        // GP-6: the uploads written in place need no staging; the rest (and the atlas, the lightmap, the index buffer) are sized here, after the growth,
        // because a buffer grown in this frame is staged
        let direct: Vec<(bool, bool)> = pending.iter().map(|p| self.direct_flags(p)).collect();
        for (p, &(dv, dp)) in pending.iter().zip(&direct) {
            if !dv {
                need += align16(p.vertex_bytes().len() as u64);
            }
            if !dp {
                need += align16(p.palette_len() as u64);
            }
        }
        self.ensure_slot_staging(slot, need)?;
        let mut direct_bytes: u64 = 0;

        // fill the staging buffer and record the copies
        let staging_buffer = self.slots[slot].staging.as_ref().map_or(vk::Buffer::null(), |b| b.buffer);
        let pal_buffer = self.pal.buffer;
        let mut cursor: u64 = 0;
        let mut copies: HashMap<vk::Buffer, Vec<vk::BufferCopy>> = HashMap::new();
        let mut image_copies: Vec<(vk::Image, Vec<vk::BufferImageCopy>, bool, u32)> = Vec::new();
        {
            let Some(stage) = self.slots[slot].staging.as_mut() else { return Ok(()) };
            let mapped = stage.mapped().ok_or(VkError::Missing("a mapped staging buffer"))?;
            let stage_t0 = crate::emu::rt_stats::enabled().then(std::time::Instant::now);
            let stage_c0 = cursor;
            for (p, &(dv, dp)) in pending.iter().zip(&direct) {
                let Some(rec) = self.book.section(p.slot) else { continue };
                let Some(arena) = self.phys.get_mut(&(rec.region, p.layer)) else { continue };
                let bytes = p.vertex_bytes();
                let n = bytes.len() as u64;
                let dst = (u64::from(arena.base) + u64::from(p.first)) * u64::from(arena.stride);
                if dv {
                    // GP-6: written in place (sequentially, never read back: the memory may be write-combined); a slab arena is a range of the slab's buffer
                    let buf = match arena.slab {
                        Some(slab) => self.slab_bufs.get_mut(slab).and_then(Option::as_mut),
                        None => arena.own.as_mut(),
                    };
                    let m = buf.and_then(Buf::mapped).ok_or(VkError::Missing("a mapped terrain arena"))?;
                    m[dst as usize..(dst + n) as usize].copy_from_slice(bytes);
                    direct_bytes += n;
                } else {
                    mapped[cursor as usize..(cursor + n) as usize].copy_from_slice(bytes);
                    copies.entry(arena.buffer).or_default().push(vk::BufferCopy { src_offset: cursor, dst_offset: dst, size: n });
                    cursor += align16(n);
                }
                if let Some((form, first)) = &p.form {
                    let n = form.values.len() as u64 * 4;
                    if dp {
                        let m = self.pal.mapped().ok_or(VkError::Missing("a mapped palette buffer"))?;
                        let at = *first as usize * 4;
                        for (c, w) in m[at..at + n as usize].as_chunks_mut::<4>().0.iter_mut().zip(form.values.iter()) {
                            c.copy_from_slice(&w.to_le_bytes());
                        }
                        direct_bytes += n;
                    } else {
                        for (i, w) in form.values.iter().enumerate() {
                            mapped[cursor as usize + i * 4..cursor as usize + i * 4 + 4].copy_from_slice(&w.to_le_bytes());
                        }
                        copies.entry(pal_buffer).or_default().push(vk::BufferCopy { src_offset: cursor, dst_offset: u64::from(*first) * 4, size: n });
                        cursor += align16(n);
                    }
                }
            }
            if let Some(t0) = stage_t0 {
                crate::emu::rt_stats::stage(t0.elapsed().as_nanos() as u64, cursor - stage_c0 + direct_bytes);
            }
            if let Some(a) = self.atlas.as_mut() {
                stage_atlas(a, mapped, &mut cursor, &mut image_copies);
            }
            if let Some(a) = self.emis.as_mut() {
                stage_atlas(a, mapped, &mut cursor, &mut image_copies);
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
                    1,
                ));
                cursor += 1024;
                self.light_uploaded = Some(self.light_pixels);
                self.light_ready = true;
            }
            if index_grow {
                let idx = &mut mapped[cursor as usize..(cursor + index_bytes) as usize];
                for q in 0..new_index_quads as usize {
                    let b = (q * 4) as u32;
                    // (0 1 2) and (0 2 3), the diagonal and the vertex order GL / the emulator use: another order of the same triangle sets the
                    // attribute interpolation up with other roundings (VKDIFF)
                    for (i, v) in [b, b + 1, b + 2, b, b + 2, b + 3].into_iter().enumerate() {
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
        for (image, _, ready, levels) in &image_copies {
            let (old, src_access) = if *ready { (vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL, vk::AccessFlags::empty()) } else { (vk::ImageLayout::UNDEFINED, vk::AccessFlags::empty()) };
            to_dst.push(gpu::image_barrier(*image, old, vk::ImageLayout::TRANSFER_DST_OPTIMAL, src_access, vk::AccessFlags::TRANSFER_WRITE, *levels));
            to_read.push(gpu::image_barrier(*image, vk::ImageLayout::TRANSFER_DST_OPTIMAL, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL, vk::AccessFlags::TRANSFER_WRITE, vk::AccessFlags::SHADER_READ, *levels));
        }
        if !to_dst.is_empty() {
            unsafe {
                d.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::FRAGMENT_SHADER | vk::PipelineStageFlags::TOP_OF_PIPE, vk::PipelineStageFlags::TRANSFER, vk::DependencyFlags::empty(), &[], &[], &to_dst);
                for (image, regions, _, _) in &image_copies {
                    d.cmd_copy_buffer_to_image(cmd, staging_buffer, *image, vk::ImageLayout::TRANSFER_DST_OPTIMAL, regions);
                }
                d.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::TRANSFER, vk::PipelineStageFlags::FRAGMENT_SHADER, vk::DependencyFlags::empty(), &[], &[], &to_read);
            }
        }
        // the copies into the buffers must finish before the vertex and index fetches
        let mem = vk::MemoryBarrier::default()
            .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
            .dst_access_mask(vk::AccessFlags::VERTEX_ATTRIBUTE_READ | vk::AccessFlags::INDEX_READ | vk::AccessFlags::SHADER_READ);
        unsafe {
            d.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::VERTEX_INPUT | vk::PipelineStageFlags::VERTEX_SHADER,
                vk::DependencyFlags::empty(),
                &[mem],
                &[],
                &[],
            )
        };
        self.table.flush(&dev);
        self.stats.uploaded_bytes += staged + direct_bytes;
        self.stats.total_uploaded_bytes += staged + direct_bytes;
        self.stats.direct_bytes += direct_bytes;
        self.stats.total_direct_bytes += direct_bytes;
        self.write_descriptors(slot);
        Ok(())
    }

    // ---- the self-check (`check`)

    /// At the end of a frame's transfers (the pending uploads are all in the arenas now): the CPU-side checks, and the copies of the arenas that
    /// are read back once the frame is done.
    fn check_snapshot(&mut self, cmd: vk::CommandBuffer) {
        let Some(every) = self.check.as_ref().map(|c| c.every) else { return };
        if !(self.submitted + 1).is_multiple_of(every) {
            return;
        }
        let mut found: Vec<String> = Vec::new();
        let mut expect: Vec<check::Expect> = Vec::new();
        // the live ranges of each arena
        let mut ranges: HashMap<(RegionKey, usize), check::Ranges> = HashMap::new();
        let live: Vec<(u32, super::book::SectionRec)> = self.book.live_sections().map(|(s, r)| (s, r.clone())).collect();
        let mut entry = [0u8; TABLE_ENTRY_SIZE];
        for (slot, rec) in &live {
            let at = *slot as usize * TABLE_ENTRY_SIZE;
            match self.table.mapped().and_then(|m| m.get(at..at + TABLE_ENTRY_SIZE)) {
                Some(e) => entry.copy_from_slice(e),
                None => found.push(format!("{:?}: slot {slot} is outside the section table ({} entries)", rec.key, self.table_entries)),
            }
            if !check::entry_matches(&entry, rec.key, rec.lod) {
                found.push(format!("{:?}: the table entry of slot {slot} does not hold the section's origin / lod: {entry:?}", rec.key));
            }
            for (l, place) in rec.places.iter().enumerate() {
                let Some(p) = place else { continue };
                let region_cap = self.book.region(rec.region).map_or(0, |r| r.arenas[l].capacity());
                let phys_cap = self.phys.get(&(rec.region, l)).map_or(0, |a| a.capacity);
                if u64::from(p.first) + u64::from(p.count) > u64::from(region_cap.min(phys_cap)) {
                    found.push(format!("{:?} layer {l}: range {}+{} is outside its arena (logical {region_cap}, buffer {phys_cap})", rec.key, p.first, p.count));
                    continue;
                }
                ranges.entry((rec.region, l)).or_default().push((p.first, p.count, rec.key));
                let Some((data, form)) = self.check.as_ref().and_then(|c| c.data.get(&(*slot, l))).cloned() else { continue };
                let stride = self.phys.get(&(rec.region, l)).map_or(VERTEX_SIZE, |a| a.stride as usize);
                let uploaded = form.as_ref().map_or(&data.bytes, |f| &f.vertices);
                if data.vertex_count() != p.count || uploaded.len() != p.count as usize * stride {
                    found.push(format!("{:?} layer {l}: the range holds {} vertices but the mesh has {} ({} bytes of {stride})", rec.key, p.count, data.vertex_count(), uploaded.len()));
                    continue;
                }
                expect.push(check::Expect { key: rec.key, layer: l, region: rec.region, first: p.first, data, form, stride });
            }
        }
        for ((region, l), list) in ranges.iter_mut() {
            for (a, b) in check::overlapping(list) {
                found.push(format!("region {region:?} layer {l}: the ranges of {a:?} and {b:?} overlap"));
            }
        }
        if let Some(ck) = self.check.as_mut() {
            for f in found {
                ck.log.report(None, f);
            }
            // (what is gone from the table is gone from the meshes)
            let live_slots: std::collections::HashSet<u32> = live.iter().map(|(s, _)| *s).collect();
            ck.data.retain(|(s, _), _| live_slots.contains(s));
        }
        if expect.is_empty() {
            return;
        }
        // the arenas with something to compare, copied behind the uploads
        let mut arenas: Vec<(RegionKey, usize)> = expect.iter().map(|e| (e.region, e.layer)).collect();
        arenas.sort_unstable();
        arenas.dedup();
        let mut at: Vec<((RegionKey, usize), u64)> = Vec::new();
        let mut total = 0u64;
        for k in &arenas {
            if let Some(a) = self.phys.get(k) {
                at.push((*k, total));
                total += u64::from(a.capacity) * u64::from(a.stride);
            }
        }
        let buf = match Buf::new(&self.dev, "terrain check readback", total, vk::BufferUsageFlags::TRANSFER_DST, MemoryLocation::GpuToCpu) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("[terrain-check] no readback buffer for {total} bytes: {e}");
                return;
            }
        };
        let d = self.dev.raw();
        let mem = vk::MemoryBarrier::default().src_access_mask(vk::AccessFlags::TRANSFER_WRITE).dst_access_mask(vk::AccessFlags::TRANSFER_READ);
        unsafe { d.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::TRANSFER, vk::PipelineStageFlags::TRANSFER, vk::DependencyFlags::empty(), &[mem], &[], &[]) };
        for (k, off) in &at {
            if let Some(a) = self.phys.get(k) {
                let copy = vk::BufferCopy::default().src_offset(u64::from(a.base) * u64::from(a.stride)).dst_offset(*off).size(u64::from(a.capacity) * u64::from(a.stride));
                unsafe { d.cmd_copy_buffer(cmd, a.buffer, buf.buffer, &[copy]) };
            }
        }
        // the host reads it after the frame's fence
        let host = vk::MemoryBarrier::default().src_access_mask(vk::AccessFlags::TRANSFER_WRITE).dst_access_mask(vk::AccessFlags::HOST_READ);
        unsafe { d.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::TRANSFER, vk::PipelineStageFlags::HOST, vk::DependencyFlags::empty(), &[host], &[], &[]) };
        if let Some(ck) = self.check.as_mut() {
            ck.jobs.push_back(check::Job { frame: self.submitted + 1, buf, arenas: at, expect });
        }
    }

    /// Compares the arena copies of the frames that are done (`done`: the last complete frame; None: all of them, the device is idle).
    fn check_verify(&mut self, done: Option<u64>) {
        let dev = self.dev.clone();
        let Some(ck) = self.check.as_mut() else { return };
        while ck.jobs.front().is_some_and(|j| done.is_none_or(|d| j.frame <= d)) {
            let Some(mut job) = ck.jobs.pop_front() else { break };
            job.buf.invalidate(&dev);
            let starts: HashMap<(RegionKey, usize), u64> = job.arenas.iter().copied().collect();
            if let Some(bytes) = job.buf.mapped() {
                for e in &job.expect {
                    let Some(&start) = starts.get(&(e.region, e.layer)) else { continue };
                    let arena = &bytes[start as usize..];
                    let uploaded = e.form.as_ref().map_or(&e.data.bytes, |f| &f.vertices);
                    if let Some(v) = check::first_difference(arena, e.first, uploaded, e.stride) {
                        ck.log.report(
                            Some(job.frame),
                            format!("{:?} layer {} (region {:?}, range {}+{}): vertex {v} of the range differs from the mesh that was uploaded", e.key, e.layer, e.region, e.first, e.data.vertex_count()),
                        );
                    }
                }
            }
            job.buf.destroy(&dev);
        }
    }

    fn write_descriptors(&mut self, slot: usize) {
        let Some(atlas) = self.atlas.as_ref() else { return };
        let res = &self.slots[slot];
        let Some(uniforms) = res.uniforms.as_ref() else { return };
        let atlas_info = [vk::DescriptorImageInfo::default().image_view(atlas.target.view).image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let light_info = [vk::DescriptorImageInfo::default().image_view(self.lightmap.view).image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let table_info = [vk::DescriptorBufferInfo::default().buffer(self.table.buffer).range(vk::WHOLE_SIZE)];
        let uniform_info = [vk::DescriptorBufferInfo::default().buffer(uniforms.buffer).range(pass::UNIFORM_SIZE as u64)];
        let pal_info = [vk::DescriptorBufferInfo::default().buffer(self.pal.buffer).range(vk::WHOLE_SIZE)];
        let Some(mask) = res.dyn_mask.as_ref() else { return };
        let Some(emis) = self.emis.as_ref() else { return };
        let emis_info = [vk::DescriptorImageInfo::default().image_view(emis.target.view).image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let mask_info = [vk::DescriptorBufferInfo::default().buffer(mask.buffer).range(vk::WHOLE_SIZE)];
        let writes = [
            vk::WriteDescriptorSet::default().dst_set(res.set).dst_binding(0).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).image_info(&atlas_info),
            vk::WriteDescriptorSet::default().dst_set(res.set).dst_binding(2).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).image_info(&light_info),
            vk::WriteDescriptorSet::default().dst_set(res.set).dst_binding(4).descriptor_type(vk::DescriptorType::STORAGE_BUFFER).buffer_info(&table_info),
            vk::WriteDescriptorSet::default().dst_set(res.set).dst_binding(5).descriptor_type(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC).buffer_info(&uniform_info),
            vk::WriteDescriptorSet::default().dst_set(res.set).dst_binding(6).descriptor_type(vk::DescriptorType::STORAGE_BUFFER).buffer_info(&pal_info),
            vk::WriteDescriptorSet::default().dst_set(res.set).dst_binding(7).descriptor_type(vk::DescriptorType::STORAGE_BUFFER).buffer_info(&mask_info),
            vk::WriteDescriptorSet::default().dst_set(res.set).dst_binding(8).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).image_info(&emis_info),
        ];
        unsafe { self.dev.raw().update_descriptor_sets(&writes, &[]) };
    }

    /// GPUCOST2: whether the lean shader module draws the same picture as the full one: no chunk fade-in, no glow, no LOD seam ramp, no mip levels
    /// (`MC_CP3_OFF=lean` keeps the full module, the A/B switch of the measurements).
    fn lean_ok(&self) -> bool {
        self.lean
            && self.fade_seconds <= 0.0
            && self.glow == 0
            && self.hdr_gain == 0
            && self.seam_rect.is_none()
            && self.atlas.as_ref().is_none_or(|a| a.mips == 0)
    }

    /// The pipeline of a pass variant for `target`'s format and sample count; the opaque / cut-out variant of a multisampled world outputs
    /// alpha-to-coverage (F2).
    fn pipeline(&mut self, variant: u8, target: &PassTarget) -> Result<vk::Pipeline, VkError> {
        let format = target.color_format;
        // (the cut-out layer of a multisampled world tests the alpha per sample: entry point `fs_ms`)
        let a2c = variant == 0 && target.a2c;
        // (the palette vertex has its own vertex input and entry point: bit 7 of the variant)
        let palette = self.palette;
        // (the solid quads' pass has its own fragment entry point while a section fades: the dither's `discard` would cost the other its early-Z)
        let fade_solid = variant == VARIANT_SOLID && self.fade_seconds > 0.0;
        // (GPUCOST2: the lean module while none of the features that need the four extra varyings is on; the same picture, bit for bit)
        let lean = self.lean_ok() && !a2c;
        let key = (variant | if palette { 0x80 } else { 0 } | if fade_solid { 0x40 } else { 0 } | if lean { 0x20 } else { 0 }, format, target.samples.as_raw(), a2c);
        if let Some(p) = self.pipelines.get(&key) {
            return Ok(*p);
        }
        let module = if lean { self.shader_lean } else { self.shader };
        let stages = [
            vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::VERTEX).module(module).name(if palette { c"vs_pal" } else { c"vs_main" }),
            vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::FRAGMENT).module(module).name(match (fade_solid, variant == VARIANT_SOLID, a2c) {
                (true, _, _) => c"fs_solid_fade",
                (false, true, _) => c"fs_solid",
                (false, false, true) => c"fs_ms",
                (false, false, false) => c"fs_main",
            }),
        ];
        let bindings = gpu::vertex_bindings(palette);
        let attributes = if palette { gpu::palette_vertex_attributes() } else { gpu::vertex_attributes() };
        let vertex_input = vk::PipelineVertexInputStateCreateInfo::default().vertex_binding_descriptions(&bindings).vertex_attribute_descriptions(&attributes);
        let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default().topology(vk::PrimitiveTopology::TRIANGLE_LIST);
        let viewport = vk::PipelineViewportStateCreateInfo::default().viewport_count(1).scissor_count(1);
        // GL: counter-clockwise faces are the front; the pass culls the back faces (layer 0) or nothing (layer 1)
        let raster = vk::PipelineRasterizationStateCreateInfo::default()
            .polygon_mode(vk::PolygonMode::FILL)
            .cull_mode(if variant == 0 || variant == VARIANT_SOLID || variant == VARIANT_SORTED { vk::CullModeFlags::BACK } else { vk::CullModeFlags::NONE })
            .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
            .line_width(1.0);
        let multisample = vk::PipelineMultisampleStateCreateInfo::default().rasterization_samples(target.samples);
        // `glDepthFunc(GL_LEQUAL)` with reverse-Z: nearer is larger
        let depth = vk::PipelineDepthStencilStateCreateInfo::default().depth_test_enable(true).depth_write_enable(variant != VARIANT_NO_DEPTH && variant != VARIANT_SORTED).depth_compare_op(vk::CompareOp::GREATER_OR_EQUAL);
        let blend_att = [vk::PipelineColorBlendAttachmentState::default()
            .blend_enable(variant == 1 || variant == VARIANT_NO_DEPTH || variant == VARIANT_SORTED)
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
        let p = unsafe { self.dev.raw().create_graphics_pipelines(self.dev.pipeline_cache(), &info, None) }.map_err(|(_, e)| VkError::Vk("vkCreateGraphicsPipelines", e))?[0];
        self.pipelines.insert(key, p);
        Ok(p)
    }

    fn record_draws(&mut self, cmd: vk::CommandBuffer, target: &PassTarget) -> Result<(), VkError> {
        self.record_range(cmd, target, 0, None)
    }

    /// What the compute pass should write for a pass over `handles`, by the Rust reference (`gpucull::reference_section`): per region the commands in the
    /// order of the list. The tests compare it with what the device made.
    fn reference_commands(&self, params: &PassParams, buckets: std::ops::Range<usize>, handles: &[u32]) -> Vec<(RegionKey, Vec<DrawCmd>)> {
        let layer = params.layer;
        let frustum = Frustum::new(&params.proj, &params.model_view);
        let mut cull = CullPass::new(params, &frustum, self.opts.bucket_skip && layer == 0, handles.len() as u32, self.index_quads);
        if layer == 0 {
            cull = cull.with_buckets(buckets);
        }
        if !self.opts.cull {
            cull.planes = [[0.0, 0.0, 0.0, 1.0]; 6];
        }
        let mut out: std::collections::BTreeMap<RegionKey, Vec<DrawCmd>> = std::collections::BTreeMap::new();
        for &h in handles {
            let Some(slot) = h.checked_sub(1) else { continue };
            if self.book.layer_mask(slot) & (1 << layer) == 0 {
                continue;
            }
            let Some(rec) = self.book.section(slot) else { continue };
            let Some(region) = self.book.region(rec.region) else { continue };
            let Some(entry) = self.cull_entry_of(slot, region.slot) else { continue };
            if let Some((_, cmds)) = gpucull::reference_section(&cull, slot, &entry) {
                out.entry(rec.region).or_default().extend(cmds);
            }
        }
        out.into_iter().collect()
    }

    /// [`Terrain::reference_ordered`]: `reference_commands` without the grouping by region.
    fn reference_ordered(&self, params: &PassParams, handles: &[u32]) -> Vec<(RegionKey, DrawCmd)> {
        let layer = params.layer;
        let frustum = Frustum::new(&params.proj, &params.model_view);
        let mut cull = CullPass::new(params, &frustum, false, handles.len() as u32, self.index_quads);
        if !self.opts.cull {
            cull.planes = [[0.0, 0.0, 0.0, 1.0]; 6];
        }
        let mut out = Vec::new();
        for &h in handles {
            let Some(slot) = h.checked_sub(1) else { continue };
            if self.book.layer_mask(slot) & (1 << layer) == 0 {
                continue;
            }
            let Some(rec) = self.book.section(slot) else { continue };
            let Some(region) = self.book.region(rec.region) else { continue };
            let Some(entry) = self.cull_entry_of(slot, region.slot) else { continue };
            if let Some((_, cmds)) = gpucull::reference_section(&cull, slot, &entry) {
                // (the commands of the pass hold the vertex in the slab, not in the region's arena)
                let base = self.phys.get(&(rec.region, layer)).map_or(0, |a| a.base);
                out.extend(cmds.into_iter().map(|c| (rec.region, DrawCmd { vertex_offset: c.vertex_offset.wrapping_add(base as i32), ..c })));
            }
        }
        out
    }

    /// Whether this pass is made on the GPU by the unordered culling: the opaque layer and the depth-only pass, whose picture does not depend on the
    /// draw order.
    fn gpu_pass(&self, params: &PassParams) -> bool {
        self.opts.gpu_cull && !self.gpu_failed && self.dev.has_indirect_count() && (params.layer == 0 || params.depth_only)
    }

    /// Whether this pass is a translucent one (the blended colour pass or its depth-only twin) and made on the GPU in the game's order (SOD-7).
    /// Off: the blended pass is the CPU path's, the depth-only pass the unordered culling's. (Both depend on the order where two quads of different
    /// sections tie in depth: the later draw wins, so the depth-only pass is ordered too.)
    fn ordered_pass(&self, params: &PassParams) -> bool {
        self.opts.gpu_translucent && !self.gpu_failed && self.dev.has_indirect_count() && params.layer == 1
    }

    /// Records the compute culling of the passes `range` into `cmd` (outside the rendering scope) and keeps what their draws need.
    fn cull_passes(&mut self, cmd: vk::CommandBuffer, slot: usize, range: std::ops::Range<usize>, target: Option<&PassTarget>) {
        let started = Instant::now();
        self.last_slot = slot;
        for i in range {
            self.passes[i].plan = None;
            let ordered = self.ordered_pass(&self.passes[i].params);
            if !ordered && !self.gpu_pass(&self.passes[i].params) {
                continue;
            }
            match if ordered { self.cull_pass_ordered(cmd, slot, i) } else { self.cull_pass(cmd, slot, i, target) } {
                Ok(plan) => self.passes[i].plan = plan,
                Err(e) => {
                    eprintln!("[render-vk] terrain: the GPU culling failed, the CPU draws from now on: {e}");
                    self.gpu_failed = true;
                    self.publish_ghost_mask();
                }
            }
        }
        for b in std::mem::take(&mut self.occ_retire) {
            self.retire(Retired::Buf(b));
        }
        self.gpu_record_us = self.gpu_record_us.saturating_add(u32::try_from(started.elapsed().as_micros()).unwrap_or(u32::MAX));
    }

    /// Publishes which GPU paths are in use now (`Terrain::ghosts_needed`). Call after each change of `opts` or `gpu_failed`.
    fn publish_ghost_mask(&self) {
        let usable = !self.gpu_failed && self.dev.has_indirect_count();
        let m = (u8::from(self.opts.gpu_cull && usable) * GHOST_FREE_CULL) | (u8::from(self.opts.gpu_translucent && usable) * GHOST_FREE_ORDERED);
        self.ghost_mask.store(m, Ordering::Relaxed);
    }

    /// One pass' culling: the list, the regions' room, the compute pass, and the region draws that follow.
    fn cull_pass(&mut self, cmd: vk::CommandBuffer, slot: usize, i: usize, target: Option<&PassTarget>) -> Result<Option<PassPlan>, VkError> {
        if self.index_buf.is_none() {
            return Ok(None);
        }
        if self.gpu.is_none() {
            let mut g = GpuCull::new(&self.dev)?;
            g.set_readback(self.gpu_readback);
            self.gpu = Some(g);
        }
        let layer = self.passes[i].params.layer;
        // (RD80-CPU-3: the cut-out pass of the opaque layer has the solid pass' draws, layer and waiting uploads, so the list the solid pass made is still in
        // `scratch.list`; `MC_CP3_OFF=oplist` makes it again)
        let shared = i > 0 && self.passes[i].shares_list && self.scratch.list_for == Some(i - 1) && self.passes[i - 1].params.layer == layer && super::share_opaque_list();
        if !shared {
            // the game's list, to the table slots of the sections that have the layer and whose vertices are in the arena
            let waiting: std::collections::HashSet<(u32, usize)> = self.pending.iter().filter(|p| !p.resort).map(|p| (p.slot, p.layer)).collect();
            let list = &mut self.scratch.list;
            list.clear();
            let bit = 1u8 << layer;
            for &handle in &self.passes[i].draws {
                // (a ghost draws nothing; the GPU's regions are drawn in their slots' order, not the list's)
                if handle & GHOST != 0 {
                    continue;
                }
                let Some(s) = handle.checked_sub(1) else { continue };
                if self.book.layer_mask(s) & bit == 0 || (!waiting.is_empty() && waiting.contains(&(s, layer))) {
                    continue;
                }
                list.push(s);
            }
        }
        if shared {
            super::SHARED_LISTS.fetch_add(1, Ordering::Relaxed);
        }
        self.scratch.list_for = Some(i);
        let list = &mut self.scratch.list;
        if list.is_empty() {
            return Ok(Some(PassPlan::default()));
        }
        let params = &self.passes[i].params;
        let bucket_test = self.opts.bucket_skip && layer == 0;
        let buckets = self.passes[i].buckets.clone();
        let frustum = Frustum::new(&params.proj, &params.model_view);
        let mut cull = CullPass::new(params, &frustum, bucket_test, list.len() as u32, self.index_quads).with_buckets(buckets.clone());
        if !self.opts.cull {
            // (every plane lets everything through)
            cull.planes = [[0.0, 0.0, 0.0, 1.0]; 6];
        }
        // each region's segment of the commands: a section makes up to four (over the seven cut-out buckets; three over the solid ones) with the bucket test, else one
        let runs = if cull.eye.is_some() { gpucull::max_runs(&buckets) } else { 1 };
        let regions = self.book.region_slot_count();
        let room = &mut self.scratch.room;
        room.clear();
        room.extend((0..regions as u32).map(|rs| self.book.region_in_slot(rs).and_then(|k| self.book.region(k)).map_or(0, |r| r.layer_sections[layer] * runs)));
        let (infos, total) = gpucull::layout_regions(room);
        let gpu = self.gpu.as_mut().expect("the culling was made above");
        // The occlusion culling serves the opaque colour pass of the emulator's frame (where the rendering scope can be broken): the split, phase 1's compute pass
        // and the preparation of phase 2's are recorded here, the boxes, the resolve and phase 2's dispatch where the pass is drawn.
        let mut phase1 = None;
        let mut occ_plan = None;
        let want_occ = target.is_some() && layer == 0 && !params.depth_only && !self.passes[i].solid && self.occ_mode != OcclusionMode::Off && !self.occ_failed && self.dev.has_fragment_stores();
        'occ: {
            if !want_occ {
                break 'occ;
            }
            if self.occ.is_none() {
                match Occlusion::new(&self.dev) {
                    Ok(o) => self.occ = Some(o),
                    Err(e) => {
                        eprintln!("[render-vk] terrain: the occlusion culling could not be made, it stays off: {e}");
                        self.occ_failed = true;
                        break 'occ;
                    }
                }
            }
            let (Some(occ), Some(t)) = (self.occ.as_mut(), target) else { break 'occ };
            let Some(retest) = occ.decide(self.submitted, self.occ_mode, list.len()) else { break 'occ };
            let clip = occlude::clip_of(params);
            let began = occ.begin_pass(&self.dev, cmd, slot, i, t, self.cull_table.buffer, &cull, &clip, list, retest, self.table_entries);
            let (o, old_seen) = match began {
                Ok(x) => x,
                Err(e) => {
                    eprintln!("[render-vk] terrain: the occlusion culling failed, it stays off: {e}");
                    self.occ_failed = true;
                    break 'occ;
                }
            };
            self.occ_retire.extend(old_seen);
            let prepared = gpu
                .prepare(&self.dev, slot, i, self.cull_table.buffer, &cull, ListSrc::Gpu { buffer: o.list_a, cap: o.cap }, &infos, total)
                .and_then(|p1| gpu.prepare(&self.dev, slot, gpucull::MAX_PASSES + i, self.cull_table.buffer, &cull, ListSrc::Gpu { buffer: o.list_c, cap: o.cap }, &infos, total).map(|p2| (p1, p2)));
            match prepared {
                Ok((p1, p2)) => {
                    gpu.dispatch(&self.dev, cmd, &p1);
                    phase1 = Some(p1);
                    occ_plan = Some(occlude::OccPlan { pass: o, phase2: p2 });
                }
                Err(e) => {
                    eprintln!("[render-vk] terrain: the occlusion culling failed, it stays off: {e}");
                    self.occ_failed = true;
                }
            }
        }
        let (cmds, counts) = match phase1 {
            Some(p) => (p.cmds, p.counts),
            None => gpu.record(&self.dev, cmd, slot, i, self.cull_table.buffer, &cull, list, &infos, total)?,
        };
        // the draws: every region that has room for commands and whose box the frustum does not rule out (a section's vertices stay within 32 blocks of its origin)
        let cam = params.cam;
        let keys = (0..regions as u32).map(|rs| self.book.region_in_slot(rs)).collect();
        let mut plan = PassPlan { cmds, counts, regions: Vec::new(), listed: list.len() as u32, regions_out: 0, infos: infos.clone(), keys, ordered: false, made_by: i, occ: occ_plan };
        let mut near: Vec<f64> = Vec::new();
        for (rs, info) in infos.iter().enumerate() {
            if info.cap == 0 {
                continue;
            }
            let Some(key) = self.book.region_in_slot(rs as u32) else { continue };
            let Some(arena) = self.phys.get(&(key, layer)) else { continue };
            if self.opts.cull {
                let (wy0, wy1) = super::book::world_y();
                let lo = [f64::from(key.0 * 128) - cam.0 - 33.0, f64::from(wy0) - cam.1 - 33.0, f64::from(key.1 * 128) - cam.2 - 33.0];
                let hi = [lo[0] + 128.0 + 66.0, lo[1] + f64::from(wy1 - wy0) + 66.0, lo[2] + 128.0 + 66.0];
                if frustum.classify(lo, hi) == Class::Out {
                    plan.regions_out += 1;
                    continue;
                }
            }
            plan.regions.push(RegionDraw { arena: arena.buffer, arena_offset: u64::from(arena.base) * u64::from(arena.stride), cmd_offset: u64::from(info.base) * draw::CMD_SIZE as u64, count_offset: rs as u64 * 4, cap: info.cap, region_slot: rs as u32 });
            near.push(region_distance_sq(key, cam));
        }
        // SOD-15: the opaque layer nearest region first (the depth test then rejects the hidden fragments early); the slot breaks ties
        if self.opts.front_to_back && layer == 0 {
            sort_front_to_back(&mut plan.regions, &near);
        }
        Ok(Some(plan))
    }

    /// The ordered translucent pass' culling (SOD-7): the game's list cut into runs of one region (each with its arena), and the three compute
    /// dispatches that make the commands in the list's order. The CPU decides what it can know without the GPU: the section is listed, has the layer,
    /// its vertices are in the arena, its region has an arena and is not wholly outside the frustum (its sections would all be culled). The draws
    /// are one `vkCmdDrawIndexedIndirectCount` per run.
    fn cull_pass_ordered(&mut self, cmd: vk::CommandBuffer, slot: usize, i: usize) -> Result<Option<PassPlan>, VkError> {
        if self.index_buf.is_none() {
            return Ok(None);
        }
        // the depth-only pass and the blended pass of the game's flow list the same sections for the same camera: the second one draws what the first made
        if let Some(plan) = self.shared_ordered_plan(i) {
            return Ok(Some(plan));
        }
        if self.order.is_none() {
            let mut g = GpuOrder::new(&self.dev)?;
            g.set_readback(self.gpu_readback);
            self.order = Some(g);
        }
        let layer = self.passes[i].params.layer;
        let params = &self.passes[i].params;
        let frustum = Frustum::new(&params.proj, &params.model_view);
        let cam = params.cam;
        let waiting: std::collections::HashSet<(u32, usize)> = self.pending.iter().filter(|p| !p.resort).map(|p| (p.slot, p.layer)).collect();
        let regions = self.book.region_slot_count();
        let (state, arenas, bases) = (&mut self.scratch.region_state, &mut self.scratch.region_arena, &mut self.scratch.region_base);
        state.clear();
        state.resize(regions, 0);
        arenas.clear();
        arenas.resize(regions, vk::Buffer::null());
        bases.clear();
        bases.resize(regions, 0);
        let list = &mut self.scratch.ordered;
        list.clear();
        let bit = 1u8 << layer;
        let mut regions_out = 0u32;
        // (the region of the open run and whether its entries are listed; the box of the open run's vertices, camera-relative)
        let mut open: Option<(u32, bool)> = None;
        let mut run_box = EMPTY_BOX;
        // (the entries before the open run)
        let mut run_start = 0usize;
        for &handle in &self.passes[i].draws {
            if handle & GHOST != 0 {
                continue;
            }
            let Some(s) = handle.checked_sub(1) else { continue };
            if self.book.layer_mask(s) & bit == 0 || (!waiting.is_empty() && waiting.contains(&(s, layer))) {
                continue;
            }
            let rs = self.book.region_slot_of(s);
            let at = rs as usize;
            match open {
                Some((r, listed)) if r == rs => {
                    if !listed {
                        continue;
                    }
                }
                _ => {
                    if at >= regions {
                        continue;
                    }
                    if state[at] == 0 {
                        state[at] = 2;
                        if let Some(key) = self.book.region_in_slot(rs) {
                            if let Some(arena) = self.phys.get(&(key, layer)) {
                                // the region's box: a section's vertices stay within 32 blocks of its origin
                                let (wy0, wy1) = super::book::world_y();
                                let lo = [f64::from(key.0 * 128) - cam.0 - 33.0, f64::from(wy0) - cam.1 - 33.0, f64::from(key.1 * 128) - cam.2 - 33.0];
                                let hi = [lo[0] + 128.0 + 66.0, lo[1] + f64::from(wy1 - wy0) + 66.0, lo[2] + 128.0 + 66.0];
                                if self.opts.cull && frustum.classify(lo, hi) == Class::Out {
                                    regions_out += 1;
                                } else {
                                    state[at] = 1;
                                    arenas[at] = arena.buffer;
                                    bases[at] = arena.base;
                                }
                            }
                        }
                    }
                    let listed = state[at] == 1;
                    // (the run that ends here: a box wholly outside the frustum holds only sections the shader would cull, so the run is left out)
                    regions_out += u32::from(close_run(list, run_start, &run_box, &frustum, self.opts.cull));
                    run_box = EMPTY_BOX;
                    run_start = list.len();
                    open = Some((rs, listed));
                    if !listed {
                        continue;
                    }
                    // (a run goes on in the segment before it when that is in the same vertex buffer: the arenas of the translucent layer are ranges of
                    // a few slabs, so a segment takes the sections of many regions. What lay between and was left out changes no order, and the CPU
                    // path joins such runs too)
                    if !list.open_takes(arenas[at]) {
                        list.open(rs, arenas[at]);
                    }
                }
            }
            let key = self.book.key_of(s);
            let bounds = self.book.bounds_of(s, layer);
            for a in 0..3 {
                let o = f64::from([key.0, key.1, key.2][a].wrapping_mul(16)) - [cam.0, cam.1, cam.2][a];
                run_box.0[a] = run_box.0[a].min(o + f64::from(bounds[a]) / 1024.0 - super::octree::SECTION_SLACK);
                run_box.1[a] = run_box.1[a].max(o + f64::from(bounds[3 + a]) / 1024.0 + super::octree::SECTION_SLACK);
            }
            list.push(s, bases[at]);
        }
        regions_out += u32::from(close_run(list, run_start, &run_box, &frustum, self.opts.cull));
        if list.is_empty() {
            return Ok(Some(PassPlan { regions_out, ..PassPlan::default() }));
        }
        let mut cull = CullPass::new(&self.passes[i].params, &frustum, false, list.len() as u32, self.index_quads);
        if !self.opts.cull {
            cull.planes = [[0.0, 0.0, 0.0, 1.0]; 6];
        }
        let order = self.order.as_mut().expect("the ordered pass was made above");
        let bufs = order.record(&self.dev, cmd, slot, i, self.cull_table.buffer, &cull, list)?;
        let keys = (0..regions as u32).map(|rs| self.book.region_in_slot(rs)).collect();
        let draws = list
            .segments
            .iter()
            .map(|g| RegionDraw { arena: g.arena, arena_offset: 0, cmd_offset: u64::from(g.first) * draw::CMD_SIZE as u64, count_offset: u64::from(g.first) * 4, cap: g.len, region_slot: g.region_slot })
            .collect();
        Ok(Some(PassPlan { cmds: bufs.cmds, counts: bufs.counts, regions: draws, listed: list.len() as u32, regions_out, infos: Vec::new(), keys, ordered: true, made_by: i, occ: None }))
    }

    /// The plan of an earlier ordered pass of the frame that listed the same sections for the same camera (the game's depth-only and blended
    /// translucent passes do), else None.
    fn shared_ordered_plan(&self, i: usize) -> Option<PassPlan> {
        let me = &self.passes[i];
        (0..i).rev().find_map(|j| {
            let other = &self.passes[j];
            let plan = other.plan.as_ref().filter(|p| p.ordered)?;
            let (a, b) = (&other.params, &me.params);
            (a.layer == b.layer && a.cam == b.cam && a.proj == b.proj && a.model_view == b.model_view && other.draws == me.draws).then(|| plan.clone())
        })
    }

    /// Draws the queued passes from index `from` on.
    fn record_range(&mut self, cmd: vk::CommandBuffer, target: &PassTarget, from: usize, scope: Option<&crate::emu::NativeFrame<'_>>) -> Result<(), VkError> {
        if self.passes.len() <= from {
            return Ok(());
        }
        let ready = self.atlas.as_ref().is_some_and(|a| a.ready) && self.emis.as_ref().is_some_and(|a| a.ready) && self.light_ready;
        if !ready {
            return Ok(());
        }
        let started = Instant::now();
        self.ensure_slot(target.slot)?;
        let dev = self.dev.clone();
        let d = dev.raw();
        // the uniform blocks
        {
            let Some(u) = self.slots[target.slot].uniforms.as_mut() else { return Ok(()) };
            let mapped = u.mapped().ok_or(VkError::Missing("a mapped uniform buffer"))?;
            // the atlas' mip lanes (F5): the tile edge and the levels the image has (0 = a plain atlas: the shader reads level 0 as before)
            let no_tiles = pass::AtlasTiles::default();
            let clock = self.fade_hold.map_or_else(|| self.started.elapsed().as_secs_f32(), pass::hold_clock);
            let emis_levels = self.emis.as_ref().map_or(1, |a| a.mips + 1);
            let (mip_tiles, mip_levels) = self.atlas.as_ref().filter(|a| a.mips > 0).map_or((&no_tiles, 0), |a| (&a.tiles, a.mips + 1));
            for (i, p) in self.passes.iter().enumerate().skip(from) {
                let at = i * UNIFORM_STRIDE as usize;
                let mut block = pass::uniform_bytes_for(&p.params, self.watertight);
                pass::set_mip_lanes(&mut block, mip_tiles, mip_levels, if mip_levels > 0 { self.anisotropy } else { 1.0 });
                if self.palette {
                    pass::set_layer_lane(&mut block, p.params.layer);
                }
                if let Some(l) = self.dyn_lights.as_deref() {
                    pass::set_dyn_lights(&mut block, l, p.params.cam);
                }
                pass::set_glow_lanes(&mut block, self.glow, emis_levels);
                pass::set_hdr_lanes(&mut block, self.hdr_gain, emis_levels);
                pass::set_seam_lane(&mut block, self.seam_rect);
                pass::set_atmos_lane(&mut block);
                if self.seam_rect.is_some() && variant(p.params.layer, p.params.depth_only, p.solid) == 1 {
                    pass::set_water_seam(&mut block);
                }
                pass::set_fade_lanes(&mut block, self.fade_seconds, clock, variant(p.params.layer, p.params.depth_only, p.solid) == 1);
                if target.a2c && variant(p.params.layer, p.params.depth_only, p.solid) == 0 {
                    pass::set_a2c(&mut block, target.samples.as_raw() as u8);
                }
                mapped[at..at + pass::UNIFORM_SIZE].copy_from_slice(&block);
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
        // sections whose vertices are not in the arena yet (uploaded after this frame's transfers): they are drawn next frame
        let waiting: std::collections::HashSet<(u32, usize)> = self.pending.iter().filter(|p| !p.resort).map(|p| (p.slot, p.layer)).collect();
        let slot = target.slot;
        let tag = self.submitted;
        self.slots[slot].ring.begin(&dev, tag);
        let indirect = self.opts.indirect && dev.has_indirect_draws();
        // (with the GPU culling on, the passes made on the CPU draw with `vkCmdDrawIndexedIndirectCount` too: see `emit`)
        let counted = indirect && (self.opts.gpu_cull || self.opts.gpu_translucent) && !self.gpu_failed && dev.has_indirect_count();
        let mut total = DrawStats::default();
        for i in from..self.passes.len() {
            let (layer, depth_only) = (self.passes[i].params.layer, self.passes[i].params.depth_only);
            let solid = self.passes[i].solid;
            let v = variant(layer, depth_only, solid);
            let v = match (v, self.passes[i].no_depth, self.passes[i].cull) {
                (1, true, true) => VARIANT_SORTED,
                (1, true, false) => VARIANT_NO_DEPTH,
                _ => v,
            };
            let pipeline = self.pipeline(v, target)?;
            unsafe {
                d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, pipeline);
                d.cmd_set_viewport(cmd, 0, &[viewport]);
                d.cmd_set_scissor(cmd, 0, &[scissor]);
                d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, self.pipeline_layout, 0, &[set], &[(i as u64 * UNIFORM_STRIDE) as u32]);
                d.cmd_bind_index_buffer(cmd, index_buffer, 0, vk::IndexType::UINT32);
            }
            if let Some(plan) = self.passes[i].plan.take() {
                let mut r = draw_pass_gpu(&dev, cmd, &plan);
                // The occlusion culling's phase 2: the candidates' boxes against the depth phase 1 left, then (the scope broken for the compute pass that reads
                // what the boxes wrote) the visible candidates, then on a retest frame the seen sections' boxes against the final depth.
                if let (Some(o), Some(nf), Some(occ), Some(gpu)) = (plan.occ.as_ref(), scope, self.occ.as_ref(), self.gpu.as_ref()) {
                    occ.draw_boxes(&dev, cmd, &o.pass, false, viewport, scissor);
                    nf.end_scope();
                    occ.resolve(&dev, cmd, &o.pass);
                    gpu.dispatch(&dev, cmd, &o.phase2);
                    nf.resume_scope();
                    unsafe {
                        d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, pipeline);
                        d.cmd_set_viewport(cmd, 0, &[viewport]);
                        d.cmd_set_scissor(cmd, 0, &[scissor]);
                        d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, self.pipeline_layout, 0, &[set], &[(i as u64 * UNIFORM_STRIDE) as u32]);
                        d.cmd_bind_index_buffer(cmd, index_buffer, 0, vk::IndexType::UINT32);
                    }
                    let second = PassPlan { cmds: o.phase2.cmds, counts: o.phase2.counts, occ: None, ..plan.clone() };
                    let r2 = draw_pass_gpu(&dev, cmd, &second);
                    r.calls += r2.calls;
                    r.gpu_regions += r2.gpu_regions;
                    if o.pass.retest {
                        occ.draw_boxes(&dev, cmd, &o.pass, true, viewport, scissor);
                    }
                }
                self.passes[i].plan = Some(plan);
                tag_calls(&mut r, layer, depth_only);
                if layer == 1 && !depth_only {
                    self.stats.total_translucent_sections += u64::from(r.listed);
                    self.stats.total_ordered_sections += u64::from(r.listed);
                }
                if solid {
                    self.stats.total_solid_passes += 1;
                }
                if layer == 0 {
                    self.stats.total_opaque_regions += u64::from(r.gpu_regions);
                    if self.opts.front_to_back {
                        self.stats.total_sorted_regions += u64::from(r.gpu_regions);
                    }
                }
                total.add(&r);
                continue;
            }
            // (the handles leave the pass while it is drawn: the draw borrows the rest of the renderer)
            let draws = std::mem::take(&mut self.passes[i].draws);
            let env = PassEnv { dev: &dev, cmd, book: &self.book, phys: &self.phys, waiting: &waiting, index_quads: self.index_quads, opts: self.opts, indirect, counted };
            if solid {
                self.stats.total_solid_passes += 1;
            }
            let r = draw_pass(&env, &self.passes[i].params, self.passes[i].buckets.clone(), &draws, &mut self.slots[slot].ring, &mut self.scratch);
            self.passes[i].draws = draws;
            let mut r = r?;
            tag_calls(&mut r, layer, depth_only);
            if layer == 1 && !depth_only {
                self.stats.total_translucent_sections += u64::from(r.listed);
            }
            if layer == 0 && self.opts.group {
                self.stats.total_opaque_regions += u64::from(r.regions);
                if self.opts.front_to_back {
                    self.stats.total_sorted_regions += u64::from(r.regions);
                }
            }
            total.add(&r);
        }
        self.slots[slot].ring.flush(&dev);
        total.record_us = u32::try_from(started.elapsed().as_micros()).unwrap_or(u32::MAX).saturating_add(self.gpu_record_us);
        self.gpu_record_us = 0;
        // (a frame read back mid-frame records twice: the figures are the last recording's; in the emulator's frame the passes add up)
        if from == 0 {
            self.stats.frame = total;
        } else {
            self.stats.frame.add(&total);
        }
        self.stats.passes = self.passes.len() as u32;
        self.stats.draws = self.stats.frame.calls;
        Ok(())
    }
}

/// CLI-CPU-SMALL: files the draw calls of one pass under its kind (`DrawStats::opaque_calls`, `translucent_calls`, `translucent_depth_calls`).
fn tag_calls(r: &mut DrawStats, layer: usize, depth_only: bool) {
    match (layer, depth_only) {
        (0, _) => r.opaque_calls = r.calls,
        (_, false) => r.translucent_calls = r.calls,
        (_, true) => r.translucent_depth_calls = r.calls,
    }
}

/// What drawing a pass reads.
struct PassEnv<'a> {
    dev: &'a Device,
    cmd: vk::CommandBuffer,
    book: &'a Book,
    phys: &'a HashMap<(RegionKey, usize), PhysArena>,
    waiting: &'a std::collections::HashSet<(u32, usize)>,
    index_quads: u32,
    opts: DrawOptions,
    /// The commands go through the ring and `vkCmdDrawIndexedIndirect`.
    indirect: bool,
    /// ... as `vkCmdDrawIndexedIndirectCount` (the GPU culling is on, so the frame's other draws are of that kind too).
    counted: bool,
}

/// Binds `buffer` (when it is not bound) and draws `cmds`: indirect calls from the ring, or one draw per command.
fn emit(env: &PassEnv<'_>, ring: &mut Ring, buffer: vk::Buffer, cmds: &[DrawCmd], bound: &mut vk::Buffer, st: &mut DrawStats) -> Result<(), VkError> {
    if cmds.is_empty() {
        return Ok(());
    }
    let d = env.dev.raw();
    if *bound != buffer {
        *bound = buffer;
        unsafe { d.cmd_bind_vertex_buffers(env.cmd, 0, &[buffer], &[0]) };
    }
    if env.counted {
        // One kind of indirect draw in a frame. On Mesa's lavapipe a plain indirect draw that follows an indirect-count draw lost quads (the
        // translucent pass after a GPU-culled opaque pass: 211 pixels of 12288; cause not found, validation clean, the PC's NVIDIA driver is
        // fine); a plain `vkCmdDrawIndexed` or another count draw after it is right. The count sits in the ring before the commands.
        for chunk in cmds.chunks(draw::MAX_COUNT) {
            let (buf, offset, count_offset) = ring.push_counted(env.dev, chunk)?;
            unsafe { d.cmd_draw_indexed_indirect_count(env.cmd, buf, offset, buf, count_offset, chunk.len() as u32, draw::CMD_SIZE as u32) };
            st.calls += 1;
        }
    } else if env.indirect {
        for chunk in cmds.chunks(draw::MAX_COUNT) {
            let (buf, offset) = ring.push(env.dev, chunk)?;
            unsafe { d.cmd_draw_indexed_indirect(env.cmd, buf, offset, chunk.len() as u32, draw::CMD_SIZE as u32) };
            st.calls += 1;
        }
    } else {
        for c in cmds {
            unsafe { d.cmd_draw_indexed(env.cmd, c.index_count, 1, 0, c.vertex_offset, c.first_instance) };
            st.calls += 1;
        }
    }
    st.commands += cmds.len() as u32;
    st.quads_drawn += cmds.iter().map(DrawCmd::quads).sum::<u32>();
    // (the calls made here alone: `st` may hold more from before)
    crate::emu::rt_stats::vkcmd(if env.counted || env.indirect { cmds.chunks(draw::MAX_COUNT).count() as u64 } else { cmds.len() as u64 });
    Ok(())
}

/// The draws of a pass the GPU made the commands of: one `vkCmdDrawIndexedIndirectCount` per region, over the region's segment. The pipeline,
/// the descriptors and the index buffer are bound by the caller.
fn draw_pass_gpu(dev: &Device, cmd: vk::CommandBuffer, plan: &PassPlan) -> DrawStats {
    let d = dev.raw();
    let mut st = DrawStats { gpu_passes: 1, gpu_listed: plan.listed, listed: plan.listed, regions_culled: plan.regions_out, ..DrawStats::default() };
    let mut bound = (vk::Buffer::null(), 0u64);
    for r in &plan.regions {
        if bound != (r.arena, r.arena_offset) {
            bound = (r.arena, r.arena_offset);
            unsafe { d.cmd_bind_vertex_buffers(cmd, 0, &[r.arena], &[r.arena_offset]) };
        }
        unsafe { d.cmd_draw_indexed_indirect_count(cmd, plan.cmds, r.cmd_offset, plan.counts, r.count_offset, r.cap, draw::CMD_SIZE as u32) };
        st.calls += 1;
        st.gpu_regions += 1;
    }
    crate::emu::rt_stats::vkcmd(plan.regions.len() as u64);
    st.regions = plan.regions.len() as u32 + plan.regions_out;
    st
}

/// The squared distance from the eye (`cam`, the camera in world blocks) to a region's box: x and z span the region's 128 blocks, y the world's 256
/// (WG-D6: its bounds, `book::world_y`).
fn region_distance_sq(key: RegionKey, cam: (f64, f64, f64)) -> f64 {
    let gap = |lo: f64, hi: f64, at: f64| (lo - at).max(at - hi).max(0.0);
    let (x0, z0) = (f64::from(key.0 * 128), f64::from(key.1 * 128));
    let (wy0, wy1) = super::book::world_y();
    let (dx, dy, dz) = (gap(x0, x0 + 128.0, cam.0), gap(f64::from(wy0), f64::from(wy1), cam.1), gap(z0, z0 + 128.0, cam.2));
    dx * dx + dy * dy + dz * dz
}

/// Puts `regions` in the order of `dist` (parallel to it), nearest first; equal distances keep the regions' slot order.
fn sort_front_to_back(regions: &mut [RegionDraw], dist: &[f64]) {
    debug_assert_eq!(regions.len(), dist.len());
    let mut order: Vec<usize> = (0..regions.len()).collect();
    order.sort_by(|&a, &b| dist[a].total_cmp(&dist[b]).then(regions[a].region_slot.cmp(&regions[b].region_slot)));
    let sorted: Vec<RegionDraw> = order.iter().map(|&i| regions[i]).collect();
    regions.copy_from_slice(&sorted);
}

/// A box that holds nothing (the open run of the ordered translucent pass has no section yet).
const EMPTY_BOX: ([f64; 3], [f64; 3]) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);

/// Ends the open run of an ordered list, the entries from number `run_start` on: when `cull` is on and the run's box lies wholly outside the
/// frustum its entries are taken out of the list again (a segment left with none goes too). Returns whether they were.
fn close_run(list: &mut OrderedList, run_start: usize, run_box: &([f64; 3], [f64; 3]), frustum: &Frustum, cull: bool) -> bool {
    if !cull || list.len() <= run_start || run_box.0[0] > run_box.1[0] || frustum.classify(run_box.0, run_box.1) != Class::Out {
        return false;
    }
    drop_entries(list, run_start);
    true
}

/// Takes the entries from number `run_start` on out of the list (a segment left with none goes too). A run can lie in more than one segment when one
/// filled up.
fn drop_entries(list: &mut OrderedList, run_start: usize) {
    let mut n = (list.len() - run_start) as u32;
    list.words.truncate(run_start * LIST_WORDS);
    while n > 0 {
        let Some(seg) = list.segments.last_mut() else { break };
        let take = n.min(seg.len);
        seg.len -= take;
        n -= take;
        if seg.len == 0 {
            list.segments.pop();
        }
    }
}

/// A section handle (or a client id, `Terrain::draw_pass_ids_in_frame`) with this bit is a *ghost* (SOD-6, the game's section graph left the
/// section out): it draws nothing, but in the opaque pass, which draws region by region in the order of each region's first section, it
/// places its region's group where the section would have. (Two coplanar quads of different regions tie in depth; the later draw wins.)
pub const GHOST: u32 = 1 << 31;

/// The draws of one pass: `handles` are the game's list (section slot + 1, [`GHOST`] for a ghost), in the order it gave them. The pipeline, the descriptors and the
/// index buffer are bound by the caller.
fn draw_pass(env: &PassEnv<'_>, params: &PassParams, buckets: std::ops::Range<usize>, handles: &[u32], ring: &mut Ring, scratch: &mut Scratch) -> Result<DrawStats, VkError> {
    let mut st = DrawStats::default();
    let layer = params.layer;
    // the opaque layer (and the depth-only pass) is order-insensitive: its sections are drawn region by region; the translucent colour pass
    // keeps the game's order
    let grouped = env.opts.group && (layer == 0 || params.depth_only);
    let mut cull = env.opts.cull.then(|| PassCull::new(Frustum::new(&params.proj, &params.model_view), params.cam));
    // the back-facing test is for the pass that culls back faces
    let eye = if env.opts.bucket_skip && layer == 0 { pass::eye_position(&params.model_view) } else { None };
    let cam = params.cam;
    scratch.active = 0;
    scratch.run.clear();
    let mut run_region: Option<(RegionKey, vk::Buffer)> = None;
    let mut bound = vk::Buffer::null();
    let mut hint = 0usize;
    let mut arena_of: Option<(RegionKey, vk::Buffer, u32)> = None;
    for &handle in handles {
        let ghost = handle & GHOST != 0;
        let Some(slot) = (handle & !GHOST).checked_sub(1) else { continue };
        if !env.waiting.is_empty() && env.waiting.contains(&(slot, layer)) {
            continue;
        }
        let Some(rec) = env.book.section(slot) else { continue };
        let Some(Place { first, count }) = rec.places[layer] else { continue };
        // (LOD 0 only today, as the compute culling)
        if rec.lod != gpucull::DRAWN_LOD {
            continue;
        }
        // (the list runs through a region's sections mostly one after another: its arena is looked up once for them)
        let (buffer, arena_base) = match arena_of {
            Some((region, buffer, base)) if region == rec.region => (buffer, base),
            _ => {
                let Some(arena) = env.phys.get(&(rec.region, layer)) else { continue };
                arena_of = Some((rec.region, arena.buffer, arena.base));
                (arena.buffer, arena.base)
            }
        };
        // (the translucent layer's arenas are ranges of slabs: the commands' first vertex is the slab's)
        let first = first.wrapping_add(arena_base);
        if count / 4 > env.index_quads {
            continue;
        }
        let shape = &rec.shapes[layer];
        if ghost {
            // a ghost (SOD-6) draws nothing; in the grouped pass it places its region's group where the section would have
            if grouped && cull.as_mut().is_none_or(|c| c.section_visible(rec.key, shape)) && !scratch.groups[..scratch.active].iter().any(|g| g.region == rec.region) {
                let n = scratch.active;
                if n == scratch.groups.len() {
                    scratch.groups.push(Group::default());
                }
                let g = &mut scratch.groups[n];
                g.region = rec.region;
                g.buffer = buffer;
                g.cmds.clear();
                scratch.active += 1;
            }
            continue;
        }
        st.listed += 1;
        if let Some(c) = cull.as_mut() {
            if !c.section_visible(rec.key, shape) {
                st.culled += 1;
                continue;
            }
        }
        let eye_local = eye.map(|e| {
            let origin = [f64::from(rec.key.0.wrapping_mul(16)) - cam.0, f64::from(rec.key.1.wrapping_mul(16)) - cam.1, f64::from(rec.key.2.wrapping_mul(16)) - cam.2];
            draw::section_eye(e, origin)
        });
        if grouped {
            let n = scratch.active;
            let at = if scratch.groups.get(hint).is_some_and(|g| hint < n && g.region == rec.region) {
                hint
            } else {
                match scratch.groups[..n].iter().position(|g| g.region == rec.region) {
                    Some(i) => i,
                    None => {
                        if n == scratch.groups.len() {
                            scratch.groups.push(Group::default());
                        }
                        let g = &mut scratch.groups[n];
                        g.region = rec.region;
                        g.buffer = buffer;
                        g.cmds.clear();
                        scratch.active += 1;
                        n
                    }
                }
            };
            hint = at;
            let cmds = &mut scratch.groups[at].cmds;
            let before = cmds.len();
            let sk = draw::section_commands(shape, first, slot, eye_local, buckets.clone(), &mut |c| cmds.push(c));
            st.buckets_skipped += sk.buckets;
            st.quads_skipped += sk.quads;
            st.drawn += u32::from(cmds.len() > before);
        } else {
            // (a run goes on across regions whose arenas share a buffer)
            if run_region.is_some_and(|(_, b)| b != buffer) {
                if let Some((_, b)) = run_region.take() {
                    emit(env, ring, b, &scratch.run, &mut bound, &mut st)?;
                    scratch.run.clear();
                }
            }
            run_region = Some((rec.region, buffer));
            let before = scratch.run.len();
            let run = &mut scratch.run;
            let sk = draw::section_commands(shape, first, slot, eye_local, buckets.clone(), &mut |c| run.push(c));
            st.buckets_skipped += sk.buckets;
            st.quads_skipped += sk.quads;
            st.drawn += u32::from(scratch.run.len() > before);
        }
    }
    if let Some((_, b)) = run_region.take() {
        emit(env, ring, b, &scratch.run, &mut bound, &mut st)?;
        scratch.run.clear();
    }
    // SOD-15: the opaque layer's groups nearest region first (equal distances keep the list's order: the sort is stable)
    if grouped && layer == 0 && env.opts.front_to_back {
        let eye = params.cam;
        scratch.groups[..scratch.active].sort_by(|a, b| region_distance_sq(a.region, eye).total_cmp(&region_distance_sq(b.region, eye)));
    }
    for g in &scratch.groups[..scratch.active] {
        emit(env, ring, g.buffer, &g.cmds, &mut bound, &mut st)?;
    }
    if let Some(c) = cull.as_ref() {
        st.regions = c.stats.regions;
        st.regions_culled = c.stats.regions_out;
        st.node_tests = c.stats.node_tests;
        st.section_tests = c.stats.section_tests;
    } else {
        st.regions = scratch.active as u32;
    }
    Ok(st)
}

impl Drop for Inner {
    fn drop(&mut self) {
        let dev = self.dev.clone();
        unsafe {
            let _ = dev.raw().device_wait_idle();
        }
        if let Some(ck) = self.check.as_mut() {
            for mut j in ck.jobs.drain(..) {
                j.buf.destroy(&dev);
            }
        }
        for (_, p) in self.phys.drain() {
            if let Some(mut b) = p.own {
                b.destroy(&dev);
            }
        }
        for mut b in self.slab_bufs.drain(..).flatten() {
            b.destroy(&dev);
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
            if let Some(b) = s.dyn_mask.as_mut() {
                b.destroy(&dev);
            }
            s.ring.destroy(&dev);
        }
        if let Some(mut b) = self.index_buf.take() {
            b.destroy(&dev);
        }
        self.table.destroy(&dev);
        self.cull_table.destroy(&dev);
        self.pal.destroy(&dev);
        if let Some(mut g) = self.gpu.take() {
            g.destroy(&dev);
        }
        if let Some(mut g) = self.order.take() {
            g.destroy(&dev);
        }
        if let Some(mut o) = self.occ.take() {
            o.destroy(&dev);
        }
        for mut b in self.occ_retire.drain(..) {
            b.destroy(&dev);
        }
        if let Some(mut a) = self.atlas.take() {
            dev.destroy_target(&mut a.target);
        }
        if let Some(mut a) = self.emis.take() {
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
            if self.shader_lean != vk::ShaderModule::null() {
                d.destroy_shader_module(self.shader_lean, None);
            }
            d.destroy_sampler(self.atlas_sampler, None);
            d.destroy_sampler(self.light_sampler, None);
            d.destroy_sampler(self.emis_sampler, None);
        }
    }
}

impl WorldPass for Terrain {
    fn begin_frame(&self, submitted: u64, frames_in_flight: usize) {
        self.lock().begin_frame(submitted, frames_in_flight);
    }

    fn record_transfers(&self, cmd: vk::CommandBuffer, slot: usize) {
        if let Err(e) = self.lock().record_transfers_and_cull(cmd, slot) {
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

    fn idle(&self, submitted: u64) {
        self.lock().idle_release(submitted);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_ids_of_a_bitmap_are_those_of_its_set_slots_in_slot_order() {
        let table: Vec<[u32; 2]> = (0..150u32).map(|i| [if i % 7 == 0 { 0 } else { i + 1 }, if i % 2 == 0 { i + 1000 } else { 0 }]).collect();
        let mut words = [0u64; 3];
        let set = [0usize, 1, 7, 63, 64, 65, 100, 127, 128, 149, 400];
        for &s in &set {
            if s < 192 {
                words[s >> 6] |= 1 << (s & 63);
            }
        }
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        let mut out = vec![99];
        for layer in 0..2 {
            super::ids_of_bits(&bytes, &table, layer, &mut out);
            let want: Vec<u32> = set.iter().filter_map(|&s| table.get(s).map(|t| t[layer])).filter(|&id| id != 0).collect();
            assert_eq!(out, want, "layer {layer}: slots without a table entry or an id are left out");
        }
        // a bitmap that is not a whole number of words, and an empty one
        super::ids_of_bits(&bytes[..9], &table, 0, &mut out);
        assert_eq!(out, vec![2, 65, 66]);
        super::ids_of_bits(&[], &table, 0, &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn the_mipped_atlas_sampler_is_nearest_up_close_linear_between_levels_and_has_no_hardware_anisotropy() {
        use super::mipped_atlas_sampler;
        use ash::vk;
        let s = mipped_atlas_sampler();
        assert_eq!((s.mag_filter, s.min_filter, s.mipmap_mode), (vk::Filter::NEAREST, vk::Filter::LINEAR, vk::SamplerMipmapMode::LINEAR));
        assert_eq!((s.anisotropy_enable, s.max_anisotropy), (vk::FALSE, 1.0), "the taps are the shader's, inside the sprite");
        assert_eq!((s.min_lod, s.max_lod), (0.0, vk::LOD_CLAMP_NONE));
        assert_eq!((s.address_mode_u, s.address_mode_v), (vk::SamplerAddressMode::REPEAT, vk::SamplerAddressMode::REPEAT));
    }

    #[test]
    fn the_shader_anisotropy_is_the_request_up_to_sixteen() {
        use super::sampler_anisotropy;
        assert_eq!(sampler_anisotropy(16), 16.0);
        assert_eq!(sampler_anisotropy(4), 4.0);
        assert_eq!((sampler_anisotropy(0), sampler_anisotropy(1)), (1.0, 1.0), "off");
        assert_eq!(sampler_anisotropy(64), 16.0, "no more taps than the options offer");
    }

    use super::*;

    #[test]
    fn dropping_a_run_takes_its_entries_out_of_every_segment_it_lies_in() {
        let (a, b) = (vk::Buffer::null(), vk::Buffer::null());
        let mut l = OrderedList::default();
        l.open(1, a);
        l.push(1, 0);
        l.push(2, 0);
        // the run of entries 2.. fills two segments
        l.open(2, b);
        l.push(3, 5);
        l.open(2, b);
        l.push(4, 5);
        l.push(5, 9);
        drop_entries(&mut l, 2);
        assert_eq!(l.len(), 2);
        assert_eq!(l.segments.iter().map(|s| (s.first, s.len)).collect::<Vec<_>>(), vec![(0, 2)]);
        // a run inside the last segment leaves the entries before it
        l.push(6, 0);
        drop_entries(&mut l, 2);
        assert_eq!(l.segments.iter().map(|s| (s.first, s.len)).collect::<Vec<_>>(), vec![(0, 2)]);
        drop_entries(&mut l, 1);
        assert_eq!((l.len(), l.segments[0].len), (1, 1));
        drop_entries(&mut l, 0);
        assert!(l.is_empty() && l.segments.is_empty());
    }

    /// The first frame number (counting submitted frames) at whose begin `tag` is released.
    fn released_at(tag: u64, f: usize) -> u64 {
        (0..).find(|&s| tag <= release_threshold(s, f)).unwrap()
    }

    fn region(slot: u32) -> RegionDraw {
        RegionDraw { arena: vk::Buffer::null(), arena_offset: 0, cmd_offset: u64::from(slot) * 100, count_offset: u64::from(slot) * 4, cap: 1, region_slot: slot }
    }

    #[test]
    fn the_distance_to_a_region_is_the_distance_to_its_box() {
        // inside the box (x 128..256, y 0..256, z -128..0): 0
        assert_eq!(region_distance_sq((1, -1), (200.0, 64.0, -50.0)), 0.0);
        // beside it in x only, above it in y only, and a corner
        assert_eq!(region_distance_sq((1, -1), (100.0, 64.0, -50.0)), 28.0 * 28.0);
        assert_eq!(region_distance_sq((1, -1), (200.0, 300.0, -50.0)), 44.0 * 44.0);
        assert_eq!(region_distance_sq((1, -1), (260.0, -10.0, 5.0)), 4.0 * 4.0 + 10.0 * 10.0 + 5.0 * 5.0);
        // the other side
        assert_eq!(region_distance_sq((0, 0), (-3.0, 128.0, 131.0)), 3.0 * 3.0 + 3.0 * 3.0);
    }

    #[test]
    fn regions_are_drawn_nearest_first_and_equal_distances_keep_the_slot_order() {
        let mut regions: Vec<RegionDraw> = [5, 2, 9, 0, 7].into_iter().map(region).collect();
        sort_front_to_back(&mut regions, &[9.0, 1.0, 4.0, 1.0, 0.0]);
        // 7 (0), then 0 and 2 (1, the slot decides), then 9 (4), then 5 (9)
        assert_eq!(regions.iter().map(|r| r.region_slot).collect::<Vec<_>>(), [7, 0, 2, 9, 5]);
        // the commands travel with their regions
        assert!(regions.iter().all(|r| r.cmd_offset == u64::from(r.region_slot) * 100 && r.count_offset == u64::from(r.region_slot) * 4));
        let mut none: Vec<RegionDraw> = Vec::new();
        sort_front_to_back(&mut none, &[]);
        assert!(none.is_empty());
    }

    #[test]
    fn a_free_made_between_two_frames_waits_for_the_frames_that_may_read_it() {
        for f in 1..=4usize {
            for c in 5..12u64 {
                // frame c (counting from 1) was the last submitted: it is done once the begin of frame s + 1 has waited for it, s + 1 - F >= c
                let s = released_at(retire_tag(c, false), f);
                assert!(s + 1 >= c + f as u64, "c {c}, F {f}: released at s = {s}");
                assert!(s < c + f as u64, "c {c}, F {f}: released late, at s = {s}");
            }
        }
    }

    #[test]
    fn a_free_made_while_a_frame_records_waits_for_that_frame_too() {
        for f in 1..=4usize {
            for c in 5..12u64 {
                // frame c + 1 is recording and reads the buffer: it is done once s + 1 - F >= c + 1
                let s = released_at(retire_tag(c, true), f);
                assert!(s + 1 >= c + 1 + f as u64, "c {c}, F {f}: released at s = {s}, before frame {} is done", c + 1);
                assert_eq!(released_at(retire_tag(c, true), f), released_at(retire_tag(c, false), f) + 1);
            }
        }
    }
}
