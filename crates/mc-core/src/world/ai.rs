//! Mob AI machinery, bug-for-bug: `PathFinder` (A* over `PathNode`s keyed by their 32-bit hash, the `BinaryHeap`,
//! blocking types, fall limits), `Path`, `PathNavigation` (`moveTo`, `tick`: path shortcuts by `canMoveDirectly`, the
//! 100-tick stuck check), `TargetFinder.getTarget` and the movement / look controls.
//!
//! Doors are walked through when they are open (`DoorBlock.canWalkThrough`) and, for a navigation that opens them, when
//! closed; the village restriction (`TargetFinder` with a village and a start offset) is `target_finder_ext`.
//! Path finding near unloaded chunks loads them like vanilla's `WorldRegion` (a chunk source), see `WorldRegion` below.
// `!(a < b)` as vanilla writes it: NaN weights compare as vanilla's do
#![allow(clippy::neg_cmp_op_on_partial_ord, clippy::too_many_arguments)]

use super::*;
use crate::entity::{EntityBase, LivingBase};
use crate::math_helper::{floor_d, sqrt_f, wrap_degrees_f};

mod path_memo;
pub use path_memo::{MemoHit, PathMemo};
use path_memo::{MemoKey, Probe};

/// A path: node positions, the current index and the length (`Path`; `truncate(i - 1)` can make it -1).
#[derive(Debug, PartialEq)]
pub struct Path {
    pub nodes: Vec<(i32, i32, i32)>,
    pub current: usize,
    pub length: i32,
}

impl Clone for Path {
    fn clone(&self) -> Self {
        Self { nodes: self.nodes.clone(), current: self.current, length: self.length }
    }

    fn clone_from(&mut self, source: &Self) {
        let Path { nodes: _, current: _, length: _ } = source;
        self.nodes.clone_from(&source.nodes);
        self.current = source.current;
        self.length = source.length;
    }
}

#[allow(clippy::len_without_is_empty)]
impl Path {
    pub fn is_done(&self) -> bool {
        self.current as i32 >= self.length
    }

    /// The length as a loop bound (nothing when negative).
    pub fn len(&self) -> usize {
        self.length.max(0) as usize
    }

    /// `Path.getPos(entity, index)`: the node's corner plus half of `(int) (width + 1)`.
    pub fn pos(&self, width: f32, i: usize) -> (f64, f64, f64) {
        let (x, y, z) = self.nodes[i];
        let half = (width + 1.0f32) as i32 as f64 * 0.5;
        (x as f64 + half, y as f64, z as f64 + half)
    }

    /// `Path.equals`: the same node positions (index and length ignored).
    pub fn same_nodes(&self, other: &Path) -> bool {
        self.nodes == other.nodes
    }
}

/// `PathNavigation` state.
#[derive(Debug)]
pub struct Navigation {
    pub path: Option<Path>,
    pub speed: f64,
    pub ticks: i32,
    pub last_stuck_check_time: i32,
    pub last_stuck_check_pos: (f64, f64, f64),
    pub can_walk_through_doors: bool,
    pub can_open_doors: bool,
    /// VOX (AI-7): a closed fence gate is passable (the walker opens it; `world/vox/gates.rs`). Off for every vanilla mob.
    pub can_pass_gates: bool,
    pub can_float: bool,
    pub can_swim: bool,
    pub avoid_sunlight: bool,
}

impl Clone for Navigation {
    fn clone(&self) -> Self {
        Self {
            path: self.path.clone(),
            speed: self.speed,
            ticks: self.ticks,
            last_stuck_check_time: self.last_stuck_check_time,
            last_stuck_check_pos: self.last_stuck_check_pos,
            can_walk_through_doors: self.can_walk_through_doors,
            can_open_doors: self.can_open_doors,
            can_pass_gates: self.can_pass_gates,
            can_float: self.can_float,
            can_swim: self.can_swim,
            avoid_sunlight: self.avoid_sunlight,
        }
    }

    fn clone_from(&mut self, source: &Self) {
        let Navigation {
            path: _,
            speed: _,
            ticks: _,
            last_stuck_check_time: _,
            last_stuck_check_pos: _,
            can_walk_through_doors: _,
            can_open_doors: _,
            can_pass_gates: _,
            can_float: _,
            can_swim: _,
            avoid_sunlight: _,
        } = source;
        self.path.clone_from(&source.path);
        self.speed = source.speed;
        self.ticks = source.ticks;
        self.last_stuck_check_time = source.last_stuck_check_time;
        self.last_stuck_check_pos = source.last_stuck_check_pos;
        self.can_walk_through_doors = source.can_walk_through_doors;
        self.can_open_doors = source.can_open_doors;
        self.can_pass_gates = source.can_pass_gates;
        self.can_float = source.can_float;
        self.can_swim = source.can_swim;
        self.avoid_sunlight = source.avoid_sunlight;
    }
}

impl Default for Navigation {
    fn default() -> Self {
        Self::new()
    }
}

impl Navigation {
    pub fn new() -> Self {
        Self {
            path: None,
            speed: 0.0,
            ticks: 0,
            last_stuck_check_time: 0,
            last_stuck_check_pos: (0.0, 0.0, 0.0),
            can_walk_through_doors: true,
            can_open_doors: false,
            can_pass_gates: false,
            can_float: false,
            can_swim: false,
            avoid_sunlight: false,
        }
    }

    pub fn is_done(&self) -> bool {
        self.path.as_ref().is_none_or(|p| p.is_done())
    }
}

/// `MovementControl` state (its target starts at the mob's position when it was made: the origin).
#[derive(Clone, Debug, Default)]
pub struct MoveControl {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub speed: f64,
    pub moving: bool,
}

/// `LookControl` state.
#[derive(Clone, Debug, Default)]
pub struct LookControl {
    pub yaw_speed: f32,
    pub pitch_speed: f32,
    pub active: bool,
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl LookControl {
    /// `lookAt(x, y, z, yaw, pitch)`.
    pub fn look_at(&mut self, x: f64, y: f64, z: f64, yaw: f32, pitch: f32) {
        self.x = x;
        self.y = y;
        self.z = z;
        self.yaw_speed = yaw;
        self.pitch_speed = pitch;
        self.active = true;
    }
}

/// DMD-AI (`docs/extensions/dmd-ai-refresh/PLAN.md` 2.2): a search that does not reach its target ends at an approach point (see `dmd_approach`)
/// instead of the node nearest in 3D. `sight` is how many candidate spots are checked for a clear line to the target; `goal` is the target's
/// position (set by `find_path`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct DmdSearch {
    pub sight: u8,
    pub goal: (f64, f64, f64),
}

/// A path node during a search (`PathNode`; 32 bytes: the hash is `node_hash(x, y, z)` and `to_target` is only needed while
/// the weight is made).
#[derive(Clone, Debug)]
struct Node {
    x: i32,
    y: i32,
    z: i32,
    heap_index: i32,
    from_start: f32,
    weight: f32,
    /// the node before it on the path, `NO_PREV` for none
    prev: u32,
    visited: bool,
}

const NO_PREV: u32 = u32::MAX;

/// `PathNode.hash`.
fn node_hash(x: i32, y: i32, z: i32) -> i32 {
    (y & 0xFF)
        | (x & 32767) << 8
        | (z & 32767) << 24
        | if x < 0 { i32::MIN } else { 0 }
        | if z < 0 { 32768 } else { 0 }
}

/// The squared distances below / above which `sqrt_f(d) < range` is certainly true / false (the margin is far above the rounding
/// of the root to f32, 2^-24 relative); (-1, infinity) makes every `d` take the exact test.
fn range_bounds(range: f32) -> (f64, f64) {
    if range.is_finite() && range > 0.0 {
        let r = range as f64;
        (r * (1.0 - 1e-5) * r * (1.0 - 1e-5), r * (1.0 + 1e-5) * r * (1.0 + 1e-5))
    } else {
        (-1.0, f64::INFINITY)
    }
}

/// `sqrt_f(d) < range`, without the root when `d` is clear of `range * range`.
#[inline]
fn within_range(d: f32, range: f32, (lo, hi): (f64, f64)) -> bool {
    let df = d as f64;
    if df < lo {
        true
    } else if df > hi {
        false
    } else {
        sqrt_f(d) < range
    }
}

