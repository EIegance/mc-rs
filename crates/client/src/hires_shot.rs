//! HIRES-SHOT (**not vanilla**, an extension; Vulkan only): the High-Res Screenshot key (Shift + F2 by default, `key.hiresshot` in Controls) draws
//! one frame offscreen at the window's size times the `screenshot_scale` setting (1x to 4x) and saves it as a PNG beside the F2 pictures:
//! `2026-11-16_17.02.11_4x.png`. Plain F2 is vanilla's and does not change.
//!
//! The frame replaces the one the loop would draw next (it is not presented: the window keeps the last picture for that one frame). The game
//! runs its ordinary frame with `Ctx.display_width / height` multiplied, so the world, the HUD, the hand and the chat all show exactly as on
//! screen, only sharper: the GUI keeps its scaled size (`gui_base` hands the unscaled window size to `scaled`, the GUI units stay what they
//! were, the pixels per unit grow), lines grow by the scale (`render_vk::emu::set_pixel_scale`), the LOD's detail is in 1080p units already.
//! The renderer makes the colour and depth targets for the frame (`Renderer::begin_hires`) and frees them right after (`end_hires`).
//!
//! A picture the device cannot make (beyond the largest image side, or not fitting in the graphics memory) is made at the next smaller step
//! that does, and the chat line says so. The PNG is encoded and written by a thread of its own, the chat line comes when the file is there.
//!
//! This file holds the pure parts (steps, sizes, names, key dispatch) and the state the main loop reads; the frame itself is `Game::hires_*`
//! in `main.rs`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

/// The registry key of the scale (a slider over [`STEPS`]; the store holds the word, `1.25`, `2`, ...).
pub const SETTING: &str = "screenshot_scale";
/// The notches of the slider, in per cent of the window's size.
pub const STEPS: [u32; 8] = [100, 125, 150, 175, 200, 250, 300, 400];
/// 2x (user 2026-11-16).
pub const DEFAULT_PERCENT: u32 = 200;

/// The binding of the key in `options.txt` (`key_key.hiresshot`).
pub const KEY_NAME: &str = "key.hiresshot";
/// Its place in `GameOptions.keys` (after the ragdoll key).
pub const KEY_INDEX: usize = crate::ragdoll::KEY_INDEX + 1;
/// LWJGL's `Keyboard.KEY_F2`.
pub const KEY_F2: i32 = 60;
/// A binding that needs Shift held: the key code with this bit (LWJGL's codes are below 256, the mouse buttons negative).
pub const SHIFT_FLAG: i32 = 1 << 10;
/// Shift + F2.
pub const DEFAULT_KEY: i32 = KEY_F2 | SHIFT_FLAG;
/// No binding (Escape in Controls takes it off).
pub const NO_KEY: i32 = 0;

/// Graphics memory one pixel of the frame needs: the colour and the depth of the two frame slots, the world target (and the anti-aliasing's)
/// at the most, the readback. A guess on the safe side; the targets that really fail to be made are caught by `begin_hires` as well.
pub const BYTES_PER_PIXEL: u64 = 48;
/// The share of the device-local memory a picture may plan on.
pub const MEMORY_SHARE_PERCENT: u64 = 60;
/// Host memory one pixel of the picture needs: the 3-byte copy handed to the writer, the readback copy (4 bytes) and the conversion of an HDR
/// frame, with some slack (RENDER-FIX-BD, F6: these are infallible allocations, a failed one aborts the process and loses the unsaved world).
pub const HOST_BYTES_PER_PIXEL: u64 = 12;
/// The share of the free physical memory a picture may plan on.
pub const HOST_SHARE_PERCENT: u64 = 50;

/// The free physical memory in bytes (0 = unknown: no host memory test).
#[cfg(windows)]
pub fn host_available() -> u64 {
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
        fn GlobalMemoryStatusEx(status: *mut MemoryStatusEx) -> i32;
    }
    // SAFETY: a plain Win32 call with a correctly sized, zeroed out-parameter
    unsafe {
        let mut ms: MemoryStatusEx = std::mem::zeroed();
        ms.length = std::mem::size_of::<MemoryStatusEx>() as u32;
        if GlobalMemoryStatusEx(&mut ms) != 0 {
            ms.avail_phys
        } else {
            0
        }
    }
}

