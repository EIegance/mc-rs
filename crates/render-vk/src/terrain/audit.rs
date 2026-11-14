//! The terrain's always-on audit (RENDER-AUDIT, 2026-10-30; not vanilla, invisible while nothing is wrong): players on Vulkan reported sections that
//! do not render. This is the cheap check that finds a section the game draws but the terrain cannot, and heals it by asking the game for the
//! mesh again.
//!
//! What it looks at (all CPU-side bookkeeping, no GPU readback; the readback comparison of the arenas is the opt-in `check`):
//! - **every id the game lists in a pass** (`Terrain::draw_pass_ids_in_frame`): the game lists a section only when it holds a mesh for the layer,
//!   so the id must map to a live book slot that has the layer and belongs to the section the id was uploaded for ([`judge_handle`]). A listed id
//!   without a handle, or with a handle of a freed slot, of another section or of a slot without the layer, is a section the game believes
//!   it draws and nothing draws: a *lost* section.
//! - **every live section, a few at a time** ([`step_of`], [`check_book`]): its ranges lie inside the logical arena and inside the buffer behind
//!   it, its region has an arena, its table entry holds its origin and level of detail, and its cull entry is the one the book would write (the
//!   cull entry is rewritten on the spot: healed).
//! - **uploads that stay pending** for [`STUCK_FRAMES`] frames (a staging or arena buffer that cannot be made).
//!
//! A lost section is reported once ([`Shared::lost`], drained by [`Terrain::take_audit`](super::Terrain::take_audit)); the client puts it into
//! the flight recorder and has the section meshed again (which uploads it anew). The counters in [`Summary`] are for the recorder's once-a-second line.

use std::collections::HashSet;

use super::book::{Book, RegionKey, SectionKey};

/// The self-check's mode (the `chunk_audit` option, `Off` / `Light` / `Full`; the client sets it with [`set_mode`] when the option changes).
/// `Off` does no audit work at all: no listed-id judge, no book scan, no stuck-upload check, and a lost section is not healed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    Off,
    /// The default: today's check (the listed ids every pass, [`STEP_SLOTS`] table slots every [`STEP_FRAMES`] frames).
    #[default]
    Light,
    /// For chasing missing chunks: the listed ids every pass, and the whole table once in [`FULL_PASS_FRAMES`] frames, a slice every frame.
    Full,
}

/// The frames one pass over the whole table takes in [`Mode::Full`].
pub const FULL_PASS_FRAMES: u32 = 64;

static MODE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(1);

/// Sets the mode the audit runs in from the next frame on.
pub fn set_mode(mode: Mode) {
    MODE.store(mode as u8, std::sync::atomic::Ordering::Relaxed);
}

/// The mode the audit runs in now.
pub fn mode() -> Mode {
    match MODE.load(std::sync::atomic::Ordering::Relaxed) {
        0 => Mode::Off,
        2 => Mode::Full,
        _ => Mode::Light,
    }
}

/// The book is scanned a tiny slice at a time: in [`Mode::Light`] [`STEP_SLOTS`] table slots every [`STEP_FRAMES`] frames, so the audit costs a few
/// microseconds a frame whatever the frame rate. (Measured 2026-11-01: the scan of 1/64 of the book in every frame cost the render thread 0.4 ms, the fps
/// of a fast machine fell from 1900 to 1200. A pass over a book of 6000 slots now takes 1500 frames: seconds, for a check that only finds what the
/// listed-id audit missed.)
pub const STEP_SLOTS: u32 = 16;
/// The scan takes a step in a frame whose number is a multiple of this (in [`Mode::Light`]).
pub const STEP_FRAMES: u64 = 4;

/// CLIENT-PLAN-3 AUDIT-SAMPLE (user decision D1, 2026-11-10): in [`Mode::Light`] a pass judges one listed id of [`SAMPLE_PERIOD`], the ones whose
/// number plus the frame's is a multiple of it, so every id is judged once in [`SAMPLE_PERIOD`] frames (a lost section is found within that many
/// frames instead of in the frame it is first listed). At 1080p / RD 32 the judge of every listed id (about 3300 ids in each of two passes a
/// frame, a section-table read each) cost the render thread 0.15 to 0.28 ms a frame (`chunk_audit=off` A/B, 2026-11-12). [`Mode::Full`] still
/// judges every id every pass. `MC_AUDIT_SAMPLE=off` (a diagnostic switch for A/B runs) puts Light back on every id.
pub const SAMPLE_PERIOD: u64 = 16;

