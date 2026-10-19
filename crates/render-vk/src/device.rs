//! The logical device of the renderer: one graphics queue (that can present, when there is a window), dynamic rendering (core 1.3 or
//! `VK_KHR_dynamic_rendering`), the swapchain extension when a surface is given, and the memory allocator. `Headless` (VK3) keeps its own
//! device; this one is shared (`Arc`) by the frame loop and, from VK6, the GL emulator and the terrain.

use std::sync::{Arc, Mutex};

use ash::vk;
use gpu_allocator::vulkan::{Allocation, AllocationCreateDesc, AllocationScheme, Allocator, AllocatorCreateDesc};
use gpu_allocator::MemoryLocation;

use crate::error::{VkCtx, VkError};
use crate::instance::Instance;

/// The index of the queue family to use: the first with graphics, and (when `need_present`) presentation support. `families[i]` is
/// `(graphics, present)` of family `i`.
pub fn pick_queue_family(families: &[(bool, bool)], need_present: bool) -> Option<usize> {
    families.iter().position(|&(graphics, present)| graphics && (present || !need_present))
}

/// An image with its view and memory (the frame loop's colour and depth targets).
pub struct Target {
    pub image: vk::Image,
    pub view: vk::ImageView,
    pub alloc: Option<Allocation>,
}

impl Target {
    pub fn null() -> Target {
        Target { image: vk::Image::null(), view: vk::ImageView::null(), alloc: None }
    }
}

pub struct Device {
    instance: Arc<Instance>,
    raw: ash::Device,
    khr_dynamic_rendering: Option<ash::khr::dynamic_rendering::Device>,
    swapchain: Option<ash::khr::swapchain::Device>,
    queue: vk::Queue,
    family: u32,
    /// `None` only while dropping (the allocator must go before the device).
    allocator: Mutex<Option<Allocator>>,
    timestamp_valid_bits: u32,
    timestamp_period_ns: f32,
}

impl Device {
    /// Creates the device on the instance's chosen physical device. With a surface, the queue family must be able to present to it and
    /// the swapchain extension is enabled. Errors name what the device lacks (`Missing`).
    pub fn new(instance: Arc<Instance>, surface: Option<(&ash::khr::surface::Instance, vk::SurfaceKHR)>) -> Result<Arc<Device>, VkError> {
        let caps = instance.caps();
        if !caps.api_version.at_least(1, 2) {
            return Err(VkError::Missing("Vulkan 1.2"));
        }
        if !caps.features.dynamic_rendering {
            return Err(VkError::Missing("dynamic rendering"));
        }
        let pd = instance.physical_device();
        let mut families = Vec::new();
        for f in &caps.queues.families {
            let present = match surface {
                Some((loader, s)) if f.graphics => unsafe { loader.get_physical_device_surface_support(pd, f.index, s) }
                    .ctx("vkGetPhysicalDeviceSurfaceSupportKHR")?,
                _ => false,
            };
            families.push((f.graphics, present));
        }
        let at = pick_queue_family(&families, surface.is_some()).ok_or(if surface.is_some() {
            VkError::Missing("a graphics queue that can present to the window")
        } else {
            VkError::NoDevice
        })?;
        let family = caps.queues.families[at].index;
        let timestamp_valid_bits = caps.queues.families[at].timestamp_valid_bits;
        let period = caps.limits.timestamp_period_ns;

        let core13 = caps.api_version.at_least(1, 3) && instance.api_version() >= vk::API_VERSION_1_3;
        let use_khr = !core13;
        let mut extensions: Vec<*const std::ffi::c_char> = Vec::new();
        if use_khr {
            extensions.push(ash::khr::dynamic_rendering::NAME.as_ptr());
        }
        if surface.is_some() {
            let listed = unsafe { instance.raw().enumerate_device_extension_properties(pd) }
                .ctx("vkEnumerateDeviceExtensionProperties")?;
            if !listed.iter().any(|e| e.extension_name_as_c_str().is_ok_and(|n| n == ash::khr::swapchain::NAME)) {
                return Err(VkError::Missing("VK_KHR_swapchain"));
            }
            extensions.push(ash::khr::swapchain::NAME.as_ptr());
        }

        let priorities = [1.0f32];
        let queue_info = [vk::DeviceQueueCreateInfo::default().queue_family_index(family).queue_priorities(&priorities)];
        let mut f13 = vk::PhysicalDeviceVulkan13Features::default().dynamic_rendering(true);
        let mut fdr = vk::PhysicalDeviceDynamicRenderingFeatures::default().dynamic_rendering(true);
        let mut dci = vk::DeviceCreateInfo::default().queue_create_infos(&queue_info).enabled_extension_names(&extensions);
        dci = if use_khr { dci.push_next(&mut fdr) } else { dci.push_next(&mut f13) };
        let raw = unsafe { instance.raw().create_device(pd, &dci, None) }.ctx("vkCreateDevice")?;
        let queue = unsafe { raw.get_device_queue(family, 0) };
        let allocator = Allocator::new(&AllocatorCreateDesc {
            instance: instance.raw().clone(),
            device: raw.clone(),
            physical_device: pd,
            debug_settings: Default::default(),
            buffer_device_address: false,
            allocation_sizes: Default::default(),
        });
        let allocator = match allocator {
            Ok(a) => a,
            Err(e) => {
                unsafe { raw.destroy_device(None) };
                return Err(VkError::Alloc(e.to_string()));
            }
        };
        Ok(Arc::new(Device {
            khr_dynamic_rendering: use_khr.then(|| ash::khr::dynamic_rendering::Device::new(instance.raw(), &raw)),
            swapchain: surface.is_some().then(|| ash::khr::swapchain::Device::new(instance.raw(), &raw)),
            instance,
            raw,
            queue,
            family,
            allocator: Mutex::new(Some(allocator)),
            timestamp_valid_bits,
            timestamp_period_ns: period,
        }))
    }

