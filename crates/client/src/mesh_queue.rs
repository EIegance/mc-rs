//! The render chunks' dirty bookkeeping of `WorldRenderer` (D181), without the GL side: which sections need a new mesh and
//! in which order they are compiled.
//!
//! - `markDirty(minX, minY, minZ, maxX, maxY, maxZ)`: every render chunk the box touches is marked dirty (once: a dirty one is
//!   not added again). `notifyBlockChanged` / `notifyLightChanged` mark the 3 x 3 x 3 box round the position,
//!   `notifyRegionChanged` the region grown by one. The Y index wraps modulo 16 (`chunkCountY`), so a box reaching below 0 marks
//!   section 15 and one above 255 marks section 0 (vanilla's `%`). (WG-D6: in a world with bands the column has more sections, the
//!   index is the section's own and a box outside the world marks nothing.) Horizontally the original's window is a torus of
//!   `chunkCountX` slots; here sections are keyed by their absolute position (the whole loaded area is kept compiled), so
//!   there is no aliasing.
//! - `cullChunks`: a render chunk that is not empty is re-tested against the frustum every frame while visible, and one that
//!   is not visible only every 16th frame (its slot index staggers them).
//! - `compileChunks(camera, force)`: every dirty chunk within 16 blocks (squared distance to the centre at most 256, in `float`)
//!   is compiled in the call, nearest first among the visible ones; of the farther ones only the single best one by
//!   `DirtyChunkSorter` (a visible one before any invisible one, then the nearer, then the lower `id`) is. The call reports
//!   whether the dirty list is empty afterwards.

// (position hashing: these sets and maps are only looked up, never iterated - the order lives in the columns' `seq`)
use mc_core::pos_hash::PosMap as HashMap;

use crate::frustum::Class;

/// A section: chunk x, section y (0..16; WG-D6: the world's section range, -8..32 at most), chunk z.
pub type Key = (i32, i32, i32);

/// Why a section was marked dirty (counters only, `MC_FRAME_LOG`'s `#mq_*` rows; nothing here changes what is compiled).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// The section's own chunk arrived (or a reload marked it).
    Own,
    /// A neighbouring chunk arrived (the 3 x 3 box of its notice).
    Neighbour,
    /// A chunk left (the notice round it).
    Unload,
    /// New biome cells (the notice round the column).
    Biome,
    /// Band sections came or went.
    Bands,
    /// A block change of the world.
    Block,
    /// A light change of the world.
    Light,
    /// The terrain audit lost the section's mesh.
    Audit,
    /// Anything else (`mark_section`, a recycled slot).
    Other,
}

/// PERF-STREAM-2: how far from the camera (blocks) a block or light change must be to count as the world's own update, not an edit: the player's
/// reach is 6 blocks, a piston or a TNT blast a few more; such a change is meshed in its frame (`MeshQueue::pick_is_fill` is false for it).
pub const EDIT_REACH: f32 = 32.0;

/// The number of [`Cause`]s.
pub const CAUSES: usize = 9;

/// Counters per cause: the sections newly marked, the marks that found the section dirty or held already, the picks of never-compiled
/// sections and the picks of compiled ones (re-meshes), plus the dirty / held sections dropped with their column and the empty compiles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MarkStats {
    pub marks: [u64; CAUSES],
    pub merged: [u64; CAUSES],
    pub first: [u64; CAUSES],
    pub redo: [u64; CAUSES],
    pub dropped_dirty: u64,
    pub dropped_held: u64,
    pub empty: u64,
    /// Marks of sections of columns that are not loaded (and show nothing), left out.
    pub skipped: u64,
    /// Marks of sections without a block (never compiled, or compiled to nothing): left out, flagged compiled and empty.
    pub air: u64,
    /// Re-marks of far sections out of view put to settle, marks merged into one settling, settled sections released, dropped with their column.
    pub settled: u64,
    pub settle_merged: u64,
    pub settle_released: u64,
    pub dropped_settled: u64,
    /// Marks parked for a column outside the window, parked sections marked when the window reached them.
    pub parked: u64,
    pub unparked: u64,
    /// GP-1 R1: marks of sections of columns the full detail ring holds back, and those marked later when it let go.
    pub ringed: u64,
    pub unringed: u64,
}

/// The counter rows' names: `#mq_<kind>_<cause>`.
pub const MARK_NAMES: [[&str; CAUSES]; 4] = [
    ["#mq_mark_own", "#mq_mark_nbr", "#mq_mark_unload", "#mq_mark_biome", "#mq_mark_bands", "#mq_mark_block", "#mq_mark_light", "#mq_mark_audit", "#mq_mark_other"],
    ["#mq_merged_own", "#mq_merged_nbr", "#mq_merged_unload", "#mq_merged_biome", "#mq_merged_bands", "#mq_merged_block", "#mq_merged_light", "#mq_merged_audit", "#mq_merged_other"],
    ["#mq_first_own", "#mq_first_nbr", "#mq_first_unload", "#mq_first_biome", "#mq_first_bands", "#mq_first_block", "#mq_first_light", "#mq_first_audit", "#mq_first_other"],
    ["#mq_redo_own", "#mq_redo_nbr", "#mq_redo_unload", "#mq_redo_biome", "#mq_redo_bands", "#mq_redo_block", "#mq_redo_light", "#mq_redo_audit", "#mq_redo_other"],
];

/// A far section in view that a chunk's departure marks again: the quiet moment and the most it waits.
pub const SETTLE_QUIET_VISIBLE: std::time::Duration = std::time::Duration::from_millis(120);
pub const SETTLE_MAX_VISIBLE: std::time::Duration = std::time::Duration::from_millis(400);
/// A far section that a neighbouring chunk's arrival marks again waits until the columns round it are there (or will not come), at most this
/// long: the chunks of a row take a second to arrive (they are generated), and a compile after each was 3 compiles a section.
pub const SETTLE_RING_MAX: std::time::Duration = std::time::Duration::from_millis(1500);

/// A far section out of view that was compiled before and is marked again (a block or light change, a chunk that left, ...) waits this long
/// without a new mark (when a flight goes on, the next row of chunks leaving drops it with its column) ...
pub const SETTLE_QUIET_HIDDEN: std::time::Duration = std::time::Duration::from_millis(2500);
/// ... or this long at most since its first mark, then it is compiled (the world may change every tick: lava, water).
pub const SETTLE_MAX_HIDDEN: std::time::Duration = std::time::Duration::from_millis(5000);
/// A section outside the window is never drawn and its mesh is dropped when the window reaches it (`setOrigin`): it waits parked; after this
/// long it is marked anyway (a window that never comes).
pub const PARK_MAX: std::time::Duration = std::time::Duration::from_millis(10_000);

/// The leading row of a flight: a section whose ring reaches columns beyond the radius the server sends (they "will not come") waits for the next row while
/// the camera moves, at most this long since it was marked (the row arrives ~1.3 s after the last at flying speed): compiled at the edge, it was compiled
/// again when the next row arrived.
pub const EDGE_HOLD: std::time::Duration = std::time::Duration::from_millis(2500);
/// The camera counts as moving after it went this far (blocks, horizontally) within `MOVE_WINDOW`, for `MOVE_FOR` after that.
pub const MOVE_BLOCKS: f64 = 3.0;
pub const MOVE_WINDOW: std::time::Duration = std::time::Duration::from_millis(1000);
pub const MOVE_FOR: std::time::Duration = std::time::Duration::from_millis(2000);

/// The most sections a column can have (`WorldBounds`: 8 below the core band, 16 in it, 16 above).
pub const MAX_SY: usize = 40;

/// What a notice asks the world about a column: None = the chunk is not loaded; Some(mask) = loaded, bit `sy - sy_min` set for a section that holds no
/// block (absent or all air: it compiles to nothing, whatever its neighbours hold).
pub type Cols<'a> = &'a dyn Fn(i32, i32) -> Option<u64>;

/// `RenderChunk`'s flags that the ordering reads.
#[derive(Clone, Copy, Debug)]
struct State {
    visible: bool,
    compiled: bool,
    /// Both layers empty (meaningful once compiled).
    layers_empty: bool,
}

impl Default for State {
    /// `WorldRenderer.reload`: every render chunk starts visible, not compiled.
    fn default() -> Self {
        Self { visible: true, compiled: false, layers_empty: true }
    }
}

/// The flags of one column's sections (arrays of this length have no `Default`).
#[derive(Clone, Copy)]
struct ColStates([State; MAX_SY]);

impl Default for ColStates {
    fn default() -> Self {
        Self([State::default(); MAX_SY])
    }
}

impl std::ops::Deref for ColStates {
    type Target = [State; MAX_SY];
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for ColStates {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

/// PERF-GEN-2: one column of the dense mirror of `MeshQueue::state` (see [`VisTable`]).
#[derive(Clone, Copy)]
struct VisCol {
    x: i32,
    /// `VIS_NONE`: the entry is free.
    z: i32,
    /// A bit per section (from the queue's lowest): the flag `visible` is false.
    hidden: u64,
    /// A bit per section: not `RenderChunk.isEmpty` (not compiled, or compiled with a layer that holds something).
    ne: u64,
}

const VIS_NONE: i32 = i32::MIN;
const VIS_FREE: VisCol = VisCol { x: 0, z: VIS_NONE, hidden: 0, ne: 0 };

/// PERF-GEN-2: a dense, direct-mapped mirror of the per-column flags `MeshQueue::state` keeps (two masks per column), so that the draw passes' per-section
/// `is_visible` and the cull's per-column "nothing to change" test are an array read instead of a hash lookup. It never decides anything the map
/// does not: an entry exists only while its column's flags were mirrored (every write of `state` stores the column again), and a column whose slot
/// another column holds, or that has no entry, is answered by the map. The table is `size x size` with `size` the window's width rounded up to a
/// power of two (the index is two masks, no division).
struct VisTable {
    cols: Vec<VisCol>,
    mask: i32,
    shift: u32,
    /// PERF-GEN-3: moves whenever a mirrored column's `hidden` mask, or which column an entry holds, changes (a store of the same flags leaves it):
    /// the renderer's slot bitmap of the visible sections is current while it is the same.
    epoch: u64,
    /// The columns whose entry changed since the log was cleared (`epoch` at that moment: `log_epoch`), at most `LOG_MAX`; `overflow`: more changed than that
    /// (or the table was made again), so the log does not say which.
    log: Vec<(i32, i32)>,
    log_epoch: u64,
    overflow: bool,
    /// The most columns the log keeps (`log_max_for`).
    log_max: usize,
    /// RD80-MOVE-2: a stamp per region of 8 x 8 columns (direct-mapped, `region_mask`): a new number from `region_clock` whenever any mirrored column of the
    /// region (or a column that hashes to the same stamp) is stored with other flags, released, or the table is made again. The same stamp again means the
    /// region's mirrored flags are what they were (`MeshQueue::region_stamp`; the cull skips a region that was settled at that stamp).
    region_rev: Vec<u64>,
    region_mask: i32,
    region_shift: u32,
    region_clock: u64,
}

/// CLIENT-PERF-6 A: the read-only part of a cull (`MeshQueue::cull_view`): what [`MeshQueue::cull_classified_part`] decides per column, made without writing,
/// so that two threads can each plan half of the columns; [`MeshQueue::apply_cull_plans`] then makes the writes (one thread).
pub struct CullView<'a> {
    vis: &'a VisTable,
    state: &'a HashMap<(i32, i32), ColStates>,
    min: i32,
    rows: i32,
    count: i32,
    step: i32,
    pending: bool,
}

/// What a cull does to one column: the sections it tests (`need`, a bit per section from the queue's lowest) and the flag each gets (`show`).
pub struct CullPlan {
    x: i32,
    z: i32,
    need: u64,
    show: u64,
}

impl CullView<'_> {
    /// The plan of each of `columns` that the cull does something for, in `out`: exactly the tests and flags of `cull_classified_part` (a column it leaves
    /// alone has no plan; a column that has no mirror entry gets one even when no section is tested, for the mirror's store).
    /// Returns how many of the columns it did not leave alone by the first test (a mirrored column whose class matches what it shows): 0 means that the same
    /// flags, class and columns again leave all of them alone (RD80-MOVE-2).
    pub fn plan(&self, columns: &[(i32, i32)], mut class_of: impl FnMut(i32, i32, i32, i32) -> Class, visible_in: &(impl Fn(Key) -> bool + ?Sized), out: &mut Vec<CullPlan>) -> usize {
        let (min, rows) = (self.min, self.rows);
        let mut worked = 0usize;
        let all = (1u64 << rows) - 1;
        let default = ColStates::default();
        for &(x, z) in columns {
            let mut mirrored = false;
            let mut whole = None;
            if let Some(e) = self.vis.get(x, z) {
                mirrored = true;
                let (live, dead) = (e.ne & !e.hidden & all, e.ne & e.hidden & all);
                if live == 0 || dead == 0 {
                    let c = class_of(x, z, min, min + rows);
                    if (c == Class::Outside && live == 0) || (c == Class::Inside && dead == 0) {
                        continue;
                    }
                    whole = Some(c);
                }
            }
            worked += 1;
            let states = self.state.get(&(x, z)).unwrap_or(&default);
            let (sx, sz) = (x.rem_euclid(self.count), z.rem_euclid(self.count));
            let mut need = 0u64;
            for (sy, st) in states.iter().take(rows as usize).enumerate() {
                let idx = (sz * rows + sy as i32) * self.count + sx;
                if !st.is_empty() && (!st.visible || (self.pending && !st.compiled) || (idx.wrapping_add(self.step) & 15) == 0) {
                    need |= 1 << sy;
                }
            }
            if need == 0 {
                if !mirrored {
                    out.push(CullPlan { x, z, need: 0, show: 0 });
                }
                continue;
            }
            let whole = whole.unwrap_or_else(|| class_of(x, z, min, min + rows));
            let mut show = 0u64;
            for q in 0..(rows + 3) / 4 {
                if (need >> (q * 4)) & 15 == 0 {
                    continue;
                }
                let end = (q * 4 + 4).min(rows);
                let group = if whole == Class::Straddle { class_of(x, z, min + q * 4, min + end) } else { whole };
                for sy in q * 4..end {
                    if need & (1 << sy) != 0 {
                        let seen = match group {
                            Class::Inside => true,
                            Class::Outside => false,
                            Class::Straddle => visible_in((x, sy + min, z)),
                        };
                        show |= u64::from(seen) << sy;
                    }
                }
            }
            out.push(CullPlan { x, z, need, show });
        }
        worked
    }
}

/// The most columns the change log of the visible mirror keeps, at least.
const LOG_MAX: usize = 1024;

/// RD80-1: the change log of a window `count` columns wide keeps up to a quarter of its columns (a camera turn at RD 80 changes the flags of more than 1024 of the 25 921 columns, which
/// overflowed it and made the renderer rebuild the whole bitmap, 0.5-1 ms a frame; applying a logged column costs a fraction of a rebuilt one).
fn log_max_for(count: i32) -> usize {
    ((count.max(1) as usize).pow(2) / 4).max(LOG_MAX)
}

impl VisTable {
    fn new(count: i32) -> Self {
        let mut t = Self { cols: Vec::new(), mask: 0, shift: 0, epoch: 0, log: Vec::new(), log_epoch: 0, overflow: true, log_max: LOG_MAX, region_rev: Vec::new(), region_mask: 0, region_shift: 0, region_clock: 0 };
        t.resize(count);
        t
    }

    /// Frees every entry; the table fits a window `count` columns wide.
    fn resize(&mut self, count: i32) {
        let size = (count.max(1) as u32).next_power_of_two();
        self.shift = size.trailing_zeros();
        self.mask = size as i32 - 1;
        self.cols.clear();
        self.cols.resize((size as usize) * (size as usize), VIS_FREE);
        self.epoch += 1;
        self.overflow = true;
        self.log_max = log_max_for(count);
        // (regions of 8 columns: a side of count / 8 + 2 regions, rounded up to a power of two; a window's regions never share a stamp unless it is larger than this)
        let rside = ((count.max(1) as u32) / 8 + 2).next_power_of_two();
        self.region_shift = rside.trailing_zeros();
        self.region_mask = rside as i32 - 1;
        self.region_clock += 1;
        let stamp = self.region_clock;
        self.region_rev.clear();
        self.region_rev.resize((rside as usize) * (rside as usize), stamp);
    }

    #[inline]
    fn region_index(&self, rx: i32, rz: i32) -> usize {
        (((rx & self.region_mask) << self.region_shift) | (rz & self.region_mask)) as usize
    }

    /// The stamp of the region `(rx, rz)` (columns `rx * 8 ..` / `rz * 8 ..`).
    fn region_stamp(&self, rx: i32, rz: i32) -> u64 {
        self.region_rev.get(self.region_index(rx, rz)).copied().unwrap_or(0)
    }

    /// Something about column `(x, z)`'s mirrored entry changed: its region gets a new stamp.
    fn bump_region(&mut self, x: i32, z: i32) {
        self.region_clock += 1;
        let (i, c) = (self.region_index(x >> 3, z >> 3), self.region_clock);
        if let Some(r) = self.region_rev.get_mut(i) {
            *r = c;
        }
    }

    /// Notes that column `(x, z)`'s mirrored `hidden` mask changed (or the entry now holds another column / none).
    fn changed(&mut self, x: i32, z: i32) {
        self.epoch += 1;
        if self.log.len() < self.log_max {
            self.log.push((x, z));
        } else {
            self.overflow = true;
        }
    }

    #[inline]
    fn index(&self, x: i32, z: i32) -> usize {
        (((x & self.mask) << self.shift) | (z & self.mask)) as usize
    }

    /// The entry of column `(x, z)` if it is mirrored.
    #[inline]
    fn get(&self, x: i32, z: i32) -> Option<&VisCol> {
        self.cols.get(self.index(x, z)).filter(|e| e.x == x && e.z == z)
    }

    /// Mirrors the flags of column `(x, z)` (its `rows` sections); a slot another column holds stays with it.
    fn store(&mut self, x: i32, z: i32, states: &ColStates, rows: usize) {
        let i = self.index(x, z);
        let Some(e) = self.cols.get_mut(i) else {
            self.changed(x, z);
            self.bump_region(x, z);
            return;
        };
        if e.z != VIS_NONE && (e.x, e.z) != (x, z) {
            // (a column the mirror cannot hold: the map answers for it, and whatever it was written to must reach the bitmap too)
            self.changed(x, z);
            self.bump_region(x, z);
            return;
        }
        let (mut hidden, mut ne) = (0u64, 0u64);
        for (sy, st) in states.iter().take(rows).enumerate() {
            hidden |= u64::from(!st.visible) << sy;
            ne |= u64::from(!st.is_empty()) << sy;
        }
        let moved = (e.x, e.z, e.hidden) != (x, z, hidden);
        let other = (e.x, e.z, e.hidden, e.ne) != (x, z, hidden, ne);
        *e = VisCol { x, z, hidden, ne };
        if moved {
            self.changed(x, z);
        }
        if other {
            self.bump_region(x, z);
        }
    }

    /// The column's flags are gone.
    fn release(&mut self, x: i32, z: i32) {
        let i = self.index(x, z);
        if let Some(e) = self.cols.get_mut(i).filter(|e| e.x == x && e.z == z) {
            *e = VIS_FREE;
        }
        self.changed(x, z);
        self.bump_region(x, z);
    }
}

impl State {
    /// `RenderChunk.isEmpty`.
    fn is_empty(&self) -> bool {
        self.compiled && self.layers_empty
    }
}

/// The dirty sections of one chunk column: which (a bit per section y) and when each was marked.
struct Column {
    x: i32,
    z: i32,
    /// A bit per section, counted from the queue's lowest section (`MeshQueue::iy`).
    mask: u64,
    /// `seq` of the marking of each dirty section (its place in `dirtyChunks`).
    seq: [u64; MAX_SY],
    /// Why each dirty section was marked (counters).
    cause: [Cause; MAX_SY],
}

/// How far (in columns) the far pick looks round the camera before it falls back to every column.
const RING_LIMIT: i32 = 12;

pub struct MeshQueue {
    /// `chunkCountX` (= `chunkCountZ`).
    count: i32,
    /// WG-D6: the sections of a column (the lowest index and how many; vanilla 0 and 16).
    sy_min: i32,
    sy_count: i32,
    /// `dirtyChunks` and the render chunks' `dirty` flags, kept by column: a section's place in the list is the `seq` it
    /// was marked with (the list's order is the order of the marks; removing sections keeps the rest in order).
    cols: Vec<Column>,
    /// `(x, z)` -> index into `cols`.
    col_index: HashMap<(i32, i32), u32>,
    /// The number of dirty sections.
    dirty_count: usize,
    /// The next `seq`.
    next_seq: u64,
    /// Tests: every pick takes the plain scan of all sections.
    #[cfg(test)]
    scan_only: bool,
    /// The flags by column, one per section y (a column's entry holds the defaults until a section is touched: the same as absent).
    state: HashMap<(i32, i32), ColStates>,
    /// RD80-MOVE-2: moves whenever a column is added to `state` or columns are dropped from it (which columns have flags, not what the flags are).
    state_keys: u64,
    /// PERF-GEN-2: the dense mirror of `state`'s `visible` / empty flags (`VisTable`); every write of `state` stores its column here.
    vis: VisTable,
    /// `cullStep`.
    cull_step: i32,
    /// CLIENT-PERF-6 A: moves with every write of `state` that is not the cull's own (a section compiled, recycled, emptied, a column dropped, the window
    /// made again): what `cull_memo` reads to know the flags may have another input than at the last cull.
    state_rev: u64,
    /// LOD-SEAM-HOLD: moves whenever a section's `compiled` flag may have changed (compiled, emptied, recycled, a column dropped, the window made again): the distant terrain's
    /// plan cover and cover mask are made again from it (`column_compiled_to` answers differently only after one of those).
    compile_gen: u64,
    /// PT10-FOV-FIRST: a section that was never compiled is tested against the frustum every frame (not only every 16th while its flag says
    /// visible), so a column that just arrived is not "visible" for up to 16 frames and a turn re-sorts the waiting sections at once. Off: vanilla's
    /// culling. Only the flag the queue sorts by changes (a never-compiled section draws nothing), never which sections are compiled.
    pending_cull: bool,
    /// The performance layer's hint (`mesh_ahead`): every section marked since the last `take_touched`, dirty already
    /// or not; None: not kept.
    touched: Option<Vec<Key>>,
    /// The fill gate (`fill_gate.rs`): None = off (vanilla's queue as it is).
    gate: Option<Gate>,
    /// The cause the marks of the notice being made get, and the column whose arrival it is (its own sections are `Own`).
    cause: Cause,
    origin: Option<(i32, i32)>,
    /// The lean marking (the performance layer, with the fill gate): sections of columns that are not loaded are not marked, and far re-marks out
    /// of view settle (`SETTLE_*`). Off: vanilla's marking.
    lean: bool,
    /// Lean marking, with the radius the server sends known: a held section waits for the columns round it even when no chunk has arrived for a
    /// moment (a flight into new land has pauses between the rows, and a section compiled in a pause was compiled again by the next chunk).
    ring_always: bool,
    /// `release_held`: a column's ring answer, kept (cleared) between calls (RD80-1: a new table every frame while sections are held).
    ring_memo: HashMap<(i32, i32), (bool, bool)>,
    /// Parts of the lean marking switched off (`MC_MESH_LEAN=-skip,-settle,-partial,-park,-ring`; bits 1, 2, 4, 8, 16): for finding which part a difference comes from.
    lean_off: u8,
    /// The columns the renderer's window holds, `(x0, x1, z0, z1)` (lean marking in a live world; None: no rule).
    window: Option<(i32, i32, i32, i32)>,
    /// The columns of the notice being made that are not loaded (lean only).
    skip: Vec<(i32, i32)>,
    /// The loaded columns of the notice being made with sections that hold no block (lean only): `((x, z), mask)`, bit `sy - sy_min`.
    air: Vec<((i32, i32), u64)>,
    /// GP-1 R1: the full detail ring (`lod_ring`); a mark for a section of a column it `holds` (beyond N + 2 and drawn by the distant terrain) waits in
    /// `ringed` instead of making a real mesh, and goes into the dirty list when the ring no longer holds the column. None: vanilla's marking.
    ring: Option<std::sync::Arc<crate::lod_ring::Ring>>,
    ringed: HashMap<(i32, i32), Vec<(Key, Cause)>>,
    /// The camera of the last `release_settled`.
    cam: (f64, f64, f64),
    /// Where and when the camera was last measured for movement, and until when it counts as moving (`EDGE_HOLD`).
    move_anchor: Option<((f64, f64), std::time::Instant)>,
    moving_until: Option<std::time::Instant>,
    /// Counters since the last `take_stats`.
    stats: MarkStats,
    /// PERF-STREAM: the sections picked since the last `clear_pick_kinds` that are fill (never compiled, not marked by a block change): only
    /// these may wait for a worker (`mesh_defer.rs`); an edit's section (compiled before, or marked by a block change) is meshed in its frame.
    pick_fill: mc_core::pos_hash::PosSet<Key>,
    /// Tests: the clock `add` stamps held sections with.
    #[cfg(test)]
    fake_now: Option<std::time::Instant>,
}

