//! The GPU micro-bench in the client (GPU-MICROBENCH, `docs/extensions/perf/GPU-MICROBENCH-PLAN.md`, MB-2): when the bench runs, the crash marker, the file
//! `gpu-profile.txt` in the game folder, the picks Auto makes from it, and the numbers the screen, the F3 and the log show. The measuring is
//! `render_vk::microbench` (called from `gpu_bench_vk.rs`); the data and the tier rules are `mc_settings::{gpu_profile, gpu_tiers}`.
//!
//! **The bench never turns a graphics feature on** (user 2026-11-10: "all graphic features are off by default"). It picks the quality tier an option uses
//! once the player has turned it on (Auto), and on the first measurement of a card it sets Terrain Distance and Detail (the LOD) for that class, where the
//! player has not set them. Vulkan only; OpenGL never benches and every Auto there is its OpenGL word. Nothing here can stop the game: a failed bench is a
//! flag in the file and the device-type fallbacks.
//!
//! Environment: `MC_GPU_BENCH=0` skips the bench, `=force` runs it anyway (also past a crash marker), `MC_GPU_PROFILE=<file>` loads that profile instead
//! (nothing is measured or written).

// The start, the publish and the retest are called from `gpu_bench_vk.rs` (Vulkan only); the OpenGL-only build keeps them for the tests.
#![cfg_attr(not(feature = "vulkan"), allow(dead_code))]

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use mc_settings::gpu_profile::{self as prof, Clock, DeviceKind, GpuEntry, GpuProfile};
use mc_settings::gpu_tiers::{self as tiers, Pick};

/// The `failed=` word of an entry whose bench never finished (the running marker was still set at the next start).
pub const CRASH: &str = "crash";

/// The environment switches.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Switches {
    pub skip: bool,
    pub force: bool,
    pub fixture: Option<PathBuf>,
}

impl Switches {
    pub fn from_env(get: &dyn Fn(&str) -> Option<String>) -> Switches {
        let word = get("MC_GPU_BENCH").map(|v| v.trim().to_ascii_lowercase()).unwrap_or_default();
        Switches {
            skip: matches!(word.as_str(), "0" | "off" | "false" | "no"),
            force: word == "force",
            fixture: get("MC_GPU_PROFILE").map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).map(PathBuf::from),
        }
    }
}

/// What a start does about the bench (plan 2.1; D4: no battery row).
#[derive(Clone, Debug, PartialEq)]
pub enum Decision {
    /// `MC_GPU_BENCH=0`: no bench, no file access.
    Skip,
    /// `MC_GPU_PROFILE`: this file is the profile; nothing is run or written.
    Fixture(PathBuf),
    /// The running marker of a bench that never finished: the entry is marked `failed=crash`, nothing is run (not again until the fingerprint changes).
    Crash,
    /// The entry is complete (or failed earlier): no GPU work at all.
    Use,
    /// Run these tests (`None`: all of them).
    Run(Option<Vec<String>>),
}

/// The trigger table over (entry for this fingerprint, switches, the current test versions).
pub fn decide(entry: Option<&GpuEntry>, sw: &Switches, current: &[(&str, u32)]) -> Decision {
    if sw.skip {
        return Decision::Skip;
    }
    if let Some(p) = &sw.fixture {
        return Decision::Fixture(p.clone());
    }
    if sw.force {
        return Decision::Run(None);
    }
    let Some(e) = entry else { return Decision::Run(None) };
    if e.running {
        return Decision::Crash;
    }
    if e.failed.is_some() {
        return Decision::Use;
    }
    let stale = e.stale_tests(current);
    if stale.is_empty() {
        Decision::Use
    } else if stale.len() == current.len() {
        Decision::Run(None)
    } else {
        Decision::Run(Some(stale))
    }
}

