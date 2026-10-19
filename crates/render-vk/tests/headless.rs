//! The headless differential-free test: two overlapping triangles at different reverse-Z depths, read back, with the
//! Khronos validation layer on (0 errors, 0 warnings). Needs a Vulkan device: on the GCP VM that is Mesa lavapipe
//! (`mesa-vulkan-drivers`, `vulkan-validationlayers`).
//!
//! Skipping: a machine with no Vulkan at all (no loader, no device, or no validation layer) skips with a `SKIPPED` line,
//! unless it is expected to have one - `MC_VK_REQUIRE=1`, or a lavapipe ICD file installed (the VM) - in which case the
//! test fails.

use render_vk::{Headless, HeadlessOptions, Instance, TriPush, VkError};

const W: u32 = 64;
const H: u32 = 64;
const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];

fn ash_api_1_3() -> u32 {
    (1 << 22) | (3 << 12) // VK_API_VERSION_1_3
}

fn vulkan_required() -> bool {
    std::env::var("MC_VK_REQUIRE").is_ok_and(|v| v == "1")
        || ["/usr/share/vulkan/icd.d/lvp_icd.json", "/etc/vulkan/icd.d/lvp_icd.json"]
            .iter()
            .any(|p| std::path::Path::new(p).exists())
}

/// `Some(instance)` or `None` (skip). Fails when Vulkan is required but unusable.
fn instance(validation: bool) -> Option<Instance> {
    match Instance::new(validation) {
        Ok(i) => Some(i),
        Err(e @ (VkError::Load(_) | VkError::NoDevice | VkError::ValidationUnavailable(_))) => {
            assert!(!vulkan_required(), "Vulkan is required here but unusable: {e}");
            eprintln!("SKIPPED: {e}");
            None
        }
        Err(e) => panic!("instance: {e}"),
    }
}

/// Pixel centres, from clip coordinates: x -> (x + 1) / 2 * W, y -> (y + 1) / 2 * H (Vulkan: y down).
fn px(x: f32, y: f32) -> (u32, u32) {
    (((x + 1.0) / 2.0 * W as f32) as u32, ((y + 1.0) / 2.0 * H as f32) as u32)
}

fn far_red() -> TriPush {
    TriPush { color: [1.0, 0.0, 0.0, 1.0], offset: [-0.2, 0.0], z: 0.25, _pad: 0.0 }
}

fn near_green() -> TriPush {
    TriPush { color: [0.0, 1.0, 0.0, 1.0], offset: [0.2, 0.0], z: 0.75, _pad: 0.0 }
}

fn check(frame: &render_vk::Frame, what: &str) {
    // red alone, overlap, green alone, background (see the geometry in tri.wgsl: base triangle (-.5,-.5) (.5,-.5) (0,.5))
    let (rx, ry) = px(-0.5, -0.3);
    assert_eq!(frame.pixel(rx, ry), RED, "{what}: far triangle alone");
    let (gx, gy) = px(0.5, -0.3);
    assert_eq!(frame.pixel(gx, gy), GREEN, "{what}: near triangle alone");
    let (ox, oy) = px(0.0, -0.3);
    assert_eq!(frame.pixel(ox, oy), GREEN, "{what}: overlap, the nearer triangle wins");
    let (bx, by) = px(0.0, 0.9);
    assert_eq!(frame.pixel(bx, by), BLACK, "{what}: background");
    let (cx, cy) = px(-0.9, -0.9);
    assert_eq!(frame.pixel(cx, cy), BLACK, "{what}: corner");
}

fn count(frame: &render_vk::Frame, c: [u8; 4]) -> usize {
    frame.rgba.as_chunks::<4>().0.iter().filter(|p| **p == c).count()
}

