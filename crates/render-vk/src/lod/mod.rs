//! LOD slice L3 (`docs/extensions/lod/PLAN.md` section 5; **not vanilla**, an extension): the distant-terrain pass.
//!
//! [`LodRenderer`] holds the meshes of the sections the client keeps resident (8-byte quads, `mc_lod::mesh`) in a few host-visible arenas that
//! the quad stream is read from directly (one instance per quad, six vertices each), sub-allocated like the terrain's (`terrain::alloc`) with the
//! frees held back until the frames in flight are done. Each pass (`record`, once for the opaque layer, once for the water) culls the resident
//! sections against the frustum and the range on the CPU, sorts them (front to back for the opaque layer, back to front for the water) and draws
//! one instanced draw per section. The fragment shader samples the block textures (LK-2: one 2D array image, a layer and a mip chain per tile, [`tiles`]) through three small tables ([`Tables`]: per (state, face) the
//! tile and the tint kind, per tile its layer and its mean colour, per (biome, kind) the colour) and discards fragments over
//! columns the exact renderer draws (the cover mask, one bit per chunk column in a window of [`MASK_EDGE`] x [`MASK_EDGE`] chunks).
//!
//! **L4 (GPU-driven, `cull.rs` / `gpu.rs` / `shaders/lod_cull.wgsl`):** on a device with `drawIndirectCount` the selection runs on the GPU. A section is a
//! slot of a table the GPU holds; [`LodRenderer::prepare`] (in the frame's upload command buffer, outside the rendering scope) uploads the table's changes
//! and runs a compute pass that culls every slot against the frustum and the range and writes one indirect command per survivor, ordered by distance inside
//! each arena; [`LodRenderer::record`] binds the arena and issues one `vkCmdDrawIndirectCount` per arena. The CPU's work does not grow with the number of
//! sections. Solid and water quads live in arenas of their own (the water pass is one or two draws, far to near). Without `drawIndirectCount` (or with
//! `MC_LOD_CPU=1`) the L3 path stays: culling and sorting on the CPU, one instanced draw per section.
//!
//! **LOD-G1 (occlusion, `shaders/lod_cull.wgsl` / `lod_hiz.wgsl`, on by default, `MC_LOD_NO_HIZ=1` turns it off):** the opaque pass is split in two. Phase 1 draws the
//! sections that were seen last frame; the other sections that pass the frustum are candidates, and their boxes are rastered against the depth the frame holds
//! at that point (the real terrain, drawn just before, and phase 1's sections) with a forced early depth test: a box with a passing fragment lights its
//! section. Phase 2 (the same compute on a second set of buffers, between the two halves of the rendering scope) draws the lit candidates. The depth test
//! of the hardware stands for a depth pyramid (the frame's depth image may be multisampled, scaled or not sampleable, which a pyramid would have to
//! handle; the terrain's occlusion culling works the same way). Lossless: a box that fails everywhere lies behind surfaces that are already drawn, so every
//! fragment of its section would fail the depth test; a wrong `seen` flag only costs a draw or a frame of lateness in the flags, never a missing section.
//! A camera cut (a jump of [`cull::HIZ_CUT_BLOCKS`], a range change, a cleared renderer) draws every section first. The water layer is not tested.
//!
//! **Not yet:** the fade-in (needs the view to keep a replaced node until the new one has faded in). The pass draws into a rendering scope the caller opened (colour + reverse-Z
//! depth, `LOAD` ops), like the particle pass.

pub mod cull;
pub mod gpu;
pub mod look;
pub mod replay;
pub mod side;
pub mod tiles;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use ash::vk;
use gpu_allocator::vulkan::Allocation;
use gpu_allocator::MemoryLocation;

use crate::device::Device;
use crate::error::{VkCtx, VkError};
use crate::particles::tex::HostBuffer;
use crate::terrain::alloc::RangeAlloc;
use side::{SideAlloc, SideBudget};
use crate::terrain::octree::{Class, Frustum};
use crate::terrain::pass::{self, Fog};
use cull::{CullPass, NodeSet, Part, Selection, ENTRY_WORDS, MAX_LAYER_ARENAS, MAX_SECTIONS};

/// The SPIR-V of `shaders/lod.wgsl` (entry points `vs_main`, `vs_indirect`, `fs_main`, `fs_a2c`).
pub fn lod_spirv() -> Vec<u32> {
    include_bytes!(concat!(env!("OUT_DIR"), "/lod.spv")).as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect()
}

/// Bytes of a quad.
pub const QUAD_BYTES: usize = 8;
/// Quads in the first arena buffer of a layer (8 MiB); the next ones are twice and four times as big (the later ones stay at 32 MiB).
pub const ARENA_QUADS: u32 = 1 << 20;
/// The most quads the arenas of a layer may hold: 384 MiB of solid quads (256 MiB was the plan's budget; 128 more for the canopy layers of LOD-PT0718-B, which fill the arenas up only in a dense forest at 256 blocks of LOD), 64 MiB of water.
pub const LAYER_QUADS: [u64; 2] = [48 << 20, 8 << 20];
/// The cover window is this many chunks on a side (127 chunks each way from the camera's chunk).
pub const MASK_EDGE: usize = 256;
const MASK_WORDS: usize = MASK_EDGE * MASK_EDGE / 32;
/// (state, face) entries of the face table: 4096 block ids x 16 metadata x 6 faces.
pub const FACE_ENTRIES: usize = 65536 * 6;
/// Tiles the tile table holds.
pub const MAX_TILES: usize = 4096;
/// (biome, kind) entries of the tint table.
pub const TINT_ENTRIES: usize = 256 * 8;
/// LK-4: words of the tint clipmap buffer: 16 header words (the origins of the six windows, `lod.wgsl` `clip_org`), then 18 layers (level * 3 + kind - 1) of 256 x 256
/// `0xFFRRGGBB` texels, row `z & 255`, column `x & 255`.
pub const TINT_CLIP_WORDS: usize = 16 + 18 * 65536;
/// LK-5: the side-data buffer (binding 9 of `lod.wgsl`) is sized by [`SideBudget`] (LOD-SIDEBUF: occupancy slots for the AO levels, plane slots for the near level-0 sections).
/// LK-5: the words one section takes in the side buffer: a flags word (bit 0: the occupancy follows) and the occupancy bits (`mc_lod::mesh::OCC_WORDS`).
pub const SIDE_SECTION_WORDS: u32 = 1 + mc_lod::mesh::OCC_WORDS as u32;
/// V2-5: the words of a section that has the light plane too: the flags word, the occupancy, then `mc_lod::mesh::LIGHT_WORDS` words of the light cells, four to a word (cell
/// `mc_lod::mesh::occ_index` = byte `i & 3` of word `i >> 2`; the shader's `LIGHT_BASE` is the first of them).
pub const SIDE_LIGHT_SECTION_WORDS: u32 = SIDE_SECTION_WORDS + mc_lod::mesh::LIGHT_WORDS as u32;
/// LK-5: bit 0 of a section's first side word.
const SIDE_FLAG_OCC: u32 = 1;
/// V2-5: bit 1 of a section's first side word: the light plane follows the occupancy.
const SIDE_FLAG_LIGHT: u32 = 2;
/// Bytes of the per-pass uniform block (see `lod.wgsl` `Frame`).
pub const UNIFORM_SIZE: usize = 128 + 16 * 9 + 1024 + MASK_WORDS * 4 + crate::fog_curve::PACKED_BYTES + MORPH_BYTES + DITHER_BYTES + SEAM_BYTES + ATMOS_BYTES;
/// ATM-4: the biome atmosphere's block (`Frame.atm`, `crate::atmos`), the last lane of the uniform (after the seam lane); zeros while no haze is set.
pub const ATMOS_BYTES: usize = crate::atmos::BYTES;
/// V2 level morph: the two lanes after the fog curve (`Frame.morph`, `Frame.cover`; `look::MorphLanes`).
pub const MORPH_BYTES: usize = 32;
/// V2 thin dither: the four lanes at the end of the block (`Frame.dither`, `Frame.ray0`, `Frame.rayx`, `Frame.rayy`; `look::DitherLanes`).
pub const DITHER_BYTES: usize = 64;
/// LOD-SEAM-WATER: the last lane of the block (`Frame.seam`): the outer edge of the real terrain in blocks `[min x, min z, max x, max z]` (the terrain pass' `seam`; zeros = none),
/// the distance the water's complementary alpha ramp is measured from. [`set_seam_lane`] writes it; [`uniform_bytes_lanes`] leaves zeros.
pub const SEAM_BYTES: usize = 16;
/// Where the seam lane starts in the block (the atmosphere block, ATM-4, follows it).
pub const SEAM_OFFSET: usize = UNIFORM_SIZE - ATMOS_BYTES - SEAM_BYTES;
/// The distance between the pass slots in the uniform buffer (a multiple of the 256-byte `minUniformBufferOffsetAlignment` limit).
const UNIFORM_STRIDE: u64 = 10240;
const _: () = assert!(UNIFORM_STRIDE as usize >= UNIFORM_SIZE && UNIFORM_STRIDE.is_multiple_of(256));
/// Frame slots the uniform buffer serves (two layers each).
const SLOTS: usize = 4;
/// Bytes of the staging buffer of the animated layers' rewrites, one per frame slot (a layer's chain is 1.4 KB at 16 texels, 22 KB at 64).
const LAYER_STAGE_BYTES: u64 = 2 << 20;
/// Frees are held back this many frames.
const FRAMES_IN_FLIGHT: u64 = 4;
/// The frame slots the per-frame buffers rotate through.
const FRAME_SLOTS: usize = gpu::SLOTS;

/// The tables the fragment shader reads (the client makes them from the atlas and the block render table).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tables {
    /// Per `state * 6 + face` (vanilla's face order): tile index | tint kind << 16. Tile 0 draws the average colour 0 (nothing).
    pub faces: Vec<u32>,
    /// Per tile: the layer of the tile array, the sprite's edge in texels (0: only the mean), mean colour (RGBA8), flags (bit 0: cut-out, bit 1: animated).
    pub tiles: Vec<[u32; 4]>,
    /// Per `biome * 8 + kind`: 0x00RRGGBB.
    pub tints: Vec<u32>,
    /// LK-2: per tile (= layer) its mip chain, finest level first, RGBA8 (`tile_edge >> level` squared texels); empty: no image (the shader draws the mean).
    pub images: Vec<Vec<Vec<u8>>>,
    /// The edge of every layer (a power of two).
    pub tile_edge: u32,
}

/// One pass' state.
#[derive(Clone)]
pub struct DrawParams<'a> {
    /// 0 opaque (and cut-out), 1 water.
    pub layer: usize,
    pub cam: (f64, f64, f64),
    /// The GL projection and model-view matrices of the world camera (column major).
    pub proj: [f32; 16],
    pub model_view: [f32; 16],
    pub fog: Fog,
    /// 16 x 16 ARGB, row = sky light, column = block light.
    pub lightmap: &'a [u32; 256],
    /// Sections whose nearest point is farther than this (blocks) are not drawn.
    pub max_distance: f64,
    /// The terrain's mip levels (`mipmap_levels`, 0 = vanilla's point sampling): with some, the real chunks are filtered, so the distant terrain always is (LK-2).
    pub mip_levels: u32,
}

/// What one [`LodRenderer::record`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LodStats {
    pub sections: u32,
    pub quads: u64,
    pub drawn: u32,
    pub culled: u32,
    pub resident: u32,
    pub resident_quads: u64,
    /// LK-5: words of the side buffer in use (sections' occupancy), and how many sections have some.
    pub side_words: u64,
    pub side_sections: u32,
    /// LOD-SIDEBUF: sections that hold a light plane.
    pub side_planes: u32,
    /// LOD-SIDEBUF: uploads of a mesh made with the plane's merge key that found no free plane slot (they are asked to be meshed again with the light in the key).
    pub no_plane: u64,
    /// LOD-FIX-C / P19-5: the side buffer was full: sections that gave their occupancy up to a finer one, and uploads that got none (they draw without AO).
    pub side_evicted: u64,
    pub side_dropped: u64,
    pub arenas: u32,
    pub dropped_uploads: u64,
    /// Ready nodes the node table refused because it was full (`cull::NODE_CAP` / 2 nodes; the node stays not ready, so its ground is a hole). 0 in a healthy run.
    pub nodes_refused: u64,
    /// Quads of the sections that passed, before the face culling (`quads` is what was drawn); LOD-G6.
    pub quads_all: u64,
    /// LOD-G1: the opaque pass was two-phase, the sections that passed the other tests but were not seen last time (their boxes were rastered), and how many of
    /// those the boxes found hidden (not drawn).
    pub hiz: bool,
    pub hiz_candidates: u32,
    pub hiz_hidden: u32,
}

/// LOD-GPU-COST (diagnostics for the frame log): the resident quads, the quads the GPU selection drew (a few frames ago) and the quads of the sections it passed, of the last opaque pass.
pub static LOG_QUADS: [std::sync::atomic::AtomicU64; 3] = [std::sync::atomic::AtomicU64::new(0), std::sync::atomic::AtomicU64::new(0), std::sync::atomic::AtomicU64::new(0)];

/// How a pass may break and reopen the rendering scope it records in (LOD-G1: the second phase is compute work, which cannot run inside one). `end` ends the
/// scope on the pass' command buffer; `resume` opens it again on the same targets, keeping the colour and the depth (`LOAD`), with the multisampled
/// targets resolved as the caller does.
pub struct Scope<'a> {
    pub end: &'a dyn Fn(),
    pub resume: &'a dyn Fn(),
}

/// LG-3: where the quad arenas live (what the vertex stage reads every frame; `MC_LOD_ARENA=host|device|sysmem` overrides the automatic choice).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArenaMode {
    /// Host-visible memory the CPU writes into directly (`CpuToGpu`): an integrated GPU (its device-local memory is host visible: a copy would only cost a second
    /// pass over the bytes) and the software device of the tests.
    Host,
    /// Device-local memory (`GpuOnly`), filled by a copy from a per-frame staging buffer recorded in the frame's upload command buffer. A discrete GPU without
    /// resizable BAR can only map 256 MB of its memory to the host: the rest of a host-written buffer is system memory, which the vertex stage reads over PCIe.
    Device,
    /// Debug (`MC_LOD_ARENA=sysmem`): host memory that is not device-local (system RAM, read over the bus): the old path of a card whose BAR is full.
    Sysmem,
}

impl ArenaMode {
    /// `MC_LOD_ARENA`, else the device-local copy path on a discrete GPU without resizable BAR (its host-visible window is 256 MB: the rest of a host-written
    /// buffer is system memory) and direct writes everywhere else.
    pub fn auto(device: &Device) -> ArenaMode {
        match std::env::var("MC_LOD_ARENA").as_deref() {
            Ok("host") => ArenaMode::Host,
            Ok("device") => ArenaMode::Device,
            Ok("sysmem") => ArenaMode::Sysmem,
            // (a discrete GPU with resizable BAR: a host-written buffer already lives in VRAM, a copy would gain nothing: measured equal on an RTX 4060 Ti)
            _ if device.instance().caps().device_type == "DISCRETE_GPU" && !device.instance().caps().memory.rebar => ArenaMode::Device,
            _ => ArenaMode::Host,
        }
    }
}

/// A buffer in device-local memory (not mapped); filled by `vkCmdCopyBuffer`.
struct DeviceBuffer {
    device: Arc<Device>,
    buffer: vk::Buffer,
    alloc: Option<Allocation>,
}

impl DeviceBuffer {
    fn new(device: &Arc<Device>, size: u64, usage: vk::BufferUsageFlags, name: &str) -> Result<DeviceBuffer, VkError> {
        let buffer = unsafe { device.raw().create_buffer(&vk::BufferCreateInfo::default().size(size.max(16)).usage(usage), None) }.ctx("vkCreateBuffer")?;
        let req = unsafe { device.raw().get_buffer_memory_requirements(buffer) };
        let alloc = match device.allocate(name, req, MemoryLocation::GpuOnly, true) {
            Ok(a) => a,
            Err(e) => {
                unsafe { device.raw().destroy_buffer(buffer, None) };
                return Err(e);
            }
        };
        if let Err(e) = unsafe { device.raw().bind_buffer_memory(buffer, alloc.memory(), alloc.offset()) } {
            unsafe { device.raw().destroy_buffer(buffer, None) };
            device.free(alloc);
            return Err(VkError::Vk("vkBindBufferMemory", e));
        }
        Ok(DeviceBuffer { device: device.clone(), buffer, alloc: Some(alloc) })
    }
}

impl Drop for DeviceBuffer {
    fn drop(&mut self) {
        unsafe { self.device.raw().destroy_buffer(self.buffer, None) };
        if let Some(a) = self.alloc.take() {
            self.device.free(a);
        }
    }
}

/// The memory of one arena: written by the CPU (`Host`), or filled by copies (`Device`).
enum ArenaBuf {
    Host(HostBuffer),
    Device(DeviceBuffer),
}

impl ArenaBuf {
    fn buffer(&self) -> vk::Buffer {
        match self {
            ArenaBuf::Host(b) => b.buffer,
            ArenaBuf::Device(b) => b.buffer,
        }
    }

    fn flags(&self) -> vk::MemoryPropertyFlags {
        match self {
            ArenaBuf::Host(b) => b.memory_flags(),
            ArenaBuf::Device(b) => b.alloc.as_ref().map_or(vk::MemoryPropertyFlags::empty(), |a| a.memory_properties()),
        }
    }
}

struct Arena {
    buf: ArenaBuf,
    alloc: RangeAlloc,
}

/// Swap crossfade: the old mesh of a key whose new mesh was just set, still drawn (as the stand-in of the new one, `cull::swap_role`) until `until` (ms).
struct Ghost {
    sec: Sec,
    until: u32,
    /// The slot of the new mesh and the stamp its entry carries (to clear its flag when the ghost goes).
    new_slot: u32,
    stamp: u32,
}