/// The sections the fill gate holds back, and when the last never-compiled section was marked.
struct Gate {
    /// Held section -> (`seq` it was marked with, when).
    held: HashMap<Key, (u64, std::time::Instant, Cause)>,
    last_new: Option<std::time::Instant>,
    /// The radius (chunks) the server was last seen to send.
    confirmed: i32,
    /// Compiled sections far away and out of view that were marked again: waiting for a quiet moment (lean marking).
    settle: HashMap<Key, Settle>,
    /// Sections of columns outside the window: `(cause, since)` (lean marking, a live world).
    parked: HashMap<Key, (Cause, std::time::Instant)>,
    parked_checked: Option<std::time::Instant>,
    settle_checked: Option<std::time::Instant>,
}

/// A settling section: the `seq` of its first mark, when it was first and last marked, and why.
struct Settle {
    seq: u64,
    first: std::time::Instant,
    last: std::time::Instant,
    cause: Cause,
    /// Marked by an arrival: waits for the columns round it.
    ring: bool,
}

/// The bounds `RenderChunk.setOrigin` computes: the section grown by 6 blocks (`float` 6.0).
pub fn bounds(key: Key) -> ([f64; 3], [f64; 3]) {
    let (x, y, z) = (key.0 * 16, key.1 * 16, key.2 * 16);
    ([(x as f32 - 6.0) as f64, (y as f32 - 6.0) as f64, (z as f32 - 6.0) as f64], [(x as f32 + 22.0) as f64, (y as f32 + 22.0) as f64, (z as f32 + 22.0) as f64])
}

/// NOTIFY-DEDUP: the notices of one cause in one `collect_dirty` call that were made already. A second notice with the same [`MeshQueue::notice_key`]
/// marks the same sections with the same cause from the same lean lists: every section it reaches is dirty, held, settling or parked by then, so it
/// only renews what the first one set (`settle.last`, `parked`'s instant, `merged` statistics, a `touched` duplicate) within the same call. A new
/// set per cause: the block notices of a call all come before its light notices.
#[derive(Default)]
pub struct NoticeSet {
    seen: mc_core::pos_hash::PosSet<(i32, i32, i32)>,
}

impl NoticeSet {
    /// Whether this is the first notice with this position's key (then it must be made).
    #[inline]
    pub fn first(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.seen.insert(MeshQueue::notice_key(x, y, z))
    }

    /// Distinct keys so far.
    pub fn len(&self) -> usize {
        self.seen.len()
    }
}

impl MeshQueue {
    pub fn new(chunk_count: i32) -> Self {
        Self {
            count: chunk_count,
            sy_min: 0,
            sy_count: 16,
            cols: Vec::new(),
            col_index: HashMap::default(),
            dirty_count: 0,
            next_seq: 0,
            #[cfg(test)]
            scan_only: false,
            state: HashMap::default(),
            state_keys: 0,
            vis: VisTable::new(chunk_count),
            cull_step: 0,
            state_rev: 0,
            compile_gen: 0,
            pending_cull: false,
            touched: None,
            gate: None,
            cause: Cause::Other,
            origin: None,
            lean: false,
            ring_always: false,
            ring_memo: HashMap::default(),
            lean_off: 0,
            window: None,
            skip: Vec::new(),
            air: Vec::new(),
            ring: None,
            ringed: HashMap::default(),
            move_anchor: None,
            moving_until: None,
            cam: (0.0, 0.0, 0.0),
            stats: MarkStats::default(),
            pick_fill: Default::default(),
            #[cfg(test)]
            fake_now: None,
        }
    }

    /// PT10-FOV-FIRST: sections that were never compiled are culled every frame (see the field). Off by default (vanilla's `cullChunks`).
    #[cfg_attr(not(feature = "perf-layer"), allow(dead_code))]
    pub fn set_pending_cull(&mut self, on: bool) {
        self.pending_cull = on;
    }

    /// CLIENT-PERF-6 A: see the field.
    pub fn state_rev(&self) -> u64 {
        self.state_rev
    }

    /// Whether never-compiled sections are culled every frame (an input of the cull).
    pub fn pending_cull(&self) -> bool {
        self.pending_cull
    }

    /// CLIENT-PERF-6 A: a cull that `cull_memo` proved cannot change a flag is not made; `cullStep` advances as it would have.
    pub fn skip_cull(&mut self) {
        self.cull_step = self.cull_step.wrapping_add(1);
    }

    #[cfg(test)]
    pub fn cull_step_for_test(&self) -> i32 {
        self.cull_step
    }

    /// Turns the fill gate on (the performance layer's vanilla-like fill order; `fill_gate.rs`) or off.
    #[cfg_attr(not(feature = "perf-layer"), allow(dead_code))]
    pub fn set_gate(&mut self, on: bool) {
        if on {
            self.gate.get_or_insert_with(|| Gate { held: HashMap::default(), last_new: None, confirmed: 0, settle: HashMap::default(), settle_checked: None, parked: HashMap::default(), parked_checked: None });
        } else if let Some(g) = self.gate.take() {
            // (what was held is dirty like any other)
            let mut held: Vec<(Key, u64, Cause)> = g.held.into_iter().map(|(k, v)| (k, v.0, v.2)).collect();
            held.sort_by_key(|h| h.1);
            for (k, seq, cause) in held {
                self.insert_dirty(k, seq, cause);
            }
            let mut settling: Vec<(Key, u64, Cause)> = g.settle.into_iter().map(|(k, v)| (k, v.seq, v.cause)).collect();
            settling.sort_by_key(|h| h.1);
            for (k, seq, cause) in settling {
                self.insert_dirty(k, seq, cause);
            }
            let mut parked: Vec<(Key, Cause)> = g.parked.into_iter().map(|(k, v)| (k, v.0)).collect();
            parked.sort_by_key(|p| p.0);
            for (k, cause) in parked {
                let seq = self.next_seq;
                if self.insert_dirty(k, seq, cause) {
                    self.next_seq += 1;
                }
            }
        }
    }

    /// The sections the gate holds.
    #[cfg_attr(not(feature = "perf-layer"), allow(dead_code))]
    pub fn held_len(&self) -> usize {
        self.gate.as_ref().map_or(0, |g| g.held.len())
    }

    /// Whether the gate is on and has seen new sections lately or holds some (a scan of the window is worth it).
    #[cfg_attr(not(feature = "perf-layer"), allow(dead_code))]
    pub fn gate_busy(&self, now: std::time::Instant) -> bool {
        self.gate.as_ref().is_some_and(|g| !g.held.is_empty() || g.last_new.is_some_and(|t| now.duration_since(t) < crate::fill_gate::FLOW_GAP * 4))
    }

    /// Whether never-compiled sections were marked within `FLOW_GAP`.
    #[cfg_attr(not(feature = "perf-layer"), allow(dead_code))]
    pub fn gate_flow(&self, now: std::time::Instant) -> bool {
        self.gate.as_ref().is_some_and(|g| g.last_new.is_some_and(|t| now.duration_since(t) < crate::fill_gate::FLOW_GAP))
    }

    /// The radius the server was last seen to send (0 = not yet).
    #[cfg_attr(not(feature = "perf-layer"), allow(dead_code))]
    pub fn gate_confirmed(&self) -> i32 {
        self.gate.as_ref().map_or(0, |g| g.confirmed)
    }

    #[cfg_attr(not(feature = "perf-layer"), allow(dead_code))]
    pub fn gate_confirm(&mut self, radius: i32) {
        if let Some(g) = self.gate.as_mut() {
            g.confirmed = radius;
        }
    }

    /// Moves the held sections `limits` lets go (or held for `max_hold`) into the dirty list, with the `seq` they were marked with.
    /// A section within 16 blocks is never held (`compileChunks` takes those at once). Returns how many were released.
    ///
    /// While chunks are still arriving (`limits.flow`) a section also waits for the columns round its own (`ring_ready(x, z)`: the column is
    /// loaded, or will never come): a section compiled before its neighbours arrive is compiled again when they do (their arrival marks the
    /// border), which was 2.6 compiles a section in a 12-chunk fill. Once the arrivals stop, or after `max_hold`, it goes whatever the ring is.
    #[cfg_attr(not(feature = "perf-layer"), allow(dead_code))]
    pub fn release_held(
        &mut self,
        now: std::time::Instant,
        cam: (f64, f64, f64),
        limits: &crate::fill_gate::Limits,
        max_hold: std::time::Duration,
        ring_ready: &dyn Fn(i32, i32) -> bool,
        beyond: &dyn Fn(i32, i32) -> bool,
    ) -> usize {
        if self.gate.as_ref().is_none_or(|g| g.held.is_empty()) {
            return 0;
        }
        let edge_hold = self.lean && self.lean_off & 64 == 0 && self.camera_moving(now, cam);
        let Some(g) = self.gate.as_ref() else { return 0 };
        let mut go: Vec<(u64, Key, Cause)> = Vec::new();
        // (a column's answer is the same for its sections)
        let mut ring = std::mem::take(&mut self.ring_memo);
        ring.clear();
        for (&key, &(seq, since, cause)) in &g.held {
            let d2 = Self::squared_distance(key, cam);
            if d2 <= 256.0 || now.duration_since(since) >= max_hold {
                go.push((seq, key, cause));
                continue;
            }
            if !limits.releases((d2 as f64).sqrt(), self.is_visible(key)) {
                continue;
            }
            let ready = !(limits.flow || self.ring_always) || {
                // (all columns round it there or not to come, and whether one of those is beyond the radius)
                let (all, edge) = *ring.entry((key.0, key.2)).or_insert_with(|| {
                    let (mut all, mut edge) = (true, false);
                    for dz in -1..=1 {
                        for dx in -1..=1 {
                            let (x, z) = (key.0 + dx, key.2 + dz);
                            if !ring_ready(x, z) {
                                all = false;
                            } else if beyond(x, z) {
                                edge = true;
                            }
                        }
                    }
                    (all, edge)
                });
                all && !(edge_hold && edge && now.saturating_duration_since(since) < EDGE_HOLD)
            };
            if ready {
                go.push((seq, key, cause));
            }
        }
        self.ring_memo = ring;
        // (the list's order is the order of the marks)
        go.sort_unstable_by_key(|t| t.0);
        if let Some(g) = self.gate.as_mut() {
            for &(_, k, _) in &go {
                g.held.remove(&k);
            }
        }
        for &(seq, k, cause) in &go {
            self.insert_dirty(k, seq, cause);
        }
        go.len()
    }

    /// Whether the camera went `MOVE_BLOCKS` within `MOVE_WINDOW` lately (a flight: the next row of chunks is on its way).
    fn camera_moving(&mut self, now: std::time::Instant, cam: (f64, f64, f64)) -> bool {
        let here = (cam.0, cam.2);
        match self.move_anchor {
            Some((a, t)) if now.saturating_duration_since(t) < MOVE_WINDOW => {
                if (here.0 - a.0).hypot(here.1 - a.1) >= MOVE_BLOCKS {
                    self.moving_until = Some(now + MOVE_FOR);
                    self.move_anchor = Some((here, now));
                }
            }
            _ => {
                if let Some((a, _)) = self.move_anchor {
                    if (here.0 - a.0).hypot(here.1 - a.1) >= MOVE_BLOCKS {
                        self.moving_until = Some(now + MOVE_FOR);
                    }
                }
                self.move_anchor = Some((here, now));
            }
        }
        self.moving_until.is_some_and(|t| now < t)
    }

    /// WG-D6: the sections of a column are `min..min + count` (the world's bounds; vanilla 0 and 16). A change empties the queue like `reload`
    /// (the caller marks the sections that exist).
    pub fn set_span(&mut self, min: i32, count: i32) {
        let count = count.clamp(1, MAX_SY as i32);
        if (min, count) != (self.sy_min, self.sy_count) {
            self.sy_min = min;
            self.sy_count = count;
            self.reload(self.count);
        }
    }

    /// The sections of a column: `(lowest index, how many)`.
    pub fn span(&self) -> (i32, i32) {
        (self.sy_min, self.sy_count)
    }

    /// The place of section index `sy` in a column's masks and flags.
    #[inline]
    fn iy(&self, sy: i32) -> usize {
        debug_assert!((self.sy_min..self.sy_min + self.sy_count).contains(&sy), "a render chunk's y index is in the world's sections");
        sy.wrapping_sub(self.sy_min) as usize
    }

    /// Whether section index `sy` is one of the column's.
    #[inline]
    fn in_span(&self, sy: i32) -> bool {
        (self.sy_min..self.sy_min + self.sy_count).contains(&sy)
    }

    /// LOD-SEAM-HOLD: see the field.
    #[cfg(any(feature = "vulkan", test))]
    pub fn compile_generation(&self) -> u64 {
        self.compile_gen
    }

    /// `WorldRenderer.reload()`: no render chunk is dirty or compiled; the caller marks the ones that exist.
    pub fn reload(&mut self, chunk_count: i32) {
        self.count = chunk_count;
        self.cols.clear();
        self.col_index.clear();
        self.dirty_count = 0;
        self.state.clear();
        self.state_keys += 1;
        self.state_rev += 1;
        self.compile_gen += 1;
        self.vis.resize(chunk_count);
        if let Some(g) = self.gate.as_mut() {
            g.held.clear();
            g.settle.clear();
            g.parked.clear();
        }
    }

    pub fn len(&self) -> usize {
        self.dirty_count
    }

    pub fn is_empty(&self) -> bool {
        self.dirty_count == 0
    }

    #[cfg(test)]
    pub fn is_dirty(&self, key: Key) -> bool {
        self.col_index.get(&(key.0, key.2)).is_some_and(|&i| self.cols[i as usize].mask >> self.iy(key.1) & 1 != 0)
    }

    /// The dirty sections in the order of `dirtyChunks` (the order they were marked in).
    fn sections_in_order(&self) -> Vec<Key> {
        let mut v: Vec<(u64, Key)> = Vec::with_capacity(self.dirty_count);
        for c in &self.cols {
            let mut m = c.mask;
            while m != 0 {
                let sy = m.trailing_zeros() as usize;
                m &= m - 1;
                v.push((c.seq[sy], (c.x, sy as i32 + self.sy_min, c.z)));
            }
        }
        v.sort_unstable_by_key(|t| t.0);
        v.into_iter().map(|t| t.1).collect()
    }

    #[cfg(test)]
    fn keys(&self) -> Vec<Key> {
        self.sections_in_order()
    }

    pub fn is_visible(&self, key: Key) -> bool {
        let slow = || self.state.get(&(key.0, key.2)).is_none_or(|c| !self.in_span(key.1) || c[self.iy(key.1)].visible);
        let seen = match self.vis.get(key.0, key.2) {
            Some(e) => !self.in_span(key.1) || e.hidden >> self.iy(key.1) & 1 == 0,
            None => slow(),
        };
        debug_assert_eq!(seen, slow(), "the visible mirror differs at {key:?}");
        seen
    }

    /// RD80-MOVE-2: the stamp of the region of 8 x 8 columns `(rx, rz)` (see `VisTable::region_rev`).
    pub fn region_stamp(&self, rx: i32, rz: i32) -> u64 {
        self.vis.region_stamp(rx, rz)
    }

    /// PERF-GEN-3: moves when any section's `visible` flag may have changed (see `VisTable::epoch`).
    pub fn visible_epoch(&self) -> u64 {
        self.vis.epoch
    }

    /// PERF-GEN-3: the columns whose flags changed since the log was last cleared: `(epoch of that moment, the columns)`, the columns None when more
    /// changed than the log keeps. The renderer's bitmap made at `epoch` is brought up to date from these.
    pub fn visible_log(&self) -> (u64, Option<&[(i32, i32)]>) {
        (self.vis.log_epoch, (!self.vis.overflow).then_some(self.vis.log.as_slice()))
    }

    /// PERF-GEN-3: the renderer has taken the log: a new one starts at the current epoch.
    pub fn clear_visible_log(&mut self) {
        self.vis.log.clear();
        self.vis.overflow = false;
        self.vis.log_epoch = self.vis.epoch;
    }

    /// PERF-GEN-3: [`MeshQueue::is_visible`] of the sections `sy0..sy0 + n` (n at most 64) of column `(x, z)` as a mask (bit `i`: section `sy0 + i`),
    /// from the dense mirror; None when the mirror does not hold the column (ask `is_visible` per section then).
    pub fn visible_mask(&self, x: i32, z: i32, sy0: i32, n: i32) -> Option<u64> {
        if !(0..=64).contains(&n) {
            return None;
        }
        let e = self.vis.get(x, z)?;
        let mut m = 0u64;
        for i in 0..n {
            let y = sy0 + i;
            if !self.in_span(y) || e.hidden >> self.iy(y) & 1 == 0 {
                m |= 1 << i;
            }
        }
        Some(m)
    }

    /// Mirrors the flags of column `(x, z)` into the dense table (after a write of `state`).
    fn sync_col(&mut self, x: i32, z: i32) {
        self.state_rev += 1;
        match self.state.get(&(x, z)) {
            Some(c) => self.vis.store(x, z, c, self.sy_count as usize),
            None => self.vis.release(x, z),
        }
    }

    /// The cause a mark of `key` gets in the notice being made.
    fn cause_for(&self, key: Key) -> Cause {
        match (self.cause, self.origin) {
            (Cause::Neighbour, Some((x, z))) if (key.0, key.2) == (x, z) => Cause::Own,
            (c, _) => c,
        }
    }

    /// Marks one render chunk dirty unless it is.
    fn add(&mut self, key: Key) {
        if let Some(t) = self.touched.as_mut() {
            t.push(key);
        }
        assert!(self.in_span(key.1), "a render chunk's y index is one of the world's sections");
        let sy = self.iy(key.1);
        let cause = self.cause_for(key);
        // (lean marking: a section of a column that is not loaded compiles to nothing; it is marked only to drop a mesh it still has)
        if self.lean && self.lean_off & 1 == 0 && !self.skip.is_empty() && self.skip.contains(&(key.0, key.2)) && !self.state.get(&(key.0, key.2)).is_some_and(|c| c[sy].compiled && !c[sy].layers_empty) {
            self.stats.skipped += 1;
            return;
        }
        // (lean marking: a section without a block compiles to nothing, whatever its neighbours hold; one that still has a mesh is marked to drop it)
        if !self.air.is_empty() && self.air.iter().any(|&(c, m)| c == (key.0, key.2) && m >> sy & 1 != 0) && !self.state.get(&(key.0, key.2)).is_some_and(|c| c[sy].compiled && !c[sy].layers_empty) {
            self.retire_air(key);
            return;
        }
        // (GP-1 R1: the distant terrain draws this column and the ring keeps no real mesh of it; it waits until the ring lets go of the column)
        if self.ring.as_ref().is_some_and(|r| r.holds(key.0, key.2)) {
            self.hold(key, cause);
            return;
        }
        // (lean marking, a live world: a section outside the window is never drawn, and `setOrigin` drops its mesh when the window reaches it; it waits)
        if self.lean && self.gate.is_some() && self.window.is_some_and(|w| !Self::in_rect(w, key.0, key.2)) && Self::squared_distance(key, self.cam) > 256.0 {
            let now = self.now();
            if let Some(g) = self.gate.as_mut() {
                if g.parked.insert(key, (cause, now)).is_none() {
                    self.stats.parked += 1;
                }
            }
            return;
        }
        if self.gate.is_some() {
            // the fill gate: a section that was never compiled waits (`fill_gate.rs`); anything else is marked as vanilla does
            let dirty = self.col_index.get(&(key.0, key.2)).is_some_and(|&i| self.cols[i as usize].mask >> sy & 1 != 0);
            if dirty {
                self.stats.merged[cause as usize] += 1;
                return;
            }
            if self.gate.as_ref().is_some_and(|g| g.held.contains_key(&key)) {
                self.stats.merged[cause as usize] += 1;
                return;
            }
            let compiled = self.state.get(&(key.0, key.2)).is_some_and(|c| c[sy].compiled);
            let now = self.now();
            let settles = Self::settles(cause, self.is_visible(key));
            // (a section settling: another mark only renews its wait, unless it must go now)
            if let Some(st) = self.gate.as_mut().and_then(|g| g.settle.get_mut(&key)) {
                if compiled && settles {
                    st.last = now;
                    st.ring |= Self::needs_ring(cause);
                    self.stats.settle_merged += 1;
                    return;
                }
                let (seq, c) = (st.seq, st.cause);
                if let Some(g) = self.gate.as_mut() {
                    g.settle.remove(&key);
                }
                if compiled {
                    self.insert_dirty(key, seq, c);
                    return;
                }
            }
            if !compiled {
                let seq = self.next_seq;
                self.next_seq += 1;
                if let Some(g) = self.gate.as_mut() {
                    g.held.insert(key, (seq, now, cause));
                    g.last_new = Some(now);
                }
                self.stats.marks[cause as usize] += 1;
                crate::mesh_order_log::held(key);
                return;
            }
            if self.lean && self.lean_off & 2 == 0 && settles && Self::squared_distance(key, self.cam) > 256.0 {
                let seq = self.next_seq;
                self.next_seq += 1;
                if let Some(g) = self.gate.as_mut() {
                    g.settle.insert(key, Settle { seq, first: now, last: now, cause, ring: Self::needs_ring(cause) });
                }
                self.stats.marks[cause as usize] += 1;
                self.stats.settled += 1;
                return;
            }
        }
        let seq = self.next_seq;
        if self.insert_dirty(key, seq, cause) {
            self.next_seq += 1;
            self.stats.marks[cause as usize] += 1;
        } else {
            self.stats.merged[cause as usize] += 1;
        }
    }

