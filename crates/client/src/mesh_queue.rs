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

// (position hashing: these sets and maps are only looked up, never iterated - the order lives in the columns' `seq`)
use mc_core::pos_hash::PosMap as HashMap;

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

/// The dirty sections of one chunk column: which (a bit per section y) and when each was marked.
struct Column {
    x: i32,
    z: i32,
    mask: u16,
    /// `seq` of the marking of each dirty section (its place in `dirtyChunks`).
    seq: [u64; 16],
}

/// How far (in columns) the far pick looks round the camera before it falls back to every column.
const RING_LIMIT: i32 = 12;

pub struct MeshQueue {
    /// `chunkCountX` (= `chunkCountZ`).
    count: i32,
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
        Self {
            count: chunk_count,
            cols: Vec::new(),
            col_index: HashMap::default(),
            dirty_count: 0,
            next_seq: 0,
            #[cfg(test)]
            scan_only: false,
            state: HashMap::default(),
            cull_step: 0,
            touched: None,
        }
    }

    /// `WorldRenderer.reload()`: no render chunk is dirty or compiled; the caller marks the ones that exist.
    pub fn reload(&mut self, chunk_count: i32) {
        self.count = chunk_count;
        self.cols.clear();
        self.col_index.clear();
        self.dirty_count = 0;
        self.state.clear();
    }

    pub fn len(&self) -> usize {
        self.dirty_count
    }

    pub fn is_empty(&self) -> bool {
        self.dirty_count == 0
    }

    #[cfg(test)]
    pub fn is_dirty(&self, key: Key) -> bool {
        self.col_index.get(&(key.0, key.2)).is_some_and(|&i| self.cols[i as usize].mask >> key.1 & 1 != 0)
    }

    /// The dirty sections in the order of `dirtyChunks` (the order they were marked in).
    fn sections_in_order(&self) -> Vec<Key> {
        let mut v: Vec<(u64, Key)> = Vec::with_capacity(self.dirty_count);
        for c in &self.cols {
            let mut m = c.mask;
            while m != 0 {
                let sy = m.trailing_zeros() as usize;
                m &= m - 1;
                v.push((c.seq[sy], (c.x, sy as i32, c.z)));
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
        self.state.get(&(key.0, key.2)).is_none_or(|c| c[key.1 as usize].visible)
    }

    /// Marks one render chunk dirty unless it is.
    fn add(&mut self, key: Key) {
        use std::collections::hash_map::Entry;
        if let Some(t) = self.touched.as_mut() {
            t.push(key);
        }
        assert!((0..16).contains(&key.1), "a render chunk's y index is 0..16");
        let sy = key.1 as usize;
        match self.col_index.entry((key.0, key.2)) {
            Entry::Occupied(o) => {
                let c = &mut self.cols[*o.get() as usize];
                if c.mask >> sy & 1 == 0 {
                    c.mask |= 1 << sy;
                    c.seq[sy] = self.next_seq;
                    self.next_seq += 1;
                    self.dirty_count += 1;
                }
            }
            Entry::Vacant(v) => {
                v.insert(self.cols.len() as u32);
                let mut seq = [0; 16];
                seq[sy] = self.next_seq;
                self.next_seq += 1;
                self.cols.push(Column { x: key.0, z: key.2, mask: 1 << sy, seq });
                self.dirty_count += 1;
            }
        }
    }

    /// A section leaves the dirty list (it is dirty).
    fn remove(&mut self, key: Key) {
        let i = self.col_index[&(key.0, key.2)] as usize;
        let c = &mut self.cols[i];
        debug_assert!(c.mask >> key.1 & 1 != 0);
        c.mask &= !(1 << key.1);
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
        let dirty: Vec<Key> = self
            .cols
            .iter()
            .filter(|c| gone(c.x, c.z))
            .flat_map(|c| (0..16).filter(move |&sy| c.mask >> sy & 1 != 0).map(move |sy| (c.x, sy, c.z)))
            .collect();
        for k in dirty {
            self.remove(k);
        }
        self.state.retain(|&(x, z), _| !gone(x, z));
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
            let mut v: Vec<Item> = Vec::new();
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
                        let key = (x, sy as i32, z);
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
            self.remove(k);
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
            let key = (col.0, sy as i32, col.1);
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
            self.remove(k);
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
}
