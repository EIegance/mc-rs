//! `MC_FRAME_LOG=<file>`: the main thread's CPU time per frame, split by named spans (PERF.md round 2). Off unless
//! the variable is set; then each [`span`] adds its thread-cycle time (`QueryThreadCycleTime`, so time spent waiting
//! for a core or for the GPU / vsync is not counted) to the frame's row, and [`end_frame`] closes the row. At exit
//! ([`finish`]) the file gets a summary (per span: total, median / p90 / max per frame) and the rows.
//! Nothing here changes what is drawn.

use std::cell::RefCell;
use std::collections::BTreeMap;

struct Log {
    path: std::path::PathBuf,
    hz: f64,
    names: Vec<&'static str>,
    frame: Vec<u64>,
    rows: Vec<(Vec<u64>, f64)>,
    frame_start_wall: std::time::Instant,
    depth: usize,
    /// The cycle count at the previous [`lap`] (or the frame's start).
    lap_at: u64,
    /// The cycle count at the previous [`end_frame`]: the frame's whole CPU time is `cpu_total`.
    cpu_at: u64,
}

thread_local! {
    static LOG: RefCell<Option<Log>> = const { RefCell::new(None) };
    /// The flight recorder's clock at the last lap (or the world span's start).
    static FLIGHT_LAP: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}

#[cfg(windows)]
fn cycles() -> u64 {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentThread() -> *mut std::ffi::c_void;
        fn QueryThreadCycleTime(h: *mut std::ffi::c_void, cycles: *mut u64) -> i32;
    }
    let mut c = 0u64;
    unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut c) };
    c
}

/// Linux: the thread's CPU time in nanoseconds (`CLOCK_THREAD_CPUTIME_ID`), so a loaded VM (other jobs on the cores) does not make the spans longer
/// (the RD 80 timing path runs headless on a shared VM).
#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
fn cycles() -> u64 {
    #[repr(C)]
    struct Timespec {
        tv_sec: i64,
        tv_nsec: i64,
    }
    extern "C" {
        fn clock_gettime(clock: i32, tp: *mut Timespec) -> i32;
    }
    const CLOCK_THREAD_CPUTIME_ID: i32 = 3;
    let mut ts = Timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { clock_gettime(CLOCK_THREAD_CPUTIME_ID, &mut ts) };
    ts.tv_sec as u64 * 1_000_000_000 + ts.tv_nsec as u64
}

#[cfg(not(any(windows, all(target_os = "linux", target_pointer_width = "64"))))]
fn cycles() -> u64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_nanos() as u64
}

fn rate() -> f64 {
    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        let t = std::time::Instant::now();
        let a = unsafe { core::arch::x86_64::_rdtsc() };
        while t.elapsed().as_millis() < 100 {}
        let b = unsafe { core::arch::x86_64::_rdtsc() };
        (b - a) as f64 / t.elapsed().as_secs_f64()
    }
    #[cfg(not(all(windows, target_arch = "x86_64")))]
    {
        1e9
    }
}

/// With `MC_FRAME_LOG` set (any thread): runs `f` and prints `[frame-log] <what>: <ms> ms cpu` (this thread's cycles,
/// plus `f`'s wall time); otherwise just runs `f`.
pub fn timed<R>(what: &str, f: impl FnOnce() -> R) -> R {
    if std::env::var_os("MC_FRAME_LOG").is_none() {
        return f();
    }
    static HZ: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
    let hz = *HZ.get_or_init(rate);
    let (c0, w0) = (cycles(), std::time::Instant::now());
    let r = f();
    eprintln!("[frame-log] {what}: {:.1} ms cpu, {:.1} ms wall", (cycles() - c0) as f64 * 1000.0 / hz, w0.elapsed().as_secs_f64() * 1000.0);
    r
}

/// Starts logging if `MC_FRAME_LOG` is set (call once, on the main thread).
pub fn init() {
    crate::alloc_count::init();
    let Some(path) = std::env::var_os("MC_FRAME_LOG") else { return };
    let hz = rate();
    LOG.with(|l| {
        *l.borrow_mut() = Some(Log {
            path: path.into(),
            hz,
            names: Vec::new(),
            frame: Vec::new(),
            rows: Vec::new(),
            frame_start_wall: std::time::Instant::now(),
            depth: 0,
            lap_at: 0,
            cpu_at: 0,
        })
    });
}

/// Whether `MC_FRAME_LOG` is on: the callers that only feed the log (statistics read off other threads, locks) skip them otherwise.
pub fn enabled() -> bool {
    LOG.with(|l| l.borrow().is_some())
}