    pub fn instance(&self) -> &Arc<Instance> {
        &self.instance
    }

    pub fn raw(&self) -> &ash::Device {
        &self.raw
    }

    pub fn queue(&self) -> vk::Queue {
        self.queue
    }

    pub fn family(&self) -> u32 {
        self.family
    }

    /// The swapchain functions (only on a device made with a surface).
    pub fn swapchain(&self) -> Option<&ash::khr::swapchain::Device> {
        self.swapchain.as_ref()
    }

    /// True when rendering goes through `VK_KHR_dynamic_rendering` (a device below Vulkan 1.3).
    pub fn uses_khr_dynamic_rendering(&self) -> bool {
        self.khr_dynamic_rendering.is_some()
    }

    pub fn timestamp_valid_bits(&self) -> u32 {
        self.timestamp_valid_bits
    }

    pub fn timestamp_period_ns(&self) -> f32 {
        self.timestamp_period_ns
    }

    /// `vkCmdBeginRendering` through the core or the KHR entry point.
    ///
    /// # Safety
    /// `cmd` must be recording and `info` valid for it (the Vulkan rules of `vkCmdBeginRendering`).
    pub unsafe fn cmd_begin_rendering(&self, cmd: vk::CommandBuffer, info: &vk::RenderingInfo<'_>) {
        match &self.khr_dynamic_rendering {
            Some(k) => unsafe { k.cmd_begin_rendering(cmd, info) },
            None => unsafe { self.raw.cmd_begin_rendering(cmd, info) },
        }
    }

    /// `vkCmdEndRendering` through the core or the KHR entry point.
    ///
    /// # Safety
    /// `cmd` must be recording inside a rendering scope.
    pub unsafe fn cmd_end_rendering(&self, cmd: vk::CommandBuffer) {
        match &self.khr_dynamic_rendering {
            Some(k) => unsafe { k.cmd_end_rendering(cmd) },
            None => unsafe { self.raw.cmd_end_rendering(cmd) },
        }
    }