/// LG-3: a section whose quads wait for their copy into device-local arenas. Its table entry is set when the copy is recorded, so the section appears whole.
struct PendingSec {
    key: u64,
    slot: u32,
    entry: [u32; ENTRY_WORDS],
    /// (layer, arena, byte offset in the arena, the quads)
    copies: Vec<(usize, u32, u64, Vec<u8>)>,
    /// LOD-ATOMIC: the sections of one `upload_batch` share a non-zero number; their copies and entries go in the same frame (0: alone).
    batch: u32,
    /// LOD-ATOMIC: the section this one replaces: it stays drawn (its entry untouched) until the copies are recorded, then it is retired in the same step as the
    /// new entry is set (before, the old entry was zeroed at the upload and the new one set a frame or more later: a missing section).
    old: Option<Sec>,
}

/// The first size of the quad staging buffer of a frame slot (grown for a bigger section).
const QUAD_STAGE_BYTES: u64 = 4 << 20;

/// The arenas of one layer (0 solid, 1 water) and the sections that have quads in each.
#[derive(Default)]
struct Layer {
    arenas: Vec<Arena>,
    /// Sections with quads in the layer, per arena (the room the pass' segment of the command buffer needs).
    live: Vec<u32>,
    /// Quads the arenas can hold.
    capacity: u64,
}

/// LOD-FIX-C / P19-5: which section gives its side data up for a new one of level `new_level` when the side buffer is full: the coarsest one, and only one strictly
/// coarser than the newcomer (the AO of a far coarse section is the least visible; equals would only swap one patch for another). Ties: the smallest key, so
/// the choice does not depend on the hash map's order. None: nothing is coarser, the newcomer goes without.
fn pick_side_victim(cands: impl Iterator<Item = (u64, u8)>, new_level: u8) -> Option<u64> {
    cands.filter(|&(_, l)| l > new_level).max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0))).map(|(k, _)| k)
}

/// A section whose side data waits for a range ([`Inner::side_wait`]).
struct SideWait {
    key: u64,
    level: u8,
    /// The renderer's serial when it started to wait (it gives up after [`SIDE_WAIT_SERIALS`]).
    since: u64,
    occupancy: Box<[u32; mc_lod::mesh::OCC_WORDS]>,
}


/// How many frames an upload's side data waits for a retiring range before the section goes without (the ranges retire after `FRAMES_IN_FLIGHT`).
const SIDE_WAIT_SERIALS: u64 = 2 * FRAMES_IN_FLIGHT + 2;

struct Sec {
    origin: [i64; 3],
    level: u8,
    /// The slot in the section table.
    slot: u32,
    parts: [Part; 2],
    /// Where the faces 1..5 start in the solid quads (they are stored sorted by face), then where the plant cards (LK-6) start.
    faces: [u32; 6],
    /// V2-1: the skirt quads at the end of the solid part, per side (-Z, +Z, -X, +X).
    skirts: [u32; 4],
    /// LK-5: the words of the section's side data in the side buffer (first word, count), if it has some.
    side: Option<(u32, u32)>,
}

impl Sec {
    fn size(&self) -> f64 {
        (32i64 << self.level) as f64
    }
}

/// What the pass of a frame slot and layer left for the draws of the same frame.
#[derive(Clone, Default)]
struct Plan {
    serial: u64,
    /// LOD-G1: the pass is the first phase of a two-phase pass (`record` must finish it), and it is a retest frame.
    hiz: bool,
    retest: bool,
    /// (arena, first command, room for commands) of the arenas that have sections.
    parts: Vec<(u32, u32, u32)>,
}

struct Inner {
    device: Arc<Device>,
    shader: vk::ShaderModule,
    set_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    pool: vk::DescriptorPool,
    set: vk::DescriptorSet,
    pipelines: HashMap<(i32, u32, usize, bool), vk::Pipeline>,
    uniform: HostBuffer,
    faces: HostBuffer,
    tiles: HostBuffer,
    tints: HostBuffer,
    /// LK-4: the biome tint clipmap (written by [`LodRenderer::set_tint_clip`]).
    clip: HostBuffer,
    /// LK-5: the side data of the sections (occupancy for the ambient occlusion), sub-allocated like the arenas (frees held back `FRAMES_IN_FLIGHT`).
    side: HostBuffer,
    side_alloc: SideAlloc,
    /// LOD-SIDEBUF: keys of uploads refused for want of a plane slot (taken by `take_no_plane_uploads`), the count, the batch in progress and the batch counter.
    no_plane: Vec<u64>,
    no_plane_count: u64,
    cur_batch: u32,
    batch_clock: u32,
    /// LOD-FIX-C / P19-5: sections whose side data was taken away for a finer one when the side buffer was full, and uploads that got none at all (no AO): the counters
    /// of the debug line.
    side_evicted: u64,
    side_dropped: u64,
    /// LOD-FIX-C: uploads that found the side buffer full and caused an eviction: their occupancy waits for the victim's range to retire (frames in flight may still read
    /// it), then [`Inner::fill_side_waiting`] gives them the data.
    side_wait: Vec<SideWait>,
    /// LK-5: the ambient occlusion strength of the frame lane (`set_ambient_occlusion`).
    ao: bool,
    /// LK-6: the plant cards of the finest level are drawn (`set_distant_plants`); the cards' range comes from the plan's focal length.
    plants: bool,
    /// LOD-HAZE (`lod_haze`): the aerial-perspective haze from the real chunks' edge outward; live, off = the lane is zero and the shader's output is unchanged.
    haze: bool,
    tables_ready: bool,
    /// LK-2: the block textures and what they are sampled with (made by `set_tables`; None until then), the staging of the animated layers' rewrites per frame
    /// slot, and the rewrites waiting for the next `prepare`.
    tile_array: Option<tiles::TileArray>,
    samplers: [vk::Sampler; 2],
    layer_stage: Vec<HostBuffer>,
    pending_layers: Vec<(u32, Vec<Vec<u8>>)>,
    /// LG-3: the memory of new arenas, the staging of the quad copies per frame slot with the (serial, bytes used) of its last frame, the sections waiting for
    /// their copy, and the memory flags of the arena logged first.
    arena_mode: ArenaMode,
    quad_stage: Vec<HostBuffer>,
    quad_used: Vec<(u64, u64)>,
    pending_quads: Vec<PendingSec>,
    /// Swap crossfade: the replaced meshes that are still drawn.
    ghosts: Vec<Ghost>,
    arena_logged: Option<vk::MemoryPropertyFlags>,
    /// The "past the memory budget" line was printed (PKG-E).
    budget_logged: bool,
    layers: [Layer; 2],
    sections: HashMap<u64, Sec>,
    mask: Vec<u32>,
    window: [i32; 2],
    /// The outer edge of the cover mask in blocks (`cover_rect`), for the terrain's light ramp.
    seam: Option<[f32; 4]>,
    /// GP-1 R1: the full detail ring is on (the water surface of level 0 is lowered to vanilla's height, `lod.wgsl`).
    ring: bool,
    /// The newest frame serial recorded (the tag of a deferred free).
    serial: u64,
    resident_quads: u64,
    dropped: u64,
    /// Ready nodes refused by a full node table.
    nodes_refused: u64,
    /// Keys of the uploads that were dropped, until the view takes them ([`LodRenderer::take_failed_uploads`]).
    failed: Vec<u64>,
    order: Vec<DrawItem>,
    /// The GPU-driven pass' objects (None: the device cannot, or it failed to start).
    gpu: Option<gpu::Gpu>,
    /// Whether the GPU-driven pass is used (the CPU path otherwise).
    gpu_on: bool,
    /// Face culling of the opaque layer (LOD-G6; off only for A/B tests and `MC_LOD_NO_FACECULL=1`).
    face_cull: bool,
    /// The occlusion test of the opaque layer (LOD-G1; off only for A/B tests and `MC_LOD_NO_HIZ=1`).
    hiz: bool,
    /// The last two-phase pass' camera and range, and the number of times the renderer was cleared (a change is a cut).
    hiz_last: Option<((f64, f64, f64), f64, u64)>,
    /// Level hysteresis (LOD-FIX-C): the camera (x, z) the level walk measures from, dragged by [`cull::leash_step`].
    walk_cam: std::cell::Cell<Option<[f64; 2]>>,
    hiz_epoch: u64,
    hiz_share: f32,
    /// The section table as the CPU keeps it, the slots changed since the last copy to the GPU, free and unused slots.
    shadow: Vec<[u32; ENTRY_WORDS]>,
    dirty: Vec<u32>,
    is_dirty: Vec<bool>,
    free_slots: Vec<u32>,
    next_slot: u32,
    /// `live` of the layers as of the last copy of the table (what the GPU's table holds).
    gpu_live: [Vec<u32>; 2],
    flushed_serial: u64,
    plans: Vec<[Plan; 2]>,
    start: std::time::Instant,
    /// LOD-FIX-D: the birth fade is allowed (the `lod_fade` setting, live; off = nodes appear at once, the walk and the shader are the old ones).
    birth_gate: bool,
    /// LOD-FIX-D: a clock (ms) that replaces the wall clock of the birth fade (tests); `None` = time since `start`.
    test_clock: Option<u32>,
    /// V2-6: the dither threshold's offset of the frame (TAAU: the golden-ratio sequence of its frame index; 0 without TAAU).
    dither_offset: f32,
    /// V2-6: the level crossfade's band end in parent error (`lod_fade_band`: 1 + percent / 100; 1 = off, the hard switch).
    band_e: f32,
    /// The column nodes whose sections are all resident, and how the hierarchy walk reads them (see `cull.rs`).
    nodes: NodeSet,
    select: Selection,
}

/// One section of a pass, ready to draw (kept in a vector the passes reuse).
#[derive(Clone, Copy)]
struct DrawItem {
    d2: f64,
    key: u64,
    arena: u32,
    first: u32,
    count: u32,
    /// The ranges of quads to draw (offsets from `first`; LOD-G6) and how many there are.
    runs: [[u32; 2]; cull::CMDS_PER_SECTION],
    n: u32,
    /// The push constants: the section's corner relative to the camera, blocks per voxel, layer, level.
    pc: [u32; 8],
}

/// The distant-terrain pass. Shared between the game thread (uploads, in the emulator's stream) and the render worker (`record`).
pub struct LodRenderer {
    inner: Mutex<Inner>,
}

/// Appends `words` as little-endian bytes: one copy on a little-endian target (the cover mask's 2048 words and every upload's quads were pushed a word
/// at a time), the word loop elsewhere. The same bytes either way.
fn extend_le_words(out: &mut Vec<u8>, words: &[u32]) {
    #[cfg(target_endian = "little")]
    {
        // SAFETY: a `[u32]` is `len * 4` initialised bytes with an alignment of at least 1; the target stores them in little-endian order.
        out.extend_from_slice(unsafe { std::slice::from_raw_parts(words.as_ptr().cast::<u8>(), std::mem::size_of_val(words)) });
    }
    #[cfg(not(target_endian = "little"))]
    for w in words {
        out.extend_from_slice(&w.to_le_bytes());
    }
}

fn bytes_of(quads: &[[u32; 2]]) -> Vec<u8> {
    let mut out = Vec::with_capacity(quads.len() * QUAD_BYTES);
    // (a `[[u32; 2]]` is the same run of words)
    extend_le_words(&mut out, quads.as_flattened());
    out
}

/// LK-0 (a debug aid, not a setting): `MC_LOD_DEBUG=n` draws the distant terrain as a debug view (`lod.wgsl`: 1 level colour, 2 light only, 3 face id, 4 quad
/// edges, 5 AO, 6 distance, 8 water tops only, 9 water sides only, 11 faces without sky light, 12 chunk grid, 13 the water tint clipmap colour of water tops, 10 class and distance band for the metrics). Unset: 0, the normal picture.
pub fn debug_view() -> u32 {
    debug_cell().load(std::sync::atomic::Ordering::Relaxed)
}

/// Switches the debug view while the game runs (the shot script's `file@n.png`: a picture of the normal view and one of view n from the same run).
pub fn set_debug_view(n: u32) {
    debug_cell().store(n, std::sync::atomic::Ordering::Relaxed);
}

fn debug_cell() -> &'static std::sync::atomic::AtomicU32 {
    static V: std::sync::OnceLock<std::sync::atomic::AtomicU32> = std::sync::OnceLock::new();
    V.get_or_init(|| std::sync::atomic::AtomicU32::new(std::env::var("MC_LOD_DEBUG").ok().and_then(|v| v.parse().ok()).unwrap_or(0)))
}

/// The per-pass uniform block (`lod.wgsl` `Frame`), for the tests and `record`.
pub fn uniform_bytes(p: &DrawParams<'_>, window: [i32; 2], mask: &[u32]) -> Vec<u8> {
    uniform_bytes_ring(p, window, mask, false)
}

/// [`uniform_bytes`] with the ring flag (the window block's last word).
pub fn uniform_bytes_ring(p: &DrawParams<'_>, window: [i32; 2], mask: &[u32], ring: bool) -> Vec<u8> {
    uniform_bytes_look(p, window, mask, ring, false, (0.0, 0.0), 0.0)
}

/// [`uniform_bytes_ring`] with the ambient occlusion flag (LK-5, the `ao` lane after `look`: x strength 0 / 1) and the plants' band (slice 5, the lane's y and z: the
/// Chebyshev distances in blocks from the camera where the cards start to fade and are gone, 0 = Distant Plants off) and the texture filter's match (the lane's w: the Chebyshev
/// distance up to which the shader point-samples like the real terrain, which has no mip levels in vanilla; 0 = the usual tiers; `look.x` says the terrain has mip levels).
pub fn uniform_bytes_look(p: &DrawParams<'_>, window: [i32; 2], mask: &[u32], ring: bool, ao: bool, band: (f32, f32), point_end: f32) -> Vec<u8> {
    uniform_bytes_morph(p, window, mask, ring, ao, band, point_end, &look::MorphLanes::OFF)
}

/// [`uniform_bytes_look`] with the level morph's lanes (V2, `look::morph_lanes`; [`look::MorphLanes::OFF`] = zeros = no vertex moves).
#[allow(clippy::too_many_arguments)]
pub fn uniform_bytes_morph(p: &DrawParams<'_>, window: [i32; 2], mask: &[u32], ring: bool, ao: bool, band: (f32, f32), point_end: f32, morph: &look::MorphLanes) -> Vec<u8> {
    uniform_bytes_lanes(p, window, mask, ring, ao, band, point_end, morph, &look::DitherLanes::OFF)
}

/// [`uniform_bytes_morph`] with the thin dither's lanes (V2, `look::dither_lanes`; [`look::DitherLanes::OFF`] = zeros = the hard switch).
#[allow(clippy::too_many_arguments)]
pub fn uniform_bytes_lanes(
    p: &DrawParams<'_>,
    window: [i32; 2],
    mask: &[u32],
    ring: bool,
    ao: bool,
    band: (f32, f32),
    point_end: f32,
    morph: &look::MorphLanes,
    dither: &look::DitherLanes,
) -> Vec<u8> {
    let mut b = Vec::with_capacity(UNIFORM_SIZE);
    let mut f = |v: f32| b.extend_from_slice(&v.to_le_bytes());
    for v in p.proj.iter().chain(p.model_view.iter()) {
        f(*v);
    }
    for v in [p.fog.color[0], p.fog.color[1], p.fog.color[2], 1.0, p.fog.mode.code(), p.fog.start, p.fog.end, p.fog.density] {
        f(v);
    }
    // (radial fog, the opaque pass' alpha reference, the water's alpha, the layer)
    // (LK-1: the water's alpha is the texture's own, 0.70 in vanilla, from the texel near and from the tile's mean alpha far; it was scaled by 0.75 here)
    for v in [if p.fog.radial { 1.0 } else { 0.0 }, 0.1, 1.0, if p.layer == 0 { 0.0 } else { 1.0 }] {
        f(v);
    }
    // (the camera's block position: the shader adds it to the camera-relative position to find the chunk column)
    let (floor, frac) = pass::split_camera(p.cam);
    let k = look_knobs();
    for v in [p.cam.0.floor() as f32, p.cam.1.floor() as f32, p.cam.2.floor() as f32, k[4]] {
        f(v);
    }
    for v in [floor[0], floor[1], floor[2], debug_view() as i32] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    let mut f = |v: f32| b.extend_from_slice(&v.to_le_bytes());
    for v in [frac[0], frac[1], frac[2], k[3]] {
        f(v);
    }
    for v in [window[0], window[1], MASK_EDGE as i32, i32::from(ring)] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    // the look lane (LK-2): x the terrain's mip levels, y the far levels' variation amplitude, z the point tier's limit (texels a pixel), w the gradient bias of the filtered tier
    for v in [p.mip_levels as f32, k[0], k[1], k[2]] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    // the ambient occlusion lane (LK-5): x strength (0 off, 1 on: vanilla's corner rule), y the finest level it is drawn at is unused (the mesh decides), zw spare
    for v in [if ao && !ao_disabled() { 1.0f32 } else { 0.0 }, band.0, band.1, if p.mip_levels == 0 { point_end } else { 0.0 }] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    for px in p.lightmap.iter() {
        b.extend_from_slice(&px.to_le_bytes());
    }
    let taken = mask.len().min(MASK_WORDS);
    extend_le_words(&mut b, &mask[..taken]);
    b.resize(b.len() + (MASK_WORDS - taken) * 4, 0);
    // the fog curve's points (the terrain's lane: only with the curve mode, else zeros that nothing reads)
    if p.fog.mode == crate::terrain::pass::FogMode::Curve {
        b.extend_from_slice(&crate::fog_curve::current().pack_bytes());
    } else {
        b.extend_from_slice(&[0u8; crate::fog_curve::PACKED_BYTES]);
    }
    // the level morph's lanes (V2): the selection (quality / focal, the top level's voxel, the ramp's start, on) and the real chunks' square relative to the camera
    for v in morph.sel.iter().chain(morph.cover.iter()) {
        b.extend_from_slice(&v.to_le_bytes());
    }
    // the thin dither's lanes (V2): the selection, the band's start, the pattern's cell angle, then the view-ray basis of the framebuffer
    for v in dither.sel.iter().chain(dither.ray0.iter()).chain(dither.rayx.iter()).chain(dither.rayy.iter()) {
        b.extend_from_slice(&v.to_le_bytes());
    }
    // the seam lane: zeros here (see `set_seam_lane`)
    b.extend_from_slice(&[0u8; SEAM_BYTES]);
    // the biome atmosphere's block (ATM-4): the frame's, or zeros
    b.extend_from_slice(&crate::atmos::current().to_bytes());
    debug_assert_eq!(b.len(), UNIFORM_SIZE);
    b
}

