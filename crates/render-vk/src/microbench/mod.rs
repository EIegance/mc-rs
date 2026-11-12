//! The GPU micro-bench (`docs/extensions/perf/GPU-MICROBENCH-PLAN.md`, MB-1): a hidden, one-time measurement of the Vulkan device in private offscreen
//! resources, in under 2 seconds, that tells the client how fast the card is. The six base tests are an opaque fill (`fill`, Gpix/s), a blended fill
//! (`blend`), a trilinear texel rate (`tex`, Gtex/s), what 16x anisotropic filtering keeps of it (`aniso`, 1.0 = free), FP32 compute (`alu`, TFLOP/s) and
//! copy bandwidth (`bw`, GB/s), all at the reference size of 1920x1080. Each test sizes itself (a calibration run, a warm-up and the minimum of three timed
//! runs of 2-8 ms each); the whole list stops at the hard cap and marks what was left as missing, so a start resumes where the last one ended.
//!
//! This crate only measures. What the numbers mean (the tiers, the file `gpu-profile.txt`) is `mc-settings`; the trigger rules and the crash marker are the
//! client's `gpu_bench.rs`. The device's queue must be idle and not in use by anything else while [`run`] works (the client runs it before the emulator
//! owns the queue, or as a job of the render thread).

pub mod passes;
pub mod timing;

use std::sync::Arc;
use std::time::{Duration, Instant};

pub use timing::Clock;
use timing::{min_of_runs, pick_n, run_list, Sizing};

use crate::device::Device;
use crate::error::VkError;

/// The tests, with their version: a change to a test's pass bumps its number, and the next start runs only that test again.
pub const TESTS: &[(&str, u32)] = &[("fill", 1), ("blend", 1), ("tex", 1), ("aniso", 1), ("alu", 1), ("bw", 1)];

/// The version of a test (0 for an unknown id).
pub fn version_of(id: &str) -> u32 {
    TESTS.iter().find(|(t, _)| *t == id).map_or(0, |(_, v)| *v)
}

/// The sizes and limits of one run.
#[derive(Clone, Debug)]
pub struct Plan {
    /// The colour target of the fill and texture tests (the reference size).
    pub extent: (u32, u32),
    /// The side of the mipmapped texture (a power of two).
    pub tex_size: u32,
    /// The size of each of the two storage buffers (a multiple of 4096; at least 1 MiB).
    pub buffer_bytes: u64,
    pub sizing: Sizing,
    /// The hard cap on the whole run, setup included.
    pub cap: Duration,
    /// A fence wait longer than this ends the run (`failed=timeout`).
    pub fence_timeout_ms: u64,
    /// Timed runs per test (after the warm-up).
    pub runs: usize,
    /// The warm-up of each test lasts about this long (milliseconds of the test's own work): the clocks are up before the timed runs.
    pub warm_ms: f64,
    /// Before the first test the GPU is kept busy this long (wall milliseconds, fill draws): a card that sleeps at its idle clock is up before anything is timed.
    pub ramp_ms: f64,
}

impl Plan {
    /// The real thing: 1920x1080, a 2048^2 texture, 64 MiB buffers (more than a big GPU's L2), a 2 s cap.
    pub fn reference() -> Plan {
        Plan { extent: (1920, 1080), tex_size: 2048, buffer_bytes: 64 << 20, sizing: Sizing::DEFAULT, cap: Duration::from_secs(2), fence_timeout_ms: 500, runs: 5, warm_ms: 25.0, ramp_ms: 40.0 }
    }

    /// A small run for a software rasteriser (lavapipe in the tests): the numbers are not comparable, only finite and positive.
    pub fn tiny() -> Plan {
        Plan {
            extent: (256, 144),
            tex_size: 256,
            buffer_bytes: 4 << 20,
            sizing: Sizing { target_ms: 2.0, ceiling_ms: 20.0, trusted_ms: 0.5 },
            cap: Duration::from_secs(60),
            fence_timeout_ms: 20_000,
            runs: 2,
            warm_ms: 0.0,
            ramp_ms: 0.0,
        }
    }
}

/// What a run produced.
#[derive(Debug)]
pub struct Results {
    /// `(id, value)` of every test that finished, in the units of the plan's list.
    pub values: Vec<(&'static str, f32)>,
    /// Tests this device cannot run (anisotropic filtering absent).
    pub unsupported: Vec<&'static str>,
    /// Tests the cap or an error kept from running.
    pub missing: Vec<&'static str>,
    /// The error that ended the run (`timeout` for a fence wait over the limit, else the Vulkan error's text).
    pub failed: Option<String>,
    /// A fence wait timed out: the GPU may still be busy, nothing was freed, the device should not be trusted with more.
    pub hung: bool,
    /// `Timestamp` unless some timed submit had to use the wall clock.
    pub clock: Clock,
    /// Milliseconds spent before the first test (resources and pipelines).
    pub setup_ms: f64,
    /// Milliseconds the whole run took.
    pub wall_ms: f64,
}

impl Results {
    pub fn value(&self, id: &str) -> Option<f32> {
        self.values.iter().find(|(t, _)| *t == id).map(|(_, v)| *v)
    }

