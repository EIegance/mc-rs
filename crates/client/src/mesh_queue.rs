//! The render chunks' dirty bookkeeping of `WorldRenderer` (D181), without the GL side: which sections need a new mesh and
//! in which order they are compiled.
//!
//! - `markDirty(minX, minY, minZ, maxX, maxY, maxZ)`: every render chunk the box touches is marked dirty (once: a dirty one is
//!   not added again). `notifyBlockChanged` / `notifyLightChanged` mark the 3 x 3 x 3 box round the position,
//!   `notifyRegionChanged` the region grown by one. The Y index wraps modulo 16 (`chunkCountY`), so a box reaching below 0 marks
//!   section 15 and one above 255 marks section 0 (vanilla's `%`). Horizontally the original's window is a torus of
//!   `chunkCountX` slots; here sections are keyed by their absolute position (the whole loaded area is kept compiled), so
//!   there is no aliasing.
//! - `cullChunks`: a render chunk that is not empty is re-tested against the frustum every frame while visible, and one that
//!   is not visible only every 16th frame (its slot index staggers them).
//! - `compileChunks(camera, force)`: every dirty chunk within 16 blocks (squared distance to the centre at most 256, in `float`)
//!   is compiled in the call, nearest first among the visible ones; of the farther ones only the single best one by
//!   `DirtyChunkSorter` (a visible one before any invisible one, then the nearer, then the lower `id`) is. The call reports
//!   whether the dirty list is empty afterwards.

// (position hashing: these sets and maps are only looked up, never iterated - the order lives in `list`)
use mc_core::pos_hash::{PosMap as HashMap, PosSet as HashSet};

/// A section: chunk x, section y (0..16), chunk z.
pub type Key = (i32, i32, i32);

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

impl State {
    /// `RenderChunk.isEmpty`.
    fn is_empty(&self) -> bool {
        self.compiled && self.layers_empty
    }
}

pub struct MeshQueue {
    /// `chunkCountX` (= `chunkCountZ`).
    count: i32,
    /// `dirtyChunks` (in insertion order) and the render chunks' `dirty` flags.
    list: Vec<Key>,
    dirty: HashSet<Key>,
    /// The flags by column, one per section y (a column's entry holds the defaults until a section is touched: the same as absent).
    state: HashMap<(i32, i32), [State; 16]>,
    /// `cullStep`.
    cull_step: i32,
    /// The performance layer's hint (`mesh_ahead`): every section marked since the last `take_touched`, dirty already
    /// or not; None: not kept.
    touched: Option<Vec<Key>>,
}

/// The bounds `RenderChunk.setOrigin` computes: the section grown by 6 blocks (`float` 6.0).
pub fn bounds(key: Key) -> ([f64; 3], [f64; 3]) {
    let (x, y, z) = (key.0 * 16, key.1 * 16, key.2 * 16);
    ([(x as f32 - 6.0) as f64, (y as f32 - 6.0) as f64, (z as f32 - 6.0) as f64], [(x as f32 + 22.0) as f64, (y as f32 + 22.0) as f64, (z as f32 + 22.0) as f64])
}

impl MeshQueue {
    pub fn new(chunk_count: i32) -> Self {
        Self { count: chunk_count, list: Vec::new(), dirty: HashSet::default(), state: HashMap::default(), cull_step: 0, touched: None }
    }

