//! The Vulkan renderer backend (track `docs/CLIENT_PERF_VULKAN.md`). This is the headless skeleton (VK3): a loader that may be
//! absent (every failure is a `VkError`), an instance with validation message counters, the physical-device pick, the
//! capability probe (`Caps`, baseline minimum and `Tier`), and an offscreen reverse-Z target with one WGSL-compiled pipeline.
//! Nothing here depends on a window or on the rest of the game.

pub mod caps;
pub mod error;
pub mod headless;
pub mod instance;
pub mod shaders;

pub use caps::{Caps, Tier};
pub use error::VkError;
pub use headless::{Frame, Headless, HeadlessOptions};
pub use instance::{choose_device, Instance};
pub use shaders::TriPush;
