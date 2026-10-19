//! The GL backend the client registers while the Vulkan renderer runs. Since VK6 that is the fixed-function emulator (`emu`); this module
//! keeps the path the client calls (`render_vk::gl_stub::register`, feature `gl-stub`) and nothing else - the VK5 stub that ignored every
//! draw is gone.

pub use crate::emu::register;
