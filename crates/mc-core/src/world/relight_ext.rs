//! The extension `server-relight` (P7-14, SRL-2): the corrector that repairs the light vanilla leaves stale on the server.
//!
//! Not vanilla. Vanilla's engine (`updateLight`, `checkBorderLight`, `lightGaps`, population) runs untouched; this module adds a
//! post-pass that brings the light of a chunk to the **target**, the fixed point of `findLight` over the loaded chunks with the
//! stored height maps (see [`crate::relight`]). Everything here is behind `World::server_relight`; off, no hook queues anything
//! and nothing runs (no allocation, no work).
//!
//! - **Suspect queue**: chunks that may hold stale light, in insertion order (no hash iteration), deduplicated. Pushed by: a chunk
//!   generated (T1), a population (the 2 x 2 chunks it writes, T2), a chunk loaded from disk (T3), every place where vanilla's own
//!   light engine gives up (T4: `updateLight` outside a loaded 17-area, its Manhattan cut-off or its queue capacity, `updateSkyLight`
//!   and `lightGaps` outside a loaded area) and a corrector write that created a missing section (T5).
//! - **Per chunk** (only with its 3 x 3 loaded, otherwise it keeps its place in the queue): a scan compares every cell with
//!   `findLight` of its neighbours (the lemma: a region where each cell equals its `findLight` IS the target). A clean chunk is
//!   done; a dirty one is re-seeded: its cells go back to their sources, the light they held is withdrawn (spilling into the loaded
//!   neighbours), and the sources and the neighbours' border light flow again ([`crate::relight::Relighter`]).
//! - **Budget**, deterministic and never wall time: per tick and dimension at most [`SCANS_PER_TICK`] scans and
//!   [`RESEEDS_PER_TICK`] re-seeds; the rest waits.
//!
//! The corrector draws no Random, changes no block, metadata, entity, tick list or height map; the only exception is vanilla's own
//! `setLight` into a missing section, which creates the section and re-runs `populateHeightMap` (then the chunk is queued again).

use super::*;
use crate::relight::{self, BlockGrid, Kind, LightGrid, Relighter};

/// Scans per tick and dimension.
pub const SCANS_PER_TICK: usize = 8;
/// Re-seeds per tick and dimension.
pub const RESEEDS_PER_TICK: usize = 2;

/// The queue of suspect chunks (empty and unallocated while the option is off).
#[derive(Default)]
pub(crate) struct RelightExt {
    /// (chunk x, chunk z, known dirty: the scan found a mismatch and the re-seed is waiting for its budget).
    queue: Vec<(i32, i32, bool)>,
    queued: crate::pos_hash::PosSet<(i32, i32)>,
    /// Scans and re-seeds done so far (statistics for the tests).
    scans: u64,
    reseeds: u64,
    /// SRL-3: per chunk the sections whose light was written since the clients last got it (bit = section) and the world time of the
    /// last write. Written by every light write while the option is on; the chunk map's resend pass reads and clears it.
    marks: crate::pos_hash::ChunkMap<(u16, i64)>,
}

/// The light a chunk window gives to [`relight::find`]: read-only (the scan never writes).
struct Window<'a> {
    cx: i32,
    cz: i32,
    has_sky: bool,
    win: [Option<&'a Chunk>; 9],
}

impl<'a> Window<'a> {
    fn new(w: &'a World, cx: i32, cz: i32) -> Self {
        let mut win = [None; 9];
        for dz in 0..3 {
            for dx in 0..3 {
                win[(dz * 3 + dx) as usize] = w.chunks.get(&(cx - 1 + dx, cz - 1 + dz));
            }
        }
        Self { cx, cz, has_sky: w.has_sky_light, win }
    }

    #[inline]
    fn chunk(&self, x: i32, z: i32) -> Option<&'a Chunk> {
        let (dx, dz) = ((x >> 4) - (self.cx - 1), (z >> 4) - (self.cz - 1));
        if !(0..3).contains(&dx) || !(0..3).contains(&dz) {
            return None;
        }
        self.win[(dz * 3 + dx) as usize]
    }
}