/// Whether the listed id `id` is judged in a pass of the frame numbered `frame` in `mode`.
pub fn sampled(mode: Mode, id: u32, frame: u64) -> bool {
    Sample::new(mode, frame).hits(id)
}

/// [`sampled`] for the ids of one pass: the mode and the switch are read once, an id costs an add and a mask.
#[derive(Clone, Copy)]
pub struct Sample {
    all: bool,
    none: bool,
    phase: u64,
}

impl Sample {
    pub fn new(mode: Mode, frame: u64) -> Sample {
        Sample { all: mode == Mode::Full || (mode == Mode::Light && !sampling()), none: mode == Mode::Off, phase: frame }
    }

    #[inline]
    pub fn hits(&self, id: u32) -> bool {
        const _: () = assert!(SAMPLE_PERIOD.is_power_of_two());
        !self.none && (self.all || (u64::from(id).wrapping_add(self.phase)) & (SAMPLE_PERIOD - 1) == 0)
    }
}

/// Whether Light samples (the default; `MC_AUDIT_SAMPLE=off` judges every listed id as before the sample was made).
fn sampling() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("MC_AUDIT_SAMPLE").map_or(true, |v| !matches!(v.trim(), "off" | "0")))
}

/// Whether the frame numbered `frame` takes a step of the book scan in `mode`.
pub fn step_due(mode: Mode, frame: u64) -> bool {
    match mode {
        Mode::Off => false,
        Mode::Light => frame.is_multiple_of(STEP_FRAMES),
        Mode::Full => true,
    }
}

/// The table slots one step covers in `mode` for a book of `slots`: [`STEP_SLOTS`] in Light, the book over [`FULL_PASS_FRAMES`] frames (at least one
/// slot) in Full, none in Off.
pub fn step_slots(mode: Mode, slots: u32) -> u32 {
    match mode {
        Mode::Off => 0,
        Mode::Light => STEP_SLOTS,
        Mode::Full => slots.div_ceil(FULL_PASS_FRAMES).max(1),
    }
}

/// The table slots `cursor..end` the next step covers, of `slots` in all, `size` at most per step, and the cursor after it (0 after the last slot: the
/// pass is done).
pub fn step_of(cursor: u32, slots: u32, size: u32) -> (u32, u32, u32) {
    let cursor = if cursor >= slots { 0 } else { cursor };
    let end = cursor.saturating_add(size.max(1)).min(slots);
    (cursor, end, if end >= slots { 0 } else { end })
}
/// Frames an upload may stay pending before it is reported.
pub const STUCK_FRAMES: u64 = 90;
/// The most lines kept for the client between two polls.
pub const MAX_LINES: usize = 64;

/// What is wrong with a listed section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// The id has no handle for the layer (the upload never ran, failed, or was dropped).
    NoHandle,
    /// The handle's slot holds no section (freed).
    DeadSlot,
    /// The handle's slot holds another section.
    WrongSection(SectionKey),
    /// The section has no vertices in the layer.
    NoLayer,
    /// The section's ranges run past the arena (logical capacity or the buffer behind it), or its region has no arena.
    OutsideArena,
    /// The section's table entry does not hold its origin and level of detail.
    BadEntry,
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Fault::NoHandle => write!(f, "no handle"),
            Fault::DeadSlot => write!(f, "handle of a freed slot"),
            Fault::WrongSection(k) => write!(f, "slot holds another section {k:?}"),
            Fault::NoLayer => write!(f, "slot has no vertices in the layer"),
            Fault::OutsideArena => write!(f, "ranges outside the arena"),
            Fault::BadEntry => write!(f, "table entry differs"),
        }
    }
}

/// The counters for the flight recorder's line (monotonic; the client prints differences).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Summary {
    /// Ids the passes listed (summed over the passes), and those of them that were lost.
    pub listed: u64,
    pub lost_listed: u64,
    /// Faults of the whole-book scans, and cull entries rewritten.
    pub book_faults: u64,
    pub entries_healed: u64,
    /// Whole-book scans made, and the sections they looked at in the last one.
    pub scans: u64,
    pub scanned: u32,
    /// Frames whose transfers failed (the passes still drew what exists), and the uploads left pending by the per-frame budget.
    pub transfer_failures: u64,
    pub deferred_uploads: u64,
    /// Uploads waiting now, and the frames the oldest has waited.
    pub pending: u32,
    pub pending_frames: u32,
    /// Distinct reports of stuck uploads.
    pub stuck: u64,
}

/// What the client takes: the sections to mesh again and the lines for the recorder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    pub lost: Vec<SectionKey>,
    pub lines: Vec<String>,
}