/// Runs `f`, adding its CPU time to span `name` of the current frame. Nested spans count in both (the outer one is
/// inclusive). A span that names a subsystem (`gui`, `terrain`, `entities`, `particles`) also tags the emulator's profile
/// (`render_gl::emu_tag`, `MC_EMU_PROFILE`) with that subsystem while `f` runs; nothing else changes with or without the log.
pub fn span<R>(name: &'static str, f: impl FnOnce() -> R) -> R {
    let tag = render_gl::emu_tag::enter_span(name);
    // (PERF-FLIGHT-1104: the flight recorder keeps the wall-clock time of the main stages of every frame, with or without the log)
    let stage = if crate::flight::enabled() { crate::flight::stage_of(name) } else { None };
    if matches!(stage, Some(crate::flight::Stage::World | crate::flight::Stage::Gui)) {
        FLIGHT_LAP.set(Some(std::time::Instant::now()));
    }
    let r = match stage {
        Some(stage) => {
            let t0 = std::time::Instant::now();
            let r = span_timed(name, f);
            crate::flight::stage_add(stage, t0.elapsed().as_micros() as u64);
            r
        }
        None => span_timed(name, f),
    };
    render_gl::emu_tag::restore(tag);
    r
}

/// `#off!<name>`: the counter of the time a span was not on the CPU (leaked once per span name).
fn off_name(name: &'static str) -> &'static str {
    static NAMES: std::sync::Mutex<Vec<(&'static str, &'static str)>> = std::sync::Mutex::new(Vec::new());
    let mut v = NAMES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, n)) = v.iter().find(|(k, _)| std::ptr::eq(*k, name) || *k == name) {
        return n;
    }
    let n: &'static str = Box::leak(format!("#off!{name}").into_boxed_str());
    v.push((name, n));
    n
}

fn span_timed<R>(name: &'static str, f: impl FnOnce() -> R) -> R {
    let on = LOG.with(|l| {
        let _untracked = crate::alloc_count::untracked();
        let mut l = l.borrow_mut();
        match l.as_mut() {
            Some(log) => {
                log.depth += 1;
                true
            }
            None => false,
        }
    });
    if !on {
        return f();
    }
    let c0 = cycles();
    let w0 = std::time::Instant::now();
    let r = f();
    let dc = cycles() - c0;
    let wall_us = w0.elapsed().as_micros() as u64;
    LOG.with(|l| {
        let _untracked = crate::alloc_count::untracked();
        if let Some(log) = l.borrow_mut().as_mut() {
            log.depth -= 1;
            // (the time the thread was not running in this span: waits for a lock, the worker, the OS; `#off!<span>`, microseconds, from 1 ms up)
            let cpu_us = (dc as f64 * 1e6 / log.hz) as u64;
            if wall_us > cpu_us + 1000 {
                let n = off_name(name);
                let i = match log.names.iter().position(|x| *x == n) {
                    Some(i) => i,
                    None => {
                        log.names.push(n);
                        log.names.len() - 1
                    }
                };
                if log.frame.len() <= i {
                    log.frame.resize(i + 1, 0);
                }
                log.frame[i] += wall_us - cpu_us;
            }
            let i = match log.names.iter().position(|n| *n == name) {
                Some(i) => i,
                None => {
                    log.names.push(name);
                    log.names.len() - 1
                }
            };
            if log.frame.len() <= i {
                log.frame.resize(i + 1, 0);
            }
            log.frame[i] += dc;
        }
    });
    r
}

/// Adds the thread's CPU time since the previous `lap` (or the start of the frame) to span `name`: a sequence of laps splits a
/// stretch of code without wrapping it in closures (Q19). Nothing when the log is off.
pub fn lap(name: &'static str) {
    let _untracked = crate::alloc_count::untracked();
    // (PERF-ENT-FARM: the recorder's world sub-stages, wall-clock since the lap before or the world's start; one clock read per lap)
    if crate::flight::enabled() {
        let now = std::time::Instant::now();
        if let Some(t) = FLIGHT_LAP.replace(Some(now)) {
            if let Some(stage) = crate::flight::lap_stage(name) {
                crate::flight::stage_add(stage, now.duration_since(t).as_micros() as u64);
            }
        }
    }
    if name != "cpu_other" {
        crate::gpu_marks::mark(name);
    }
    LOG.with(|l| {
        if let Some(log) = l.borrow_mut().as_mut() {
            let now = cycles();
            let dc = if log.lap_at == 0 { 0 } else { now - log.lap_at };
            log.lap_at = now;
            let i = match log.names.iter().position(|x| *x == name) {
                Some(i) => i,
                None => {
                    log.names.push(name);
                    log.names.len() - 1
                }
            };
            if log.frame.len() <= i {
                log.frame.resize(i + 1, 0);
            }
            log.frame[i] += dc;
        }
    });
}

