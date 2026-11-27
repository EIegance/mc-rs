//! The extension `server-relight` (P7-14 v2, `docs/decisions/pending/p7-14-relight-v2-starlight.md`): the server's light engine
//! is replaced by a Starlight-style one, correct the first time. **Not vanilla**; everything here runs only while
//! `World::server_relight` is on. Off, vanilla's `updateLight` / `lightGaps` / `checkBorderLight` run as always and nothing here
//! is touched.
//!
//! - **Lit chunks.** The engine owns the light of the chunks whose initial lighting ran (`Chunk::light_lit`); unlit chunks are
//!   invisible to it (never read, never written; light neither enters nor leaves them). A chunk is lit once its blocks are final:
//!   it and its -x, -z and -x-z neighbours are loaded and populated (a population writes at +8, into the 2 x 2 chunks it starts
//!   from). Candidates are queued by populations and loads and lit at the end of the outermost chunk provision
//!   ([`World::light_flush`]), in queue order.
//! - **Initial lighting** (Starlight's `lightChunk`): the chunk's light is cleared (sky 15 at and above the height, else 0), its
//!   sources are seeded (sky only where a 15 can spread, emitters), the lit neighbours' border light flows in, and the increase
//!   runs (it may raise the lit neighbours). Exact by monotonicity: the neighbours had nothing from or through the chunk. A chunk
//!   read from storage also has its lit neighbours' border cells checked against `findLight` (light it fed them before it was
//!   unloaded may since have lost its source).
//! - **Block changes** in a lit chunk (`checkLight` after `setBlock`): vanilla's height-map code keeps the heights; the column's
//!   sky light (cells that gained or lost the open sky) and the cell's two layers go through the decrease / increase queues
//!   ([`crate::relight::Relighter`]) before `setBlock` returns, so every later reader sees final light. No 17-block cut-off, no
//!   32768 cap, no `isAreaLoaded` bail-out.
//! - Vanilla's own light passes are off while the option is on: `updateLight`, the height map's sky rewrite and its five
//!   `updateSkyLight` columns, `lightGaps`, `checkBorderLight`. Their Random draws (none) and everything else in the tick stay.
//! - **Missing sections** keep vanilla's implicit light (sky 15 at or above the height, else 0; block 0). The engine creates a
//!   section only to store a brighter value (vanilla's `setLightAt` does too), its sky initialised to the implicit values, and
//!   never re-runs `populateHeightMap`.
//! - **Clients** (SRL-3, SRL2-3): every value the engine changes marks its section, as *out of band* (an initial lighting, a border
//!   check: no client can work it out), *in band* (a block change that moved no height: the clients get the block and relight it
//!   with vanilla's engine) or *lazy* (a block change that moved a height: vanilla's client relights the column's sky only partly,
//!   it never runs `lightGaps`). The chunk map's resend pass sends the out-of-band sections, the in-band ones only to a client whose
//!   `updateLight` may have bailed out (the chunk is near the edge of its view), and the lazy ones once the chunk has been quiet
//!   for longer.
//! - **What is worth a packet** (SRL2-4): every mark counts the cells its writes changed; the chunk map drops sections under
//!   `LIGHT_MIN_CELLS` and holds back those no receiver is within `LIGHT_NEAR_BLOCKS` of (until one comes near, or for
//!   `LIGHT_FAR_QUIET` ticks). A chunk unloaded meanwhile loses the mark and gets a full chunk with the right light when it returns.
//!
//! Deterministic: FIFO queues, queues of chunks in insertion order, no threads, no time budgets. The engine draws no Random and
//! changes nothing but light (and the sections it creates to hold it).

use super::light_engine::{Engine, BLOCK, SKY};
use super::*;

/// A section's light layers (block, sky) as they were.
type SectionLight = (crate::nibbles::Nibbles, Option<crate::nibbles::Nibbles>);