fn sq_dist(a: &Node, b: &Node) -> f32 {
    let dx = (b.x - a.x) as f32;
    let dy = (b.y - a.y) as f32;
    let dz = (b.z - a.z) as f32;
    dx * dx + dy * dy + dz * dz
}

/// `getBlockingType` answers of one search (SERVER_PERF SP12). The result depends on (x, y, z), the bounds, the three flags,
/// the blocks and metadata around (constant during a search) and, for rails, the entity's own cell (constant too), and it
/// draws nothing (no `vec3_pool`, no `Random`; `is_in_lava` only reads blocks), so a repeat can be answered from the first
/// evaluation. A column of the window holds 8-high bands made on demand; a chunk load (the one side effect `get_block`
/// can have, and populating a chunk can change blocks of loaded ones) drops the memo.
struct BlockMemo {
    active: bool,
    cx: i32,
    cz: i32,
    half: i32,
    width: i32,
    /// column -> index + 1 into `bands` (0: none)
    cols: Vec<u32>,
    touched: Vec<u32>,
    bands: Vec<Band>,
    chunks: usize,
    /// the world's rows (WG-D3; vanilla 0..256)
    min_y: i32,
    max_y: i32,
    /// bumped by every clear / begin: a band index taken before a call is stale when it changed
    gen: u32,
}

const BAND_SHIFT: i32 = 3;
const BAND: usize = 1 << BAND_SHIFT;
const BAND_MASK: i32 = (1 << BAND_SHIFT) - 1;

struct Band {
    yb: i32,
    next: u32,
    cells: [i8; BAND],
    /// `valid_node` answers per cell and `up` (0 / 1): a node index, `VN_NONE` or `VN_UNSET`
    vn: [[u32; 2]; BAND],
    /// the search's node at the cell while the node map is dense (`Search::dense_nodes`), else `NODE_UNSET`
    node: [u32; BAND],
}

const UNSET: i8 = i8::MIN;
const VN_UNSET: u32 = u32::MAX;
const VN_NONE: u32 = u32::MAX - 1;
const NODE_UNSET: u32 = u32::MAX;

impl BlockMemo {
    const fn new() -> Self {
        Self { active: false, cx: 0, cz: 0, half: 0, width: 0, cols: Vec::new(), touched: Vec::new(), bands: Vec::new(), chunks: 0, min_y: 0, max_y: 256, gen: 0 }
    }

    /// Drop every answer (cheap: only the columns that were used are cleared).
    fn clear(&mut self) {
        self.gen = self.gen.wrapping_add(1);
        for &t in &self.touched {
            self.cols[t as usize] = 0;
        }
        self.touched.clear();
        self.bands.clear();
    }

    /// A window of `half` blocks around (cx, cz); beyond 96 the search runs without the memo.
    fn begin(&mut self, cx: i32, cz: i32, half: i32, chunks: usize) {
        self.clear();
        self.active = (0..=96).contains(&half);
        if !self.active {
            return;
        }
        let width = 2 * half + 1;
        self.cx = cx;
        self.cz = cz;
        self.half = half;
        self.width = width;
        self.chunks = chunks;
        let need = (width * width) as usize;
        if self.cols.len() < need {
            self.cols.resize(need, 0);
        }
    }

    /// The band cell of (x, y, z), made on demand; `None` outside the window or the world's height (`min_y..max_y`, vanilla 0..256).
    #[inline]
    fn slot(&mut self, x: i32, y: i32, z: i32) -> Option<(usize, usize)> {
        let (dx, dz) = (x - self.cx + self.half, z - self.cz + self.half);
        if (dx | dz) < 0 || dx >= self.width || dz >= self.width || y < self.min_y || y >= self.max_y {
            return None;
        }
        let col = (dz * self.width + dx) as usize;
        let yb = y >> BAND_SHIFT;
        let mut at = self.cols[col];
        while at != 0 {
            let b = &self.bands[at as usize - 1];
            if b.yb == yb {
                return Some((at as usize - 1, (y & BAND_MASK) as usize));
            }
            at = b.next;
        }
        let head = self.cols[col];
        if head == 0 {
            self.touched.push(col as u32);
        }
        self.bands.push(Band { yb, next: head, cells: [UNSET; BAND], vn: [[VN_UNSET; 2]; BAND], node: [NODE_UNSET; BAND] });
        self.cols[col] = self.bands.len() as u32;
        Some((self.bands.len() - 1, (y & BAND_MASK) as usize))
    }
}

#[derive(Clone, Copy)]
struct HeapEntry {
    w: f32,
    n: u32,
}

/// VOX AI-7: the extra length (blocks) a walk accepts to go round a closed fence gate instead of through it.
const GATE_DETOUR: usize = 8;

/// One search: the nodes (keyed by hash, as vanilla's `Int2ObjectHashMap`), the heap. Kept in `World::path_search` and reused
/// (SP12: the buffers keep their capacity).
pub(super) struct Search {
    nodes: Vec<Node>,
    // (lookups only: the order is the heap's; the fast deterministic hasher, PERF.md 10.3)
    by_hash: crate::pos_hash::PosMap<i64, usize>,
    /// A world taller or deeper than vanilla (WG-D3): nodes are told apart by the exact cell, not by `node_hash` (whose `y & 0xFF` would make
    /// the cells at y and y + 256 one node). Vanilla bounds keep the vanilla hash identity.
    exact: bool,
    heap: Vec<HeapEntry>,
    can_float: bool,
    can_open_doors: bool,
    can_walk_through_doors: bool,
    can_pass_gates: bool,
    memo: BlockMemo,
    /// The nodes are found by cell in the memo's bands instead of through `by_hash` (which is then empty). Only while every
    /// node lies inside the memo window (height 0..256, at most 127 columns wide), where `node_hash` tells two cells apart
    /// (its collisions need a difference of 128 or more in x or z, or a y outside 0..256), so the cell is the identity.
    /// Left (the nodes go into `by_hash`) at the first node outside the window and whenever the memo is dropped.
    dense_nodes: bool,
    /// tests: run without the memo
    use_memo: bool,
    /// SRV-FARM (`path_memo`): this search records the sections it reads (`deps`) and whether it read the entity's own state
    rec: bool,
    impure: bool,
    deps: Vec<(i32, i32, i32)>,
    last_dep: (i32, i32, i32),
    /// tests: the nodes popped, in order
    #[cfg(test)]
    trace: Vec<(i32, i32, i32)>,
    /// tests: searches that began with the dense node index / left it for the hash map
    #[cfg(test)]
    dense_stats: (u32, u32),
}

impl Default for Search {
    fn default() -> Self {
        Self {
            nodes: Vec::new(),
            by_hash: Default::default(),
            exact: false,
            heap: Vec::new(),
            can_float: false,
            can_open_doors: false,
            can_walk_through_doors: false,
            can_pass_gates: false,
            memo: BlockMemo::new(),
            dense_nodes: false,
            use_memo: true,
            rec: false,
            impure: false,
            deps: Vec::new(),
            last_dep: (i32::MIN, 0, 0),
            #[cfg(test)]
            trace: Vec::new(),
            #[cfg(test)]
            dense_stats: (0, 0),
        }
    }
}

impl Search {
    /// Empty it for the next search (a map or vector that grew large is dropped: clearing costs its capacity).
    fn reset(&mut self, can_float: bool, can_open_doors: bool, can_walk_through_doors: bool, rows: (i32, i32)) {
        self.exact = rows != (0, 256);
        self.memo.min_y = rows.0;
        self.memo.max_y = rows.1;
        if self.nodes.capacity() > 1 << 17 {
            self.nodes = Vec::new();
        }
        if self.heap.capacity() > 1 << 17 {
            self.heap = Vec::new();
        }
        if self.by_hash.capacity() > 1 << 17 {
            self.by_hash = Default::default();
        }
        self.nodes.clear();
        self.by_hash.clear();
        self.heap.clear();
        self.can_float = can_float;
        self.can_open_doors = can_open_doors;
        self.can_walk_through_doors = can_walk_through_doors;
        self.memo.active = false;
        self.dense_nodes = false;
        self.rec = false;
        self.impure = false;
        self.deps.clear();
        self.last_dep = (i32::MIN, 0, 0);
        #[cfg(test)]
        self.trace.clear();
    }