    /// `WorldRenderer.reload()`: no render chunk is dirty or compiled; the caller marks the ones that exist.
    pub fn reload(&mut self, chunk_count: i32) {
        self.count = chunk_count;
        self.list.clear();
        self.dirty.clear();
        self.state.clear();
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    #[cfg(test)]
    pub fn is_dirty(&self, key: Key) -> bool {
        self.dirty.contains(&key)
    }

    pub fn is_visible(&self, key: Key) -> bool {
        self.state.get(&(key.0, key.2)).is_none_or(|c| c[key.1 as usize].visible)
    }

    /// Marks one render chunk dirty unless it is.
    fn add(&mut self, key: Key) {
        if let Some(t) = self.touched.as_mut() {
            t.push(key);
        }
        if self.dirty.insert(key) {
            self.list.push(key);
        }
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
        let mut v: Vec<(bool, f32, i32, Key)> = self.list.iter().map(|&k| (!self.is_visible(k), Self::squared_distance(k, cam), self.chunk_id(k), k)).collect();
        let cmp = |a: &(bool, f32, i32, Key), b: &(bool, f32, i32, Key)| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2));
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
        for x in x0..=x1 {
            for y in y0..=y1 {
                // (`var15 % chunkCountY`, made positive)
                let sy = y.rem_euclid(16);
                for z in z0..=z1 {
                    self.add((x, sy, z));
                }
            }
        }
    }

    /// `notifyBlockChanged` / `notifyLightChanged`.
    pub fn notify_position(&mut self, x: i32, y: i32, z: i32) {
        self.mark_box((x - 1, y - 1, z - 1), (x + 1, y + 1, z + 1));
    }

    /// `notifyRegionChanged`.
    pub fn notify_region(&mut self, min: (i32, i32, i32), max: (i32, i32, i32)) {
        self.mark_box((min.0 - 1, min.1 - 1, min.2 - 1), (max.0 + 1, max.1 + 1, max.2 + 1));
    }

    /// A chunk column appeared (the client's `Packet51MapChunk` handler: `notifyRegionChanged(cx << 4, 0, cz << 4, +15, 256, +15)`).
    pub fn notify_chunk(&mut self, cx: i32, cz: i32) {
        self.notify_region((cx * 16, 0, cz * 16), (cx * 16 + 15, 256, cz * 16 + 15));
    }

    /// A render chunk made dirty directly (a section of a loaded chunk after a reload).
    pub fn mark_section(&mut self, key: Key) {
        self.add(key);
    }

    /// `x`, `y`, `z` of the slot a section lives in: its position modulo the window.
    fn slot(&self, key: Key) -> (i32, i32, i32) {
        (key.0.rem_euclid(self.count), key.1, key.2.rem_euclid(self.count))
    }

    /// `RenderChunk.id`: assigned in `reload`'s loop order (x, then y, then z).
    pub fn chunk_id(&self, key: Key) -> i32 {
        let (x, y, z) = self.slot(key);
        (x * 16 + y) * self.count + z
    }

    /// `WorldRenderer.cullChunks`: `visible_in` tests a section's bounds (relative to nothing: the callback does the offset).
    pub fn cull(&mut self, sections: impl Iterator<Item = Key>, mut visible_in: impl FnMut(Key) -> bool) {
        let step = self.cull_step;
        let count = self.count;
        // (the sections of a column usually come one after another: its entry is looked up once for them)
        let mut column: Option<((i32, i32), &mut [State; 16])> = None;
        for key in sections {
            // the index into `WorldRenderer.chunks`: `(z * chunkCountY + y) * chunkCountX + x` of the slot
            let (x, y, z) = (key.0.rem_euclid(count), key.1, key.2.rem_euclid(count));
            let idx = (z * 16 + y) * count + x;
            let col = (key.0, key.2);
            let states = match column.take() {
                Some((c, s)) if c == col => s,
                _ => self.state.entry(col).or_default(),
            };
            let st = &mut states[key.1 as usize];
            if !st.is_empty() && (!st.visible || (idx.wrapping_add(step) & 15) == 0) {
                st.visible = visible_in(key);
            }
            column = Some((col, states));
        }
        self.cull_step = self.cull_step.wrapping_add(1);
    }

    /// A section was compiled: `RenderChunk.compile` sets `compiled` and the layers' emptiness.
    pub fn compiled(&mut self, key: Key, layers_empty: bool) {
        let st = &mut self.state.entry((key.0, key.2)).or_default()[key.1 as usize];
        st.compiled = true;
        st.layers_empty = layers_empty;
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
    pub fn take_next(&mut self, cam: (f64, f64, f64), force: bool) -> (Vec<Key>, bool) {
        let total = self.list.len();
        // the best far one so far with what `compare` reads of it (visible, distance, id), computed once per section
        let mut far: Option<(Key, bool, f32, i32)> = None;
        let mut near: Vec<Key> = Vec::new();
        for &key in &self.list {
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
        for k in &out {
            self.dirty.remove(k);
        }
        let taken: HashSet<Key> = out.iter().copied().collect();
        self.list.retain(|k| !taken.contains(k));
        (out, total == near_count + far_count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q() -> MeshQueue {
        // view distance 1: 64 << 2 = 256 blocks, 17 chunks
        MeshQueue::new(17)
    }

    fn sorted(mut v: Vec<Key>) -> Vec<Key> {
        v.sort();
        v
    }

    #[test]
    fn a_block_marks_the_whole_3x3x3_box() {
        let mut m = q();
        // inside a section: only that section
        m.notify_position(40, 70, 40);
        assert_eq!(sorted(m.list.clone()), vec![(2, 4, 2)]);
        // on a corner (local 0, 0, 0): the eight sections touching it, diagonals included
        let mut m = q();
        m.notify_position(32, 64, 32);
        assert_eq!(m.list.len(), 8);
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
        assert_eq!(m.list.len(), 8);
        assert!(m.is_dirty((3, 5, 3)) && m.is_dirty((2, 4, 2)) && m.is_dirty((3, 4, 2)) && m.is_dirty((2, 5, 3)));
        // negative coordinates floor
        let mut m = q();
        m.notify_position(-1, 72, -1);
        assert!(m.is_dirty((-1, 4, -1)) && m.is_dirty((0, 4, 0)) && m.is_dirty((-1, 4, 0)) && m.is_dirty((0, 4, -1)));
        assert_eq!(m.list.len(), 4);
    }

    #[test]
    fn the_y_index_wraps_like_vanillas_modulo() {
        let mut m = q();
        // y = 0 reaches y = -1: floor division gives section -1, which `% 16` maps to the top section
        m.notify_position(8, 0, 8);
        assert_eq!(sorted(m.list.clone()), vec![(0, 0, 0), (0, 15, 0)]);
        let mut m = q();
        m.notify_position(8, 255, 8);
        assert_eq!(sorted(m.list.clone()), vec![(0, 0, 0), (0, 15, 0)]);
    }

    #[test]
    fn a_dirty_section_is_not_added_twice() {
        let mut m = q();
        m.notify_position(8, 70, 8);
        m.notify_position(9, 70, 9);
        assert_eq!(m.len(), 1);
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
            for &key in &m.list {
                if MeshQueue::squared_distance(key, cam) > 256.0 && old.is_none_or(|o| m.compare(o, key, cam) <= 0) {
                    old = Some(key);
                }
            }
            let (out, _) = m.take_next(cam, false);
            let far = out.last().copied().filter(|&k| MeshQueue::squared_distance(k, cam) > 256.0);
            assert_eq!(far, old, "round {round}");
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
}
