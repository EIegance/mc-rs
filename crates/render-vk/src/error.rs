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
            VkError::Vk(what, vk::Result::ERROR_DEVICE_LOST) => write!(
                f,
                "{what} failed: the graphics device was lost (a driver reset or crash, a GPU timeout, or the GPU was removed: ERROR_DEVICE_LOST)"
            ),
            VkError::Vk(what, vk::Result::ERROR_SURFACE_LOST_KHR) => write!(f, "{what} failed: the window surface was lost and could not be made again"),
            VkError::Vk(what, vk::Result::TIMEOUT) if what.starts_with("vkWaitForFences") => {
                write!(f, "{what}: the GPU did not finish its work in {} seconds (a hang)", crate::frame::FENCE_TIMEOUT_NS / 1_000_000_000)
            }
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

impl VkError {
    /// The GPU or its driver went away (`VK_ERROR_DEVICE_LOST`): nothing of this device can be used again; drawing is over.
    pub fn is_device_lost(&self) -> bool {
        matches!(self, VkError::Vk(_, vk::Result::ERROR_DEVICE_LOST))
    }

    /// The window surface was lost (`VK_ERROR_SURFACE_LOST_KHR`): the renderer makes it and the swapchain again by itself, so this only
    /// reaches the caller when that failed too.
    pub fn is_surface_lost(&self) -> bool {
        matches!(self, VkError::Vk(_, vk::Result::ERROR_SURFACE_LOST_KHR))
    }

    /// The device cannot go on drawing: it was lost, or a wait for the GPU timed out (a hang). The caller saves what it can and leaves.
    pub fn is_fatal_for_device(&self) -> bool {
        self.is_device_lost() || matches!(self, VkError::Vk(what, vk::Result::TIMEOUT) if what.starts_with("vkWaitForFences"))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_lost_and_surface_lost_are_told_apart_and_say_so() {
        let lost = VkError::Vk("vkQueueSubmit", vk::Result::ERROR_DEVICE_LOST);
        assert!(lost.is_device_lost() && lost.is_fatal_for_device() && !lost.is_surface_lost());
        assert!(lost.to_string().contains("graphics device was lost"));
        let surf = VkError::Vk("vkQueuePresentKHR", vk::Result::ERROR_SURFACE_LOST_KHR);
        assert!(surf.is_surface_lost() && !surf.is_device_lost() && !surf.is_fatal_for_device());
        let hang = VkError::Vk("vkWaitForFences", vk::Result::TIMEOUT);
        assert!(hang.is_fatal_for_device() && !hang.is_device_lost());
        assert!(hang.to_string().contains("hang"));
        assert!(!VkError::Vk("vkAcquireNextImageKHR", vk::Result::TIMEOUT).is_fatal_for_device());
        assert!(!VkError::NoDevice.is_fatal_for_device());
    }
}
