//! `MC_PROFILE=<dir>` (feature `perf-probe`, off by default; Windows x64): the perf probe's in-process sampling profiler
//! (`crates/mc-server/examples/perf_probe/sampler.rs`, PERF.md section 1) on the client's main thread. At exit
//! `<dir>/profile.txt` gets the self / inclusive shares and the hottest lines, `<dir>/stacks.txt` the collapsed
//! stacks.

#[path = "../../mc-server/examples/perf_probe/sampler.rs"]
#[allow(dead_code)]
mod sampler;

use std::collections::BTreeMap;

static WORKER: std::sync::Mutex<Option<sampler::Sampler>> = std::sync::Mutex::new(None);
static FRAMES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

thread_local! {
    static RUNNING: std::cell::RefCell<Option<(sampler::Sampler, std::path::PathBuf)>> = const { std::cell::RefCell::new(None) };
}

/// The sampling period (`MC_PROFILE_US`, default 1000).
fn period_us() -> u64 {
    std::env::var("MC_PROFILE_US").ok().and_then(|v| v.parse().ok()).unwrap_or(1000)
}

fn gated() -> bool {
    std::env::var_os("MC_PROFILE_FROM").is_some() || std::env::var_os("MC_PROFILE_FROM_FRAME").is_some()
}

/// Starts sampling the calling (main) thread every millisecond if `MC_PROFILE` is set. With `MC_PROFILE_FROM=<bench tick>` or
/// `MC_PROFILE_FROM_FRAME=<frame>` the samplers wait for that point (`poll`), so a profile covers the measured phase only.
pub fn start() {
    let Some(dir) = std::env::var_os("MC_PROFILE") else { return };
    if gated() {
        sampler::GATE.store(false, std::sync::atomic::Ordering::Relaxed);
    }
    let s = sampler::Sampler::start(period_us());
    RUNNING.with(|r| *r.borrow_mut() = Some((s, dir.into())));
    #[cfg(feature = "vulkan")]
    if std::env::var_os("MC_PROFILE_RT").is_some() {
        let _ = render_vk::emu::thread::WORKER_START.set(start_worker);
    }
}

/// On the render thread (`MC_PROFILE_RT=1`): samples it like the main thread; written to `<dir>/rt/` at exit.
#[cfg(feature = "vulkan")]
fn start_worker() {
    *WORKER.lock().unwrap() = Some(sampler::Sampler::start(period_us()));
}

/// Once per frame on the main thread: opens the samplers' gate at `MC_PROFILE_FROM` (bench tick) / `MC_PROFILE_FROM_FRAME`.
pub fn poll() {
    use std::sync::atomic::Ordering;
    if sampler::GATE.load(Ordering::Relaxed) {
        return;
    }
    let frame = FRAMES.fetch_add(1, Ordering::Relaxed) + 1;
    let env = |k: &str| std::env::var(k).ok().and_then(|v| v.parse::<u64>().ok());
    if env("MC_PROFILE_FROM").is_some_and(|t| crate::bench::tick_index() >= t) || env("MC_PROFILE_FROM_FRAME").is_some_and(|f| frame >= f) {
        sampler::GATE.store(true, Ordering::Relaxed);
    }
}

/// Stops and writes the profiles.
pub fn finish() {
    let Some((s, dir)) = RUNNING.with(|r| r.borrow_mut().take()) else { return };
    let samples = s.finish();
    write(samples, &dir);
    if let Some(w) = WORKER.lock().unwrap().take() {
        write(w.finish(), &dir.join("rt"));
    }
}

/// P-0 (`MC_PROFILE_RT=1`): where a sample of the render thread belongs: the emulator's own work (`Inner::*`, the `c_*` command handlers, thunks,
/// region ops, `Prep`, everything under `render_vk` / `client`), the Vulkan driver (a Vulkan call, `ash::*` or a `vk*` entry, whose leaf is outside our
/// crates: the ICD, the loader, a validation layer), or something else (the OS, waits, the allocator outside any Vulkan call).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    Emulation,
    Driver,
    Other,
}

/// Whether a frame is a call into Vulkan: ash's wrappers (`ash::...`, `Device::cmd_*`) or a C entry point (`vkCmdDraw`, `vkQueueSubmit` ...).
fn is_vk_entry(f: &str) -> bool {
    f.starts_with("ash::") || f.contains("::ash::") || f.contains("DeviceV1_") || f.contains("vkCmd") || f.contains("vkQueue") || f.contains("vkAcquire") || f.contains("vkWait") || f.starts_with("vk") && f.chars().nth(2).is_some_and(|c| c.is_ascii_uppercase())
}

/// Whether a frame is code of ours (the emulator, the renderers, the game).
fn is_ours(f: &str) -> bool {
    f.contains("render_vk::") || f.contains("render_gl::") || f.contains("mc_client::") || f.contains("client::") || f.contains("mc_core::") || f.contains("mc_model::")
}

/// The part of a sample whose stack is given leaf first (the samplers' order).
pub fn classify(stack: &[String]) -> Part {
    let Some(leaf) = stack.first() else { return Part::Other };
    let vk = stack.iter().any(|f| is_vk_entry(f));
    if vk && (is_vk_entry(leaf) || !is_ours(leaf)) {
        return Part::Driver;
    }
    if stack.iter().any(|f| is_ours(f)) {
        return Part::Emulation;
    }
    Part::Other
}

/// The Vulkan entry a driver sample is under (the one nearest to the leaf), for the report's list of the commands that cost the most.
fn vk_entry_of(stack: &[String]) -> Option<&str> {
    stack.iter().map(String::as_str).find(|f| is_vk_entry(f))
}

