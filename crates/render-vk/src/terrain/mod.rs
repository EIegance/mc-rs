//! Native Vulkan terrain (slice VK9, `docs/CLIENT_PERF_VULKAN.md` D4): VulkanMod's design shaped for LOD.
//!
//! - `vertex`: the 28-byte section-relative vertex and the conversion from the mesher's batch (run on the meshing workers).
//! - `alloc`, `book`: the arena sub-allocator and the section / region / table-slot bookkeeping, without Vulkan (unit-tested).
//! - `audit`: the always-on audit (a section the game draws that the terrain cannot, found by its id / the book; healed by a new mesh).
//! - `octree`, `draw`: the draw list (VK10): the region octree's frustum culling, the facing buckets, the indirect commands and their ring.
//! - `gpucull`: the same decisions on the GPU (VK11): a compute pass writes the commands and the counts, `vkCmdDrawIndexedIndirectCount` draws them.
//! - `gpuorder`: the blended translucent pass on the GPU in the game's order (SOD-7): a prefix-sum compaction over the list.
//! - `dynlight`: the frame's dynamic lights (GFXFIX-3) and the section masks the vertex shader reads.
//! - `pass`: the maths from the game's GL matrices and fog to the shader's uniform block (reverse-Z depth).
//! - `renderer`: the Vulkan side, [`Terrain`]: arenas, staging, the section table, pipelines, the draws. It is a
//!   [`WorldPass`](crate::frame::WorldPass) of the frame loop.
//!
//! The client's `VkTerrainSink` (the `TerrainSink` of VK8) feeds it; where VK6's emulator draws the other passes of the frame, it calls the same
//! two `record_*` hooks at the position of the terrain pass.

/// RD80-CPU-3: whether the opaque layer's cut-out pass takes the GPU culling's list the solid pass made (on; off, or `MC_CP3_OFF=oplist`: made again for each
/// pass, as before). The picture is the same either way; `MC_GFX_DIFF=rd80_cpu3` and the A/B runs switch it.
static SHARE_OPAQUE_LIST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
static SHARED_LISTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn set_share_opaque_list(on: bool) {
    SHARE_OPAQUE_LIST.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn share_opaque_list() -> bool {
    static ENV_OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    SHARE_OPAQUE_LIST.load(std::sync::atomic::Ordering::Relaxed) && !*ENV_OFF.get_or_init(|| std::env::var("MC_CP3_OFF").is_ok_and(|v| v.split(',').any(|t| t.trim() == "oplist")))
}

/// How many opaque passes took the solid pass' list instead of making it.
pub fn shared_list_count() -> u64 {
    SHARED_LISTS.load(std::sync::atomic::Ordering::Relaxed)
}

pub mod alloc;
pub mod audit;
pub mod book;
pub mod check;
pub mod draw;
pub mod dynlight;
pub mod gpu;
pub mod gpucull;
pub mod gpuorder;
pub mod occlude;
pub mod octree;
pub mod pass;
pub mod renderer;
pub mod slab;
pub mod solid;
pub mod vertex;

pub use book::{region_of, set_world_y, world_y, RegionKey, SectionKey, LAYERS};
pub use dynlight::{DynLight, DynLights};
pub use pass::{AtlasTiles, Fog, FogMode, PassParams, MAX_BIG_TILES};
pub use occlude::{OccStats, OcclusionMode};
pub use renderer::{DrawOptions, DrawStats, Terrain, TerrainFilter, TerrainStats, GHOST};
pub use vertex::{compact, compact_layer, compact_with, CompactLayer, Facing};
