//! `wg_gates` (world gen project, WG-D9): the load and tick gates of the taller and deeper world (`docs/extensions/worldgen/PLAN.md` section 7).
//!
//!   cargo run --release -p mc-core --example wg_gates -- [--check] [--quick] [--rounds N]
//!   python -I tools/scripts/wg_gates.py [--check] [--quick] [--rounds N]      (the same, and the other gates)
//!
//! * **Chunk load.** The same saved area (tall mountains, a peak in its middle) is loaded from the region files into a world with the vanilla
//!   bounds, into a tall world (-128..512, bands asleep: nothing of them is read) and into a tall world whose bands are then made readable
//!   (parse, deep generation, band light). ms per chunk, best of N interleaved rounds.
//! * **Server tick.** The same saved default-terrain area (11 x 11 chunks) ticked in a world with the vanilla bounds with a player at y 64, and in a
//!   tall world with the player at y 64 (bands asleep: the plan wants ~0 extra), y 300 and y -60 (a band awake around him). Steady state after a
//!   warm-up; the metric is the tick thread's user-space instructions where the machine has the counters (Linux, `perf_event_open`; BENCH-DET,
//!   `docs/SERVER_PERF.md` section 4), else wall time (then the thresholds are looser). Mob spawning is off (the bands' own cost, not the mobs').
//!
//! `--check` exits 1 when a number breaks its threshold (`thresholds` below). The same budgets that need no clock (bytes on disk) are tests:
//! `cargo test -p mc-core --release --test wg_d9_size`.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::chunk_bands::Band;
use mc_core::overworld::OverworldGenerator;
use mc_core::world::storage::RegionStorage;
use mc_core::world::{ChunkSource, World};
use mc_worldgen_config::{GenConfig, WorldBounds};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

/// The budgets (PLAN section 7), with the margins this tool allows for noise.
mod thresholds {
    /// Tall world, bands asleep, player at the surface: tick against the vanilla bounds ("MSPT <= +5 %"). Instructions / wall time.
    pub const TICK_SURFACE_INSNS: f64 = 1.05;
    pub const TICK_SURFACE_TIME: f64 = 1.15;
    /// The player at y 300: the high band awake around him (mostly air: nothing to do) against the same world with the player at y 64.
    pub const TICK_HIGH_AWAKE_INSNS: f64 = 1.25;
    pub const TICK_HIGH_AWAKE_TIME: f64 = 1.4;
    /// The player at y -60: the deep band awake round him (13 x 13 columns of stone with caves, ores and lava: random ticks, fluid ticks).
    /// Measured 2.3x (wall time, 11 x 11 chunks loaded); the limit catches a doubling on top of it, not the band's own work.
    pub const TICK_DEEP_AWAKE_INSNS: f64 = 3.0;
    pub const TICK_DEEP_AWAKE_TIME: f64 = 3.5;
    /// The 200 ticks after a chunk load, when each chunk's border-light pass (8 columns a tick for 512 ticks) checks the cells next to the band
    /// edges through the band engine: tall against the vanilla bounds. Measured 1.15-1.26 (wall time); a transient, not the steady state.
    pub const TICK_LOAD_INSNS: f64 = 1.4;
    pub const TICK_LOAD_TIME: f64 = 1.6;
    /// Loading a column of the tall world (bands asleep) against the vanilla bounds: "core-band load time unchanged".
    pub const LOAD_ASLEEP: f64 = 1.25;
    /// What making both bands of a column readable adds, ms per column ("deep band first load <= 1.5 ms per column (gen + light)", plus the high band's parse).
    pub const LOAD_BANDS_MS: f64 = 3.0;
}
/// (population recurses deeply)
fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

