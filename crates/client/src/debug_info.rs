//! The F3 numbers of `GameGui.render` (vanilla: `Minecraft 1.6.4 (fps, chunk updates)`, the render counts, the entity and
//! particle counts, the player's position and the light at it, the memory on the right), and the sandbox's own
//! diagnostics overlay (F6, not vanilla: frame times and a graph, tick rate, chunk updates, the mesh queue, memory).
//!
//! The counters that vanilla keeps as statics or fields of `WorldRenderer` / `Minecraft` are kept here or on the
//! objects that own them: `CHUNK_UPDATES` is `RenderChunk.updateCounter` (a section compiled with blocks in it),
//! `Perf` is `Minecraft.fpsCounter` / `currentFps` / `fpsDebugInfo` plus the sandbox's frame and tick rates.

use crate::gui;
use crate::Ctx;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// `RenderChunk.updateCounter`: the sections compiled with blocks in them since the last whole second.
static CHUNK_UPDATES: AtomicU32 = AtomicU32::new(0);

/// `RenderChunk.compile` with a non-empty region (`updateCounter++`).
pub fn chunk_update() {
    CHUNK_UPDATES.fetch_add(1, Ordering::Relaxed);
}

/// The counts of the last frame: `WorldRenderer.renderChunks` (layer 0: every render chunk of the window is counted,
/// loaded or not) and `WorldRenderer.renderEntities` (`entityCount`, `renderedEntityCount`; `culledEntityCount` is
/// never counted by vanilla, so it is 0).
#[derive(Clone, Copy, Default)]
pub struct RenderCounts {
    pub chunks: i32,
    pub compiled: i32,
    pub invisible: i32,
    pub occluded: i32,
    pub empty: i32,
    pub entities: i32,
    pub rendered_entities: i32,
}

/// `Minecraft.fpsCounter` / `currentFps` / `fpsDebugInfo` (the frames of the last whole second and the chunk updates of
/// it), the sandbox's frame times and its tick rate. Frames that are not drawn (minimized with the background cap) are
/// not counted.
pub struct Perf {
    /// The F6 overlay (not vanilla; off by default).
    pub overlay: bool,
    /// `Minecraft.fpsDebugInfo`: empty until the first whole second, then `N fps, M chunk updates`.
    pub fps_info: String,
    /// The frames of the last second (`(when, took)`, milliseconds), for the current / average / 99th percentile.
    frames: VecDeque<(Instant, f32)>,
    /// The last frame's time (milliseconds).
    pub last_frame_ms: f32,
    /// The last frames' times for the graph (oldest first).
    pub history: VecDeque<f32>,
    frames_this_second: u32,
    ticks_this_second: u32,
    second_start: Instant,
    /// The frames, the client ticks and the chunk updates of the last whole second.
    pub fps: u32,
    pub tps: u32,
    pub chunk_updates: u32,
}

/// `N fps` for the counter: the last whole second's frames, or (before the first second is over) the rate of the last frame.
pub fn counter_text(fps: u32, last_frame_ms: f32) -> String {
    let n = if fps > 0 {
        fps
    } else if last_frame_ms > 0.0 {
        (1000.0 / last_frame_ms) as u32
    } else {
        0
    };
    format!("{n} fps")
}

/// How many frame times the graph shows.
const HISTORY: usize = 120;

impl Default for Perf {
    fn default() -> Self {
        Self::new()
    }
}

impl Perf {
    pub fn new() -> Self {
        Self {
            overlay: false,
            fps_info: String::new(),
            frames: VecDeque::new(),
            last_frame_ms: 0.0,
            history: VecDeque::new(),
            frames_this_second: 0,
            ticks_this_second: 0,
            second_start: Instant::now(),
            fps: 0,
            tps: 0,
            chunk_updates: 0,
        }
    }

    /// The text of the `fps_overlay` counter (VK-D, Rust-only): `N fps`, the frames of the last whole second; during the first second the
    /// last frame's rate.
    pub fn counter_text(&self) -> String {
        counter_text(self.fps, self.last_frame_ms)
    }

    /// One client tick (`Minecraft.tick`).
    pub fn on_tick(&mut self) {
        self.ticks_this_second += 1;
    }

