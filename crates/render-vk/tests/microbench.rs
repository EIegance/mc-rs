//! MB-1 on a real device (lavapipe on the VM; any Vulkan device elsewhere; skips where there is none): the bench finishes, every value is finite and
//! positive, the timestamps are the clock, the validation layer stays quiet, a second run and a partial run work, and the cap marks the rest missing.

use std::sync::Arc;
use std::time::Duration;

use render_vk::microbench::{self, Clock, Plan, TESTS};
use render_vk::{Device, Instance, VkError};

fn vulkan_required() -> bool {
    std::env::var("MC_VK_REQUIRE").is_ok_and(|v| v == "1") || ["/usr/share/vulkan/icd.d/lvp_icd.json", "/etc/vulkan/icd.d/lvp_icd.json"].iter().any(|p| std::path::Path::new(p).exists())
}

fn device(validation: bool) -> Option<(Arc<Device>, Arc<render_vk::instance::Counters>)> {
    let instance = match Instance::new(validation) {
        Ok(i) => Arc::new(i),
        Err(e @ (VkError::Load(_) | VkError::NoDevice | VkError::ValidationUnavailable(_) | VkError::Unsupported(_))) => {
            assert!(!vulkan_required() || validation, "Vulkan is required here but unusable: {e}");
            eprintln!("SKIPPED: {e}");
            return None;
        }
        Err(e) => panic!("instance: {e}"),
    };
    let counters = instance.counters();
    match Device::new(instance, None) {
        Ok(d) => Some((d, counters)),
        Err(e @ (VkError::NoDevice | VkError::Missing(_))) => {
            assert!(!vulkan_required(), "Vulkan is required here but unusable: {e}");
            eprintln!("SKIPPED: {e}");
            None
        }
        Err(e) => panic!("device: {e}"),
    }
}

fn rig() -> Option<(Arc<Device>, Arc<render_vk::instance::Counters>)> {
    // (the validation layer where it exists, as the other rigs do)
    device(true).or_else(|| device(false))
}

#[test]
fn the_tiny_bench_finishes_with_finite_positive_numbers_and_no_validation_errors() {
    let Some((dev, counters)) = rig() else { return };
    let r = microbench::run(&dev, &Plan::tiny(), None);
    eprintln!("{}", r.text());
    assert!(r.failed.is_none() && !r.hung, "{:?}", r.failed);
    assert!(r.missing.is_empty(), "{:?}", r.missing);
    let aniso = dev.max_anisotropy() > 1.0;
    for (id, _) in TESTS {
        if *id == "aniso" && !aniso {
            assert!(r.unsupported.contains(id));
            continue;
        }
        let v = r.value(id).unwrap_or_else(|| panic!("{id} has no value: {}", r.text()));
        assert!(v.is_finite() && v > 0.0, "{id} = {v}");
    }
    // the filter ratio is a share of the trilinear rate
    if let Some(a) = r.value("aniso") {
        assert!(a <= 1.0);
    }
    assert_eq!(r.clock, Clock::Timestamp, "this queue has timestamps");
    assert!(r.wall_ms > 0.0 && r.setup_ms > 0.0 && r.setup_ms <= r.wall_ms);
    drop(dev);
    assert_eq!((counters.errors(), counters.warnings()), (0, 0), "{:?}", counters.messages());
}

#[test]
fn a_second_run_and_a_partial_run_on_the_same_device_work() {
    let Some((dev, _)) = rig() else { return };
    let plan = Plan::tiny();
    let only = ["fill", "alu"];
    let a = microbench::run(&dev, &plan, Some(&only));
    assert_eq!(a.values.iter().map(|(i, _)| *i).collect::<Vec<_>>(), only);
    assert!(a.failed.is_none() && a.missing.is_empty());
    let b = microbench::run(&dev, &plan, Some(&only));
    assert_eq!(b.values.len(), 2);
    // an empty list does no GPU work at all
    let none = microbench::run(&dev, &plan, Some(&[]));
    assert!(none.values.is_empty() && none.missing.is_empty() && none.failed.is_none());
    // a list of ids this bench does not know runs nothing
    let unknown = microbench::run(&dev, &plan, Some(&["nope"]));
    assert!(unknown.values.is_empty());
}

#[test]
fn a_cap_that_is_already_over_leaves_every_test_missing() {
    let Some((dev, _)) = rig() else { return };
    let plan = Plan { cap: Duration::ZERO, ..Plan::tiny() };
    let r = microbench::run(&dev, &plan, None);
    assert!(r.values.is_empty());
    assert_eq!(r.missing.len(), TESTS.len());
    assert!(r.failed.is_none());
}
