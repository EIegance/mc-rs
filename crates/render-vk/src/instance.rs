//! The Vulkan instance, the validation message counters and the physical-device pick.

use std::ffi::{c_void, CStr};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use ash::vk;

use crate::caps::Caps;
use crate::error::{VkCtx, VkError};

const VALIDATION_LAYER: &CStr = c"VK_LAYER_KHRONOS_validation";

/// Counts what the debug-utils messenger sees. Shared with the callback through the messenger's user-data pointer.
#[derive(Default)]
pub struct Counters {
    errors: AtomicU32,
    warnings: AtomicU32,
    /// The first messages (errors and warnings) for a test to print; capped.
    messages: Mutex<Vec<String>>,
}

impl Counters {
    pub fn errors(&self) -> u32 {
        self.errors.load(Ordering::SeqCst)
    }

    pub fn warnings(&self) -> u32 {
        self.warnings.load(Ordering::SeqCst)
    }

    /// The recorded error / warning texts (at most 32).
    pub fn messages(&self) -> Vec<String> {
        self.messages.lock().map(|m| m.clone()).unwrap_or_default()
    }

    fn record(&self, severity: vk::DebugUtilsMessageSeverityFlagsEXT, text: String) {
        if severity.contains(vk::DebugUtilsMessageSeverityFlagsEXT::ERROR) {
            self.errors.fetch_add(1, Ordering::SeqCst);
        } else if severity.contains(vk::DebugUtilsMessageSeverityFlagsEXT::WARNING) {
            self.warnings.fetch_add(1, Ordering::SeqCst);
        } else {
            return;
        }
        if let Ok(mut m) = self.messages.lock() {
            if m.len() < 32 {
                m.push(text);
            }
        }
    }
}

unsafe extern "system" fn debug_callback(
    severity: vk::DebugUtilsMessageSeverityFlagsEXT,
    _types: vk::DebugUtilsMessageTypeFlagsEXT,
    data: *const vk::DebugUtilsMessengerCallbackDataEXT<'_>,
    user: *mut c_void,
) -> vk::Bool32 {
    if user.is_null() || data.is_null() {
        return vk::FALSE;
    }
    // SAFETY: `user` is the `Arc<Counters>` pointer `Instance` keeps alive until the messenger is destroyed.
    let counters = unsafe { &*(user as *const Counters) };
    let msg = unsafe { (*data).message_as_c_str() }.map(|c| c.to_string_lossy().into_owned()).unwrap_or_default();
    counters.record(severity, msg);
    vk::FALSE
}

/// `MC_VK_DEVICE=<index>` wins; otherwise the first discrete GPU, then integrated, then virtual, then the first device.
/// `types[i]` is device `i`'s type; devices without a graphics queue must be left out by the caller (use `usable`).
pub fn choose_device(
    types: &[vk::PhysicalDeviceType],
    usable: &[bool],
    requested: Option<&str>,
) -> Result<usize, VkError> {
    if let Some(r) = requested {
        let idx: usize = r.trim().parse().map_err(|_| VkError::BadDeviceIndex { requested: r.to_string(), count: types.len() })?;
        if idx >= types.len() || !usable[idx] {
            return Err(VkError::BadDeviceIndex { requested: r.to_string(), count: types.len() });
        }
        return Ok(idx);
    }
    for want in [
        vk::PhysicalDeviceType::DISCRETE_GPU,
        vk::PhysicalDeviceType::INTEGRATED_GPU,
        vk::PhysicalDeviceType::VIRTUAL_GPU,
    ] {
        if let Some(i) = (0..types.len()).find(|&i| usable[i] && types[i] == want) {
            return Ok(i);
        }
    }
    (0..types.len()).find(|&i| usable[i]).ok_or(VkError::NoDevice)
}

/// Which devices `choose_device` may take. Per device: has a graphics queue, meets the baseline (`Caps::missing` is empty: Vulkan 1.2,
/// dynamic rendering, extended dynamic state ...), is a CPU rasteriser (lavapipe / SwiftShader). Tiers: graphics + baseline + not CPU (a
/// laptop with an old dGPU below the baseline and a capable iGPU gets the iGPU, not GL); else graphics + baseline (a software device);
/// else graphics only (the device creation then names what is missing). An explicit `MC_VK_DEVICE` request sees every graphics device.
pub fn usable_devices(graphics: &[bool], baseline: &[bool], cpu: &[bool], requested: bool) -> Vec<bool> {
    if requested {
        return graphics.to_vec();
    }
    let strict: Vec<bool> = (0..graphics.len()).map(|i| graphics[i] && baseline[i] && !cpu[i]).collect();
    if strict.iter().any(|&u| u) {
        return strict;
    }
    let soft: Vec<bool> = (0..graphics.len()).map(|i| graphics[i] && baseline[i]).collect();
    if soft.iter().any(|&u| u) {
        return soft;
    }
    graphics.to_vec()
}