impl BlockGrid for Window<'_> {
    #[inline]
    fn id(&self, x: i32, y: i32, z: i32) -> Option<i32> {
        let c = self.chunk(x, z)?;
        Some(c.get_block(x & 15, y, z & 15))
    }

    #[inline]
    fn height(&self, x: i32, z: i32) -> i32 {
        self.chunk(x, z).map_or(0, |c| c.height_map[((z & 15) << 4 | (x & 15)) as usize])
    }
}

impl LightGrid for Window<'_> {
    #[inline]
    fn light(&self, kind: Kind, x: i32, y: i32, z: i32) -> i32 {
        match self.chunk(x, z) {
            Some(c) => World::light_in(c, self.has_sky, light_type(kind), x & 15, y.clamp(0, 255), z & 15),
            None => 0,
        }
    }

    fn set_light(&mut self, _kind: Kind, _x: i32, _y: i32, _z: i32, _v: i32) {
        unreachable!("the scan window is read-only")
    }
}

fn light_type(kind: Kind) -> LightType {
    match kind {
        Kind::Sky => LightType::Sky,
        Kind::Block => LightType::Block,
    }
}

/// The world as a relight grid for the re-seed: loaded chunks only (an unloaded column is `None`: light neither enters nor leaves).
struct WorldGrid<'a> {
    w: &'a mut World,
    /// Chunks where a write created a missing section (T5): queued again afterwards.
    created: Vec<(i32, i32)>,
}

impl BlockGrid for WorldGrid<'_> {
    fn id(&self, x: i32, y: i32, z: i32) -> Option<i32> {
        let c = self.w.chunks.get(&(x >> 4, z >> 4))?;
        Some(c.get_block(x & 15, y, z & 15))
    }

    fn height(&self, x: i32, z: i32) -> i32 {
        self.w.chunks.get(&(x >> 4, z >> 4)).map_or(0, |c| c.height_map[((z & 15) << 4 | (x & 15)) as usize])
    }
}

impl LightGrid for WorldGrid<'_> {
    fn light(&self, kind: Kind, x: i32, y: i32, z: i32) -> i32 {
        match self.w.chunks.get(&(x >> 4, z >> 4)) {
            Some(c) => World::light_in(c, self.w.has_sky_light, light_type(kind), x & 15, y.clamp(0, 255), z & 15),
            None => 0,
        }
    }

    fn set_light(&mut self, kind: Kind, x: i32, y: i32, z: i32, v: i32) {
        let has_sky = self.w.has_sky_light;
        let Some(c) = self.w.chunks.get_mut(&(x >> 4, z >> 4)) else { return };
        match c.sections[(y >> 4) as usize].as_mut() {
            Some(s) => {
                let (lx, ly, lz) = (x & 15, y & 15, z & 15);
                let changed = match kind {
                    Kind::Sky => {
                        if has_sky {
                            let old = s.get_sky_light(lx, ly, lz);
                            s.set_sky_light(lx, ly, lz, v);
                            old != v
                        } else {
                            false
                        }
                    }
                    Kind::Block => {
                        let old = s.get_block_light(lx, ly, lz);
                        s.set_block_light(lx, ly, lz, v);
                        old != v
                    }
                };
                if changed {
                    self.w.light_mark(x >> 4, z >> 4, y >> 4);
                }
            }
            None => {
                // (a missing section reads its default: writing that is nothing; anything else is vanilla's `setLight`, which
                // creates the section and re-runs `populateHeightMap`)
                if World::light_in(c, has_sky, light_type(kind), x & 15, y, z & 15) == v {
                    return;
                }
                let before = c.height_map.clone();
                self.w.set_light(light_type(kind), x, y, z, v);
                let after_changed = self.w.chunks.get(&(x >> 4, z >> 4)).is_some_and(|c| c.height_map != before);
                let (cx, cz) = (x >> 4, z >> 4);
                self.created.push((cx, cz));
                if after_changed {
                    // (the stored heights are what the neighbours' targets read)
                    for dz in -1..=1 {
                        for dx in -1..=1 {
                            self.created.push((cx + dx, cz + dz));
                        }
                    }
                }
            }
        }
    }

    fn fill_sky_above(&mut self, _x: i32, _z: i32, _from_y: i32) {
        unreachable!("the corrector never loads a chunk into the grid")
    }
}