/// The audit's findings between polls (behind a mutex the client reads without touching the terrain's own lock).
#[derive(Default)]
pub struct Shared {
    pub lost: HashSet<SectionKey>,
    pub lines: Vec<String>,
    pub summary: Summary,
}

impl Shared {
    pub fn line(&mut self, text: String) {
        if self.lines.len() < MAX_LINES {
            self.lines.push(text);
        }
    }

    /// `key` is lost: reported once until polled.
    pub fn lose(&mut self, key: SectionKey, why: Fault, layer: Option<usize>) {
        if self.lost.insert(key) {
            let layer = layer.map_or(String::new(), |l| format!(" layer {l}"));
            self.line(format!("lost section {key:?}{layer}: {why}"));
        }
    }

    pub fn take(&mut self) -> Report {
        let mut lost: Vec<SectionKey> = self.lost.drain().collect();
        lost.sort_unstable();
        Report { lost, lines: std::mem::take(&mut self.lines) }
    }
}

/// How many of the first uploads (their sizes in bytes) one frame takes in `budget` bytes: all that fit, and at least one (an upload bigger than the
/// budget goes alone, else it would never go).
pub fn within_budget(sizes: impl IntoIterator<Item = u64>, budget: u64) -> usize {
    let mut used = 0u64;
    let mut n = 0usize;
    for size in sizes {
        used = used.saturating_add(size);
        if used > budget && n > 0 {
            break;
        }
        n += 1;
    }
    n
}

/// Whether the handle the terrain keeps for a client id is one that draws: `key` is the section the id was uploaded for (None: the id was never
/// uploaded), `handle` the handle of the pass' layer (0: none; else table slot + 1).
pub fn judge_handle(book: &Book, key: Option<SectionKey>, handle: u32, layer: usize) -> Option<Fault> {
    if handle == 0 {
        return Some(Fault::NoHandle);
    }
    let slot = handle - 1;
    let Some(rec) = book.section(slot) else { return Some(Fault::DeadSlot) };
    if let Some(k) = key {
        if rec.key != k {
            return Some(Fault::WrongSection(rec.key));
        }
    }
    if book.layer_mask(slot) >> layer & 1 == 0 || rec.places[layer].is_none() {
        return Some(Fault::NoLayer);
    }
    None
}

/// The sections of the book whose ranges are not inside an arena that exists. `buffer_capacity(region, layer)` is the vertices the buffer behind the
/// arena holds (None: no buffer yet); `waiting(slot, layer)` whether the layer's upload is still pending (its buffer may be made by it).
pub fn check_book(book: &Book, buffer_capacity: impl Fn(RegionKey, usize) -> Option<u32>, waiting: impl Fn(u32, usize) -> bool) -> Vec<(SectionKey, Fault)> {
    check_book_in(book, 0, u32::try_from(book.slot_count()).unwrap_or(u32::MAX), buffer_capacity, waiting)
}