    fn hold(&mut self, key: Key, cause: Cause) {
        let v = self.ringed.entry((key.0, key.2)).or_default();
        match v.iter_mut().find(|(k, _)| *k == key) {
            // (a later mark keeps the first cause that matters: a block change must not become a settling neighbour notice)
            Some(e) => {
                if matches!(cause, Cause::Block | Cause::Light | Cause::Own | Cause::Audit) {
                    e.1 = cause;
                }
            }
            None => {
                v.push((key, cause));
                self.stats.ringed += 1;
            }
        }
    }

    /// GP-1 R1: the ring changed (None: off). The sections it held in columns it lets go of are marked now, as they were when they waited.
    pub fn set_ring(&mut self, ring: Option<std::sync::Arc<crate::lod_ring::Ring>>) {
        let same = match (&self.ring, &ring) {
            (None, None) => true,
            (Some(a), Some(b)) => std::sync::Arc::ptr_eq(a, b),
            _ => false,
        };
        if same {
            return;
        }
        self.ring = ring;
        if self.ringed.is_empty() {
            return;
        }
        let go: Vec<(i32, i32)> = self.ringed.keys().copied().filter(|c| !self.ring.as_ref().is_some_and(|r| r.holds(c.0, c.1))).collect();
        let saved = (self.cause, self.origin.take());
        for col in go {
            for (key, cause) in self.ringed.remove(&col).unwrap_or_default() {
                self.cause = cause;
                self.origin = None;
                self.stats.unringed += 1;
                self.add(key);
            }
        }
        (self.cause, self.origin) = saved;
    }

    /// GP-1 R1: sections whose real meshes the renderer freed (`WorldRenderer::free_columns`): they are marked again when the ring lets go of them.
    pub fn ring_freed(&mut self, keys: &[Key]) {
        for &k in keys {
            self.hold(k, Cause::Other);
        }
    }

    /// The sections the ring holds back (the debug line and the tests).
    #[cfg(test)]
    pub fn ringed_len(&self) -> usize {
        self.ringed.values().map(Vec::len).sum()
    }

    /// A section without a block (no mesh to drop): whatever waited for its compile goes, it is flagged compiled and empty as if it had been.
    fn retire_air(&mut self, key: Key) {
        let sy = self.iy(key.1);
        let mut changed = false;
        if self.col_index.get(&(key.0, key.2)).is_some_and(|&i| self.cols[i as usize].mask >> sy & 1 != 0) {
            self.remove(key);
            changed = true;
        }
        if let Some(g) = self.gate.as_mut() {
            changed |= g.held.remove(&key).is_some();
            changed |= g.settle.remove(&key).is_some();
            changed |= g.parked.remove(&key).is_some();
        }
        let st = &mut Self::col_entry(&mut self.state, &mut self.state_keys, (key.0, key.2))[sy];
        changed |= !(st.compiled && st.layers_empty);
        let was = st.compiled;
        st.compiled = true;
        st.layers_empty = true;
        self.compile_gen += !was as u64;
        self.sync_col(key.0, key.2);
        // (counted once: a notice's boxes mark a section from several sides)
        self.stats.air += changed as u64;
    }

    /// The clock the gate stamps with (tests: a fake one).
    fn now(&self) -> std::time::Instant {
        #[cfg(test)]
        let t = self.fake_now.unwrap_or_else(std::time::Instant::now);
        #[cfg(not(test))]
        let t = std::time::Instant::now();
        t
    }

    /// Whether a mark of this cause may wait for a quiet moment when the section is far away: out of view, a neighbouring chunk, a chunk that
    /// left, biome cells, bands, a block or a light change of the world; in view, only the first four (a block change in view is compiled at
    /// once). Never a section's own chunk, the audit, a reload.
    fn settles(cause: Cause, visible: bool) -> bool {
        if visible {
            matches!(cause, Cause::Neighbour | Cause::Unload | Cause::Biome | Cause::Bands)
        } else {
            matches!(cause, Cause::Neighbour | Cause::Unload | Cause::Biome | Cause::Bands | Cause::Block | Cause::Light)
        }
    }

    fn in_rect(w: (i32, i32, i32, i32), x: i32, z: i32) -> bool {
        x >= w.0 && x <= w.1 && z >= w.2 && z <= w.3
    }

    /// The window the renderer holds (None: no rule). The parked sections the new window holds are marked now.
    #[cfg_attr(not(feature = "perf-layer"), allow(dead_code))]
    pub fn set_window(&mut self, now: std::time::Instant, w: Option<(i32, i32, i32, i32)>) {
        self.window = w.filter(|_| self.lean && self.lean_off & 8 == 0);
        let Some(g) = self.gate.as_ref() else { return };
        if g.parked.is_empty() || g.parked_checked.is_some_and(|t| now.saturating_duration_since(t) < std::time::Duration::from_millis(20)) {
            return;
        }
        let go: Vec<(Key, Cause)> = g.parked.iter().filter(|(k, (_, since))| self.window.is_none_or(|w| Self::in_rect(w, k.0, k.2)) || now.saturating_duration_since(*since) >= PARK_MAX).map(|(k, v)| (*k, v.0)).collect();
        if let Some(g) = self.gate.as_mut() {
            g.parked_checked = Some(now);
            for (k, _) in &go {
                g.parked.remove(k);
            }
        }
        self.stats.unparked += go.len() as u64;
        // (the window is not consulted for these: they were parked outside it and it holds them now, or the wait is over)
        let saved = (self.window.take(), self.cause, self.origin.take());
        for (k, cause) in go {
            self.cause = cause;
            self.add(k);
        }
        (self.window, self.cause, self.origin) = saved;
    }

    /// The sections parked outside the window.
    pub fn parked_len(&self) -> usize {
        self.gate.as_ref().map_or(0, |g| g.parked.len())
    }

    /// Whether the cause is the arrival of data round the section (the columns that are still to come mark it again).
    fn needs_ring(cause: Cause) -> bool {
        matches!(cause, Cause::Neighbour | Cause::Biome | Cause::Bands)
    }

    /// See `lean_off`.
    #[cfg_attr(not(feature = "perf-layer"), allow(dead_code))]
    pub fn set_lean_off(&mut self, bits: u8) {
        self.lean_off = bits;
    }

    /// See `ring_always` (only in effect with lean marking).
    #[cfg_attr(not(feature = "perf-layer"), allow(dead_code))]
    pub fn set_ring_always(&mut self, on: bool) {
        self.ring_always = on && self.lean && self.lean_off & 16 == 0;
    }

    /// Lean marking on or off (the performance layer's fill gate must be on too; `set_gate`).
    #[cfg_attr(not(feature = "perf-layer"), allow(dead_code))]
    pub fn set_lean(&mut self, on: bool) {
        self.lean = on;
    }

    /// Moves the settling sections that are quiet, waited `SETTLE_MAX_HIDDEN` (shorter in view) or came within 16 blocks of `cam` into the dirty list, with the
    /// `seq` of their first mark. Returns how many. Called once a frame (it looks at the sections at most every 5 ms).
    #[cfg_attr(not(feature = "perf-layer"), allow(dead_code))]
    pub fn release_settled(&mut self, now: std::time::Instant, cam: (f64, f64, f64), ring_ready: &dyn Fn(i32, i32) -> bool) -> usize {
        self.cam = cam;
        let Some(g) = self.gate.as_ref() else { return 0 };
        if g.settle.is_empty() || g.settle_checked.is_some_and(|t| now.saturating_duration_since(t) < std::time::Duration::from_millis(5)) {
            return 0;
        }
        let mut go: Vec<(u64, Key, Cause)> = Vec::new();
        // (a column's answer is the same for its sections)
        let mut ring: HashMap<(i32, i32), bool> = HashMap::default();
        for (&key, st) in &g.settle {
            let visible = self.is_visible(key);
            // (in view the wait is short; a section that came into view has waited longer than that already)
            let (quiet, most) = match (st.ring, visible) {
                (true, _) => (SETTLE_RING_MAX, SETTLE_RING_MAX),
                (false, true) => (SETTLE_QUIET_VISIBLE, SETTLE_MAX_VISIBLE),
                (false, false) => (SETTLE_QUIET_HIDDEN, SETTLE_MAX_HIDDEN),
            };
            let waited = now.saturating_duration_since(st.first);
            let why = if Self::squared_distance(key, cam) <= 256.0 {
                0
            } else if waited >= most {
                1
            } else if st.ring {
                // the arrivals round it are all in: nothing more will mark it
                if *ring.entry((key.0, key.2)).or_insert_with(|| (-1..=1).all(|dz| (-1..=1).all(|dx| ring_ready(key.0 + dx, key.2 + dz)))) {
                    2
                } else {
                    255
                }
            } else if now.saturating_duration_since(st.last) >= quiet {
                3
            } else {
                255
            };
            if why != 255 {
                crate::mesh_order_log::settled(why, waited.as_millis(), key, st.cause as u8, visible);
                go.push((st.seq, key, st.cause));
            }
        }
        go.sort_unstable_by_key(|t| t.0);
        if let Some(g) = self.gate.as_mut() {
            g.settle_checked = Some(now);
            for &(_, k, _) in &go {
                g.settle.remove(&k);
            }
        }
        for &(seq, k, cause) in &go {
            self.insert_dirty(k, seq, cause);
        }
        self.stats.settle_released += go.len() as u64;
        go.len()
    }