#[cfg(target_os = "linux")]
mod hw {
    use std::cell::Cell;
    extern "C" {
        fn syscall(num: i64, ...) -> i64;
    }
    thread_local!(static FD: Cell<Option<i32>> = const { Cell::new(None) });
    thread_local!(static TRIED: Cell<bool> = const { Cell::new(false) });
    /// User-space instructions so far on the calling thread (`perf_event_open`, needs `kernel.perf_event_paranoid <= 2`).
    pub fn instructions() -> Option<u64> {
        if !TRIED.with(|t| t.replace(true)) {
            let mut attr = [0u64; 14];
            attr[0] = 112u64 << 32;
            attr[1] = 1; // PERF_COUNT_HW_INSTRUCTIONS
            attr[5] = (1 << 5) | (1 << 6); // exclude_kernel, exclude_hv
            let fd = unsafe { syscall(298, attr.as_ptr(), 0i32, -1i32, -1i32, 8u64) as i32 };
            if fd >= 0 {
                FD.with(|f| f.set(Some(fd)));
            }
        }
        let fd = FD.with(|f| f.get())?;
        use std::io::Read;
        use std::os::fd::FromRawFd;
        // (the descriptor stays open for the thread's life: the file must not close it)
        let mut f = std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(fd) });
        let mut b = [0u8; 8];
        f.read_exact(&mut b).ok().map(|()| u64::from_ne_bytes(b))
    }
}
#[cfg(not(target_os = "linux"))]
mod hw {
    pub fn instructions() -> Option<u64> {
        None
    }
}

#[derive(Clone)]
struct Args {
    check: bool,
    rounds: usize,
    area: i32,
    ticks: usize,
}