/// Adds `n` to the counter `name` of the current frame (a name starting with `#`: reported as a count, not as time).
pub fn count(name: &'static str, n: u64) {
    let _untracked = crate::alloc_count::untracked();
    LOG.with(|l| {
        if let Some(log) = l.borrow_mut().as_mut() {
            let i = match log.names.iter().position(|x| *x == name) {
                Some(i) => i,
                None => {
                    log.names.push(name);
                    log.names.len() - 1
                }
            };
            if log.frame.len() <= i {
                log.frame.resize(i + 1, 0);
            }
            log.frame[i] += n;
        }
    });
}

/// Closes the frame's row (its wall time is from the previous call).
pub fn end_frame() {
    let _untracked = crate::alloc_count::untracked();
    crate::alloc_count::frame();
    crate::mesh_order_log::frame();
    lap("cpu_other");
    LOG.with(|l| {
        if let Some(log) = l.borrow_mut().as_mut() {
            let now = cycles();
            let dc = if log.cpu_at == 0 { 0 } else { now - log.cpu_at };
            log.cpu_at = now;
            let i = match log.names.iter().position(|x| *x == "cpu_total") {
                Some(i) => i,
                None => {
                    log.names.push("cpu_total");
                    log.names.len() - 1
                }
            };
            if log.frame.len() <= i {
                log.frame.resize(i + 1, 0);
            }
            log.frame[i] += dc;
            let row = std::mem::take(&mut log.frame);
            let wall = log.frame_start_wall.elapsed().as_secs_f64();
            log.frame_start_wall = std::time::Instant::now();
            log.lap_at = cycles();
            log.rows.push((row, wall));
        }
    });
}

/// Writes the summary and the rows (at exit).
pub fn finish() {
    crate::alloc_count::finish();
    LOG.with(|l| {
        let Some(log) = l.borrow_mut().take() else { return };
        let ms = |c: u64| c as f64 * 1000.0 / log.hz;
        let val = |i: usize, c: u64| if log.names[i].starts_with('#') { c as f64 } else { ms(c) };
        let mut out = String::new();
        out.push_str(&format!("frames {}\n", log.rows.len()));
        // the first frames load the world: report them apart
        let skip = log.rows.len().min(5);
        let mut per: BTreeMap<usize, Vec<f64>> = BTreeMap::new();
        for (row, _) in &log.rows[skip..] {
            for i in 0..log.names.len() {
                per.entry(i).or_default().push(val(i, row.get(i).copied().unwrap_or(0)));
            }
        }
        let mut walls: Vec<f64> = log.rows[skip..].iter().map(|r| r.1 * 1000.0).collect();
        walls.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let q = |v: &[f64], f: f64| if v.is_empty() { 0.0 } else { v[((v.len() - 1) as f64 * f) as usize] };
        out.push_str(&format!("{:<22} {:>10} {:>9} {:>9} {:>9}   (ms cpu; frames after the first {skip})\n", "span", "total", "median", "p90", "max"));
        for (i, mut v) in per {
            let total: f64 = v.iter().sum();
            v.sort_by(|a, b| a.partial_cmp(b).unwrap());
            out.push_str(&format!("{:<22} {:>10.1} {:>9.3} {:>9.3} {:>9.3}\n", log.names[i], total, q(&v, 0.5), q(&v, 0.9), q(&v, 1.0)));
        }
        out.push_str(&format!("{:<22} {:>10.1} {:>9.3} {:>9.3} {:>9.3}\n", "(wall per frame)", walls.iter().sum::<f64>(), q(&walls, 0.5), q(&walls, 0.9), q(&walls, 1.0)));
        out.push_str("rows: frame wall_ms then each span's ms in the order above\n");
        out.push_str(&format!("names {}\n", log.names.join(" ")));
        for (k, (row, wall)) in log.rows.iter().enumerate() {
            let cols: Vec<String> = (0..log.names.len()).map(|i| format!("{:.3}", val(i, row.get(i).copied().unwrap_or(0)))).collect();
            out.push_str(&format!("{k} {:.3} {}\n", wall * 1000.0, cols.join(" ")));
        }
        let _ = std::fs::write(&log.path, out);
        eprintln!("[frame-log] {} frames written to {}", log.rows.len(), log.path.display());
    });
}
