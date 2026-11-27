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

/// Device-local memory in use by this process and what the OS lets it use (`VK_EXT_memory_budget`, summed over the device-local heaps).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemBudget {
    pub used: u64,
    pub budget: u64,
}

/// Fraction of the budget (percent) the LOD arenas may fill: above it no new arena is made.
pub const LOD_BUDGET_PERCENT: u64 = 90;

/// Whether the LOD may take `want` more bytes of device-local memory: `used` (the whole process, what the driver reports) plus `want` stays within
/// 90 % of `budget`. A budget of 0 (unknown) never refuses.
pub fn lod_may_grow(used: u64, budget: u64, want: u64) -> bool {
    budget == 0 || (used as u128 + want as u128) * 100 <= budget as u128 * LOD_BUDGET_PERCENT as u128
}

/// Sums usage and budget over the device-local heaps. `heaps` is `(device_local, usage, budget)` per heap.
pub fn sum_device_local(heaps: &[(bool, u64, u64)]) -> MemBudget {
    let mut m = MemBudget { used: 0, budget: 0 };
    for &(_, usage, budget) in heaps.iter().filter(|h| h.0) {
        m.used = m.used.saturating_add(usage);
        m.budget = m.budget.saturating_add(budget);
    }
    m
}

/// The last budget any device polled (for the F3 line, which has no device at hand): `(used, budget)`, both 0 until the first poll.
static LAST_BUDGET: (std::sync::atomic::AtomicU64, std::sync::atomic::AtomicU64) = (std::sync::atomic::AtomicU64::new(0), std::sync::atomic::AtomicU64::new(0));

/// The last polled budget, `None` before the first poll or on a device without the extension.
pub fn last_memory_budget() -> Option<MemBudget> {
    let b = LAST_BUDGET.1.load(std::sync::atomic::Ordering::Relaxed);
    (b != 0).then(|| MemBudget { used: LAST_BUDGET.0.load(std::sync::atomic::Ordering::Relaxed), budget: b })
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
    /// HDR (`crate::hdr`): `VK_EXT_hdr_metadata`, enabled on a device made with a surface when the driver lists it.
    hdr_metadata: Option<ash::ext::hdr_metadata::Device>,
    /// `VK_EXT_memory_budget` is enabled (PKG-E); `budget_cache` holds the last poll (at most one a second).
    memory_budget_ext: bool,
    budget_cache: Mutex<Option<(std::time::Instant, MemBudget)>>,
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
    /// What was retired while frames that may still use it were in flight ([`Device::retire`]).
    grave: Mutex<Grave>,
    /// PIPELINE-CACHE: the one `VkPipelineCache` every pipeline of the renderer is made with (loaded from the cache file at start; null when
    /// the driver refused to make one).
    pipeline_cache: vk::PipelineCache,
    cache_ident: crate::pipeline_cache::Ident,
    /// The size of the blob last written (a save of the same size is skipped), and the start time (the warm-up save comes one minute in).
    cache_saved_len: std::sync::atomic::AtomicUsize,
    cache_warm_saved: std::sync::atomic::AtomicBool,
    born: std::time::Instant,
}

type DeadFn = Box<dyn FnOnce(&Device) + Send>;

/// The device's deferred frees, counted in frames: `begun` frames have been started by the frame loop and all frames up to `done` are
/// complete (their fences were waited for).
#[derive(Default)]
struct Grave {
    /// Frames in flight of the loop that drives the device; 0 until a [`crate::Renderer`] is running on it.
    in_flight: u64,
    begun: u64,
    done: u64,
    dead: Vec<(u64, DeadFn)>,
}

/// A list of things its owner retired while frames that may still use them were in flight: tagged with the frame counter, handed back
/// by [`Graveyard::take_done`] once those frames are complete. For objects whose destruction needs the owner's other objects (a descriptor
/// set of the owner's pool) and so cannot go through [`Device::retire`].
pub struct Graveyard<T> {
    items: Vec<(u64, T)>,
}

impl<T> Default for Graveyard<T> {
    fn default() -> Self {
        Graveyard { items: Vec::new() }
    }
}

impl<T> Graveyard<T> {
    pub fn push(&mut self, device: &Device, item: T) {
        self.push_at(device.frames_begun(), item);
    }

    fn push_at(&mut self, tag: u64, item: T) {
        self.items.push((tag, item));
    }

    /// The items no frame in flight can use any more.
    pub fn take_done(&mut self, device: &Device) -> Vec<T> {
        self.take_upto(device.frames_done())
    }