    /// Where a section waits (`MC_MESH_VERIFY`): "dirty", "held", "settling", "parked" or "-".
    pub fn pending(&self, key: Key) -> &'static str {
        if self.in_span(key.1) && self.col_index.get(&(key.0, key.2)).is_some_and(|&i| self.cols[i as usize].mask >> self.iy(key.1) & 1 != 0) {
            "dirty"
        } else if let Some(g) = self.gate.as_ref() {
            if g.held.contains_key(&key) {
                "held"
            } else if g.settle.contains_key(&key) {
                "settling"
            } else if g.parked.contains_key(&key) {
                "parked"
            } else {
                "-"
            }
        } else {
            "-"
        }
    }

    /// The sections settling.
    pub fn settling_len(&self) -> usize {
        self.gate.as_ref().map_or(0, |g| g.settle.len())
    }

    /// Puts a section into the dirty list with the given `seq` unless it is in it; whether it was put.
    fn insert_dirty(&mut self, key: Key, seq: u64, cause: Cause) -> bool {
        use std::collections::hash_map::Entry;
        let sy = self.iy(key.1);
        match self.col_index.entry((key.0, key.2)) {
            Entry::Occupied(o) => {
                let c = &mut self.cols[*o.get() as usize];
                if c.mask >> sy & 1 == 0 {
                    c.mask |= 1 << sy;
                    c.seq[sy] = seq;
                    c.cause[sy] = cause;
                    self.dirty_count += 1;
                    return true;
                }
                false
            }
            Entry::Vacant(v) => {
                crate::mesh_order_log::arrived(key.0, key.2);
                v.insert(self.cols.len() as u32);
                let mut seqs = [0; MAX_SY];
                seqs[sy] = seq;
                let mut causes = [Cause::Other; MAX_SY];
                causes[sy] = cause;
                self.cols.push(Column { x: key.0, z: key.2, mask: 1 << sy, seq: seqs, cause: causes });
                self.dirty_count += 1;
                true
            }
        }
    }

    /// A picked section leaves the dirty list: counted as a first compile or a re-mesh, by the cause that marked it.
    fn remove_picked(&mut self, key: Key, cam: (f64, f64, f64)) {
        let iy = self.iy(key.1);
        let i = self.col_index[&(key.0, key.2)] as usize;
        let cause = self.cols[i].cause[iy] as usize;
        // (PERF-STREAM-2: a change of the world farther than [`EDIT_REACH`] from the camera is nobody's edit that is seen at once: the world's own
        // updates (water, growth, a server's far block changes, the light they move), and so is a chunk coming or going next to a section)
        let far = Self::squared_distance(key, cam) > EDIT_REACH * EDIT_REACH;
        let is = |c: Cause| c as usize == cause;
        if self.state.get(&(key.0, key.2)).is_some_and(|c| c[iy].compiled) {
            self.stats.redo[cause] += 1;
            if is(Cause::Own) || is(Cause::Neighbour) || is(Cause::Unload) || is(Cause::Biome) || is(Cause::Bands) || (far && (is(Cause::Block) || is(Cause::Light))) {
                self.pick_fill.insert(key);
            }
        } else {
            self.stats.first[cause] += 1;
            if !is(Cause::Block) || far {
                self.pick_fill.insert(key);
            }
        }
        self.remove(key);
    }

    /// PERF-STREAM: whether a section picked since the last [`MeshQueue::clear_pick_kinds`] is fill (never compiled and not marked by a block
    /// change; PERF-STREAM-2: or marked by a chunk next to it, or by a change beyond [`EDIT_REACH`]), which may wait for a mesh worker; false for an
    /// edit's section (compiled before, or marked by a block change or its light, near the camera: meshed in its frame as vanilla does) and for a key
    /// not picked.
    #[cfg_attr(not(feature = "perf-layer"), allow(dead_code))]
    pub fn pick_is_fill(&self, key: Key) -> bool {
        self.pick_fill.contains(&key)
    }

    /// PERF-STREAM: forgets the kinds of the picks so far (the end of a frame's meshing).
    pub fn clear_pick_kinds(&mut self) {
        self.pick_fill.clear();
    }

    /// The counters since the last call.
    pub fn take_stats(&mut self) -> MarkStats {
        std::mem::take(&mut self.stats)
    }

    /// The notice of a block change or a light change at a position (the 3 x 3 x 3 box of sections round it); `loaded(x, z)`: whether the
    /// world has the chunk (lean marking leaves the sections of the others out).
    pub fn notify_position_as(&mut self, x: i32, y: i32, z: i32, cause: Cause, loaded: Cols) {
        self.with_skip(x >> 4, z >> 4, loaded, |q| q.with_cause(cause, None, |q| q.notify_position(x, y, z)));
    }

    /// `notify_chunk` of a chunk that arrived; `loaded` as for `notify_position_as`.
    pub fn notify_chunk_arrived(&mut self, cx: i32, cz: i32, loaded: Cols) {
        crate::mesh_order_log::notice('A', cx, cz);
        self.with_skip(cx, cz, loaded, |q| q.notify_chunk(cx, cz));
    }

    /// A partial chunk update (a packet with `full` false): the sections of `mask` were rewritten. Lean marking marks them with the sections
    /// round them (a mesh reads only the blocks and light up to a block beyond its own section); otherwise it is the whole 3 x 3 columns of a new chunk.
    pub fn notify_chunk_updated(&mut self, cx: i32, cz: i32, mask: i32, loaded: Cols) {
        if !self.lean || self.lean_off & 4 != 0 {
            return self.notify_chunk_arrived(cx, cz, loaded);
        }
        crate::mesh_order_log::notice('P', cx, cz);
        self.with_skip(cx, cz, loaded, |q| {
            q.with_cause(Cause::Neighbour, Some((cx, cz)), |q| {
                for sy in 0..16 {
                    if mask >> sy & 1 != 0 {
                        q.notify_region((cx * 16, sy * 16, cz * 16), (cx * 16 + 15, sy * 16 + 15, cz * 16 + 15));
                    }
                }
            })
        });
    }

    /// `notify_chunk` of a chunk that left. Lean marking: the column's own sections are not compiled to nothing, the ones with a mesh are
    /// returned for the caller to drop it (`replace(key, None)`), the others have nothing to drop; the loaded columns round it are marked.
    pub fn notify_chunk_unloaded(&mut self, cx: i32, cz: i32, loaded: Cols) -> Vec<Key> {
        crate::mesh_order_log::notice('U', cx, cz);
        let cleared = if self.lean && self.lean_off & 1 == 0 && loaded(cx, cz).is_none() { self.clear_column(cx, cz) } else { Vec::new() };
        self.with_skip(cx, cz, loaded, |q| q.with_cause(Cause::Unload, None, |q| q.notify_chunk_inner(cx, cz)));
        cleared
    }

    /// `notify_chunk` of a column's new biome cells.
    pub fn notify_chunk_biomes(&mut self, cx: i32, cz: i32, loaded: Cols) {
        crate::mesh_order_log::notice('B', cx, cz);
        self.with_skip(cx, cz, loaded, |q| q.with_cause(Cause::Biome, None, |q| q.notify_chunk_inner(cx, cz)));
    }

    /// A column that is not loaded any more: its dirty, held and settling sections go, the ones whose mesh is not empty are flagged compiled and
    /// empty (the caller drops their meshes) and returned.
    fn clear_column(&mut self, cx: i32, cz: i32) -> Vec<Key> {
        let mut out = Vec::new();
        let (min, n) = (self.sy_min, self.sy_count);
        self.ringed.remove(&(cx, cz));
        for sy in 0..n {
            let key = (cx, sy + min, cz);
            if self.col_index.get(&(cx, cz)).is_some_and(|&i| self.cols[i as usize].mask >> sy & 1 != 0) {
                self.remove(key);
                self.stats.dropped_dirty += 1;
            }
            if let Some(g) = self.gate.as_mut() {
                self.stats.dropped_held += g.held.remove(&key).is_some() as u64;
                self.stats.dropped_settled += g.settle.remove(&key).is_some() as u64;
                g.parked.remove(&key);
            }
            if let Some(c) = self.state.get_mut(&(cx, cz)) {
                let st = &mut c[sy as usize];
                if st.compiled && !st.layers_empty {
                    st.layers_empty = true;
                    out.push(key);
                }
            }
        }
        self.sync_col(cx, cz);
        out
    }

    /// Runs `f` with the not loaded columns round `(cx, cz)` named (lean marking).
    fn with_skip(&mut self, cx: i32, cz: i32, loaded: Cols, f: impl FnOnce(&mut Self)) {
        if self.lean && self.lean_off & 1 == 0 {
            for dz in -1..=1 {
                for dx in -1..=1 {
                    match loaded(cx + dx, cz + dz) {
                        None => self.skip.push((cx + dx, cz + dz)),
                        Some(m) if m != 0 && self.lean_off & 32 == 0 => self.air.push(((cx + dx, cz + dz), m)),
                        Some(_) => {}
                    }
                }
            }
        }
        f(self);
        self.skip.clear();
        self.air.clear();
    }

    /// `mark_section` of a section the terrain audit lost.
    pub fn mark_section_audit(&mut self, key: Key) {
        self.with_cause(Cause::Audit, None, |q| q.add(key));
    }

    fn with_cause(&mut self, cause: Cause, origin: Option<(i32, i32)>, f: impl FnOnce(&mut Self)) {
        let saved = (self.cause, self.origin);
        self.cause = cause;
        self.origin = origin;
        f(self);
        (self.cause, self.origin) = saved;
    }

    /// A section leaves the dirty list (it is dirty).
    fn remove(&mut self, key: Key) {
        let iy = self.iy(key.1);
        let i = self.col_index[&(key.0, key.2)] as usize;
        let c = &mut self.cols[i];
        debug_assert!(c.mask >> iy & 1 != 0);
        c.mask &= !(1 << iy);
        self.dirty_count -= 1;
        if c.mask == 0 {
            self.cols.swap_remove(i);
            self.col_index.remove(&(key.0, key.2));
            if let Some(moved) = self.cols.get(i) {
                *self.col_index.get_mut(&(moved.x, moved.z)).expect("a column's index") = i as u32;
            }
        }
    }

    /// Forgets the columns `gone` names: their dirty sections leave the list and their flags are reset (a position outside the
    /// window has no render chunk in vanilla; if it comes back it is marked and compiled like a new one).
    pub fn prune_columns(&mut self, gone: impl Fn(i32, i32) -> bool) {
        let (min, n) = (self.sy_min, self.sy_count);
        let dirty: Vec<Key> = self
            .cols
            .iter()
            .filter(|c| gone(c.x, c.z))
            .flat_map(|c| (0..n).filter(move |&sy| c.mask >> sy & 1 != 0).map(move |sy| (c.x, sy + min, c.z)))
            .collect();
        self.stats.dropped_dirty += dirty.len() as u64;
        for k in dirty {
            self.remove(k);
        }
        for &(x, z) in self.state.keys() {
            if gone(x, z) {
                self.vis.release(x, z);
            }
        }
        self.state.retain(|&(x, z), _| !gone(x, z));
        self.state_keys += 1;
        self.state_rev += 1;
        self.compile_gen += 1;
        self.ringed.retain(|&(x, z), _| !gone(x, z));
        if let Some(g) = self.gate.as_mut() {
            let before = g.held.len();
            g.held.retain(|k, _| !gone(k.0, k.2));
            self.stats.dropped_held += (before - g.held.len()) as u64;
            let before = g.settle.len();
            g.settle.retain(|k, _| !gone(k.0, k.2));
            self.stats.dropped_settled += (before - g.settle.len()) as u64;
            g.parked.retain(|k, _| !gone(k.0, k.2));
        }
    }

    /// Slice M1 (`MC_MEMSTAT`): the dirty columns, their index, the per-column flags and the perf layer's hint list.
    pub fn mem_counts(&self) -> [usize; 4] {
        [self.cols.len(), self.col_index.len(), self.state.len(), self.touched.as_ref().map_or(0, Vec::len)]
    }

    /// Keeps the sections marked from now on (`take_touched`).
    #[cfg_attr(not(feature = "perf-layer"), allow(dead_code))]
    pub fn keep_touched(&mut self) {
        self.touched.get_or_insert_with(Vec::new);
    }

    /// The sections marked since the last call (see `touched`).
    #[cfg_attr(not(feature = "perf-layer"), allow(dead_code))]
    pub fn take_touched(&mut self) -> Vec<Key> {
        self.touched.as_mut().map(std::mem::take).unwrap_or_default()
    }

    /// Up to `n` dirty sections in the order successive `take_next` calls would pick them if nothing changed (visible
    /// before invisible, then nearer, then the lower id: `DirtyChunkSorter`); a guess for work done ahead, it decides
    /// nothing.
    #[cfg_attr(not(feature = "perf-layer"), allow(dead_code))]
    pub fn likely_next(&self, cam: (f64, f64, f64), n: usize) -> Vec<Key> {
        if n == 0 {
            return Vec::new();
        }
        type Item = (bool, f32, i32, Key);
        let cmp = |a: &Item, b: &Item| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2));
        #[cfg(test)]
        let rings = !self.scan_only;
        #[cfg(not(test))]
        let rings = true;
        if rings && Self::cam_usable(cam) && self.dirty_count > 4 * n {
            // the visible ones round the camera's column, ring by ring, until the n nearest are certain (the same stop as
            // `far_pick`: no column of the next ring holds a section nearer than the n-th)
            let (cx, cz) = ((cam.0 / 16.0).floor() as i32, (cam.2 / 16.0).floor() as i32);
            let mut v: Vec<Item> = Vec::with_capacity(4 * n);
            let offer = |col: (i32, i32), v: &mut Vec<Item>| {
                let Some(&i) = self.col_index.get(&col) else { return };
                let c = &self.cols[i as usize];
                let st = self.state.get(&col);
                let mut m = c.mask;
                while m != 0 {
                    let sy = m.trailing_zeros() as usize;
                    m &= m - 1;
                    if st.is_none_or(|s| s[sy].visible) {
                        let key = (col.0, sy as i32, col.1);
                        v.push((false, Self::squared_distance(key, cam), self.chunk_id(key), key));
                    }
                }
            };
            for r in 0..=RING_LIMIT + 1 {
                if r >= 1 && v.len() >= n {
                    v.select_nth_unstable_by(n - 1, cmp);
                    if Self::ring_bound(r) > v[n - 1].1 {
                        v.truncate(n);
                        v.sort_unstable_by(cmp);
                        return v.into_iter().map(|t| t.3).collect();
                    }
                }
                if r > RING_LIMIT {
                    break;
                }
                if r == 0 {
                    offer((cx, cz), &mut v);
                } else {
                    for x in cx - r..=cx + r {
                        offer((x, cz - r), &mut v);
                        offer((x, cz + r), &mut v);
                    }
                    for z in cz - r + 1..cz + r {
                        offer((cx - r, z), &mut v);
                        offer((cx + r, z), &mut v);
                    }
                }
            }
        }
        let mut v: Vec<Item> = Vec::with_capacity(self.dirty_count);
        for c in &self.cols {
            let st = self.state.get(&(c.x, c.z));
            let mut m = c.mask;
            while m != 0 {
                let sy = m.trailing_zeros() as usize;
                m &= m - 1;
                let key = (c.x, sy as i32, c.z);
                v.push((st.is_some_and(|s| !s[sy].visible), Self::squared_distance(key, cam), self.chunk_id(key), key));
            }
        }
        if v.len() > n {
            v.select_nth_unstable_by(n - 1, cmp);
            v.truncate(n);
        }
        v.sort_unstable_by(cmp);
        v.into_iter().map(|t| t.3).collect()
    }

    /// `WorldRenderer.markDirty(minX, minY, minZ, maxX, maxY, maxZ)` (block coordinates, inclusive).
    pub fn mark_box(&mut self, min: (i32, i32, i32), max: (i32, i32, i32)) {
        let (x0, y0, z0) = (min.0.div_euclid(16), min.1.div_euclid(16), min.2.div_euclid(16));
        let (x1, y1, z1) = (max.0.div_euclid(16), max.1.div_euclid(16), max.2.div_euclid(16));
        // (vanilla bounds: the index wraps; a world with bands marks the sections the box really touches, and none outside the world)
        let vanilla = (self.sy_min, self.sy_count) == (0, 16);
        for x in x0..=x1 {
            for y in y0..=y1 {
                // (`var15 % chunkCountY`, made positive)
                let sy = if vanilla { y.rem_euclid(16) } else { y };
                if !self.in_span(sy) {
                    continue;
                }
                for z in z0..=z1 {
                    self.add((x, sy, z));
                }
            }
        }
    }

    /// What a position's notice marks: the +-1 box of sections round it and the column the position is in (the lean skip / air lists read the
    /// 3 x 3 columns round that one). Two positions with the same key make the same marks, in the same order (P-1 counts the distinct keys of a
    /// frame's notices; [`NoticeSet`] skips the repeats). Packed into three ints: the box's low corner, the extent and own-column bits in the low
    /// five bits of the z.
    #[inline]
    pub fn notice_key(x: i32, y: i32, z: i32) -> (i32, i32, i32) {
        let (x0, y0, z0) = ((x - 1).div_euclid(16), (y - 1).div_euclid(16), (z - 1).div_euclid(16));
        let dx = (x + 1).div_euclid(16) - x0;
        let dy = (y + 1).div_euclid(16) - y0;
        let dz = (z + 1).div_euclid(16) - z0;
        // (the position's own column is x0 or x0 + 1: one bit each)
        let ox = x.div_euclid(16) - x0;
        let oz = z.div_euclid(16) - z0;
        (x0, y0, z0 * 32 + (dx | dy << 1 | dz << 2 | ox << 3 | oz << 4))
    }

    /// `notifyBlockChanged` / `notifyLightChanged`.
    pub fn notify_position(&mut self, x: i32, y: i32, z: i32) {
        self.mark_box((x - 1, y - 1, z - 1), (x + 1, y + 1, z + 1));
    }

    /// `notifyRegionChanged`.
    pub fn notify_region(&mut self, min: (i32, i32, i32), max: (i32, i32, i32)) {
        self.mark_box((min.0 - 1, min.1 - 1, min.2 - 1), (max.0 + 1, max.1 + 1, max.2 + 1));
    }

    /// A chunk column appeared (the client's `Packet51MapChunk` handler: `notifyRegionChanged(cx << 4, 0, cz << 4, +15, 256, +15)`; a world with
    /// bands: the whole column).
    pub fn notify_chunk(&mut self, cx: i32, cz: i32) {
        self.with_cause(Cause::Neighbour, Some((cx, cz)), |q| q.notify_chunk_inner(cx, cz));
    }

    fn notify_chunk_inner(&mut self, cx: i32, cz: i32) {
        let (lo, hi) = (self.sy_min * 16, (self.sy_min + self.sy_count) * 16);
        self.notify_region((cx * 16, lo, cz * 16), (cx * 16 + 15, hi, cz * 16 + 15));
    }

    /// WG-D6: band sections of a column came or went (`mask`: bit `sy + 8` for each, `net_client::chunks::band_mask`): those sections are marked, with
    /// the sections next to them (their faces read the new blocks and light; the core section under or over a band is one of them). Nothing in a world
    /// without bands. (DEEP-SLOW-CHUNKS: every packet marked the column's whole band and its neighbours' - a Deep player's far columns arrive a section
    /// or two at a time, so each packet re-meshed the sections the earlier ones had just made.)
    pub fn notify_band_sections(&mut self, cx: i32, cz: i32, mask: u64) {
        self.with_cause(Cause::Bands, None, |q| q.notify_band_sections_inner(cx, cz, mask));
    }

    fn notify_band_sections_inner(&mut self, cx: i32, cz: i32, mask: u64) {
        // (a world without bands: the index wraps, a band section would mark one of the core's)
        if self.sy_min >= 0 && self.sy_count <= 16 {
            return;
        }
        let (x0, z0) = (cx * 16, cz * 16);
        // (a run of neighbouring sections is one region)
        let mut i = 0;
        while i < 40 {
            if mask >> i & 1 == 0 {
                i += 1;
                continue;
            }
            let start = i;
            while i < 40 && mask >> i & 1 != 0 {
                i += 1;
            }
            let (lo, hi) = ((start - 8) * 16, (i - 8) * 16 - 1);
            self.notify_region((x0, lo, z0), (x0 + 15, hi, z0 + 15));
        }
    }

    /// A render chunk made dirty directly (a section of a loaded chunk after a reload).
    pub fn mark_section(&mut self, key: Key) {
        self.add(key);
    }

    /// `x`, `y`, `z` of the slot a section lives in: its position modulo the window.
    fn slot(&self, key: Key) -> (i32, i32, i32) {
        (key.0.rem_euclid(self.count), key.1 - self.sy_min, key.2.rem_euclid(self.count))
    }

    /// `RenderChunk.id`: assigned in `reload`'s loop order (x, then y, then z).
    pub fn chunk_id(&self, key: Key) -> i32 {
        let (x, y, z) = self.slot(key);
        (x * self.sy_count + y) * self.count + z
    }

    /// `WorldRenderer.cullChunks`: `visible_in` tests a section's bounds (relative to nothing: the callback does the offset).
    pub fn cull(&mut self, sections: impl Iterator<Item = Key>, mut visible_in: impl FnMut(Key) -> bool) {
        let step = self.cull_step;
        let count = self.count;
        let pending = self.pending_cull;
        // (the sections of a column usually come one after another: its entry is looked up once for them)
        let mut column: Option<((i32, i32), &mut ColStates)> = None;
        let (min, rows) = (self.sy_min, self.sy_count);
        let vis = &mut self.vis;
        for key in sections {
            // the index into `WorldRenderer.chunks`: `(z * chunkCountY + y) * chunkCountX + x` of the slot
            let (x, y, z) = (key.0.rem_euclid(count), key.1 - min, key.2.rem_euclid(count));
            let idx = (z * rows + y) * count + x;
            let col = (key.0, key.2);
            let states = match column.take() {
                Some((c, s)) if c == col => s,
                prev => {
                    if let Some((c, s)) = prev {
                        vis.store(c.0, c.1, s, rows as usize);
                    }
                    Self::col_entry(&mut self.state, &mut self.state_keys, col)
                }
            };
            let st = &mut states[y as usize];
            if !st.is_empty() && (!st.visible || (pending && !st.compiled) || (idx.wrapping_add(step) & 15) == 0) {
                st.visible = visible_in(key);
            }
            column = Some((col, states));
        }
        if let Some((c, s)) = column {
            vis.store(c.0, c.1, s, rows as usize);
        }
        self.cull_step = self.cull_step.wrapping_add(1);
    }

    /// `cull` over whole columns (all of their sections each) with SOD-19's region shortcut: `class_of(x, z, y0, y1)` classifies the box of the
    /// sections `y0..y1` of column `(x, z)`. A group that is `Inside` the frustum gets `visible = true` and one that is `Outside` gets
    /// `false` for every section `cull` would test, without `visible_in`; only a `Straddle` group runs the per-section test. The flags are
    /// the ones `cull` leaves when `class_of` is right (a group is classified only when one of its sections is tested).
    pub fn cull_classified(&mut self, columns: impl Iterator<Item = (i32, i32)>, class_of: impl FnMut(i32, i32, i32, i32) -> Class, visible_in: impl FnMut(Key) -> bool) {
        self.cull_classified_part(columns, class_of, visible_in);
        self.cull_step = self.cull_step.wrapping_add(1);
    }

    /// PERF-GEN-2: [`MeshQueue::cull_classified`] for some of the columns of one cull, without advancing `cullStep` (a cull made of several parts
    /// ends with [`MeshQueue::end_cull`]; the columns are independent, so the parts' order does not matter).
    pub fn cull_classified_part(&mut self, columns: impl Iterator<Item = (i32, i32)>, mut class_of: impl FnMut(i32, i32, i32, i32) -> Class, mut visible_in: impl FnMut(Key) -> bool) {
        let step = self.cull_step;
        let count = self.count;
        let pending = self.pending_cull;
        let (min, rows) = (self.sy_min, self.sy_count);
        let all = (1u64 << rows) - 1;
        let vis = &mut self.vis;
        for (x, z) in columns {
            // PERF-GEN-2: a column that is wholly out of the frustum and has no section left to hide (every section that `cull` would test is
            // hidden already), or wholly in with none left to show, would be written with what it holds: nothing to do (`class_of` is pure)
            let mut mirrored = false;
            let mut whole = None;
            if let Some(e) = vis.get(x, z) {
                mirrored = true;
                let (live, dead) = (e.ne & !e.hidden & all, e.ne & e.hidden & all);
                if live == 0 || dead == 0 {
                    let c = class_of(x, z, min, min + rows);
                    if (c == Class::Outside && live == 0) || (c == Class::Inside && dead == 0) {
                        continue;
                    }
                    whole = Some(c);
                }
            }
            let states = Self::col_entry(&mut self.state, &mut self.state_keys, (x, z));
            // the sections `cull` tests: not empty, and not visible or in this frame's 1/16
            let (sx, sz) = (x.rem_euclid(count), z.rem_euclid(count));
            let mut need = 0u64;
            for (sy, st) in states.iter().take(rows as usize).enumerate() {
                let idx = (sz * rows + sy as i32) * count + sx;
                if !st.is_empty() && (!st.visible || (pending && !st.compiled) || (idx.wrapping_add(step) & 15) == 0) {
                    need |= 1 << sy;
                }
            }
            if need == 0 {
                if !mirrored {
                    vis.store(x, z, states, rows as usize);
                }
                continue;
            }
            let whole = whole.unwrap_or_else(|| class_of(x, z, min, min + rows));
            // (groups of 4 sections from the column's lowest; a column of another height ends with a shorter group)
            for q in 0..(rows + 3) / 4 {
                if (need >> (q * 4)) & 15 == 0 {
                    continue;
                }
                let end = (q * 4 + 4).min(rows);
                let group = if whole == Class::Straddle { class_of(x, z, min + q * 4, min + end) } else { whole };
                for sy in q * 4..end {
                    if need & (1 << sy) != 0 {
                        states[sy as usize].visible = match group {
                            Class::Inside => true,
                            Class::Outside => false,
                            Class::Straddle => visible_in((x, sy + min, z)),
                        };
                    }
                }
            }
            vis.store(x, z, states, rows as usize);
        }
    }

    /// CLIENT-PERF-6 A: the read-only part of a cull, which two threads can share.
    pub fn cull_view(&self) -> CullView<'_> {
        CullView { vis: &self.vis, state: &self.state, min: self.sy_min, rows: self.sy_count, count: self.count, step: self.cull_step, pending: self.pending_cull }
    }

    /// CLIENT-PERF-6 A: the writes of the plans [`CullView::plan`] made (from this queue, unchanged since): what `cull_classified_part` writes for those columns.
    pub fn apply_cull_plans(&mut self, plans: impl Iterator<Item = CullPlan>) {
        let rows = self.sy_count;
        for p in plans {
            let states = Self::col_entry(&mut self.state, &mut self.state_keys, (p.x, p.z));
            for sy in 0..rows {
                if p.need >> sy & 1 != 0 {
                    states[sy as usize].visible = p.show >> sy & 1 != 0;
                }
            }
            self.vis.store(p.x, p.z, states, rows as usize);
        }
    }

    /// `cullStep++`: the end of a cull made of [`MeshQueue::cull_classified_part`]s.
    pub fn end_cull(&mut self) {
        self.cull_step = self.cull_step.wrapping_add(1);
    }

    /// RD80-MOVE-2: see `state_keys`.
    pub fn state_keys_generation(&self) -> u64 {
        self.state_keys
    }

    /// The column's flags, made (the defaults) when it has none: `state.entry(k).or_default()` that notes the new column.
    fn col_entry<'a>(state: &'a mut HashMap<(i32, i32), ColStates>, keys: &mut u64, k: (i32, i32)) -> &'a mut ColStates {
        match state.entry(k) {
            std::collections::hash_map::Entry::Occupied(o) => o.into_mut(),
            std::collections::hash_map::Entry::Vacant(v) => {
                *keys += 1;
                v.insert(ColStates::default())
            }
        }
    }

    /// The number of columns with flags (after a cull of every loaded column: the loaded ones plus those whose chunk is gone).
    pub fn flagged_columns(&self) -> usize {
        self.state.len()
    }

    /// The columns whose sections have flags here but whose chunk `loaded` says is not there (the render chunks of a chunk that was unloaded).
    #[cfg(test)]
    pub fn columns_without(&self, loaded: impl Fn(i32, i32) -> bool) -> Vec<(i32, i32)> {
        let mut out = Vec::new();
        self.extend_columns_without(loaded, &mut out);
        out
    }

    /// [`MeshQueue::columns_without`], appended to `out` (the frame's culling keeps one buffer).
    pub fn extend_columns_without(&self, loaded: impl Fn(i32, i32) -> bool, out: &mut Vec<(i32, i32)>) {
        out.extend(self.state.keys().filter(|&&(x, z)| !loaded(x, z)).copied());
    }

    /// `RenderChunk.setOrigin` for a slot that moved to this section: `reset()` (not visible, not compiled, layers empty), then
    /// `markDirty()` when the section's chunk is loaded (an unloaded one would compile to nothing; its chunk marks it when it arrives).
    pub fn recycle_section(&mut self, key: Key, loaded: bool) {
        if loaded || self.state.contains_key(&(key.0, key.2)) {
            let iy = self.iy(key.1);
            Self::col_entry(&mut self.state, &mut self.state_keys, (key.0, key.2))[iy] = State { visible: false, compiled: false, layers_empty: true };
            self.compile_gen += 1;
            self.sync_col(key.0, key.2);
        }
        if loaded {
            self.add(key);
        }
    }

    /// `RenderChunk.isEmpty` of a section (compiled, both layers empty): `cullChunks` never tests such a section again.
    pub fn section_is_empty(&self, key: Key) -> bool {
        self.state.get(&(key.0, key.2)).is_some_and(|c| self.in_span(key.1) && c[self.iy(key.1)].is_empty())
    }

    /// LOD-PT0718-A (L-a): whether every section of the column from the lowest one up to section row `top_sy` (a section index, `y >> 4`) has been compiled. The distant terrain's cover
    /// mask hides its fragments over a column once the exact renderer has a mesh there; a column whose ground spans two section rows (a shore at sea level, a river bank, a dune
    /// on the 64-block row boundary) has a mesh as soon as one of them is compiled, and the other's half of the ground was a hole (the LOD hidden, the real mesh not there yet).
    #[cfg(any(feature = "vulkan", test))]
    pub fn column_compiled_to(&self, x: i32, z: i32, top_sy: i32) -> bool {
        let Some(st) = self.state.get(&(x, z)) else { return false };
        let n = (top_sy - self.sy_min + 1).clamp(0, self.sy_count) as usize;
        st.iter().take(n).all(|s| s.compiled)
    }

    /// `MC_MESH_ORDER_LOG`: the bits (per section y) of a column: dirty, held by the gate, compiled, compiled with both layers empty.
    pub fn column_flags(&self, x: i32, z: i32) -> [u64; 4] {
        let dirty = self.col_index.get(&(x, z)).map_or(0, |&i| self.cols[i as usize].mask);
        let mut held = 0u64;
        if let Some(g) = self.gate.as_ref() {
            for y in 0..self.sy_count {
                if g.held.contains_key(&(x, y + self.sy_min, z)) {
                    held |= 1 << y;
                }
            }
        }
        let (mut comp, mut empty) = (0u64, 0u64);
        if let Some(st) = self.state.get(&(x, z)) {
            for (y, s) in st.iter().enumerate() {
                if s.compiled {
                    comp |= 1 << y;
                    if s.layers_empty {
                        empty |= 1 << y;
                    }
                }
            }
        }
        [dirty, held, comp, empty]
    }

    /// A section was compiled: `RenderChunk.compile` sets `compiled` and the layers' emptiness.
    pub fn compiled(&mut self, key: Key, layers_empty: bool) {
        let iy = self.iy(key.1);
        let st = &mut Self::col_entry(&mut self.state, &mut self.state_keys, (key.0, key.2))[iy];
        st.compiled = true;
        st.layers_empty = layers_empty;
        self.compile_gen += 1;
        self.stats.empty += layers_empty as u64;
        self.sync_col(key.0, key.2);
    }

    /// `RenderChunk.squaredDistanceToCenter(camera)`, in `float`.
    pub fn squared_distance(key: Key, cam: (f64, f64, f64)) -> f32 {
        let (cx, cy, cz) = (key.0 * 16 + 8, key.1 * 16 + 8, key.2 * 16 + 8);
        let a = (cam.0 - cx as f64) as f32;
        let b = (cam.1 - cy as f64) as f32;
        let c = (cam.2 - cz as f64) as f32;
        a * a + b * b + c * c
    }

    /// `DirtyChunkSorter.compare(a, b)`: positive when `a` is to be compiled before `b`.
    pub fn compare(&self, a: Key, b: Key, cam: (f64, f64, f64)) -> i32 {
        let (va, vb) = (self.is_visible(a), self.is_visible(b));
        if va && !vb {
            1
        } else if vb && !va {
            -1
        } else {
            let (da, db) = (Self::squared_distance(a, cam), Self::squared_distance(b, cam));
            if da < db {
                1
            } else if da > db {
                -1
            } else if self.chunk_id(a) < self.chunk_id(b) {
                1
            } else {
                -1
            }
        }
    }

    /// `WorldRenderer.compileChunks(camera, force)`: the sections to compile now, in the order they are compiled, and
    /// whether that is every dirty one. They leave the dirty list. (`force` takes the visible ones instead of the near ones.)
    ///
    /// The result is that of [`MeshQueue::take_next_scan`], the loop over every dirty section; this finds the same
    /// sections from the columns round the camera instead (PERF.md, round 7): the near sections (within 16 blocks) lie
    /// in at most 5 x 5 columns, and the best far one is searched ring by ring of columns round the camera's, stopping
    /// when no column of the next ring can hold a section as near as the best so far.
    pub fn take_next(&mut self, cam: (f64, f64, f64), force: bool) -> (Vec<Key>, bool) {
        #[cfg(test)]
        let scan_only = self.scan_only;
        #[cfg(not(test))]
        let scan_only = false;
        if force || scan_only || !Self::cam_usable(cam) {
            return self.take_next_scan(cam, force);
        }
        // the near ones, in the order of the list (what `Collections.sort` gets), sorted as vanilla does
        let mut near: Vec<(u64, Key)> = Vec::new();
        let (x0, x1) = Self::reach(cam.0);
        let (z0, z1) = Self::reach(cam.2);
        for x in x0..=x1 {
            for z in z0..=z1 {
                if let Some(&i) = self.col_index.get(&(x, z)) {
                    let c = &self.cols[i as usize];
                    let mut m = c.mask;
                    while m != 0 {
                        let sy = m.trailing_zeros() as usize;
                        m &= m - 1;
                        let key = (x, sy as i32 + self.sy_min, z);
                        if Self::squared_distance(key, cam) <= 256.0 {
                            near.push((c.seq[sy], key));
                        }
                    }
                }
            }
        }
        near.sort_unstable_by_key(|t| t.0);
        let far = self.far_pick(cam);
        let mut sorted: Vec<Key> = near.into_iter().map(|t| t.1).collect();
        // `Collections.sort` ascending, compiled from the end
        sorted.sort_by(|&a, &b| self.compare(a, b, cam).cmp(&0));
        sorted.reverse();
        let mut out = sorted;
        out.extend(far);
        for &k in &out {
            self.remove_picked(k, cam);
        }
        (out, self.dirty_count == 0)
    }

    /// Whether the column search's bounds hold for this camera (finite, and nowhere near the float range).
    fn cam_usable(cam: (f64, f64, f64)) -> bool {
        cam.0.abs() < 1.0e6 && cam.1.abs() < 1.0e6 && cam.2.abs() < 1.0e6
    }

    /// The columns whose centre is within 17 blocks of `p` along one axis, widened by one (a section within 16 blocks in
    /// `float` distance is at most 16.000002 away along each).
    fn reach(p: f64) -> (i32, i32) {
        (((p - 25.0) / 16.0).floor() as i32 - 1, ((p + 9.0) / 16.0).floor() as i32 + 1)
    }

    /// The smallest `squared_distance` of any section in a column `r >= 1` rings from the camera's column: the column's
    /// centre is at least `16 r - 8` blocks away along the axis of the ring, and the `float` operations are monotone.
    fn ring_bound(r: i32) -> f32 {
        let a = (16 * r - 8) as f32;
        a * a
    }

    /// The best far section (distance over 256) by `DirtyChunkSorter`: visible before invisible, then the nearer, then the
    /// lower id; among equals the one marked last (the scan's last replacement wins ties).
    fn far_pick(&self, cam: (f64, f64, f64)) -> Option<Key> {
        if self.dirty_count == 0 {
            return None;
        }
        let (cx, cz) = ((cam.0 / 16.0).floor() as i32, (cam.2 / 16.0).floor() as i32);
        // the visible ones, ring by ring: a visible one beats every invisible one, so the nearest visible is the pick
        let mut best: Option<Candidate> = None;
        for r in 0..=RING_LIMIT + 1 {
            if r >= 1 && best.as_ref().is_some_and(|b| Self::ring_bound(r) > b.d) {
                return best.map(|b| b.key);
            }
            if r > RING_LIMIT {
                break;
            }
            if r == 0 {
                self.consider((cx, cz), cam, true, &mut best);
            } else {
                for x in cx - r..=cx + r {
                    self.consider((x, cz - r), cam, true, &mut best);
                    self.consider((x, cz + r), cam, true, &mut best);
                }
                for z in cz - r + 1..cz + r {
                    self.consider((cx - r, z), cam, true, &mut best);
                    self.consider((cx + r, z), cam, true, &mut best);
                }
            }
        }
        // nothing decided near the camera: every column, visible or not
        let mut best: Option<Candidate> = None;
        for c in &self.cols {
            self.consider((c.x, c.z), cam, false, &mut best);
        }
        best.map(|b| b.key)
    }

    /// Offers the far sections of a column to `best` (`visible_only`: just the visible ones).
    fn consider(&self, col: (i32, i32), cam: (f64, f64, f64), visible_only: bool, best: &mut Option<Candidate>) {
        let Some(&i) = self.col_index.get(&col) else { return };
        let c = &self.cols[i as usize];
        let st = self.state.get(&col);
        let mut m = c.mask;
        while m != 0 {
            let sy = m.trailing_zeros() as usize;
            m &= m - 1;
            let key = (col.0, sy as i32 + self.sy_min, col.1);
            let d = Self::squared_distance(key, cam);
            if d <= 256.0 {
                continue;
            }
            let visible = st.is_none_or(|s| s[sy].visible);
            if visible_only && !visible {
                continue;
            }
            if best.as_ref().is_some_and(|b| b.visible == visible && d > b.d) {
                continue;
            }
            let cand = Candidate { visible, d, id: self.chunk_id(key), seq: c.seq[sy], key };
            if best.as_ref().is_none_or(|b| cand.beats(b)) {
                *best = Some(cand);
            }
        }
    }

    /// `take_next` as a loop over every dirty section in the list's order (the form this was ported in): the reference
    /// for the column search, and the path for `force` and for cameras the search's bounds do not cover.
    pub fn take_next_scan(&mut self, cam: (f64, f64, f64), force: bool) -> (Vec<Key>, bool) {
        let list = self.sections_in_order();
        let total = list.len();
        // the best far one so far with what `compare` reads of it (visible, distance, id), computed once per section
        let mut far: Option<(Key, bool, f32, i32)> = None;
        let mut near: Vec<Key> = Vec::new();
        for &key in &list {
            if !force {
                let d = Self::squared_distance(key, cam);
                if d > 256.0 {
                    // the two-slot insertion only ever fills the last slot, with the best of the far ones:
                    // `compare(best, key) <= 0` (the key goes first, or ties) replaces the best
                    let v = self.is_visible(key);
                    let replace = match far {
                        None => true,
                        Some((_, bv, bd, bid)) => {
                            if bv != v {
                                v
                            } else {
                                // the best goes first when nearer, or as near with the lower id
                                #[allow(clippy::neg_cmp_op_on_partial_ord)]
                                let r = !(bd < d) && (bd > d || bid >= self.chunk_id(key));
                                r
                            }
                        }
                    };
                    if replace {
                        far = Some((key, v, d, self.chunk_id(key)));
                    }
                    continue;
                }
            } else if !self.is_visible(key) {
                continue;
            }
            near.push(key);
        }
        let far = far.map(|f| f.0);
        // `Collections.sort` ascending, compiled from the end
        let mut sorted = near;
        sorted.sort_by(|&a, &b| self.compare(a, b, cam).cmp(&0));
        sorted.reverse();
        let near_count = sorted.len();
        let mut out = sorted;
        let mut far_count = 0;
        if let Some(f) = far {
            out.push(f);
            far_count = 1;
        }
        for &k in &out {
            self.remove_picked(k, cam);
        }
        (out, total == near_count + far_count)
    }
}