impl World {
    /// SRL-3: the light of section `sy` of the chunk changed (only called while `server_relight` is on).
    #[inline]
    pub fn light_mark(&mut self, cx: i32, cz: i32, sy: i32) {
        let t = self.time;
        let e = self.relight_ext.marks.entry((cx, cz)).or_insert((0, t));
        e.0 |= 1 << (sy & 15);
        e.1 = t;
    }

    /// SRL-3: the sections `lo..=hi` (indices, clamped to 0..=15) changed.
    pub(crate) fn light_mark_range(&mut self, cx: i32, cz: i32, lo: i32, hi: i32) {
        for sy in lo.max(0)..=hi.min(15) {
            self.light_mark(cx, cz, sy);
        }
    }

    /// SRL-3: every existing section of the chunk changed (a `populateHeightMap`, which rewrites the sky light of the column).
    pub(crate) fn light_mark_chunk(&mut self, cx: i32, cz: i32) {
        let mask = self.chunks.get(&(cx, cz)).map_or(0u16, |c| {
            (0..16).filter(|&i| c.sections[i].is_some()).fold(0u16, |m, i| m | 1 << i)
        });
        if mask != 0 {
            let t = self.time;
            let e = self.relight_ext.marks.entry((cx, cz)).or_insert((0, t));
            e.0 |= mask;
            e.1 = t;
        }
    }

    /// SRL-3: (sections with changed light, world time of the last change) of the chunk, if any.
    pub fn light_marks(&self, cx: i32, cz: i32) -> Option<(i32, i64)> {
        self.relight_ext.marks.get(&(cx, cz)).map(|&(m, t)| (m as i32, t))
    }

    /// SRL-3: whether any chunk has changed light waiting to be sent.
    pub fn light_marks_any(&self) -> bool {
        !self.relight_ext.marks.is_empty()
    }

    /// SRL-3: the clients have the light of these sections (bits) now.
    pub fn light_marks_clear(&mut self, cx: i32, cz: i32, sections: i32) {
        if let Some(e) = self.relight_ext.marks.get_mut(&(cx, cz)) {
            e.0 &= !(sections as u16);
            if e.0 == 0 {
                self.relight_ext.marks.remove(&(cx, cz));
            }
        }
    }

    /// [`World::light_marks_drop`] (tests).
    #[doc(hidden)]
    pub fn light_marks_drop_for_tests(&mut self, cx: i32, cz: i32) {
        self.light_marks_drop(cx, cz);
    }

    /// SRL-3: the chunk is gone.
    pub(crate) fn light_marks_drop(&mut self, cx: i32, cz: i32) {
        if !self.relight_ext.marks.is_empty() {
            self.relight_ext.marks.remove(&(cx, cz));
        }
    }

    /// The chunk (cx, cz) may hold stale light: queue it for the corrector. Only called while `server_relight` is on.
    pub(crate) fn relight_suspect(&mut self, cx: i32, cz: i32) {
        if self.chunks.contains_key(&(cx, cz)) && self.relight_ext.queued.insert((cx, cz)) {
            self.relight_ext.queue.push((cx, cz, false));
        }
    }

    /// Vanilla's light engine gave up at the cell (x, z): what it left stale lies within 16 blocks of it (its Manhattan cut-off), so
    /// every loaded chunk that box touches is suspect.
    pub(crate) fn relight_suspect_cell(&mut self, x: i32, z: i32) {
        for cz in (z - 16) >> 4..=(z + 16) >> 4 {
            for cx in (x - 16) >> 4..=(x + 16) >> 4 {
                self.relight_suspect(cx, cz);
            }
        }
    }

    /// Switching the option on: the chunks already loaded (the spawn area, chunks read from disk) were generated and loaded while the
    /// hooks were off; they are queued now, in position order.
    pub fn server_relight_queue_loaded(&mut self) {
        let mut keys: Vec<(i32, i32)> = self.chunks.keys().copied().collect();
        keys.sort_unstable();
        for (cx, cz) in keys {
            self.relight_suspect(cx, cz);
        }
    }

