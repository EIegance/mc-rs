//! CLIENT-PLAN-2 P-0: what the render thread (the emulator's worker) spends its time on, per subsystem, and what it does (diagnostics only; no
//! picture, no GL state and no Vulkan command depends on any of it). The flight recorder reads these once a frame (`rt_ent`, `rt_be`,
//! `rt_terrain`, `rt_part`, `rt_gui`, `rt_sky`, `rt_frame`, `rt_other`, `rt_idle`, `rt_calls`, `rt_breaks`, `rt_uploads_kb`, `rt_vkcmds`).
//!
//! How the time is attributed: the game thread already tags what it draws (`render_gl::emu_tag`: the spans and scopes of the frame). Each change
//! of the tag to another *subsystem* queues a one-word command (a mark); when the worker runs it, it reads the clock, charges the time since the
//! block's start (or the previous mark) to the subsystem in force, and switches. That is about a dozen clock reads a frame, plus two a block.
//! Time between blocks (waiting for the game thread, spinning, sleeping, or for the emulator's lock) is `idle`. `frame` is the renderer's own
//! begin / end commands (the fence wait, the acquire, the submit, the present are inside it: `rt_fence` ... `rt_present` split it).
//!
//! Off (`set_enabled(false)`, the recorder is off) a mark is never queued and the worker reads no clock: one relaxed load per block.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::OnceLock;
use std::time::Instant;

/// The subsystems the render thread's time is split into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum RtTag {
    /// Everything not tagged (the hand, the clouds, leftovers).
    Other = 0,
    /// Entities, their shadows and name tags.
    Ent,
    /// Block entities (chests, signs, spawners ...).
    Be,
    /// Terrain through the emulator and the native passes queued for it.
    Terrain,
    Part,
    /// The GUI, text and the HUD.
    Gui,
    Sky,
    /// The renderer's frame begin and end commands.
    Frame,
}

/// The number of [`RtTag`]s.
pub const TAGS: usize = 8;
/// The names of the tags, by index (the flight recorder's columns are `rt_<name>`).
pub const NAMES: [&str; TAGS] = ["other", "ent", "be", "terrain", "part", "gui", "sky", "frame"];

impl RtTag {
    /// The subsystem of an emulator profile tag (`render_gl::emu_tag::Tag` as an index: other, gui, text, hud, sky, terrain, entities,
    /// block entities, hand, particles, shadows, name tags). `None` for text, which belongs to whatever draws it.
    pub fn of_profile_tag(index: usize) -> Option<RtTag> {
        Some(match index {
            0 | 8 => RtTag::Other,
            1 | 3 => RtTag::Gui,
            2 => return None,
            4 => RtTag::Sky,
            5 => RtTag::Terrain,
            6 | 10 | 11 => RtTag::Ent,
            7 => RtTag::Be,
            9 => RtTag::Part,
            _ => RtTag::Other,
        })
    }
}

static ENABLED: AtomicBool = AtomicBool::new(false);
static EPOCH: OnceLock<Instant> = OnceLock::new();

static BUSY_NS: [AtomicU64; TAGS] = [const { AtomicU64::new(0) }; TAGS];
static IDLE_NS: AtomicU64 = AtomicU64::new(0);
static CALLS: AtomicU64 = AtomicU64::new(0);
static BREAKS: AtomicU64 = AtomicU64::new(0);
static UPLOAD_BYTES: AtomicU64 = AtomicU64::new(0);
static VKCMDS: AtomicU64 = AtomicU64::new(0);

/// The game thread's side: the subsystem the last queued mark named.
static POSTED: AtomicU8 = AtomicU8::new(0);

#[inline]
fn now_ns() -> u64 {
    // (+1: 0 means "no block running")
    EPOCH.get_or_init(Instant::now).elapsed().as_nanos() as u64 + 1
}

/// Turns the accounting on or off (the client: the flight recorder is on).
pub fn set_enabled(on: bool) {
    // (the clock's zero is before any wait it will measure)
    EPOCH.get_or_init(Instant::now);
    ENABLED.store(on, Ordering::Relaxed);
}

#[inline]
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

// ---------------------------------------------------------------------------------------------------------------------------------------
// the game thread

/// The game thread asks whether a mark for `tag` must be queued: only when it differs from the last one queued.
#[inline]
pub fn want_mark(tag: RtTag) -> bool {
    POSTED.load(Ordering::Relaxed) != tag as u8
}

/// The game thread knows the worker's subsystem is `tag` now (a mark was queued; a frame's begin / end commands end with a mark to `Other`).
pub fn reset_posted(tag: RtTag) {
    POSTED.store(tag as u8, Ordering::Relaxed);
}

// ---------------------------------------------------------------------------------------------------------------------------------------
// the worker