    /// One line per test, for the example and the log.
    pub fn text(&self) -> String {
        let mut s = String::new();
        for (id, v) in &self.values {
            s.push_str(&format!("{id}={v:.3} "));
        }
        s.push_str(&format!("| clock={} setup={:.0}ms total={:.0}ms", if self.clock == Clock::Timestamp { "timestamp" } else { "fence" }, self.setup_ms, self.wall_ms));
        if !self.missing.is_empty() {
            s.push_str(&format!(" missing={:?}", self.missing));
        }
        if !self.unsupported.is_empty() {
            s.push_str(&format!(" unsupported={:?}", self.unsupported));
        }
        if let Some(f) = &self.failed {
            s.push_str(&format!(" failed={f}"));
        }
        s
    }
}

fn failure_text(e: &VkError) -> String {
    if e.is_fatal_for_device() && !e.is_device_lost() {
        "timeout".to_string()
    } else {
        e.to_string().replace(['\n', '\r'], " ")
    }
}

/// Runs the tests of `only` (all of [`TESTS`] when `None`) on `device` against private resources. Never panics and never leaves the device busy except
/// after a timeout (`Results::hung`).
pub fn run(device: &Arc<Device>, plan: &Plan, only: Option<&[&str]>) -> Results {
    let start = Instant::now();
    let tests: Vec<&'static str> = TESTS.iter().map(|(id, _)| *id).filter(|id| only.is_none_or(|o| o.contains(id))).collect();
    let mut results = Results { values: Vec::new(), unsupported: Vec::new(), missing: Vec::new(), failed: None, hung: false, clock: Clock::Timestamp, setup_ms: 0.0, wall_ms: 0.0 };
    if tests.is_empty() {
        return results;
    }
    let mut gpu = match passes::Gpu::new(device, plan) {
        Ok(g) => g,
        Err(e) => {
            results.failed = Some(failure_text(&e));
            results.missing = tests;
            results.wall_ms = start.elapsed().as_secs_f64() * 1000.0;
            return results;
        }
    };
    results.setup_ms = start.elapsed().as_secs_f64() * 1000.0;
    let mut hung = false;
    if let Err(e) = gpu.ramp(plan.ramp_ms, plan.fence_timeout_ms) {
        hung = e.is_fatal_for_device();
        results.failed = Some(failure_text(&e));
        results.missing = tests;
        results.hung = hung;
        if hung {
            gpu.leak();
        }
        drop(gpu);
        results.wall_ms = start.elapsed().as_secs_f64() * 1000.0;
        return results;
    }
    let outcome = {
        let mut elapsed = || start.elapsed();
        let mut measure = |id: &'static str| measure_test(&mut gpu, plan, id, &mut hung);
        run_list(&tests, &mut elapsed, plan.cap, &mut measure)
    };
    results.values = outcome.values;
    results.unsupported = outcome.unsupported;
    results.missing = outcome.missing;
    results.failed = outcome.failed;
    results.hung = hung;
    if gpu.fence_clock_used {
        results.clock = Clock::Fence;
    }
    if hung {
        gpu.leak();
    }
    drop(gpu);
    results.wall_ms = start.elapsed().as_secs_f64() * 1000.0;
    results
}

/// The milliseconds one repeat of `name` takes: the repeat count from a calibration, the warm-up and the minimum of the timed runs, per repeat.
fn per_repeat(gpu: &mut passes::Gpu, plan: &Plan, name: &str, n0: u32, max_n: u32, hung: &mut bool) -> Result<f64, String> {
    let mut run_n = |n: u32| -> Result<f64, String> {
        gpu.run(name, n, plan.fence_timeout_ms).map_err(|e| {
            if e.is_fatal_for_device() {
                *hung = true;
            }
            failure_text(&e)
        })
    };
    let n = pick_n(&mut run_n, n0, &plan.sizing, max_n)?;
    let ms = min_of_runs(&mut run_n, n, plan.runs, plan.warm_ms)?;
    Ok(ms / f64::from(n))
}

fn measure_test(gpu: &mut passes::Gpu, plan: &Plan, id: &'static str, hung: &mut bool) -> Result<Option<f32>, String> {
    let px = gpu.pixels();
    let v = match id {
        // Gpix/s: pixels per repeat / ms per repeat / 1e6
        "fill" | "blend" => px / per_repeat(gpu, plan, id, 8, 4096, hung)? / 1e6,
        // four fetches per pixel
        "tex" => px * 4.0 / per_repeat(gpu, plan, id, 4, 4096, hung)? / 1e6,
        "aniso" => {
            if !gpu.has_aniso {
                return Ok(None);
            }
            let plain = per_repeat(gpu, plan, "aniso_off", 2, 2048, hung)?;
            let filtered = per_repeat(gpu, plan, "aniso_on", 2, 2048, hung)?;
            // (a card that does the 16x pass faster than the trilinear one by noise keeps 100 %)
            (plain / filtered).min(1.0)
        }
        // TFLOP/s: flops per round / ms per round / 1e9
        "alu" => gpu.alu_flops_per_round() / per_repeat(gpu, plan, id, 64, 1 << 20, hung)? / 1e9,
        // GB/s: bytes per copy / ms per copy / 1e6
        "bw" => gpu.bw_bytes_per_copy() / per_repeat(gpu, plan, id, 4, 4096, hung)? / 1e6,
        _ => return Ok(None),
    };
    Ok(Some(v as f32))
}
