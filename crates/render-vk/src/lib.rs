//! The Vulkan renderer backend (track `docs/CLIENT_PERF_VULKAN.md`). VK3 is the headless skeleton: a loader that may be absent (every
//! failure is a `VkError`), an instance with validation message counters, the physical-device pick, the capability probe (`Caps`,
//! baseline minimum and `Tier`), and an offscreen reverse-Z target with one WGSL-compiled pipeline. VK5 adds the shared device
//! (`device`), the frame loop (`frame`: swapchain or offscreen target, frames in flight, present modes, readback, GPU timestamps), its
//! pure decisions (`present`) and, with feature `gl-stub`, the GL backend the client registers (`gl_stub`). VK6 is the fixed-function
//! emulator behind it (`emu`). VK9 adds the native terrain (`terrain`): region arenas, compact vertices, a section table and per-section
//! draws, drawn through the frame's `WorldPass` hook.

pub mod atmos;
pub mod bindless;
pub mod depth;
pub mod caps;
pub mod device;
pub mod entities;
pub mod error;
pub mod frame;
pub mod frame_times;
pub mod emu;
pub mod fog_curve;
#[cfg(feature = "gl-stub")]
pub mod gl_stub;
pub mod hdr;
pub mod headless;
pub mod instance;
pub mod lod;
pub mod microbench;
pub mod particles;
pub mod pipeline_cache;
pub mod post;
pub mod present;
pub mod shaders;
pub mod studio;
pub mod terrain;
pub mod uma;

pub use caps::{Caps, Tier, TierRequest};
pub use device::Device;
pub use error::VkError;
pub use frame::{ClearColor, FrameClient, FrameCtx, PassTarget, Renderer, RendererInfo, RendererOptions, Stats, WorldPass};
pub use headless::{Frame, Headless, HeadlessOptions};
pub use instance::{choose_device, Instance};
pub use present::PresentWant;
pub use shaders::TriPush;

/// `MC_DEBUG_NO_FOG=1` (a measurement switch, LOWEND-FOG; not a setting): every pass draws without fog, so a bench can read what the fog costs on the GPU.
/// The picture changes (no fog at all); it is read once.
pub fn debug_no_fog() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("MC_DEBUG_NO_FOG").is_ok_and(|v| v.trim() == "1"))
}