/// The worker's clock: the subsystem in force and when the block began or the last mark was made (ns since the first read; 0 outside a block). It
/// lives in the emulator's state, which the worker holds while it runs a block.
#[derive(Clone, Copy, Debug, Default)]
pub struct WorkerClock {
    cur: u8,
    last: u64,
}

impl WorkerClock {
    /// A block starts running; `from` is when the worker finished the last one (or started waiting): the gap is idle time. Returns whether the
    /// accounting is on (the worker then calls [`WorkerClock::block_end`]).
    #[inline]
    pub fn block_start(&mut self, from: Instant) -> bool {
        if !enabled() {
            self.last = 0;
            return false;
        }
        let now = now_ns();
        let epoch = *EPOCH.get_or_init(Instant::now);
        let idle = from.saturating_duration_since(epoch).as_nanos() as u64 + 1;
        IDLE_NS.fetch_add(now.saturating_sub(idle), Ordering::Relaxed);
        self.last = now;
        true
    }

    /// The block has run `entries` entries: what is left since the last mark goes to the subsystem in force.
    #[inline]
    pub fn block_end(&mut self, entries: u64) {
        self.charge(now_ns());
        self.last = 0;
        CALLS.fetch_add(entries, Ordering::Relaxed);
    }

    #[inline]
    fn charge(&mut self, now: u64) {
        let last = std::mem::replace(&mut self.last, now);
        if last != 0 {
            BUSY_NS[self.cur as usize & (TAGS - 1)].fetch_add(now.saturating_sub(last), Ordering::Relaxed);
        }
    }

    /// The mark: runs on the worker, in the command stream. The time since the last one is charged to the old subsystem; `tag` is the new one.
    pub fn mark(&mut self, tag: RtTag) {
        if self.last != 0 {
            self.charge(now_ns());
        }
        self.cur = tag as u8;
    }
}

/// The worker made `n` Vulkan draw commands.
#[inline]
pub fn vkcmd(n: u64) {
    if enabled() {
        VKCMDS.fetch_add(n, Ordering::Relaxed);
    }
}

/// A rendering scope was ended before the frame's end (an upload to a texture the frame had sampled, a copy from the frame, a read-back).
#[inline]
pub fn scope_break() {
    if enabled() {
        BREAKS.fetch_add(1, Ordering::Relaxed);
    }
}

/// `bytes` of texture or mesh data were staged for upload in the frame.
#[inline]
pub fn upload(bytes: u64) {
    if enabled() {
        UPLOAD_BYTES.fetch_add(bytes, Ordering::Relaxed);
    }
}

static LOD_NS: AtomicU64 = AtomicU64::new(0);

/// The render thread spent `ns` recording the distant terrain's draw (`lod::draw_in_frame`: prepare + record; it is inside the terrain tag, so
/// this is a share of it, not a tag of its own). Counted while the accounting is on.
#[inline]
pub fn lod_cpu(ns: u64) {
    if enabled() {
        LOD_NS.fetch_add(ns, Ordering::Relaxed);
    }
}

/// The distant terrain's recording time since the last call, microseconds.
pub fn take_lod_us() -> u64 {
    LOD_NS.swap(0, Ordering::Relaxed) / 1000
}

static STAGE_NS: AtomicU64 = AtomicU64::new(0);
static STAGE_BYTES: AtomicU64 = AtomicU64::new(0);
static ARENA_GROWS: AtomicU64 = AtomicU64::new(0);
static ARENA_COPY_BYTES: AtomicU64 = AtomicU64::new(0);
static ARENA_KB: AtomicU64 = AtomicU64::new(0);

/// P-1: the vertex memory the arenas hold now (KiB; a level, not reset by [`take_stream`]).
#[inline]
pub fn arena_level(kb: u64) {
    ARENA_KB.store(kb, Ordering::Relaxed);
}

/// P-1: the render thread spent `ns` writing `bytes` of section vertices and palettes into the staging buffer (`record_transfers_of`).
#[inline]
pub fn stage(ns: u64, bytes: u64) {
    if enabled() {
        STAGE_NS.fetch_add(ns, Ordering::Relaxed);
        STAGE_BYTES.fetch_add(bytes, Ordering::Relaxed);
    }
}

/// P-1: a region arena grew (a new buffer, the old contents copied: `copied` bytes).
#[inline]
pub fn arena_grow(copied: u64) {
    if enabled() {
        ARENA_GROWS.fetch_add(1, Ordering::Relaxed);
        ARENA_COPY_BYTES.fetch_add(copied, Ordering::Relaxed);
    }
}

