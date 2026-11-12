//! The Vulkan half of the GPU micro-bench wiring (MB-2): runs `render_vk::microbench` on the device, before the first frame at the start, and as a job of the
//! render thread for Test Again. The decisions, the file and the picks are `gpu_bench.rs`.

use std::sync::{Arc, Mutex, Weak};

use mc_settings::gpu_profile::{self as prof, DeviceKind};
use render_vk::microbench::{self, Clock, Plan};
use render_vk::Device;

use crate::gpu_bench::{self as bench, BenchRun, Start};

/// The device, for Test Again (a weak reference: the renderer owns the device and must be able to drop it).
static DEVICE: Mutex<Weak<Device>> = Mutex::new(Weak::new());

fn flatten(r: &microbench::Results) -> BenchRun {
    BenchRun {
        values: r.values.iter().map(|(id, v)| (id.to_string(), *v, microbench::version_of(id))).collect(),
        unsupported: r.unsupported.iter().map(|u| u.to_string()).collect(),
        failed: r.failed.clone(),
        hung: r.hung,
        fence_clock: r.clock == Clock::Fence,
        wall_ms: r.wall_ms,
    }
}

fn run_bench(device: &Arc<Device>, tests: Option<&[String]>) -> BenchRun {
    let only: Option<Vec<&str>> = tests.map(|t| t.iter().map(String::as_str).collect());
    flatten(&microbench::run(device, &Plan::reference(), only.as_deref()))
}

/// The start (before the emulator owns the queue): decides, measures when it must, publishes the profile and, on the first measurement of this card, sets
/// the LOD's distance and detail. `monitor` is the monitor's size in pixels (the prediction's pixels, plan D5).
pub fn start_on_device(device: &Arc<Device>, monitor: (u32, u32)) {
    *DEVICE.lock().unwrap_or_else(|e| e.into_inner()) = Arc::downgrade(device);
    let caps = device.instance().caps();
    let start = Start {
        dir: bench::game_dir(),
        fingerprint: prof::fingerprint(caps.vendor_id, caps.device_id, caps.driver_version_raw, &caps.driver_id),
        name: caps.device_name.clone(),
        kind: DeviceKind::from_vk(&caps.device_type),
        switches: bench::Switches::from_env(&|k| std::env::var(k).ok()),
        pixels: bench::prediction_pixels(monitor),
        current: microbench::TESTS.to_vec(),
    };
    let started = bench::start_with(&start, bench::now_secs(), &mut |tests| run_bench(device, tests));
    if started.first_measure {
        bench::seed_lod(&started.entry);
    }
    bench::publish(start, started);
}

/// Test Again: the whole bench again, now, between frames. The emulator's worker may hold frames in flight, so the job runs as a sync point of the
/// emulator (every queued command has run, the lock is ours) and waits for the GPU first; the queue is then ours alone. Returns the error text when
/// there is nothing to measure.
pub fn retest() -> Result<(), String> {
    let device = DEVICE.lock().unwrap_or_else(|e| e.into_inner()).upgrade().ok_or_else(|| "the Vulkan device is gone".to_string())?;
    let start = bench::retest_start().ok_or_else(|| "no graphics card profile yet".to_string())?;
    let job = || {
        unsafe {
            let _ = device.raw().device_wait_idle();
        }
        bench::start_with(&start, bench::now_secs(), &mut |tests| run_bench(&device, tests))
    };
    let started = match render_vk::emu::active() {
        Some(emu) => emu.run(|| 0, |_| job()),
        None => job(),
    };
    bench::publish_retest(&start, started);
    Ok(())
}