fn write(samples: sampler::Samples, dir: &std::path::Path) {
    let mut syms = sampler::Symbols::new();
    let mut offset = 0usize;
    let mut collapsed: BTreeMap<String, u64> = BTreeMap::new();
    let mut selfw: BTreeMap<String, u64> = BTreeMap::new();
    let mut total: BTreeMap<String, u64> = BTreeMap::new();
    let mut lines: BTreeMap<String, u64> = BTreeMap::new();
    let mut all = 0u64;
    let mut split: BTreeMap<Part, u64> = BTreeMap::new();
    let mut vk_top: BTreeMap<String, u64> = BTreeMap::new();
    for &(_, w, n) in &samples.head {
        let frames = &samples.frames[offset..offset + n as usize];
        offset += n as usize;
        let mut stack: Vec<String> = Vec::new();
        for (i, &a) in frames.iter().enumerate() {
            stack.extend(syms.resolve(a, i > 0).iter().cloned());
        }
        if let Some(p) = stack.iter().position(|f| f.ends_with("mc_client::main")) {
            stack.truncate(p + 1);
        }
        all += w;
        let part = classify(&stack);
        *split.entry(part).or_default() += w;
        if part == Part::Driver {
            if let Some(e) = vk_entry_of(&stack) {
                *vk_top.entry(e.to_string()).or_default() += w;
            }
        }
        if let Some(leaf) = stack.first() {
            *selfw.entry(leaf.clone()).or_default() += w;
            if let Some(l) = sampler::line_of(frames[0]) {
                *lines.entry(format!("{leaf} @ {l}")).or_default() += w;
            }
        }
        let mut seen = std::collections::HashSet::new();
        for f in &stack {
            if seen.insert(f.as_str()) {
                *total.entry(f.clone()).or_default() += w;
            }
        }
        let st: Vec<&str> = stack.iter().rev().map(|s| s.as_str()).collect();
        *collapsed.entry(st.join(";")).or_default() += w;
    }
    let mut out = format!("{} samples, {:.3} Gcycles\n", samples.head.len(), all as f64 / 1e9);
    let top = |m: &BTreeMap<String, u64>, k: usize, out: &mut String| {
        let mut v: Vec<_> = m.iter().collect();
        v.sort_by(|a, b| b.1.cmp(a.1));
        for (f, w) in v.into_iter().take(k) {
            let name: String = f.chars().take(170).collect();
            out.push_str(&format!("  {:6.2}%  {name}\n", *w as f64 * 100.0 / all.max(1) as f64));
        }
    };
    // (P-0: the render thread's emulation / driver split; RT-SPLIT is worth building only when the driver's share is large)
    out.push_str("-- split (emulation = our code; driver = inside a Vulkan call; other = OS, waits)\n");
    for part in [Part::Emulation, Part::Driver, Part::Other] {
        out.push_str(&format!("  {:6.2}%  {part:?}\n", split.get(&part).copied().unwrap_or(0) as f64 * 100.0 / all.max(1) as f64));
    }
    out.push_str("-- driver time by Vulkan entry (share of all samples)\n");
    top(&vk_top, 15, &mut out);
    out.push_str("-- self\n");
    top(&selfw, 60, &mut out);
    out.push_str("-- total (inclusive)\n");
    top(&total, 150, &mut out);
    out.push_str("-- hottest leaf lines\n");
    top(&lines, 40, &mut out);
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::write(dir.join("profile.txt"), out);
    let st: String = collapsed.iter().map(|(s, w)| format!("{s} {w}\n")).collect();
    let _ = std::fs::write(dir.join("stacks.txt"), st);
    eprintln!("[profile] {} samples written to {}", samples.head.len(), dir.display());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stack(frames: &[&str]) -> Vec<String> {
        frames.iter().map(|s| s.to_string()).collect()
    }

    /// The render thread's samples split into the emulator's own work, the driver (a Vulkan call whose leaf is outside our crates) and the rest.
    #[test]
    fn a_sample_is_emulation_driver_or_other() {
        // inside the emulator
        assert_eq!(classify(&stack(&["render_vk::emu::matrix::Mat4::mul", "render_vk::emu::Inner::c_translate", "render_vk::emu::thread::worker"])), Part::Emulation);
        // memmove under a queue push: the CRT leaf under our code is still ours
        assert_eq!(classify(&stack(&["memmove", "render_vk::emu::thread::Threaded::push", "client::main"])), Part::Emulation);
        // inside the ICD: an address with no symbol under `vkCmdDrawIndexed`
        assert_eq!(classify(&stack(&["0x7ffa12345678", "vkCmdDrawIndexed", "ash::device::cmd_draw_indexed", "render_vk::emu::rec::draw"])), Part::Driver);
        // the wrapper itself (the leaf is ash's) counts as the driver's boundary
        assert_eq!(classify(&stack(&["ash::vk::DeviceFnV1_0::cmd_draw", "render_vk::emu::rec::draw"])), Part::Driver);
        // our code called from the driver's callback is ours (the leaf is ours)
        assert_eq!(classify(&stack(&["render_vk::device::validation_callback", "vkQueueSubmit"])), Part::Emulation);
        // a wait in the OS outside any Vulkan call
        assert_eq!(classify(&stack(&["0x7ffa0000", "NtWaitForSingleObject"])), Part::Other);
        assert_eq!(classify(&[]), Part::Other);
        assert_eq!(vk_entry_of(&stack(&["0x1", "vkQueuePresentKHR", "ash::x", "render_vk::frame::end"])), Some("vkQueuePresentKHR"));
    }
}