    /// The chunks queued for the corrector.
    pub fn server_relight_pending(&self) -> usize {
        self.relight_ext.queue.len()
    }

    /// (scans, re-seeds) done by the corrector so far.
    pub fn server_relight_counts(&self) -> (u64, u64) {
        (self.relight_ext.scans, self.relight_ext.reseeds)
    }

    /// Queues a chunk for the corrector (tests; the hooks do it in the game).
    pub fn server_relight_enqueue(&mut self, cx: i32, cz: i32) {
        self.relight_suspect(cx, cz);
    }

    /// The corrector's work of one tick, within its budget. Off: nothing.
    pub fn server_relight_drain(&mut self) {
        if !self.server_relight || self.relight_ext.queue.is_empty() {
            return;
        }
        self.relight_drain_budget(SCANS_PER_TICK, RESEEDS_PER_TICK);
    }

    /// [`World::server_relight_drain`] with explicit budgets.
    pub fn relight_drain_budget(&mut self, max_scans: usize, max_reseeds: usize) {
        let queue = std::mem::take(&mut self.relight_ext.queue);
        let (mut scans, mut reseeds) = (0, 0);
        let mut kept: Vec<(i32, i32, bool)> = Vec::with_capacity(queue.len());
        let mut iter = queue.into_iter();
        while let Some((cx, cz, dirty)) = iter.next() {
            if scans >= max_scans && reseeds >= max_reseeds {
                kept.push((cx, cz, dirty));
                kept.extend(iter);
                break;
            }
            if !self.chunks.contains_key(&(cx, cz)) {
                self.relight_ext.queued.remove(&(cx, cz));
                continue;
            }
            let all = (-1..=1).all(|dz| (-1..=1).all(|dx| self.chunks.contains_key(&(cx + dx, cz + dz))));
            if !all {
                kept.push((cx, cz, dirty));
                continue;
            }
            let mut dirty = dirty;
            if !dirty {
                if scans >= max_scans {
                    kept.push((cx, cz, false));
                    continue;
                }
                scans += 1;
                self.relight_ext.scans += 1;
                dirty = !self.relight_scan_clean(cx, cz);
            }
            if !dirty {
                self.relight_ext.queued.remove(&(cx, cz));
                continue;
            }
            if reseeds >= max_reseeds {
                kept.push((cx, cz, true));
                continue;
            }
            reseeds += 1;
            self.relight_ext.reseeds += 1;
            self.relight_ext.queued.remove(&(cx, cz));
            self.relight_reseed(cx, cz);
        }
        // (what the re-seeds queued while we worked comes after what waited)
        let added = std::mem::take(&mut self.relight_ext.queue);
        kept.extend(added);
        self.relight_ext.queue = kept;
    }

    /// The highest section index of the 3 x 3 chunks around (cx, cz), plus one (the scan's bound: nothing above it holds light).
    fn relight_top_section(win: &Window) -> usize {
        let mut top = 0;
        for c in win.win.iter().flatten() {
            for s in (0..16).rev() {
                if c.sections[s].is_some() {
                    top = top.max(s + 1);
                    break;
                }
            }
        }
        top.min(15)
    }

    /// Whether every cell of the chunk (existing sections and the one above the highest) equals `findLight` of its neighbours.
    pub fn relight_scan_clean(&self, cx: i32, cz: i32) -> bool {
        let win = Window::new(self, cx, cz);
        let top = Self::relight_top_section(&win);
        let kinds: &[Kind] = if self.has_sky_light { &[Kind::Sky, Kind::Block] } else { &[Kind::Block] };
        let (x0, z0) = (cx << 4, cz << 4);
        for s in 0..=top {
            for ly in 0..16 {
                let y = (s as i32) << 4 | ly;
                for lz in 0..16 {
                    for lx in 0..16 {
                        let (x, z) = (x0 + lx, z0 + lz);
                        for &kind in kinds {
                            if relight::find(&win, kind, x, y, z) != win.light(kind, x, y, z) {
                                return false;
                            }
                        }
                    }
                }
            }
        }
        true
    }