/// The streaming figures since the last [`take_stream`]: microseconds and kilobytes staged, arena growths and kilobytes they copied.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StreamFigures {
    pub stage_us: u64,
    pub stage_kb: u64,
    pub arena_grows: u64,
    pub arena_copy_kb: u64,
    pub arena_kb: u64,
}

pub fn take_stream() -> StreamFigures {
    StreamFigures {
        stage_us: STAGE_NS.swap(0, Ordering::Relaxed) / 1000,
        stage_kb: STAGE_BYTES.swap(0, Ordering::Relaxed) / 1024,
        arena_grows: ARENA_GROWS.swap(0, Ordering::Relaxed),
        arena_copy_kb: ARENA_COPY_BYTES.swap(0, Ordering::Relaxed) / 1024,
        arena_kb: ARENA_KB.load(Ordering::Relaxed),
    }
}

/// What the render thread did since the last [`take`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RtFigures {
    /// Microseconds by [`RtTag`] (index).
    pub busy_us: [u64; TAGS],
    pub idle_us: u64,
    /// Queue entries run.
    pub calls: u64,
    /// Rendering-scope breaks.
    pub breaks: u64,
    pub upload_kb: u64,
    /// Draw commands recorded.
    pub vkcmds: u64,
}

/// The figures since the last call, and starts over.
pub fn take() -> RtFigures {
    RtFigures {
        busy_us: std::array::from_fn(|i| BUSY_NS[i].swap(0, Ordering::Relaxed) / 1000),
        idle_us: IDLE_NS.swap(0, Ordering::Relaxed) / 1000,
        calls: CALLS.swap(0, Ordering::Relaxed),
        breaks: BREAKS.swap(0, Ordering::Relaxed),
        upload_kb: UPLOAD_BYTES.swap(0, Ordering::Relaxed) / 1024,
        vkcmds: VKCMDS.swap(0, Ordering::Relaxed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// The accounting is global (its totals) and off by default; this test turns it on for a few ms, so its assertions allow for the other
    /// tests' workers adding to the totals meanwhile (the clock itself is per emulator).
    #[test]
    fn marks_split_the_time_of_a_block_and_the_gap_before_it_is_idle() {
        let _ = take();
        let mut clock = WorkerClock::default();
        set_enabled(true);
        let waiting_since = Instant::now();
        std::thread::sleep(Duration::from_millis(4));
        assert!(clock.block_start(waiting_since));
        clock.mark(RtTag::Ent);
        std::thread::sleep(Duration::from_millis(6));
        clock.mark(RtTag::Gui);
        std::thread::sleep(Duration::from_millis(3));
        clock.block_end(7);
        // (a second block: its time goes to the subsystem the first one ended in)
        assert!(clock.block_start(Instant::now()));
        std::thread::sleep(Duration::from_millis(2));
        clock.block_end(1);
        vkcmd(5);
        scope_break();
        scope_break();
        upload(3 * 1024);
        let f = take();
        set_enabled(false);
        assert!(f.idle_us >= 4000, "{f:?}");
        assert!(f.busy_us[RtTag::Ent as usize] >= 6000, "{f:?}");
        assert!(f.busy_us[RtTag::Gui as usize] >= 5000, "the rest of block one and block two: {f:?}");
        assert!(f.calls >= 8 && f.vkcmds >= 5 && f.breaks >= 2 && f.upload_kb >= 3, "{f:?}");
        // off: no clock is read and nothing is charged
        let mut off = WorkerClock::default();
        assert!(!off.block_start(Instant::now()));
        off.mark(RtTag::Sky);
        off.block_end(0);
        assert_eq!(off.last, 0);
    }

    #[test]
    fn a_mark_is_wanted_only_when_the_subsystem_changes() {
        reset_posted(RtTag::Other);
        assert!(!want_mark(RtTag::Other));
        assert!(want_mark(RtTag::Ent));
        reset_posted(RtTag::Ent);
        assert!(!want_mark(RtTag::Ent));
        assert!(want_mark(RtTag::Gui));
        reset_posted(RtTag::Other);
    }

    #[test]
    fn profile_tags_map_to_subsystems() {
        // (the order of render_gl::emu_tag::Tag: `profile::TAG_NAMES`, which a test with the `gl-stub` feature compares with it)
        let names = super::super::profile::TAG_NAMES;
        let got: Vec<Option<&str>> = (0..names.len()).map(|i| RtTag::of_profile_tag(i).map(|t| NAMES[t as usize])).collect();
        assert_eq!(
            got,
            [Some("other"), Some("gui"), None, Some("gui"), Some("sky"), Some("terrain"), Some("ent"), Some("be"), Some("other"), Some("part"), Some("ent"), Some("ent")]
        );
        assert_eq!(names[8], "hand");
        assert_eq!(names[2], "text");
    }
}