/// The free physical memory in bytes (`MemAvailable` of `/proc/meminfo`; 0 = unknown: no host memory test).
#[cfg(not(windows))]
pub fn host_available() -> u64 {
    std::fs::read_to_string("/proc/meminfo").map(|t| mem_available_of(&t)).unwrap_or(0)
}

/// `MemAvailable` of a `/proc/meminfo` text, bytes (0 when absent).
#[cfg_attr(windows, allow(dead_code))]
fn mem_available_of(meminfo: &str) -> u64 {
    meminfo
        .lines()
        .find_map(|l| l.strip_prefix("MemAvailable:"))
        .and_then(|v| v.split_whitespace().next())
        .and_then(|n| n.parse::<u64>().ok())
        .map_or(0, |kb| kb.saturating_mul(1024))
}

/// A zeroed buffer of `len` bytes, or `None` when the memory is not there (instead of the abort `vec![0; len]` ends in).
pub fn try_zeroed(len: usize) -> Option<Vec<u8>> {
    let mut v = Vec::new();
    v.try_reserve_exact(len).ok()?;
    v.resize(len, 0);
    Some(v)
}

/// `(left, right) Shift` and `(left, right) Control` (LWJGL codes): a key that is only a modifier cannot be bound as the key of a combination.
pub fn is_modifier(code: i32) -> bool {
    matches!(code, 42 | 54 | 29 | 157)
}

// ---- the steps ----------------------------------------------------------------------------------------------------------------------------

/// The step the word of the setting names: the nearest of [`STEPS`] (`2`, `1.25`, `200%` all work); the default for a word that is no number.
pub fn percent_of_word(word: Option<&str>) -> u32 {
    let Some(x) = word.and_then(|w| w.trim().trim_end_matches(['x', 'X']).parse::<f64>().ok()).filter(|x| x.is_finite() && *x > 0.0) else {
        return DEFAULT_PERCENT;
    };
    let wanted = x * 100.0;
    *STEPS.iter().min_by(|a, b| (f64::from(**a) - wanted).abs().total_cmp(&(f64::from(**b) - wanted).abs())).unwrap_or(&DEFAULT_PERCENT)
}

/// The file text of a step: `1`, `1.25`, `2`.
pub fn scale_text(percent: u32) -> String {
    let (whole, frac) = (percent / 100, percent % 100);
    if frac == 0 {
        whole.to_string()
    } else {
        format!("{whole}.{frac:02}").trim_end_matches('0').to_string()
    }
}

/// The suffix of the file name and the label of the slider: `4x`, `1.25x`.
pub fn suffix(percent: u32) -> String {
    format!("{}x", scale_text(percent))
}

/// The scale now (the store's word, live; the default without one).
pub fn current_percent() -> u32 {
    let word = crate::settings_store::with(|s| s.effective(SETTING, &|name| std::env::var(name).ok()));
    percent_of_word(word.as_deref())
}

/// The scale as the settings screens show it: the file text of the step now.
pub fn word() -> String {
    scale_text(current_percent())
}

/// The next smaller step, if there is one.
pub fn lower(percent: u32) -> Option<u32> {
    STEPS.iter().rev().copied().find(|s| *s < percent)
}

// ---- the size -----------------------------------------------------------------------------------------------------------------------------

/// The picture's size for a window of `base` pixels: each side times the scale, rounded to whole pixels, at least 1.
pub fn target_size(base: (u32, u32), percent: u32) -> (u32, u32) {
    let f = |n: u32| ((u64::from(n.max(1)) * u64::from(percent) + 50) / 100).max(1) as u32;
    (f(base.0), f(base.1))
}

/// Whether a picture of `size` is within the device's limits: each side up to `max_dim`, and the memory it plans on within the budget
/// (`vram` is the largest device-local heap, `host_free` the free physical memory; 0 = unknown, no memory test).
pub fn fits(size: (u32, u32), max_dim: u32, vram: u64, host_free: u64) -> bool {
    if size.0 > max_dim || size.1 > max_dim {
        return false;
    }
    let px = u64::from(size.0) * u64::from(size.1);
    (vram == 0 || px * BYTES_PER_PIXEL <= vram / 100 * MEMORY_SHARE_PERCENT) && (host_free == 0 || px * HOST_BYTES_PER_PIXEL <= host_free / 100 * HOST_SHARE_PERCENT)
}