    /// `PathPoint` of the cell, made on first ask (`PathFinder.openPoint`: identity is the hash).
    #[inline]
    fn node(&mut self, x: i32, y: i32, z: i32) -> usize {
        if self.dense_nodes {
            if let Some((b, o)) = self.memo.slot(x, y, z) {
                let v = self.memo.bands[b].node[o];
                if v != NODE_UNSET {
                    return v as usize;
                }
                self.nodes.push(Node { x, y, z, heap_index: -1, from_start: 0.0, weight: 0.0, prev: NO_PREV, visited: false });
                let i = self.nodes.len() - 1;
                self.memo.bands[b].node[o] = i as u32;
                return i;
            }
            self.leave_dense();
        }
        self.node_hashed(x, y, z)
    }

    /// Back to the hash map: every node made so far goes in (they are told apart by the hash, see `dense_nodes`).
    #[cold]
    fn leave_dense(&mut self) {
        #[cfg(test)]
        {
            self.dense_stats.1 += 1;
        }
        self.dense_nodes = false;
        self.by_hash.clear();
        for (i, n) in self.nodes.iter().enumerate() {
            self.by_hash.insert(Self::key(self.exact, n.x, n.y, n.z), i);
        }
    }

    /// Drop the memo (and with it the dense node index).
    fn clear_memo(&mut self) {
        if self.dense_nodes {
            self.leave_dense();
        }
        self.memo.clear();
    }

    /// Start the memo for a search whose first nodes exist: the nodes move into the dense index when the window is narrow
    /// enough and they are all inside it.
    fn begin_memo(&mut self, cx: i32, cz: i32, half: i32, chunks: usize) {
        self.dense_nodes = false;
        self.memo.begin(cx, cz, half, chunks);
        if !self.memo.active || half > 63 {
            return;
        }
        for i in 0..self.nodes.len() {
            let (x, y, z) = (self.nodes[i].x, self.nodes[i].y, self.nodes[i].z);
            match self.memo.slot(x, y, z) {
                Some((b, o)) => self.memo.bands[b].node[o] = i as u32,
                None => {
                    // (a node outside the window: the hash map keeps all of them)
                    self.memo.clear();
                    return;
                }
            }
        }
        self.dense_nodes = true;
        #[cfg(test)]
        {
            self.dense_stats.0 += 1;
        }
    }

    /// The identity of a cell in `by_hash`: vanilla's hash, or the exact cell in an extended world.
    #[inline]
    fn key(exact: bool, x: i32, y: i32, z: i32) -> i64 {
        if exact {
            ((x as i64 & 0x3FF_FFFF) << 36) | ((z as i64 & 0x3FF_FFFF) << 10) | ((y + 512) as i64 & 0x3FF)
        } else {
            node_hash(x, y, z) as i64
        }
    }

    fn node_hashed(&mut self, x: i32, y: i32, z: i32) -> usize {
        let h = Self::key(self.exact, x, y, z);
        if let Some(&i) = self.by_hash.get(&h) {
            return i;
        }
        self.nodes.push(Node { x, y, z, heap_index: -1, from_start: 0.0, weight: 0.0, prev: NO_PREV, visited: false });
        let i = self.nodes.len() - 1;
        self.by_hash.insert(h, i);
        i
    }

    fn insert(&mut self, n: usize) {
        assert!(self.nodes[n].heap_index < 0, "OW KNOWS!");
        self.heap.push(HeapEntry { w: self.nodes[n].weight, n: n as u32 });
        let i = self.heap.len() - 1;
        self.nodes[n].heap_index = i as i32;
        self.up_heap(i);
    }

    fn pop(&mut self) -> usize {
        let top = self.heap[0].n as usize;
        let last = self.heap.pop().expect("not empty");
        if !self.heap.is_empty() {
            self.heap[0] = last;
            self.shift_down(0);
        }
        self.nodes[top].heap_index = -1;
        top
    }

    fn set_weight(&mut self, n: usize, w: f32) {
        let old = self.nodes[n].weight;
        self.nodes[n].weight = w;
        let i = self.nodes[n].heap_index as usize;
        self.heap[i].w = w;
        if w < old {
            self.up_heap(i);
        } else {
            self.shift_down(i);
        }
    }

    // (the heap entries carry the weight, so a comparison reads the heap only; `Node.weight` is written alongside)
    fn up_heap(&mut self, mut i: usize) {
        let e = self.heap[i];
        while i > 0 {
            let p = (i - 1) >> 1;
            let pe = self.heap[p];
            if !(e.w < pe.w) {
                break;
            }
            self.heap[i] = pe;
            self.nodes[pe.n as usize].heap_index = i as i32;
            i = p;
        }
        self.heap[i] = e;
        self.nodes[e.n as usize].heap_index = i as i32;
    }

    fn shift_down(&mut self, mut i: usize) {
        let e = self.heap[i];
        let size = self.heap.len();
        loop {
            let l = 1 + (i << 1);
            let r = l + 1;
            if l >= size {
                break;
            }
            let le = self.heap[l];
            let re = if r >= size { HeapEntry { w: f32::INFINITY, n: u32::MAX } } else { self.heap[r] };
            if le.w < re.w {
                if !(le.w < e.w) {
                    break;
                }
                self.heap[i] = le;
                self.nodes[le.n as usize].heap_index = i as i32;
                i = l;
            } else {
                if !(re.w < e.w) {
                    break;
                }
                self.heap[i] = re;
                self.nodes[re.n as usize].heap_index = i as i32;
                i = r;
            }
        }
        self.heap[i] = e;
        self.nodes[e.n as usize].heap_index = i as i32;
    }
}

/// `Block.canWalkThrough` for the blocks that exist.
fn can_walk_through(w: &mut World, id: i32, x: i32, y: i32, z: i32) -> bool {
    match id {
        // pressure plates, signs
        70 | 72 | 147 | 148 | 63 | 68 => true,
        // fences, nether brick fence, walls
        85 | 113 | 139 => false,
        // fence gates: open; trapdoors: closed
        107 => w.get_block_metadata(x, y, z) & 4 != 0,
        96 => w.get_block_metadata(x, y, z) & 4 == 0,
        // DoorBlock.canWalkThrough: the combined metadata's open bit
        64 | 71 => w.door_combined_metadata(x, y, z) & 4 != 0,
        8 | 9 => true,
        10 | 11 => false,
        _ => !block::by_id(id).expect("registered").material.props().blocks_movement,
    }
}

/// What the box scan of `getBlockingType` does with a block when only its id matters: nothing (`SCAN_PASS`), answer 0
/// (`SCAN_STOP`) or the full evaluation (`SCAN_FULL`: water, lava, doors, trapdoors, gates, rails, fences, walls, ids with
/// metadata-dependent `canWalkThrough`, unregistered ids). Built from the same rules as the evaluation below.
const SCAN_FULL: u8 = 0;
const SCAN_PASS: u8 = 1;
const SCAN_STOP: u8 = 2;

fn scan_class(id: i32) -> u8 {
    static TABLE: std::sync::OnceLock<[u8; 256]> = std::sync::OnceLock::new();
    let t = TABLE.get_or_init(|| {
        let mut t = [SCAN_FULL; 256];
        for id in 1..256 {
            let Some(b) = block::by_id(id) else { continue };
            let rt = b.render_type;
            if matches!(id, 8 | 9 | 10 | 11 | 64 | 71 | 96 | 107) || rt == 9 || rt == 11 || rt == 32 || b.material == Material::Lava {
                continue;
            }
            let walk = match id {
                70 | 72 | 147 | 148 | 63 | 68 => true,
                85 | 113 | 139 => false,
                _ => !b.material.props().blocks_movement,
            };
            t[id as usize] = if walk { SCAN_PASS } else { SCAN_STOP };
        }
        t
    });
    t.get(id as usize).copied().unwrap_or(SCAN_FULL)
}

