//! The Vulkan renderer backend (track `docs/CLIENT_PERF_VULKAN.md`). VK3 is the headless skeleton: a loader that may be absent (every
//! failure is a `VkError`), an instance with validation message counters, the physical-device pick, the capability probe (`Caps`,
//! baseline minimum and `Tier`), and an offscreen reverse-Z target with one WGSL-compiled pipeline. VK5 adds the shared device
//! (`device`), the frame loop (`frame`: swapchain or offscreen target, frames in flight, present modes, readback, GPU timestamps), its
//! pure decisions (`present`) and, with feature `gl-stub`, the GL backend the client registers (`gl_stub`). VK6 is the fixed-function
//! emulator behind it (`emu`).

pub mod caps;
pub mod device;
pub mod error;
pub mod frame;
pub mod emu;
#[cfg(feature = "gl-stub")]
pub mod gl_stub;
pub mod headless;
pub mod instance;
pub mod present;
pub mod shaders;

pub use caps::{Caps, Tier};
pub use device::Device;
pub use error::VkError;
pub use frame::{ClearColor, FrameClient, FrameCtx, Renderer, RendererInfo, RendererOptions, Stats};
pub use headless::{Frame, Headless, HeadlessOptions};
pub use instance::{choose_device, Instance};
pub use present::PresentWant;
pub use shaders::TriPush;
