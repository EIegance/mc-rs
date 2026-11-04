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

fn write(samples: sampler::Samples, dir: &std::path::Path) {
    let mut syms = sampler::Symbols::new();
    let mut offset = 0usize;
    let mut collapsed: BTreeMap<String, u64> = BTreeMap::new();
    let mut selfw: BTreeMap<String, u64> = BTreeMap::new();
    let mut total: BTreeMap<String, u64> = BTreeMap::new();
    let mut lines: BTreeMap<String, u64> = BTreeMap::new();
    let mut all = 0u64;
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