    /// One drawn frame that took `took`; at each whole second `fpsDebugInfo` is set and the counters start over
    /// (`Minecraft.runGameLoop`: `while (getTime() >= timeAtLastSecond + 1000)`).
    pub fn frame(&mut self, took: Duration) {
        let now = Instant::now();
        let ms = took.as_secs_f32() * 1000.0;
        self.last_frame_ms = ms;
        self.frames.push_back((now, ms));
        if self.history.len() == HISTORY {
            self.history.pop_front();
        }
        self.history.push_back(ms);
        self.frames_this_second += 1;
        while self.frames.front().is_some_and(|(t, _)| now.duration_since(*t) > Duration::from_secs(1)) {
            self.frames.pop_front();
        }
        while now.duration_since(self.second_start) >= Duration::from_secs(1) {
            self.fps = self.frames_this_second;
            self.tps = self.ticks_this_second;
            self.chunk_updates = CHUNK_UPDATES.swap(0, Ordering::Relaxed);
            self.fps_info = format!("{} fps, {} chunk updates", self.fps, self.chunk_updates);
            self.frames_this_second = 0;
            self.ticks_this_second = 0;
            self.second_start += Duration::from_secs(1);
        }
    }

    /// The last frame, the average and the 99th percentile over the last second (milliseconds).
    pub fn frame_times(&self) -> (f32, f32, f32) {
        if self.frames.is_empty() {
            return (self.last_frame_ms, 0.0, 0.0);
        }
        let mut v: Vec<f32> = self.frames.iter().map(|&(_, ms)| ms).collect();
        let avg = v.iter().sum::<f32>() / v.len() as f32;
        v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let idx = ((v.len() as f32 * 0.99).ceil() as usize).clamp(1, v.len()) - 1;
        (self.last_frame_ms, avg, v[idx])
    }
}

/// `Runtime.maxMemory()` / `totalMemory()` / `freeMemory()` in bytes. The port has no heap: `max` is the machine's
/// physical memory, `allocated` the committed private memory, `used` the working set (Windows; zeros elsewhere).
#[derive(Clone, Copy)]
pub struct Memory {
    pub used: u64,
    pub allocated: u64,
    pub max: u64,
}

/// How long the figures of [`memory`] are reused (HUD-GUI-REST).
const MEMORY_MAX_AGE: std::time::Duration = std::time::Duration::from_millis(250);

/// `value` if it was taken less than `max_age` before `now`, else `make()` (stored with `now`).
fn cached_at<T: Copy>(slot: &std::cell::Cell<Option<(std::time::Instant, T)>>, now: std::time::Instant, max_age: std::time::Duration, make: impl FnOnce() -> T) -> T {
    if let Some((at, v)) = slot.get() {
        if now.saturating_duration_since(at) < max_age {
            return v;
        }
    }
    let v = make();
    slot.set(Some((now, v)));
    v
}

/// The memory figures of F3 / F6. With `hud_cache` on they are read from the system four times a second, not every frame (two Win32 calls, a good
/// part of F3's frame time; the figures are megabytes, a quarter second old is the same picture); off: every call reads them, as before.
pub fn memory() -> Memory {
    if !crate::ext_options::hud_cache() {
        return crate::frame_log::span("f3_mem", memory_now);
    }
    thread_local! {
        static LAST: std::cell::Cell<Option<(std::time::Instant, Memory)>> = const { std::cell::Cell::new(None) };
    }
    LAST.with(|slot| cached_at(slot, std::time::Instant::now(), MEMORY_MAX_AGE, || crate::frame_log::span("f3_mem", memory_now)))
}

#[cfg(windows)]
fn memory_now() -> Memory {
    #[repr(C)]
    struct ProcessMemoryCounters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
        private_usage: usize,
    }
    #[repr(C)]
    struct MemoryStatusEx {
        length: u32,
        memory_load: u32,
        total_phys: u64,
        avail_phys: u64,
        total_page_file: u64,
        avail_page_file: u64,
        total_virtual: u64,
        avail_virtual: u64,
        avail_extended_virtual: u64,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut std::ffi::c_void;
        fn K32GetProcessMemoryInfo(process: *mut std::ffi::c_void, counters: *mut ProcessMemoryCounters, cb: u32) -> i32;
        fn GlobalMemoryStatusEx(status: *mut MemoryStatusEx) -> i32;
    }
    // SAFETY: plain Win32 calls with correctly sized, zeroed out-parameters
    unsafe {
        let mut pm: ProcessMemoryCounters = std::mem::zeroed();
        pm.cb = std::mem::size_of::<ProcessMemoryCounters>() as u32;
        let mut ms: MemoryStatusEx = std::mem::zeroed();
        ms.length = std::mem::size_of::<MemoryStatusEx>() as u32;
        let ok_pm = K32GetProcessMemoryInfo(GetCurrentProcess(), &mut pm, pm.cb) != 0;
        let ok_ms = GlobalMemoryStatusEx(&mut ms) != 0;
        Memory {
            used: if ok_pm { pm.working_set_size as u64 } else { 0 },
            allocated: if ok_pm { pm.private_usage as u64 } else { 0 },
            max: if ok_ms { ms.total_phys.max(1) } else { 1 },
        }
    }
}

#[cfg(not(windows))]
fn memory_now() -> Memory {
    Memory { used: 0, allocated: 0, max: 1 }
}