    /// A re-seed of one chunk (tests).
    #[doc(hidden)]
    pub fn relight_reseed_for_tests(&mut self, cx: i32, cz: i32) {
        self.relight_reseed(cx, cz);
    }

    /// Brings the chunk (cx, cz) to the target: its cells go back to their sources, the light they held is withdrawn (spilling into
    /// the loaded neighbours) and the sources and the neighbours' border light flow again.
    fn relight_reseed(&mut self, cx: i32, cz: i32) {
        let has_sky = self.has_sky_light;
        let kinds: &[Kind] = if has_sky { &[Kind::Sky, Kind::Block] } else { &[Kind::Block] };
        let (x0, z0) = (cx << 4, cz << 4);
        // what to set: (kind, x, y, z, held, source), and the cells that start an increase
        let mut resets: Vec<(Kind, i32, i32, i32, i32, i32)> = Vec::new();
        let mut incs: Vec<(Kind, i32, i32, i32)> = Vec::new();
        {
            let win = Window::new(self, cx, cz);
            let c = self.chunks.get(&(cx, cz)).expect("loaded");
            for (s, sec) in c.sections.iter().enumerate() {
                let Some(sec) = sec else { continue };
                for ly in 0..16 {
                    let y = (s as i32) << 4 | ly;
                    for lz in 0..16 {
                        for lx in 0..16 {
                            let id = sec.get_block(lx, ly, lz);
                            let h = c.height_map[(lz << 4 | lx) as usize];
                            let (x, z) = (x0 + lx, z0 + lz);
                            for &kind in kinds {
                                let held = win.light(kind, x, y, z);
                                let src = relight::source(kind, id, y, h);
                                if held != src {
                                    resets.push((kind, x, y, z, held, src));
                                }
                                if kind == Kind::Block && src > 1 {
                                    incs.push((kind, x, y, z));
                                }
                            }
                        }
                    }
                }
            }
            if has_sky {
                // the open sky above each column's height is a source wherever a neighbour is lower (or the cell is the first)
                for lz in 0..16 {
                    for lx in 0..16 {
                        let (x, z) = (x0 + lx, z0 + lz);
                        let h = win.height(x, z);
                        let mut hn = h;
                        for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                            if win.id(x + dx, 0, z + dz).is_some() {
                                hn = hn.max(win.height(x + dx, z + dz));
                            }
                        }
                        for y in h..hn.max(h + 1).min(256) {
                            incs.push((Kind::Sky, x, y, z));
                        }
                    }
                }
            }
        }
        let mut g = WorldGrid { w: self, created: Vec::new() };
        let mut r = Relighter::new();
        // 1. every cell back to its source, the light it held withdrawn
        for &(kind, x, y, z, held, src) in &resets {
            g.set_light(kind, x, y, z, src);
            if held > src {
                r.push_decrease(kind, x, y, z, held);
            }
        }
        // 2. the sources flow
        for &(kind, x, y, z) in &incs {
            if g.light(kind, x, y, z) > 1 {
                r.push_increase(kind, x, y, z);
            }
        }
        // 3. the neighbours' border light flows in
        for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
            if !g.w.chunks.contains_key(&(cx + dx, cz + dz)) {
                continue;
            }
            for t in 0..16 {
                let (x, z) = match (dx, dz) {
                    (-1, 0) => (x0 - 1, z0 + t),
                    (1, 0) => (x0 + 16, z0 + t),
                    (0, -1) => (x0 + t, z0 - 1),
                    _ => (x0 + t, z0 + 16),
                };
                for y in 0..256 {
                    for &kind in kinds {
                        if g.light(kind, x, y, z) > 1 {
                            r.push_increase(kind, x, y, z);
                        }
                    }
                }
            }
        }
        r.run(&mut g);
        let created = std::mem::take(&mut g.created);
        for (ccx, ccz) in created {
            if self.chunks.contains_key(&(ccx, ccz)) {
                self.relight_suspect(ccx, ccz);
            }
        }
    }
}