pub struct Instance {
    // Field order is drop order is irrelevant: `Drop` below destroys explicitly.
    entry: ash::Entry,
    instance: ash::Instance,
    debug: Option<(ash::ext::debug_utils::Instance, vk::DebugUtilsMessengerEXT)>,
    counters: Arc<Counters>,
    devices: Vec<vk::PhysicalDevice>,
    selected: usize,
    caps: Caps,
    api_version: u32,
}

impl Instance {
    /// Opens the system loader, creates the instance and picks the device (see `choose_device`; env `MC_VK_DEVICE`).
    /// `validation`: enable `VK_LAYER_KHRONOS_validation` and the message counters; an error if it is not installed.
    pub fn new(validation: bool) -> Result<Instance, VkError> {
        Instance::new_with_extensions(validation, &[])
    }

    /// Like `new`, with extra instance extensions (the window system's surface extensions, from
    /// `ash_window::enumerate_required_extensions`). An extension the loader does not list is `Err(Missing)`.
    pub fn new_with_extensions(validation: bool, extensions: &[*const std::ffi::c_char]) -> Result<Instance, VkError> {
        let entry = unsafe { ash::Entry::load() }.map_err(|e| VkError::Load(e.to_string()))?;
        Instance::with_entry(entry, validation, extensions)
    }

    /// Like `new`, with an explicit loader library path (tests: a missing path gives `Err(Load)`, never a panic).
    pub fn new_from_library(path: &str, validation: bool) -> Result<Instance, VkError> {
        let entry = unsafe { ash::Entry::load_from(path) }.map_err(|e| VkError::Load(e.to_string()))?;
        Instance::with_entry(entry, validation, &[])
    }

    fn with_entry(entry: ash::Entry, validation: bool, extra: &[*const std::ffi::c_char]) -> Result<Instance, VkError> {
        let loader_version = unsafe { entry.try_enumerate_instance_version() }
            .ctx("vkEnumerateInstanceVersion")?
            .unwrap_or(vk::API_VERSION_1_0);
        // Ask for 1.3 when the loader has it: a device's own version decides what its 1.3 core functions may do.
        let api_version = loader_version.min(vk::API_VERSION_1_3);

        let mut layers: Vec<*const std::ffi::c_char> = Vec::new();
        let mut extensions: Vec<*const std::ffi::c_char> = Vec::new();
        if !extra.is_empty() {
            let listed = unsafe { entry.enumerate_instance_extension_properties(None) }
                .ctx("vkEnumerateInstanceExtensionProperties")?;
            for &e in extra {
                // SAFETY: the pointers come from `ash_window` (static NUL-terminated names)
                let name = unsafe { CStr::from_ptr(e) };
                if !listed.iter().any(|l| l.extension_name_as_c_str().is_ok_and(|n| n == name)) {
                    return Err(VkError::Missing("a window-system surface extension"));
                }
                extensions.push(e);
            }
            // (HDR, `crate::hdr`: the HDR colour spaces of a window surface are listed only with this one; the SDR format choice ignores them)
            if listed.iter().any(|l| l.extension_name_as_c_str().is_ok_and(|n| n == ash::ext::swapchain_colorspace::NAME)) {
                extensions.push(ash::ext::swapchain_colorspace::NAME.as_ptr());
            }
        }
        if validation {
            let have_layer = unsafe { entry.enumerate_instance_layer_properties() }
                .ctx("vkEnumerateInstanceLayerProperties")?
                .iter()
                .any(|l| l.layer_name_as_c_str().is_ok_and(|n| n == VALIDATION_LAYER));
            if !have_layer {
                return Err(VkError::ValidationUnavailable("VK_LAYER_KHRONOS_validation"));
            }
            let have_ext = unsafe { entry.enumerate_instance_extension_properties(None) }
                .ctx("vkEnumerateInstanceExtensionProperties")?
                .iter()
                .any(|e| e.extension_name_as_c_str().is_ok_and(|n| n == ash::ext::debug_utils::NAME));
            if !have_ext {
                return Err(VkError::ValidationUnavailable("VK_EXT_debug_utils"));
            }
            layers.push(VALIDATION_LAYER.as_ptr());
            extensions.push(ash::ext::debug_utils::NAME.as_ptr());
        }

        let app = vk::ApplicationInfo::default()
            .application_name(c"minecraft-rust")
            .application_version(1)
            .engine_name(c"render-vk")
            .engine_version(1)
            .api_version(api_version);
        let info = vk::InstanceCreateInfo::default()
            .application_info(&app)
            .enabled_layer_names(&layers)
            .enabled_extension_names(&extensions);
        let instance = unsafe { entry.create_instance(&info, None) }.ctx("vkCreateInstance")?;

        let counters = Arc::new(Counters::default());
        let debug = if validation {
            let loader = ash::ext::debug_utils::Instance::new(&entry, &instance);
            let mci = vk::DebugUtilsMessengerCreateInfoEXT::default()
                .message_severity(
                    vk::DebugUtilsMessageSeverityFlagsEXT::ERROR
                        | vk::DebugUtilsMessageSeverityFlagsEXT::WARNING
                        | vk::DebugUtilsMessageSeverityFlagsEXT::INFO,
                )
                .message_type(
                    vk::DebugUtilsMessageTypeFlagsEXT::GENERAL
                        | vk::DebugUtilsMessageTypeFlagsEXT::VALIDATION
                        | vk::DebugUtilsMessageTypeFlagsEXT::PERFORMANCE,
                )
                .pfn_user_callback(Some(debug_callback))
                .user_data(Arc::as_ptr(&counters) as *mut c_void);
            match unsafe { loader.create_debug_utils_messenger(&mci, None) } {
                Ok(m) => Some((loader, m)),
                Err(e) => {
                    unsafe { instance.destroy_instance(None) };
                    return Err(VkError::Vk("vkCreateDebugUtilsMessengerEXT", e));
                }
            }
        } else {
            None
        };

        let mut me = Instance {
            entry,
            instance,
            debug,
            counters,
            devices: Vec::new(),
            selected: 0,
            caps: Caps::default(),
            api_version,
        };
        // On error `me` is dropped, which destroys the messenger and the instance.
        me.pick_device()?;
        Ok(me)
    }

