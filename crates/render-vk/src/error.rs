//! The error type of the crate. Every fallible call returns it; nothing in `render-vk` panics on a missing driver, a missing
//! feature or a Vulkan failure.

use ash::vk;

#[derive(Debug)]
pub enum VkError {
    /// The Vulkan loader (vulkan-1.dll / libvulkan.so) could not be opened.
    Load(String),
    /// A Vulkan call failed.
    Vk(&'static str, vk::Result),
    /// No physical device (or none with a graphics queue).
    NoDevice,
    /// `MC_VK_DEVICE` is not a usable index.
    BadDeviceIndex { requested: String, count: usize },
    /// Validation was requested, but `VK_LAYER_KHRONOS_validation` or `VK_EXT_debug_utils` is not installed.
    ValidationUnavailable(&'static str),
    /// The chosen device lacks something the caller needs.
    Missing(&'static str),
    /// This machine cannot run the renderer (the reason is the text): the client logs it and starts the GL renderer.
    Unsupported(String),
    /// No usable memory type / allocation failure.
    Alloc(String),
    /// The embedded SPIR-V is not usable.
    Shader(String),
}

impl std::fmt::Display for VkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VkError::Load(e) => write!(f, "cannot load the Vulkan loader: {e}"),
            VkError::Vk(what, r) => write!(f, "{what} failed: {r}"),
            VkError::NoDevice => write!(f, "no Vulkan device with a graphics queue"),
            VkError::BadDeviceIndex { requested, count } => {
                write!(f, "MC_VK_DEVICE={requested:?} is not an index below {count}")
            }
            VkError::ValidationUnavailable(what) => write!(f, "validation requested but {what} is not available"),
            VkError::Missing(what) => write!(f, "the device does not support {what}"),
            VkError::Unsupported(why) => write!(f, "{why}"),
            VkError::Alloc(e) => write!(f, "allocation failed: {e}"),
            VkError::Shader(e) => write!(f, "shader: {e}"),
        }
    }
}

impl std::error::Error for VkError {}

/// `vk_try!(call, "vkName")?` style helper: maps a `VkResult` to `VkError::Vk`.
pub(crate) trait VkCtx<T> {
    fn ctx(self, what: &'static str) -> Result<T, VkError>;
}

impl<T> VkCtx<T> for Result<T, vk::Result> {
    fn ctx(self, what: &'static str) -> Result<T, VkError> {
        self.map_err(|e| VkError::Vk(what, e))
    }
}