    pub fn allocate(
        &self,
        name: &str,
        requirements: vk::MemoryRequirements,
        location: MemoryLocation,
        linear: bool,
    ) -> Result<Allocation, VkError> {
        let mut guard = self.allocator.lock().map_err(|_| VkError::Alloc("allocator lock poisoned".into()))?;
        guard
            .as_mut()
            .ok_or_else(|| VkError::Alloc("no allocator".into()))?
            .allocate(&AllocationCreateDesc {
                name,
                requirements,
                location,
                linear,
                allocation_scheme: AllocationScheme::GpuAllocatorManaged,
            })
            .map_err(|e| VkError::Alloc(e.to_string()))
    }

    pub fn free(&self, allocation: Allocation) {
        if let Ok(mut guard) = self.allocator.lock() {
            if let Some(a) = guard.as_mut() {
                let _ = a.free(allocation);
            }
        }
    }

    /// A 2D image with its memory and a full view (`GpuOnly`, optimal tiling, one mip, one layer).
    pub fn create_target(
        &self,
        extent: vk::Extent2D,
        format: vk::Format,
        usage: vk::ImageUsageFlags,
        aspect: vk::ImageAspectFlags,
        name: &str,
    ) -> Result<Target, VkError> {
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(vk::Extent3D { width: extent.width, height: extent.height, depth: 1 })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(usage)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED);
        let image = unsafe { self.raw.create_image(&info, None) }.ctx("vkCreateImage")?;
        let mut target = Target { image, view: vk::ImageView::null(), alloc: None };
        let req = unsafe { self.raw.get_image_memory_requirements(image) };
        match self.allocate(name, req, MemoryLocation::GpuOnly, false) {
            Ok(a) => target.alloc = Some(a),
            Err(e) => {
                self.destroy_target(&mut target);
                return Err(e);
            }
        }
        let alloc = target.alloc.as_ref().map(|a| (unsafe { a.memory() }, a.offset()));
        if let Some((memory, offset)) = alloc {
            if let Err(e) = unsafe { self.raw.bind_image_memory(image, memory, offset) } {
                self.destroy_target(&mut target);
                return Err(VkError::Vk("vkBindImageMemory", e));
            }
        }
        let view_info = vk::ImageViewCreateInfo::default()
            .image(image)
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(format)
            .subresource_range(vk::ImageSubresourceRange::default().aspect_mask(aspect).level_count(1).layer_count(1));
        match unsafe { self.raw.create_image_view(&view_info, None) } {
            Ok(v) => target.view = v,
            Err(e) => {
                self.destroy_target(&mut target);
                return Err(VkError::Vk("vkCreateImageView", e));
            }
        }
        Ok(target)
    }

    /// Destroys a target made by `create_target` (idempotent: the handles are nulled).
    pub fn destroy_target(&self, t: &mut Target) {
        unsafe {
            if t.view != vk::ImageView::null() {
                self.raw.destroy_image_view(t.view, None);
                t.view = vk::ImageView::null();
            }
            if t.image != vk::Image::null() {
                self.raw.destroy_image(t.image, None);
                t.image = vk::Image::null();
            }
        }
        if let Some(a) = t.alloc.take() {
            self.free(a);
        }
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        unsafe {
            let _ = self.raw.device_wait_idle();
        }
        if let Ok(mut a) = self.allocator.lock() {
            *a = None;
        }
        unsafe { self.raw.destroy_device(None) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_graphics_family_that_can_present_is_taken() {
        // (graphics, present)
        let fams = [(false, true), (true, false), (true, true)];
        assert_eq!(pick_queue_family(&fams, true), Some(2));
        // without a window the first graphics family does
        assert_eq!(pick_queue_family(&fams, false), Some(1));
        assert_eq!(pick_queue_family(&[(true, true)], true), Some(0));
    }

    #[test]
    fn no_graphics_or_no_present_gives_none() {
        assert_eq!(pick_queue_family(&[], false), None);
        assert_eq!(pick_queue_family(&[(false, true)], false), None);
        assert_eq!(pick_queue_family(&[(true, false)], true), None);
    }
}