/// One chunk's marks: sections out of band, in band, lazy (see the module doc), and the world time of the last change.
#[derive(Clone, Copy, Default)]
struct Marks {
    oob: u16,
    inb: u16,
    lazy: u16,
    t: i64,
    /// Per section, how many cells the writes since the clients last got it changed (an upper bound: a cell written twice counts
    /// twice; `u16::MAX` when unknown). Sections with only a few are not worth a resend ([`World::light_marks_dust`]).
    cells: [u16; 16],
}

/// The extension's state (empty and unallocated while the option is off).
#[derive(Default)]
pub(crate) struct RelightExt {
    /// SRL-3: per chunk the sections whose light was written since the clients last got it (bit = section) and the world time of the
    /// last write. Written by every light change of the engine (an initial lighting: the sections that differ from what the chunk
    /// held); the chunk map's resend pass reads and clears it.
    marks: crate::pos_hash::ChunkMap<Marks>,
    /// Chunks that may have become ready for their initial lighting, in the order they were queued.
    pending: Vec<(i32, i32)>,
    /// Columns whose height changed in a lit chunk since the last block change was relit: (x, z, old height).
    columns: Vec<(i32, i32, i32)>,
    /// The engine (kept to reuse its buffers).
    engine: Engine,
    /// Initial lightings and block-change runs so far (statistics for the tests).
    lightings: u64,
    runs: u64,
    /// Wall time spent in the engine's runs (benches; never read by the game).
    nanos: u64,
}

pub(crate) use super::light_engine::init_section_sky;

impl World {
    /// SRL-3: the light of section `sy` of the chunk changed (only called while `server_relight` is on).
    #[inline]
    pub fn light_mark(&mut self, cx: i32, cz: i32, sy: i32) {
        self.light_mark_add(cx, cz, 1 << (sy & 15), 0, 0, None);
    }

    /// Marks sections out of band, in band and lazy, and stamps the chunk's last write. `cells`: the changed cells per section
    /// (`None`: unknown).
    fn light_mark_add(&mut self, cx: i32, cz: i32, oob: u16, inb: u16, lazy: u16, cells: Option<&[u16; 16]>) {
        let t = self.time;
        let e = self.relight_ext.marks.entry((cx, cz)).or_default();
        e.oob |= oob;
        e.inb |= inb;
        e.lazy |= lazy;
        e.t = t;
        for sy in 0..16 {
            if (oob | inb | lazy) & 1 << sy != 0 {
                e.cells[sy] = e.cells[sy].saturating_add(cells.map_or(u16::MAX, |c| c[sy]));
            }
        }
    }

    /// SRL-3: every existing section of the chunk changed (a `populateHeightMap`, which rewrites the sky light of the column).
    pub(crate) fn light_mark_chunk(&mut self, cx: i32, cz: i32) {
        let mask = self.chunks.get(&(cx, cz)).map_or(0u16, |c| {
            (0..16).filter(|&i| c.sections[i].is_some()).fold(0u16, |m, i| m | 1 << i)
        });
        if mask != 0 {
            self.light_mark_add(cx, cz, mask, 0, 0, None);
        }
    }

    /// SRL-3: (sections with changed light, world time of the last change) of the chunk, if any.
    pub fn light_marks(&self, cx: i32, cz: i32) -> Option<(i32, i64)> {
        self.relight_ext.marks.get(&(cx, cz)).map(|m| ((m.oob | m.inb | m.lazy) as i32, m.t))
    }

    /// SRL2-3: (out-of-band, in-band, lazy sections, world time of the last change) of the chunk, if any.
    pub fn light_marks_split(&self, cx: i32, cz: i32) -> Option<(i32, i32, i32, i64)> {
        self.relight_ext.marks.get(&(cx, cz)).map(|m| (m.oob as i32, m.inb as i32, m.lazy as i32, m.t))
    }