/// What the key will make: the step (`wanted`, or the largest step below it that fits) and the size. The 1x picture is always planned, even when it
/// does not fit: it is the window's own size.
pub fn plan(base: (u32, u32), wanted: u32, max_dim: u32, vram: u64, host_free: u64) -> (u32, (u32, u32)) {
    let mut p = wanted;
    loop {
        let size = target_size(base, p);
        match lower(p) {
            Some(next) if !fits(size, max_dim, vram, host_free) => p = next,
            _ => return (p, size),
        }
    }
}

// ---- the file -----------------------------------------------------------------------------------------------------------------------------

/// `<stamp>_<suffix>.png`, with `_2`, `_3`, ... when the name is taken (vanilla's `nextScreenshotFile` rule).
pub fn file_in(dir: &Path, stamp: &str, percent: u32) -> PathBuf {
    crate::hotkeys::next_file(dir, &format!("{stamp}_{}", suffix(percent)))
}

// ---- the key ------------------------------------------------------------------------------------------------------------------------------

/// What a key press asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shot {
    /// F2: vanilla's picture.
    Normal,
    /// The High-Res Screenshot key.
    HiRes,
}

/// Whether the press of `code` (with Shift held or not) is the binding `bound`: the code must be the bound key's, and a binding with the Shift bit
/// needs Shift (one without it takes the key with or without).
pub fn binding_matches(bound: i32, code: i32, shift: bool) -> bool {
    // (KEYBIND-MOUSE: a mouse button binding, `button - 100`, is plain: it has no Shift bit)
    if bound < 0 {
        return bound == code;
    }
    if bound == NO_KEY {
        return false;
    }
    let key = bound & !SHIFT_FLAG;
    key == code && (shift || bound & SHIFT_FLAG == 0)
}

/// The screenshot a press asks for: the High-Res key first (Shift + F2 is not F2's picture too), then plain F2.
pub fn shot_for(code: i32, shift: bool, bound: i32) -> Option<Shot> {
    if binding_matches(bound, code, shift) {
        Some(Shot::HiRes)
    } else if code == KEY_F2 {
        Some(Shot::Normal)
    } else {
        None
    }
}

/// The key as a Controls button shows it: `None` unbound, `Shift + F2`.
pub fn key_text(code: i32, key_name: &dyn Fn(i32) -> String) -> String {
    if code == NO_KEY {
        return "None".to_string();
    }
    if code > 0 && code & SHIFT_FLAG != 0 {
        format!("Shift + {}", key_name(code & !SHIFT_FLAG))
    } else {
        key_name(code)
    }
}

/// The binding a Controls press makes: the key with the Shift bit when Shift is held. A key that is only a modifier (`None`: the press is taken
/// as the start of a combination) and the mouse buttons (`None`: the Controls screen binds `button - 100` itself) are not bound here.
pub fn binding_of_press(code: i32, shift: bool) -> Option<i32> {
    if code <= 0 || is_modifier(code) {
        return None;
    }
    Some(if shift { code | SHIFT_FLAG } else { code })
}

/// Escape takes the High-Res Screenshot key's binding off, as it does for the other keys that have a default but no vanilla meaning.
pub fn unbindable(name: &str) -> bool {
    name == KEY_NAME
}

// ---- the request and the frame in progress ------------------------------------------------------------------------------------------------

/// A high-res picture asked for (the key, or a scripted run's `MC_HIRES_AGES`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Request {
    /// The step; `None`: the setting's.
    pub percent: Option<u32>,
    /// The file; `None`: the screenshots folder.
    pub path: Option<PathBuf>,
}

static REQUEST: Mutex<Option<Request>> = Mutex::new(None);

pub fn request(r: Request) {
    *REQUEST.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
}

/// A request is waiting for the next frame.
pub fn pending() -> bool {
    REQUEST.lock().unwrap_or_else(|e| e.into_inner()).is_some()
}