/// What a run gave, without the renderer crate's types.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BenchRun {
    /// `(id, value, test version)`.
    pub values: Vec<(String, f32, u32)>,
    pub unsupported: Vec<String>,
    pub failed: Option<String>,
    pub hung: bool,
    pub fence_clock: bool,
    pub wall_ms: f64,
}

/// Folds a run into the entry: the values with their versions, the clock, the time, the flags; the running marker is cleared.
pub fn apply_run(entry: &mut GpuEntry, run: &BenchRun, now_secs: u64) {
    for (id, v, version) in &run.values {
        entry.set_test(id, *v, *version);
    }
    for u in &run.unsupported {
        if !entry.unsupported.contains(u) {
            entry.unsupported.push(u.clone());
        }
    }
    entry.clock = if run.fence_clock { Clock::Fence } else { Clock::Timestamp };
    if !run.values.is_empty() {
        entry.measured = prof::utc_text(now_secs);
    }
    entry.bench_ms = Some(run.wall_ms.round().clamp(0.0, f64::from(u32::MAX)) as u32);
    entry.failed = if run.hung { Some("timeout".to_string()) } else { run.failed.clone() };
    entry.running = false;
}

/// What one start knows about the machine.
#[derive(Clone, Debug)]
pub struct Start {
    /// The game folder (`None`: no file is read or written: a test, a tool).
    pub dir: Option<PathBuf>,
    pub fingerprint: String,
    pub name: String,
    pub kind: DeviceKind,
    pub switches: Switches,
    /// The pixels the prediction uses (plan D5).
    pub pixels: u32,
    /// The tests this build has, with their versions.
    pub current: Vec<(&'static str, u32)>,
}

/// How a start came out.
#[derive(Clone, Debug)]
pub struct Started {
    pub entry: GpuEntry,
    pub decision: Decision,
    /// No entry for this card existed before, and a bench ran: the first measurement (the LOD defaults are set from it).
    pub first_measure: bool,
}

fn read_profile(path: &Path) -> GpuProfile {
    std::fs::read_to_string(path).map(|t| GpuProfile::parse(&t)).unwrap_or_default()
}

fn write_profile(path: &Path, file: &GpuProfile) {
    if let Err(e) = mc_settings::file::write_atomic(path, &file.text_of()) {
        eprintln!("[client] gpu bench: cannot write {}: {e}", path.display());
    }
}

/// The start: reads the file, decides, runs the bench through `run` (given the tests to run, `None` for all) with the running marker written first, writes
/// the entry and the picks. The file is only touched when something changed.
pub fn start_with(s: &Start, now_secs: u64, run: &mut dyn FnMut(Option<&[String]>) -> BenchRun) -> Started {
    let path = s.dir.as_ref().map(|d| d.join(prof::FILE_NAME));
    let mut file = path.as_deref().map(read_profile).unwrap_or_default();
    let existing = file.find(&s.fingerprint).cloned();
    let decision = decide(existing.as_ref(), &s.switches, &s.current);
    let mut entry = existing.clone().unwrap_or_else(|| GpuEntry::bare(&s.fingerprint, &s.name, s.kind));
    entry.name = GpuEntry::bare(&s.fingerprint, &s.name, s.kind).name;
    entry.kind = s.kind;
    let mut write = false;
    let mut first_measure = false;
    match &decision {
        Decision::Skip | Decision::Use => {}
        Decision::Fixture(p) => {
            let fixture = read_profile(p);
            if let Some(e) = fixture.find(&s.fingerprint).or(fixture.entries.last()) {
                entry = e.clone();
            }
        }
        Decision::Crash => {
            entry.running = false;
            entry.failed = Some(CRASH.to_string());
            write = true;
        }
        Decision::Run(tests) => {
            // the crash marker first: a start that finds it set knows this bench never finished
            entry.running = true;
            if let Some(p) = &path {
                let mut marked = file.clone();
                marked.upsert(entry.clone());
                write_profile(p, &marked);
            }
            let result = run(tests.as_deref());
            apply_run(&mut entry, &result, now_secs);
            first_measure = existing.is_none();
            write = true;
        }
    }
    let picks: Vec<(String, String)> = tiers::resolve_all(Some(&entry), s.pixels).iter().map(|p| (p.key.to_string(), p.word.to_string())).collect();
    if picks != entry.picks && !matches!(decision, Decision::Skip | Decision::Fixture(_)) {
        write = true;
    }
    entry.picks = picks;
    if write {
        if let Some(p) = &path {
            file.upsert(entry.clone());
            write_profile(p, &file);
        }
    }
    Started { entry, decision, first_measure }
}

/// What the first measurement of a card writes for the LOD, for the keys the player has not set: `(key, word)`. `has` says whether the settings file has
/// a word for a key. The class is the measured one, or the device type's when the bench failed (GPU-LOD-PLAN 3.8 and decision 1).
pub fn lod_seed(entry: &GpuEntry, has: &dyn Fn(&str) -> bool) -> Vec<(&'static str, &'static str)> {
    let class = tiers::class_of(entry).unwrap_or_else(|| tiers::class_by_type(entry.kind));
    let (distance, quality) = tiers::class_lod_defaults(class);
    [("lod_distance", distance), ("lod_quality", quality)].into_iter().filter(|(k, _)| !has(k)).collect()
}

// ---- the running game's copy -------------------------------------------------------------------------------------------------------------------

struct State {
    start: Start,
    entry: GpuEntry,
    picks: Vec<Pick>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn state<R>(f: impl FnOnce(&mut Option<State>) -> R) -> R {
    f(&mut STATE.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Keeps the outcome of a start as the game's profile.
pub fn publish(start: Start, started: Started) {
    let picks = tiers::resolve_all(Some(&started.entry), start.pixels);
    let how = match &started.decision {
        Decision::Skip => "skipped (MC_GPU_BENCH=0)".to_string(),
        Decision::Fixture(p) => format!("profile loaded from {}", p.display()),
        Decision::Crash => "an earlier bench never finished: marked failed, device-type defaults".to_string(),
        Decision::Use => "up to date, no GPU work".to_string(),
        Decision::Run(_) => format!("measured in {} ms", started.entry.bench_ms.unwrap_or(0)),
    };
    let class = class_label(&started.entry);
    eprintln!("[client] gpu bench: {} ({}), class {class}: {} [{how}]{}", started.entry.name, started.entry.kind.word(), numbers(&started.entry), started.entry.failed.as_deref().map(|f| format!(" failed={f}")).unwrap_or_default());
    crate::flight::event("gpu_bench", format_args!("{} class {class} {}", started.entry.name, numbers(&started.entry)));
    state(|s| *s = Some(State { start, entry: started.entry, picks }));
}

/// A short list of the measured numbers.
fn numbers(e: &GpuEntry) -> String {
    let parts: Vec<String> = e.tests.iter().map(|t| format!("{}={}", t.id, round3(t.value))).collect();
    if parts.is_empty() {
        "no numbers".to_string()
    } else {
        parts.join(" ")
    }
}

fn round3(v: f32) -> String {
    let s = format!("{v:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// `High`, or `High (device type only)` for a card whose numbers are not there.
pub fn class_label(e: &GpuEntry) -> String {
    match tiers::class_of(e) {
        Some(c) => c.label().to_string(),
        None => format!("{} (from the device type)", tiers::class_by_type(e.kind).label()),
    }
}

/// The game's profile of this card (`None` on OpenGL or before the Vulkan renderer started).
pub fn profile() -> Option<GpuEntry> {
    state(|s| s.as_ref().map(|s| s.entry.clone()))
}

/// The Auto picks of this start (after a Test Again, the new ones).
pub fn picks() -> Vec<Pick> {
    state(|s| s.as_ref().map(|s| s.picks.clone()).unwrap_or_default())
}

/// The word a consumer uses for `key`: the file's word, or, when that is `auto`, what the graphics card test picked (OpenGL, or before any bench: the
/// rule's OpenGL word). A key with no rule keeps `auto`. (The consumers call it from MB-3 on; the tests call it now.)
#[allow(dead_code)]
pub fn word(key: &str, file_word: &str) -> String {
    if file_word != "auto" {
        return file_word.to_string();
    }
    match tiers::rule(key) {
        None => file_word.to_string(),
        Some(rule) => state(|s| match s {
            Some(s) => s.picks.iter().find(|p| p.key == key).map_or(rule.gl, |p| p.word).to_string(),
            None => rule.gl.to_string(),
        }),
    }
}

/// The modern F3's line: `GPU class: High (measured 2026-11-12)`.
pub fn f3_line() -> Option<String> {
    let e = profile()?;
    let when = e.measured.split('T').next().filter(|d| !d.is_empty());
    Some(match when {
        Some(d) => format!("GPU class: {} (measured {d})", class_label(&e)),
        None => format!("GPU class: {}", class_label(&e)),
    })
}

/// What a Test Again needs: the start's data with the bench forced and the environment's profile switch dropped.
pub fn retest_start() -> Option<Start> {
    state(|s| s.as_ref().map(|s| Start { switches: Switches { skip: false, force: true, fixture: None }, ..s.start.clone() }))
}

/// Replaces the game's profile with the outcome of a Test Again.
pub fn publish_retest(start: &Start, started: Started) {
    let picks = tiers::resolve_all(Some(&started.entry), start.pixels);
    eprintln!("[client] gpu bench: tested again: class {}: {} [{} ms]", class_label(&started.entry), numbers(&started.entry), started.entry.bench_ms.unwrap_or(0));
    let mut keep = start.clone();
    keep.switches = Switches::default();
    state(|s| *s = Some(State { start: keep, entry: started.entry, picks }));
}

/// The pixels the prediction uses: the monitor's full-screen size, times the square of the render scale when the render scale is in use (plan D5).
pub fn prediction_pixels(monitor: (u32, u32)) -> u32 {
    let word = |k: &str| crate::settings_store::with(|s| s.effective(k, &|n| std::env::var(n).ok()));
    let scale = word("non_native_rendering").is_some_and(|v| mc_settings::file::parse_bool(&v) == Some(true)).then(|| word("render_scale").and_then(|v| v.trim().parse::<u32>().ok())).flatten();
    tiers::pixels_for(monitor.0.max(1), monitor.1.max(1), scale)
}

/// The game folder: where the settings file is (the game's `--gameDir`, else the working folder).
pub fn game_dir() -> Option<PathBuf> {
    crate::settings_store::with(|s| s.path().and_then(|p| p.parent().map(Path::to_path_buf))).filter(|p| !p.as_os_str().is_empty()).or_else(|| std::env::current_dir().ok())
}

/// Seeds the LOD's Terrain Distance and Detail from the card's class after its first measurement (the player's own words are never touched).
pub fn seed_lod(entry: &GpuEntry) {
    let seeds = crate::settings_store::with(|s| lod_seed(entry, &|k| s.get(k).is_some()));
    if seeds.is_empty() {
        return;
    }
    crate::settings_store::with(|s| {
        for (k, v) in &seeds {
            s.set(k, Some(v));
        }
    });
    crate::settings_store::save_if_dirty();
    eprintln!("[client] gpu bench: first start on this card ({}): {}", class_label(entry), seeds.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" "));
}

#[cfg(feature = "vulkan")]
pub use crate::gpu_bench_vk::{retest, start_on_device};

/// Test Again: not available without the Vulkan renderer.
#[cfg(not(feature = "vulkan"))]
pub fn retest() -> Result<(), String> {
    Err("the graphics card test needs the Vulkan renderer".to_string())
}

/// `now` as Unix seconds.
pub fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}