    /// SRL2-3, in the tick the block changes went out: `bailed` (a client's `updateLight` may have bailed out) makes the in-band and
    /// lazy sections out of band; otherwise the clients relit the in-band ones themselves and they are dropped.
    pub fn light_marks_settle_in_band(&mut self, cx: i32, cz: i32, bailed: bool) {
        if let Some(e) = self.relight_ext.marks.get_mut(&(cx, cz)) {
            if bailed {
                e.oob |= e.inb | e.lazy;
                e.lazy = 0;
            }
            e.inb = 0;
            if e.oob | e.lazy == 0 {
                self.relight_ext.marks.remove(&(cx, cz));
            }
        }
    }

    /// SRL2-4: the marked sections of the chunk (bits of `mask`) that changed fewer than `min` cells since the clients last got them.
    pub fn light_marks_dust(&self, cx: i32, cz: i32, mask: i32, min: u16) -> i32 {
        self.relight_ext.marks.get(&(cx, cz)).map_or(0, |m| (0..16).filter(|&s| mask & 1 << s != 0 && m.cells[s] < min).fold(0, |a, s| a | 1 << s))
    }

    /// SRL-3: the chunks with a mark, in no particular order.
    pub fn light_mark_keys(&self) -> impl Iterator<Item = (i32, i32)> + '_ {
        self.relight_ext.marks.keys().copied()
    }

    /// SRL-3: whether any chunk has changed light waiting to be sent.
    pub fn light_marks_any(&self) -> bool {
        !self.relight_ext.marks.is_empty()
    }

    /// SRL-3: the clients have the light of these sections (bits) now.
    pub fn light_marks_clear(&mut self, cx: i32, cz: i32, sections: i32) {
        if let Some(e) = self.relight_ext.marks.get_mut(&(cx, cz)) {
            e.oob &= !(sections as u16);
            e.inb &= !(sections as u16);
            e.lazy &= !(sections as u16);
            for sy in 0..16 {
                if sections & 1 << sy != 0 {
                    e.cells[sy] = 0;
                }
            }
            if e.oob | e.inb | e.lazy == 0 {
                self.relight_ext.marks.remove(&(cx, cz));
            }
        }
    }

    /// [`World::light_marks_drop`] (tests).
    #[doc(hidden)]
    pub fn light_marks_drop_for_tests(&mut self, cx: i32, cz: i32) {
        self.light_marks_drop(cx, cz);
    }

    /// Marks one section as out of band with `cells` changed cells (tests).
    #[doc(hidden)]
    pub fn light_mark_cells_for_tests(&mut self, cx: i32, cz: i32, sy: i32, cells: u16) {
        let mut c = [0u16; 16];
        c[sy as usize] = cells;
        self.light_mark_add(cx, cz, 1 << sy, 0, 0, Some(&c));
    }

    /// SRL-3: the chunk is gone.
    pub(crate) fn light_marks_drop(&mut self, cx: i32, cz: i32) {
        if !self.relight_ext.marks.is_empty() {
            self.relight_ext.marks.remove(&(cx, cz));
        }
    }

    /// Switching the option on: the chunks already loaded (the spawn area, chunks read from disk) were lit by vanilla's engine;
    /// each is lit again by the engine as soon as it is ready, in position order.
    pub fn server_relight_queue_loaded(&mut self) {
        let mut keys: Vec<(i32, i32)> = self.chunks.keys().copied().collect();
        keys.sort_unstable();
        self.relight_ext.pending.extend(keys);
        self.light_flush();
    }

    /// The chunks queued for their initial lighting (not yet ready, or waiting for the end of a population).
    pub fn server_relight_pending(&self) -> usize {
        self.relight_ext.pending.len()
    }

    /// (initial lightings, block-change runs) done by the engine so far.
    pub fn server_relight_counts(&self) -> (u64, u64) {
        (self.relight_ext.lightings, self.relight_ext.runs)
    }

    /// Wall time spent in the engine's runs so far, in nanoseconds (benches).
    pub fn server_relight_engine_nanos(&self) -> u64 {
        self.relight_ext.nanos
    }

    /// Whether the chunk's blocks are final: it and its -x, -z and -x-z neighbours are loaded and populated.
    fn light_ready(&self, cx: i32, cz: i32) -> bool {
        [(0, 0), (-1, 0), (0, -1), (-1, -1)].iter().all(|&(dx, dz)| self.chunks.get(&(cx + dx, cz + dz)).is_some_and(|c| c.terrain_populated))
    }

    /// The chunk (cx, cz) was populated or loaded: the 2 x 2 chunks whose readiness it may complete are queued (only while the
    /// option is on).
    pub(crate) fn light_queue_around(&mut self, cx: i32, cz: i32) {
        for (dx, dz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            if self.chunks.get(&(cx + dx, cz + dz)).is_some_and(|c| !c.light_lit) {
                self.relight_ext.pending.push((cx + dx, cz + dz));
            }
        }
    }

    /// Lights the queued chunks that are ready, in queue order; the others stay queued (until loaded and populated, or unloaded).
    /// Not inside a population (its chunks are not final yet): the outermost one flushes when it ends.
    pub fn light_flush(&mut self) {
        if !self.server_relight || self.relight_ext.pending.is_empty() || self.source.as_ref().is_some_and(|s| s.populating > 0) {
            return;
        }
        let _t = crate::gen_timing::scope(crate::gen_timing::Stage::Light);
        let queue = std::mem::take(&mut self.relight_ext.pending);
        let mut kept = Vec::new();
        // (RELIGHT-HANG: the kept chunks are deduplicated through a set, in first-queued order as before; `kept.contains` made each flush
        // quadratic in the waiting chunks, and a flush runs at every chunk load: a fast flight at render distance 32 left thousands of
        // loaded, unpopulated chunks waiting and one player move's loads ran past the 90 s server watchdog)
        let mut seen = std::collections::HashSet::with_capacity(queue.len());
        for (cx, cz) in queue {
            let Some(c) = self.chunks.get(&(cx, cz)) else { continue };
            if c.light_lit {
                continue;
            }
            if self.light_ready(cx, cz) {
                self.light_initial(cx, cz);
            } else if seen.insert((cx, cz)) {
                kept.push((cx, cz));
            }
        }
        // (nothing is queued while lighting: the engine loads no chunk)
        kept.append(&mut self.relight_ext.pending);
        self.relight_ext.pending = kept;
    }

    /// The grid of the lit chunks around (cx, cz) and the queues, for one run.
    /// Runs `f` on the engine set up over the lit chunks around (cx, cz); returns the sections each window chunk had changed.
    fn light_run(&mut self, cx: i32, cz: i32, f: impl FnOnce(&mut Engine)) -> [u64; 9] {
        let mut win = [std::ptr::null_mut(); 9];
        for dz in 0..3 {
            for dx in 0..3 {
                if let Some(c) = self.chunks.get_mut(&(cx - 1 + dx, cz - 1 + dz)) {
                    if c.light_lit {
                        win[(dz * 3 + dx) as usize] = c as *mut Chunk;
                    }
                }
            }
        }
        let t0 = std::time::Instant::now();
        let e = &mut self.relight_ext.engine;
        // SAFETY: distinct chunks of the map (distinct keys), not moved (the map is not changed before `finish`) and reached by
        // nothing else meanwhile (`self` is borrowed mutably for the whole run)
        unsafe { e.start(win, self.has_sky_light, self.bounds.min_y, self.bounds.max_y) };
        f(e);
        e.finish();
        let changed = e.changed;
        self.relight_ext.nanos += t0.elapsed().as_nanos() as u64;
        // (the engine's light writes are the extension's `setLightAt`: the chunks it changed are dirty)
        for (i, p) in win.iter().enumerate() {
            if changed[i] != 0 && !p.is_null() {
                // SAFETY: as above, the chunk is still in the map and the run is over
                unsafe { (**p).dirty = true };
            }
        }
        changed
    }

    /// SRL-3 marks for the window chunks' changed sections (`skip_centre`: the centre's are worked out by the caller; `kind`: 0 out of
    /// band, 1 in band, 2 lazy).
    fn light_mark_changed(&mut self, cx: i32, cz: i32, changed: [u64; 9], writes: &[u16], skip_centre: bool, kind: u8) {
        let min_sec = self.bounds.min_section();
        let stride = self.bounds.section_count() as usize;
        for (i, &bits) in changed.iter().enumerate() {
            if bits == 0 || (skip_centre && i == 4) {
                continue;
            }
            let (wcx, wcz) = (cx - 1 + (i % 3) as i32, cz - 1 + (i / 3) as i32);
            // (the core sections ride the marks; a band section's light goes whole through the band channel, WG-D5b)
            let (mut m, mut cells) = (0u16, [0u16; 16]);
            for idx in 0..stride {
                if bits & 1 << idx == 0 {
                    continue;
                }
                let sy = idx as i32 + min_sec;
                if (0..16).contains(&sy) {
                    m |= 1 << sy;
                    cells[sy as usize] = writes[i * stride + idx];
                } else {
                    self.band_light_note(wcx, wcz, sy);
                }
            }
            if m == 0 {
                continue;
            }
            let (oob, inb, lazy) = match kind {
                0 => (m, 0, 0),
                1 => (0, m, 0),
                _ => (0, 0, m),
            };
            self.light_mark_add(wcx, wcz, oob, inb, lazy, Some(&cells));
        }
    }

    /// Initial lighting of the chunk (cx, cz) (Starlight's `lightChunk`): cleared to its implicit light, its sources seeded, the lit
    /// neighbours' border light pulled in, the increase run; for a chunk read from storage the lit neighbours' border cells are
    /// then checked. The sections whose light differs from what the chunk held before are marked for the clients.
    fn light_initial(&mut self, cx: i32, cz: i32) {
        let has_sky = self.has_sky_light;
        let (edge_check, before, band_before, top) = {
            let c = self.chunks.get_mut(&(cx, cz)).expect("a queued chunk is loaded");
            c.light_lit = true;
            let before: Vec<Option<SectionLight>> =
                c.sections.iter().map(|s| s.as_ref().map(|s| (s.block_light.clone(), s.sky_light.clone()))).collect();
            let band_before: Vec<(i32, SectionLight)> = c
                .ext
                .as_deref()
                .map(|e| e.sections().map(|(sy, s)| (sy, (s.block_light.clone(), s.sky_light.clone()))).collect())
                .unwrap_or_default();
            let heights = c.height_map.clone();
            for s in c.sections.iter_mut().flatten() {
                s.block_light.fill(0);
                if has_sky {
                    init_section_sky(s, &heights);
                }
            }
            // (the band sections in memory too: their light is the engine's from now on)
            if let Some(e) = c.ext.as_deref_mut() {
                for (_, s) in e.sections_light_mut() {
                    s.block_light.fill(0);
                    if has_sky {
                        init_section_sky(s, &heights);
                    }
                }
            }
            (std::mem::take(&mut c.light_edge_check), before, band_before, c.highest_in_memory_offset() + 16)
        };
        // the scan bound for the borders: above every section of the chunk and its four neighbours nothing holds light but the sky
        let top = [(-1, 0), (1, 0), (0, -1), (0, 1)]
            .iter()
            .filter_map(|&(dx, dz)| self.chunks.get(&(cx + dx, cz + dz)).map(|c| c.highest_in_memory_offset() + 16))
            .fold(top, i32::max)
            .min(self.bounds.max_y);
        self.relight_ext.lightings += 1;
        let changed = self.light_run(cx, cz, |e| {
            e.seed_chunk(top);
            e.run(SKY);
            e.run(BLOCK);
            if edge_check {
                e.seed_edges(top);
                e.run(SKY);
                e.run(BLOCK);
            }
        });
        let writes = std::mem::take(&mut self.relight_ext.engine.writes);
        self.light_mark_changed(cx, cz, changed, &writes, true, 0);
        self.relight_ext.engine.writes = writes;
        // the centre's band sections whose light is not what they held before (the band channel; the core ones go on below)
        let band_changed: Vec<i32> = {
            let c = self.chunks.get(&(cx, cz)).expect("loaded");
            c.ext
                .as_deref()
                .map(|e| {
                    e.sections()
                        .filter(|&(sy, s)| match band_before.iter().find(|(b, _)| *b == sy) {
                            Some((_, (bl, sky))) => *bl != s.block_light || *sky != s.sky_light,
                            None => true,
                        })
                        .map(|(sy, _)| sy)
                        .collect()
                })
                .unwrap_or_default()
        };
        for sy in band_changed {
            self.band_light_note(cx, cz, sy);
        }
        // the centre: the sections whose light is not what they held before
        let c = self.chunks.get(&(cx, cz)).expect("loaded");
        let mut mask = 0u16;
        let mut cells = [u16::MAX; 16];
        for (i, s) in c.sections.iter().enumerate() {
            let Some(s) = s else { continue };
            let same = match &before[i] {
                Some((b, sky)) => *b == s.block_light && *sky == s.sky_light,
                None => false,
            };
            if !same {
                if let Some((b, sky)) = &before[i] {
                    let mut n = 0usize;
                    for (a, c) in b.iter().zip(s.block_light.iter()) {
                        n += ((a ^ c) & 15 != 0) as usize + ((a ^ c) >> 4 != 0) as usize;
                    }
                    if let (Some(x), Some(y)) = (sky, &s.sky_light) {
                        for (a, c) in x.iter().zip(y.iter()) {
                            n += ((a ^ c) & 15 != 0) as usize + ((a ^ c) >> 4 != 0) as usize;
                        }
                    }
                    cells[i] = n.min(u16::MAX as usize) as u16;
                }
                mask |= 1 << i;
            }
        }
        if mask != 0 {
            self.light_mark_add(cx, cz, mask, 0, 0, Some(&cells));
        }
    }

    /// The block at (x, y, z) changed (`checkLight` after `setBlock`, while the option is on): the column changes the height map
    /// recorded and the cell's two layers are relit, if its chunk is lit. The changed sections are marked in band (no height moved) or
    /// lazy (see the module doc).
    pub(crate) fn light_block_changed(&mut self, x: i32, y: i32, z: i32) {
        let columns = std::mem::take(&mut self.relight_ext.columns);
        if !in_world(x, z) || !self.bounds.contains_y(y) || !self.chunks.get(&(x >> 4, z >> 4)).is_some_and(|c| c.light_lit) {
            return;
        }
        self.relight_ext.runs += 1;
        let (cx, cz) = (x >> 4, z >> 4);
        let (ox, oz) = ((cx - 1) << 4, (cz - 1) << 4);
        let (lx, lz) = (x - ox, z - oz);
        let changed = self.light_run(cx, cz, |e| {
            let mut in_column = false;
            if e.has_sky() {
                for &(px, pz, old) in &columns {
                    if (px >> 4, pz >> 4) == (cx, cz) {
                        e.column_changed(px - ox, pz - oz, old);
                        let new = e.height(px - ox, pz - oz);
                        in_column |= (px, pz) == (x, z) && (old.min(new)..old.max(new)).contains(&y);
                    }
                }
                if !in_column {
                    e.seed_cell(SKY, lx, y, lz);
                }
                e.run(SKY);
            }
            e.seed_cell(BLOCK, lx, y, lz);
            e.run(BLOCK);
        });
        let moved = columns.iter().any(|&(px, pz, _)| (px >> 4, pz >> 4) == (cx, cz));
        let writes = std::mem::take(&mut self.relight_ext.engine.writes);
        self.light_mark_changed(cx, cz, changed, &writes, false, if moved { 2 } else { 1 });
        self.relight_ext.engine.writes = writes;
    }

    /// The height of the column (x, z) of a lit chunk changed from `old` (vanilla's height-map code ran; while the option is on).
    pub(crate) fn light_column_changed(&mut self, x: i32, z: i32, old: i32) {
        self.relight_ext.columns.push((x, z, old));
    }
}
