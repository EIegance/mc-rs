//! Per-stage generation timers for `worldgen_bench` (world gen project, WG-A1).
//!
//! Off by default: a scope then costs one relaxed atomic load and changes nothing. When enabled (only the bench does),
//! every [`scope`] charges the time since the previous mark to the stage on top of a per-thread stack, so a stage's
//! time is *exclusive*: a light update inside a tree is light, not tree, and a chunk generated in the middle of a
//! population (cascading generation) is terrain, not population.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::Instant;

/// The stages the bench reports, in pipeline order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Stage {
    /// Biome layer stack lookups (`BiomeSource`).
    Biomes,
    /// `buildTerrain` (density grid, interpolation), without its biome lookups.
    Terrain,
    /// `buildSurfaces`.
    Surface,
    /// Cave carver.
    Caves,
    /// Ravine carver.
    Ravines,
    /// Chunk from the block array: height map and the initial straight-down sky light.
    HeightMap,
    /// Structure starts (`getChunk` scan) and their placement into a populated chunk.
    Structures,
    /// Water and lava lakes.
    Lakes,
    /// Dungeons.
    Dungeons,
    /// Ore veins (dirt, gravel, coal, iron, gold, redstone, diamond, lapis).
    Ores,
    /// Trees (`pickTree` and the tree features).
    Trees,
    /// Sand / clay / gravel patches, flowers, grass, mushrooms, cane, pumpkins, cacti, lily pads, huge mushrooms.
    Plants,
    /// Water and lava springs (`LiquidFallFeature`).
    Springs,
    /// Per-biome extras (desert wells, emerald, monster eggs, vines).
    BiomeExtras,
    /// Initial animals.
    Animals,
    /// Snow and ice pass.
    SnowIce,
    /// `World.updateLight` / the server relight engine, wherever it is called from.
    Light,
    /// The rest of `populateChunk` (reseeding, biome lookup, bookkeeping).
    Populate,
}

pub const STAGES: [Stage; 18] = [
    Stage::Biomes,
    Stage::Terrain,
    Stage::Surface,
    Stage::Caves,
    Stage::Ravines,
    Stage::HeightMap,
    Stage::Structures,
    Stage::Lakes,
    Stage::Dungeons,
    Stage::Ores,
    Stage::Trees,
    Stage::Plants,
    Stage::Springs,
    Stage::BiomeExtras,
    Stage::Animals,
    Stage::SnowIce,
    Stage::Light,
    Stage::Populate,
];

impl Stage {
    pub fn name(self) -> &'static str {
        match self {
            Stage::Biomes => "biome layers",
            Stage::Terrain => "terrain noise",
            Stage::Surface => "surface",
            Stage::Caves => "caves",
            Stage::Ravines => "ravines",
            Stage::HeightMap => "height map + sky",
            Stage::Structures => "structures",
            Stage::Lakes => "lakes",
            Stage::Dungeons => "dungeons",
            Stage::Ores => "ores",
            Stage::Trees => "trees",
            Stage::Plants => "plants/patches",
            Stage::Springs => "springs",
            Stage::BiomeExtras => "biome extras",
            Stage::Animals => "animals",
            Stage::SnowIce => "snow/ice",
            Stage::Light => "light updates",
            Stage::Populate => "populate other",
        }
    }
}

const N: usize = STAGES.len();

static ENABLED: AtomicBool = AtomicBool::new(false);

struct State {
    stack: Vec<Stage>,
    mark: Option<u64>,
    /// Read the thread's CPU time instead of the wall clock (`set_thread_cpu_clock`).
    cpu_clock: bool,
    nanos: [u64; N],
    calls: [u64; N],
    under: [[u64; N]; N],
}

thread_local! {
    static STATE: RefCell<State> = const { RefCell::new(State { stack: Vec::new(), mark: None, cpu_clock: false, nanos: [0; N], calls: [0; N], under: [[0; N]; N] }) };
}

/// Turns the timers on or off (a scope entered while off stays inert).
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// Charges the stage until dropped (or until [`Scope::switch`]).
#[must_use = "bind the scope to a variable: it ends when dropped"]
pub struct Scope(bool);

/// Starts timing `stage` (exclusive of any nested scope).
#[inline]
pub fn scope(stage: Stage) -> Scope {
    if !ENABLED.load(Ordering::Relaxed) {
        return Scope(false);
    }
    enter(stage);
    Scope(true)
}

/// Makes this thread's timers read its CPU time (Linux, see `thread_cpu_ns`) instead of the wall clock, so that a cost ratio does not
/// move with the other jobs on a loaded machine. Set it before the scopes are entered (the clocks are not mixed inside a scope).
pub fn set_thread_cpu_clock(on: bool) {
    STATE.with(|s| s.borrow_mut().cpu_clock = on);
}

/// Nanoseconds on the clock a thread's timers use: its CPU time when `cpu` (wall time where that is not available), else wall time.
fn clock(cpu: bool) -> u64 {
    if cpu {
        if let Some(ns) = thread_cpu_ns() {
            return ns;
        }
    }
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    EPOCH.get_or_init(Instant::now).elapsed().as_nanos() as u64
}