    fn pick_device(&mut self) -> Result<(), VkError> {
        let devices = unsafe { self.instance.enumerate_physical_devices() }.ctx("vkEnumeratePhysicalDevices")?;
        let mut types = Vec::new();
        let (mut graphics, mut baseline, mut cpu) = (Vec::new(), Vec::new(), Vec::new());
        for &d in &devices {
            let p = unsafe { self.instance.get_physical_device_properties(d) };
            let q = unsafe { self.instance.get_physical_device_queue_family_properties(d) };
            types.push(p.device_type);
            graphics.push(q.iter().any(|f| f.queue_flags.contains(vk::QueueFlags::GRAPHICS)));
            baseline.push(Caps::probe(&self.instance, d).is_ok_and(|c| c.missing().is_empty()));
            cpu.push(p.device_type == vk::PhysicalDeviceType::CPU);
        }
        let requested = std::env::var("MC_VK_DEVICE").ok();
        let usable = usable_devices(&graphics, &baseline, &cpu, requested.is_some());
        let i = choose_device(&types, &usable, requested.as_deref())?;
        self.caps = Caps::probe(&self.instance, devices[i])?;
        self.devices = devices;
        self.selected = i;
        Ok(())
    }

    pub fn entry(&self) -> &ash::Entry {
        &self.entry
    }

    pub fn raw(&self) -> &ash::Instance {
        &self.instance
    }

    pub fn physical_device(&self) -> vk::PhysicalDevice {
        self.devices[self.selected]
    }

    /// Index of the chosen device in the loader's enumeration order (what `MC_VK_DEVICE` takes).
    pub fn selected_index(&self) -> usize {
        self.selected
    }

    /// The API version the instance was created with (the loader's, capped at 1.3).
    pub fn api_version(&self) -> u32 {
        self.api_version
    }

    pub fn caps(&self) -> &Caps {
        &self.caps
    }

    /// `(index, name, type)` of every enumerated device.
    pub fn device_list(&self) -> Vec<(usize, String, String)> {
        self.devices
            .iter()
            .enumerate()
            .map(|(i, &d)| {
                let p = unsafe { self.instance.get_physical_device_properties(d) };
                (i, crate::caps::cstr_field(&p.device_name), format!("{:?}", p.device_type))
            })
            .collect()
    }

    /// The message counters, shared: they outlive the instance (the client prints the totals after everything is destroyed, which is when
    /// the layer reports leaks).
    pub fn counters(&self) -> Arc<Counters> {
        self.counters.clone()
    }

    pub fn validation_enabled(&self) -> bool {
        self.debug.is_some()
    }

    pub fn validation_errors(&self) -> u32 {
        self.counters.errors()
    }

    pub fn validation_warnings(&self) -> u32 {
        self.counters.warnings()
    }