/// A far section in the search for the best one.
struct Candidate {
    visible: bool,
    d: f32,
    id: i32,
    seq: u64,
    key: Key,
}

impl Candidate {
    /// Goes before `o` in `DirtyChunkSorter`'s order, or ties with it and was marked later.
    fn beats(&self, o: &Candidate) -> bool {
        if self.visible != o.visible {
            self.visible
        } else if self.d != o.d {
            self.d < o.d
        } else if self.id != o.id {
            self.id < o.id
        } else {
            self.seq > o.seq
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_core::pos_hash::PosSet as HashSet;

    fn q() -> MeshQueue {
        // view distance 1: 64 << 2 = 256 blocks, 17 chunks
        MeshQueue::new(17)
    }

    fn sorted(mut v: Vec<Key>) -> Vec<Key> {
        v.sort();
        v
    }

    /// PERF-GEN-2: the dense mirror answers exactly as the map does (`is_visible` asserts it in debug builds too), over columns that share a slot
    /// of the table (a window of 4 holds columns 0..12 here), writes of every kind and pruned columns; and `cull_classified` with its "nothing to
    /// change" skips leaves the flags `cull` leaves, frame after frame.
    #[test]
    fn the_visible_mirror_and_the_skips_follow_the_map() {
        let mut state = 0x2545_F491_4F6C_DD1Du64;
        let mut rnd = move |n: u32| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 33) as u32 % n
        };
        let (mut a, mut b, mut c) = (MeshQueue::new(4), MeshQueue::new(4), MeshQueue::new(4));
        a.set_pending_cull(true);
        b.set_pending_cull(true);
        c.set_pending_cull(true);
        let cols: Vec<(i32, i32)> = (0..12).flat_map(|x| (-3..9).map(move |z| (x, z))).collect();
        let mut known: std::collections::HashMap<(i32, i32), Option<u64>> = std::collections::HashMap::new();
        let mut known_epoch = u64::MAX;
        for frame in 0..300 {
            // the "frustum": a moving half plane over x, with a straddling band, as a class per group
            let edge = (frame % 40) as i32 - 10;
            let class = |x: i32, _z: i32, _y0: i32, _y1: i32| {
                if x + 1 < edge {
                    Class::Outside
                } else if x > edge + 1 {
                    Class::Inside
                } else {
                    Class::Straddle
                }
            };
            let vis_of = |k: Key| k.0 >= edge && !(k.0 == edge + 1 && k.1 % 2 == 1);
            a.cull(cols.iter().flat_map(|&(x, z)| (0..16).map(move |y| (x, y, z))), vis_of);
            b.cull_classified(cols.iter().copied(), class, vis_of);
            // (PERF-GEN-2: a cull in two parts is the same cull)
            let (first, second) = cols.split_at(frame % cols.len());
            c.cull_classified_part(second.iter().copied(), class, vis_of);
            c.cull_classified_part(first.iter().copied(), class, vis_of);
            c.end_cull();
            // writes of every kind, the same to both
            for _ in 0..4 {
                let key = (rnd(12) as i32, rnd(16) as i32, rnd(12) as i32 - 3);
                match rnd(4) {
                    0 => {
                        let empty = rnd(2) == 0;
                        a.compiled(key, empty);
                        b.compiled(key, empty);
                        c.compiled(key, empty);
                    }
                    1 => {
                        let loaded = rnd(2) == 0;
                        a.recycle_section(key, loaded);
                        b.recycle_section(key, loaded);
                        c.recycle_section(key, loaded);
                    }
                    2 if rnd(8) == 0 => {
                        let gone = rnd(12) as i32;
                        a.prune_columns(|x, _| x == gone);
                        b.prune_columns(|x, _| x == gone);
                        c.prune_columns(|x, _| x == gone);
                    }
                    _ => {}
                }
            }
            // (PERF-GEN-3: the column masks agree with the per-section answers, and a read changes nothing)
            let epoch = b.visible_epoch();
            for &(x, z) in &cols {
                for (y0, n) in [(0, 16), (3, 9), (-2, 20)] {
                    if let Some(m) = b.visible_mask(x, z, y0, n) {
                        for i in 0..n {
                            assert_eq!(m >> i & 1 != 0, b.is_visible((x, y0 + i, z)), "mask, frame {frame} section {:?}", (x, y0 + i, z));
                        }
                    }
                }
            }
            assert_eq!(epoch, b.visible_epoch());
            assert!(b.visible_mask(0, 0, 0, 65).is_none());
            // the change log names every column whose mask changed since it was cleared (the renderer's bitmap follows it)
            let (since, log) = b.visible_log();
            let log: Option<Vec<(i32, i32)>> = log.map(|l| l.to_vec());
            match log {
                Some(changed) if since == known_epoch => {
                    for (x, z) in changed {
                        known.insert((x, z), b.visible_mask(x, z, 0, 16));
                    }
                }
                _ => {
                    known.clear();
                    for &(x, z) in &cols {
                        known.insert((x, z), b.visible_mask(x, z, 0, 16));
                    }
                }
            }
            b.clear_visible_log();
            known_epoch = b.visible_epoch();
            for &(x, z) in &cols {
                assert_eq!(known[&(x, z)], b.visible_mask(x, z, 0, 16), "log, frame {frame} column {:?}", (x, z));
            }
            for &(x, z) in &cols {
                for y in 0..16 {
                    assert_eq!(a.is_visible((x, y, z)), b.is_visible((x, y, z)), "frame {frame} section {:?}", (x, y, z));
                    assert_eq!(a.section_is_empty((x, y, z)), b.section_is_empty((x, y, z)));
                    assert_eq!(c.is_visible((x, y, z)), b.is_visible((x, y, z)), "two parts, frame {frame} section {:?}", (x, y, z));
                }
            }
        }
        // RD80-1: the log of a big window keeps thousands of changed columns (a quarter of its columns), a small one overflows at 1024
        for (count, kept) in [(161, true), (33, false)] {
            let mut big = MeshQueue::new(count);
            big.set_pending_cull(true);
            let cols: Vec<(i32, i32)> = (0..2000).map(|i| (i % 50, i / 50)).collect();
            big.cull(cols.iter().map(|&(x, z)| (x, 3, z)), |_| false);
            big.clear_visible_log();
            big.cull(cols.iter().map(|&(x, z)| (x, 3, z)), |_| true);
            assert_eq!(big.visible_log().1.is_some(), kept, "window {count}");
        }
        // PERF-GEN-3: the epoch moves with a flag that changes, not with a store of the same flags
        let mut e = MeshQueue::new(4);
        e.set_pending_cull(true);
        e.cull(std::iter::once((1, 3, 1)), |_| false);
        let settled = e.visible_epoch();
        e.cull(std::iter::once((1, 3, 1)), |_| false);
        assert_eq!(e.visible_epoch(), settled);
        e.cull(std::iter::once((1, 3, 1)), |_| true);
        assert_ne!(e.visible_epoch(), settled);
        // a column outside the table's reach of the window and one that left: answered by the map
        let mut m = MeshQueue::new(2);
        m.set_pending_cull(true);
        m.compiled((1, 3, 1), false);
        m.cull(std::iter::once((5, 3, 5)), |_| false);
        assert!(!m.is_visible((5, 3, 5)) && m.is_visible((1, 3, 1)) && m.is_visible((9, 3, 9)));
        m.prune_columns(|x, _| x == 5);
        assert!(m.is_visible((5, 3, 5)));
    }

    /// LOD-PT0718-A (L-a): a column is compiled up to a row only when every section of it up to that row is.
    #[test]
    fn a_column_is_compiled_to_a_row_only_when_every_section_up_to_it_is() {
        let mut m = q();
        assert!(!m.column_compiled_to(3, 5, 4), "a column nothing was compiled in");
        m.compiled((3, 3, 5), false);
        let lo = m.sy_min;
        assert!(!m.column_compiled_to(3, 5, 4), "rows {lo}..=2 and 4 are not");
        for y in lo..=4 {
            m.compiled((3, y, 5), y == 4);
        }
        assert!(m.column_compiled_to(3, 5, 4), "all of them, an empty section too");
        assert!(!m.column_compiled_to(3, 5, 5), "row 5 is not");
        assert!(m.column_compiled_to(3, 5, lo - 3), "nothing is asked below the lowest row");
        assert!(!m.column_compiled_to(4, 5, 4), "another column");
    }

    /// LOD-SEAM-HOLD: the compile generation moves whenever `column_compiled_to` may answer differently (a section compiled, recycled, a column dropped), not when nothing changed.
    #[test]
    fn the_compile_generation_moves_with_every_change_of_what_is_compiled() {
        let mut m = q();
        let g0 = m.compile_generation();
        assert_eq!(m.compile_generation(), g0, "reading it changes nothing");
        m.compiled((3, 3, 5), false);
        let g1 = m.compile_generation();
        assert_ne!(g1, g0);
        m.recycle_section((3, 3, 5), true);
        let g2 = m.compile_generation();
        assert_ne!(g2, g1, "a recycled slot is not compiled any more");
        m.compiled((3, 3, 5), true);
        let g3 = m.compile_generation();
        m.prune_columns(|x, _| x == 99);
        assert_ne!(m.compile_generation(), g3, "a column dropped");
        let g4 = m.compile_generation();
        m.reload(2);
        assert_ne!(m.compile_generation(), g4, "the window made again");
    }

    #[test]
    fn a_recycled_slot_starts_over_like_set_origin() {
        let mut m = q();
        let key = (3, 4, 5);
        m.compiled(key, false);
        m.cull(std::iter::once(key), |_| true);
        assert!(m.is_visible(key) && !m.section_is_empty(key));
        // the chunk is loaded: reset() (not visible) and markDirty()
        m.recycle_section(key, true);
        assert!(!m.is_visible(key), "reset() clears the flag until the next cull");
        assert_eq!(m.keys(), vec![key]);
        assert_eq!(m.column_flags(3, 5)[2], 0, "not compiled");
        // not loaded and never seen: nothing is made for it
        m.recycle_section((9, 1, 9), false);
        assert!(m.columns_without(|_, _| false).iter().all(|&c| c == (3, 5)));
        assert_eq!(m.len(), 1);
        // not loaded but flagged: the flags start over, no mark
        m.compiled((4, 2, 4), true);
        assert!(m.section_is_empty((4, 2, 4)));
        m.recycle_section((4, 2, 4), false);
        assert!(!m.section_is_empty((4, 2, 4)));
        assert_eq!(m.len(), 1);
    }

    #[test]
    fn the_columns_of_gone_chunks_keep_their_flags_for_the_cull() {
        let mut m = q();
        m.compiled((1, 0, 1), false);
        m.compiled((2, 0, 2), false);
        let gone = m.columns_without(|x, _| x == 1);
        assert_eq!(gone, vec![(2, 2)]);
        // such a column is culled with the rest: its flag follows the frustum
        for _ in 0..16 {
            m.cull(gone.iter().map(|&(x, z)| (x, 0, z)), |_| false);
        }
        assert!(!m.is_visible((2, 0, 2)));
    }

    #[test]
    fn a_block_marks_the_whole_3x3x3_box() {
        let mut m = q();
        // inside a section: only that section
        m.notify_position(40, 70, 40);
        assert_eq!(sorted(m.keys()), vec![(2, 4, 2)]);
        // on a corner (local 0, 0, 0): the eight sections touching it, diagonals included
        let mut m = q();
        m.notify_position(32, 64, 32);
        assert_eq!(m.len(), 8);
        for dx in [1, 2] {
            for dy in [3, 4] {
                for dz in [1, 2] {
                    assert!(m.is_dirty((dx, dy, dz)));
                }
            }
        }
        // on the far corner (local 15): the eight on the other side
        let mut m = q();
        m.notify_position(47, 79, 47);
        assert_eq!(m.len(), 8);
        assert!(m.is_dirty((3, 5, 3)) && m.is_dirty((2, 4, 2)) && m.is_dirty((3, 4, 2)) && m.is_dirty((2, 5, 3)));
        // negative coordinates floor
        let mut m = q();
        m.notify_position(-1, 72, -1);
        assert!(m.is_dirty((-1, 4, -1)) && m.is_dirty((0, 4, 0)) && m.is_dirty((-1, 4, 0)) && m.is_dirty((0, 4, -1)));
        assert_eq!(m.len(), 4);
    }

    #[test]
    fn the_y_index_wraps_like_vanillas_modulo() {
        let mut m = q();
        // y = 0 reaches y = -1: floor division gives section -1, which `% 16` maps to the top section
        m.notify_position(8, 0, 8);
        assert_eq!(sorted(m.keys()), vec![(0, 0, 0), (0, 15, 0)]);
        let mut m = q();
        m.notify_position(8, 255, 8);
        assert_eq!(sorted(m.keys()), vec![(0, 0, 0), (0, 15, 0)]);
    }