fn parse() -> Args {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let quick = argv.iter().any(|a| a == "--quick");
    let mut a = Args { check: argv.iter().any(|a| a == "--check"), rounds: if quick { 2 } else { 5 }, area: if quick { 5 } else { 8 }, ticks: if quick { 60 } else { 200 } };
    if let Some(i) = argv.iter().position(|x| x == "--rounds") {
        a.rounds = argv[i + 1].parse().expect("--rounds N");
    }
    a
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mc-wg-gates-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn source(seed: i64, cfg: &Arc<GenConfig>) -> Box<ChunkSource> {
    Box::new(ChunkSource::with_config(seed, WorldGeneratorType::Default, false, cfg.clone()))
}

fn peak_chunk(cfg: &Arc<GenConfig>, seed: i64, y: usize) -> (i32, i32) {
    let mut g = OverworldGenerator::with_config(seed, cfg.clone());
    g.set_top(512);
    let h = g.column_height();
    for cx in -8..8 {
        for cz in -8..8 {
            if g.generate(cx, cz).blocks.chunks(h).any(|col| col.iter().rposition(|&b| b != 0).unwrap_or(0) > y) {
                return (cx, cz);
            }
        }
    }
    panic!("no chunk above {y}");
}

/// Generates and saves the `n` x `n` chunks around `centre` into `dir` (a tall world, so that the peaks are kept).
fn build_saved(cfg: &Arc<GenConfig>, seed: i64, centre: (i32, i32), n: i32, dir: &Path) {
    let mut w = World::new(true);
    w.source = Some(source(seed, cfg));
    w.set_bounds(WorldBounds::TALL);
    w.seed_unpinned(seed);
    w.storage = Some(RegionStorage::new(dir));
    w.do_mob_spawning = false;
    for cx in centre.0 - n / 2..centre.0 - n / 2 + n {
        for cz in centre.1 - n / 2..centre.1 - n / 2 + n {
            w.load_chunk(cx, cz);
        }
    }
    w.save_all_chunks().unwrap();
}

fn open(cfg: &Arc<GenConfig>, seed: i64, bounds: WorldBounds, dir: &Path) -> World {
    let mut w = World::new(true);
    w.source = Some(source(seed, cfg));
    w.set_bounds(bounds);
    if bounds.min_y < 0 {
        w.enable_deep_generation();
    }
    w.seed_unpinned(seed);
    w.storage = Some(RegionStorage::new(dir));
    w.do_mob_spawning = false;
    w
}

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

struct Gate {
    name: String,
    value: f64,
    limit: f64,
    unit: &'static str,
}

fn main() {
    let a = parse();
    let a2 = a.clone();
    let gates = big(move || {
        let mut gates = Vec::new();
        load_gates(&a2, &mut gates);
        tick_gates(&a2, &mut gates);
        gates
    });
    println!();
    let mut failed = 0;
    for g in &gates {
        let ok = g.value <= g.limit;
        failed += usize::from(!ok);
        println!("{:<4} {:<58} {:>8.3} {} (limit {:.3})", if ok { "ok" } else { "FAIL" }, g.name, g.value, g.unit, g.limit);
    }
    if a.check && failed > 0 {
        println!("wg_gates: {failed} gate(s) failed");
        std::process::exit(1);
    }
}

fn load_gates(a: &Args, gates: &mut Vec<Gate>) {
    let cfg = Arc::new(mc_worldgen_config::preset("tall-mountains").unwrap().gen);
    let seed = 43;
    let centre = peak_chunk(&cfg, seed, 300);
    let dir = temp_dir("load");
    build_saved(&cfg, seed, centre, a.area, &dir);
    let (lx, lz) = (centre.0 - a.area / 2, centre.1 - a.area / 2);
    let keys: Vec<(i32, i32)> = (lx..lx + a.area).flat_map(|cx| (lz..lz + a.area).map(move |cz| (cx, cz))).collect();
    // variants: 0 vanilla bounds, 1 tall (bands asleep), 2 tall + both bands made readable
    let mut ms = [vec![], vec![], vec![]];
    for _ in 0..a.rounds {
        for (v, samples) in ms.iter_mut().enumerate() {
            let bounds = if v == 0 { WorldBounds::VANILLA } else { WorldBounds::TALL };
            let mut w = open(&cfg, seed, bounds, &dir);
            let t = Instant::now();
            for &(cx, cz) in &keys {
                w.load_chunk(cx, cz);
            }
            if v == 2 {
                for &(cx, cz) in &keys {
                    w.make_band_readable(cx, cz, Band::Deep);
                    w.make_band_readable(cx, cz, Band::High);
                }
            }
            samples.push(t.elapsed().as_secs_f64() * 1000.0 / keys.len() as f64);
        }
    }
    let best = |v: &Vec<f64>| v.iter().cloned().fold(f64::MAX, f64::min);
    let (vanilla, asleep, awake) = (best(&ms[0]), best(&ms[1]), best(&ms[2]));
    println!(
        "chunk load from region files, {} chunks of tall mountains around ({}, {}), best of {} rounds: vanilla bounds {:.3} ms, tall (bands asleep) {:.3} ms, tall + bands readable {:.3} ms per chunk",
        keys.len(), centre.0, centre.1, a.rounds, vanilla, asleep, awake
    );
    gates.push(Gate { name: "load: tall (bands asleep) / vanilla bounds".into(), value: asleep / vanilla, limit: thresholds::LOAD_ASLEEP, unit: "x" });
    gates.push(Gate { name: "load: both bands made readable, extra per column".into(), value: awake - asleep, limit: thresholds::LOAD_BANDS_MS, unit: "ms" });
    let _ = std::fs::remove_dir_all(&dir);
}

/// The tick cost of one scene: (metric per tick, whether the metric is instructions).
fn tick_scene(cfg: &Arc<GenConfig>, seed: i64, sc: &Scene, dir: &Path, keys: &[(i32, i32)], a: &Args) -> (f64, bool) {
    let mut w = open(cfg, seed, sc.bounds, dir);
    for &(cx, cz) in keys {
        w.load_chunk(cx, cz);
    }
    w.players = vec![(8.5, sc.y, 8.5)];
    // warm-up: the bands around the player wake (deep generation, band light), the sweeps settle; the border-light passes of the loaded
    // chunks (8 columns a tick for 512 ticks) are over after 560 ticks
    for _ in 0..sc.warm {
        w.tick_server();
    }
    let (i0, t0) = (hw::instructions(), Instant::now());
    for _ in 0..a.ticks {
        w.tick_server();
    }
    match (i0, hw::instructions()) {
        (Some(x), Some(y)) => ((y - x) as f64 / a.ticks as f64, true),
        _ => (t0.elapsed().as_secs_f64() * 1000.0 / a.ticks as f64, false),
    }
}

struct Scene {
    label: &'static str,
    bounds: WorldBounds,
    y: f64,
    warm: usize,
}

fn tick_gates(a: &Args, gates: &mut Vec<Gate>) {
    let cfg = Arc::new(GenConfig::default());
    let seed = 12345;
    let dir = temp_dir("tick");
    let n = if a.area < 8 { 7 } else { 11 };
    build_saved(&cfg, seed, (0, 0), n, &dir);
    let keys: Vec<(i32, i32)> = (-n / 2..-n / 2 + n).flat_map(|cx| (-n / 2..-n / 2 + n).map(move |cz| (cx, cz))).collect();
    let steady = if a.ticks < 100 { 100 } else { 560 };
    let scenes = [
        Scene { label: "vanilla bounds, player at y 64", bounds: WorldBounds::VANILLA, y: 64.0, warm: steady },
        Scene { label: "tall, player at y 64 (bands asleep)", bounds: WorldBounds::TALL, y: 64.0, warm: steady },
        Scene { label: "tall, player at y 300 (high band awake)", bounds: WorldBounds::TALL, y: 300.0, warm: steady },
        Scene { label: "tall, player at y -60 (deep band awake)", bounds: WorldBounds::TALL, y: -60.0, warm: steady },
        Scene { label: "vanilla bounds, the 200 ticks after the load", bounds: WorldBounds::VANILLA, y: 64.0, warm: 20 },
        Scene { label: "tall at y 64, the 200 ticks after the load", bounds: WorldBounds::TALL, y: 64.0, warm: 20 },
    ];
    let mut samples: Vec<Vec<f64>> = scenes.iter().map(|_| vec![]).collect();
    let mut insns = true;
    for _ in 0..a.rounds {
        for (i, sc) in scenes.iter().enumerate() {
            let (v, is_insns) = tick_scene(&cfg, seed, sc, &dir, &keys, a);
            insns &= is_insns;
            samples[i].push(v);
        }
    }
    // (instructions repeat within a fraction of a percent: the median; wall time is disturbed by whatever else runs: the best round)
    let med: Vec<f64> = samples.iter_mut().map(|s| if insns { median(s) } else { s.iter().cloned().fold(f64::MAX, f64::min) }).collect();
    let (unit, name) = if insns { (1e6, "million instructions") } else { (1.0, "ms") };
    println!("server tick, {n} x {n} chunks, {} ticks per scene, {} of {} rounds, metric per tick: {name}{}", a.ticks, if insns { "median" } else { "best" }, a.rounds, if insns { "" } else { " (no hardware counters here: wall time, looser limits)" });
    for (i, sc) in scenes.iter().enumerate() {
        println!("  {:<48} {:>10.3}  (spread {:.1} %)", sc.label, med[i] / unit, (samples[i].iter().cloned().fold(0.0, f64::max) / samples[i].iter().cloned().fold(f64::MAX, f64::min) - 1.0) * 100.0);
    }
    let pick = |i: f64, t: f64| if insns { i } else { t };
    gates.push(Gate { name: "tick: tall at y 64 (bands asleep) / vanilla bounds at y 64".into(), value: med[1] / med[0], limit: pick(thresholds::TICK_SURFACE_INSNS, thresholds::TICK_SURFACE_TIME), unit: "x" });
    gates.push(Gate { name: "tick: tall at y 300 / tall at y 64".into(), value: med[2] / med[1], limit: pick(thresholds::TICK_HIGH_AWAKE_INSNS, thresholds::TICK_HIGH_AWAKE_TIME), unit: "x" });
    gates.push(Gate { name: "tick: tall at y -60 / tall at y 64".into(), value: med[3] / med[1], limit: pick(thresholds::TICK_DEEP_AWAKE_INSNS, thresholds::TICK_DEEP_AWAKE_TIME), unit: "x" });
    gates.push(Gate { name: "tick: just after the load, tall / vanilla bounds".into(), value: med[5] / med[4], limit: pick(thresholds::TICK_LOAD_INSNS, thresholds::TICK_LOAD_TIME), unit: "x" });
    let _ = std::fs::remove_dir_all(&dir);
}