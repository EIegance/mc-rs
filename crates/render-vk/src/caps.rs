//! The capability probe: what the chosen physical device can do, in plain serialisable data.
//!
//! `Caps::probe` only reads (no device is created). The decision functions (`minimum_met`, `missing`, `tier`) are pure and
//! work on any `Caps`, so they are unit-tested with synthetic values.
//!
//! Tiers (`docs/CLIENT_PERF_VULKAN.md` D5 and 6.1b):
//! * baseline minimum: Vulkan 1.2 + dynamic rendering (core 1.3 or `VK_KHR_dynamic_rendering`) + extended dynamic state
//!   (`VK_EXT_extended_dynamic_state`, core in 1.3) + a `D32_SFLOAT` depth attachment + `B8G8R8A8_UNORM` colour target.
//! * `Modern` (M0 + M1): the minimum, plus Vulkan 1.3, synchronization2, maintenance4, descriptor indexing (runtime arrays,
//!   partially bound, sampled-image update-after-bind, non-uniform indexing), buffer device address and timeline semaphores.
//!   Mesh shaders (M4), async queues (M3) and so on are separate flags: they are measured and gated on their own.

use std::collections::HashSet;
use std::ffi::CStr;

use ash::vk;
use serde::Serialize;

use crate::error::{VkCtx, VkError};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct ApiVersion {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl ApiVersion {
    pub fn from_raw(v: u32) -> ApiVersion {
        ApiVersion { major: vk::api_version_major(v), minor: vk::api_version_minor(v), patch: vk::api_version_patch(v) }
    }

    pub fn at_least(&self, major: u32, minor: u32) -> bool {
        (self.major, self.minor) >= (major, minor)
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Eds3 {
    pub extension: bool,
    pub polygon_mode: bool,
    pub depth_clamp_enable: bool,
    pub logic_op_enable: bool,
    pub color_blend_enable: bool,
    pub color_blend_equation: bool,
    pub color_write_mask: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct DescriptorIndexing {
    pub core_feature: bool,
    pub runtime_array: bool,
    pub partially_bound: bool,
    pub sampled_image_update_after_bind: bool,
    pub non_uniform_sampled_image_indexing: bool,
    pub variable_descriptor_count: bool,
    pub max_update_after_bind_sampled_images: u32,
}

impl DescriptorIndexing {
    /// What a bindless texture table needs (M1).
    pub fn bindless_ready(&self) -> bool {
        self.core_feature
            && self.runtime_array
            && self.partially_bound
            && self.sampled_image_update_after_bind
            && self.non_uniform_sampled_image_indexing
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct MeshShader {
    pub extension: bool,
    pub task_shader: bool,
    pub mesh_shader: bool,
    pub max_task_work_group_invocations: u32,
    pub max_mesh_work_group_invocations: u32,
    pub max_mesh_output_vertices: u32,
    pub max_mesh_output_primitives: u32,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct RayTracing {
    pub acceleration_structure: bool,
    pub ray_query: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct FragmentShadingRate {
    pub extension: bool,
    pub pipeline: bool,
    pub attachment: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Features {
    pub multi_draw_indirect: bool,
    pub draw_indirect_first_instance: bool,
    pub draw_indirect_count: bool,
    pub dynamic_rendering: bool,
    pub extended_dynamic_state: bool,
    pub extended_dynamic_state2: bool,
    pub extended_dynamic_state3: Eds3,
    pub sampler_anisotropy: bool,
    pub wide_lines: bool,
    pub logic_op: bool,
    pub depth_clip_control: bool,
    pub timestamp_compute_and_graphics: bool,
    // modern tier (6.1b)
    pub descriptor_indexing: DescriptorIndexing,
    pub buffer_device_address: bool,
    pub timeline_semaphore: bool,
    pub synchronization2: bool,
    pub maintenance4: bool,
    pub mesh_shader: MeshShader,
    pub ray_tracing: RayTracing,
    pub fragment_shading_rate: FragmentShadingRate,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Limits {
    pub max_push_constants_size: u32,
    pub max_image_dimension_2d: u32,
    pub max_sampler_anisotropy: f32,
    pub timestamp_period_ns: f32,
    pub subgroup_size: u32,
    /// `VkSubgroupFeatureFlags` bits.
    pub subgroup_operations: u32,
    pub non_coherent_atom_size: u64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Formats {
    /// `D32_SFLOAT` is usable as a depth attachment.
    pub d32_sfloat_depth: bool,
    /// `B8G8R8A8_UNORM` is usable as a blendable colour attachment and a sampled image.
    pub b8g8r8a8_unorm_color: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Heap {
    pub index: u32,
    pub size_bytes: u64,
    pub device_local: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Memory {
    pub heaps: Vec<Heap>,
    /// Size of the largest heap that has a DEVICE_LOCAL | HOST_VISIBLE memory type (ReBAR window, or all of UMA memory).
    pub device_local_host_visible_bytes: u64,
    /// A discrete GPU whose device-local host-visible window is larger than the classic 256 MiB BAR.
    pub rebar: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct QueueFamily {
    pub index: u32,
    pub count: u32,
    pub graphics: bool,
    pub compute: bool,
    pub transfer: bool,
    pub timestamp_valid_bits: u32,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Queues {
    pub families: Vec<QueueFamily>,
    /// A family with compute but without graphics (async compute, M3).
    pub dedicated_compute: bool,
    /// A family with transfer but neither graphics nor compute (DMA copy engine, M3).
    pub dedicated_transfer: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Tier {
    Baseline,
    Modern,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Caps {
    pub device_name: String,
    pub device_type: String,
    pub vendor_id: u32,
    pub device_id: u32,
    pub api_version: ApiVersion,
    pub driver_version_raw: u32,
    pub driver_name: String,
    pub driver_info: String,
    pub driver_id: String,
    pub features: Features,
    pub limits: Limits,
    pub formats: Formats,
    pub memory: Memory,
    pub queues: Queues,
    pub extension_count: usize,
}

impl Caps {
    /// What the baseline tier needs and this device lacks (empty = the minimum is met).
    pub fn missing(&self) -> Vec<&'static str> {
        let mut m = Vec::new();
        if !self.api_version.at_least(1, 2) {
            m.push("Vulkan 1.2");
        }
        if !self.features.dynamic_rendering {
            m.push("dynamic rendering");
        }
        if !self.features.extended_dynamic_state {
            m.push("extended dynamic state");
        }
        if !self.formats.d32_sfloat_depth {
            m.push("D32_SFLOAT depth attachment");
        }
        if !self.formats.b8g8r8a8_unorm_color {
            m.push("B8G8R8A8_UNORM colour target");
        }
        m
    }

    pub fn minimum_met(&self) -> bool {
        self.missing().is_empty()
    }

    /// `Modern` when the minimum is met and the core-1.3 / bindless / device-address / timeline set of M0 and M1 is there.
    pub fn tier(&self) -> Tier {
        let f = &self.features;
        let modern = self.minimum_met()
            && self.api_version.at_least(1, 3)
            && f.synchronization2
            && f.maintenance4
            && f.descriptor_indexing.bindless_ready()
            && f.buffer_device_address
            && f.timeline_semaphore;
        if modern {
            Tier::Modern
        } else {
            Tier::Baseline
        }
    }

    /// Reads everything above from `pd`. Creates nothing. Features are only chained for extensions the device lists.
    pub fn probe(instance: &ash::Instance, pd: vk::PhysicalDevice) -> Result<Caps, VkError> {
        let props = unsafe { instance.get_physical_device_properties(pd) };
        let api = ApiVersion::from_raw(props.api_version);
        let exts: HashSet<String> = unsafe { instance.enumerate_device_extension_properties(pd) }
            .ctx("vkEnumerateDeviceExtensionProperties")?
            .iter()
            .filter_map(|e| e.extension_name_as_c_str().ok().map(|c| c.to_string_lossy().into_owned()))
            .collect();
        let has = |n: &str| exts.contains(n);
        let v11 = api.at_least(1, 1);
        let v12 = api.at_least(1, 2);
        let v13 = api.at_least(1, 3);

        // ---- features ----
        let mut f12 = vk::PhysicalDeviceVulkan12Features::default();
        let mut f13 = vk::PhysicalDeviceVulkan13Features::default();
        let mut dyn_render = vk::PhysicalDeviceDynamicRenderingFeatures::default();
        let mut sync2 = vk::PhysicalDeviceSynchronization2Features::default();
        let mut maint4 = vk::PhysicalDeviceMaintenance4Features::default();
        let mut eds1 = vk::PhysicalDeviceExtendedDynamicStateFeaturesEXT::default();
        let mut eds2 = vk::PhysicalDeviceExtendedDynamicState2FeaturesEXT::default();
        let mut eds3 = vk::PhysicalDeviceExtendedDynamicState3FeaturesEXT::default();
        let mut clip = vk::PhysicalDeviceDepthClipControlFeaturesEXT::default();
        let mut mesh = vk::PhysicalDeviceMeshShaderFeaturesEXT::default();
        let mut accel = vk::PhysicalDeviceAccelerationStructureFeaturesKHR::default();
        let mut rayq = vk::PhysicalDeviceRayQueryFeaturesKHR::default();
        let mut fsr = vk::PhysicalDeviceFragmentShadingRateFeaturesKHR::default();
        let mut f2 = vk::PhysicalDeviceFeatures2::default();
        let sync2_ext = !v13 && has("VK_KHR_synchronization2");
        let maint4_ext = !v13 && has("VK_KHR_maintenance4");
        let dyn_ext = !v13 && has("VK_KHR_dynamic_rendering");
        if v12 {
            f2 = f2.push_next(&mut f12);
        }
        if v13 {
            f2 = f2.push_next(&mut f13);
        }
        if dyn_ext {
            f2 = f2.push_next(&mut dyn_render);
        }
        if sync2_ext {
            f2 = f2.push_next(&mut sync2);
        }
        if maint4_ext {
            f2 = f2.push_next(&mut maint4);
        }
        if has("VK_EXT_extended_dynamic_state") {
            f2 = f2.push_next(&mut eds1);
        }
        if has("VK_EXT_extended_dynamic_state2") {
            f2 = f2.push_next(&mut eds2);
        }
        if has("VK_EXT_extended_dynamic_state3") {
            f2 = f2.push_next(&mut eds3);
        }
        if has("VK_EXT_depth_clip_control") {
            f2 = f2.push_next(&mut clip);
        }
        if has("VK_EXT_mesh_shader") {
            f2 = f2.push_next(&mut mesh);
        }
        if has("VK_KHR_acceleration_structure") {
            f2 = f2.push_next(&mut accel);
        }
        if has("VK_KHR_ray_query") {
            f2 = f2.push_next(&mut rayq);
        }
        if has("VK_KHR_fragment_shading_rate") {
            f2 = f2.push_next(&mut fsr);
        }
        let core = if v11 {
            unsafe { instance.get_physical_device_features2(pd, &mut f2) };
            f2.features
        } else {
            unsafe { instance.get_physical_device_features(pd) }
        };

        // ---- properties ----
        let mut p12_driver = vk::PhysicalDeviceDriverProperties::default();
        let mut p12 = vk::PhysicalDeviceVulkan12Properties::default();
        let mut subgroup = vk::PhysicalDeviceSubgroupProperties::default();
        let mut mesh_p = vk::PhysicalDeviceMeshShaderPropertiesEXT::default();
        let mut p2 = vk::PhysicalDeviceProperties2::default();
        if v12 {
            // Vulkan12Properties carries the driver properties too (driverID, driverName, driverInfo)
            p2 = p2.push_next(&mut p12);
        } else if has("VK_KHR_driver_properties") {
            p2 = p2.push_next(&mut p12_driver);
        }
        if v11 {
            p2 = p2.push_next(&mut subgroup);
        }
        if has("VK_EXT_mesh_shader") {
            p2 = p2.push_next(&mut mesh_p);
        }
        if v11 {
            unsafe { instance.get_physical_device_properties2(pd, &mut p2) };
        }
        let (driver_id, driver_name, driver_info) = if v12 {
            (
                format!("{:?}", p12.driver_id),
                cstr_field(&p12.driver_name),
                cstr_field(&p12.driver_info),
            )
        } else if v11 && has("VK_KHR_driver_properties") {
            (
                format!("{:?}", p12_driver.driver_id),
                cstr_field(&p12_driver.driver_name),
                cstr_field(&p12_driver.driver_info),
            )
        } else {
            (String::new(), String::new(), String::new())
        };

        // ---- formats ----
        let depth_fmt = unsafe { instance.get_physical_device_format_properties(pd, vk::Format::D32_SFLOAT) };
        let color_fmt = unsafe { instance.get_physical_device_format_properties(pd, vk::Format::B8G8R8A8_UNORM) };
        let color_need = vk::FormatFeatureFlags::COLOR_ATTACHMENT
            | vk::FormatFeatureFlags::COLOR_ATTACHMENT_BLEND
            | vk::FormatFeatureFlags::SAMPLED_IMAGE;

        // ---- memory ----
        let mem = unsafe { instance.get_physical_device_memory_properties(pd) };
        let heaps: Vec<Heap> = (0..mem.memory_heap_count as usize)
            .map(|i| Heap {
                index: i as u32,
                size_bytes: mem.memory_heaps[i].size,
                device_local: mem.memory_heaps[i].flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL),
            })
            .collect();
        let want = vk::MemoryPropertyFlags::DEVICE_LOCAL | vk::MemoryPropertyFlags::HOST_VISIBLE;
        let dl_hv = (0..mem.memory_type_count as usize)
            .filter(|&i| mem.memory_types[i].property_flags.contains(want))
            .map(|i| mem.memory_heaps[mem.memory_types[i].heap_index as usize].size)
            .max()
            .unwrap_or(0);
        let memory = Memory {
            heaps,
            device_local_host_visible_bytes: dl_hv,
            rebar: props.device_type == vk::PhysicalDeviceType::DISCRETE_GPU && dl_hv > 256 * 1024 * 1024,
        };

        // ---- queues ----
        let qprops = unsafe { instance.get_physical_device_queue_family_properties(pd) };
        let families: Vec<QueueFamily> = qprops
            .iter()
            .enumerate()
            .map(|(i, q)| QueueFamily {
                index: i as u32,
                count: q.queue_count,
                graphics: q.queue_flags.contains(vk::QueueFlags::GRAPHICS),
                compute: q.queue_flags.contains(vk::QueueFlags::COMPUTE),
                transfer: q.queue_flags.contains(vk::QueueFlags::TRANSFER),
                timestamp_valid_bits: q.timestamp_valid_bits,
            })
            .collect();
        let queues = Queues {
            dedicated_compute: families.iter().any(|q| q.compute && !q.graphics),
            dedicated_transfer: families.iter().any(|q| q.transfer && !q.graphics && !q.compute),
            families,
        };

        let l = &props.limits;
        let b = |v: vk::Bool32| v != 0;
        let features = Features {
            multi_draw_indirect: b(core.multi_draw_indirect),
            draw_indirect_first_instance: b(core.draw_indirect_first_instance),
            draw_indirect_count: (v12 && b(f12.draw_indirect_count)) || has("VK_KHR_draw_indirect_count"),
            dynamic_rendering: if v13 { b(f13.dynamic_rendering) } else { dyn_ext && b(dyn_render.dynamic_rendering) },
            // core in 1.3 (every 1.3 device supports it); otherwise the extension's feature bit
            extended_dynamic_state: v13 || (has("VK_EXT_extended_dynamic_state") && b(eds1.extended_dynamic_state)),
            extended_dynamic_state2: v13 || (has("VK_EXT_extended_dynamic_state2") && b(eds2.extended_dynamic_state2)),
            extended_dynamic_state3: Eds3 {
                extension: has("VK_EXT_extended_dynamic_state3"),
                polygon_mode: b(eds3.extended_dynamic_state3_polygon_mode),
                depth_clamp_enable: b(eds3.extended_dynamic_state3_depth_clamp_enable),
                logic_op_enable: b(eds3.extended_dynamic_state3_logic_op_enable),
                color_blend_enable: b(eds3.extended_dynamic_state3_color_blend_enable),
                color_blend_equation: b(eds3.extended_dynamic_state3_color_blend_equation),
                color_write_mask: b(eds3.extended_dynamic_state3_color_write_mask),
            },
            sampler_anisotropy: b(core.sampler_anisotropy),
            wide_lines: b(core.wide_lines),
            logic_op: b(core.logic_op),
            depth_clip_control: has("VK_EXT_depth_clip_control") && b(clip.depth_clip_control),
            timestamp_compute_and_graphics: b(l.timestamp_compute_and_graphics),
            descriptor_indexing: DescriptorIndexing {
                core_feature: v12 && b(f12.descriptor_indexing),
                runtime_array: v12 && b(f12.runtime_descriptor_array),
                partially_bound: v12 && b(f12.descriptor_binding_partially_bound),
                sampled_image_update_after_bind: v12 && b(f12.descriptor_binding_sampled_image_update_after_bind),
                non_uniform_sampled_image_indexing: v12 && b(f12.shader_sampled_image_array_non_uniform_indexing),
                variable_descriptor_count: v12 && b(f12.descriptor_binding_variable_descriptor_count),
                max_update_after_bind_sampled_images: if v12 {
                    p12.max_descriptor_set_update_after_bind_sampled_images
                } else {
                    0
                },
            },
            buffer_device_address: v12 && b(f12.buffer_device_address),
            timeline_semaphore: v12 && b(f12.timeline_semaphore),
            synchronization2: if v13 { b(f13.synchronization2) } else { sync2_ext && b(sync2.synchronization2) },
            maintenance4: if v13 { b(f13.maintenance4) } else { maint4_ext && b(maint4.maintenance4) },
            mesh_shader: MeshShader {
                extension: has("VK_EXT_mesh_shader"),
                task_shader: b(mesh.task_shader),
                mesh_shader: b(mesh.mesh_shader),
                max_task_work_group_invocations: mesh_p.max_task_work_group_invocations,
                max_mesh_work_group_invocations: mesh_p.max_mesh_work_group_invocations,
                max_mesh_output_vertices: mesh_p.max_mesh_output_vertices,
                max_mesh_output_primitives: mesh_p.max_mesh_output_primitives,
            },
            ray_tracing: RayTracing {
                acceleration_structure: has("VK_KHR_acceleration_structure") && b(accel.acceleration_structure),
                ray_query: has("VK_KHR_ray_query") && b(rayq.ray_query),
            },
            fragment_shading_rate: FragmentShadingRate {
                extension: has("VK_KHR_fragment_shading_rate"),
                pipeline: b(fsr.pipeline_fragment_shading_rate),
                attachment: b(fsr.attachment_fragment_shading_rate),
            },
        };

        Ok(Caps {
            device_name: cstr_field(&props.device_name),
            device_type: format!("{:?}", props.device_type),
            vendor_id: props.vendor_id,
            device_id: props.device_id,
            api_version: api,
            driver_version_raw: props.driver_version,
            driver_name,
            driver_info,
            driver_id,
            features,
            limits: Limits {
                max_push_constants_size: l.max_push_constants_size,
                max_image_dimension_2d: l.max_image_dimension2_d,
                max_sampler_anisotropy: l.max_sampler_anisotropy,
                timestamp_period_ns: l.timestamp_period,
                subgroup_size: if v11 { subgroup.subgroup_size } else { 0 },
                subgroup_operations: if v11 { subgroup.supported_operations.as_raw() } else { 0 },
                non_coherent_atom_size: l.non_coherent_atom_size,
            },
            formats: Formats {
                d32_sfloat_depth: depth_fmt
                    .optimal_tiling_features
                    .contains(vk::FormatFeatureFlags::DEPTH_STENCIL_ATTACHMENT),
                b8g8r8a8_unorm_color: color_fmt.optimal_tiling_features.contains(color_need),
            },
            memory,
            queues,
            extension_count: exts.len(),
        })
    }
}

/// A NUL-terminated `[c_char; N]` Vulkan string field as a `String` (lossy).
pub(crate) fn cstr_field(raw: &[std::ffi::c_char]) -> String {
    match CStr::from_bytes_until_nul(unsafe { std::slice::from_raw_parts(raw.as_ptr().cast::<u8>(), raw.len()) }) {
        Ok(c) => c.to_string_lossy().into_owned(),
        Err(_) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Case = (&'static str, fn(&mut Caps));

    fn modern() -> Caps {
        let mut c = Caps { api_version: ApiVersion { major: 1, minor: 3, patch: 0 }, ..Caps::default() };
        c.formats = Formats { d32_sfloat_depth: true, b8g8r8a8_unorm_color: true };
        c.features.dynamic_rendering = true;
        c.features.extended_dynamic_state = true;
        c.features.synchronization2 = true;
        c.features.maintenance4 = true;
        c.features.buffer_device_address = true;
        c.features.timeline_semaphore = true;
        c.features.descriptor_indexing = DescriptorIndexing {
            core_feature: true,
            runtime_array: true,
            partially_bound: true,
            sampled_image_update_after_bind: true,
            non_uniform_sampled_image_indexing: true,
            variable_descriptor_count: true,
            max_update_after_bind_sampled_images: 500_000,
        };
        c
    }

    #[test]
    fn api_version_compare() {
        let v = ApiVersion::from_raw(vk::make_api_version(0, 1, 2, 7));
        assert_eq!((v.major, v.minor, v.patch), (1, 2, 7));
        assert!(v.at_least(1, 2));
        assert!(v.at_least(1, 1));
        assert!(!v.at_least(1, 3));
        assert!(!v.at_least(2, 0));
        assert!(ApiVersion { major: 2, minor: 0, patch: 0 }.at_least(1, 3));
    }

    #[test]
    fn default_caps_miss_everything() {
        let c = Caps::default();
        assert!(!c.minimum_met());
        assert_eq!(c.missing().len(), 5);
        assert_eq!(c.tier(), Tier::Baseline);
    }

    #[test]
    fn modern_caps_are_modern() {
        let c = modern();
        assert!(c.minimum_met());
        assert!(c.missing().is_empty());
        assert_eq!(c.tier(), Tier::Modern);
    }

    #[test]
    fn each_minimum_requirement_counts() {
        let cases: [Case; 5] = [
            ("Vulkan 1.2", |c| c.api_version = ApiVersion { major: 1, minor: 1, patch: 0 }),
            ("dynamic rendering", |c| c.features.dynamic_rendering = false),
            ("extended dynamic state", |c| c.features.extended_dynamic_state = false),
            ("D32_SFLOAT depth attachment", |c| c.formats.d32_sfloat_depth = false),
            ("B8G8R8A8_UNORM colour target", |c| c.formats.b8g8r8a8_unorm_color = false),
        ];
        for (what, f) in cases {
            let mut c = modern();
            f(&mut c);
            assert!(!c.minimum_met(), "{what}");
            assert_eq!(c.missing(), vec![what]);
            assert_eq!(c.tier(), Tier::Baseline, "{what}");
        }
    }

    #[test]
    fn baseline_with_1_2_is_not_modern() {
        let mut c = modern();
        c.api_version = ApiVersion { major: 1, minor: 2, patch: 0 };
        assert!(c.minimum_met());
        assert_eq!(c.tier(), Tier::Baseline);
    }

    #[test]
    fn each_modern_requirement_counts() {
        let cases: [Case; 8] = [
            ("sync2", |c| c.features.synchronization2 = false),
            ("maintenance4", |c| c.features.maintenance4 = false),
            ("bda", |c| c.features.buffer_device_address = false),
            ("timeline", |c| c.features.timeline_semaphore = false),
            ("indexing", |c| c.features.descriptor_indexing.core_feature = false),
            ("runtime array", |c| c.features.descriptor_indexing.runtime_array = false),
            ("partially bound", |c| c.features.descriptor_indexing.partially_bound = false),
            ("update after bind", |c| c.features.descriptor_indexing.sampled_image_update_after_bind = false),
        ];
        for (what, f) in cases {
            let mut c = modern();
            f(&mut c);
            assert!(c.minimum_met(), "{what}");
            assert_eq!(c.tier(), Tier::Baseline, "{what}");
        }
        let mut c = modern();
        c.features.descriptor_indexing.non_uniform_sampled_image_indexing = false;
        assert_eq!(c.tier(), Tier::Baseline);
    }

    #[test]
    fn caps_serialise() {
        let json = serde_json::to_string(&modern()).unwrap();
        assert!(json.contains("\"timeline_semaphore\":true"));
    }

    #[test]
    fn cstr_field_stops_at_nul() {
        let mut raw = [0 as std::ffi::c_char; 16];
        for (i, b) in b"lavapipe".iter().enumerate() {
            raw[i] = *b as std::ffi::c_char;
        }
        assert_eq!(cstr_field(&raw), "lavapipe");
        let full = [b'a' as std::ffi::c_char; 4];
        assert_eq!(cstr_field(&full), "");
    }
}