    /// WG-D6: a column of a world with bands has sections -8..32; a mark names the section the box really touches (no wrap) and a box outside the
    /// world marks nothing.
    #[test]
    fn a_tall_column_marks_the_sections_the_box_touches_and_none_outside_the_world() {
        let mut m = q();
        m.set_span(-8, 40);
        assert_eq!(m.span(), (-8, 40));
        // y = 0 reaches y = -1: the deep band's top section, not the top of the core band
        m.notify_position(8, 0, 8);
        assert_eq!(sorted(m.keys()), vec![(0, -1, 0), (0, 0, 0)]);
        let mut m = q();
        m.set_span(-8, 40);
        m.notify_position(8, 255, 8);
        assert_eq!(sorted(m.keys()), vec![(0, 15, 0), (0, 16, 0)]);
        // the very bottom and top of the world: the box is cut at the bounds
        let mut m = q();
        m.set_span(-8, 40);
        m.notify_position(8, -128, 8);
        m.notify_position(8, 511, 8);
        assert_eq!(sorted(m.keys()), vec![(0, -8, 0), (0, 31, 0)]);
        let mut m = q();
        m.set_span(-8, 40);
        m.notify_position(8, -300, 8);
        m.notify_position(8, 700, 8);
        assert!(m.is_empty());
        // the sections of every position are distinct and in order
        let mut ids: Vec<i32> = (-8..32).map(|sy| m.chunk_id((5, sy, 9))).collect();
        let n = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), n);
        assert_eq!(m.chunk_id((5, -8, 9)) + 17, m.chunk_id((5, -7, 9)));
        assert!(m.chunk_id((5, -8, 9)) < m.chunk_id((5, 31, 9)));
    }

    /// WG-D6 / DEEP-SLOW-CHUNKS: the band notice marks the sections that came or went, with the sections next to them, and nothing else.
    #[test]
    fn the_band_notice_marks_the_sections_that_came_and_their_neighbours_only() {
        let bit = |sy: i32| 1u64 << (sy + 8);
        let mut m = q();
        m.set_span(-8, 40);
        // one deep section (-5): its 3 x 3 x 3 neighbourhood
        m.notify_band_sections(2, -3, bit(-5));
        let keys = sorted(m.keys());
        assert_eq!(keys.len(), 27);
        assert!(keys.iter().all(|k| (-6..=-4).contains(&k.1) && (1..=3).contains(&k.0) && (-4..=-2).contains(&k.2)));
        // the top deep section: the core section over it is a neighbour
        let mut m = q();
        m.set_span(-8, 40);
        m.notify_band_sections(0, 0, bit(-1));
        assert!(m.is_dirty((0, 0, 0)) && m.is_dirty((0, -1, 0)) && m.is_dirty((0, -2, 0)) && !m.is_dirty((0, 1, 0)) && !m.is_dirty((0, -3, 0)));
        // a run of sections (-3..=-1) and a high one (20): two regions
        let mut m = q();
        m.set_span(-8, 40);
        m.notify_band_sections(0, 0, bit(-3) | bit(-2) | bit(-1) | bit(20));
        assert_eq!(m.len(), 9 * 5 + 9 * 3);
        // nothing came: nothing marked; a world without bands has none
        let mut m = q();
        m.set_span(-8, 40);
        m.notify_band_sections(0, 0, 0);
        assert!(m.is_empty());
        let mut m = q();
        m.notify_band_sections(2, -3, bit(-5) | bit(20));
        assert!(m.is_empty());
        // a new chunk marks the whole tall column
        let mut m = q();
        m.set_span(-8, 40);
        m.notify_chunk(0, 0);
        assert_eq!(m.len(), 9 * 40);
    }

    /// WG-D6: the compile order, the dirty picks and the flags work over the tall column (negative section indexes included).
    #[test]
    fn a_tall_column_is_picked_nearest_first_and_its_flags_are_kept() {
        let mut m = q();
        m.set_span(-8, 40);
        for sy in -8..32 {
            m.mark_section((0, sy, 0));
        }
        assert_eq!(m.len(), 40);
        // the camera in the deep band: the sections within 16 blocks go first, nearest first
        let cam = (8.0, -100.0, 8.0);
        let (take, done) = m.take_next(cam, false);
        let (scan, _) = {
            let mut m2 = q();
            m2.set_span(-8, 40);
            for sy in -8..32 {
                m2.mark_section((0, sy, 0));
            }
            m2.take_next_scan(cam, false)
        };
        assert_eq!(take, scan, "the column search and the scan agree");
        assert!(!done);
        assert_eq!(take[0], (0, -7, 0), "the section the camera is in is compiled first");
        // flags
        m.compiled((0, -3, 0), true);
        assert!(m.section_is_empty((0, -3, 0)) && !m.section_is_empty((0, -4, 0)));
        assert_eq!(m.column_flags(0, 0)[2] >> 5 & 1, 1, "bit 5 of the compiled mask is section -3 (counted from -8)");
        for _ in 0..16 {
            m.cull(std::iter::once((0, 25, 0)), |_| false);
        }
        assert!(!m.is_visible((0, 25, 0)));
        // a section outside the world is "visible" to nobody asking and never panics
        assert!(m.is_visible((0, 99, 0)));
    }

    #[test]
    fn a_dirty_section_is_not_added_twice() {
        let mut m = q();
        m.notify_position(8, 70, 8);
        m.notify_position(9, 70, 9);
        assert_eq!(m.len(), 1);
    }

    /// A ring with N 4 round the origin whose columns at x >= 8 are ready.
    fn ring_with_far_ready() -> std::sync::Arc<crate::lod_ring::Ring> {
        let mut r = crate::lod_ring::Ring::new(4, (0, 0), (-12, 12, -12, 12));
        for cz in -12..=12 {
            for cx in 8..=12 {
                r.set_ready(cx, cz);
            }
        }
        std::sync::Arc::new(r)
    }

    #[test]
    fn the_ring_holds_the_marks_of_ready_columns_past_n_plus_2_and_lets_them_go_when_it_changes() {
        let mut m = q();
        m.set_ring(Some(ring_with_far_ready()));
        // column 9 is past N + 2 = 6 and ready: held; column 6 is inside the margin: marked; column 10, z side, ready: held; column 7 not ready: marked
        m.mark_section((9, 4, 0));
        m.mark_section((6, 4, 0));
        m.mark_section((10, 4, 3));
        m.mark_section((7, 4, 0));
        assert!(!m.is_dirty((9, 4, 0)) && !m.is_dirty((10, 4, 3)), "no real mesh is queued for what the distant terrain draws");
        assert!(m.is_dirty((6, 4, 0)) && m.is_dirty((7, 4, 0)));
        assert_eq!(m.ringed_len(), 2);
        // a second mark of a held section does not count twice
        m.mark_section((9, 4, 0));
        assert_eq!(m.ringed_len(), 2);
        // the same ring again changes nothing; ring off: everything held is marked now
        m.set_ring(None);
        assert!(m.is_dirty((9, 4, 0)) && m.is_dirty((10, 4, 3)));
        assert_eq!(m.ringed_len(), 0);
    }

    #[test]
    fn a_column_the_ring_stops_holding_is_marked_and_the_ones_still_held_stay() {
        let mut m = q();
        m.set_ring(Some(ring_with_far_ready()));
        m.mark_section((9, 4, 0));
        m.mark_section((12, 4, 0));
        // the player walks 4 chunks east: column 9 is now inside N + 2, column 12 is still past it (and ready)
        let mut r = crate::lod_ring::Ring::new(4, (4, 0), (-8, 16, -12, 12));
        for cx in 8..=12 {
            r.set_ready(cx, 0);
        }
        m.set_ring(Some(std::sync::Arc::new(r)));
        assert!(m.is_dirty((9, 4, 0)), "within reach again: meshed in the normal order");
        assert!(!m.is_dirty((12, 4, 0)));
        assert_eq!(m.ringed_len(), 1);
        // a column that stops being ready is released at once (no hole)
        let r2 = crate::lod_ring::Ring::new(4, (4, 0), (-8, 16, -12, 12));
        m.set_ring(Some(std::sync::Arc::new(r2)));
        assert!(m.is_dirty((12, 4, 0)));
        assert_eq!(m.ringed_len(), 0);
    }

    #[test]
    fn freed_sections_are_marked_again_when_the_ring_lets_go_and_a_gone_column_forgets_them() {
        let mut m = q();
        m.set_ring(Some(ring_with_far_ready()));
        m.ring_freed(&[(9, 3, 0), (9, 4, 0), (11, 4, 5)]);
        assert_eq!(m.ringed_len(), 3);
        // the column unloads: its held sections go (no mesh to remake for a chunk that is not there)
        m.prune_columns(|x, z| (x, z) == (11, 5));
        assert_eq!(m.ringed_len(), 2);
        m.set_ring(None);
        assert!(m.is_dirty((9, 3, 0)) && m.is_dirty((9, 4, 0)) && !m.is_dirty((11, 4, 5)));
    }

    #[test]
    fn without_a_ring_nothing_is_held() {
        let mut m = q();
        m.mark_section((9, 4, 0));
        assert!(m.is_dirty((9, 4, 0)));
        assert_eq!(m.ringed_len(), 0);
        m.set_ring(None);
        assert_eq!(m.ringed_len(), 0);
    }

    #[test]
    fn a_new_chunk_marks_all_eight_neighbour_columns() {
        let mut m = q();
        m.notify_chunk(3, -2);
        // 3 x 3 columns x 16 sections (the y range wraps onto all of them)
        assert_eq!(m.len(), 9 * 16);
        for dx in -1..=1 {
            for dz in -1..=1 {
                for sy in 0..16 {
                    assert!(m.is_dirty((3 + dx, sy, -2 + dz)), "{dx} {dz} {sy}");
                }
            }
        }
    }

    #[test]
    fn pruned_columns_leave_the_dirty_list_and_forget_their_flags() {
        // slice M1: a teleport left the old columns' marks (and compiled flags) in the queue for ever
        let mut m = q();
        for sy in 0..16 {
            m.mark_section((100, sy, 100));
            m.mark_section((0, sy, 0));
        }
        m.compiled((100, 3, 100), false);
        m.compiled((0, 3, 0), false);
        assert_eq!(m.mem_counts()[..3], [2, 2, 2]);
        m.prune_columns(|x, z| x >= 100 && z >= 100);
        assert_eq!(m.len(), 16, "only the column at the origin is still dirty");
        assert_eq!(m.mem_counts()[..3], [1, 1, 1], "the column, its index entry and its flags are gone");
        assert!(m.is_dirty((0, 5, 0)) && !m.is_dirty((100, 5, 100)));
        assert!(m.state.contains_key(&(0, 0)) && !m.state.contains_key(&(100, 100)), "the flags of the kept column stay, the pruned one's go");
        // what is left still comes out in the order it was marked in
        let (order, _) = m.take_next((8.0, 8.0, 8.0), false);
        assert_eq!(order.first(), Some(&(0, 0, 0)));
        // a pruned column that is marked again is a new one
        m.mark_section((100, 2, 100));
        assert!(m.is_dirty((100, 2, 100)));
        assert_eq!(m.mem_counts()[..3], [2, 2, 1]);
    }

    #[test]
    fn near_sections_all_go_first_then_the_single_nearest_far_one() {
        let mut m = q();
        let cam = (8.0, 72.0, 8.0);
        // the camera's section, a neighbour (16 away), and four far ones
        for k in [(0, 4, 0), (1, 4, 0), (5, 4, 0), (3, 4, 0), (2, 4, 0), (4, 4, 0)] {
            m.mark_section(k);
        }
        let (order, done) = m.take_next(cam, false);
        // (0,4,0) is 0 away, (1,4,0) 16 away (256: not greater than 256: near); (2,4,0) 32 away is the nearest far one
        assert_eq!(order, vec![(0, 4, 0), (1, 4, 0), (2, 4, 0)]);
        assert!(!done);
        assert_eq!(m.len(), 3);
        let (order, _) = m.take_next(cam, false);
        assert_eq!(order, vec![(3, 4, 0)]);
        let (order, _) = m.take_next(cam, false);
        assert_eq!(order, vec![(4, 4, 0)]);
        let (order, done) = m.take_next(cam, false);
        assert_eq!(order, vec![(5, 4, 0)]);
        assert!(done && m.is_empty());
    }

    #[test]
    fn the_list_order_does_not_matter() {
        let keys = [(5, 4, 0), (0, 4, 0), (3, 4, 1), (2, 4, 0), (-4, 6, 3), (1, 4, 0)];
        let cam = (8.0, 72.0, 8.0);
        let run = |ks: Vec<Key>| {
            let mut m = q();
            for k in ks {
                m.mark_section(k);
            }
            let mut all = Vec::new();
            loop {
                let (o, done) = m.take_next(cam, false);
                all.extend(o);
                if done {
                    break all;
                }
            }
        };
        let a = run(keys.to_vec());
        let mut r = keys.to_vec();
        r.reverse();
        assert_eq!(a, run(r));
        // nearest first among the far ones
        let far: Vec<Key> = a.iter().copied().filter(|&k| MeshQueue::squared_distance(k, cam) > 256.0).collect();
        let d: Vec<f32> = far.iter().map(|&k| MeshQueue::squared_distance(k, cam)).collect();
        assert!(d.windows(2).all(|w| w[0] <= w[1]), "{far:?} {d:?}");
    }

    /// The far pick with cached visibility / distance / id is the old loop over `compare` (random queues, ties
    /// included: many sections at the same distance, several visibilities).
    #[test]
    fn the_far_pick_is_the_compare_loop() {
        let rng = mc_jvm::JavaRandom::new(7);
        for round in 0..400 {
            let mut m = MeshQueue::new(1 + rng.next_int_bounded(25));
            let n = 1 + rng.next_int_bounded(60);
            let span = 1 + rng.next_int_bounded(12);
            let mut keys = Vec::new();
            for _ in 0..n {
                let k = (rng.next_int_bounded(2 * span) - span, rng.next_int_bounded(16), rng.next_int_bounded(2 * span) - span);
                keys.push(k);
                m.mark_section(k);
            }
            let hidden: HashSet<Key> = keys.iter().copied().filter(|_| rng.next_int_bounded(3) == 0).collect();
            for _ in 0..17 {
                m.cull(keys.clone().into_iter(), |k| !hidden.contains(&k));
            }
            // a camera on a section centre or a block corner (exact ties) or anywhere
            let cam = match round % 3 {
                0 => (8.0, 72.0, 8.0),
                1 => (rng.next_int_bounded(64) as f64, rng.next_int_bounded(256) as f64, rng.next_int_bounded(64) as f64),
                _ => (rng.next_double() * 100.0 - 50.0, rng.next_double() * 256.0, rng.next_double() * 100.0 - 50.0),
            };
            let mut old: Option<Key> = None;
            for key in m.keys() {
                if MeshQueue::squared_distance(key, cam) > 256.0 && old.is_none_or(|o| m.compare(o, key, cam) <= 0) {
                    old = Some(key);
                }
            }
            let (out, _) = m.take_next(cam, false);
            let far = out.last().copied().filter(|&k| MeshQueue::squared_distance(k, cam) > 256.0);
            assert_eq!(far, old, "round {round}");
        }
    }

    /// The column search takes what the scan over every dirty section takes (the same sections, in the same order, the same
    /// `done`), through random marks, culls and takes: queues of 1 to 40 window slots (ids alias), cameras on section
    /// centres (exact distance ties), anywhere, far away, out of the search's range and not finite.
    #[test]
    fn the_column_search_is_the_scan() {
        let rng = mc_jvm::JavaRandom::new(99);
        let mut picks = 0;
        for round in 0..300 {
            let count = 1 + rng.next_int_bounded(40);
            let (mut a, mut b) = (MeshQueue::new(count), MeshQueue::new(count));
            b.scan_only = true;
            let span = 1 + rng.next_int_bounded(30);
            let key = |rng: &mc_jvm::JavaRandom| (rng.next_int_bounded(2 * span) - span, rng.next_int_bounded(16), rng.next_int_bounded(2 * span) - span);
            for step in 0..80 {
                match rng.next_int_bounded(8) {
                    0..=2 => {
                        for _ in 0..1 + rng.next_int_bounded(40) {
                            let k = key(&rng);
                            a.mark_section(k);
                            b.mark_section(k);
                        }
                    }
                    3 => {
                        let (x, y, z) = (rng.next_int_bounded(16 * span), rng.next_int_bounded(256), rng.next_int_bounded(16 * span));
                        a.notify_position(x, y, z);
                        b.notify_position(x, y, z);
                    }
                    4 => {
                        let (x, z) = (rng.next_int_bounded(span), rng.next_int_bounded(span));
                        a.notify_chunk(x, z);
                        b.notify_chunk(x, z);
                    }
                    5 => {
                        let salt = rng.next_int_bounded(5);
                        let all = a.keys();
                        a.cull(all.clone().into_iter(), |k| (k.0 * 7 + k.1 * 3 + k.2 * 5 + salt) % 4 != 0);
                        b.cull(all.into_iter(), |k| (k.0 * 7 + k.1 * 3 + k.2 * 5 + salt) % 4 != 0);
                    }
                    _ => {
                        let cam = match rng.next_int_bounded(7) {
                            0 => (8.0 + 16.0 * rng.next_int_bounded(span) as f64, 8.0 + 16.0 * rng.next_int_bounded(16) as f64, 8.0 + 16.0 * rng.next_int_bounded(span) as f64),
                            1 => (rng.next_int_bounded(16 * span) as f64, rng.next_int_bounded(256) as f64, rng.next_int_bounded(16 * span) as f64),
                            2 => (rng.next_double() * 16.0 * span as f64 - 8.0 * span as f64, rng.next_double() * 300.0, rng.next_double() * 16.0 * span as f64 - 8.0 * span as f64),
                            3 => (5000.0 * (rng.next_double() - 0.5), 70.0, 5000.0 * (rng.next_double() - 0.5)),
                            4 => (2.0e6 * (rng.next_double() - 0.5), 70.0, 3.0),
                            5 => (f64::NAN, 70.0, 3.0),
                            _ => (-7.5, 1.0e9, 1.0),
                        };
                        let force = rng.next_int_bounded(9) == 0;
                        let (ra, rb) = (a.take_next(cam, force), b.take_next(cam, force));
                        assert_eq!(ra, rb, "round {round} step {step} cam {cam:?} force {force}");
                        picks += 1;
                    }
                }
                assert_eq!(a.keys(), b.keys(), "round {round} step {step}");
                assert_eq!(a.len(), b.len());
            }
        }
        assert!(picks > 5000);
    }

    /// A tie across rings: the bound of ring 3 equals the best distance found in ring 2, and the farther section has the
    /// lower id, so the search must go on while the bound only equals the best.
    #[test]
    fn a_tie_with_the_next_ring_is_not_cut_off() {
        let cam = (0.0, 72.0, 8.0);
        for scan in [true, false] {
            let mut m = MeshQueue::new(33);
            m.scan_only = scan;
            // (-2, 2, 0): 24 blocks in x, 32 in y; (-3, 4, 0): 40 in x, none in y; both 1600 away, the second has the lower id
            m.mark_section((-2, 2, 0));
            m.mark_section((-3, 4, 0));
            assert!(MeshQueue::squared_distance((-2, 2, 0), cam) == 1600.0 && MeshQueue::squared_distance((-3, 4, 0), cam) == 1600.0);
            assert!(m.chunk_id((-3, 4, 0)) < m.chunk_id((-2, 2, 0)));
            let (out, _) = m.take_next(cam, false);
            assert_eq!(out, vec![(-3, 4, 0)], "scan {scan}");
        }
    }

    /// `likely_next` lists the sections in `DirtyChunkSorter`'s order (the keys' (invisible, distance, id) agree with a sort
    /// of every section).
    #[test]
    fn the_guess_is_the_sorted_prefix() {
        let rng = mc_jvm::JavaRandom::new(5);
        let mut m = MeshQueue::new(33);
        for _ in 0..400 {
            m.mark_section((rng.next_int_bounded(20) - 10, rng.next_int_bounded(16), rng.next_int_bounded(20) - 10));
        }
        let all = m.keys();
        m.cull(all.clone().into_iter(), |k| (k.0 + k.1 * 2 + k.2) % 3 != 0);
        for cam in [(13.0, 80.0, -41.0), (0.0, 0.0, 0.0), (-160.0, 255.0, 100.0), (900.0, 70.0, 900.0), (8.0, 72.0, 8.0)] {
            let tuple = |k: Key| (!m.is_visible(k), MeshQueue::squared_distance(k, cam), m.chunk_id(k));
            let mut want: Vec<_> = all.iter().map(|&k| tuple(k)).collect();
            want.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
            for n in [1, 5, 40, 90, 400, 500] {
                let got: Vec<_> = m.likely_next(cam, n).into_iter().map(tuple).collect();
                assert_eq!(got, want[..n.min(want.len())], "n {n} cam {cam:?}");
            }
        }
    }

    /// Run with `--ignored --nocapture`: the cost of a pick in a queue the size of a chunk-load storm's.
    #[test]
    #[ignore]
    fn pick_cost() {
        for scan in [true, false] {
            let mut m = MeshQueue::new(33);
            m.scan_only = scan;
            for x in -11..=11 {
                for z in -11..=11 {
                    for y in 0..16 {
                        m.mark_section((x, y, z));
                    }
                }
            }
            let all = m.keys();
            m.cull(all.into_iter(), |k| (k.0 + k.1 + k.2) % 5 != 0);
            let cam = (3.0, 70.0, -5.0);
            let t = std::time::Instant::now();
            let n = 2000;
            let mut taken = 0;
            for i in 0..n {
                let (out, _) = m.take_next((cam.0 + (i % 7) as f64 * 0.01, cam.1, cam.2), false);
                taken += out.len();
                // the next ones marked, so the queue keeps its size
                for k in out {
                    m.mark_section(k);
                }
            }
            let dt = t.elapsed();
            let tl = std::time::Instant::now();
            for _ in 0..200 {
                std::hint::black_box(m.likely_next(cam, 40));
            }
            println!("scan {scan}: take_next {:.1} us ({taken} taken), likely_next {:.1} us, {} dirty", dt.as_secs_f64() * 1e6 / n as f64, tl.elapsed().as_secs_f64() * 1e6 / 200.0, m.len());
        }
    }

    #[test]
    fn a_visible_far_section_beats_a_nearer_invisible_one() {
        let mut m = q();
        let cam = (8.0, 72.0, 8.0);
        m.mark_section((2, 4, 0));
        m.mark_section((6, 4, 0));
        // cull: only the far one is in view
        m.cull([(2, 4, 0), (6, 4, 0)].into_iter(), |k| k == (6, 4, 0));
        // (the first cull step tests only the slots whose index + step is a multiple of 16 while they are visible: force it)
        for _ in 0..16 {
            m.cull([(2, 4, 0), (6, 4, 0)].into_iter(), |k| k == (6, 4, 0));
        }
        assert!(!m.is_visible((2, 4, 0)) && m.is_visible((6, 4, 0)));
        let (order, _) = m.take_next(cam, false);
        assert_eq!(order, vec![(6, 4, 0)]);
    }

    #[test]
    fn ties_go_to_the_lower_id() {
        let m = q();
        let cam = (8.0, 72.0, 8.0);
        // (3,4,0) and (-3,4,0) are equally far; ids (x * 16 + y) * 17 + z with x mod 17 = 3 and 14
        assert!(m.compare((3, 4, 0), (-3, 4, 0), cam) > 0);
        assert!(m.compare((-3, 4, 0), (3, 4, 0), cam) < 0);
    }

    #[test]
    fn culling_follows_the_16_frame_stagger_and_skips_empty_sections() {
        let mut m = q();
        let k = (0, 0, 0); // slot index 0
        m.compiled(k, true);
        // an empty compiled section is never re-tested
        let mut tested = 0;
        for _ in 0..40 {
            m.cull([k].into_iter(), |_| {
                tested += 1;
                false
            });
        }
        assert_eq!(tested, 0);
        assert!(m.is_visible(k));
        // a section with something: visible ones are tested when (slot + step) % 16 == 0, an invisible one every frame
        let k = (0, 0, 0);
        let mut m = q();
        m.compiled(k, false);
        let mut hits = Vec::new();
        for step in 0..32 {
            m.cull([k].into_iter(), |_| {
                hits.push(step);
                true
            });
        }
        assert_eq!(hits, vec![0, 16]);
        // now it turns invisible and is tested each frame until it is visible again
        let mut m = q();
        m.compiled(k, false);
        m.cull([k].into_iter(), |_| false);
        assert!(!m.is_visible(k));
        let mut n = 0;
        for _ in 0..5 {
            m.cull([k].into_iter(), |_| {
                n += 1;
                false
            });
        }
        assert_eq!(n, 5);
    }

    #[test]
    fn force_takes_only_the_visible_dirty_sections() {
        let mut m = q();
        let cam = (8.0, 72.0, 8.0);
        for k in [(0, 4, 0), (7, 4, 0), (9, 4, 0)] {
            m.mark_section(k);
        }
        for _ in 0..17 {
            m.cull([(0, 4, 0), (7, 4, 0), (9, 4, 0)].into_iter(), |k| k != (7, 4, 0));
        }
        let (order, done) = m.take_next(cam, true);
        assert_eq!(order, vec![(0, 4, 0), (9, 4, 0)]);
        assert!(!done);
        assert_eq!(m.len(), 1);
    }

    #[test]
    fn the_bounds_are_the_section_grown_by_six() {
        let (lo, hi) = bounds((1, 2, -1));
        assert_eq!(lo, [10.0, 26.0, -22.0]);
        assert_eq!(hi, [38.0, 54.0, 6.0]);
    }

    // ---- the fill gate (`fill_gate.rs`)

    fn open() -> crate::fill_gate::Limits {
        crate::fill_gate::Limits { flow: false, g_vis: f64::INFINITY, g_all: f64::INFINITY, slack: 1.0 }
    }

    fn now() -> std::time::Instant {
        std::time::Instant::now()
    }

    /// With the gate fully open before each pick, the picks, the `done` flags and the dirty lists are those of a queue without
    /// the gate: a held section keeps the `seq` it was marked with, so it re-enters at its place in `dirtyChunks`. Random
    /// marks, culls (over the whole span, as the game does), takes that compile what they took, and re-marks.
    #[test]
    fn an_open_gate_is_no_gate() {
        let rng = mc_jvm::JavaRandom::new(7);
        let mut picks = 0;
        for round in 0..200 {
            let count = 1 + rng.next_int_bounded(40);
            let (mut a, mut b) = (MeshQueue::new(count), MeshQueue::new(count));
            a.set_gate(true);
            let span = 1 + rng.next_int_bounded(12);
            let universe: Vec<Key> = (-span..span).flat_map(|x| (0..16).flat_map(move |y| (-span..span).map(move |z| (x, y, z)))).collect();
            let key = |rng: &mc_jvm::JavaRandom| (rng.next_int_bounded(2 * span) - span, rng.next_int_bounded(16), rng.next_int_bounded(2 * span) - span);
            for step in 0..80 {
                match rng.next_int_bounded(7) {
                    0..=2 => {
                        for _ in 0..1 + rng.next_int_bounded(30) {
                            let k = key(&rng);
                            a.mark_section(k);
                            b.mark_section(k);
                        }
                    }
                    3 => {
                        let (x, z) = (rng.next_int_bounded(span), rng.next_int_bounded(span));
                        a.notify_chunk(x, z);
                        b.notify_chunk(x, z);
                    }
                    4 => {
                        let salt = rng.next_int_bounded(5);
                        a.cull(universe.clone().into_iter(), |k| (k.0 * 7 + k.1 * 3 + k.2 * 5 + salt) % 4 != 0);
                        b.cull(universe.clone().into_iter(), |k| (k.0 * 7 + k.1 * 3 + k.2 * 5 + salt) % 4 != 0);
                    }
                    _ => {
                        let cam = (rng.next_double() * 16.0 * span as f64 - 8.0 * span as f64, rng.next_double() * 300.0, rng.next_double() * 16.0 * span as f64 - 8.0 * span as f64);
                        a.release_held(now(), cam, &open(), crate::fill_gate::MAX_HOLD, &|_, _| true, &|_, _| false);
                        assert_eq!(a.held_len(), 0);
                        assert_eq!(a.keys(), b.keys(), "round {round} step {step}: dirty lists");
                        let (ra, rb) = (a.take_next(cam, false), b.take_next(cam, false));
                        assert_eq!(ra, rb, "round {round} step {step} cam {cam:?}");
                        for &k in &ra.0 {
                            let empty = (k.0 + k.1) % 3 == 0;
                            a.compiled(k, empty);
                            b.compiled(k, empty);
                        }
                        picks += 1;
                    }
                }
            }
        }
        assert!(picks > 2000);
    }

    /// A closed gate holds a never-compiled section farther than 16 blocks and nothing else: the near ones, the ones compiled
    /// before and the ones held for `MAX_HOLD` go on; `set_gate(false)` hands the rest back in the order of the marks.
    #[test]
    fn a_closed_gate_holds_the_far_new_sections() {
        let cam = (8.0, 72.0, 8.0);
        let closed = crate::fill_gate::Limits { flow: true, g_vis: 20.0, g_all: 20.0, slack: 1.0 };
        let mut m = q();
        m.set_gate(true);
        let (near, mid, far) = ((0, 4, 0), (1, 4, 0), (3, 4, 0));
        for k in [far, near, mid] {
            m.mark_section(k);
        }
        assert_eq!((m.len(), m.held_len()), (0, 3), "everything is new: held until released");
        assert!(m.gate_flow(now()) && m.gate_busy(now()));
        // the two within 16 blocks go whatever the limits say; 'far' (48 blocks away, the limit is 20) is held
        assert_eq!(m.release_held(now(), cam, &closed, crate::fill_gate::MAX_HOLD, &|_, _| true, &|_, _| false), 2);
        assert_eq!((m.len(), m.held_len()), (2, 1));
        assert_eq!(m.keys(), vec![near, mid], "the order of the marks");
        // held long enough: released
        let later = now() + crate::fill_gate::MAX_HOLD;
        assert_eq!(m.release_held(later, cam, &closed, crate::fill_gate::MAX_HOLD, &|_, _| true, &|_, _| false), 1);
        assert_eq!(m.held_len(), 0);
        // a section that was compiled is marked at once, gate or not
        let (out, _) = m.take_next(cam, false);
        for &k in &out {
            m.compiled(k, false);
        }
        m.mark_section(far);
        assert_eq!((m.len(), m.held_len()), (1, 0));
        // switching the gate off hands the held back, in the order of the marks
        let mut m = q();
        m.set_gate(true);
        for k in [(5, 1, 5), (-4, 2, 3), (9, 0, 0)] {
            m.mark_section(k);
        }
        m.set_gate(false);
        assert_eq!((m.len(), m.held_len()), (3, 0));
        assert_eq!(m.keys(), vec![(5, 1, 5), (-4, 2, 3), (9, 0, 0)]);
    }

    /// The server's order of sending a window of radius `v` round chunk (0, 0): `ChunkMap.trackNewLoadedChunks`' square spiral.
    fn spiral(v: i32) -> Vec<(i32, i32)> {
        let adjacent = [[1, 0], [0, 1], [-1, 0], [0, -1]];
        let (mut k, mut dx, mut dz) = (0usize, 0, 0);
        let mut out: Vec<(i32, i32)> = vec![(0, 0)];
        for ring in 1..=v * 2 {
            for _ in 0..2 {
                let d = adjacent[k % 4];
                k += 1;
                for _ in 0..ring {
                    dx += d[0];
                    dz += d[1];
                    out.push((dx, dz));
                }
            }
        }
        let d = adjacent[k % 4];
        for _ in 0..v * 2 {
            dx += d[0];
            dz += d[1];
            out.push((dx, dz));
        }
        out.retain(|&(x, z)| x.abs() <= v && z.abs() <= v);
        out
    }

    /// Spearman's rank correlation of two series.
    fn spearman(a: &[f64], b: &[f64]) -> f64 {
        let rank = |v: &[f64]| {
            let mut idx: Vec<usize> = (0..v.len()).collect();
            idx.sort_by(|&i, &j| v[i].total_cmp(&v[j]));
            let mut r = vec![0.0; v.len()];
            for (k, &i) in idx.iter().enumerate() {
                r[i] = k as f64;
            }
            r
        };
        let (ra, rb) = (rank(a), rank(b));
        let n = a.len() as f64;
        let (ma, mb) = (ra.iter().sum::<f64>() / n, rb.iter().sum::<f64>() / n);
        let num: f64 = ra.iter().zip(&rb).map(|(x, y)| (x - ma) * (y - mb)).sum();
        let (da, db) = (ra.iter().map(|x| (x - ma).powi(2)).sum::<f64>().sqrt(), rb.iter().map(|y| (y - mb).powi(2)).sum::<f64>().sqrt());
        num / (da * db)
    }

    /// A fill as the layer sees it: the chunks of a window of radius 10 arrive in the server's spiral, five a tick (50 ms), five
    /// frames a tick; each frame the gate releases what it may and every dirty section is compiled at once (the layer meshes
    /// faster than chunks arrive). Returns, per column, the index of the pick that first compiled one of its sections, and
    /// the squared distance of the column from the camera's.
    fn simulate_fill(gate: bool, known_window: bool, slack: f64, per_frame: usize) -> (Vec<f64>, Vec<f64>) {
        let (t, d, _) = simulate_fill_ring(gate, known_window, slack, per_frame, false, 5);
        (t, d)
    }

    /// [`simulate_fill`] with the ring rule on or off and `per_tick` chunks arriving a tick; also returns the totals
    /// `(compiles of loaded sections, frames until nothing is dirty or held, distinct sections compiled)`.
    fn simulate_fill_ring(gate: bool, known_window: bool, slack: f64, per_frame: usize, ring: bool, per_tick: usize) -> (Vec<f64>, Vec<f64>, (usize, usize, usize)) {
        use crate::fill_gate;
        let v = 10;
        let cam = (8.0, 80.0, 8.0);
        let order = spiral(v);
        let mut m = MeshQueue::new(2 * v + 3);
        m.set_gate(gate);
        if known_window {
            // (a teleport after the first fill: the radius the server sends is known)
            m.gate_confirm(v);
        }
        let t0 = now();
        m.fake_now = Some(t0);
        let mut loaded: HashSet<(i32, i32)> = HashSet::default();
        let mut first: HashMap<(i32, i32), usize> = HashMap::default();
        let mut picked = 0usize;
        let mut distinct: HashSet<Key> = HashSet::default();
        let mut next = 0;
        let (mut frames_used, mut most) = (0, 0);
        for frame in 0..2000 {
            frames_used = frame + 1;
            let t = t0 + std::time::Duration::from_millis(10 * frame as u64);
            m.fake_now = Some(t);
            if frame % 5 == 0 {
                for _ in 0..per_tick {
                    if next < order.len() {
                        let (x, z) = order[next];
                        next += 1;
                        loaded.insert((x, z));
                        m.notify_chunk(x, z);
                    }
                }
            }
            if gate && m.gate_busy(t) {
                let flow = m.gate_flow(t);
                let s = fill_gate::scan(cam, v + 3, m.gate_confirmed(), flow, |x, z| loaded.contains(&(x, z)), |_, _| true);
                if !flow && s.extent > 0 {
                    m.gate_confirm(s.extent);
                }
                let limits = fill_gate::Limits { slack, ..s.limits };
                let confirmed = m.gate_confirmed();
                let ready = |x: i32, z: i32| !ring || loaded.contains(&(x, z)) || (confirmed > 0 && x.abs().max(z.abs()) > confirmed);
                m.release_held(t, cam, &limits, fill_gate::MAX_HOLD, &ready, &|_, _| false);
            }
            let mut left = per_frame;
            let picked_before = picked;
            while !m.is_empty() && left > 0 {
                let (out, _) = m.take_next(cam, false);
                left = left.saturating_sub(out.len().max(1));
                for k in out {
                    // (a section of a column that is not there compiles to nothing, as vanilla's does)
                    if loaded.contains(&(k.0, k.2)) {
                        first.entry((k.0, k.2)).or_insert(picked);
                        picked += 1;
                        distinct.insert(k);
                    }
                    m.compiled(k, false);
                }
            }
            most = most.max(picked - picked_before);
            if next >= order.len() && m.is_empty() && m.held_len() == 0 {
                break;
            }
        }
        eprintln!("gate {gate}, {per_frame} a frame: {} frames, at most {} sections picked in a frame", frames_used, most);
        let cols: Vec<(i32, i32)> = order.clone();
        let t: Vec<f64> = cols.iter().map(|c| first[c] as f64).collect();
        let d: Vec<f64> = cols.iter().map(|&(x, z)| (x * x + z * z) as f64).collect();
        (t, d, (picked, frames_used, distinct.len()))
    }

    /// The ring rule: the sections of a fill are compiled once their neighbour columns are there, not again when each of the neighbours arrives
    /// (2.6 compiles a section without it), and the fill is not later than the arrivals plus the gate's own wait. The same window arriving at
    /// five and at twelve chunks a tick.
    #[test]
    fn a_section_waits_for_its_ring_and_is_compiled_about_once() {
        for per_tick in [5, 12] {
            let (_, _, (without, frames_without, distinct)) = simulate_fill_ring(true, false, crate::fill_gate::SLACK, usize::MAX, false, per_tick);
            let (_, _, (with, frames_with, distinct_with)) = simulate_fill_ring(true, false, crate::fill_gate::SLACK, usize::MAX, true, per_tick);
            eprintln!("{per_tick} chunks a tick: compiles {without} -> {with} ({distinct} sections), frames {frames_without} -> {frames_with}");
            assert_eq!(distinct, distinct_with, "the same sections are compiled in the end");
            assert!(with * 10 < without * 7, "the ring rule saves at least 30% of the compiles ({without} -> {with})");
            assert!(with < distinct * 14 / 10, "about once a section ({with} for {distinct})");
            assert!(frames_with <= frames_without + 60, "the fill is not much later ({frames_without} -> {frames_with} frames)");
        }
    }

    /// The point of the gate: with it, a fast mesher fills in nearest first (a disc) as vanilla's backlog does; without it the
    /// picture follows the square spiral of the arrivals. Measured as the rank correlation of the order the columns were
    /// first compiled in with their distance from the camera, with a mesher that keeps up with the arrivals (unlimited) and
    /// with vanilla's pace (a few sections a frame, a backlog).
    #[test]
    fn the_gate_turns_the_spiral_into_a_disc() {
        let (t0, d0) = simulate_fill(false, true, 1.0, usize::MAX);
        let (t1, d1) = simulate_fill(true, true, 1.0, usize::MAX);
        let (tv, dv) = simulate_fill(false, true, 1.0, 4);
        let (ts, ds) = simulate_fill(true, true, crate::fill_gate::SLACK, usize::MAX);
        let (off, on, vanilla) = (spearman(&t0, &d0), spearman(&t1, &d1), spearman(&tv, &dv));
        let slack = spearman(&ts, &ds);
        eprintln!("rank correlation of first compile with distance: no gate {off:.3}, gate {on:.3}, gate with the slack {slack:.3}, vanilla pace {vanilla:.3}");
        assert!(off < 0.95, "the ungated fill follows the spiral ({off})");
        assert!(on > 0.99, "the gate makes it radial ({on} against {off})");
        assert!(slack > 0.97 && slack > off + 0.03, "the slack keeps most of it ({slack})");
        assert!(vanilla > 0.99, "vanilla's backlog is radial ({vanilla})");
    }

    // ---- lean marking (mesh-waste)

    /// The culling flag of a section (cull retests a visible one only every 16th pass).
    fn set_vis(m: &mut MeshQueue, key: Key, on: bool) {
        for _ in 0..16 {
            m.cull(std::iter::once(key), |_| on);
        }
    }

    // ---- PT10-FOV-FIRST: sections in view are picked before the ones out of view, from the first frame after their column arrived

    /// A queue whose never-compiled sections are culled every frame (the game's setting with the performance layer).
    fn fov_q() -> MeshQueue {
        let mut m = q();
        m.set_pending_cull(true);
        m
    }

    /// Far sections of a fill (all farther than 16 blocks from `FOV_CAM`).
    const FOV_CAM: (f64, f64, f64) = (8.0, 72.0, 8.0);
    fn fov_keys() -> Vec<Key> {
        (3..11).flat_map(|x| [(x, 4, 4), (x, 4, -4)]).collect()
    }

    #[test]
    fn a_fresh_section_out_of_view_is_not_visible_by_default() {
        let keys = fov_keys();
        // in view: the +z side
        let seen = |k: Key| k.2 > 0;
        for pending in [false, true] {
            let mut m = q();
            m.set_pending_cull(pending);
            for &k in &keys {
                m.mark_section(k);
            }
            // one cull pass (a single frame after the column arrived)
            m.cull(keys.iter().copied(), seen);
            let wrong = keys.iter().filter(|&&k| !seen(k) && m.is_visible(k)).count();
            if pending {
                assert_eq!(wrong, 0, "every out-of-view section has its true flag after one pass");
            } else {
                // vanilla: only the slots on the 1/16 stagger are tested while their flag says visible
                assert!(wrong > 0, "vanilla's default (visible) lasts until the slot's turn");
            }
        }
    }

    #[test]
    fn with_a_section_in_view_pending_no_out_of_view_far_section_is_picked() {
        let mut m = fov_q();
        let keys = fov_keys();
        for &k in &keys {
            m.mark_section(k);
        }
        m.cull(keys.iter().copied(), |k| k.2 > 0);
        let in_view = keys.iter().filter(|k| k.2 > 0).count();
        let mut picked = Vec::new();
        // each call takes one far section (none is within 16 blocks): the first `in_view` calls are all in view
        for _ in 0..in_view {
            let (take, _) = m.take_next(FOV_CAM, false);
            assert_eq!(take.len(), 1);
            picked.push(take[0]);
        }
        assert!(picked.iter().all(|k| k.2 > 0), "{picked:?}");
        // the leftover goes to the ones out of view: they still load, after
        let mut rest = Vec::new();
        loop {
            let (take, done) = m.take_next(FOV_CAM, false);
            rest.extend(take);
            if done {
                break;
            }
        }
        assert_eq!(rest.len(), keys.len() - in_view);
        assert!(rest.iter().all(|k| k.2 < 0));
    }

    #[test]
    fn a_turn_mid_fill_re_sorts_the_waiting_sections_in_one_frame() {
        let keys = fov_keys();
        let mut m = fov_q();
        for &k in &keys {
            m.mark_section(k);
        }
        m.cull(keys.iter().copied(), |k| k.2 > 0);
        let (take, _) = m.take_next(FOV_CAM, false);
        assert!(take[0].2 > 0);
        // the camera turns round: the other half is in view now; the next pass flags them, no 16-frame wait
        m.cull(keys.iter().copied(), |k| k.2 < 0);
        for _ in 0..7 {
            let (take, _) = m.take_next(FOV_CAM, false);
            assert!(take[0].2 < 0, "{take:?} was in view before the turn, not now");
        }
        // vanilla's flags would lag (a section flagged visible is retested on its slot's turn only)
        let mut v = q();
        for &k in &keys {
            v.mark_section(k);
        }
        v.cull(keys.iter().copied(), |k| k.2 > 0);
        v.cull(keys.iter().copied(), |k| k.2 < 0);
        assert!(keys.iter().any(|&k| k.2 > 0 && v.is_visible(k)), "vanilla keeps stale flags");
    }

    #[test]
    fn the_classified_cull_sets_the_same_flags_for_waiting_sections() {
        let keys = fov_keys();
        let cols: Vec<(i32, i32)> = keys.iter().map(|k| (k.0, k.2)).collect();
        let mut a = fov_q();
        let mut b = fov_q();
        for &k in &keys {
            a.mark_section(k);
            b.mark_section(k);
        }
        for turn in [false, true, false] {
            let seen = move |k: Key| (k.2 > 0) != turn;
            a.cull(cols.iter().flat_map(|&(x, z)| (0..16).map(move |y| (x, y, z))), seen);
            // (a group is Inside or Outside by its column's side)
            b.cull_classified(cols.iter().copied(), |_, z, _, _| if (z > 0) != turn { Class::Inside } else { Class::Outside }, seen);
            for &k in &keys {
                assert_eq!(a.is_visible(k), b.is_visible(k), "{k:?} turn {turn}");
                assert_eq!(a.is_visible(k), seen(k));
            }
        }
    }

    #[test]
    fn a_compiled_section_keeps_the_stagger_and_an_empty_cull_is_harmless() {
        let mut m = fov_q();
        // nothing marked, nothing loaded: no panic
        m.cull(std::iter::empty(), |_| true);
        let (take, done) = m.take_next(FOV_CAM, false);
        assert!(take.is_empty() && done);
        // a compiled section is tested on its slot's turn only, as in vanilla
        let k = (0, 0, 0);
        m.compiled(k, false);
        let mut hits = 0;
        for _ in 0..32 {
            m.cull([k].into_iter(), |_| {
                hits += 1;
                true
            });
        }
        assert_eq!(hits, 2);
    }

    fn lean_q() -> MeshQueue {
        let mut m = q();
        m.set_gate(true);
        m.set_lean(true);
        m
    }

    /// The leading row of a flight (its ring reaches columns beyond the server's radius) waits for the next row while the camera moves, at most
    /// `EDGE_HOLD`; a standing camera, or a row whose ring is all loaded, goes at once.
    #[test]
    fn the_leading_row_waits_for_the_next_row_while_the_camera_moves() {
        let open = crate::fill_gate::Limits { flow: true, g_vis: 1e9, g_all: 1e9, slack: 1.0 };
        let (ready, beyond) = (|_: i32, _: i32| true, |x: i32, _: i32| x == 4);
        let t0 = now();
        let at = |ms: u64| t0 + std::time::Duration::from_millis(ms);
        let go = |m: &mut MeshQueue, t, x: f64| m.release_held(t, (x, 72.0, 8.0), &open, crate::fill_gate::MAX_HOLD, &ready, &beyond);
        // moving: 8 blocks in half a second
        let mut m = lean_q();
        m.mark_section((-3, 4, 0));
        assert_eq!(go(&mut m, at(0), 8.0), 1, "(-3, 4, 0): its ring is all loaded, none beyond the radius");
        m.mark_section((3, 4, 0));
        assert_eq!(go(&mut m, at(500), 16.0), 0, "the camera moves: (3, 4, 0) has a column beyond the radius in its ring");
        assert_eq!(go(&mut m, at(2000), 24.0), 0);
        assert_eq!(m.pending((3, 4, 0)), "held");
        assert_eq!(go(&mut m, at(2600), 24.0), 1, "EDGE_HOLD since the mark");
        // standing
        let mut s = lean_q();
        s.mark_section((3, 4, 0));
        assert_eq!(go(&mut s, at(0), 8.0), 1);
        // `-edge`: off
        let mut o = lean_q();
        o.set_lean_off(64);
        o.mark_section((-3, 4, 0));
        assert_eq!(go(&mut o, at(0), 8.0), 1);
        o.mark_section((3, 4, 0));
        assert_eq!(go(&mut o, at(500), 16.0), 1, "moving, but the hold is off");
    }

    /// PERF-STREAM: only fill (sections never compiled, marked by a chunk's arrival) may wait for a mesh worker; a section dirtied by an edit
    /// (a block change, or the light of one, on a compiled section; a block change anywhere) within [`EDIT_REACH`] is an edit's pick, meshed in its
    /// frame. PERF-STREAM-2: the re-meshes a neighbouring chunk's arrival or leaving causes, and the world's changes farther than the reach, wait too.
    #[test]
    fn only_fill_picks_may_wait_for_a_worker_edits_are_meshed_in_their_frame() {
        let loaded = |x: i32, z: i32| (x.abs() <= 8 && z.abs() <= 8).then_some(0u64);
        let cam = (8.0, 72.0, 8.0);
        let drain = |m: &mut MeshQueue| {
            let mut picks = Vec::new();
            loop {
                let (take, done) = m.take_next(cam, false);
                picks.extend(take);
                if done {
                    break;
                }
            }
            picks
        };
        let mut m = q();
        m.notify_chunk_arrived(0, 0, &loaded);
        let fill = drain(&mut m);
        assert!(fill.contains(&(0, 4, 0)) && fill.len() > 100, "{}", fill.len());
        assert!(fill.iter().all(|&k| m.pick_is_fill(k)), "a chunk's arrival: every pick is fill");
        for &k in &fill {
            m.compiled(k, false);
        }
        m.clear_pick_kinds();
        assert!(!m.pick_is_fill((0, 4, 0)), "the frame's kinds are forgotten");
        // a chunk arriving next to compiled sections: they are re-meshed as fill (nobody edited anything)
        m.notify_chunk_arrived(1, 0, &loaded);
        let nbr = drain(&mut m);
        assert!(nbr.contains(&(0, 4, 0)), "{nbr:?}");
        assert!(nbr.iter().all(|&k| m.pick_is_fill(k)), "a neighbour's arrival: the re-meshes are fill too");
        for &k in &nbr {
            m.compiled(k, false);
        }
        m.clear_pick_kinds();
        // a block placed or broken next to the player (or a server's block change): the compiled sections round it are edits
        m.notify_position_as(8, 72, 8, Cause::Block, &loaded);
        let edit = drain(&mut m);
        assert!(edit.contains(&(0, 4, 0)), "{edit:?}");
        assert!(edit.iter().all(|&k| !m.pick_is_fill(k)), "an edit's sections are meshed in their frame");
        m.clear_pick_kinds();
        // the light the edit changed: compiled sections, edits too
        m.notify_position_as(8, 72, 8, Cause::Light, &loaded);
        let light = drain(&mut m);
        assert!(!light.is_empty() && light.iter().all(|&k| !m.pick_is_fill(k)));
        m.clear_pick_kinds();
        // a block change in a column never compiled is an edit as well (within the reach of an edit)
        m.notify_position_as(24, 72, 24, Cause::Block, &loaded);
        let near = drain(&mut m);
        assert!(near.contains(&(1, 4, 1)) && !m.pick_is_fill((1, 4, 1)), "{near:?}");
        m.clear_pick_kinds();
        // ... and past that reach it is the world's own update: fill, compiled or not
        m.notify_position_as(6 * 16 + 8, 72, 6 * 16 + 8, Cause::Block, &loaded);
        let far = drain(&mut m);
        assert!(far.contains(&(6, 4, 6)) && far.iter().all(|&k| m.pick_is_fill(k)), "{far:?}");
        for &k in &far {
            m.compiled(k, false);
        }
        m.clear_pick_kinds();
        m.notify_position_as(6 * 16 + 8, 72, 6 * 16 + 8, Cause::Block, &loaded);
        m.notify_position_as(6 * 16 + 8, 72, 7 * 16 + 8, Cause::Light, &loaded);
        let far = drain(&mut m);
        assert!(far.contains(&(6, 4, 6)) && far.iter().all(|&k| m.pick_is_fill(k)), "a far re-mesh waits as well: {far:?}");
    }

    /// A section without a block (air above the terrain) is not queued: it is flagged compiled and empty, and only the sections with blocks wait.
    #[test]
    fn lean_marking_does_not_queue_sections_without_a_block() {
        // sections 0..=5 hold blocks in every column, the ones above are air
        let world = |x: i32, z: i32| (x.abs() <= 1 && z.abs() <= 1).then_some((!0u64 << 6) & 0xFFFF);
        let mut off = lean_q();
        off.set_lean_off(32);
        off.notify_chunk_arrived(0, 0, &world);
        let all = off.held_len();
        assert_eq!(off.take_stats().air, 0);
        let mut m = lean_q();
        m.notify_chunk_arrived(0, 0, &world);
        let air = m.take_stats().air as usize;
        assert!(air > 0 && m.held_len() + air == all, "{} + {air} = {all}", m.held_len());
        let held: Vec<Key> = m.gate.as_ref().unwrap().held.keys().copied().collect();
        assert!(held.iter().all(|k| k.1.rem_euclid(16) < 6), "{held:?}");
        assert!(m.section_is_empty((0, 10, 0)) && !m.section_is_empty((0, 3, 0)), "air: compiled and empty; a section with blocks: not yet compiled");
        assert_eq!(m.pending((0, 10, 0)), "-");
        // a block placed in an air section: the world's answer changes, the section is queued
        let built = |x: i32, z: i32| (x.abs() <= 1 && z.abs() <= 1).then_some((!0u64 << 6) & 0xFFFF & !(1 << 10));
        m.notify_position_as(8, 10 * 16 + 8, 8, Cause::Block, &built);
        assert!(m.pending((0, 10, 0)) != "-", "now it has a block");
        assert_eq!(m.pending((0, 12, 0)), "-");
        // a section that still has a mesh is marked even when the world says it is air now (the compile gives None and drops the mesh)
        let mut d = lean_q();
        d.mark_section((0, 4, 0));
        let _ = d.take_next((8.0, 72.0, 8.0), true);
        d.compiled((0, 4, 0), false);
        d.notify_position_as(8, 72, 8, Cause::Block, &|_: i32, _: i32| Some(0xFFFFu64));
        assert!(d.pending((0, 4, 0)) != "-", "{}", d.pending((0, 4, 0)));
        assert!(!d.section_is_empty((0, 4, 0)));
        // a section waiting in the gate that turns out to be air leaves it
        let mut h = lean_q();
        h.notify_chunk_arrived(0, 0, &|x: i32, z: i32| ((x, z) == (0, 0)).then_some(0u64));
        assert_eq!(h.pending((0, 4, 0)), "held");
        h.notify_position_as(8, 72, 8, Cause::Block, &|x: i32, z: i32| ((x, z) == (0, 0)).then_some(1u64 << 4));
        assert_eq!(h.pending((0, 4, 0)), "-");
        assert!(h.section_is_empty((0, 4, 0)));
    }

    /// An arrival marks the 3 x 3 columns; the ones that are not loaded compile to nothing and are left out (lean), unless lean is off.
    #[test]
    fn lean_marking_leaves_out_the_columns_that_are_not_loaded() {
        let only_own = |x: i32, z: i32| ((x, z) == (0, 0)).then_some(0u64);
        let mut lean = lean_q();
        lean.notify_chunk_arrived(0, 0, &only_own);
        assert_eq!(lean.held_len(), 16, "only the arrived column's sections");
        assert_eq!(lean.take_stats().skipped, 8 * 18, "(a notice's box reaches the sections below and above the column too: 18 marks a column)");
        let mut plain = q();
        plain.set_gate(true);
        plain.notify_chunk_arrived(0, 0, &only_own);
        assert_eq!(plain.held_len(), 9 * 16, "lean off: vanilla marking");
        // a block change at a chunk edge marks the loaded neighbour only
        let mut lean = lean_q();
        let both = |x: i32, z: i32| (z == 0 && (x == 0 || x == 1)).then_some(0u64);
        lean.notify_position_as(15, 70, 5, Cause::Block, &both);
        let mut keys: Vec<Key> = lean.gate.as_ref().unwrap().held.keys().copied().collect();
        keys.sort();
        assert!(!keys.is_empty() && keys.iter().all(|k| k.2 == 0 && (k.0 == 0 || k.0 == 1)), "{keys:?}");
    }

    /// A chunk that left: its sections with a mesh are handed back to drop it, nothing is compiled for them, and the loaded neighbours are re-marked.
    #[test]
    fn lean_unload_drops_the_meshes_of_the_column_and_marks_its_loaded_neighbours() {
        let mut m = q();
        for sy in 0..16 {
            for col in [(0, 0), (1, 0)] {
                m.mark_section((col.0, sy, col.1));
            }
        }
        // compile everything the queue holds; sections 4 and 5 of column 0 have a mesh, the rest are empty
        loop {
            let (_, done) = m.take_next((8.0, 72.0, 8.0), false);
            if done {
                break;
            }
        }
        for sy in 0..16 {
            for col in [(0, 0), (1, 0)] {
                m.compiled((col.0, sy, col.1), !(col.0 == 0 && (sy == 4 || sy == 5)));
            }
        }
        m.set_gate(true);
        m.set_lean(true);
        let col1_only = |x: i32, z: i32| ((x, z) == (1, 0)).then_some(0u64);
        let cleared = m.notify_chunk_unloaded(0, 0, &col1_only);
        assert_eq!(cleared, vec![(0, 4, 0), (0, 5, 0)]);
        assert!(m.section_is_empty((0, 4, 0)), "flagged empty: the mesh is gone");
        assert_eq!(m.len() + m.settling_len(), 16, "column 1's sections (compiled before) are marked: dirty, or settling when far");
        assert!((0..16).all(|sy| m.pending((1, sy, 0)) != "-" && m.pending((0, sy, 0)) == "-"));
        assert!(m.notify_chunk_unloaded(0, 0, &col1_only).is_empty(), "nothing left to drop");
        // lean off: the column is marked and compiled to nothing, as in vanilla
        let mut v = q();
        v.mark_section((0, 4, 0));
        let _ = v.take_next((8.0, 72.0, 8.0), true);
        v.compiled((0, 4, 0), false);
        assert!(v.notify_chunk_unloaded(0, 0, &col1_only).is_empty());
        assert!(v.is_dirty((0, 4, 0)));
    }

    /// A far section out of view, compiled before and marked again waits for a quiet moment (2.5 s without a mark), at most 5 s; one in view or
    /// within 16 blocks goes at once.
    #[test]
    fn a_far_section_out_of_view_settles_before_it_is_compiled_again() {
        let t0 = now();
        let at = |ms: u64| t0 + std::time::Duration::from_millis(ms);
        let cam = (8.0, 72.0, 8.0);
        let all = |_: i32, _: i32| true;
        let cols = |_: i32, _: i32| Some(0u64);
        let far = (10, 4, 10);
        let mut m = q();
        m.mark_section(far);
        let _ = m.take_next(cam, false);
        m.compiled(far, false);
        m.set_gate(true);
        m.set_lean(true);
        m.fake_now = Some(t0);
        set_vis(&mut m, far, false);
        assert!(!m.is_visible(far));
        m.release_settled(t0, cam, &all);
        // marked again: settling, not dirty
        m.notify_position_as(160, 70, 160, Cause::Block, &cols);
        assert!(!m.is_dirty(far) && m.settling_len() >= 1);
        assert_eq!(m.release_settled(at(100), cam, &all), 0);
        // another mark renews the wait
        m.fake_now = Some(at(250));
        m.notify_position_as(160, 70, 160, Cause::Light, &cols);
        assert_eq!(m.release_settled(at(400), cam, &all), 0, "150 ms since the last mark");
        let n = m.settling_len();
        assert_eq!(m.release_settled(at(2800), cam, &all), n, "quiet for 2550 ms");
        assert!(m.is_dirty(far) && m.settling_len() == 0);
        // marks every 100 ms: released at 5 s whatever
        let _ = m.take_next(cam, false);
        m.compiled(far, false);
        set_vis(&mut m, far, false);
        for k in 0..49 {
            m.fake_now = Some(at(1000 + k * 100));
            m.notify_position_as(160, 70, 160, Cause::Block, &cols);
            assert_eq!(m.release_settled(at(1000 + k * 100 + 50), cam, &all), 0, "k {k}");
        }
        assert!(m.release_settled(at(1000 + 5000), cam, &all) >= 1, "SETTLE_MAX_HIDDEN");
        // it comes into view while it settles: the short wait applies (120 ms quiet)
        let _ = m.take_next(cam, false);
        m.compiled(far, false);
        set_vis(&mut m, far, false);
        m.fake_now = Some(at(9000));
        m.notify_position_as(160, 70, 160, Cause::Block, &cols);
        assert!(m.settling_len() >= 1);
        set_vis(&mut m, far, true);
        assert_eq!(m.release_settled(at(9060), cam, &all), 0, "60 ms since the mark");
        assert!(m.release_settled(at(9130), cam, &all) >= 1, "it came into view, quiet for 130 ms");
        // in view: a neighbour's arrival settles shortly, a block change does not
        let _ = m.take_next(cam, false);
        m.compiled(far, false);
        set_vis(&mut m, far, true);
        m.fake_now = Some(at(9500));
        m.notify_position_as(160, 70, 160, Cause::Block, &cols);
        assert!(m.is_dirty(far) && m.settling_len() == 0, "a block change in view is compiled at once");
        let _ = m.take_next(cam, false);
        m.compiled(far, false);
        m.notify_chunk_arrived(9, 10, &cols);
        assert!(!m.is_dirty(far) && m.settling_len() >= 1, "a neighbour's arrival waits");
        // ... until the columns round it are there (a column still to come: not yet), at most SETTLE_RING_MAX
        let missing = |x: i32, z: i32| (x, z) != (11, 11);
        assert_eq!(m.release_settled(at(9560), cam, &missing), 0);
        assert_eq!(m.release_settled(at(10900), cam, &missing), 0, "1.4 s, the column has not come");
        assert!(m.release_settled(at(11100), cam, &missing) >= 1, "SETTLE_RING_MAX");
        let _ = m.take_next(cam, false);
        m.compiled(far, false);
        m.fake_now = Some(at(12000));
        m.notify_chunk_arrived(9, 10, &cols);
        assert!(!m.is_dirty(far) && m.settling_len() >= 1);
        assert!(m.release_settled(at(12010), cam, &all) >= 1, "the ring is complete: nothing more will mark it");
        // pruned with its column
        let _ = m.take_next(cam, false);
        m.compiled(far, false);
        set_vis(&mut m, far, false);
        m.fake_now = Some(at(13000));
        m.notify_position_as(160, 70, 160, Cause::Block, &cols);
        assert!(m.settling_len() >= 1);
        m.prune_columns(|x, z| (x, z) == (10, 10));
        assert_eq!(m.settling_len(), 0);
        assert_eq!(m.release_settled(at(16000), cam, &all), 0);
        // a near section is never put to settle
        let near = (0, 4, 0);
        let mut n = q();
        n.mark_section(near);
        let _ = n.take_next(cam, false);
        n.compiled(near, false);
        n.set_gate(true);
        n.set_lean(true);
        set_vis(&mut n, near, false);
        n.release_settled(t0, cam, &all);
        n.notify_position_as(8, 70, 8, Cause::Block, &cols);
        assert!(n.is_dirty(near) && n.settling_len() == 0);
    }

    /// A partial update marks the sections of its mask and the ones round them, not the 3 x 3 columns of a new chunk (lean), and the whole
    /// 3 x 3 columns without lean.
    #[test]
    fn a_partial_chunk_update_marks_only_the_neighbourhood_of_its_sections() {
        let cols = |_: i32, _: i32| Some(0u64);
        let mut m = q();
        m.notify_chunk_updated(0, 0, 1 << 5, &cols);
        assert_eq!(m.len(), 9 * 16, "lean off: the 3 x 3 columns, every section");
        let mut lean = lean_q();
        lean.notify_chunk_updated(0, 0, 1 << 5, &cols);
        let mut held: Vec<Key> = lean.gate.as_ref().unwrap().held.keys().copied().collect();
        held.sort();
        assert_eq!(held.len(), 27, "sections 4, 5, 6 of the 3 x 3 columns");
        assert!(held.iter().all(|k| (4..=6).contains(&k.1) && (-1..=1).contains(&k.0) && (-1..=1).contains(&k.2)));
        // two far apart sections of the mask
        let mut lean = lean_q();
        lean.notify_chunk_updated(2, 2, 1 | 1 << 9, &cols);
        assert!(lean.held_len() > 0 && lean.held_len() <= 2 * 27);
        // an empty mask marks nothing
        let mut lean = lean_q();
        lean.notify_chunk_updated(2, 2, 0, &cols);
        assert_eq!(lean.held_len(), 0);
    }

    /// Sections of columns outside the renderer's window (never drawn, their meshes dropped when the window reaches them) wait parked; the window
    /// moving over them marks them (a live world only: without a window nothing waits).
    #[test]
    fn sections_outside_the_window_wait_until_it_holds_them() {
        let t0 = now();
        let at = |ms: u64| t0 + std::time::Duration::from_millis(ms);
        let cols = |_: i32, _: i32| Some(0u64);
        let mut m = lean_q();
        m.fake_now = Some(t0);
        m.set_window(t0, Some((-2, 2, -2, 2)));
        m.notify_chunk_arrived(5, 0, &cols);
        assert_eq!((m.held_len(), m.len(), m.parked_len()), (0, 0, 9 * 16), "the 3 x 3 columns are outside the window");
        // the window moves on: columns 4 and 5 are in it now (3 rows of them), column 6 is not
        m.set_window(at(10), Some((1, 5, -2, 2)));
        assert_eq!((m.held_len(), m.parked_len()), (6 * 16, 3 * 16));
        // no window (not a live world): nothing waits, and what waited is marked
        m.set_window(at(40), None);
        assert_eq!(m.parked_len(), 0);
        m.notify_chunk_arrived(9, 9, &cols);
        assert_eq!(m.parked_len(), 0);
        // a parked section that the window never reaches is marked after PARK_MAX
        let mut m = lean_q();
        m.fake_now = Some(t0);
        m.set_window(t0, Some((-2, 2, -2, 2)));
        m.notify_chunk_arrived(5, 0, &cols);
        m.set_window(at(5_000), Some((-2, 2, -2, 2)));
        assert_eq!(m.parked_len(), 9 * 16);
        m.set_window(at(11_000), Some((-2, 2, -2, 2)));
        assert_eq!((m.parked_len(), m.held_len()), (0, 9 * 16));
        // a near section is not parked, and a column that is gone is forgotten
        let mut m = lean_q();
        m.fake_now = Some(t0);
        m.set_window(t0, Some((50, 51, 50, 51)));
        m.notify_chunk_arrived(0, 0, &cols);
        assert!(m.held_len() > 0, "the camera is at the origin: the sections within 16 blocks go on");
        m.notify_chunk_arrived(7, 7, &cols);
        assert!(m.parked_len() > 0);
        m.prune_columns(|_, _| true);
        assert_eq!(m.parked_len(), 0);
    }

    /// NOTIFY-DEDUP: a call's notices through a `NoticeSet` (one per cause, block notices first) leave the queue exactly as every notice made one by one:
    /// the dirty list in order, the held, settling and parked sections, and what the next picks are. Positions come in runs inside a section and
    /// jump about, over columns that are missing, hold only air or are not in the window, with the gate and lean marking on.
    #[test]
    fn a_dedup_of_the_notices_of_a_call_changes_nothing() {
        let rng = mc_jvm::JavaRandom::new(2024);
        let t0 = now();
        let (mut dirty_total, mut held_total, mut parked_total, mut settle_total) = (0, 0, 0, 0);
        for round in 0..60 {
            let (mut a, mut b) = (q(), q());
            for m in [&mut a, &mut b] {
                m.set_gate(true);
                m.set_lean(true);
                m.keep_touched();
                m.fake_now = Some(t0);
                m.set_window(t0, Some((0, 7, 0, 7)));
            }
            // some sections compiled before, so that re-marks settle or go dirty instead of being held
            for _ in 0..30 {
                let k = (rng.next_int_bounded(8), rng.next_int_bounded(16), rng.next_int_bounded(8));
                for m in [&mut a, &mut b] {
                    m.mark_section(k);
                }
            }
            for m in [&mut a, &mut b] {
                let _ = m.take_next((8.0, 72.0, 8.0), true);
                for sx in 0..8 {
                    for sy in 0..16 {
                        for sz in 0..8 {
                            if (sx + sy + sz + round) % 3 != 0 {
                                m.compiled((sx, sy, sz), false);
                            }
                        }
                    }
                }
                // (a part of them out of view: far re-marks of those settle)
                let all: Vec<Key> = (0..8).flat_map(|x| (0..16).flat_map(move |y| (0..8).map(move |z| (x, y, z)))).collect();
                for _ in 0..16 {
                    m.cull(all.clone().into_iter(), |k| (k.0 * 7 + k.1 * 3 + k.2 * 5) % 4 != 0);
                }
            }
            let salt = rng.next_int_bounded(7);
            // a column is missing, holds only air in some sections, or is there
            let cols = |x: i32, z: i32| -> Option<u64> {
                match (x * 31 + z * 17 + salt).rem_euclid(5) {
                    0 => None,
                    1 => Some(0b0000_0000_1111_0000),
                    _ => Some(0),
                }
            };
            for batch in 0..6 {
                let (mut block, mut light) = (Vec::new(), Vec::new());
                for list in [&mut block, &mut light] {
                    // (runs inside one section, then a jump)
                    for _ in 0..1 + rng.next_int_bounded(6) {
                        let (bx, by, bz) = (rng.next_int_bounded(150) - 10, rng.next_int_bounded(250), rng.next_int_bounded(150) - 10);
                        for _ in 0..1 + rng.next_int_bounded(40) {
                            list.push((bx + rng.next_int_bounded(3), by + rng.next_int_bounded(3), bz + rng.next_int_bounded(3)));
                        }
                    }
                }
                for (cause, cells) in [(Cause::Block, &block), (Cause::Light, &light)] {
                    let mut seen = NoticeSet::default();
                    for &(x, y, z) in cells {
                        a.notify_position_as(x, y, z, cause, &cols);
                        if seen.first(x, y, z) {
                            b.notify_position_as(x, y, z, cause, &cols);
                        }
                    }
                    assert!(seen.len() <= cells.len());
                }
                assert_eq!(a.keys(), b.keys(), "round {round} batch {batch}: the dirty list");
                assert_eq!((a.held_len(), a.settling_len(), a.parked_len()), (b.held_len(), b.settling_len(), b.parked_len()), "round {round} batch {batch}");
                let (mut ta, mut tb) = (a.take_touched(), b.take_touched());
                for t in [&mut ta, &mut tb] {
                    t.sort_unstable();
                    t.dedup();
                }
                assert_eq!(ta, tb, "round {round} batch {batch}: the sections marked");
                dirty_total += a.len();
                held_total += a.held_len();
                parked_total += a.parked_len();
                settle_total += a.settling_len();
                if batch % 2 == 1 {
                    let cam = (rng.next_int_bounded(100) as f64, 72.0, rng.next_int_bounded(100) as f64);
                    assert_eq!(a.take_next(cam, false), b.take_next(cam, false), "round {round} batch {batch}: the picks");
                }
            }
        }
        assert!(held_total > 0 && parked_total > 0 && dirty_total + settle_total > 0, "the test reaches the paths: {dirty_total} {held_total} {parked_total} {settle_total}");
    }

    /// The key of a position says which sections it marks: two positions with one key mark the same ones.
    #[test]
    fn a_notice_key_names_the_marked_box_and_the_column() {
        let cells = |x: i32, y: i32, z: i32| {
            let mut m = MeshQueue::new(33);
            m.notify_position(x, y, z);
            m.keys()
        };
        let mut by_key: std::collections::HashMap<(i32, i32, i32), (i32, i32, i32)> = std::collections::HashMap::new();
        for x in -3..35 {
            for y in [0, 1, 15, 16, 17, 30, 31, 32, 255] {
                for z in [-2, 0, 1, 14, 15, 16, 17, 31, 32] {
                    let k = MeshQueue::notice_key(x, y, z);
                    match by_key.get(&k) {
                        Some(&(ox, oy, oz)) => assert_eq!(cells(x, y, z), cells(ox, oy, oz), "({x},{y},{z}) and ({ox},{oy},{oz}) share {k:?}"),
                        None => {
                            by_key.insert(k, (x, y, z));
                        }
                    }
                }
            }
        }
        assert!(by_key.len() > 50);
    }
}