    fn take_upto(&mut self, done: u64) -> Vec<T> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < self.items.len() {
            if self.items[i].0 <= done {
                out.push(self.items.swap_remove(i).1);
            } else {
                i += 1;
            }
        }
        out
    }

    /// Everything (the device is idle).
    pub fn take_all(&mut self) -> Vec<T> {
        self.items.drain(..).map(|(_, t)| t).collect()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

impl Device {
    /// The frame loop starts driving the device with `frames_in_flight` frame slots: [`Device::retire`] defers from now on.
    pub fn grave_start(&self, frames_in_flight: usize) {
        self.grave.lock().unwrap_or_else(|e| e.into_inner()).in_flight = frames_in_flight as u64;
    }

    /// Whether a frame loop drives the device (deferred frees are swept).
    pub fn driven(&self) -> bool {
        self.grave.lock().unwrap_or_else(|e| e.into_inner()).in_flight > 0
    }

    /// Frames started so far (the tag of a retire made now).
    pub fn frames_begun(&self) -> u64 {
        self.grave.lock().unwrap_or_else(|e| e.into_inner()).begun
    }

    /// The frames up to this number are complete.
    pub fn frames_done(&self) -> u64 {
        self.grave.lock().unwrap_or_else(|e| e.into_inner()).done
    }

    /// A frame starts, after the wait for the fence of its slot: the frames before the last `frames_in_flight - 1` are complete. Runs the
    /// frees that are due. Returns the new frame number.
    pub fn frame_begun(&self) -> u64 {
        let (n, due) = {
            let mut g = self.grave.lock().unwrap_or_else(|e| e.into_inner());
            g.begun += 1;
            let done = g.begun.saturating_sub(g.in_flight);
            g.done = g.done.max(done);
            (g.begun, Self::take_due(&mut g))
        };
        self.run_dead(due);
        n
    }

    /// Every submitted frame is complete (the loop waited for all the slots' fences, or the device is idle): runs all frees due.
    pub fn all_frames_done(&self) {
        let due = {
            let mut g = self.grave.lock().unwrap_or_else(|e| e.into_inner());
            g.done = g.begun;
            Self::take_due(&mut g)
        };
        self.run_dead(due);
    }

    fn take_due(g: &mut Grave) -> Vec<DeadFn> {
        let done = g.done;
        let mut out = Vec::new();
        let mut i = 0;
        while i < g.dead.len() {
            if g.dead[i].0 <= done {
                out.push(g.dead.swap_remove(i).1);
            } else {
                i += 1;
            }
        }
        out
    }

    fn run_dead(&self, fs: Vec<DeadFn>) {
        for f in fs {
            f(self);
        }
    }

    /// Runs `free` once every frame that may still use the thing it frees is complete: the replacement for "wait for the device, then
    /// destroy", which does not cover the command buffer being recorded. Without a frame loop on the device the device is waited for and
    /// `free` runs at once (nothing is in flight but one-time submissions).
    pub fn retire(&self, free: impl FnOnce(&Device) + Send + 'static) {
        {
            let mut g = self.grave.lock().unwrap_or_else(|e| e.into_inner());
            if g.in_flight > 0 {
                let tag = g.begun;
                g.dead.push((tag, Box::new(free)));
                return;
            }
        }
        // SAFETY: the device is alive; the call only waits
        unsafe {
            let _ = self.raw.device_wait_idle();
        }
        free(self);
    }

    /// [`Device::retire`] of a target made by `create_target`.
    pub fn retire_target(&self, mut t: Target) {
        if t.image == vk::Image::null() && t.view == vk::ImageView::null() && t.alloc.is_none() {
            return;
        }
        self.retire(move |d| d.destroy_target(&mut t));
    }

    /// Frees still waiting for their frames (tests, the exit log).
    pub fn retired_pending(&self) -> usize {
        self.grave.lock().unwrap_or_else(|e| e.into_inner()).dead.len()
    }

    /// Runs every deferred free. The device must be idle.
    pub fn drain_retired(&self) {
        let all = {
            let mut g = self.grave.lock().unwrap_or_else(|e| e.into_inner());
            g.done = g.begun;
            std::mem::take(&mut g.dead)
        };
        self.run_dead(all.into_iter().map(|(_, f)| f).collect());
    }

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
        // (HDR: the metadata of an HDR swapchain; optional, nothing else changes with it)
        let use_hdr_metadata = surface.is_some() && has_ext(ash::ext::hdr_metadata::NAME);
        if use_hdr_metadata {
            extensions.push(ash::ext::hdr_metadata::NAME.as_ptr());
        }

        // (PKG-E: per-heap usage and budget; optional, without it nothing is capped)
        let use_memory_budget = has_ext(ash::ext::memory_budget::NAME);
        if use_memory_budget {
            extensions.push(ash::ext::memory_budget::NAME.as_ptr());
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
        let (pipeline_cache, cache_ident) = make_pipeline_cache(&instance, &raw);
        Ok(Arc::new(Device {
            khr_dynamic_rendering: use_khr.then(|| ash::khr::dynamic_rendering::Device::new(instance.raw(), &raw)),
            eds1_ext: use_eds1_ext.then(|| ash::ext::extended_dynamic_state::Device::new(instance.raw(), &raw)),
            eds3_ext: use_eds3.then(|| ash::ext::extended_dynamic_state3::Device::new(instance.raw(), &raw)),
            swapchain: surface.is_some().then(|| ash::khr::swapchain::Device::new(instance.raw(), &raw)),
            hdr_metadata: use_hdr_metadata.then(|| ash::ext::hdr_metadata::Device::new(instance.raw(), &raw)),
            memory_budget_ext: use_memory_budget,
            budget_cache: Mutex::new(None),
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
            grave: Mutex::new(Grave::default()),
            pipeline_cache,
            cache_ident,
            cache_saved_len: std::sync::atomic::AtomicUsize::new(0),
            cache_warm_saved: std::sync::atomic::AtomicBool::new(false),
            born: std::time::Instant::now(),
        }))
    }

    /// The pipeline cache to pass to every `vkCreate*Pipelines` (PIPELINE-CACHE).
    pub fn pipeline_cache(&self) -> vk::PipelineCache {
        self.pipeline_cache
    }

    /// Writes the pipeline cache to its file (`vk_pipeline_cache` on, a cache directory set, something new since the last save); the write
    /// goes to a helper thread unless `wait` (the shutdown, which must finish before the process ends). Returns whether a file was written
    /// or handed to the writer.
    pub fn save_pipeline_cache(&self, wait: bool) -> bool {
        use std::sync::atomic::Ordering;
        let Some(dir) = crate::pipeline_cache::dir() else { return false };
        if self.pipeline_cache == vk::PipelineCache::null() {
            return false;
        }
        let Ok(blob) = (unsafe { self.raw.get_pipeline_cache_data(self.pipeline_cache) }) else { return false };
        if blob.len() == self.cache_saved_len.load(Ordering::Relaxed) {
            return false;
        }
        self.cache_saved_len.store(blob.len(), Ordering::Relaxed);
        let id = self.cache_ident;
        let write = move || {
            if let Err(e) = crate::pipeline_cache::save(&dir, &id, crate::pipeline_cache::build_tag(), &blob) {
                eprintln!("[vk] pipeline cache not saved: {e}");
            }
        };
        if wait {
            write();
        } else if std::thread::Builder::new().name("vk-pipeline-cache-save".into()).spawn(write).is_err() {
            return false;
        }
        true
    }

    /// Called once a frame: one minute after the device was made the cache is saved (the lazily made pipelines of a first session are
    /// in by then), so a crash or a kill later keeps them.
    pub fn save_pipeline_cache_when_warm(&self) {
        use std::sync::atomic::Ordering;
        if self.cache_warm_saved.load(Ordering::Relaxed) || self.born.elapsed() < std::time::Duration::from_secs(60) {
            return;
        }
        self.cache_warm_saved.store(true, Ordering::Relaxed);
        self.save_pipeline_cache(false);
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

    /// Device-local memory in use / budget (`VK_EXT_memory_budget`), polled at most once a second; `None` when the device lacks the extension or the
    /// driver reports no budget.
    pub fn memory_budget(&self) -> Option<MemBudget> {
        if !self.memory_budget_ext {
            return None;
        }
        let mut cache = self.budget_cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((t, b)) = *cache {
            if t.elapsed() < std::time::Duration::from_secs(1) {
                return Some(b);
            }
        }
        let pd = self.instance.physical_device();
        let mut bp = vk::PhysicalDeviceMemoryBudgetPropertiesEXT::default();
        let mut p2 = vk::PhysicalDeviceMemoryProperties2::default().push_next(&mut bp);
        unsafe { self.instance.raw().get_physical_device_memory_properties2(pd, &mut p2) };
        let props = p2.memory_properties;
        let heaps: Vec<(bool, u64, u64)> = (0..props.memory_heap_count as usize)
            .map(|i| (props.memory_heaps[i].flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL), bp.heap_usage[i], bp.heap_budget[i]))
            .collect();
        let b = sum_device_local(&heaps);
        if b.budget == 0 {
            *cache = None;
            return None;
        }
        LAST_BUDGET.0.store(b.used, std::sync::atomic::Ordering::Relaxed);
        LAST_BUDGET.1.store(b.budget, std::sync::atomic::Ordering::Relaxed);
        *cache = Some((std::time::Instant::now(), b));
        Some(b)
    }

    /// Drops the cached budget so the next `memory_budget()` polls again (after a big allocation).
    pub fn invalidate_memory_budget(&self) {
        *self.budget_cache.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// `VK_EXT_hdr_metadata` (HDR; only on a device made with a surface whose driver lists it).
    pub fn hdr_metadata(&self) -> Option<&ash::ext::hdr_metadata::Device> {
        self.hdr_metadata.as_ref()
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

    /// GP-6: the vertex arenas are written in place (unified memory, or the switch), see [`crate::uma`].
    pub fn arena_in_place(&self) -> bool {
        crate::uma::in_place(self.instance().caps())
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

/// The device's pipeline cache, started from the cache file when the setting is on and the file is this card's and this build's.
fn make_pipeline_cache(instance: &Instance, raw: &ash::Device) -> (vk::PipelineCache, crate::pipeline_cache::Ident) {
    let props = unsafe { instance.raw().get_physical_device_properties(instance.physical_device()) };
    let ident = crate::pipeline_cache::Ident {
        vendor_id: props.vendor_id,
        device_id: props.device_id,
        driver_version: props.driver_version,
        uuid: props.pipeline_cache_uuid,
    };
    let initial = crate::pipeline_cache::dir().and_then(|dir| crate::pipeline_cache::load(&dir, &ident, crate::pipeline_cache::build_tag()));
    let make = |data: &[u8]| unsafe { raw.create_pipeline_cache(&vk::PipelineCacheCreateInfo::default().initial_data(data), None) };
    let cache = match initial {
        Some(blob) => make(&blob).or_else(|_| make(&[])),
        None => make(&[]),
    };
    (cache.unwrap_or(vk::PipelineCache::null()), ident)
}

impl Drop for Device {
    fn drop(&mut self) {
        unsafe {
            let _ = self.raw.device_wait_idle();
        }
        self.drain_retired();
        self.save_pipeline_cache(true);
        if self.pipeline_cache != vk::PipelineCache::null() {
            unsafe { self.raw.destroy_pipeline_cache(self.pipeline_cache, None) };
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
    fn lod_budget_gate() {
        const GIB: u64 = 1 << 30;
        // room: 1 GiB used of 4, a 64 MiB arena
        assert!(lod_may_grow(GIB, 4 * GIB, 64 << 20));
        // exactly at 90 %: allowed; one byte over: refused
        assert!(lod_may_grow(0, 100, 90));
        assert!(!lod_may_grow(0, 100, 91));
        assert!(!lod_may_grow(3 * GIB, 4 * GIB, 1 * GIB));
        assert!(!lod_may_grow(u64::MAX, 4 * GIB, 1));
        // unknown budget never refuses
        assert!(lod_may_grow(u64::MAX, 0, u64::MAX));
    }

    #[test]
    fn budget_sums_device_local_heaps_only() {
        let b = sum_device_local(&[(true, 100, 400), (false, 7, 9), (true, 50, 100)]);
        assert_eq!(b, MemBudget { used: 150, budget: 500 });
        assert_eq!(sum_device_local(&[]), MemBudget { used: 0, budget: 0 });
    }

    #[test]
    fn a_graveyard_gives_back_only_what_its_frames_have_finished() {
        let mut g: Graveyard<&str> = Graveyard::default();
        g.push_at(3, "a");
        g.push_at(5, "b");
        g.push_at(3, "c");
        assert_eq!(g.len(), 3);
        assert!(g.take_upto(2).is_empty());
        let mut got = g.take_upto(3);
        got.sort_unstable();
        assert_eq!(got, ["a", "c"]);
        assert_eq!(g.take_upto(4), Vec::<&str>::new());
        assert_eq!(g.take_all(), ["b"]);
        assert!(g.is_empty());
    }

    #[test]
    fn deferred_frees_come_due_when_the_frames_in_flight_are_done() {
        // frames in flight 2: the frame begun as number n finds the frames up to n - 2 complete
        let mut g = Grave { in_flight: 2, ..Grave::default() };
        let begin = |g: &mut Grave| {
            g.begun += 1;
            g.done = g.done.max(g.begun.saturating_sub(g.in_flight));
            Device::take_due(g).len()
        };
        let free: DeadFn = Box::new(|_| {});
        assert_eq!(begin(&mut g), 0);
        assert_eq!(begin(&mut g), 0);
        // retired while frame 2 is in progress: due at the begin of frame 4
        g.dead.push((g.begun, free));
        assert_eq!(begin(&mut g), 0, "frame 3 begins: frame 2 may still be running");
        assert_eq!(begin(&mut g), 1, "frame 4 begins: frame 2 is complete");
        // a skipped frame (no begin): everything submitted is complete
        g.dead.push((g.begun, Box::new(|_| {})));
        g.done = g.begun;
        assert_eq!(Device::take_due(&mut g).len(), 1);
    }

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