fn run(options: HeadlessOptions) {
    let Some(instance) = instance(true) else { return };
    assert!(instance.validation_enabled());
    {
        let mut h = Headless::with_options(&instance, W, H, options).expect("headless");
        assert_eq!(h.extent(), (W, H));
        // core dynamic rendering on a 1.3 device unless the KHR path is forced
        let core = instance.caps().api_version.at_least(1, 3) && instance.api_version() >= ash_api_1_3();
        assert_eq!(h.uses_khr_dynamic_rendering(), options.force_khr_dynamic_rendering || !core);
        let far_first = h.render(&[far_red(), near_green()]).expect("render far first");
        check(&far_first, "far first");
        let near_first = h.render(&[near_green(), far_red()]).expect("render near first");
        check(&near_first, "near first");
        // the draw order must not change the picture: the depth test, not the paint order, decides
        assert_eq!(far_first.rgba, near_first.rgba, "draw order changed the image");
        // geometry sanity: each triangle is 0.5 clip units^2 = 512 pixels; the nearer one is whole, the far one is cut by it
        let red = count(&far_first, RED);
        let green = count(&far_first, GREEN);
        assert!((500..=524).contains(&green), "green {green}");
        assert!((300..=360).contains(&red), "red {red}");
        // nothing drawn: all background
        let empty = h.render(&[]).expect("render empty");
        assert_eq!(count(&empty, BLACK), (W * H) as usize);
    }
    for m in instance.validation_messages() {
        eprintln!("validation: {m}");
    }
    assert_eq!(instance.validation_errors(), 0, "validation errors");
    assert_eq!(instance.validation_warnings(), 0, "validation warnings");
}

#[test]
fn nearer_triangle_wins_under_validation() {
    run(HeadlessOptions::default());
}

#[test]
fn khr_dynamic_rendering_path_matches() {
    run(HeadlessOptions { force_khr_dynamic_rendering: true });
}

#[test]
fn caps_probe_reports_a_usable_device() {
    let Some(instance) = instance(false) else { return };
    let caps = instance.caps();
    assert!(!caps.device_name.is_empty());
    assert!(caps.api_version.at_least(1, 0));
    assert!(caps.limits.max_push_constants_size >= 128, "Vulkan guarantees 128 bytes");
    assert!(!caps.memory.heaps.is_empty());
    if caps.api_version.at_least(1, 1) {
        assert!(caps.limits.subgroup_size >= 1, "Vulkan 1.1 devices report a subgroup size");
    }
    assert!(caps.queues.families.iter().any(|f| f.graphics));
    assert!(instance.device_list().len() > instance.selected_index());
    // the JSON the example prints
    let json = serde_json::to_value(caps).expect("json");
    assert!(json["features"]["dynamic_rendering"].is_boolean());
    assert!(json["features"]["mesh_shader"]["extension"].is_boolean());
    eprintln!(
        "caps: {} {:?} api {:?} min_met={} missing={:?} tier={:?}",
        caps.device_name,
        caps.device_type,
        caps.api_version,
        caps.minimum_met(),
        caps.missing(),
        caps.tier()
    );
}

#[test]
fn headless_refuses_cleanly_on_a_device_without_the_minimum() {
    // Only the error path is checked, with the real device: Headless::new must be Ok or a typed Missing error, never a panic.
    let Some(instance) = instance(false) else { return };
    match Headless::new(&instance, 8, 8) {
        Ok(_) => assert!(instance.caps().minimum_met() || instance.caps().features.dynamic_rendering),
        Err(VkError::Missing(_)) => assert!(!instance.caps().minimum_met() || !instance.caps().features.dynamic_rendering),
        Err(e) => panic!("{e}"),
    };
}

#[test]
fn validation_is_an_error_when_the_layer_is_missing_not_a_panic() {
    // With a loader but without the layer this returns ValidationUnavailable; with the layer it succeeds. Never a panic.
    match Instance::new(true) {
        Ok(i) => assert!(i.validation_enabled()),
        Err(VkError::ValidationUnavailable(_) | VkError::Load(_) | VkError::NoDevice) => {}
        Err(e) => panic!("{e}"),
    }
}