    pub fn validation_messages(&self) -> Vec<String> {
        self.counters.messages()
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        unsafe {
            if let Some((loader, messenger)) = self.debug.take() {
                loader.destroy_debug_utils_messenger(messenger, None);
            }
            self.instance.destroy_instance(None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vk::PhysicalDeviceType as T;

    #[test]
    fn prefers_discrete_then_integrated() {
        let types = [T::CPU, T::INTEGRATED_GPU, T::DISCRETE_GPU, T::DISCRETE_GPU];
        assert_eq!(choose_device(&types, &[true; 4], None).unwrap(), 2);
        assert_eq!(choose_device(&[T::CPU, T::INTEGRATED_GPU], &[true; 2], None).unwrap(), 1);
        assert_eq!(choose_device(&[T::CPU, T::VIRTUAL_GPU], &[true; 2], None).unwrap(), 1);
        assert_eq!(choose_device(&[T::CPU, T::OTHER], &[true; 2], None).unwrap(), 0);
    }

    #[test]
    fn a_capable_integrated_gpu_beats_a_discrete_one_below_the_baseline() {
        let types = [T::DISCRETE_GPU, T::INTEGRATED_GPU];
        let usable = usable_devices(&[true, true], &[false, true], &[false, false], false);
        assert_eq!(choose_device(&types, &usable, None).unwrap(), 1);
        // both capable: the discrete one still wins
        let usable = usable_devices(&[true, true], &[true, true], &[false, false], false);
        assert_eq!(choose_device(&types, &usable, None).unwrap(), 0);
        // a CPU rasteriser is taken only when nothing else meets the baseline, or when asked for
        let types = [T::CPU, T::INTEGRATED_GPU];
        let usable = usable_devices(&[true, true], &[true, true], &[true, false], false);
        assert_eq!(choose_device(&types, &usable, None).unwrap(), 1);
        let usable = usable_devices(&[true, true], &[true, false], &[true, false], false);
        assert_eq!(choose_device(&types, &usable, None).unwrap(), 0);
        let usable = usable_devices(&[true, true], &[true, true], &[true, false], true);
        assert_eq!(choose_device(&types, &usable, Some("0")).unwrap(), 0);
        // nothing meets the baseline: the old graphics-only list (device creation then names what is missing)
        assert_eq!(usable_devices(&[true, false], &[false, false], &[false, false], false), vec![true, false]);
    }

    #[test]
    fn unusable_devices_are_skipped() {
        let types = [T::DISCRETE_GPU, T::INTEGRATED_GPU];
        assert_eq!(choose_device(&types, &[false, true], None).unwrap(), 1);
        assert!(matches!(choose_device(&types, &[false, false], None), Err(VkError::NoDevice)));
        assert!(matches!(choose_device(&[], &[], None), Err(VkError::NoDevice)));
    }

    #[test]
    fn override_wins_and_is_checked() {
        let types = [T::DISCRETE_GPU, T::CPU, T::INTEGRATED_GPU];
        assert_eq!(choose_device(&types, &[true; 3], Some("1")).unwrap(), 1);
        assert_eq!(choose_device(&types, &[true; 3], Some(" 2 ")).unwrap(), 2);
        assert!(matches!(choose_device(&types, &[true; 3], Some("3")), Err(VkError::BadDeviceIndex { .. })));
        assert!(matches!(choose_device(&types, &[true; 3], Some("x")), Err(VkError::BadDeviceIndex { .. })));
        assert!(matches!(choose_device(&types, &[true, false, true], Some("1")), Err(VkError::BadDeviceIndex { .. })));
    }

    #[test]
    fn counters_count_errors_and_warnings_only() {
        let c = Counters::default();
        c.record(vk::DebugUtilsMessageSeverityFlagsEXT::INFO, "i".into());
        c.record(vk::DebugUtilsMessageSeverityFlagsEXT::VERBOSE, "v".into());
        assert_eq!((c.errors(), c.warnings(), c.messages().len()), (0, 0, 0));
        c.record(vk::DebugUtilsMessageSeverityFlagsEXT::WARNING, "w".into());
        c.record(vk::DebugUtilsMessageSeverityFlagsEXT::ERROR, "e1".into());
        c.record(vk::DebugUtilsMessageSeverityFlagsEXT::ERROR, "e2".into());
        assert_eq!((c.errors(), c.warnings()), (2, 1));
        assert_eq!(c.messages(), vec!["w", "e1", "e2"]);
    }

    #[test]
    fn a_missing_loader_is_an_error_not_a_panic() {
        let r = Instance::new_from_library("/nonexistent/definitely-not-a-vulkan-loader.so", false);
        assert!(matches!(r, Err(VkError::Load(_))));
    }
}