pub fn take_request() -> Option<Request> {
    REQUEST.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// The high-res frame that is being drawn.
#[derive(Clone, Debug)]
pub struct Active {
    /// The window's size (what the GUI units are measured on).
    pub base: (i32, i32),
    /// The picture's size.
    pub size: (i32, i32),
    pub percent: u32,
    /// The step that was asked for (the chat line says when it is another).
    pub wanted: u32,
    pub path: Option<PathBuf>,
    /// When the picture was set up (the log line says how long the frame took in all).
    pub started: std::time::Instant,
}

static ACTIVE: Mutex<Option<Active>> = Mutex::new(None);
/// Whether `ACTIVE` holds a frame: the normal frame's calls (`gui_base`, `pixel_scale`) cost one atomic load and no lock.
static ACTIVE_NOW: AtomicBool = AtomicBool::new(false);

pub fn set_active(a: Option<Active>) {
    ACTIVE_NOW.store(a.is_some(), Ordering::Release);
    *ACTIVE.lock().unwrap_or_else(|e| e.into_inner()) = a;
}

pub fn active() -> Option<Active> {
    if !ACTIVE_NOW.load(Ordering::Acquire) {
        return None;
    }
    ACTIVE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The size the GUI is measured on: while the high-res frame is drawn, `(width, height)` of its picture is the window's `base` (the GUI scale
/// factor and the GUI units come out as they do on screen); any other size is itself.
pub fn gui_base(width: i32, height: i32) -> (i32, i32) {
    match active() {
        Some(a) if a.size == (width, height) => a.base,
        _ => (width, height),
    }
}

/// How many pixels of the picture one pixel of the window is (1 outside a high-res frame).
pub fn pixel_scale() -> f64 {
    active().map_or(1.0, |a| f64::from(a.percent) / 100.0)
}

// ---- writing the file ---------------------------------------------------------------------------------------------------------------------

/// Chat lines of finished (or failed) pictures, for the main thread to add to the chat.
static MESSAGES: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// Writer threads that have not finished.
static WRITERS: AtomicUsize = AtomicUsize::new(0);

pub fn take_messages() -> Vec<String> {
    std::mem::take(&mut *MESSAGES.lock().unwrap_or_else(|e| e.into_inner()))
}

fn say(text: String) {
    eprintln!("[screenshot] {text}");
    MESSAGES.lock().unwrap_or_else(|e| e.into_inner()).push(text);
}

/// Writes `rgb` (`w x h`, rows bottom-up as `glReadPixels` gives them) as a PNG: top row first, without a second copy of the picture. The file
/// appears under its name only when it is whole (written as `<name>.part`, then renamed).
pub fn write_png(path: &Path, rgb: &[u8], w: u32, h: u32) -> Result<(), String> {
    use std::io::Write;
    let row = w as usize * 3;
    if rgb.len() < row * h as usize {
        return Err("the picture is smaller than its size".into());
    }
    let mut part = path.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    let file = std::fs::File::create(&part).map_err(|e| format!("{}: {e}", part.display()))?;
    let mut enc = png::Encoder::new(std::io::BufWriter::with_capacity(1 << 20, file), w, h);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    let mut writer = enc.write_header().map_err(|e| e.to_string())?;
    {
        let mut stream = writer.stream_writer().map_err(|e| e.to_string())?;
        for y in (0..h as usize).rev() {
            stream.write_all(&rgb[y * row..(y + 1) * row]).map_err(|e| e.to_string())?;
        }
        stream.finish().map_err(|e| e.to_string())?;
    }
    drop(writer);
    std::fs::rename(&part, path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Encodes and writes the picture on a thread of its own; the chat line (`Saved screenshot as <name>`, vanilla's words, `note` after it) is queued
/// for [`take_messages`] when the file is there.
pub fn save_async(path: PathBuf, rgb: Vec<u8>, w: u32, h: u32, note: String) {
    WRITERS.fetch_add(1, Ordering::SeqCst);
    let spawned = std::thread::Builder::new().name("hires-shot-png".into()).spawn(move || {
        let started = std::time::Instant::now();
        let text = match write_png(&path, &rgb, w, h) {
            Ok(()) => {
                eprintln!("[hires] {w}x{h} written in {:.2} s: {}", started.elapsed().as_secs_f64(), path.display());
                format!("Saved screenshot as {}{note}", path.file_name().unwrap_or_default().to_string_lossy())
            }
            Err(e) => format!("Failed to save: {e}"),
        };
        say(text);
        WRITERS.fetch_sub(1, Ordering::SeqCst);
    });
    if let Err(e) = spawned {
        WRITERS.fetch_sub(1, Ordering::SeqCst);
        say(format!("Failed to save: {e}"));
    }
}

/// Waits (up to `limit`) for the writers that are running: the game does not end before a picture that was taken is written.
pub fn wait_writers(limit: std::time::Duration) {
    let end = std::time::Instant::now() + limit;
    while WRITERS.load(Ordering::SeqCst) > 0 && std::time::Instant::now() < end {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// The chat line for a picture that is not the step asked for.
pub fn lowered_note(wanted: u32, made: u32) -> String {
    if wanted == made {
        String::new()
    } else {
        format!(" ({} was too large for the graphics card, saved at {})", suffix(wanted), suffix(made))
    }
}

/// `MC_HIRES_AGES=<tick>:<scale>:<file>,...` (scripted runs): the pictures to take when the game's tick count reaches each tick, `scale` as the
/// setting's word (`2`, `1.25`).
pub fn parse_plan(spec: &str) -> Vec<(i32, u32, PathBuf)> {
    spec.split(',')
        .filter_map(|e| {
            let (age, rest) = e.split_once(':')?;
            let (scale, file) = rest.split_once(':')?;
            Some((age.parse().ok()?, percent_of_word(Some(scale)), PathBuf::from(file)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_steps_are_the_users_eight_and_the_default_is_2x() {
        assert_eq!(STEPS, [100, 125, 150, 175, 200, 250, 300, 400]);
        assert_eq!(DEFAULT_PERCENT, 200);
        assert_eq!(percent_of_word(None), 200);
        let row = mc_settings::setting(SETTING).expect("a registry row");
        assert_eq!(row.default_value(true, false), Some("2"));
        assert_eq!(percent_of_word(row.default_value(true, false)), 200);
    }

    #[test]
    fn a_word_is_snapped_to_the_nearest_step() {
        for (word, want) in [("1", 100), ("1.25", 125), ("1.5", 150), ("1.75", 175), ("2", 200), ("2.5", 250), ("3", 300), ("4", 400), ("4x", 400), ("2.2", 200), ("2.4", 250), ("9", 400), ("0.2", 100), ("junk", 200), ("-1", 200), ("nan", 200)] {
            assert_eq!(percent_of_word(Some(word)), want, "{word}");
        }
        for p in STEPS {
            assert_eq!(percent_of_word(Some(&scale_text(p))), p);
        }
    }

    #[test]
    fn a_step_has_its_file_text_and_suffix() {
        assert_eq!(STEPS.map(scale_text), ["1", "1.25", "1.5", "1.75", "2", "2.5", "3", "4"]);
        assert_eq!(suffix(400), "4x");
        assert_eq!(suffix(125), "1.25x");
    }

    #[test]
    fn the_size_is_each_side_times_the_scale_rounded() {
        assert_eq!(target_size((1920, 1080), 200), (3840, 2160));
        assert_eq!(target_size((1920, 1080), 400), (7680, 4320));
        assert_eq!(target_size((1920, 1080), 100), (1920, 1080));
        // 854 x 480 at 1.25: 1067.5 and 600
        assert_eq!(target_size((854, 480), 125), (1068, 600));
        // 1.75: 1495.5 and 840; 1.5 of an odd side
        assert_eq!(target_size((854, 480), 175), (1495, 840));
        assert_eq!(target_size((853, 481), 150), (1280, 722));
        assert_eq!(target_size((1, 1), 125), (1, 1));
        assert_eq!(target_size((0, 0), 200), (2, 2));
    }

    #[test]
    fn a_size_beyond_the_limits_goes_down_the_steps() {
        let vram = 8 << 30;
        // fits
        assert_eq!(plan((1920, 1080), 400, 16384, vram, 0), (400, (7680, 4320)));
        // 4x of 4K is 15360 wide: over a 8192 limit; 2x is 7680 (fits), 2.5x 9600 (does not)
        assert_eq!(plan((3840, 2160), 400, 8192, vram, 0), (200, (7680, 4320)));
        assert_eq!(plan((3840, 2160), 200, 8192, vram, 0), (200, (7680, 4320)));
        // memory: 4x of 1080p is 33 M pixels, 1.6 GB planned; a 2 GB card (60 %: 1.2 GB) takes 3x (18.7 M pixels, 0.9 GB)
        assert_eq!(plan((1920, 1080), 400, 16384, 2 << 30, 0), (300, (5760, 3240)));
        // unknown memory: only the side counts
        assert_eq!(plan((1920, 1080), 400, 16384, 0, 0), (400, (7680, 4320)));
        // nothing fits: the window's own size
        assert_eq!(plan((1920, 1080), 400, 1000, vram, 0), (100, (1920, 1080)));
        assert_eq!(lower(400), Some(300));
        assert_eq!(lower(100), None);
        assert!(!fits((9000, 10), 8192, 0, 0) && fits((8192, 8192), 8192, 0, 0));
    }

    /// RENDER-FIX-BD F6: the host buffers (12 bytes a pixel, half of the free memory) limit the picture as well as the card's memory.
    #[test]
    fn a_picture_the_host_memory_cannot_hold_goes_down_the_steps() {
        let vram = 16u64 << 30;
        // 4x of 1080p: 33.2 M pixels, 0.4 GB of host buffers: 1 GB free (500 MB share) takes it
        assert_eq!(plan((1920, 1080), 400, 16384, vram, 1 << 30), (400, (7680, 4320)));
        // 600 MB free (300 MB share): 4x (398 MB) does not fit, 3x (224 MB) does
        assert_eq!(plan((1920, 1080), 400, 16384, vram, 600 << 20), (300, (5760, 3240)));
        // nearly nothing free: the window's own size (never below it)
        assert_eq!(plan((1920, 1080), 400, 16384, vram, 1 << 20), (100, (1920, 1080)));
        // unknown host memory: no test
        assert_eq!(plan((1920, 1080), 400, 16384, vram, 0), (400, (7680, 4320)));
        assert!(!fits((4000, 4000), 8192, vram, 100 << 20) && fits((4000, 4000), 8192, vram, 1 << 30));
    }

    #[test]
    fn meminfo_is_read_and_a_buffer_that_cannot_exist_is_refused() {
        assert_eq!(mem_available_of("MemTotal: 1 kB\nMemAvailable:   2048 kB\n"), 2 << 20);
        assert_eq!(mem_available_of("MemTotal: 1 kB\n"), 0);
        assert_eq!(try_zeroed(16).map(|v| v.len()), Some(16));
        assert!(try_zeroed(usize::MAX / 2).is_none(), "an impossible size is an error, not an abort");
    }

    #[test]
    fn the_file_name_has_the_scale_suffix_and_never_overwrites() {
        let dir = std::env::temp_dir().join(format!("mcr-hires-name-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = file_in(&dir, "2026-11-16_17.02.11", 400);
        assert_eq!(p.file_name().unwrap().to_string_lossy(), "2026-11-16_17.02.11_4x.png");
        std::fs::write(&p, b"x").unwrap();
        assert_eq!(file_in(&dir, "2026-11-16_17.02.11", 400).file_name().unwrap().to_string_lossy(), "2026-11-16_17.02.11_4x_2.png");
        assert_eq!(file_in(&dir, "2026-11-16_17.02.11", 125).file_name().unwrap().to_string_lossy(), "2026-11-16_17.02.11_1.25x.png");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn shift_f2_is_the_high_res_shot_and_not_also_the_normal_one() {
        assert_eq!(DEFAULT_KEY, 60 | SHIFT_FLAG);
        assert_eq!(shot_for(KEY_F2, true, DEFAULT_KEY), Some(Shot::HiRes));
        // plain F2 stays vanilla's
        assert_eq!(shot_for(KEY_F2, false, DEFAULT_KEY), Some(Shot::Normal));
        assert_eq!(shot_for(59, true, DEFAULT_KEY), None);
        assert_eq!(shot_for(59, false, DEFAULT_KEY), None);
        // unbound: Shift + F2 is F2's picture, as in vanilla (which does not look at Shift)
        assert_eq!(shot_for(KEY_F2, true, NO_KEY), Some(Shot::Normal));
        // rebound to F9 (with or without Shift): F2 is vanilla's again, even with Shift held
        assert_eq!(shot_for(KEY_F2, true, 67 | SHIFT_FLAG), Some(Shot::Normal));
        assert_eq!(shot_for(67, true, 67 | SHIFT_FLAG), Some(Shot::HiRes));
        assert_eq!(shot_for(67, false, 67 | SHIFT_FLAG), None);
        assert_eq!(shot_for(67, false, 67), Some(Shot::HiRes));
        assert_eq!(shot_for(67, true, 67), Some(Shot::HiRes));
        // a mouse button binding (`button - 100`) matches its button only, with Shift or without
        assert_eq!(shot_for(KEY_F2, false, -100), Some(Shot::Normal));
        assert_eq!(shot_for(-96, false, -96), Some(Shot::HiRes));
        assert_eq!(shot_for(-96, true, -96), Some(Shot::HiRes));
        assert_eq!(shot_for(-95, false, -96), None);
    }

    #[test]
    fn controls_shows_and_binds_the_combination() {
        let name = |c: i32| crate::keys::name(c);
        assert_eq!(key_text(DEFAULT_KEY, &name), "Shift + F2");
        assert_eq!(key_text(67, &name), crate::keys::name(67));
        assert_eq!(key_text(NO_KEY, &name), "None");
        assert_eq!(binding_of_press(60, true), Some(DEFAULT_KEY));
        assert_eq!(binding_of_press(60, false), Some(60));
        // Shift on its own starts the combination, a mouse button is no key
        assert_eq!(binding_of_press(42, true), None);
        assert_eq!(binding_of_press(54, false), None);
        assert_eq!(binding_of_press(-100, false), None);
        assert!(unbindable(KEY_NAME) && !unbindable("key.zoom"));
    }

    #[test]
    fn the_gui_is_measured_on_the_windows_size_while_the_picture_is_drawn() {
        assert_eq!(gui_base(3840, 2160), (3840, 2160));
        set_active(Some(Active { base: (1920, 1080), size: (3840, 2160), percent: 200, wanted: 200, path: None, started: std::time::Instant::now() }));
        assert_eq!(gui_base(3840, 2160), (1920, 1080));
        // another size (a resize in between) is itself
        assert_eq!(gui_base(1000, 600), (1000, 600));
        assert_eq!(pixel_scale(), 2.0);
        set_active(None);
        assert_eq!(pixel_scale(), 1.0);
    }

    #[test]
    fn the_plan_of_a_scripted_run_reads_ticks_scales_and_files() {
        let p = parse_plan("100:2:a.png,200:1.25:b.png,x:2:c.png,300:4");
        assert_eq!(p, vec![(100, 200, PathBuf::from("a.png")), (200, 125, PathBuf::from("b.png"))]);
    }

    #[test]
    fn a_lowered_picture_says_so_in_the_chat() {
        assert_eq!(lowered_note(400, 400), "");
        assert_eq!(lowered_note(400, 300), " (4x was too large for the graphics card, saved at 3x)");
    }

    #[test]
    fn the_png_is_the_picture_top_row_first_and_appears_whole() {
        // rows bottom-up as glReadPixels gives them: the bottom row is red, the top row is blue
        let (w, h) = (3u32, 2u32);
        let mut rgb = Vec::new();
        rgb.extend([255, 0, 0].repeat(w as usize));
        rgb.extend([0, 0, 255].repeat(w as usize));
        let dir = std::env::temp_dir().join(format!("mcr-hires-png-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.png");
        write_png(&path, &rgb, w, h).unwrap();
        assert!(!dir.join("a.png.part").exists());
        let dec = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(&path).unwrap()));
        let mut reader = dec.read_info().unwrap();
        let mut buf = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut buf).unwrap();
        assert_eq!((info.width, info.height), (w, h));
        assert_eq!(&buf[..3], &[0, 0, 255], "the top row");
        assert_eq!(&buf[3 * w as usize..3 * w as usize + 3], &[255, 0, 0], "the bottom row");
        // a short buffer is an error, not a panic
        assert!(write_png(&dir.join("b.png"), &rgb[..4], w, h).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_registry_row_is_a_slider_the_steps_fit_in() {
        use mc_settings::Control;
        let row = mc_settings::setting(SETTING).expect("a registry row");
        let Control::Slider { min, max, step, file_div, .. } = row.control else { panic!("a slider") };
        assert_eq!(file_div, 100);
        for p in STEPS {
            assert!((min..=max).contains(&(p as i32)) && (p as i32 - min) % step == 0, "{p} is a notch of the slider");
            assert!(row.accepts(&scale_text(p)), "{p}");
        }
    }
}
