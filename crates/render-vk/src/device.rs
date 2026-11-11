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
    /// `VK_EXT_extended_dynamic_state` (below Vulkan 1.3; with 1.3 the core commands are used): cull mode, depth test / write / compare,
    /// primitive topology. The baseline tier requires it (D5).
    eds1_ext: Option<ash::ext::extended_dynamic_state::Device>,
    /// `VK_EXT_extended_dynamic_state3` with colour blend enable / equation and colour write mask enabled (the emulator then needs no
    /// pipeline per blend function); `None` when the device lacks any of the three.
    eds3_ext: Option<ash::ext::extended_dynamic_state3::Device>,
    swapchain: Option<ash::khr::swapchain::Device>,
    queue: vk::Queue,
    family: u32,
    /// `None` only while dropping (the allocator must go before the device).
    allocator: Mutex<Option<Allocator>>,
    timestamp_valid_bits: u32,
    timestamp_period_ns: f32,
    /// The queue family in use can run compute work (E2's pose pass).
    family_compute: bool,
    /// `multiDrawIndirect` and `drawIndirectFirstInstance` are enabled (the native terrain's indirect multi-draw, VK10).
    indirect_draws: bool,
    /// `drawIndirectCount` (core in Vulkan 1.2) is enabled: `vkCmdDrawIndexedIndirectCount` (the GPU culling of VK11).
    indirect_count: bool,
    fragment_stores: bool,
    /// The descriptor-indexing features of the bindless entity textures are enabled (M1; `Caps::bindless_ready`).
    bindless: bool,
    /// `samplerAnisotropy` is enabled, and the device's `maxSamplerAnisotropy` (F5); 1.0 without the feature.
    max_anisotropy: f32,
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
        let family_compute = caps.queues.families[at].compute;
        let period = caps.limits.timestamp_period_ns;

        let core13 = caps.api_version.at_least(1, 3) && instance.api_version() >= vk::API_VERSION_1_3;
        let use_khr = !core13;
        let listed = unsafe { instance.raw().enumerate_device_extension_properties(pd) }.ctx("vkEnumerateDeviceExtensionProperties")?;
        let has_ext = |name: &std::ffi::CStr| listed.iter().any(|e| e.extension_name_as_c_str().is_ok_and(|n| n == name));
        let mut extensions: Vec<*const std::ffi::c_char> = Vec::new();
        if use_khr {
            extensions.push(ash::khr::dynamic_rendering::NAME.as_ptr());
        }
        // extended dynamic state 1: core in 1.3, else the extension (the baseline tier has one or the other)
        let use_eds1_ext = !core13;
        if use_eds1_ext {
            if !has_ext(ash::ext::extended_dynamic_state::NAME) {
                return Err(VkError::Missing("VK_EXT_extended_dynamic_state"));
            }
            extensions.push(ash::ext::extended_dynamic_state::NAME.as_ptr());
        }
        // extended dynamic state 3, only the parts the emulator uses (colour blend enable / equation, colour write mask)
        let e3 = &caps.features.extended_dynamic_state3;
        let use_eds3 = e3.extension
            && e3.color_blend_enable
            && e3.color_blend_equation
            && e3.color_write_mask
            && has_ext(ash::ext::extended_dynamic_state3::NAME);
        if use_eds3 {
            extensions.push(ash::ext::extended_dynamic_state3::NAME.as_ptr());
        }
        if surface.is_some() {
            if !has_ext(ash::khr::swapchain::NAME) {
                return Err(VkError::Missing("VK_KHR_swapchain"));
            }
            extensions.push(ash::khr::swapchain::NAME.as_ptr());
        }

        let priorities = [1.0f32];
        let queue_info = [vk::DeviceQueueCreateInfo::default().queue_family_index(family).queue_priorities(&priorities)];
        let mut f13 = vk::PhysicalDeviceVulkan13Features::default().dynamic_rendering(true);
        let mut fdr = vk::PhysicalDeviceDynamicRenderingFeatures::default().dynamic_rendering(true);
        let mut feds1 = vk::PhysicalDeviceExtendedDynamicStateFeaturesEXT::default().extended_dynamic_state(true);
        let mut feds3 = vk::PhysicalDeviceExtendedDynamicState3FeaturesEXT::default()
            .extended_dynamic_state3_color_blend_enable(true)
            .extended_dynamic_state3_color_blend_equation(true)
            .extended_dynamic_state3_color_write_mask(true);
        // the terrain's indirect multi-draw (VK10) needs both: many commands in one call, each with its own first instance (the section's slot)
        let indirect_draws = caps.features.multi_draw_indirect && caps.features.draw_indirect_first_instance;
        // the bindless entity textures (M1): sampled-image arrays that are indexed by a value from the instance, partially bound, written while
        // bound; enabled where the device has all of it, whatever `vk_tier` says (the option decides whether they are used)
        let bindless = caps.bindless_ready() && instance.api_version() >= vk::API_VERSION_1_2;
        // anisotropic filtering of the terrain atlas (F5): a sampler may ask for it where the device has the feature
        let max_anisotropy = if caps.features.sampler_anisotropy { caps.limits.max_sampler_anisotropy.max(1.0) } else { 1.0 };
        // the terrain occlusion boxes (a fragment shader that sets a flag in a storage buffer)
        let fragment_stores = caps.features.fragment_stores_and_atomics;
        let core_features = vk::PhysicalDeviceFeatures::default()
            .fragment_stores_and_atomics(fragment_stores)
            .sampler_anisotropy(caps.features.sampler_anisotropy)
            .multi_draw_indirect(indirect_draws)
            .draw_indirect_first_instance(indirect_draws)
            .shader_sampled_image_array_dynamic_indexing(bindless);
        // the GPU culling (VK11) draws with the count from a buffer: Vulkan 1.2's `drawIndirectCount`
        let indirect_count = indirect_draws && caps.features.draw_indirect_count && instance.api_version() >= vk::API_VERSION_1_2;
        let mut f12 = vk::PhysicalDeviceVulkan12Features::default();
        if indirect_count {
            f12 = f12.draw_indirect_count(true);
        }
        if bindless {
            f12 = f12
                .descriptor_indexing(true)
                .runtime_descriptor_array(true)
                .descriptor_binding_partially_bound(true)
                .descriptor_binding_sampled_image_update_after_bind(true)
                .shader_sampled_image_array_non_uniform_indexing(true);
        }
        let mut dci = vk::DeviceCreateInfo::default().queue_create_infos(&queue_info).enabled_extension_names(&extensions).enabled_features(&core_features);
        dci = if use_khr { dci.push_next(&mut fdr) } else { dci.push_next(&mut f13) };
        if indirect_count || bindless {
            dci = dci.push_next(&mut f12);
        }
        if use_eds1_ext {
            dci = dci.push_next(&mut feds1);
        }
        if use_eds3 {
            dci = dci.push_next(&mut feds3);
        }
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
            eds1_ext: use_eds1_ext.then(|| ash::ext::extended_dynamic_state::Device::new(instance.raw(), &raw)),
            eds3_ext: use_eds3.then(|| ash::ext::extended_dynamic_state3::Device::new(instance.raw(), &raw)),
            swapchain: surface.is_some().then(|| ash::khr::swapchain::Device::new(instance.raw(), &raw)),
            instance,
            raw,
            queue,
            family,
            allocator: Mutex::new(Some(allocator)),
            timestamp_valid_bits,
            timestamp_period_ns: period,
            family_compute,
            indirect_draws,
            indirect_count,
            fragment_stores,
            bindless,
            max_anisotropy,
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

    /// The queue family in use supports compute work.
    pub fn family_compute(&self) -> bool {
        self.family_compute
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

    /// True when `vkCmdDrawIndexedIndirect` may take many commands, each with a first instance (`multiDrawIndirect` +
    /// `drawIndirectFirstInstance` are enabled).
    pub fn has_indirect_draws(&self) -> bool {
        self.indirect_draws
    }

    /// True when `vkCmdDrawIndexedIndirectCount` may be used (`drawIndirectCount` is enabled, on top of [`Device::has_indirect_draws`]).
    pub fn has_indirect_count(&self) -> bool {
        self.indirect_count
    }

    /// True when a fragment shader may write storage buffers (fragmentStoresAndAtomics is enabled): the terrain occlusion boxes need it.
    pub fn has_fragment_stores(&self) -> bool {
        self.fragment_stores
    }

    /// True when the descriptor-indexing features of the bindless entity textures are enabled (M1).
    pub fn has_bindless(&self) -> bool {
        self.bindless
    }

    /// The most anisotropy a sampler may use (the device's `maxSamplerAnisotropy`), 1.0 when `samplerAnisotropy` is not available.
    pub fn max_anisotropy(&self) -> f32 {
        self.max_anisotropy
    }

    /// True when colour blend enable / equation and colour write mask are dynamic (extended dynamic state 3).
    pub fn has_dynamic_blend(&self) -> bool {
        self.eds3_ext.is_some()
    }

    /// `vkCmdSetCullMode` (extended dynamic state 1, core or extension).
    ///
    /// # Safety
    /// `cmd` must be recording; the bound pipeline has `CULL_MODE` dynamic.
    pub unsafe fn cmd_set_cull_mode(&self, cmd: vk::CommandBuffer, mode: vk::CullModeFlags) {
        match &self.eds1_ext {
            Some(e) => unsafe { e.cmd_set_cull_mode(cmd, mode) },
            None => unsafe { self.raw.cmd_set_cull_mode(cmd, mode) },
        }
    }

    /// `vkCmdSetDepthTestEnable`.
    ///
    /// # Safety
    /// As [`Device::cmd_set_cull_mode`] for `DEPTH_TEST_ENABLE`.
    pub unsafe fn cmd_set_depth_test_enable(&self, cmd: vk::CommandBuffer, on: bool) {
        match &self.eds1_ext {
            Some(e) => unsafe { e.cmd_set_depth_test_enable(cmd, on) },
            None => unsafe { self.raw.cmd_set_depth_test_enable(cmd, on) },
        }
    }

    /// `vkCmdSetDepthWriteEnable`.
    ///
    /// # Safety
    /// As [`Device::cmd_set_cull_mode`] for `DEPTH_WRITE_ENABLE`.
    pub unsafe fn cmd_set_depth_write_enable(&self, cmd: vk::CommandBuffer, on: bool) {
        match &self.eds1_ext {
            Some(e) => unsafe { e.cmd_set_depth_write_enable(cmd, on) },
            None => unsafe { self.raw.cmd_set_depth_write_enable(cmd, on) },
        }
    }

    /// `vkCmdSetDepthCompareOp`.
    ///
    /// # Safety
    /// As [`Device::cmd_set_cull_mode`] for `DEPTH_COMPARE_OP`.
    pub unsafe fn cmd_set_depth_compare_op(&self, cmd: vk::CommandBuffer, op: vk::CompareOp) {
        match &self.eds1_ext {
            Some(e) => unsafe { e.cmd_set_depth_compare_op(cmd, op) },
            None => unsafe { self.raw.cmd_set_depth_compare_op(cmd, op) },
        }
    }

    /// `vkCmdSetPrimitiveTopology` (within the topology class of the pipeline's).
    ///
    /// # Safety
    /// As [`Device::cmd_set_cull_mode`] for `PRIMITIVE_TOPOLOGY`.
    pub unsafe fn cmd_set_primitive_topology(&self, cmd: vk::CommandBuffer, topology: vk::PrimitiveTopology) {
        match &self.eds1_ext {
            Some(e) => unsafe { e.cmd_set_primitive_topology(cmd, topology) },
            None => unsafe { self.raw.cmd_set_primitive_topology(cmd, topology) },
        }
    }

    /// `vkCmdSetColorBlendEnableEXT` for attachment 0 (needs [`Device::has_dynamic_blend`]).
    ///
    /// # Safety
    /// `cmd` must be recording; the bound pipeline has `COLOR_BLEND_ENABLE_EXT` dynamic.
    pub unsafe fn cmd_set_color_blend_enable(&self, cmd: vk::CommandBuffer, on: bool) {
        if let Some(e) = &self.eds3_ext {
            unsafe { e.cmd_set_color_blend_enable(cmd, 0, &[vk::Bool32::from(on)]) };
        }
    }

    /// `vkCmdSetColorBlendEquationEXT` for attachment 0.
    ///
    /// # Safety
    /// As [`Device::cmd_set_color_blend_enable`] for `COLOR_BLEND_EQUATION_EXT`.
    pub unsafe fn cmd_set_color_blend_equation(&self, cmd: vk::CommandBuffer, eq: vk::ColorBlendEquationEXT) {
        if let Some(e) = &self.eds3_ext {
            unsafe { e.cmd_set_color_blend_equation(cmd, 0, &[eq]) };
        }
    }

    /// `vkCmdSetColorWriteMaskEXT` for attachment 0.
    ///
    /// # Safety
    /// As [`Device::cmd_set_color_blend_enable`] for `COLOR_WRITE_MASK_EXT`.
    pub unsafe fn cmd_set_color_write_mask(&self, cmd: vk::CommandBuffer, mask: vk::ColorComponentFlags) {
        if let Some(e) = &self.eds3_ext {
            unsafe { e.cmd_set_color_write_mask(cmd, 0, &[mask]) };
        }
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
        self.create_target_mips(extent, format, usage, aspect, name, 1)
    }

    /// [`Device::create_target`] with `mips` mip levels (1 is a plain target); the view covers all of them.
    pub fn create_target_mips(
        &self,
        extent: vk::Extent2D,
        format: vk::Format,
        usage: vk::ImageUsageFlags,
        aspect: vk::ImageAspectFlags,
        name: &str,
        mips: u32,
    ) -> Result<Target, VkError> {
        self.create_target_ms(extent, format, usage, aspect, name, mips, vk::SampleCountFlags::TYPE_1)
    }

    /// [`Device::create_target_mips`] with `samples` samples per texel (F2: the multisampled world targets).
    #[allow(clippy::too_many_arguments)]
    pub fn create_target_ms(
        &self,
        extent: vk::Extent2D,
        format: vk::Format,
        usage: vk::ImageUsageFlags,
        aspect: vk::ImageAspectFlags,
        name: &str,
        mips: u32,
        samples: vk::SampleCountFlags,
    ) -> Result<Target, VkError> {
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(vk::Extent3D { width: extent.width, height: extent.height, depth: 1 })
            .mip_levels(mips.max(1))
            .array_layers(1)
            .samples(samples)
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
            .subresource_range(vk::ImageSubresourceRange::default().aspect_mask(aspect).level_count(mips.max(1)).layer_count(1));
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