/// [`check_book`] for the sections in the table slots `from..to` (the audit takes the book in steps of a frame each, so no frame pays for all of it).
pub fn check_book_in(book: &Book, from: u32, to: u32, buffer_capacity: impl Fn(RegionKey, usize) -> Option<u32>, waiting: impl Fn(u32, usize) -> bool) -> Vec<(SectionKey, Fault)> {
    let mut out = Vec::new();
    for (slot, rec) in book.live_sections_in(from, to) {
        for (layer, place) in rec.places.iter().enumerate() {
            let Some(p) = place else { continue };
            let end = u64::from(p.first) + u64::from(p.count);
            let logical = book.region(rec.region).map_or(0, |r| u64::from(r.arenas[layer].capacity()));
            let bad = match buffer_capacity(rec.region, layer) {
                Some(cap) => end > logical || end > u64::from(cap),
                // (no buffer: fine while the upload that makes it is pending)
                None => !waiting(slot, layer),
            };
            if bad {
                out.push((rec.key, Fault::OutsideArena));
                break;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::book::LayerShape;
    use super::*;

    fn put(book: &mut Book, key: SectionKey, n0: Option<u32>, n1: Option<u32>) -> u32 {
        book.insert(key, 0, [n0, n1], [LayerShape::default(); 2], 0.0, 0).slot
    }

    #[test]
    fn a_live_section_with_the_layer_draws_and_every_other_case_is_a_fault() {
        let mut b = Book::new();
        let s = put(&mut b, (1, 2, 3), Some(40), None);
        assert_eq!(judge_handle(&b, Some((1, 2, 3)), s + 1, 0), None);
        assert_eq!(judge_handle(&b, None, s + 1, 0), None, "an id with no recorded key is judged by the slot alone");
        assert_eq!(judge_handle(&b, Some((1, 2, 3)), 0, 0), Some(Fault::NoHandle));
        assert_eq!(judge_handle(&b, Some((1, 2, 3)), s + 1, 1), Some(Fault::NoLayer), "no translucent layer");
        assert_eq!(judge_handle(&b, Some((9, 9, 9)), s + 1, 0), Some(Fault::WrongSection((1, 2, 3))));
        assert_eq!(judge_handle(&b, Some((1, 2, 3)), 99, 0), Some(Fault::DeadSlot), "a slot past the table");
        b.remove(s, 0);
        assert_eq!(judge_handle(&b, Some((1, 2, 3)), s + 1, 0), Some(Fault::DeadSlot), "removed");
    }

    #[test]
    fn a_slot_given_to_another_section_is_found_by_its_key() {
        let mut b = Book::new();
        let a = put(&mut b, (0, 0, 0), Some(8), None);
        b.remove(a, 0);
        b.release_upto(1);
        // the freed slot is reused by another section
        let c = put(&mut b, (5, 0, 5), Some(8), None);
        assert_eq!(a, c, "the slot was reused");
        assert_eq!(judge_handle(&b, Some((0, 0, 0)), a + 1, 0), Some(Fault::WrongSection((5, 0, 5))));
    }

    #[test]
    fn the_book_scan_finds_ranges_outside_the_arena_and_forgives_a_pending_buffer() {
        let mut b = Book::new();
        let s = put(&mut b, (0, 0, 0), Some(100), Some(10));
        let region = (0, 0);
        let big = 1 << 20;
        assert!(check_book(&b, |_, _| Some(big), |_, _| false).is_empty());
        // the buffer behind the opaque arena is too small for the range
        assert_eq!(check_book(&b, |_, l| Some(if l == 0 { 50 } else { big }), |_, _| false), vec![((0, 0, 0), Fault::OutsideArena)]);
        // no buffer at all: a fault unless the upload is waiting
        assert_eq!(check_book(&b, |r, _| (r != region).then_some(big), |_, _| false).len(), 1);
        assert!(check_book(&b, |r, _| (r != region).then_some(big), |slot, _| slot == s).is_empty());
    }

    /// Walks one whole pass of the book in `mode` (cursor from 0 to 0): the slices, their sizes and the frames it took.
    fn pass(mode: Mode, slots: u32) -> (Vec<(u32, u32)>, u64) {
        let (mut cursor, mut slices, mut frames) = (0u32, Vec::new(), 0u64);
        loop {
            let (from, to, next) = step_of(cursor, slots, step_slots(mode, slots));
            assert_eq!(from, cursor);
            slices.push((from, to));
            frames += 1;
            cursor = next;
            if cursor == 0 || frames > 1_000_000 {
                break;
            }
        }
        (slices, frames)
    }

    #[test]
    fn the_light_sample_judges_every_listed_id_once_in_sixteen_frames() {
        assert_eq!(SAMPLE_PERIOD, 16);
        for id in [1u32, 2, 15, 16, 17, 255, 4097, 1 << 20, u32::MAX - 1] {
            for start in [0u64, 1, 7, 1000, u64::MAX - 20] {
                let n = (start..start + SAMPLE_PERIOD).filter(|&f| sampled(Mode::Light, id, f)).count();
                assert_eq!(n, 1, "id {id} from frame {start}: judged once in {SAMPLE_PERIOD} frames");
            }
        }
        // a frame judges about one id of sixteen (ids 1..=3200: exactly 200 whatever the frame)
        for f in [0u64, 3, 99] {
            assert_eq!((1u32..=3200).filter(|&id| sampled(Mode::Light, id, f)).count(), 200);
        }
        assert!((1u32..=3200).all(|id| sampled(Mode::Full, id, 5)), "full: every id");
        assert!((1u32..=3200).all(|id| !sampled(Mode::Off, id, 5)), "off: none");
    }

    #[test]
    fn the_light_steps_cover_every_slot_once_per_pass_every_fourth_frame() {
        assert_eq!(STEP_SLOTS, 16);
        assert_eq!(STEP_FRAMES, 4);
        for slots in [0u32, 1, 15, 16, 17, 4096, 10_000, 100_000] {
            let (slices, frames) = pass(Mode::Light, slots);
            let seen: u64 = slices.iter().map(|&(a, b)| u64::from(b - a)).sum();
            assert_eq!(seen, u64::from(slots), "{slots} slots");
            assert_eq!(frames, u64::from(slots.div_ceil(STEP_SLOTS)).max(1), "{slots} slots");
            assert!(slices.iter().all(|&(a, b)| b - a <= STEP_SLOTS), "a slice is at most 16 slots");
        }
        // a cursor past the end (the book shrank) starts again
        assert_eq!(step_of(500, 100, STEP_SLOTS), (0, STEP_SLOTS, STEP_SLOTS));
        // the cadence: a step in every fourth frame
        let due: Vec<u64> = (0..16).filter(|&f| step_due(Mode::Light, f)).collect();
        assert_eq!(due, vec![0, 4, 8, 12]);
    }

    #[test]
    fn the_full_steps_spread_the_whole_table_over_64_frames_with_a_slice_every_frame() {
        assert_eq!(FULL_PASS_FRAMES, 64);
        assert!((0..300).all(|f| step_due(Mode::Full, f)), "every frame");
        for slots in [1u32, 15, 16, 63, 64, 65, 1000, 6000, 10_000, 100_000] {
            let size = step_slots(Mode::Full, slots);
            assert_eq!(size, slots.div_ceil(64).max(1), "{slots} slots");
            let (slices, frames) = pass(Mode::Full, slots);
            let seen: u64 = slices.iter().map(|&(a, b)| u64::from(b - a)).sum();
            assert_eq!(seen, u64::from(slots), "{slots} slots: every slot once");
            assert!(frames <= u64::from(FULL_PASS_FRAMES), "{slots} slots: a pass takes at most 64 frames ({frames})");
            assert!(slices.iter().all(|&(a, b)| b - a <= size), "{slots} slots: no slice bigger than {size}");
            assert_eq!(frames, u64::from(slots.div_ceil(size)), "{slots} slots: the slices of {size} make the pass");
        }
    }

    #[test]
    fn off_takes_no_step_and_covers_no_slot() {
        assert!((0..300).all(|f| !step_due(Mode::Off, f)));
        for slots in [0u32, 1, 6000] {
            assert_eq!(step_slots(Mode::Off, slots), 0);
        }
        assert_eq!(Mode::default(), Mode::Light, "the default is today's check");
    }

    #[test]
    fn the_mode_set_is_the_mode_read() {
        let before = mode();
        for m in [Mode::Full, Mode::Off, Mode::Light] {
            set_mode(m);
            assert_eq!(mode(), m);
        }
        set_mode(before);
    }

    #[test]
    fn the_stepped_scan_finds_what_the_whole_scan_finds() {
        let mut b = Book::new();
        let s0 = put(&mut b, (0, 0, 0), Some(100), None);
        let s1 = put(&mut b, (1, 0, 0), Some(100), None);
        assert_eq!((s0, s1), (0, 1));
        let small = |_: RegionKey, _: usize| Some(50u32);
        assert_eq!(check_book_in(&b, 0, 1, small, |_, _| false), vec![((0, 0, 0), Fault::OutsideArena)]);
        assert_eq!(check_book_in(&b, 1, 2, small, |_, _| false), vec![((1, 0, 0), Fault::OutsideArena)]);
        assert!(check_book_in(&b, 2, 99, small, |_, _| false).is_empty(), "past the end");
        assert!(check_book_in(&b, 5, 2, small, |_, _| false).is_empty(), "empty range");
    }

    #[test]
    fn a_frame_takes_the_uploads_that_fit_and_at_least_one() {
        assert_eq!(within_budget([10, 10, 10], 100), 3);
        assert_eq!(within_budget([40, 40, 40], 100), 2, "the third would pass the budget");
        assert_eq!(within_budget([500, 1, 1], 100), 1, "a big upload goes alone");
        assert_eq!(within_budget([], 100), 0);
        assert_eq!(within_budget([u64::MAX, u64::MAX], 100), 1, "no overflow");
    }

    #[test]
    fn findings_are_reported_once_until_polled() {
        let mut sh = Shared::default();
        sh.lose((1, 1, 1), Fault::NoHandle, Some(0));
        sh.lose((1, 1, 1), Fault::DeadSlot, Some(0));
        sh.lose((0, 4, 0), Fault::BadEntry, None);
        let r = sh.take();
        assert_eq!(r.lost, vec![(0, 4, 0), (1, 1, 1)]);
        assert_eq!(r.lines.len(), 2);
        assert!(sh.take().lost.is_empty());
        sh.lose((1, 1, 1), Fault::NoHandle, Some(0));
        assert_eq!(sh.take().lost, vec![(1, 1, 1)], "reported again after a poll");
    }
}