/// Writes the seam lane of a block made by [`uniform_bytes_lanes`] (LOD-SEAM-WATER); `None` leaves the zeros (no real terrain: the shader keeps its old rules).
pub fn set_seam_lane(block: &mut [u8], rect: Option<[f32; 4]>) {
    let Some(r) = rect else { return };
    let at = SEAM_OFFSET;
    for (i, v) in r.iter().enumerate() {
        block[at + i * 4..at + i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
}

/// LOD-HAZE: writes the haze's strength into the unused fourth float of the thin dither's ray lane (`Frame.ray0.w`; `dither.w` is the V2-6 threshold offset); `false` leaves the block as it was (zero).
pub fn set_haze_lane(block: &mut [u8], on: bool) {
    if !on {
        return;
    }
    let at = UNIFORM_SIZE - ATMOS_BYTES - SEAM_BYTES - DITHER_BYTES + 28;
    block[at..at + 4].copy_from_slice(&look::HAZE_STRENGTH.to_le_bytes());
}

/// The level morph is off unless `MC_LOD_MORPH=1` (V2-4: the coarse tops lie at the mean ground now, the morph aimed at the mip's rounded-up top; development: the A/B of
/// the look rig on one build; the client's mesh job reads the same variable and builds the plain meshes otherwise).
fn morph_disabled() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| !std::env::var("MC_LOD_MORPH").is_ok_and(|v| v == "1"))
}

/// V2 thin dither: the pattern's cell in pixels, `None` = off. `MC_LOD_DITHER=0` switches the dither off (the A/B of the look rig on one build: the hard switch at
/// the level lines); `MC_LOD_DITHER=<px>` sets the cell (development: 2 trades a coarser pattern for less aliasing in motion); unset = [`look::DITHER_CELL_PX`].
/// V2-6: the band end in parent error for a Level Blend `percent` (at most 50 %), unless `MC_LOD_BAND` says `0` (off) or an `e` in (1, 4].
pub fn band_e_of(percent: u32, env: Option<&str>) -> f32 {
    match env.map(str::trim) {
        Some("0") => 1.0,
        Some(v) if v.parse::<f32>().is_ok_and(|e| e > 1.0 && e <= 4.0) => 1.0 / cull::band_start_of(Some(v)),
        _ => 1.0 + percent.min(50) as f32 / 100.0,
    }
}

/// V2-6: the dither threshold's offset for a TAAU frame index: `fract(n * 0.618...)` (a low-discrepancy sequence over (0, 1)), 0 without one.
pub fn dither_offset_of(frame: Option<u64>) -> f32 {
    frame.map_or(0.0, |n| ((n % (1 << 24)) as f64 * 0.618_033_988_749_894_9).fract() as f32)
}

fn dither_cell_px() -> Option<f32> {
    static V: std::sync::OnceLock<Option<f32>> = std::sync::OnceLock::new();
    *V.get_or_init(|| look::dither_cell_of(std::env::var("MC_LOD_DITHER").ok().as_deref()))
}

/// `MC_LOD_PLANTS=0` switches the distant plant cards off whatever the option says (development: the A/B of the look rig on one build).
fn plants_disabled() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var("MC_LOD_PLANTS").is_ok_and(|v| v == "0"))
}

/// `MC_LOD_AO=0` switches the distant terrain's ambient occlusion off whatever the option says (development: the A/B of the look rig on one build).
fn ao_disabled() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var("MC_LOD_AO").is_ok_and(|v| v == "0"))
}

/// The tuning knobs of the look (`MC_LOD_VARIATION`, `MC_LOD_TIER_A`, `MC_LOD_BIAS`: development only, read once; the defaults are the shipped look).
fn look_knobs() -> [f32; 5] {
    static K: std::sync::OnceLock<[f32; 5]> = std::sync::OnceLock::new();
    *K.get_or_init(|| {
        let get = |n: &str, d: f32| std::env::var(n).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
        [get("MC_LOD_VARIATION", tiles::VARIATION), get("MC_LOD_TIER_A", tiles::TIER_A_RATE), get("MC_LOD_BIAS", tiles::GRAD_BIAS), get("MC_LOD_LEAF_K", tiles::LEAF_K), get("MC_LOD_LEAF_DARK", tiles::LEAF_DARK)]
    })
}

/// Sets the bit of chunk (cx, cz) in a mask whose window starts at `window`; chunks outside the window are ignored.
pub fn mask_set(mask: &mut [u32], window: [i32; 2], cx: i32, cz: i32) {
    let (x, z) = (cx - window[0], cz - window[1]);
    if (0..MASK_EDGE as i32).contains(&x) && (0..MASK_EDGE as i32).contains(&z) {
        let i = z as usize * MASK_EDGE + x as usize;
        mask[i >> 5] |= 1 << (i & 31);
    }
}

/// Whether chunk (cx, cz) is marked.
pub fn mask_get(mask: &[u32], window: [i32; 2], cx: i32, cz: i32) -> bool {
    let (x, z) = (cx - window[0], cz - window[1]);
    if (0..MASK_EDGE as i32).contains(&x) && (0..MASK_EDGE as i32).contains(&z) {
        let i = z as usize * MASK_EDGE + x as usize;
        mask[i >> 5] >> (i & 31) & 1 == 1
    } else {
        false
    }
}

/// The bounding rectangle of the marked chunk columns in blocks `[min x, min z, max x, max z]` (the outer edge of the real terrain, where the light ramp of
/// the last chunk starts); None for an empty mask.
pub fn cover_rect(window: [i32; 2], mask: &[u32]) -> Option<[f32; 4]> {
    let (mut x0, mut x1, mut z0, mut z1) = (usize::MAX, 0usize, usize::MAX, 0usize);
    for (wi, w) in mask.iter().enumerate().take(MASK_WORDS) {
        let mut bits = *w;
        while bits != 0 {
            let i = (wi << 5) | bits.trailing_zeros() as usize;
            bits &= bits - 1;
            let (x, z) = (i % MASK_EDGE, i / MASK_EDGE);
            (x0, x1, z0, z1) = (x0.min(x), x1.max(x), z0.min(z), z1.max(z));
        }
    }
    (x0 != usize::MAX).then(|| [((window[0] + x0 as i32) * 16) as f32, ((window[1] + z0 as i32) * 16) as f32, ((window[0] + x1 as i32 + 1) * 16) as f32, ((window[1] + z1 as i32 + 1) * 16) as f32])
}

/// An empty mask (the right length for [`LodRenderer::set_cover`]).
pub fn new_mask() -> Vec<u32> {
    vec![0; MASK_WORDS]
}

/// Quads in the `index`-th arena of a layer.
fn arena_quads(index: usize) -> u32 {
    ARENA_QUADS << index.min(2)
}

/// One entry of [`LodRenderer::upload_batch`].
pub struct BatchItem<'a> {
    pub key: u64,
    pub origin: [i64; 3],
    pub level: u8,
    /// `None`: remove the section.
    pub mesh: Option<&'a mc_lod::mesh::SectionMesh>,
}

impl LodRenderer {
    pub fn new(device: &Arc<Device>) -> Result<LodRenderer, VkError> {
        Self::with_arena_mode(device, ArenaMode::auto(device))
    }

    /// [`LodRenderer::new`] with the memory of the quad arenas chosen (the tests make both).
    pub fn with_arena_mode(device: &Arc<Device>, arena_mode: ArenaMode) -> Result<LodRenderer, VkError> {
        let discrete = device.instance().caps().device_type == "DISCRETE_GPU";
        Self::with_options(device, arena_mode, SideBudget::for_device(discrete))
    }

    /// [`LodRenderer::with_arena_mode`] with the side buffer's size chosen too (LOD-SIDEBUF; the tests make small ones).
    pub fn with_options(device: &Arc<Device>, arena_mode: ArenaMode, side: SideBudget) -> Result<LodRenderer, VkError> {
        let d = device.raw();
        let spirv = lod_spirv();
        let shader = unsafe { d.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&spirv), None) }.ctx("vkCreateShaderModule")?;
        let gpu_wanted = device.has_indirect_count() && std::env::var("MC_LOD_CPU").map_or(true, |v| v != "1");
        let gpu = if gpu_wanted {
            match gpu::Gpu::new(device) {
                Ok(g) => Some(g),
                Err(e) => {
                    eprintln!("[render-vk] lod: the GPU-driven pass could not be made, the CPU path is used: {e}");
                    None
                }
            }
        } else {
            None
        };
        let mut me = Inner {
            device: device.clone(),
            shader,
            set_layout: vk::DescriptorSetLayout::null(),
            layout: vk::PipelineLayout::null(),
            pool: vk::DescriptorPool::null(),
            set: vk::DescriptorSet::null(),
            pipelines: HashMap::new(),
            uniform: HostBuffer::new(device, UNIFORM_STRIDE * (SLOTS * 2) as u64, vk::BufferUsageFlags::UNIFORM_BUFFER, MemoryLocation::CpuToGpu, "lod uniforms")?,
            faces: HostBuffer::new(device, (FACE_ENTRIES * 4) as u64, vk::BufferUsageFlags::STORAGE_BUFFER, MemoryLocation::CpuToGpu, "lod face table")?,
            tiles: HostBuffer::new(device, (MAX_TILES * 16) as u64, vk::BufferUsageFlags::STORAGE_BUFFER, MemoryLocation::CpuToGpu, "lod tile table")?,
            tints: HostBuffer::new(device, (TINT_ENTRIES * 4) as u64, vk::BufferUsageFlags::STORAGE_BUFFER, MemoryLocation::CpuToGpu, "lod tint table")?,
            clip: HostBuffer::new(device, (TINT_CLIP_WORDS * 4) as u64, vk::BufferUsageFlags::STORAGE_BUFFER, MemoryLocation::CpuToGpu, "lod tint clipmap")?,
            side: HostBuffer::new(device, side.words() as u64 * 4, vk::BufferUsageFlags::STORAGE_BUFFER, MemoryLocation::CpuToGpu, "lod side data")?,
            side_alloc: SideAlloc::new(side),
            no_plane: Vec::new(),
            no_plane_count: 0,
            cur_batch: 0,
            batch_clock: 0,
            side_evicted: 0,
            side_dropped: 0,
            side_wait: Vec::new(),
            ao: false,
            plants: false,
            haze: false,
            tables_ready: false,
            tile_array: None,
            samplers: [vk::Sampler::null(); 2],
            layer_stage: Vec::new(),
            pending_layers: Vec::new(),
            arena_mode,
            quad_stage: Vec::new(),
            quad_used: vec![(0, 0); FRAME_SLOTS],
            pending_quads: Vec::new(),
            ghosts: Vec::new(),
            arena_logged: None,
            budget_logged: false,
            layers: [Layer::default(), Layer::default()],
            sections: HashMap::new(),
            mask: new_mask(),
            ring: false,
            window: [0, 0],
            seam: None,
            serial: 0,
            resident_quads: 0,
            dropped: 0,
            nodes_refused: 0,
            failed: Vec::new(),
            order: Vec::new(),
            gpu_on: gpu.is_some(),
            face_cull: std::env::var("MC_LOD_NO_FACECULL").map_or(true, |v| v != "1"),
            hiz: std::env::var("MC_LOD_NO_HIZ").map_or(true, |v| v != "1"),
            hiz_last: None,
            walk_cam: std::cell::Cell::new(None),
            hiz_epoch: 0,
            hiz_share: std::env::var("MC_LOD_HIZ_SHARE").ok().and_then(|v| v.parse().ok()).unwrap_or(cull::HIZ_SCREEN_SHARE),
            gpu,
            shadow: Vec::new(),
            dirty: Vec::new(),
            is_dirty: Vec::new(),
            free_slots: Vec::new(),
            next_slot: 0,
            gpu_live: [Vec::new(), Vec::new()],
            flushed_serial: 0,
            plans: vec![[Plan::default(), Plan::default()]; FRAME_SLOTS],
            start: std::time::Instant::now(),
            test_clock: None,
            dither_offset: 0.0,
            band_e: cull::DITHER_E_MAX,
            birth_gate: true,
            nodes: NodeSet::default(),
            select: Selection::default(),
        };
        // (on an error from here `Drop` destroys what exists)
        me.init()?;
        Ok(LodRenderer { inner: Mutex::new(me) })
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// LK-2: an animated tile shows another frame: its whole mip chain (finest level first, as `Tables::images` has it) is copied into the tile array by the next
    /// [`LodRenderer::prepare`]. The last chain given for a layer before that wins.
    pub fn set_tile_layer(&self, layer: u32, chain: Vec<Vec<u8>>) {
        let mut g = self.lock();
        g.pending_layers.retain(|(l, _)| *l != layer);
        g.pending_layers.push((layer, chain));
    }

    /// Replaces the lookup tables and the tile array (a new atlas, a resource reload). Sections stay resident.
    pub fn set_tables(&self, t: &Tables) -> Result<(), VkError> {
        self.lock().set_tables(t)
    }

    /// LK-4: writes rows of the tint clipmap (`(word offset after the header, words)`) and then, if given, the origins of its windows. Rows first: a frame in
    /// flight that reads the old origins sees at worst the exposed strip of the old window changed.
    pub fn set_tint_clip(&self, header: Option<[i32; 12]>, rows: &[(usize, Vec<u32>)]) {
        let mut g = self.lock();
        // (the rows go straight into the mapping as words, the origins last, one flush for all of it: no byte vector a row, no flush a row)
        let mut head = [0u32; 16];
        if let Some(h) = header {
            for (d, v) in head.iter_mut().zip(h) {
                *d = v as u32;
            }
        }
        let runs = rows.iter().map(|(at, words)| (((16 + at) * 4) as u64, words.as_slice())).chain(header.map(|_| (0u64, &head[..])));
        if let Err(e) = g.clip.write_words(runs) {
            eprintln!("[lod] the tint clipmap could not be written: {e}");
        }
    }

    /// The cover mask: chunk columns the exact renderer draws (see [`mask_set`]); `window` is the lowest chunk x and z of the mask.
    pub fn set_cover(&self, window: [i32; 2], mask: &[u32]) {
        let mut g = self.lock();
        g.window = window;
        g.mask.clear();
        g.mask.extend_from_slice(&mask[..mask.len().min(MASK_WORDS)]);
        g.mask.resize(MASK_WORDS, 0);
        g.seam = cover_rect(window, &g.mask);
    }

    /// LOD seam (slice 4): the outer edge of the real terrain in blocks, `[min x, min z, max x, max z]` (None: no chunk column is drawn by the exact renderer).
    pub fn seam_rect(&self) -> Option<[f32; 4]> {
        self.lock().seam
    }

    /// GP-1 R1: the full detail ring is on or off. On, the still water surface of level 0 sits at vanilla's height (the real chunks beside it do); off, the
    /// pass draws exactly as it always did.
    pub fn set_ring(&self, on: bool) {
        self.lock().ring = on;
    }

    /// Makes (or replaces) the mesh of a section. `key` is the section's `SectionKey::raw`, `origin` its minimum corner in blocks. An empty mesh
    /// removes the section. False when the arenas (or the table) are full (the section is not resident).
    pub fn upload(&self, key: u64, origin: [i64; 3], level: u8, solid: &[[u32; 2]], water: &[[u32; 2]]) -> bool {
        self.lock().upload(key, origin, level, solid, water, None, None)
    }

    /// [`LodRenderer::upload`] with the section's occupancy (LK-5: `mc_lod::mesh::OCC_WORDS` words, the ambient occlusion's input). A section that does not
    /// fit the side buffer is uploaded without it (no occlusion on its faces): never a failure.
    pub fn upload_with_occupancy(&self, key: u64, origin: [i64; 3], level: u8, solid: &[[u32; 2]], water: &[[u32; 2]], occupancy: Option<&[u32; mc_lod::mesh::OCC_WORDS]>) -> bool {
        self.lock().upload(key, origin, level, solid, water, occupancy, None)
    }

    /// [`LodRenderer::upload_with_occupancy`] plus (V2-5) the section's light plane (`mc_lod::mesh::light_plane`): the near faces then take their light per vertex, as the real
    /// chunks do. Best effort like the occupancy: a section that does not fit the side buffer with its plane takes the occupancy alone, then nothing, never a failure.
    #[allow(clippy::too_many_arguments)]
    pub fn upload_with_side(&self, key: u64, origin: [i64; 3], level: u8, solid: &[[u32; 2]], water: &[[u32; 2]], occupancy: Option<&[u32; mc_lod::mesh::OCC_WORDS]>, light: Option<&[u8; mc_lod::mesh::LIGHT_CELLS]>) -> bool {
        self.lock().upload(key, origin, level, solid, water, occupancy, light)
    }

    /// LOD-ATOMIC: uploads and removals of several sections in one step (one lock, so no frame sees half of them; the copies of device-local arenas are recorded in one
    /// frame). A section that is replaced stays drawn until its new data is set. `mesh: None` removes the section.
    pub fn upload_batch(&self, items: &[BatchItem<'_>]) {
        let mut g = self.lock();
        g.batch_clock = g.batch_clock.wrapping_add(1).max(1);
        g.cur_batch = if items.len() > 1 { g.batch_clock } else { 0 };
        for it in items {
            match it.mesh {
                Some(m) => {
                    g.upload(it.key, it.origin, it.level, &m.solid, &m.water, m.occupancy.as_deref(), m.light.as_deref());
                }
                None => g.remove(it.key),
            }
        }
        g.cur_batch = 0;
    }

    /// LOD-SIDEBUF: the keys of the uploads refused since the last call because the plane region was full: their mesh was made with the light plane's merge key and cannot be
    /// drawn without the plane; the caller meshes them again with the light in the key. What was drawn of the section before stays.
    pub fn take_no_plane_uploads(&self) -> Vec<u64> {
        std::mem::take(&mut self.lock().no_plane)
    }

    /// LK-5: the distant terrain's ambient occlusion (vanilla's corner rule) is on or off (the Smooth Lighting option); live.
    pub fn set_ambient_occlusion(&self, on: bool) {
        self.lock().ao = on;
    }

    /// LK-6: the plants of the finest level are drawn as two crossed cards each (fading out from 6 to 3 pixels a block; the cull drops them beyond that); live.
    pub fn set_distant_plants(&self, on: bool) {
        self.lock().plants = on;
    }

    /// LOD-HAZE (`lod_haze`, not vanilla): a gentle haze toward the fog colour from the real chunks' edge outward; live. Off (the default) = pixel-identical to without it.
    pub fn set_haze(&self, on: bool) {
        self.lock().haze = on;
    }

    pub fn remove(&self, key: u64) {
        self.lock().remove(key);
    }

    /// The keys of the uploads dropped since the last call (no slot, no arena room, a write error): those sections are not resident.
    pub fn take_failed_uploads(&self) -> Vec<u64> {
        std::mem::take(&mut self.lock().failed)
    }

    /// The hierarchy walk (`Selection::enabled`): from now on only the sections of the nodes it keeps are drawn. The view calls it with each plan.
    pub fn set_selection(&self, sel: Selection) {
        self.lock().select = sel;
    }

    /// Tells the walk that the column node (`level`, `x`, `z`) has all its sections resident (or no longer has).
    pub fn set_node_ready(&self, level: u8, x: i32, z: i32, ready: bool) {
        let mut g = self.lock();
        if ready {
            let now = g.now_ms();
            if !g.nodes.insert_at(level as u32, x, z, now) {
                g.nodes_refused += 1;
                if g.nodes_refused.is_power_of_two() {
                    eprintln!("[render-vk] lod: the ready-node table is full ({} nodes): {} nodes refused so far (their ground stays a hole)", cull::NODE_CAP / 2, g.nodes_refused);
                }
            }
        } else {
            g.nodes.remove(level as u32, x, z);
        }
    }

    /// LOD-FIX-D: the swap fade of a node group over its stand-in (the time-based half of the level crossfade; user 2026-11-25: a node drawn for the first time never
    /// fades in, only an area that is drawn already crossfades to another level). Follows the Level Blend slider as well: 0 = the hard switch. Live.
    pub fn set_birth_fade(&self, on: bool) {
        self.lock().birth_gate = on;
    }

    /// V2-6 (user 2026-11-24: "Have a slider"): the level crossfade's strength, the `lod_fade_band` percent: the band ends at parent error `1 + percent / 100`
    /// (0 = off: the hard switch, the walk and the shader of a selection without the dither). Live. `MC_LOD_BAND=0|<e>` in the environment wins (the A/B).
    pub fn set_level_blend(&self, percent: u32) {
        self.lock().band_e = band_e_of(percent, std::env::var("MC_LOD_BAND").ok().as_deref());
    }

    /// V2-6: the TAAU frame being drawn (`None` without TAAU): the dither threshold moves by the golden-ratio offset of its index each frame, so the history averages
    /// the band and the birth fade into a blend; without TAAU the pattern stays fixed to the world.
    pub fn set_dither_frame(&self, frame: Option<u64>) {
        self.lock().dither_offset = dither_offset_of(frame);
    }

    /// Tests: the clock (ms) of the birth fade (`None` = the wall clock).
    pub fn set_test_clock(&self, ms: Option<u32>) {
        self.lock().test_clock = ms;
    }

    pub fn clear(&self) {
        let mut g = self.lock();
        let keys: Vec<u64> = g.sections.keys().copied().collect();
        for k in keys {
            g.remove(k);
        }
        g.retire_ghosts(true);
        g.nodes.clear();
        g.hiz_epoch += 1;
    }

    pub fn contains(&self, key: u64) -> bool {
        self.lock().sections.contains_key(&key)
    }

    pub fn stats(&self) -> LodStats {
        self.lock().stats()
    }

    /// Whether the GPU-driven pass is in use.
    pub fn gpu_driven(&self) -> bool {
        let g = self.lock();
        g.gpu_on && g.gpu.is_some()
    }

    /// Switches between the GPU-driven pass and the CPU path (`false` always works; `true` only on a device that can).
    pub fn set_gpu_driven(&self, on: bool) {
        let mut g = self.lock();
        g.gpu_on = on && g.gpu.is_some();
    }

    /// Switches the face culling of the opaque layer (LOD-G6; on by default). The picture is the same either way; off draws every face of a visible section.
    pub fn set_face_culling(&self, on: bool) {
        self.lock().face_cull = on;
    }

    /// Switches the occlusion test of the opaque layer (LOD-G1; on by default). The picture is the same either way.
    pub fn set_hiz(&self, on: bool) {
        self.lock().hiz = on;
    }

    /// Sets the share of the screen above which a candidate's box is not rastered (its section is drawn first); see [`cull::HIZ_SCREEN_SHARE`]. A small picture
    /// needs a larger one.
    pub fn set_hiz_share(&self, share: f32) {
        self.lock().hiz_share = share;
    }

    /// Tests: the control words and commands of the last finished pass of `(slot, layer)` are kept in host memory from now on.
    pub fn set_gpu_readback(&self, on: bool) -> Result<(), VkError> {
        match self.lock().gpu.as_mut() {
            Some(g) => g.set_readback(on),
            None => Ok(()),
        }
    }

    /// Tests: the section table as the CPU keeps it (up to the highest slot in use), the ready nodes and the slot count.
    pub fn debug_snapshot(&self) -> (Vec<[u32; ENTRY_WORDS]>, NodeSet, u32) {
        let g = self.lock();
        let mut table = g.shadow.clone();
        table.resize(g.next_slot as usize, [0; ENTRY_WORDS]);
        (table, g.nodes.clone(), g.next_slot)
    }

    /// Tests: the control words and commands of the last finished pass of `(slot, layer)` (needs [`LodRenderer::set_gpu_readback`]).
    pub fn gpu_pass(&self, slot: usize, layer: usize) -> Option<(Vec<u32>, Vec<[u32; 4]>)> {
        self.lock().gpu.as_ref()?.read_full(slot, layer)
    }

    /// Fills the GPU-counted fields of `stats` from the last finished pass of `(slot, layer)` (the numbers a frame's `record` returns are the ones of
    /// the frame that used the slot before).
    pub fn refresh_stats(&self, slot: usize, layer: usize, stats: &mut LodStats) {
        let g = self.lock();
        // (a pass that was not prepared in the newest frame, e.g. nothing was resident, left nothing to read)
        if g.plans[slot % FRAME_SLOTS][layer.min(1)].serial != g.serial {
            return;
        }
        if let (true, Some(gpu)) = (g.gpu_on, g.gpu.as_ref()) {
            let (tested, visible, quads, quads_all, cand, cand_drawn) = gpu.read_stats(slot, layer);
            stats.sections = tested;
            stats.drawn = visible;
            stats.culled = tested.saturating_sub(visible);
            stats.quads = quads as u64;
            stats.quads_all = quads_all as u64;
            stats.hiz = g.plans[slot % FRAME_SLOTS][layer.min(1)].hiz;
            stats.hiz_candidates = cand;
            stats.hiz_hidden = cand.saturating_sub(cand_drawn);
        }
    }

    /// The GPU-driven selection of one pass: records the table's changes and the compute passes into `cmd`, which must be **outside** a rendering scope
    /// (the frame's upload command buffer). Does nothing on the CPU path. The draws of [`LodRenderer::record`] with the same `slot`, `serial` and layer
    /// (in the same frame) use what this made; a pass that was not prepared draws nothing.
    ///
    /// `hiz`: the caller will give [`LodRenderer::record`] a [`Scope`], so the opaque layer may be drawn in two phases (LOD-G1).
    pub fn prepare(&self, cmd: vk::CommandBuffer, slot: usize, serial: u64, p: &DrawParams<'_>, hiz: bool) -> Result<(), VkError> {
        self.lock().prepare(cmd, slot, serial, p, hiz)
    }

    /// Records one pass into `cmd`, which must be inside a rendering scope with colour of `color_format` / `samples` and the reverse-Z depth
    /// (`crate::frame::DEPTH_FORMAT`). `slot` is the frame slot, `serial` the frame's number, `atlas` the game's atlas view and a number that changes
    /// when the image is replaced (`Terrain::atlas_view`). Draws nothing until the tables and the atlas are there.
    #[allow(clippy::too_many_arguments)]
    pub fn record(
        &self,
        cmd: vk::CommandBuffer,
        slot: usize,
        serial: u64,
        extent: vk::Extent2D,
        color_format: vk::Format,
        samples: vk::SampleCountFlags,
        p: &DrawParams<'_>,
        atlas: Option<(vk::ImageView, u64)>,
        scope: Option<&Scope<'_>>,
    ) -> Result<LodStats, VkError> {
        self.lock().record(cmd, slot, serial, extent, color_format, samples, p, atlas, scope)
    }

    /// [`LodRenderer::prepare`] in the frame's upload command buffer, then [`LodRenderer::record`] inside the emulator's frame.
    pub fn draw_in_frame(&self, nf: &crate::emu::NativeFrame<'_>, p: &DrawParams<'_>, atlas: Option<(vk::ImageView, u64)>) -> LodStats {
        if let Err(e) = self.prepare(nf.upload_cmd, nf.target.slot, nf.serial, p, true) {
            eprintln!("[render-vk] lod: the selection could not be recorded: {e}");
            return LodStats::default();
        }
        let scope = Scope { end: &|| nf.end_scope(), resume: &|| nf.resume_scope() };
        match self.record(nf.cmd, nf.target.slot, nf.serial, nf.target.extent, nf.target.color_format, nf.target.samples, p, atlas, Some(&scope)) {
            Ok(s) => {
                // (the frame log's counters, `main.rs`: the opaque layer's pass)
                if p.layer == 0 {
                    use std::sync::atomic::Ordering::Relaxed;
                    LOG_QUADS[0].store(s.resident_quads, Relaxed);
                    LOG_QUADS[1].store(s.quads, Relaxed);
                    LOG_QUADS[2].store(s.quads_all, Relaxed);
                }
                s
            }
            Err(e) => {
                eprintln!("[render-vk] lod: the pass could not be recorded: {e}");
                LodStats::default()
            }
        }
    }
}