/// The graphics device as the renderer reported it (vendor, renderer, version), for the modern F3's right column: OpenGL's three strings, or
/// the Vulkan device's name. Empty until a renderer has started.
static GPU: std::sync::Mutex<(String, String, String)> = std::sync::Mutex::new((String::new(), String::new(), String::new()));

/// Records the graphics device (called once when a renderer starts).
pub fn set_gpu(vendor: &str, renderer: &str, version: &str) {
    *GPU.lock().unwrap_or_else(|e| e.into_inner()) = (vendor.to_string(), renderer.to_string(), version.to_string());
}

/// The graphics device recorded by [`set_gpu`]: (vendor, renderer, version).
pub fn gpu() -> (String, String, String) {
    GPU.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// `String.format("%.Nf", v)` for a double: Java rounds the shortest decimal representation half-up (Rust's `Display`
/// gives that shortest representation; `{:.N}` would round the binary value instead).
pub fn java_fixed(v: f64, digits: usize) -> String {
    use std::fmt::Write;
    if !v.is_finite() {
        return if v.is_nan() { "NaN".into() } else if v > 0.0 { "Infinity".into() } else { "-Infinity".into() };
    }
    thread_local! {
        /// The shortest decimal form of the value (slice VK-A: a `String` and two digit vectors per call, six calls a frame on F3).
        static SHORTEST: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    }
    let mut s = SHORTEST.with(|c| std::mem::take(&mut *c.borrow_mut()));
    s.clear();
    let _ = write!(s, "{}", v.abs());
    let (int_part, frac) = s.split_once('.').unwrap_or((s.as_str(), ""));
    // the result's digits: sign, integer part, '.', `digits` fraction digits (the shortest form's, padded with zeros or cut)
    let mut out: Vec<u8> = Vec::with_capacity(int_part.len() + digits + 3);
    if v.is_sign_negative() {
        out.push(b'-');
    }
    let first = out.len();
    out.extend_from_slice(int_part.as_bytes());
    if digits > 0 {
        out.push(b'.');
        let kept = frac.len().min(digits);
        out.extend_from_slice(&frac.as_bytes()[..kept]);
        out.resize(out.len() + (digits - kept), b'0');
    }
    // (the digit after the last kept one rounds half up, the carry runs through the fraction and then the integer part)
    if frac.len() > digits && frac.as_bytes()[digits] >= b'5' {
        let mut carry = true;
        for d in out[first..].iter_mut().rev() {
            if !carry {
                break;
            }
            match *d {
                b'.' => {}
                b'9' => *d = b'0',
                _ => {
                    *d += 1;
                    carry = false;
                }
            }
        }
        if carry {
            out.insert(first, b'1');
        }
    }
    SHORTEST.with(|c| *c.borrow_mut() = s);
    String::from_utf8(out).expect("ASCII digits")
}

/// The sandbox overlay (F6, not vanilla): frame times with a graph, the tick rate, the chunk updates, the mesh queue,
/// the loaded chunks, the entities, the particles and the memory. `lines` are drawn at the top right, `width` is the
/// GUI's width; the graph is drawn below them.
pub fn draw_overlay(ctx: &mut Ctx, width: i32, lines: &[String], history: &[f32]) {
    let mut y = 24;
    for l in lines {
        let x = width - ctx.font.width(l) - 2;
        gui::draw_string(ctx, l, x, y, 16777215);
        y += 10;
    }
    // the graph: one bar per frame, 1 pixel per millisecond (the 60 fps and 30 fps lines are at 16.7 and 33.3)
    let (w, h) = (HISTORY as i32, 40);
    let (x0, y0) = (width - w - 2, y + 2);
    gui::fill(&mut ctx.tess, x0 - 1, y0 - 1, x0 + w + 1, y0 + h + 1, 0x80000000u32 as i32);
    let n = history.len() as i32;
    for (i, ms) in history.iter().enumerate() {
        let bar = (ms.ceil() as i32).clamp(1, h);
        let rgb: u32 = if *ms <= 16.7 {
            0xFF40C040
        } else if *ms <= 33.4 {
            0xFFE0E040
        } else {
            0xFFE04040
        };
        let color = rgb as i32;
        let x = x0 + w - n + i as i32;
        gui::fill(&mut ctx.tess, x, y0 + h - bar, x + 1, y0 + h, color);
    }
    // the 60 fps line
    gui::fill(&mut ctx.tess, x0, y0 + h - 17, x0 + w, y0 + h - 16, 0x6000FF00u32 as i32);
}

#[cfg(test)]
mod tests {
    /// HUD-GUI-REST: the memory figures are read again only after the age limit, and the first call always reads.
    #[test]
    fn cached_values_are_reused_until_they_are_old() {
        use std::cell::Cell;
        use std::time::{Duration, Instant};
        let slot: Cell<Option<(Instant, u32)>> = Cell::new(None);
        let t0 = Instant::now();
        let age = Duration::from_millis(250);
        assert_eq!(super::cached_at(&slot, t0, age, || 1), 1);
        assert_eq!(super::cached_at(&slot, t0 + Duration::from_millis(249), age, || 2), 1);
        assert_eq!(super::cached_at(&slot, t0 + Duration::from_millis(250), age, || 3), 3);
        // a clock that went back (never with Instant, but the type allows an earlier `now`) reuses the value rather than panicking
        assert_eq!(super::cached_at(&slot, t0, age, || 4), 3);
    }
    use super::{counter_text, java_fixed};

    /// The first version of `java_fixed`, with its vectors of digits: the reference for the one without.
    fn java_fixed_reference(v: f64, digits: usize) -> String {
    if !v.is_finite() {
        return if v.is_nan() { "NaN".into() } else if v > 0.0 { "Infinity".into() } else { "-Infinity".into() };
    }
    let neg = v.is_sign_negative();
    let s = format!("{}", v.abs());
    let (int_part, frac) = s.split_once('.').unwrap_or((s.as_str(), ""));
    let mut int_digits: Vec<u8> = int_part.bytes().map(|b| b - b'0').collect();
    let mut frac_digits: Vec<u8> = frac.bytes().map(|b| b - b'0').collect();
    let round_up = frac_digits.len() > digits && frac_digits[digits] >= 5;
    frac_digits.resize(digits, 0);
    if round_up {
        // carry from the last fraction digit into the integer part
        let mut carry = true;
        for d in frac_digits.iter_mut().rev() {
            if !carry {
                break;
            }
            if *d == 9 {
                *d = 0;
            } else {
                *d += 1;
                carry = false;
            }
        }
        for d in int_digits.iter_mut().rev() {
            if !carry {
                break;
            }
            if *d == 9 {
                *d = 0;
            } else {
                *d += 1;
                carry = false;
            }
        }
        if carry {
            int_digits.insert(0, 1);
        }
    }
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    for d in &int_digits {
        out.push((b'0' + d) as char);
    }
    if digits > 0 {
        out.push('.');
        for d in &frac_digits {
            out.push((b'0' + d) as char);
        }
    }
    out
}

    #[test]
    fn the_fps_counter_shows_the_last_second_or_the_last_frames_rate() {
        assert_eq!(counter_text(144, 5.0), "144 fps");
        assert_eq!(counter_text(0, 8.0), "125 fps");
        assert_eq!(counter_text(0, 0.0), "0 fps");
        assert_eq!(counter_text(1, 1000.0), "1 fps");
    }

    #[test]
    fn java_fixed_agrees_with_the_digit_vector_version() {
        let mut vals: Vec<f64> = vec![
            0.0, -0.0, 1.0, -1.0, 0.5, 0.05, 0.005, 0.0005, 0.95, 0.995, 9.995, 99.9995, 999.99999, 0.1, 0.1 + 0.2, 1e-7, 1.5e-7, 123456789.12345679, 1e21, 1e22,
            1.7976931348623157e308, 5e-324, 64.0, 63.999999, 64.0000049, 64.0000051, -64.0000051, -0.0004, -0.0005, -0.00049999, 0.04999999, 0.0449999,
            f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 2.5, 2.4999, 1.0005, 1.00049,
        ];
        // a spread of positions like the player's, rounded and not
        let mut x = 0x9E3779B97F4A7C15u64;
        for _ in 0..4000 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let f = (x >> 11) as f64 / (1u64 << 53) as f64;
            vals.push((f - 0.5) * 2.0e4);
            vals.push(((f * 1.0e6).round() / 1000.0) - 500.0);
            vals.push(f * 10f64.powi((x % 12) as i32 - 6));
        }
        for v in vals {
            for digits in [0usize, 1, 2, 3, 5, 8] {
                assert_eq!(java_fixed(v, digits), java_fixed_reference(v, digits), "{v:e} with {digits} digits");
            }
        }
    }

    #[test]
    fn java_fixed_rounds_half_up_from_the_shortest_digits() {
        assert_eq!(java_fixed(0.1f32 as f64, 3), "0.100");
        assert_eq!(java_fixed(0.05f32 as f64, 3), "0.050");
        assert_eq!(java_fixed(-12.34565, 5), "-12.34565");
        assert_eq!(java_fixed(1.000005, 5), "1.00001");
        assert_eq!(java_fixed(0.0000049, 5), "0.00000");
        assert_eq!(java_fixed(9.999996, 5), "10.00000");
        assert_eq!(java_fixed(64.5, 0), "65");
        assert_eq!(java_fixed(-0.0, 3), "-0.000");
    }
}