impl World {
    /// `PathFinder.getBlockingType(entity, x, y, z, bounds, canFloat, canOpenDoors, canWalkThroughDoors)` as a caller outside a
    /// search makes it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn pathfinder_blocking_type(&mut self, e: &EntityBase, x: i32, y: i32, z: i32, bounds: (i32, i32, i32), can_float: bool, can_open_doors: bool, can_walk_through_doors: bool) -> i32 {
        self.blocking_type_raw(e, (can_float, can_open_doors, can_walk_through_doors, false), x, y, z, bounds, &mut false)
    }

    /// One evaluation of `getBlockingType` inside a search (a memo miss): records the sections it reads when the search is recorded.
    #[inline]
    fn eval_cell(&mut self, e: &EntityBase, s: &mut Search, flags: (bool, bool, bool, bool), x: i32, y: i32, z: i32, bounds: (i32, i32, i32)) -> i32 {
        if s.rec {
            s.note_reads(x, y, z, bounds);
        }
        let mut impure = false;
        let t = self.blocking_type_raw(e, flags, x, y, z, bounds, &mut impure);
        s.impure |= impure;
        t
    }

    /// `getBlockingType` inside a search: answered from the search's memo when it has the cell.
    #[inline]
    fn blocking_type(&mut self, e: &EntityBase, s: &mut Search, x: i32, y: i32, z: i32, bounds: (i32, i32, i32)) -> i32 {
        let flags = (s.can_float, s.can_open_doors, s.can_walk_through_doors, s.can_pass_gates);
        if !s.memo.active {
            return self.eval_cell(e, s, flags, x, y, z, bounds);
        }
        let chunks = self.chunks.map().len();
        if chunks != s.memo.chunks {
            s.clear_memo();
            s.memo.chunks = chunks;
        }
        let Some((b, o)) = s.memo.slot(x, y, z) else {
            return self.eval_cell(e, s, flags, x, y, z, bounds);
        };
        let m = s.memo.bands[b].cells[o];
        if m != UNSET {
            debug_assert_eq!(m as i32, self.blocking_type_raw(e, flags, x, y, z, bounds, &mut false), "memoised blocking type at {x} {y} {z}");
            return m as i32;
        }
        let t = self.eval_cell(e, s, flags, x, y, z, bounds);
        // (the evaluation can load a chunk, which drops the memo; the cell is then re-made)
        if self.chunks.map().len() != s.memo.chunks {
            s.clear_memo();
            s.memo.chunks = self.chunks.map().len();
        } else {
            s.memo.bands[b].cells[o] = t as i8;
        }
        t
    }

    /// `PathFinder.getBlockingType`: 0 blocked, 1 open, 2 open with water / a trapdoor, -1 water when floating, -2
    /// lava, -3 rails (from off rails) / fences / gates / walls, -4 a closed trapdoor.
    /// `impure` is set when the answer read the entity's own cell (rails) or state (`is_in_lava`), which a stored path search cannot reuse.
    fn blocking_type_raw(&mut self, e: &EntityBase, flags: (bool, bool, bool, bool), x: i32, y: i32, z: i32, bounds: (i32, i32, i32), impure: &mut bool) -> i32 {
        let (can_float, can_open_doors, can_walk_through_doors, can_pass_gates) = flags;
        let mut wet = false;
        for bx in x..x + bounds.0 {
            for by in y..y + bounds.1 {
                for bz in z..z + bounds.2 {
                    let id = self.get_block(bx, by, bz);
                    if id <= 0 {
                        continue;
                    }
                    // a wither rose (`bp_wither_rose`; modern gives it a damage path type that mobs avoid): a cell with one in it is blocked like a fence is (-3: no
                    // stepping up onto it either, which would send the mob through the plant)
                    if id == 204 && self.backports.is(mc_backports::Feature::WitherRose) {
                        return -3;
                    }
                    match scan_class(id) {
                        SCAN_PASS => continue,
                        SCAN_STOP => return 0,
                        _ => {}
                    }
                    if id == 96 {
                        wet = true;
                    } else if id != 8 && id != 9 {
                        if !can_walk_through_doors && id == 64 {
                            return 0;
                        }
                    } else {
                        if can_float {
                            return -1;
                        }
                        wet = true;
                    }
                    let b = block::by_id(id).expect("registered");
                    let rt = b.render_type;
                    if rt == 9 {
                        *impure = true;
                        let (ex, ey, ez) = (floor_d(e.x), floor_d(e.y), floor_d(e.z));
                        let r0 = self.get_block(ex, ey, ez);
                        let r1 = self.get_block(ex, ey - 1, ez);
                        let rt0 = if r0 > 0 { block::by_id(r0).expect("registered").render_type } else { -1 };
                        let rt1 = if r1 > 0 { block::by_id(r1).expect("registered").render_type } else { -1 };
                        if rt0 != 9 && rt1 != 9 {
                            return -3;
                        }
                    } else if !can_walk_through(self, id, bx, by, bz) && (!can_open_doors || id != 64) && !(can_pass_gates && id == 107) {
                        if rt == 11 || id == 107 || rt == 32 {
                            return -3;
                        }
                        if id == 96 {
                            return -4;
                        }
                        if b.material != Material::Lava {
                            return 0;
                        }
                        *impure = true;
                        if !self.is_in_lava(e) {
                            return -2;
                        }
                    }
                }
            }
        }
        if wet {
            2
        } else {
            1
        }
    }

    /// `PathFinder.getValidNode` inside a search: a cell is asked by up to four nodes, and the answer (a node of the search,
    /// made by hash) depends only on the memoised blocking types, the flags and `safe_fall` (fixed per search), so a repeat
    /// returns the first answer. The nodes the first evaluation made stay in the map, a repeat would make none.
    #[inline]
    #[allow(clippy::too_many_arguments)]
    fn valid_node(&mut self, e: &EntityBase, s: &mut Search, x: i32, y: i32, z: i32, bounds: (i32, i32, i32), up: i32, safe_fall: i32) -> Option<usize> {
        if !s.memo.active || !(0..=1).contains(&up) {
            return self.valid_node_raw(e, s, x, y, z, bounds, up, safe_fall);
        }
        let chunks = self.chunks.map().len();
        if chunks != s.memo.chunks {
            s.clear_memo();
            s.memo.chunks = chunks;
        }
        let Some((b, o)) = s.memo.slot(x, y, z) else {
            return self.valid_node_raw(e, s, x, y, z, bounds, up, safe_fall);
        };
        let m = s.memo.bands[b].vn[o][up as usize];
        if m != VN_UNSET {
            let r = if m == VN_NONE { None } else { Some(m as usize) };
            debug_assert_eq!(r, self.valid_node_raw(e, s, x, y, z, bounds, up, safe_fall), "memoised valid node at {x} {y} {z} up {up}");
            return r;
        }
        let gen = s.memo.gen;
        let r = self.valid_node_raw(e, s, x, y, z, bounds, up, safe_fall);
        // (a chunk load inside the evaluation dropped the memo: the band index is stale, nothing is stored)
        if s.memo.gen == gen && self.chunks.map().len() == s.memo.chunks {
            s.memo.bands[b].vn[o][up as usize] = r.map_or(VN_NONE, |i| i as u32);
        }
        r
    }

    /// `PathFinder.getValidNode`.
    #[allow(clippy::too_many_arguments)]
    fn valid_node_raw(&mut self, e: &EntityBase, s: &mut Search, x: i32, mut y: i32, z: i32, bounds: (i32, i32, i32), up: i32, safe_fall: i32) -> Option<usize> {
        let mut n = None;
        let t = self.blocking_type(e, s, x, y, z, bounds);
        if t == 2 {
            return Some(s.node(x, y, z));
        }
        if t == 1 {
            n = Some(s.node(x, y, z));
        }
        if n.is_none() && up > 0 && t != -3 && t != -4 && self.blocking_type(e, s, x, y + up, z, bounds) == 1 {
            n = Some(s.node(x, y + up, z));
            y += up;
        }
        if n.is_some() {
            let mut fallen = 0;
            let mut below = 0;
            while y > self.bounds.min_y {
                below = self.blocking_type(e, s, x, y - 1, z, bounds);
                if s.can_float && below == -1 {
                    return None;
                }
                if below != 1 {
                    break;
                }
                let f = fallen;
                fallen += 1;
                if f >= safe_fall {
                    return None;
                }
                y -= 1;
                if y > self.bounds.min_y {
                    n = Some(s.node(x, y, z));
                }
            }
            if below == -2 {
                return None;
            }
        }
        n
    }

    /// `PathFinder.findPath(entity, x + 0.5F, y + 0.5F, z + 0.5F, range)` via `World.findPath(entity, x, y, z, range,
    /// ...)`.
    pub(super) fn find_path_to(&mut self, e: &EntityBase, in_water: bool, nav: &Navigation, x: i32, y: i32, z: i32, range: f32, safe_fall: i32) -> Option<Path> {
        let target = ((x as f32 + 0.5f32) as f64, (y as f32 + 0.5f32) as f64, (z as f32 + 0.5f32) as f64);
        self.find_path(e, in_water, nav, target, (range + 8.0f32) as i32, range, safe_fall)
    }

    /// `PathFinder.findPath(entity, target, range)` via `World.findPath(entity, target, range, ...)`: to the target's x,
    /// box bottom, z; the region reaches `range + 16` around the entity (its y + 1).
    pub(super) fn find_path_to_entity(&mut self, e: &EntityBase, in_water: bool, nav: &Navigation, target: (f64, f64, f64), range: f32, safe_fall: i32) -> Option<Path> {
        self.find_path(e, in_water, nav, target, (range + 16.0f32) as i32, range, safe_fall)
    }

    #[allow(clippy::too_many_arguments)]
    fn find_path(&mut self, e: &EntityBase, in_water: bool, nav: &Navigation, target: (f64, f64, f64), r: i32, range: f32, safe_fall: i32) -> Option<Path> {
        let path = self.find_path_gates(e, in_water, nav, target, r, range, safe_fall, nav.can_pass_gates);
        if !nav.can_pass_gates {
            return path;
        }
        // VOX AI-7: a closed gate costs a walk `GATE_DETOUR` blocks: a path through one is dropped for the way round when that reaches the same cell and is
        // at most that much longer (a pen or a field is not a shortcut)
        let Some(p) = path.as_ref() else { return path };
        let through = p.nodes.iter().any(|&(x, y, z)| self.get_block(x, y, z) == 107 && self.get_block_metadata(x, y, z) & 4 == 0);
        if !through {
            return path;
        }
        match self.find_path_gates(e, in_water, nav, target, r, range, safe_fall, false) {
            Some(round) if round.nodes.last() == p.nodes.last() && round.nodes.len() <= p.nodes.len() + GATE_DETOUR => Some(round),
            _ => path,
        }
    }

    /// `find_path` with the gate ability given (`gates`) instead of read from the navigation.
    #[allow(clippy::too_many_arguments)]
    fn find_path_gates(&mut self, e: &EntityBase, in_water: bool, nav: &Navigation, target: (f64, f64, f64), r: i32, range: f32, safe_fall: i32, gates: bool) -> Option<Path> {
        // the WorldRegion: vanilla loads (generates) chunks it reaches
        let (ex, ez) = (floor_d(e.x), floor_d(e.z));
        for cx in (ex - r) >> 4..=(ex + r) >> 4 {
            for cz in (ez - r) >> 4..=(ez + r) >> 4 {
                // (ChunkCache's constructor: getChunkAt loads or generates the chunk)
                if !self.is_chunk_loaded_at(cx, cz) {
                    self.chunk_at(cx, cz);
                }
            }
        }
        let (tx, ty, tz) = target;
        let rows = (self.bounds.min_y, self.bounds.max_y);
        let in_water_start = nav.can_swim && in_water;
        let start_y = if in_water_start {
            let mut y = self.path_trunc(e.shape.min_y);
            let mut id = self.get_block(floor_d(e.x), y, floor_d(e.z));
            while id == 8 || id == 9 {
                y += 1;
                id = self.get_block(floor_d(e.x), y, floor_d(e.z));
            }
            y
        } else {
            floor_d(e.shape.min_y + 0.5)
        };
        let start_cell = (floor_d(e.shape.min_x), start_y, floor_d(e.shape.min_z));
        let half = (e.width / 2.0f32) as f64;
        let target_cell = (floor_d(tx - half), floor_d(ty), floor_d(tz - half));
        let bounds = (
            crate::math_helper::floor_f(e.width + 1.0f32),
            crate::math_helper::floor_f(e.height + 1.0f32),
            crate::math_helper::floor_f(e.width + 1.0f32),
        );
        // SRV-FARM: the result is a function of this key and the blocks read (`path_memo`); the chunk loads above are made either way
        let key = MemoKey {
            start: start_cell,
            target: target_cell,
            bounds,
            flags: (nav.can_float && !in_water_start) as u8 | (nav.can_open_doors as u8) << 1 | (nav.can_walk_through_doors as u8) << 2 | (gates as u8) << 3,
            range: range.to_bits(),
            safe_fall,
            budget: self.path_budget,
        };
        let mut record = None;
        let mut hit = None;
        // (DMD-AI: the approach point reads blocks along sight lines the memo does not track: such a search is never memoised)
        if let Some(d) = self.path_dmd.as_mut() {
            d.goal = (tx, ty, tz);
        }
        if self.path_memo.enabled && self.path_dmd.is_none() {
            match self.path_memo_probe(&key) {
                Probe::Hit(p) => {
                    if self.path_memo.record_hits {
                        self.path_memo.hit = Some(MemoHit { entity: e.id, slot: key.hash(), serial: self.path_memo.hit_serial, start: key.start, target: key.target, has_path: p.is_some() });
                    }
                    if !self.path_memo.verify {
                        return p;
                    }
                    hit = Some(p);
                }
                Probe::Record(h) => record = Some(h),
                Probe::Skip => {}
            }
        }
        let chunks_before = self.chunks.map().len();
        let mut s = self.path_search.take().unwrap_or_default();
        s.reset(nav.can_float, nav.can_open_doors, nav.can_walk_through_doors, rows);
        s.can_pass_gates = gates;
        s.rec = record.is_some();
        let saved_float = s.can_float;
        if in_water_start {
            s.can_float = false;
        }
        let start = s.node(start_cell.0, start_cell.1, start_cell.2);
        let target = s.node(target_cell.0, target_cell.1, target_cell.2);
        if s.use_memo {
            // every node but the start is within `range` of the target; the window reaches one more block each way
            // (the neighbour cells) and the bounds' reads are inside the evaluation, not memoised
            let (t_x, t_z) = (s.nodes[target].x, s.nodes[target].z);
            let half = if range.is_finite() && range < 96.0 { range.ceil() as i32 + 3 } else { 1000 };
            s.begin_memo(t_x, t_z, half, self.chunks.map().len());
        }
        let path = self.build_path(e, &mut s, start, target, bounds, range, safe_fall);
        s.can_float = saved_float;
        if let Some(h) = record {
            self.path_memo_store(h, &key, &mut s, chunks_before, &path);
        }
        self.path_search = Some(s);
        if let Some(expected) = hit {
            assert_eq!(expected, path, "SRV-FARM: a memoised path differs from a fresh search ({key:?})");
        }
        path
    }

    /// The A* search of `PathFinder.buildPath`.
    #[allow(clippy::too_many_arguments)]
    fn build_path(&mut self, e: &EntityBase, s: &mut Search, start: usize, target: usize, bounds: (i32, i32, i32), range: f32, safe_fall: i32) -> Option<Path> {
        s.nodes[start].from_start = 0.0;
        let d = sq_dist(&s.nodes[start], &s.nodes[target]);
        s.nodes[start].weight = d;
        s.heap.clear();
        s.insert(start);
        let mut closest = start;
        let mut closest_d = d;
        // DEEP-HUNT: a hunter's search stops after `path_budget` expansions and answers with the node closest to the target so far (0: no limit)
        let mut budget = self.path_budget;
        while !s.heap.is_empty() {
            if self.path_budget != 0 {
                if budget == 0 {
                    break;
                }
                budget -= 1;
            }
            let cur = s.pop();
            #[cfg(test)]
            {
                let n = &s.nodes[cur];
                s.trace.push((n.x, n.y, n.z));
            }
            {
                let (a, b) = (&s.nodes[cur], &s.nodes[target]);
                // (the hash is a function of the cell)
                if a.x == b.x && a.y == b.y && a.z == b.z {
                    return Some(Self::path_from(s, target));
                }
            }
            let cur_d = sq_dist(&s.nodes[cur], &s.nodes[target]);
            if cur_d < closest_d {
                closest = cur;
                closest_d = cur_d;
            }
            s.nodes[cur].visited = true;
            let (neighbors, count) = self.neighbors(e, s, cur, bounds, target, range, safe_fall);
            for &n in &neighbors[..count] {
                let g = s.nodes[cur].from_start + sq_dist(&s.nodes[cur], &s.nodes[n]);
                if !(s.nodes[n].heap_index >= 0) || g < s.nodes[n].from_start {
                    s.nodes[n].prev = cur as u32;
                    s.nodes[n].from_start = g;
                    let h = sq_dist(&s.nodes[n], &s.nodes[target]);
                    let w = g + h;
                    if s.nodes[n].heap_index >= 0 {
                        s.set_weight(n, w);
                    } else {
                        s.nodes[n].weight = w;
                        s.insert(n);
                    }
                }
            }
        }
        if let Some(d) = self.path_dmd {
            closest = self.dmd_approach(s, d, start, target);
        }
        if closest == start {
            None
        } else {
            Some(Self::path_from(s, closest))
        }
    }

    /// DMD-AI approach point: of the nodes the search expanded, the one that scores best by horizontal distance + 2 x vertical distance to the
    /// target (node-index order breaks ties); up to `sight` of the best ones, at least two blocks apart, are ray-traced body-high to the
    /// target, and the first with a clear line wins (else the best by score). A 3-high mob thus waits at the mouth of a nook, not on its roof.
    fn dmd_approach(&mut self, s: &Search, d: DmdSearch, start: usize, target: usize) -> usize {
        let t = &s.nodes[target];
        let (tx, ty, tz) = (t.x as f64 + 0.5, t.y as f64, t.z as f64 + 0.5);
        let mut cands: Vec<(u64, u32)> = Vec::new();
        for (i, n) in s.nodes.iter().enumerate() {
            if n.visited || i == start {
                let (dx, dz) = (n.x as f64 + 0.5 - tx, n.z as f64 + 0.5 - tz);
                let score = (dx * dx + dz * dz).sqrt() + 2.0 * (n.y as f64 - ty).abs();
                cands.push((score.to_bits(), i as u32));
            }
        }
        // (a non-negative f64 orders like its bits)
        cands.sort_unstable();
        let Some(&(_, best)) = cands.first() else { return start };
        let mut checked: Vec<usize> = Vec::new();
        for &(_, i) in &cands {
            if checked.len() >= d.sight as usize {
                break;
            }
            let n = &s.nodes[i as usize];
            if checked.iter().any(|&c| (s.nodes[c].x - n.x).abs() <= 2 && (s.nodes[c].z - n.z).abs() <= 2 && (s.nodes[c].y - n.y).abs() <= 2) {
                continue;
            }
            checked.push(i as usize);
            let from = (n.x as f64 + 0.5, n.y as f64 + 1.0, n.z as f64 + 0.5);
            let to = (d.goal.0, d.goal.1 + 1.0, d.goal.2);
            if self.ray_trace(from, to).is_none() {
                return i as usize;
            }
        }
        best as usize
    }

    /// `PathFinder.getNeighbors`: +z, -x, +x, -z, each within range of the target and not visited.
    #[allow(clippy::too_many_arguments)]
    fn neighbors(&mut self, e: &EntityBase, s: &mut Search, n: usize, bounds: (i32, i32, i32), target: usize, range: f32, safe_fall: i32) -> ([usize; 4], usize) {
        let (x, y, z) = (s.nodes[n].x, s.nodes[n].y, s.nodes[n].z);
        let up = if self.blocking_type(e, s, x, y + 1, z, bounds) == 1 { 1 } else { 0 };
        let a = self.valid_node(e, s, x, y, z + 1, bounds, up, safe_fall);
        let b = self.valid_node(e, s, x - 1, y, z, bounds, up, safe_fall);
        let c = self.valid_node(e, s, x + 1, y, z, bounds, up, safe_fall);
        let d = self.valid_node(e, s, x, y, z - 1, bounds, up, safe_fall);
        let mut out = [0usize; 4];
        let mut count = 0;
        let rb = range_bounds(range);
        for m in [a, b, c, d].into_iter().flatten() {
            let (mn, tn) = (&s.nodes[m], &s.nodes[target]);
            if mn.visited {
                continue;
            }
            let near = within_range(sq_dist(mn, tn), range, rb);
            if near {
                out[count] = m;
                count += 1;
            }
        }
        (out, count)
    }

    fn path_from(s: &Search, end: usize) -> Path {
        let mut nodes = Vec::new();
        let mut n = end as u32;
        while n != NO_PREV {
            let i = n as usize;
            nodes.push((s.nodes[i].x, s.nodes[i].y, s.nodes[i].z));
            n = s.nodes[i].prev;
        }
        nodes.reverse();
        let length = nodes.len() as i32;
        Path { nodes, current: 0, length }
    }

    /// Java's `(int) y` in the navigation (`getPathableYPos`, `moveTo`): truncates toward zero, as vanilla does over its rows 0..256. A world with
    /// rows below 0 (the Deep) floors instead, else a mob on the ground at y -50.0 would read its own y as -49 (`(int) -49.5`), one above
    /// every path node, and never advance along a path.
    #[inline]
    pub(super) fn path_trunc(&self, y: f64) -> i32 {
        if self.bounds.min_y < 0 {
            floor_d(y)
        } else {
            y as i32
        }
    }

    /// `PathNavigation.canUpdatePath`.
    pub(super) fn nav_can_update(&mut self, e: &EntityBase, l: &LivingBase, nav: &Navigation) -> bool {
        e.on_ground || nav.can_swim && (l.in_water || self.is_in_lava(e))
    }

    /// `PathNavigation.getSurfaceY`.
    fn nav_surface_y(&mut self, e: &EntityBase, l: &LivingBase, nav: &Navigation) -> i32 {
        if l.in_water && nav.can_swim {
            let mut y = self.path_trunc(e.shape.min_y);
            let mut id = self.get_block(floor_d(e.x), y, floor_d(e.z));
            let mut k = 0;
            while id == 8 || id == 9 {
                y += 1;
                id = self.get_block(floor_d(e.x), y, floor_d(e.z));
                k += 1;
                if k > 16 {
                    return self.path_trunc(e.shape.min_y);
                }
            }
            y
        } else {
            self.path_trunc(e.shape.min_y + 0.5)
        }
    }

    /// `PathNavigation.moveTo(x, y, z, speed)`.
    pub(super) fn nav_move_to(&mut self, e: &EntityBase, l: &LivingBase, nav: &mut Navigation, x: f64, y: f64, z: f64, speed: f64, safe_fall: i32) -> bool {
        let (px, py, pz) = (floor_d(x), self.path_trunc(y), floor_d(z));
        // findPath(double, double, double)
        let path = if !self.nav_can_update(e, l, nav) {
            None
        } else {
            let range = l.follow_range() as f32;
            self.find_path_to(e, l.in_water, nav, floor_d(px as f64), py, floor_d(pz as f64), range, safe_fall)
        };
        let Some(path) = path else {
            nav.path = None;
            return false;
        };
        if !nav.path.as_ref().is_some_and(|p| p.same_nodes(&path)) {
            nav.path = Some(path);
        }
        if nav.avoid_sunlight {
            self.nav_trim_path(e, nav);
        }
        if nav.path.as_ref().expect("set").length == 0 {
            return false;
        }
        nav.speed = speed;
        // (`getTempPos()`: a vector from the pool)
        self.vec3_pool.create_n(1);
        let sy = self.nav_surface_y(e, l, nav);
        nav.last_stuck_check_time = nav.ticks;
        nav.last_stuck_check_pos = (e.x, sy as f64, e.z);
        true
    }

    /// `PathNavigation.findPath(x, y, z)`: no path unless on the ground (or swimming); else the search to the block.
    pub(super) fn nav_find_path_xyz(&mut self, e: &EntityBase, l: &LivingBase, nav: &Navigation, x: f64, y: f64, z: f64, safe_fall: i32) -> Option<Path> {
        if !self.nav_can_update(e, l, nav) {
            return None;
        }
        let range = l.follow_range() as f32;
        self.find_path_to(e, l.in_water, nav, floor_d(x), self.path_trunc(y), floor_d(z), range, safe_fall)
    }

    /// `PathNavigation.moveTo(entity, speed)`: `findPath(entity)`; no path changes nothing (unlike `moveTo(x, y, z)`),
    /// else `moveAlong`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn nav_move_to_entity(&mut self, e: &EntityBase, l: &LivingBase, nav: &mut Navigation, target: (f64, f64, f64), speed: f64, safe_fall: i32) -> bool {
        let Some(path) = self.nav_find_path_entity(e, l, nav, target, safe_fall) else { return false };
        self.nav_move_along(e, l, nav, path, speed)
    }

    /// `PathNavigation.findPath(entity)`: no path unless on the ground (or swimming); else the search to the target's x,
    /// box bottom, z (`target`) within the follow range.
    pub(super) fn nav_find_path_entity(&mut self, e: &EntityBase, l: &LivingBase, nav: &Navigation, target: (f64, f64, f64), safe_fall: i32) -> Option<Path> {
        if !self.nav_can_update(e, l, nav) {
            return None;
        }
        let mut range = l.follow_range() as f32;
        if self.hunting {
            // DEEP-HUNT: a hunter looks further (and its search stops at a budget)
            range = range.max(super::deep_hunt::HUNT_PATH_RANGE);
        }
        self.find_path_to_entity(e, l.in_water, nav, target, range, safe_fall)
    }

    /// `PathNavigation.moveAlong(path, speed)` for a path that was found.
    pub(super) fn nav_move_along(&mut self, e: &EntityBase, l: &LivingBase, nav: &mut Navigation, path: Path, speed: f64) -> bool {
        if !nav.path.as_ref().is_some_and(|p| p.same_nodes(&path)) {
            nav.path = Some(path);
        }
        if nav.avoid_sunlight {
            self.nav_trim_path(e, nav);
        }
        if nav.path.as_ref().expect("set").length == 0 {
            return false;
        }
        nav.speed = speed;
        // (`getTempPos()`: a vector from the pool)
        self.vec3_pool.create_n(1);
        let sy = self.nav_surface_y(e, l, nav);
        nav.last_stuck_check_time = nav.ticks;
        nav.last_stuck_check_pos = (e.x, sy as f64, e.z);
        true
    }

    /// `PathNavigation.trimPath`: out of the sky, the path is cut before (`truncate(i - 1)`) its first node under the
    /// open sky.
    fn nav_trim_path(&mut self, e: &EntityBase, nav: &mut Navigation) {
        if !self.has_sky_access(floor_d(e.x), self.path_trunc(e.shape.min_y + 0.5), floor_d(e.z)) {
            let p = nav.path.as_mut().expect("set");
            for i in 0..p.len() {
                let (x, y, z) = p.nodes[i];
                if self.has_sky_access(x, y, z) {
                    p.length = i as i32 - 1;
                    return;
                }
            }
        }
    }

    /// `PathNavigation.tick`: the path updated (on the ground or swimming), then the movement control aimed at the
    /// current node.
    pub(super) fn nav_tick(&mut self, e: &EntityBase, l: &LivingBase, nav: &mut Navigation, mv: &mut MoveControl) {
        nav.ticks += 1;
        if nav.is_done() {
            return;
        }
        if self.nav_can_update(e, l, nav) {
            self.nav_update_path(e, l, nav);
        }
        if !nav.is_done() {
            // (`path.getCurrentPos(mob)`)
            self.vec3_pool.create_n(1);
            let p = nav.path.as_ref().expect("not done");
            let (x, y, z) = p.pos(e.width, p.current);
            mv.x = x;
            mv.y = y;
            mv.z = z;
            mv.speed = nav.speed;
            mv.moving = true;
        }
    }

    /// `PathNavigation.updatePath`.
    fn nav_update_path(&mut self, e: &EntityBase, l: &LivingBase, nav: &mut Navigation) {
        // (`getTempPos()`, and a `path.getPos` in each step of the two loops below)
        self.vec3_pool.create_n(1);
        let sy = self.nav_surface_y(e, l, nav);
        let from = (e.x, sy as f64, e.z);
        let path = nav.path.as_mut().expect("not done");
        let mut end = path.len();
        for i in path.current..path.len() {
            if path.nodes[i].1 != from.1 as i32 {
                end = i;
                break;
            }
        }
        let w2 = e.width * e.width;
        for i in path.current..end {
            self.vec3_pool.create_n(1);
            let p = path.pos(e.width, i);
            let (dx, dy, dz) = (p.0 - from.0, p.1 - from.1, p.2 - from.2);
            if dx * dx + dy * dy + dz * dz < w2 as f64 {
                path.current = i + 1;
            }
        }
        let w = crate::math_helper::ceil_f(e.width);
        let h = e.height as i32 + 1;
        let path_snapshot = path.clone();
        let mut i = end as i64 - 1;
        while i >= path_snapshot.current as i64 {
            self.vec3_pool.create_n(1);
            let to = path_snapshot.pos(e.width, i as usize);
            if self.can_move_directly(l, from, to, w, h, w) {
                nav.path.as_mut().expect("set").current = i as usize;
                break;
            }
            i -= 1;
        }
        if nav.ticks - nav.last_stuck_check_time > 100 {
            let s = nav.last_stuck_check_pos;
            let (dx, dy, dz) = (from.0 - s.0, from.1 - s.1, from.2 - s.2);
            if dx * dx + dy * dy + dz * dz < 2.25 {
                nav.path = None;
            }
            nav.last_stuck_check_time = nav.ticks;
            nav.last_stuck_check_pos = from;
        }
    }

    /// What `nav_move_along` does to the stuck check (DORMANT-MOBS: a mob asleep while it chases keeps its path as the re-searches of the melee goal would).
    pub(super) fn nav_refresh_stuck(&mut self, e: &EntityBase, l: &LivingBase, nav: &mut Navigation) {
        let sy = self.nav_surface_y(e, l, nav);
        nav.last_stuck_check_time = nav.ticks;
        nav.last_stuck_check_pos = (e.x, sy as f64, e.z);
    }

    /// `PathNavigation.canMoveDirectly`: a 2D walk through the columns between, each `canWalkOn`.
    fn can_move_directly(&mut self, l: &LivingBase, from: (f64, f64, f64), to: (f64, f64, f64), width: i32, height: i32, depth: i32) -> bool {
        let mut cx = floor_d(from.0);
        let mut cz = floor_d(from.2);
        let dx = to.0 - from.0;
        let dz = to.2 - from.2;
        let d2 = dx * dx + dz * dz;
        if d2 < 1.0e-8 {
            return false;
        }
        let inv = 1.0 / d2.sqrt();
        let nx = dx * inv;
        let nz = dz * inv;
        let w2 = width + 2;
        let d2b = depth + 2;
        if !self.can_walk_on(l, cx, from.1 as i32, cz, w2, height, d2b, from, nx, nz) {
            return false;
        }
        let width = w2 - 2;
        let depth = d2b - 2;
        let step_x = 1.0 / nx.abs();
        let step_z = 1.0 / nz.abs();
        let mut ox = cx as f64 - from.0;
        let mut oz = cz as f64 - from.2;
        if nx >= 0.0 {
            ox += 1.0;
        }
        if nz >= 0.0 {
            oz += 1.0;
        }
        let mut tx = ox / nx;
        let mut tz = oz / nz;
        let sx = if nx < 0.0 { -1 } else { 1 };
        let sz = if nz < 0.0 { -1 } else { 1 };
        let ex = floor_d(to.0);
        let ez = floor_d(to.2);
        let mut rx = ex - cx;
        let mut rz = ez - cz;
        while rx * sx > 0 || rz * sz > 0 {
            if tx < tz {
                tx += step_x;
                cx += sx;
                rx = ex - cx;
            } else {
                tz += step_z;
                cz += sz;
                rz = ez - cz;
            }
            if !self.can_walk_on(l, cx, from.1 as i32, cz, width, height, depth, from, nx, nz) {
                return false;
            }
        }
        true
    }

    /// `PathNavigation.canWalkOn`: the columns ahead of the walker free above (`canWalkAbove`) and standing on a
    /// block that is not lava, nor water unless the walker is in water.
    #[allow(clippy::too_many_arguments)]
    fn can_walk_on(&mut self, l: &LivingBase, x: i32, y: i32, z: i32, width: i32, height: i32, depth: i32, pos: (f64, f64, f64), nx: f64, nz: f64) -> bool {
        let x0 = x - width / 2;
        let z0 = z - depth / 2;
        if !self.can_walk_above(x0, y, z0, width, height, depth, pos, nx, nz) {
            return false;
        }
        for bx in x0..x0 + width {
            for bz in z0..z0 + depth {
                let ox = bx as f64 + 0.5 - pos.0;
                let oz = bz as f64 + 0.5 - pos.2;
                if !(ox * nx + oz * nz < 0.0) {
                    let id = self.get_block(bx, y - 1, bz);
                    if id <= 0 {
                        return false;
                    }
                    let m = block::by_id(id).expect("registered").material;
                    if m == Material::Water && !l.in_water {
                        return false;
                    }
                    if m == Material::Lava {
                        return false;
                    }
                }
            }
        }
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn can_walk_above(&mut self, x: i32, y: i32, z: i32, width: i32, height: i32, depth: i32, pos: (f64, f64, f64), nx: f64, nz: f64) -> bool {
        for bx in x..x + width {
            for by in y..y + height {
                for bz in z..z + depth {
                    let ox = bx as f64 + 0.5 - pos.0;
                    let oz = bz as f64 + 0.5 - pos.2;
                    if !(ox * nx + oz * nz < 0.0) {
                        let id = self.get_block(bx, by, bz);
                        if id > 0 && !can_walk_through(self, id, bx, by, bz) {
                            return false;
                        }
                    }
                }
            }
        }
        true
    }

    /// `TargetFinder.getTarget(mob, h, v)` (no village, no start offset): 10 random positions, the most favoured.
    pub(super) fn target_finder(&mut self, e: &EntityBase, l: &LivingBase, h: i32, v: i32, favor: impl Fn(&mut World, i32, i32, i32) -> f32) -> Option<(i32, i32, i32)> {
        self.target_finder_ext(e, l, None, h, v, None, favor)
    }

    /// `TargetFinder.getTarget(mob, h, v, startOffset)` with the mob's village restriction (`restriction`: the villager's
    /// state; None: unrestricted) and the start offset (`getTargetAwayFromPosition`: the position less the mob's;
    /// `getTargetAwayFromEntity`: the mob's less the entity's): positions behind the offset are skipped (after their
    /// draws).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn target_finder_ext(
        &mut self,
        e: &EntityBase,
        l: &LivingBase,
        restriction: Option<&crate::village::VillagerState>,
        h: i32,
        v: i32,
        start_offset: Option<(f64, f64, f64)>,
        favor: impl Fn(&mut World, i32, i32, i32) -> f32,
    ) -> Option<(i32, i32, i32)> {
        let r = &l.random;
        let mut found = None;
        let mut best = -99999.0f32;
        let restricted = match restriction {
            Some(vs) if vs.in_village() => {
                let d = (crate::village::vec3i_squared_distance(vs.home, floor_d(e.x), floor_d(e.y), floor_d(e.z)) + 4.0f32) as f64;
                let r = (vs.home_radius + h as f32) as f64;
                d < r * r
            }
            _ => false,
        };
        for _ in 0..10 {
            let dx = r.next_int_bounded(2 * h) - h;
            let dy = r.next_int_bounded(2 * v) - v;
            let dz = r.next_int_bounded(2 * h) - h;
            if start_offset.is_none_or(|so| !(dx as f64 * so.0 + dz as f64 * so.2 < 0.0)) {
                let x = dx + floor_d(e.x);
                let y = dy + floor_d(e.y);
                let z = dz + floor_d(e.z);
                if !restricted || restriction.is_some_and(|vs| vs.is_valid_goal_target(x, y, z)) {
                    let f = favor(self, x, y, z);
                    if f > best {
                        best = f;
                        found = Some((x, y, z));
                    }
                }
            }
        }
        // (`getVec3dPool().create(x, y, z)` of the position found)
        if found.is_some() {
            self.vec3_pool.create_n(1);
        }
        found
    }

    /// `MovementControl.tick`: no forward speed unless moving; then the yaw turned at most 30 towards the target, the
    /// speed (`speed * movementSpeed`, also the forward speed) and a jump if the target is above and near.
    pub(super) fn move_control_tick(e: &mut EntityBase, l: &mut LivingBase, mv: &mut MoveControl, movement_speed: f64, jump: &mut bool) {
        l.forward_speed = 0.0;
        if !mv.moving {
            return;
        }
        mv.moving = false;
        let feet = floor_d(e.shape.min_y + 0.5);
        let dx = mv.x - e.x;
        let dz = mv.z - e.z;
        let dy = mv.y - feet as f64;
        let d2 = dx * dx + dy * dy + dz * dz;
        if !(d2 < 2.5000003e-7f32 as f64) {
            let target = (mc_jvm::strict_trig::atan2(dz, dx) * 180.0 / (std::f32::consts::PI as f64)) as f32 - 90.0f32;
            e.yaw = super::mobs::clamp_and_wrap(e.yaw, target, 30.0);
            let s = (mv.speed * movement_speed) as f32;
            l.speed = s;
            l.forward_speed = s;
            if dy > 0.0 && dx * dx + dz * dz < 1.0 {
                *jump = true;
            }
        }
    }

    /// `LookControl.tick`: pitch 0; aimed at the look target (yaw / pitch at most the speeds) or the head turned back
    /// towards the body by 10; while a path is followed, the head stays within 75 of the body.
    pub(super) fn look_control_tick(e: &EntityBase, l: &mut LivingBase, look: &mut LookControl, nav_done: bool) {
        l.pitch = 0.0;
        if look.active {
            look.active = false;
            let dx = look.x - e.x;
            let dy = look.y - (e.y + l.eye_height(e) as f64);
            let dz = look.z - e.z;
            let h = crate::math_helper::sqrt_d(dx * dx + dz * dz) as f64;
            let pi = std::f32::consts::PI as f64;
            let yaw = (mc_jvm::strict_trig::atan2(dz, dx) * 180.0 / pi) as f32 - 90.0f32;
            let pitch = (-(mc_jvm::strict_trig::atan2(dy, h) * 180.0 / pi)) as f32;
            l.pitch = super::mobs::clamp_and_wrap(l.pitch, pitch, look.pitch_speed);
            l.head_yaw = super::mobs::clamp_and_wrap(l.head_yaw, yaw, look.yaw_speed);
        } else {
            l.head_yaw = super::mobs::clamp_and_wrap(l.head_yaw, l.body_yaw, 10.0);
        }
        let d = wrap_degrees_f(l.head_yaw - l.body_yaw);
        if !nav_done {
            if d < -75.0f32 {
                l.head_yaw = l.body_yaw - 75.0f32;
            }
            if d > 75.0f32 {
                l.head_yaw = l.body_yaw + 75.0f32;
            }
        }
    }
}

#[cfg(test)]
mod path_ref;
#[cfg(test)]
mod sp12_tests;
#[cfg(test)]
mod path_memo_tests;
#[cfg(test)]
mod bp_rose_tests;
#[cfg(test)]
mod path_memo_deep_tests;
#[cfg(test)]
mod wg_d3_tests;
#[cfg(test)]
mod deep_tests;