impl Inner {
    /// Slice 5 (texture filter match): the Chebyshev distance from the camera up to which the distant terrain is point-sampled like the real terrain when that has no mip levels:
    /// the real chunks' radius plus the plants' band, so the seam, the cards and the filter all change in one stretch. Not tied to Distant Plants; 0 without a cover. `MC_LOD_POINT=0` turns it off.
    fn point_end(&self, cam: (f64, f64, f64)) -> f32 {
        // (no cover, no seam: there is nothing to match, the usual tiers)
        if self.select.cover.is_none() || std::env::var_os("MC_LOD_POINT").is_some_and(|v| v == "0") {
            0.0
        } else {
            look::band(self.select.cover, cam.0, cam.2).1
        }
    }

    /// L5 (`mc_lod::zoom`, docs/extensions/lod/ZOOM.md): the plan's selection with the focal length of this frame: the plan's (the base rule's) times the
    /// zoom factor of the frame's projection (`proj[5]` = 1 / tan(fov / 2)). Exactly the plan's at every normal field of view (the factor is 1 up to a
    /// 1.25x narrowing) and with `MC_LOD_ZOOM=0`. The walk, the level morph and the thin dither read this one ([`Inner::walk_select`]), so the switch
    /// distances, the morph bands and the dither bands follow a zoom glide frame by frame; a finer node is drawn only where the plan made it ready.
    fn frame_select(&self, proj: &[f32; 16]) -> Selection {
        let mut s = self.select;
        s.too_coarse_focal_px = 0.0;
        if mc_lod::zoom::enabled() {
            let f = mc_lod::zoom::factor_of_proj(f64::from(proj[5]));
            if f > 1.0 {
                s = s.zoomed(f);
            }
        }
        s
    }

    /// Level hysteresis (LOD-FIX-C): moves the walk's camera along with the real one ([`cull::leash_step`]) and returns its offset from it (x, z). Both passes of a
    /// frame and the CPU path call it with the same camera and get the same answer. `MC_LOD_HYST=0` turns it off (a zero offset).
    fn walk_offset(&self, cam: (f64, f64, f64)) -> [f32; 2] {
        if std::env::var_os("MC_LOD_HYST").is_some_and(|v| v == "0") {
            self.walk_cam.set(None);
            return [0.0; 2];
        }
        let w = cull::leash_step(self.walk_cam.get(), [cam.0, cam.2]);
        self.walk_cam.set(Some(w));
        [(w[0] - cam.0) as f32, (w[1] - cam.2) as f32]
    }

    /// V2 thin dither: the selection the walk runs with this frame: the frame's ([`Inner::frame_select`], L5), with the dither off for `MC_LOD_DITHER=0` (the
    /// cull's roles and the fragment lanes both follow this one selection, so they never disagree).
    fn walk_select(&self, proj: &[f32; 16]) -> Selection {
        let s = self.frame_select(proj);
        let cell = dither_cell_px().is_some();
        // (LOD-FIX-D: the birth fade is on whatever the shelved distance band says; it needs the pattern's lanes, so `MC_LOD_DITHER=0` (the hard switch) has none; the
        // water layer has none: `CullPass::to_bytes`)
        // (V2-6: the level crossfade follows the Level Blend slider: 0 = the hard switch, the selection without the dither)
        let band = self.band_e > 1.0;
        Selection {
            dither: s.dither && cell && band,
            band_start: if band { 1.0 / self.band_e } else { s.band_start },
            birth_ms: if cell && s.enabled && self.birth_gate && band { s.birth_ms } else { 0 },
            now_ms: self.now_ms(),
            ..s
        }
    }

    /// LOD-FIX-D: the clock of the birth fade, ms (nodes are stamped with it when they become ready).
    fn now_ms(&self) -> u32 {
        self.test_clock.unwrap_or_else(|| self.start.elapsed().as_millis() as u32)
    }

    /// V2 level morph: the lanes of a frame, from the frame's selection (the numbers the GPU walk selects levels with, [`Inner::walk_select`]) and the camera;
    /// off without a plan.
    fn morph_lanes(&self, cam: (f64, f64, f64), sel: &Selection) -> look::MorphLanes {
        if !sel.enabled {
            return look::MorphLanes::OFF;
        }
        let mut l = look::morph_lanes(sel.quality_px, sel.focal_px, sel.top_level, sel.cover, cam.0, cam.2);
        if morph_disabled() {
            // (no vertex moves; the cover stays: the thin dither's guard reads it)
            l.sel[3] = 0.0;
        }
        l
    }

    /// V2 thin dither: the lanes of a frame, from the frame's selection ([`Inner::walk_select`]) and the camera's matrices over the draw's extent; off without a
    /// plan or with the dither off.
    fn dither_lanes(&self, p: &DrawParams<'_>, extent: vk::Extent2D, sel: &Selection) -> look::DitherLanes {
        match dither_cell_px() {
            Some(cell) if sel.enabled && (sel.dither || sel.birth_ms > 0) => {
                let mut l = look::dither_lanes(sel.quality_px, sel.focal_px, &p.proj, &p.model_view, [extent.width, extent.height], cell);
                l.sel[3] = self.dither_offset;
                l.sel[1] = sel.band_start;
                if !sel.dither {
                    // (the birth fade only: the pattern without the distance band)
                    l.sel[1] = 0.0;
                }
                l
            }
            _ => look::DitherLanes::OFF,
        }
    }

    /// Slice 5: the plants' band for a camera: the Chebyshev distances (blocks from the camera) where the cards start to fade and where they are gone, `(0, 0)` when Distant
    /// Plants is off (`MC_LOD_PLANTS=0` switches them off whatever the option says: development A/B). The cull drops a section's cards beyond the second.
    /// With the level morph on the band ends where the morph starts ([`look::band_under_morph`]): cards are never lifted with the ground.
    fn card_band(&self, cam: (f64, f64, f64), sel: &Selection) -> (f32, f32) {
        if self.plants && !plants_disabled() {
            let b = look::band(self.select.cover, cam.0, cam.2);
            if sel.enabled && !morph_disabled() {
                look::band_under_morph(b, sel.quality_px, sel.focal_px)
            } else {
                b
            }
        } else {
            (0.0, 0.0)
        }
    }