/// The calling thread's CPU time in ns (`CLOCK_THREAD_CPUTIME_ID`, 64-bit Linux); `None` elsewhere.
#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
pub fn thread_cpu_ns() -> Option<u64> {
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
    // SAFETY: `ts` is a valid, writable struct laid out like C's `struct timespec` on 64-bit Linux.
    if unsafe { clock_gettime(CLOCK_THREAD_CPUTIME_ID, &mut ts) } != 0 {
        return None;
    }
    Some(ts.tv_sec as u64 * 1_000_000_000 + ts.tv_nsec as u64)
}

/// The calling thread's CPU time in ns; `None` on this platform (the timers then use the wall clock).
#[cfg(not(all(target_os = "linux", target_pointer_width = "64")))]
pub fn thread_cpu_ns() -> Option<u64> {
    None
}

fn enter(stage: Stage) {
    STATE.with(|s| {
        let s = &mut *s.borrow_mut();
        let now = clock(s.cpu_clock);
        if let (Some(&top), Some(mark)) = (s.stack.last(), s.mark) {
            s.nanos[top as usize] += now.saturating_sub(mark);
            s.under[top as usize][stage as usize] += 1;
        }
        s.stack.push(stage);
        s.calls[stage as usize] += 1;
        s.mark = Some(now);
    });
}

fn leave() {
    STATE.with(|s| {
        let s = &mut *s.borrow_mut();
        let now = clock(s.cpu_clock);
        if let (Some(top), Some(mark)) = (s.stack.pop(), s.mark) {
            s.nanos[top as usize] += now.saturating_sub(mark);
        }
        s.mark = Some(now);
    });
}

impl Scope {
    /// Ends this stage and starts `stage` in its place (for a function that runs through several phases).
    #[inline]
    pub fn switch(&mut self, stage: Stage) {
        if self.0 {
            leave();
            enter(stage);
        }
    }
}

impl Drop for Scope {
    #[inline]
    fn drop(&mut self) {
        if self.0 {
            leave();
        }
    }
}

/// Exclusive nanoseconds and scope entries per stage (indexed like [`STAGES`]) of this thread.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Totals {
    pub nanos: [u64; N],
    pub calls: [u64; N],
    /// `under[parent][child]`: scopes of `child` entered directly inside `parent` (to take the timers' own cost off).
    pub under: [[u64; N]; N],
}

/// Takes this thread's totals and resets them.
pub fn take() -> Totals {
    STATE.with(|s| {
        let s = &mut *s.borrow_mut();
        let t = Totals { nanos: s.nanos, calls: s.calls, under: s.under };
        s.nanos = [0; N];
        s.calls = [0; N];
        s.under = [[0; N]; N];
        s.mark = None;
        t
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn nested_scopes_are_exclusive_and_off_scopes_are_inert() {
        // off: nothing is recorded
        set_enabled(false);
        take();
        {
            let _a = scope(Stage::Terrain);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(take(), Totals::default());

        set_enabled(true);
        let started = std::time::Instant::now();
        {
            let _outer = scope(Stage::Populate);
            std::thread::sleep(Duration::from_millis(2));
            {
                let _inner = scope(Stage::Light);
                std::thread::sleep(Duration::from_millis(30));
            }
            std::thread::sleep(Duration::from_millis(2));
            let mut sw = scope(Stage::Trees);
            std::thread::sleep(Duration::from_millis(5));
            sw.switch(Stage::Ores);
            std::thread::sleep(Duration::from_millis(5));
        }
        let elapsed = started.elapsed().as_nanos() as u64;
        set_enabled(false);
        let t = take();
        let n = |s: Stage| t.nanos[s as usize];
        let c = |s: Stage| t.calls[s as usize];
        assert_eq!((c(Stage::Populate), c(Stage::Light), c(Stage::Trees), c(Stage::Ores)), (1, 1, 1, 1));
        assert!(n(Stage::Light) >= 30_000_000);
        assert_eq!(t.under[Stage::Populate as usize][Stage::Light as usize], 1);
        assert_eq!(t.under[Stage::Populate as usize][Stage::Trees as usize], 1);
        assert_eq!(t.under[Stage::Trees as usize][Stage::Ores as usize], 0);
        // the outer stage was charged only its own sleeps, not the 30 ms of the nested one. Exclusive means the four stages together never exceed the wall
        // time of the run (an inclusive outer would add the nested time again); a slow or coarse clock (Windows sleeps, a loaded machine) only lengthens both
        let sum = n(Stage::Populate) + n(Stage::Light) + n(Stage::Trees) + n(Stage::Ores);
        assert!(n(Stage::Populate) >= 4_000_000 && sum <= elapsed, "populate {} sum {sum} elapsed {elapsed}", n(Stage::Populate));
        assert!(n(Stage::Trees) >= 5_000_000 && n(Stage::Ores) >= 5_000_000);
        // taking resets
        assert_eq!(take(), Totals::default());
    }
}