    fn init(&mut self) -> Result<(), VkError> {
        let d = self.device.raw().clone();
        let both = vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT;
        let storage = |binding: u32| {
            vk::DescriptorSetLayoutBinding::default().binding(binding).descriptor_type(vk::DescriptorType::STORAGE_BUFFER).descriptor_count(1).stage_flags(vk::ShaderStageFlags::FRAGMENT)
        };
        let bindings = [
            vk::DescriptorSetLayoutBinding::default().binding(0).descriptor_type(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC).descriptor_count(1).stage_flags(both),
            storage(1),
            storage(2),
            storage(3),
            // (LK-4: the tint clipmap)
            // (the tile array, LK-2; its view is a 2D array)
            vk::DescriptorSetLayoutBinding::default().binding(4).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).descriptor_count(1).stage_flags(vk::ShaderStageFlags::FRAGMENT),
            // (the section table, read by the vertex shader of the indirect path)
            vk::DescriptorSetLayoutBinding::default().binding(5).descriptor_type(vk::DescriptorType::STORAGE_BUFFER).descriptor_count(1).stage_flags(vk::ShaderStageFlags::VERTEX),
            // (the samplers: 6 nearest, 7 trilinear + anisotropy)
            vk::DescriptorSetLayoutBinding::default().binding(6).descriptor_type(vk::DescriptorType::SAMPLER).descriptor_count(1).stage_flags(vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default().binding(7).descriptor_type(vk::DescriptorType::SAMPLER).descriptor_count(1).stage_flags(vk::ShaderStageFlags::FRAGMENT),
            storage(8),
            // (LK-5: the side data, read by the fragment shader)
            storage(9),
        ];
        self.set_layout = unsafe { d.create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings), None) }.ctx("vkCreateDescriptorSetLayout")?;
        let layouts = [self.set_layout];
        let ranges = [vk::PushConstantRange::default().stage_flags(both).offset(0).size(32)];
        self.layout = unsafe { d.create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default().set_layouts(&layouts).push_constant_ranges(&ranges), None) }.ctx("vkCreatePipelineLayout")?;
        let sizes = [
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC).descriptor_count(1),
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::STORAGE_BUFFER).descriptor_count(6),
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::SAMPLED_IMAGE).descriptor_count(1),
            vk::DescriptorPoolSize::default().ty(vk::DescriptorType::SAMPLER).descriptor_count(2),
        ];
        self.pool = unsafe { d.create_descriptor_pool(&vk::DescriptorPoolCreateInfo::default().max_sets(1).pool_sizes(&sizes), None) }.ctx("vkCreateDescriptorPool")?;
        self.set = unsafe { d.allocate_descriptor_sets(&vk::DescriptorSetAllocateInfo::default().descriptor_pool(self.pool).set_layouts(&layouts)) }.ctx("vkAllocateDescriptorSets")?[0];
        let ub = [vk::DescriptorBufferInfo::default().buffer(self.uniform.buffer).offset(0).range(UNIFORM_SIZE as u64)];
        let fb = [vk::DescriptorBufferInfo::default().buffer(self.tiles.buffer).offset(0).range((MAX_TILES * 16) as u64)];
        let fc = [vk::DescriptorBufferInfo::default().buffer(self.faces.buffer).offset(0).range((FACE_ENTRIES * 4) as u64)];
        let ft = [vk::DescriptorBufferInfo::default().buffer(self.tints.buffer).offset(0).range((TINT_ENTRIES * 4) as u64)];
        // (without the GPU path the table binding points at a small buffer the vertex shader of the direct path never reads)
        let table_buffer = match &self.gpu {
            Some(g) => g.table.buffer,
            None => self.tints.buffer,
        };
        let sd = [vk::DescriptorBufferInfo::default().buffer(self.side.buffer).offset(0).range(self.side_alloc.words() as u64 * 4)];
        let tc = [vk::DescriptorBufferInfo::default().buffer(self.clip.buffer).offset(0).range((TINT_CLIP_WORDS * 4) as u64)];
        let ts = [vk::DescriptorBufferInfo::default().buffer(table_buffer).offset(0).range(if self.gpu.is_some() { (MAX_SECTIONS * cull::ENTRY_BYTES) as u64 } else { (TINT_ENTRIES * 4) as u64 })];
        let (point, tri) = tiles::make_samplers(&self.device)?;
        self.samplers = [point, tri];
        let sp = [vk::DescriptorImageInfo::default().sampler(point)];
        let st = [vk::DescriptorImageInfo::default().sampler(tri)];
        let writes = [
            vk::WriteDescriptorSet::default().dst_set(self.set).dst_binding(6).descriptor_type(vk::DescriptorType::SAMPLER).image_info(&sp),
            vk::WriteDescriptorSet::default().dst_set(self.set).dst_binding(7).descriptor_type(vk::DescriptorType::SAMPLER).image_info(&st),
            vk::WriteDescriptorSet::default().dst_set(self.set).dst_binding(0).descriptor_type(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC).buffer_info(&ub),
            vk::WriteDescriptorSet::default().dst_set(self.set).dst_binding(1).descriptor_type(vk::DescriptorType::STORAGE_BUFFER).buffer_info(&fb),
            vk::WriteDescriptorSet::default().dst_set(self.set).dst_binding(2).descriptor_type(vk::DescriptorType::STORAGE_BUFFER).buffer_info(&fc),
            vk::WriteDescriptorSet::default().dst_set(self.set).dst_binding(3).descriptor_type(vk::DescriptorType::STORAGE_BUFFER).buffer_info(&ft),
            vk::WriteDescriptorSet::default().dst_set(self.set).dst_binding(5).descriptor_type(vk::DescriptorType::STORAGE_BUFFER).buffer_info(&ts),
            vk::WriteDescriptorSet::default().dst_set(self.set).dst_binding(8).descriptor_type(vk::DescriptorType::STORAGE_BUFFER).buffer_info(&tc),
            vk::WriteDescriptorSet::default().dst_set(self.set).dst_binding(9).descriptor_type(vk::DescriptorType::STORAGE_BUFFER).buffer_info(&sd),
        ];
        unsafe { d.update_descriptor_sets(&writes, &[]) };
        // (white texels and origins 0 until the client's first rows arrive)
        let mut init = vec![0xFFu8; TINT_CLIP_WORDS * 4];
        init[..64].fill(0);
        self.clip.write(0, &init)?;
        Ok(())
    }

    fn set_tables(&mut self, t: &Tables) -> Result<(), VkError> {
        // (the face table is one buffer for all frames: the device is idle before it is rewritten, a frame in flight may still read it)
        unsafe {
            let _ = self.device.raw().device_wait_idle();
        }
        let mut faces: Vec<u8> = t.faces.iter().take(FACE_ENTRIES).flat_map(|w| w.to_le_bytes()).collect();
        faces.resize(FACE_ENTRIES * 4, 0);
        self.faces.write(0, &faces)?;
        // LK-2: the tile array first (a layer is a tile; tiles past the device's layer limit draw their mean colour: edge 0)
        let max_layers = self.device.instance().caps().limits.max_image_array_layers.max(1);
        let layers = (t.tiles.len().min(MAX_TILES) as u32).clamp(1, max_layers);
        self.set_tile_images(t, layers)?;
        let mut tiles: Vec<u8> = t
            .tiles
            .iter()
            .take(MAX_TILES)
            .enumerate()
            .flat_map(|(i, v)| {
                let mut v = *v;
                if i as u32 >= layers || t.images.get(i).is_none_or(|c| c.is_empty()) {
                    v[1] = 0;
                }
                v.into_iter().flat_map(|w| w.to_le_bytes())
            })
            .collect();
        tiles.resize(MAX_TILES * 16, 0);
        self.tiles.write(0, &tiles)?;
        let mut tints: Vec<u8> = t.tints.iter().take(TINT_ENTRIES).flat_map(|w| w.to_le_bytes()).collect();
        tints.resize(TINT_ENTRIES * 4, 0);
        self.tints.write(0, &tints)?;
        self.tables_ready = true;
        Ok(())
    }

    /// Makes the tile array of the tables (the device is idle first: a frame in flight may sample the old one) and points the descriptor at it.
    fn set_tile_images(&mut self, t: &Tables, layers: u32) -> Result<(), VkError> {
        unsafe {
            let _ = self.device.raw().device_wait_idle();
        }
        self.pending_layers.clear();
        self.tile_array = None;
        let array = tiles::TileArray::new(&self.device, t.tile_edge, layers, &t.images)?;
        let image = [vk::DescriptorImageInfo::default().image_view(array.view).image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let write = vk::WriteDescriptorSet::default().dst_set(self.set).dst_binding(4).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).image_info(&image);
        unsafe { self.device.raw().update_descriptor_sets(&[write], &[]) };
        self.tile_array = Some(array);
        if self.layer_stage.is_empty() {
            for _ in 0..FRAME_SLOTS {
                self.layer_stage.push(HostBuffer::new(&self.device, LAYER_STAGE_BYTES, vk::BufferUsageFlags::TRANSFER_SRC, MemoryLocation::CpuToGpu, "lod tile layer staging")?);
            }
        }
        Ok(())
    }

    /// Records the rewrites of animated layers that wait (`set_tile_layer`) into the frame's upload command buffer (outside a rendering scope).
    fn apply_pending_layers(&mut self, cmd: vk::CommandBuffer, slot: usize) {
        if self.pending_layers.is_empty() {
            return;
        }
        let pending = std::mem::take(&mut self.pending_layers);
        let (Some(array), Some(stage)) = (self.tile_array.as_ref(), self.layer_stage.get_mut(slot % FRAME_SLOTS)) else { return };
        let per = tiles::chain_bytes(array.edge);
        let mut bytes: Vec<u8> = Vec::new();
        let mut copies = Vec::new();
        for (layer, chain) in pending {
            let sizes_fit = chain.len() == array.levels as usize && chain.iter().enumerate().all(|(l, c)| c.len() == ((array.edge >> l).max(1) as usize).pow(2) * 4);
            if layer >= array.layers || !sizes_fit || (bytes.len() + per) as u64 > stage.size {
                continue;
            }
            copies.push((layer, bytes.len() as u64));
            for c in &chain {
                bytes.extend_from_slice(c);
            }
        }
        if copies.is_empty() || stage.write(0, &bytes).is_err() {
            return;
        }
        array.record_layers(cmd, stage.buffer, &copies);
    }

    /// LG-3: records the copies of the sections waiting for device-local arenas into the frame's upload command buffer (outside a rendering scope) and sets their
    /// table entries. The bytes go through this frame slot's staging buffer; what does not fit waits for the next call (the staging grows only for a section
    /// bigger than all of it).
    fn apply_pending_quads(&mut self, cmd: vk::CommandBuffer, slot: usize, serial: u64) {
        if self.pending_quads.is_empty() {
            return;
        }
        let fs = slot % FRAME_SLOTS;
        while self.quad_stage.len() < FRAME_SLOTS {
            match HostBuffer::new(&self.device, QUAD_STAGE_BYTES, vk::BufferUsageFlags::TRANSFER_SRC, MemoryLocation::CpuToGpu, "lod quad staging") {
                Ok(b) => self.quad_stage.push(b),
                Err(e) => {
                    eprintln!("[render-vk] lod: no staging memory for the quads: {e}");
                    return;
                }
            }
        }
        if self.quad_used[fs].0 != serial {
            self.quad_used[fs] = (serial, 0);
        }
        let mut off = self.quad_used[fs].1;
        let mut regions: Vec<(vk::Buffer, vk::BufferCopy)> = Vec::new();
        let mut taken = 0;
        let n = self.pending_quads.len();
        // (LOD-ATOMIC: the sections of a batch are taken together or not at all)
        while taken < n {
            let batch = self.pending_quads[taken].batch;
            let mut end = taken + 1;
            if batch != 0 {
                while end < n && self.pending_quads[end].batch == batch {
                    end += 1;
                }
            }
            let total: u64 = self.pending_quads[taken..end].iter().flat_map(|p| p.copies.iter()).map(|c| c.3.len() as u64).sum();
            if off + total > self.quad_stage[fs].size {
                if off != 0 || total <= self.quad_stage[fs].size {
                    break;
                }
                match HostBuffer::new(&self.device, total.next_power_of_two(), vk::BufferUsageFlags::TRANSFER_SRC, MemoryLocation::CpuToGpu, "lod quad staging") {
                    Ok(b) => self.quad_stage[fs] = b,
                    Err(e) => {
                        eprintln!("[render-vk] lod: no staging memory for the quads: {e}");
                        break;
                    }
                }
            }
            let mut ok = true;
            'copies: for p in &self.pending_quads[taken..end] {
                for (l, arena, dst, bytes) in &p.copies {
                    if self.quad_stage[fs].write(off, bytes).is_err() {
                        ok = false;
                        break 'copies;
                    }
                    if let Some(a) = self.layers[*l].arenas.get(*arena as usize) {
                        regions.push((a.buf.buffer(), vk::BufferCopy { src_offset: off, dst_offset: *dst, size: bytes.len() as u64 }));
                    }
                    off += bytes.len() as u64;
                }
            }
            if !ok {
                break;
            }
            taken = end;
        }
        self.quad_used[fs] = (serial, off);
        let done: Vec<PendingSec> = self.pending_quads.drain(..taken).collect();
        for p in done {
            // (LOD-ATOMIC: the replaced section goes in the same step as the new entry comes; the swap crossfade keeps it a while as a ghost)
            self.swap_in(p.slot, p.entry, p.old);
        }
        if regions.is_empty() {
            return;
        }
        regions.sort_by_key(|(b, r)| (vk::Handle::as_raw(*b), r.dst_offset));
        let d = self.device.raw();
        let src = self.quad_stage[fs].buffer;
        let mut i = 0;
        while i < regions.len() {
            let buf = regions[i].0;
            let n = regions[i..].iter().take_while(|(b, _)| *b == buf).count();
            let list: Vec<vk::BufferCopy> = regions[i..i + n].iter().map(|(_, r)| *r).collect();
            unsafe { d.cmd_copy_buffer(cmd, src, buf, &list) };
            i += n;
        }
        let visible = vk::MemoryBarrier::default().src_access_mask(vk::AccessFlags::TRANSFER_WRITE).dst_access_mask(vk::AccessFlags::VERTEX_ATTRIBUTE_READ);
        unsafe { d.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::TRANSFER, vk::PipelineStageFlags::VERTEX_INPUT, vk::DependencyFlags::empty(), &[visible], &[], &[]) };
    }

    /// Sets the entry of a section that replaces `old`: the old mesh is retired at once, or (the swap crossfade: the hierarchy walk on, Level Blend on, a slot to spare)
    /// kept as a ghost for the fade's length while the two entries carry complementary roles (`cull::swap_role`). Nothing but a replaced section ever fades:
    /// a section drawn for the first time appears at once.
    fn swap_in(&mut self, slot: u32, mut entry: [u32; ENTRY_WORDS], old: Option<Sec>) {
        let Some(o) = old else {
            self.set_entry(slot, entry);
            return;
        };
        let fade = self.select.birth_ms;
        let on = fade > 0 && self.select.enabled && self.birth_gate && self.band_e > 1.0 && dither_cell_px().is_some();
        let roomy = (self.next_slot as usize).saturating_sub(self.free_slots.len()) < cull::MAX_SECTIONS / 16 * 15;
        let ghost_row = self.shadow.get(o.slot as usize).copied().filter(|r| r[5] > 0 || r[7] > 0);
        let Some(mut row) = ghost_row.filter(|_| on && roomy) else {
            self.set_entry(slot, entry);
            self.retire(o);
            return;
        };
        let now = self.now_ms();
        entry[3] = cull::swap_mark(entry[3], cull::SWAP_NEW, now);
        self.set_entry(slot, entry);
        row[3] = cull::swap_mark(row[3], cull::SWAP_GHOST, now);
        self.set_entry(o.slot, row);
        self.ghosts.push(Ghost { sec: o, until: now.wrapping_add(fade + 48), new_slot: slot, stamp: now & cull::SWAP_STAMP_MASK });
    }

    /// Retires the ghosts whose fade is over (`all`: every one, for a clear): the old mesh goes and the new entry loses its swap flag.
    fn retire_ghosts(&mut self, all: bool) {
        if self.ghosts.is_empty() {
            return;
        }
        let now = self.now_ms();
        let (done, keep): (Vec<Ghost>, Vec<Ghost>) = std::mem::take(&mut self.ghosts).into_iter().partition(|g| all || now.wrapping_sub(g.until) as i32 >= 0);
        self.ghosts = keep;
        for g in done {
            if let Some(mut row) = self.shadow.get(g.new_slot as usize).copied() {
                if row[3] & cull::SWAP_FLAGS == cull::SWAP_NEW && (row[3] >> 12) & cull::SWAP_STAMP_MASK == g.stamp {
                    row[3] &= !cull::SWAP_FLAGS;
                    self.set_entry(g.new_slot, row);
                }
            }
            self.retire(g.sec);
        }
    }

    /// Marks a table slot changed (the next [`Inner::prepare`] copies it to the GPU).
    fn set_entry(&mut self, slot: u32, e: [u32; ENTRY_WORDS]) {
        let i = slot as usize;
        if self.shadow.len() <= i {
            self.shadow.resize(i + 1, [0; ENTRY_WORDS]);
            self.is_dirty.resize(i + 1, false);
        }
        self.shadow[i] = e;
        if !self.is_dirty[i] {
            self.is_dirty[i] = true;
            self.dirty.push(slot);
        }
    }

    fn remove(&mut self, key: u64) {
        self.side_wait.retain(|w| w.key != key);
        if let Some(i) = self.pending_quads.iter().position(|p| p.key == key) {
            if let Some(o) = self.pending_quads.remove(i).old {
                self.retire(o);
            }
        }
        if let Some(s) = self.sections.remove(&key) {
            self.retire(s);
        }
    }

    /// Gives a section's quad ranges, side range and table slot back (the ranges after the frames in flight).
    fn retire(&mut self, s: Sec) {
        for (l, part) in s.parts.iter().enumerate() {
            if part.count > 0 {
                self.layers[l].arenas[part.arena as usize].alloc.free_after(part.first, part.count, self.serial);
                self.layers[l].live[part.arena as usize] -= 1;
                self.resident_quads -= part.count as u64;
            }
        }
        if let Some((first, len)) = s.side {
            self.side_alloc.free_after(first, len, self.serial);
        }
        self.set_entry(s.slot, [0; ENTRY_WORDS]);
        self.free_slots.push(s.slot);
    }

    /// LOD-ATOMIC: the section a new upload of `key` replaces, taken out of the books but still drawn (the caller retires it when the new entry is set): the one that is
    /// visible, which is the pending upload's own `old` when the key is waiting for its copy (that pending upload is dropped).
    fn take_replaced(&mut self, key: u64) -> Option<Sec> {
        self.side_wait.retain(|w| w.key != key);
        if let Some(i) = self.pending_quads.iter().position(|p| p.key == key) {
            let p = self.pending_quads.remove(i);
            if let Some(unseen) = self.sections.remove(&key) {
                self.retire(unseen);
            }
            return p.old;
        }
        self.sections.remove(&key)
    }

    /// An upload that failed after it took the section it replaces: the old one goes too (as before the keep-until-replaced swap), and the key is reported.
    fn fail_upload(&mut self, key: u64, old: Option<Sec>, pre_side: Option<(u32, u32)>) -> bool {
        if let Some(o) = old {
            self.retire(o);
        }
        if let Some((first, len)) = pre_side {
            self.side_alloc.free_now(first, len);
        }
        self.dropped += 1;
        self.failed.push(key);
        false
    }

    /// Room for `len` quads in a layer: the first arena that has it, else a new arena while the layer's budget allows.
    fn alloc_part(&mut self, layer: usize, len: u32) -> Option<Part> {
        if len == 0 {
            return Some(Part::default());
        }
        let l = &mut self.layers[layer];
        for (i, a) in l.arenas.iter_mut().enumerate() {
            if let Some(first) = a.alloc.alloc(len) {
                return Some(Part { arena: i as u32, first, count: len });
            }
        }
        let quads = arena_quads(l.arenas.len()).max(len);
        if l.arenas.len() >= MAX_LAYER_ARENAS || l.capacity + quads as u64 > LAYER_QUADS[layer].max(len as u64) {
            return None;
        }
        let bytes = quads as u64 * QUAD_BYTES as u64;
        // (PKG-E: no new device-local arena past 90 % of the memory budget; the LOD keeps what it has. Without the extension nothing is capped)
        if self.arena_mode == ArenaMode::Device {
            if let Some(b) = self.device.memory_budget() {
                if !crate::device::lod_may_grow(b.used, b.budget, bytes) {
                    if !self.budget_logged {
                        self.budget_logged = true;
                        eprintln!("[render-vk] lod: no new quad arena of {} MiB: device memory {} of {} MiB is past {} % of the budget", bytes >> 20, b.used >> 20, b.budget >> 20, crate::device::LOD_BUDGET_PERCENT);
                    }
                    return None;
                }
            }
        }
        let made = match self.arena_mode {
            // (no device-local memory left: the arena is host memory, written directly)
            ArenaMode::Device => DeviceBuffer::new(&self.device, bytes, vk::BufferUsageFlags::VERTEX_BUFFER | vk::BufferUsageFlags::TRANSFER_DST, "lod quads").map(ArenaBuf::Device).or_else(|e| {
                eprintln!("[render-vk] lod: no device-local memory for a quad arena ({e}), using host memory");
                HostBuffer::new(&self.device, bytes, vk::BufferUsageFlags::VERTEX_BUFFER, MemoryLocation::CpuToGpu, "lod quads").map(ArenaBuf::Host)
            }),
            ArenaMode::Host => HostBuffer::new(&self.device, bytes, vk::BufferUsageFlags::VERTEX_BUFFER, MemoryLocation::CpuToGpu, "lod quads").map(ArenaBuf::Host),
            ArenaMode::Sysmem => HostBuffer::new(&self.device, bytes, vk::BufferUsageFlags::VERTEX_BUFFER, MemoryLocation::GpuToCpu, "lod quads").map(ArenaBuf::Host),
        };
        match made {
            Ok(buf) => {
                let flags = buf.flags();
                if self.arena_logged != Some(flags) {
                    // (one line for the first arena, another when a later one lands in a different kind of memory)
                    let caps = self.device.instance().caps();
                    eprintln!(
                        "[render-vk] lod: quad arena of {} MiB in {} memory ({}host visible), mode {:?}; device {} {}, rebar {}",
                        bytes >> 20,
                        if flags.contains(vk::MemoryPropertyFlags::DEVICE_LOCAL) { "device-local" } else { "system" },
                        if flags.contains(vk::MemoryPropertyFlags::HOST_VISIBLE) { "" } else { "not " },
                        self.arena_mode,
                        caps.device_name,
                        caps.device_type,
                        caps.memory.rebar
                    );
                    self.arena_logged = Some(flags);
                }
                let mut alloc = RangeAlloc::new(quads);
                let first = alloc.alloc(len).expect("a new arena fits the section");
                l.capacity += quads as u64;
                self.device.invalidate_memory_budget();
                l.arenas.push(Arena { buf, alloc });
                l.live.push(0);
                Some(Part { arena: l.arenas.len() as u32 - 1, first, count: len })
            }
            Err(e) => {
                eprintln!("[render-vk] lod: no memory for a quad arena: {e}");
                None
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn upload(&mut self, key: u64, origin: [i64; 3], level: u8, solid: &[[u32; 2]], water: &[[u32; 2]], occupancy: Option<&[u32; mc_lod::mesh::OCC_WORDS]>, light: Option<&[u8; mc_lod::mesh::LIGHT_CELLS]>) -> bool {
        if solid.is_empty() && water.is_empty() {
            self.remove(key);
            return true;
        }
        // (LOD-G6: the solid quads sorted by face, the offsets of the faces; the mesher emits them in that order already)
        let (solid, faces, skirts) = cull::face_layout(solid);
        // (LOD-SEAL: a buried section holds nothing but its seal walls; it is the first to go when the table is nearly full, so the sections with real faces keep their slots,
        // and it never takes a light plane or AO side data: a skirt carries its own light and is drawn without occlusion)
        let seal_only = water.is_empty() && !solid.is_empty() && solid.len() == skirts.iter().sum::<u32>() as usize;
        if seal_only && (self.next_slot as usize - self.free_slots.len()) >= MAX_SECTIONS / 8 * 7 {
            self.remove(key);
            return true;
        }
        // (LOD-SIDEBUF: a mesh that comes with a light plane was made with the plane's merge key (its quads do not carry the light of the faces they cover): without the
        // plane it would draw with a wrong light. So the plane is taken first; no slot: nothing changes, the key is reported and the caller meshes it with the light in the key)
        let mut pre_side = None;
        if let (false, false, Some(o), Some(l)) = (solid.is_empty(), seal_only, occupancy, light) {
            let first = if self.side_alloc.plane_free() { self.side_alloc.alloc_plane() } else { None };
            match first {
                Some(first) if self.write_side(first, o, Some(l)) => pre_side = Some((first, SIDE_LIGHT_SECTION_WORDS)),
                _ => {
                    self.no_plane_count += 1;
                    if self.no_plane_count.is_power_of_two() {
                        eprintln!("[render-vk] lod: no light-plane slot ({} planes live): {} near sections were meshed again without the plane so far", self.side_alloc.planes_live(), self.no_plane_count);
                    }
                    self.no_plane.push(key);
                    return false;
                }
            }
        }
        // (LOD-ATOMIC: the section this replaces stays drawn until the new entry is set)
        let mut old = self.take_replaced(key);
        let slot = match self.free_slots.pop() {
            Some(s) => s,
            None if (self.next_slot as usize) < MAX_SECTIONS => {
                self.next_slot += 1;
                self.next_slot - 1
            }
            None => {
                // (the table is full: the replaced section gives its slot up at once, as before the swap)
                if let Some(o) = old.take() {
                    self.retire(o);
                }
                match self.free_slots.pop() {
                    Some(s) => s,
                    None => return self.fail_upload(key, None, pre_side),
                }
            }
        };
        let Some(sp) = self.alloc_part(0, solid.len() as u32) else {
            self.free_slots.push(slot);
            return self.fail_upload(key, old, pre_side);
        };
        let Some(wp) = self.alloc_part(1, water.len() as u32) else {
            if sp.count > 0 {
                self.layers[0].arenas[sp.arena as usize].alloc.free_now(sp.first, sp.count);
            }
            self.free_slots.push(slot);
            return self.fail_upload(key, old, pre_side);
        };
        let mut copies = Vec::new();
        for (l, (part, quads)) in [(sp, &solid[..]), (wp, water)].into_iter().enumerate() {
            if part.count == 0 {
                continue;
            }
            let bytes = bytes_of(quads);
            let dst = part.first as u64 * QUAD_BYTES as u64;
            let arena = &mut self.layers[l].arenas[part.arena as usize];
            let ArenaBuf::Host(host) = &mut arena.buf else {
                copies.push((l, part.arena, dst, bytes));
                continue;
            };
            if let Err(e) = host.write(dst, &bytes) {
                eprintln!("[render-vk] lod: a section could not be written: {e}");
                for (k, p) in [sp, wp].into_iter().enumerate() {
                    if p.count > 0 {
                        self.layers[k].arenas[p.arena as usize].alloc.free_now(p.first, p.count);
                    }
                }
                self.free_slots.push(slot);
                return self.fail_upload(key, old, pre_side);
            }
        }
        for (l, part) in [sp, wp].into_iter().enumerate() {
            if part.count > 0 {
                self.layers[l].live[part.arena as usize] += 1;
                self.resident_quads += part.count as u64;
            }
        }
        let born = (self.start.elapsed().as_secs_f64() * 16.0) as u32;
        let side = pre_side.or_else(|| if solid.is_empty() || seal_only { None } else { occupancy.and_then(|o| self.alloc_side(key, o, level)) });
        let mut entry = cull::with_skirts(cull::pack_entry(origin, level, sp, wp, born, faces), skirts);
        if let Some((first, _)) = side {
            entry[cull::SIDE_WORD] = first;
        }
        if copies.is_empty() {
            self.swap_in(slot, entry, old);
        } else {
            self.pending_quads.push(PendingSec { key, slot, entry, copies, batch: self.cur_batch, old });
        }
        self.sections.insert(key, Sec { origin, level, slot, parts: [sp, wp], faces, skirts, side });
        true
    }

    /// LK-5: room for a section's occupancy in the side buffer, written (the flags word and the occupancy; the sections with a light plane took theirs before, in
    /// [`Inner::upload`]). None when the buffer is full or the write fails.
    /// LOD-FIX-C / P19-5: a full buffer no longer drops the occupancy silently (the section would draw with no AO at all, a visible unshaded patch): the side data of a
    /// coarser section is taken away instead ([`Inner::evict_side`]: the coarsest ones show the least AO), and only when no coarser one is left the section goes without,
    /// counted and logged.
    fn alloc_side(&mut self, key: u64, occupancy: &[u32; mc_lod::mesh::OCC_WORDS], level: u8) -> Option<(u32, u32)> {
        let Some(first) = self.side_alloc.alloc_occ() else {
            if self.evict_side(level) {
                // (the victim's range retires after the frames in flight; the newcomer's data goes in then: `fill_side_waiting`)
                self.side_wait.push(SideWait { key, level, since: self.serial, occupancy: Box::new(*occupancy) });
            } else {
                self.note_side_dropped(level);
            }
            return None;
        };
        self.write_side(first, occupancy, None).then_some((first, SIDE_SECTION_WORDS))
    }

    fn note_side_dropped(&mut self, level: u8) {
        self.side_dropped += 1;
        if self.side_dropped.is_power_of_two() {
            eprintln!("[render-vk] lod: the side buffer is full ({} of {} words, {} evicted): {} level-{level} sections drew without AO so far", self.side_alloc.live(), self.side_alloc.words(), self.side_evicted, self.side_dropped);
        }
    }

    /// Writes the flags word, the occupancy and (V2-5) the light plane of a section's side range; on a failure the (never published) range is given back.
    fn write_side(&mut self, first: u32, occupancy: &[u32; mc_lod::mesh::OCC_WORDS], light: Option<&[u8; mc_lod::mesh::LIGHT_CELLS]>) -> bool {
        let head = [SIDE_FLAG_OCC | if light.is_some() { SIDE_FLAG_LIGHT } else { 0 }];
        let words: Vec<u32> = light.map(|l| l.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect()).unwrap_or_default();
        let runs = [(first as u64 * 4, &head[..]), ((first as u64 + 1) * 4, &occupancy[..]), ((first as u64 + SIDE_SECTION_WORDS as u64) * 4, &words[..])];
        if let Err(e) = self.side.write_words(runs) {
            eprintln!("[render-vk] lod: the side data of a section could not be written: {e}");
            self.side_alloc.free_now(first, if light.is_some() { SIDE_LIGHT_SECTION_WORDS } else { SIDE_SECTION_WORDS });
            return false;
        }
        true
    }

    /// Sets the side word of a resident section's entry (a queued upload's too).
    fn set_side_word(&mut self, key: u64, slot: u32, word: u32) {
        if let Some(p) = self.pending_quads.iter_mut().find(|p| p.key == key) {
            p.entry[cull::SIDE_WORD] = word;
        } else if let Some(mut e) = self.shadow.get(slot as usize).copied() {
            e[cull::SIDE_WORD] = word;
            self.set_entry(slot, e);
        }
    }

    /// LOD-FIX-C: gives the sections that waited for a retiring range their side data (called after the allocator's `release_upto`). A section that is gone, replaced
    /// or already has data is forgotten; one that waited for [`SIDE_WAIT_SERIALS`] frames goes without AO (counted).
    fn fill_side_waiting(&mut self) {
        if self.side_wait.is_empty() {
            return;
        }
        for w in std::mem::take(&mut self.side_wait) {
            let Some(sec) = self.sections.get(&w.key) else { continue };
            if sec.level != w.level || sec.side.is_some() {
                continue;
            }
            let slot = sec.slot;
            match self.side_alloc.alloc_occ() {
                Some(first) => {
                    if self.write_side(first, &w.occupancy, None) {
                        if let Some(sec) = self.sections.get_mut(&w.key) {
                            sec.side = Some((first, SIDE_SECTION_WORDS));
                        }
                        self.set_side_word(w.key, slot, first);
                    }
                }
                None if self.serial.saturating_sub(w.since) > SIDE_WAIT_SERIALS => self.note_side_dropped(w.level),
                None => self.side_wait.push(w),
            }
        }
    }

    /// LOD-FIX-C / P19-5: frees the side data of the coarsest resident section that is coarser than `new_level` ([`pick_side_victim`]); false when there is none. The
    /// victim draws without AO from the next table copy on (its entry's side word is cleared, also in a queued upload). The range retires after the frames in
    /// flight like every other free (a frame still reading the victim's old entry never sees the newcomer's occupancy).
    fn evict_side(&mut self, new_level: u8) -> bool {
        // (only occupancy-only ranges: a plane's range returns to the plane region, no use for the newcomer's occupancy slot)
        let cands = self.sections.iter().filter(|(_, s)| s.side.is_some_and(|(_, len)| len == SIDE_SECTION_WORDS)).map(|(&k, s)| (k, s.level));
        let Some(victim) = pick_side_victim(cands, new_level) else { return false };
        let Some(sec) = self.sections.get_mut(&victim) else { return false };
        let Some((first, len)) = sec.side.take() else { return false };
        let slot = sec.slot;
        self.side_alloc.free_after(first, len, self.serial);
        self.set_side_word(victim, slot, cull::NO_SIDE);
        self.side_evicted += 1;
        true
    }

    fn stats(&self) -> LodStats {
        LodStats {
            resident: self.sections.len() as u32,
            resident_quads: self.resident_quads,
            side_words: self.side_alloc.live() as u64,
            side_planes: self.side_alloc.planes_live(),
            no_plane: self.no_plane_count,
            side_sections: self.sections.values().filter(|s| s.side.is_some()).count() as u32,
            side_evicted: self.side_evicted,
            side_dropped: self.side_dropped,
            arenas: (self.layers[0].arenas.len() + self.layers[1].arenas.len()) as u32,
            dropped_uploads: self.dropped,
            nodes_refused: self.nodes_refused,
            ..LodStats::default()
        }
    }

    fn pipeline(&mut self, color_format: vk::Format, samples: vk::SampleCountFlags, layer: usize, indirect: bool) -> Result<vk::Pipeline, VkError> {
        let key = (color_format.as_raw(), samples.as_raw(), layer, indirect);
        if let Some(p) = self.pipelines.get(&key) {
            return Ok(*p);
        }
        let d = self.device.raw().clone();
        // LK-3: into a multisampled target the opaque layer's foliage leaves as alpha-to-coverage (the terrain's F2 rule: no alpha test per pixel, the leaves' coverage
        // per sample); the other pixels of the layer write alpha 1, which covers every sample
        let a2c = layer == 0 && samples != vk::SampleCountFlags::TYPE_1;
        let stages = [
            vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::VERTEX).module(self.shader).name(if indirect { c"vs_indirect" } else { c"vs_main" }),
            vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::FRAGMENT).module(self.shader).name(if a2c { c"fs_a2c" } else { c"fs_main" }),
        ];
        let bindings = [vk::VertexInputBindingDescription::default().binding(0).stride(QUAD_BYTES as u32).input_rate(vk::VertexInputRate::INSTANCE)];
        let attributes = [vk::VertexInputAttributeDescription::default().location(0).binding(0).format(vk::Format::R32G32_UINT).offset(0)];
        let vertex_input = vk::PipelineVertexInputStateCreateInfo::default().vertex_binding_descriptions(&bindings).vertex_attribute_descriptions(&attributes);
        let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default().topology(vk::PrimitiveTopology::TRIANGLE_LIST);
        let viewport = vk::PipelineViewportStateCreateInfo::default().viewport_count(1).scissor_count(1);
        // (the viewport's negative height keeps GL's winding: counter-clockwise is front)
        let raster = vk::PipelineRasterizationStateCreateInfo::default()
            .polygon_mode(vk::PolygonMode::FILL)
            .cull_mode(vk::CullModeFlags::BACK) // (LK-1: the water too: a wall or the underside seen through a surface blended a second time)
            .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
            .line_width(1.0);
        let multisample = vk::PipelineMultisampleStateCreateInfo::default().rasterization_samples(samples).alpha_to_coverage_enable(a2c);
        // reverse-Z: GL's LEQUAL is GREATER_OR_EQUAL; the water does not write depth
        let depth_state = vk::PipelineDepthStencilStateCreateInfo::default().depth_test_enable(true).depth_write_enable(layer == 0).depth_compare_op(vk::CompareOp::GREATER_OR_EQUAL);
        let att = vk::PipelineColorBlendAttachmentState::default().color_write_mask(vk::ColorComponentFlags::RGBA);
        let blend_att = [if layer == 0 {
            att.blend_enable(false)
        } else {
            att.blend_enable(true)
                .src_color_blend_factor(vk::BlendFactor::SRC_ALPHA)
                .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
                .color_blend_op(vk::BlendOp::ADD)
                .src_alpha_blend_factor(vk::BlendFactor::SRC_ALPHA)
                .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
                .alpha_blend_op(vk::BlendOp::ADD)
        }];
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
        let p = unsafe { d.create_graphics_pipelines(self.device.pipeline_cache(), &pci, None) }.map_err(|(_, e)| VkError::Vk("vkCreateGraphicsPipelines", e))?[0];
        self.pipelines.insert(key, p);
        Ok(p)
    }

    /// Frees the ranges whose frames are done.
    fn release(&mut self, serial: u64) {
        // (monotonic: a deferred free's tag never falls)
        self.serial = self.serial.max(serial);
        let release = self.serial.saturating_sub(FRAMES_IN_FLIGHT);
        self.side_alloc.release_upto(release);
        self.fill_side_waiting();
        for l in &mut self.layers {
            for a in &mut l.arenas {
                a.alloc.release_upto(release);
            }
        }
    }

    fn gpu_active(&self) -> bool {
        self.gpu_on && self.gpu.is_some()
    }

    /// The table's changes since the last copy as staged copies (`BufferCopy` offsets relative to the frame slot's staging area), written into the staging.
    fn flush_table(&mut self, frame_slot: usize) -> Result<Vec<vk::BufferCopy>, VkError> {
        if self.dirty.is_empty() {
            return Ok(Vec::new());
        }
        self.dirty.sort_unstable();
        let mut copies: Vec<vk::BufferCopy> = Vec::new();
        let mut bytes: Vec<u8> = Vec::with_capacity(self.dirty.len() * cull::ENTRY_BYTES);
        let mut prev: Option<u32> = None;
        for &slot in &self.dirty {
            self.is_dirty[slot as usize] = false;
            match (prev, copies.last_mut()) {
                (Some(p), Some(c)) if p + 1 == slot => c.size += cull::ENTRY_BYTES as u64,
                _ => copies.push(vk::BufferCopy { src_offset: bytes.len() as u64, dst_offset: slot as u64 * cull::ENTRY_BYTES as u64, size: cull::ENTRY_BYTES as u64 }),
            }
            prev = Some(slot);
            bytes.extend(self.shadow[slot as usize].iter().flat_map(|w| w.to_le_bytes()));
        }
        self.dirty.clear();
        if let Some(g) = self.gpu.as_mut() {
            g.stage(frame_slot, 0, &bytes)?;
        }
        Ok(copies)
    }

    /// The ready-node cells changed since the last copy, as staged copies like [`Inner::flush_table`]'s.
    fn flush_nodes(&mut self, frame_slot: usize) -> Result<Vec<vk::BufferCopy>, VkError> {
        let cells = self.nodes.take_dirty();
        if cells.is_empty() {
            return Ok(Vec::new());
        }
        let mut copies: Vec<vk::BufferCopy> = Vec::new();
        let mut bytes: Vec<u8> = Vec::with_capacity(cells.len() * 12);
        let mut prev: Option<u32> = None;
        for (i, c) in &cells {
            match (prev, copies.last_mut()) {
                (Some(p), Some(r)) if p + 1 == *i => r.size += 12,
                _ => copies.push(vk::BufferCopy { src_offset: bytes.len() as u64, dst_offset: *i as u64 * 12, size: 12 }),
            }
            prev = Some(*i);
            bytes.extend(c.iter().flat_map(|w| w.to_le_bytes()));
        }
        if let Some(g) = self.gpu.as_mut() {
            g.stage_nodes(frame_slot, &bytes)?;
        }
        Ok(copies)
    }

    /// SESSION-AUDIT 1115: with no section left (LOD off, the Nether, a clear) the quad arenas that nothing holds any more (no live range, no free held back
    /// for a frame in flight) go: up to 320 MiB stay otherwise until the game quits. Only the trailing ones, so the indices of the others hold; the buffers are
    /// retired (freed once the frames that may read them are done). The next section makes a new arena, sized from the first again.
    fn trim_idle_arenas(&mut self) {
        if !self.sections.is_empty() {
            return;
        }
        for l in &mut self.layers {
            while l.live.last() == Some(&0) && l.arenas.last().is_some_and(|a| a.alloc.is_idle()) {
                let (Some(a), Some(_)) = (l.arenas.pop(), l.live.pop()) else { break };
                l.capacity = l.capacity.saturating_sub(a.alloc.capacity() as u64);
                let buf = a.buf;
                self.device.retire(move |_| drop(buf));
            }
        }
    }

    fn prepare(&mut self, cmd: vk::CommandBuffer, slot: usize, serial: u64, p: &DrawParams<'_>, hiz: bool) -> Result<(), VkError> {
        self.retire_ghosts(false);
        if self.sections.is_empty() && self.layers.iter().any(|l| !l.arenas.is_empty()) {
            self.release(serial);
            self.trim_idle_arenas();
        }
        self.apply_pending_layers(cmd, slot);
        self.apply_pending_quads(cmd, slot, serial);
        if !self.gpu_active() {
            return Ok(());
        }
        self.release(serial);
        if !self.tables_ready || self.sections.is_empty() {
            return Ok(());
        }
        let frame_slot = slot % FRAME_SLOTS;
        let layer = p.layer.min(1);
        // (the table is copied once a frame, with the first pass: the second pass of the frame must see the table the first one culled)
        let mut copies = Vec::new();
        let mut node_copies = Vec::new();
        if self.flushed_serial != serial {
            copies = self.flush_table(frame_slot)?;
            node_copies = self.flush_nodes(frame_slot)?;
            self.gpu_live = [self.layers[0].live.clone(), self.layers[1].live.clone()];
            self.flushed_serial = serial;
        }
        let frustum = Frustum::new(&p.proj, &p.model_view);
        let (cam_floor, cam_frac) = pass::split_camera(p.cam);
        let live = &self.gpu_live[layer];
        let segs = cull::segments(live);
        // LOD-G1: the opaque layer in two phases; a cut (the camera jumped, the range changed, the renderer was cleared) draws every section first
        let mut hiz_pass = cull::HizPass::default();
        if hiz && self.hiz && layer == 0 && self.gpu.as_ref().is_some_and(|g| g.hiz_capable()) {
            let cut = match self.hiz_last {
                Some((cam, range, epoch)) => {
                    let (dx, dy, dz) = (cam.0 - p.cam.0, cam.1 - p.cam.1, cam.2 - p.cam.2);
                    dx * dx + dy * dy + dz * dz > cull::HIZ_CUT_BLOCKS * cull::HIZ_CUT_BLOCKS || range != p.max_distance || epoch != self.hiz_epoch
                }
                None => true,
            };
            self.hiz_last = Some((p.cam, p.max_distance, self.hiz_epoch));
            hiz_pass = cull::HizPass { phase: 1, retest: cut || serial.is_multiple_of(cull::HIZ_RETEST_EVERY), cut, retest_boxes: false, share: self.hiz_share, clip: cull::reverse_z_clip(&p.proj, &p.model_view) };
        } else if layer == 0 {
            self.hiz_last = None;
        }
        let sel = self.walk_select(&p.proj);
        let walk_off = self.walk_offset(p.cam);
        let cull_pass = CullPass {
            planes: frustum.planes().map(|pl| pl.map(|v| v as f32)),
            cam_floor,
            cam_frac,
            slots: self.next_slot,
            layer: layer as u32,
            arenas: live.len().min(MAX_LAYER_ARENAS) as u32,
            max_distance: p.max_distance as f32,
            select: sel,
            segs,
            face_cull: self.face_cull,
            hiz: hiz_pass.clone(),
            card_range: self.card_band(p.cam, &sel).1,
            walk_off,
        };
        self.plans[frame_slot][layer] = Plan {
            serial,
            hiz: hiz_pass.phase == 1,
            retest: hiz_pass.retest,
            parts: live.iter().enumerate().take(MAX_LAYER_ARENAS).filter(|(_, &n)| n > 0).map(|(a, _)| (a as u32, segs[a][0], segs[a][1])).collect(),
        };
        if let Some(g) = self.gpu.as_mut() {
            g.record(cmd, frame_slot, layer, &copies, &node_copies, &cull_pass)?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn record(
        &mut self,
        cmd: vk::CommandBuffer,
        slot: usize,
        serial: u64,
        extent: vk::Extent2D,
        color_format: vk::Format,
        samples: vk::SampleCountFlags,
        p: &DrawParams<'_>,
        atlas: Option<(vk::ImageView, u64)>,
        scope: Option<&Scope<'_>>,
    ) -> Result<LodStats, VkError> {
        self.release(serial);
        let mut stats = self.stats();
        // (LK-2: the block textures are the tile array, not the game's atlas: `atlas` is no longer read)
        let _ = atlas;
        if !self.tables_ready || self.tile_array.is_none() || self.sections.is_empty() {
            return Ok(stats);
        }
        let layer = p.layer.min(1);
        let indirect = self.gpu_active();
        let pipeline = self.pipeline(color_format, samples, layer, indirect)?;
        let offset = ((slot % SLOTS) * 2 + layer) as u64 * UNIFORM_STRIDE;
        let sel = self.walk_select(&p.proj);
        let mut block = uniform_bytes_lanes(p, self.window, &self.mask, self.ring, self.ao, self.card_band(p.cam, &sel), self.point_end(p.cam), &self.morph_lanes(p.cam, &sel), &self.dither_lanes(p, extent, &sel));
        set_seam_lane(&mut block, self.seam);
        set_haze_lane(&mut block, self.haze);
        self.uniform.write(offset, &block)?;
        let full = vk::Rect2D { offset: vk::Offset2D { x: 0, y: 0 }, extent };
        let bind_common = |d: &ash::Device, layout: vk::PipelineLayout, set: vk::DescriptorSet| unsafe {
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, pipeline);
            // (a negative height flips y: the matrices are OpenGL's)
            d.cmd_set_viewport(cmd, 0, &[vk::Viewport { x: 0.0, y: extent.height as f32, width: extent.width as f32, height: -(extent.height as f32), min_depth: 0.0, max_depth: 1.0 }]);
            d.cmd_set_scissor(cmd, 0, &[full]);
            d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, layout, 0, &[set], &[offset as u32]);
        };
        if indirect {
            let frame_slot = slot % FRAME_SLOTS;
            let plan = self.plans[frame_slot][layer].clone();
            let g = self.gpu.as_ref().expect("the GPU path");
            let (tested, visible, quads, quads_all, cand, cand_drawn) = g.read_stats(frame_slot, layer);
            stats.sections = tested;
            stats.drawn = visible;
            stats.culled = tested.saturating_sub(visible);
            stats.quads = quads as u64;
            stats.quads_all = quads_all as u64;
            stats.hiz_candidates = cand;
            stats.hiz_hidden = cand.saturating_sub(cand_drawn);
            if plan.serial != serial || plan.parts.is_empty() || plan.parts.iter().any(|&(a, ..)| a as usize >= self.layers[layer].arenas.len()) {
                return Ok(stats);
            }
            let two_phase = plan.hiz && scope.is_some();
            stats.hiz = two_phase;
            let (cmds, ctl) = g.draw_buffers(frame_slot, layer, false);
            let d = self.device.raw();
            bind_common(d, self.layout, self.set);
            unsafe {
                for &(arena, base, n) in &plan.parts {
                    d.cmd_bind_vertex_buffers(cmd, 0, &[self.layers[layer].arenas[arena as usize].buf.buffer()], &[0]);
                    d.cmd_draw_indirect_count(cmd, cmds, base as u64 * cull::CMD_BYTES, ctl, (cull::CTL_TOTALS + arena as usize) as u64 * 4, n, cull::CMD_BYTES as u32);
                }
            }
            if plan.hiz {
                // (a first phase without a scope to break cannot be finished: `prepare` is only told `hiz` by the callers that give one)
                let Some(scope) = scope else {
                    eprintln!("[render-vk] lod: a two-phase pass was prepared but recorded without a scope; its candidates are not drawn");
                    return Ok(stats);
                };
                let g = self.gpu.as_mut().expect("the GPU path");
                // the candidates' boxes against the depth now in the frame, then the compute of the second phase between the halves of the scope
                g.record_boxes(cmd, frame_slot, layer, color_format, samples, false)?;
                (scope.end)();
                g.record_second(cmd, frame_slot, layer);
                (scope.resume)();
                bind_common(d, self.layout, self.set);
                let (cmds2, ctl2) = g.draw_buffers(frame_slot, layer, true);
                unsafe {
                    for &(arena, base, n) in &plan.parts {
                        d.cmd_bind_vertex_buffers(cmd, 0, &[self.layers[layer].arenas[arena as usize].buf.buffer()], &[0]);
                        d.cmd_draw_indirect_count(cmd, cmds2, base as u64 * cull::CMD_BYTES, ctl2, (cull::CTL_TOTALS + arena as usize) as u64 * 4, n, cull::CMD_BYTES as u32);
                    }
                }
                if plan.retest {
                    g.record_boxes(cmd, frame_slot, layer, color_format, samples, true)?;
                }
            }
            return Ok(stats);
        }
        // the CPU path: cull and order on the CPU, one instanced draw per section
        let frustum = Frustum::new(&p.proj, &p.model_view);
        let (cam_floor, cam_frac) = pass::split_camera(p.cam);
        let sel = self.walk_select(&p.proj);
        let walk_off = self.walk_offset(p.cam);
        let walk = CullPass {
            planes: [[0.0; 4]; 6],
            cam_floor,
            cam_frac,
            slots: 0,
            layer: layer as u32,
            arenas: 0,
            max_distance: p.max_distance as f32,
            select: sel,
            segs: [[0; 2]; MAX_LAYER_ARENAS],
            face_cull: self.face_cull,
            hiz: cull::HizPass::default(),
            card_range: self.card_band(p.cam, &sel).1,
            walk_off,
        };
        let max2 = p.max_distance * p.max_distance;
        let card_range = walk.card_range;
        let mut order = std::mem::take(&mut self.order);
        order.clear();
        // (the swap crossfade's ghosts are drawn with the sections; their pseudo keys come after every real one)
        let drawn = self.sections.iter().map(|(&k, s)| (k, s)).chain(self.ghosts.iter().enumerate().map(|(i, g)| (u64::MAX - i as u64, &g.sec)));
        for (key, s) in drawn {
            let part = s.parts[layer];
            if part.count == 0 || (!self.pending_quads.is_empty() && self.pending_quads.iter().any(|p| p.key == key)) {
                continue;
            }
            stats.sections += 1;
            let min = [s.origin[0] as f64 - p.cam.0, s.origin[1] as f64 - p.cam.1, s.origin[2] as f64 - p.cam.2];
            let size = s.size();
            let max = [min[0] + size, min[1] + size, min[2] + size];
            // (the horizontal distance to the box; the range is a circle on the ground)
            let dx = (min[0]).max(-max[0]).max(0.0);
            let dz = (min[2]).max(-max[2]).max(0.0);
            let d2 = dx * dx + dz * dz;
            if d2 > max2 || frustum.classify(min, max) == Class::Out {
                stats.culled += 1;
                continue;
            }
            // (the walk; V2 thin dither: the same roles as `cs_cull`, pushed in `Pc.info.w`)
            let role = if self.select.enabled {
                let meta = self.shadow.get(s.slot as usize).map_or(0, |e| e[3]);
                let base = walk.draw_role(&self.nodes, s.level as u32, (s.origin[0] >> (5 + s.level)) as i32, (s.origin[2] >> (5 + s.level)) as i32);
                match cull::swap_role(base, meta, if layer == 0 { sel.birth_ms } else { 0 }, sel.now_ms, layer == 1) {
                    Some(r) => r,
                    None => {
                        stats.culled += 1;
                        continue;
                    }
                }
            } else {
                0
            };
            let rel = [(s.origin[0] as f64 - p.cam.0) as f32, (s.origin[1] as f64 - p.cam.1) as f32, (s.origin[2] as f64 - p.cam.2) as f32];
            // (LOD-G6, the same rule as the GPU's: the faces that can face the camera; the water is drawn two-sided)
            let (runs, n) = if layer == 0 {
                let fmin = [min[0] as f32, min[1] as f32, min[2] as f32];
                let fmax = [max[0] as f32, max[1] as f32, max[2] as f32];
                let faces = if self.face_cull { cull::face_mask(fmin, fmax) } else { 63 };
                let cards = if card_range > 0.0 && dx.max(dz) <= card_range as f64 { cull::CARD_MASK } else { 0 };
                let mask = faces
                    | cards
                    | if s.skirts == [0; 4] {
                        0
                    } else {
                        cull::skirt_mask(s.skirts, faces, walk.skirt_sides(&self.nodes, s.level as u32, (s.origin[0] >> (5 + s.level)) as i32, (s.origin[2] >> (5 + s.level)) as i32))
                    };
                cull::face_runs(&s.faces, part.count, s.skirts, mask)
            } else {
                {
                    let mut one = [[0u32; 2]; cull::CMDS_PER_SECTION];
                    one[0] = [0, part.count];
                    (one, 1)
                }
            };
            if n == 0 {
                stats.culled += 1;
                continue;
            }
            let pc = [rel[0].to_bits(), rel[1].to_bits(), rel[2].to_bits(), ((1u64 << s.level) as f32).to_bits(), layer as u32, s.level as u32, s.side.map_or(cull::NO_SIDE, |(f, _)| f), role];
            order.push(DrawItem { d2, key, arena: part.arena, first: part.first, count: part.count, runs, n: n as u32, pc });
        }
        if layer == 0 {
            order.sort_by(|a, b| a.d2.total_cmp(&b.d2).then(a.key.cmp(&b.key)));
        } else {
            order.sort_by(|a, b| b.d2.total_cmp(&a.d2).then(a.key.cmp(&b.key)));
        }
        let d = self.device.raw();
        bind_common(d, self.layout, self.set);
        unsafe {
            let mut bound = u32::MAX;
            for it in &order {
                if bound != it.arena {
                    d.cmd_bind_vertex_buffers(cmd, 0, &[self.layers[layer].arenas[it.arena as usize].buf.buffer()], &[0]);
                    bound = it.arena;
                }
                let mut pc = [0u8; 32];
                for (i, w) in it.pc.iter().enumerate() {
                    pc[i * 4..i * 4 + 4].copy_from_slice(&w.to_le_bytes());
                }
                d.cmd_push_constants(cmd, self.layout, vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT, 0, &pc);
                let mut drawn = 0;
                for run in &it.runs[..it.n as usize] {
                    d.cmd_draw(cmd, 6, run[1], 0, it.first + run[0]);
                    drawn += run[1];
                }
                stats.drawn += 1;
                stats.quads += drawn as u64;
                stats.quads_all += it.count as u64;
            }
        }
        self.order = order;
        Ok(stats)
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        let d = self.device.raw().clone();
        unsafe {
            let _ = d.device_wait_idle();
            for (_, p) in self.pipelines.drain() {
                d.destroy_pipeline(p, None);
            }
            if self.pool != vk::DescriptorPool::null() {
                d.destroy_descriptor_pool(self.pool, None);
            }
            if self.layout != vk::PipelineLayout::null() {
                d.destroy_pipeline_layout(self.layout, None);
            }
            if self.set_layout != vk::DescriptorSetLayout::null() {
                d.destroy_descriptor_set_layout(self.set_layout, None);
            }
            d.destroy_shader_module(self.shader, None);
            for s in self.samplers {
                if s != vk::Sampler::null() {
                    d.destroy_sampler(s, None);
                }
            }
        }
        if let Some(g) = self.gpu.as_mut() {
            g.destroy();
        }
        // (the buffers go with the fields, after the device is idle)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// V2-6: the TAAU frame's dither offset: 0 without TAAU, in [0, 1) and spread over the range for consecutive frames.
    /// V2-6: the Level Blend percent as the band end, and the variable's override.
    #[test]
    fn the_level_blend_percent_sets_the_band_end() {
        assert_eq!(band_e_of(0, None), 1.0, "0 % = off");
        assert!((band_e_of(10, None) - 1.1).abs() < 1e-6 && (band_e_of(25, None) - 1.25).abs() < 1e-6);
        assert!((band_e_of(90, None) - 1.5).abs() < 1e-6, "capped at 50 %");
        assert_eq!(band_e_of(10, Some("0")), 1.0);
        assert!((band_e_of(0, Some("1.4")) - 1.4).abs() < 1e-5);
        assert!((band_e_of(10, Some("x")) - 1.1).abs() < 1e-6);
        assert!((cull::DITHER_E_MAX - band_e_of(10, None)).abs() < 1e-6, "the renderer's default is the slider's default");
    }

    #[test]
    fn the_dither_offset_is_0_without_taau_and_spreads_over_frames() {
        assert_eq!(dither_offset_of(None), 0.0);
        let v: Vec<f32> = (0..64u64).map(|n| dither_offset_of(Some(n + 1_000_000_000))).collect();
        assert!(v.iter().all(|x| (0.0..1.0).contains(x)), "{v:?}");
        for k in 0..8 {
            let lo = k as f32 / 8.0;
            assert!(v.iter().any(|&x| x >= lo && x < lo + 0.125), "every eighth of (0, 1) is hit within 64 frames: {k}");
        }
    }

    /// CPU audit 1123 #9: the copied mask and quads are the bytes the word-at-a-time loops wrote.
    #[test]
    fn the_bulk_copies_write_the_bytes_of_the_word_loops() {
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 11) as u32
        };
        let quads: Vec<[u32; 2]> = (0..37).map(|_| [next(), next()]).collect();
        let mut old = Vec::new();
        for q in &quads {
            old.extend_from_slice(&q[0].to_le_bytes());
            old.extend_from_slice(&q[1].to_le_bytes());
        }
        assert_eq!(bytes_of(&quads), old);
        assert!(bytes_of(&[]).is_empty());
        let lm = [0u32; 256];
        let p = DrawParams {
            layer: 0,
            cam: (1.5, 2.5, 3.5),
            proj: [0.0; 16],
            model_view: [0.0; 16],
            fog: Fog { mode: crate::terrain::pass::FogMode::Linear, start: 1.0, end: 2.0, density: 0.0, color: [0.1, 0.2, 0.3], radial: true },
            lightmap: &lm,
            max_distance: 100.0,
            mip_levels: 0,
        };
        for len in [0usize, 1, 700, MASK_WORDS, MASK_WORDS + 9] {
            let mask: Vec<u32> = (0..len).map(|_| next()).collect();
            let b = uniform_bytes(&p, [3, -4], &mask);
            assert_eq!(b.len(), UNIFORM_SIZE);
            let at = 128 + 16 * 9 + 1024;
            for i in 0..MASK_WORDS {
                let want = mask.get(i).copied().unwrap_or(0).to_le_bytes();
                assert_eq!(&b[at + i * 4..at + i * 4 + 4], &want, "len {len} word {i}");
            }
        }
    }

    #[test]
    fn the_spirv_has_the_magic_number_and_both_entry_points() {
        let w = lod_spirv();
        assert_eq!(w[0], 0x0723_0203);
        let bytes: Vec<u8> = w.iter().flat_map(|x| x.to_le_bytes()).collect();
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("vs_main") && text.contains("fs_main"));
    }

    #[test]
    fn the_uniform_block_has_the_size_the_shader_declares() {
        let lm = [0u32; 256];
        let p = DrawParams {
            layer: 0,
            cam: (1.5, 2.5, 3.5),
            proj: [0.0; 16],
            model_view: [0.0; 16],
            fog: Fog { mode: crate::terrain::pass::FogMode::Linear, start: 1.0, end: 2.0, density: 0.0, color: [0.1, 0.2, 0.3], radial: true },
            lightmap: &lm,
            max_distance: 100.0,
            mip_levels: 0,
        };
        let b = uniform_bytes(&p, [-5, 7], &new_mask());
        assert_eq!(b.len(), UNIFORM_SIZE);
        assert_eq!(UNIFORM_SIZE, 9488 + 128 + 32 + 64 + 16 + 128, "the fog curve's 8 vec4 follow the cover mask (L1 playtest 1115), then the level morph's two lanes and the thin dither's four (V2), then the seam lane (LOD-SEAM-WATER), then the atmosphere's eight (ATM-4)");
        // L1: the curve's points travel in the block with the curve mode (zeros otherwise)
        let at = UNIFORM_SIZE - ATMOS_BYTES - SEAM_BYTES - DITHER_BYTES - MORPH_BYTES - crate::fog_curve::PACKED_BYTES;
        assert!(b[at..].iter().all(|&x| x == 0));
        let curved = DrawParams { fog: Fog { mode: crate::terrain::pass::FogMode::Curve, ..p.fog }, ..p };
        let cb = uniform_bytes(&curved, [-5, 7], &new_mask());
        assert_eq!(&cb[at..at + crate::fog_curve::PACKED_BYTES], &crate::fog_curve::current().pack_bytes()[..]);
        // V2: the morph lanes follow the fog curve, the thin dither's lanes end the block; zeros unless given
        let mat = UNIFORM_SIZE - ATMOS_BYTES - SEAM_BYTES - DITHER_BYTES - MORPH_BYTES;
        assert!(b[mat..].iter().all(|&x| x == 0));
        let lanes = look::morph_lanes(2.0, 771.0, 5, Some([-512, -512, 512, 512]), 0.0, 0.0);
        let mb = uniform_bytes_morph(&p, [-5, 7], &new_mask(), false, false, (0.0, 0.0), 0.0, &lanes);
        assert_eq!(mb[..mat], b[..mat]);
        let lane = |i: usize| f32::from_le_bytes(mb[mat + 4 * i..mat + 4 * i + 4].try_into().unwrap());
        assert_eq!([lane(0), lane(1), lane(2), lane(3)], lanes.sel);
        assert_eq!([lane(4), lane(5), lane(6), lane(7)], lanes.cover);
        assert!(mb[mat + MORPH_BYTES..].iter().all(|&x| x == 0), "no dither lanes from uniform_bytes_morph");
        // (a GL perspective: the block's own matrices are zeros)
        let mut proj = [0.0f32; 16];
        (proj[0], proj[5], proj[10], proj[11], proj[14]) = (0.8, 1.4, -1.0, -1.0, -0.1);
        let ident: [f32; 16] = std::array::from_fn(|i| if i % 5 == 0 { 1.0 } else { 0.0 });
        let dl = look::dither_lanes(2.0, 771.0, &proj, &ident, [320, 180], 1.0);
        assert!(dl.sel[1] > 0.0, "the lanes are on: {dl:?}");
        let db = uniform_bytes_lanes(&p, [-5, 7], &new_mask(), false, false, (0.0, 0.0), 0.0, &lanes, &dl);
        assert_eq!(db[..mat + MORPH_BYTES], mb[..mat + MORPH_BYTES]);
        let dat = UNIFORM_SIZE - ATMOS_BYTES - SEAM_BYTES - DITHER_BYTES;
        let dlane = |i: usize| f32::from_le_bytes(db[dat + 4 * i..dat + 4 * i + 4].try_into().unwrap());
        let want: Vec<f32> = dl.sel.iter().chain(dl.ray0.iter()).chain(dl.rayx.iter()).chain(dl.rayy.iter()).copied().collect();
        assert_eq!((0..16).map(dlane).collect::<Vec<f32>>(), want);
        // LOD-SEAM-WATER: the seam lane ends the block, zeros until `set_seam_lane` writes the rect
        assert!(b[SEAM_OFFSET..SEAM_OFFSET + SEAM_BYTES].iter().all(|&x| x == 0));
        let mut sb = b.clone();
        set_seam_lane(&mut sb, None);
        assert_eq!(sb, b, "no rect: unchanged");
        set_seam_lane(&mut sb, Some([-32.0, -48.0, 96.0, 112.0]));
        let sl = |i: usize| f32::from_le_bytes(sb[SEAM_OFFSET + 4 * i..SEAM_OFFSET + 4 * i + 4].try_into().unwrap());
        assert_eq!([sl(0), sl(1), sl(2), sl(3)], [-32.0, -48.0, 96.0, 112.0]);
        assert_eq!(sb[..SEAM_OFFSET], b[..SEAM_OFFSET]);
        // LOD-HAZE: off writes nothing; on writes the strength into ray0.w only
        let mut hb = b.clone();
        set_haze_lane(&mut hb, false);
        assert_eq!(hb, b, "haze off: the block is untouched");
        set_haze_lane(&mut hb, true);
        let hat = UNIFORM_SIZE - ATMOS_BYTES - SEAM_BYTES - DITHER_BYTES + 28;
        assert_eq!(f32::from_le_bytes(hb[hat..hat + 4].try_into().unwrap()), look::HAZE_STRENGTH);
        assert_eq!(hb[..hat], b[..hat]);
        assert_eq!(hb[hat + 4..], b[hat + 4..]);
        // LK-5: the ambient occlusion lane follows the look lane (x = 1 with the option on; `MC_LOD_AO=0` is not set in the tests)
        let ao_at = 128 + 16 * 8;
        assert_eq!(f32::from_le_bytes(b[ao_at..ao_at + 4].try_into().unwrap()), 0.0);
        let on = uniform_bytes_look(&p, [-5, 7], &new_mask(), false, true, (0.0, 0.0), 0.0);
        assert_eq!(f32::from_le_bytes(on[ao_at..ao_at + 4].try_into().unwrap()), 1.0);
        assert_eq!(b[..ao_at], on[..ao_at]);
        assert_eq!(b[ao_at + 4..], on[ao_at + 4..]);
        // slice 5: the plants' band rides in the lane's y and z
        let cards = uniform_bytes_look(&p, [-5, 7], &new_mask(), false, false, (176.0, 208.0), 208.0);
        let at = |v: &[u8], i: usize| f32::from_le_bytes(v[ao_at + 4 * i..ao_at + 4 * i + 4].try_into().unwrap());
        assert_eq!((at(&cards, 1), at(&cards, 2), at(&cards, 3)), (176.0, 208.0, 208.0), "no mip levels: the point radius rides in w");
        let mipped = uniform_bytes_look(&DrawParams { mip_levels: 4, ..p }, [-5, 7], &new_mask(), false, false, (176.0, 208.0), 208.0);
        assert_eq!(at(&mipped, 3), 0.0, "with mip levels the terrain is filtered: no point radius");
        assert_eq!((at(&b, 1), at(&b, 2)), (0.0, 0.0), "off: no band");
        // the cull block (LOD-G1: the occlusion fields follow the arena segments)
        assert_eq!(cull::CULL_UNIFORM_BYTES, 560);
        assert_eq!(cull::CullPass { planes: [[0.0; 4]; 6], cam_floor: [0; 3], cam_frac: [0.0; 3], slots: 0, layer: 0, arenas: 0, max_distance: 1.0, select: Selection::default(), segs: [[0; 2]; MAX_LAYER_ARENAS], face_cull: true, hiz: cull::HizPass::default(), card_range: 0.0, walk_off: [0.0; 2] }.to_bytes().len(), 560);
        // the window lanes: after proj, mv, fog colour, fog, misc, cam
        let at = 128 + 16 * 6;
        assert_eq!(i32::from_le_bytes(b[at..at + 4].try_into().unwrap()), -5);
        assert_eq!(i32::from_le_bytes(b[at + 4..at + 8].try_into().unwrap()), 7);
        assert_eq!(i32::from_le_bytes(b[at + 8..at + 12].try_into().unwrap()), MASK_EDGE as i32);
        // the ring flag is the window block's last word, zero unless the ring is on (the block is otherwise the same, byte for byte)
        assert_eq!(i32::from_le_bytes(b[at + 12..at + 16].try_into().unwrap()), 0);
        let ring = uniform_bytes_ring(&p, [-5, 7], &new_mask(), true);
        assert_eq!(i32::from_le_bytes(ring[at + 12..at + 16].try_into().unwrap()), 1);
        assert_eq!(b[..at + 12], ring[..at + 12]);
        assert_eq!(b[at + 16..], ring[at + 16..]);
        // the camera lane holds the floored block position
        let at = 128 + 16 * 3;
        assert_eq!(f32::from_le_bytes(b[at..at + 4].try_into().unwrap()), 1.0);
    }

    #[test]
    fn a_full_side_buffer_gives_the_coarsest_sections_data_to_a_finer_one() {
        let cands = [(10u64, 1u8), (11, 3), (12, 3), (13, 0), (14, 2)];
        assert_eq!(pick_side_victim(cands.into_iter(), 0), Some(11), "the coarsest, ties by the smallest key");
        assert_eq!(pick_side_victim(cands.into_iter().rev(), 0), Some(11), "whatever the iteration order");
        assert_eq!(pick_side_victim(cands.into_iter(), 2), Some(11), "a level-2 newcomer takes from the level-3 ones");
        assert_eq!(pick_side_victim(cands.into_iter(), 3), None, "nothing coarser than level 3: the newcomer goes without, it never swaps with an equal");
        assert_eq!(pick_side_victim(std::iter::empty(), 0), None, "no section has side data");
        assert_eq!(pick_side_victim([(1u64, 0u8), (2, 0)].into_iter(), 0), None, "all as fine as the newcomer");
    }

    #[test]
    fn freeing_one_sections_side_range_leaves_room_for_the_next() {
        // the bookkeeping `evict_side` + `alloc_side` run: a full allocator, the victim's range freed after the frames in flight, the newcomer then gets exactly that range
        let mut a = RangeAlloc::new(3 * SIDE_SECTION_WORDS);
        let ranges: Vec<u32> = (0..3).map(|_| a.alloc(SIDE_SECTION_WORDS).unwrap()).collect();
        assert_eq!(a.alloc(SIDE_SECTION_WORDS), None, "full");
        a.free_after(ranges[1], SIDE_SECTION_WORDS, 7);
        assert_eq!(a.alloc(SIDE_SECTION_WORDS), None, "the victim's range is held back while frames in flight may read it");
        a.release_upto(6);
        assert_eq!(a.alloc(SIDE_SECTION_WORDS), None, "not yet retired");
        a.release_upto(7);
        assert_eq!(a.alloc(SIDE_SECTION_WORDS), Some(ranges[1]));
        assert_eq!(a.alloc(SIDE_SECTION_WORDS), None, "full again: one eviction, one newcomer");
        assert_eq!(a.live(), 3 * SIDE_SECTION_WORDS);
    }

    #[test]
    fn the_cover_rect_is_the_outer_edge_of_the_marked_columns() {
        let w = [-10, 20];
        let mut m = new_mask();
        assert_eq!(cover_rect(w, &m), None, "an empty mask (a disconnect, another dimension): no seam");
        mask_set(&mut m, w, -10, 20);
        assert_eq!(cover_rect(w, &m), Some([-160.0, 320.0, -144.0, 336.0]), "one column: its own 16 x 16");
        mask_set(&mut m, w, 3, 25);
        mask_set(&mut m, w, -2, 22);
        assert_eq!(cover_rect(w, &m), Some([-160.0, 320.0, 64.0, 416.0]), "the bounding box; holes inside it do not matter");
        mask_set(&mut m, w, -10 + MASK_EDGE as i32 - 1, 20 + MASK_EDGE as i32 - 1);
        let r = cover_rect(w, &m).unwrap();
        assert_eq!([r[2], r[3]], [((w[0] + MASK_EDGE as i32) * 16) as f32, ((w[1] + MASK_EDGE as i32) * 16) as f32], "the last bit of the window");
    }

    #[test]
    fn the_cover_mask_marks_chunks_inside_its_window_only() {
        let mut m = new_mask();
        let w = [-128, -128];
        mask_set(&mut m, w, 0, 0);
        mask_set(&mut m, w, -128, -128);
        mask_set(&mut m, w, 127, 127);
        mask_set(&mut m, w, 128, 0); // outside: ignored
        mask_set(&mut m, w, 0, -129);
        assert!(mask_get(&m, w, 0, 0) && mask_get(&m, w, -128, -128) && mask_get(&m, w, 127, 127));
        assert!(!mask_get(&m, w, 1, 0) && !mask_get(&m, w, 128, 0) && !mask_get(&m, w, 0, -129));
        assert_eq!(m.iter().map(|w| w.count_ones()).sum::<u32>(), 3);
    }

    /// L1: the distant terrain's fog function is the terrain's, text for text (the curve search), and the shared part is what `lod.wgsl` includes.
    #[test]
    fn the_distant_fog_curve_is_the_terrains_function() {
        let fn_text = |src: &str, name: &str| -> String {
            let src = src.replace("\r\n", "\n");
            let at = src.find(name).expect("the function");
            let body = &src[at..];
            let end = body.find("\n}\n").expect("its end");
            body[..end].to_string()
        };
        let terrain = include_str!("../../shaders/terrain.wgsl");
        let part = include_str!("../../shaders/parts/lod_fog.wgsl");
        assert_eq!(fn_text(terrain, "fn fog_curve_amount"), fn_text(part, "fn fog_curve_amount"));
        assert!(include_str!("../../shaders/lod.wgsl").contains("//#include \"parts/lod_fog.wgsl\""));
        // and the curve mode is drawn with it (it was linear)
        assert!(part.contains("mode == 4u") && part.contains("fog_curve_amount(d / end)"));
    }

    #[test]
    fn the_quad_bytes_are_little_endian_words() {
        let q = [[1u32, 2], [0x0403_0201, 5]];
        let b = bytes_of(&q);
        assert_eq!(b.len(), 16);
        assert_eq!(&b[8..12], &[1, 2, 3, 4]);
    }
}
