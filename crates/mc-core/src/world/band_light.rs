//! Light across the extension bands (WG-D4).
//!
//! Vanilla's light code (`update_light`, `find_light`, `get_light`) works on the core band only: `get_light` clamps y to 0..255 and
//! `set_light` ignores other rows. In a world with bands the same rules apply over the whole height, through this module:
//!
//! * **Sky light.** A cell at or above its column's height (the global heightmap, which is always loaded, so a floating island at y 300
//!   shades the core band even when the high band is not in memory) has sky light 15; every other cell has the largest neighbour light minus
//!   its opacity (at least 1), as in vanilla.
//! * **Block light.** The emission of the block, or the largest neighbour light minus the opacity.
//! * **A band that is not in memory** (its blob is not parsed) is read as its approximation: sky light 15 where the column's height is below
//!   the cell, 0 elsewhere; block light 0. Writes to such a cell are skipped. Light changes that would cross into it are redone when it
//!   loads: [`World::band_light_load`] recomputes the band's own light and pulls the light of everything around it (the core band, the
//!   neighbouring columns' loaded bands), and floods what it finds outwards.
//! * **A single cell change** ([`World::band_relight_cell`]): the standard two-phase update, a removal flood from the cell for the light that
//!   came through it, then an increase flood from the cell and from the light that survived. It is used for every block write in a band
//!   (`set_block_band`), for the random light checks in a band, and for core-band changes within 15 blocks of a band edge (instead of
//!   vanilla's update, which cannot see across the edge).
//!
//! Everything here only reads cells that exist: a missing column or an unparsed band is left alone, never loaded (so a flood cannot start a
//! chain of band loads).

use super::*;
use crate::chunk_bands::{Band, BandState};
use std::collections::VecDeque;

const DIRS: [(i32, i32, i32); 6] = [(-1, 0, 0), (1, 0, 0), (0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1)];

/// A core change this close to a band edge also relights across the edge.
pub(super) const EDGE_REACH: i32 = 15;

/// A seed or queue entry of a flood: the cell and its light.
type Cell = (i32, i32, i32, u8);

/// `findLight`'s opacity for a cell: 1..=15, where 15 blocks light (an opaque block that emits counts 1).
fn effective_opacity(id: i32) -> i32 {
    let mut op = block::opacity(id);
    if op >= 15 && block::light(id) > 0 {
        op = 1;
    }
    op.max(1)
}

impl World {
    /// The cell's chunk has the band parsed (and its deep sections made): its blocks and lights can be read and written.
    fn bl_parsed(c: &Chunk, y: i32) -> bool {
        match Band::of_y(y) {
            None => true,
            Some(b) => c.ext.as_deref().is_some_and(|e| matches!(e.state(b), BandState::Loaded) && (b == Band::High || e.meta(b).generated)),
        }
    }

    /// The block id of a cell that exists in memory.
    fn bl_block(&self, x: i32, y: i32, z: i32) -> Option<i32> {
        if !in_world(x, z) || !self.bounds.contains_y(y) {
            return None;
        }
        let c = self.chunks.get(&(x >> 4, z >> 4))?;
        if !Self::bl_parsed(c, y) {
            return None;
        }
        Some(c.get_block(x & 15, y, z & 15))
    }

    /// The light of a cell, or its approximation where nothing is in memory (see the module docs).
    pub(super) fn bl_get(&self, t: LightType, x: i32, y: i32, z: i32) -> u8 {
        if t == LightType::Sky && !self.has_sky_light {
            return 0;
        }
        if !in_world(x, z) || y < self.bounds.min_y {
            return 0;
        }
        if y >= self.bounds.max_y {
            return if t == LightType::Sky { 15 } else { 0 };
        }
        let Some(c) = self.chunks.get(&(x >> 4, z >> 4)) else { return 0 };
        let (lx, lz) = (x & 15, z & 15);
        if Self::bl_parsed(c, y) {
            if let Some(s) = c.section_at(y) {
                return match t {
                    LightType::Sky => {
                        if s.sky_light.is_some() {
                            s.get_sky_light(lx, y & 15, lz) as u8
                        } else {
                            0
                        }
                    }
                    LightType::Block => s.get_block_light(lx, y & 15, lz) as u8,
                };
            }
        }
        match t {
            LightType::Sky if c.has_sky_access_at(lx, y, lz) => 15,
            _ => 0,
        }
    }

    /// Writes a light value into a cell that exists in memory (a missing section is made, with the implicit sky light of its columns).
    /// False when the cell is not in memory.
    pub(super) fn bl_set(&mut self, t: LightType, x: i32, y: i32, z: i32, v: u8) -> bool {
        let has_sky = self.has_sky_light;
        if (t == LightType::Sky && !has_sky) || !in_world(x, z) || !self.bounds.contains_y(y) {
            return false;
        }
        let Some(c) = self.chunks.get_mut(&(x >> 4, z >> 4)) else { return false };
        if !Self::bl_parsed(c, y) {
            return false;
        }
        if c.section_at(y).is_none() {
            if (y as u32) < 256 {
                c.sections[(y >> 4) as usize] = Some(Box::new(Section::new((y >> 4) << 4, has_sky)));
            } else if c.ext.as_deref_mut().and_then(|e| e.section_or_create(y >> 4, has_sky)).is_none() {
                return false;
            }
            if has_sky {
                let heights = c.height_map.clone();
                if let Some(s) = c.section_at_light_mut(y) {
                    relight_ext::init_section_sky(s, &heights);
                }
            }
        }
        let Some(s) = c.section_at_light_mut(y) else { return false };
        // (a section made by a band packet of another sky setting has no sky array: nothing to write)
        if t == LightType::Sky && s.sky_light.is_none() {
            return false;
        }
        let (lx, lz) = (x & 15, z & 15);
        let changed = match t {
            LightType::Sky => {
                let was = s.get_sky_light(lx, y & 15, lz);
                s.set_sky_light(lx, y & 15, lz, i32::from(v));
                was != i32::from(v)
            }
            LightType::Block => {
                let was = s.get_block_light(lx, y & 15, lz);
                s.set_block_light(lx, y & 15, lz, i32::from(v));
                was != i32::from(v)
            }
        };
        if changed && self.band_light_track && !(0..256).contains(&y) {
            let key = (x >> 4, z >> 4, y >> 4);
            if self.band_light_seen.insert(key) {
                self.band_light_dirty.push(key);
            }
        }
        if self.track_dirty {
            self.light_dirty.push((x, y, z));
        }
        true
    }

    /// WG-D5b: the light of band section `sy` of the chunk changed (a write of the light engine of `server-relight`, which does its own
    /// bookkeeping of the core band); recorded when a v2 player listens.
    pub(super) fn band_light_note(&mut self, cx: i32, cz: i32, sy: i32) {
        if self.band_light_track && !(0..16).contains(&sy) {
            let key = (cx, cz, sy);
            if self.band_light_seen.insert(key) {
                self.band_light_dirty.push(key);
            }
        }
    }

    /// WG-D5b: takes up to `max` of the band sections whose light was written since (cx, cz, signed section index), oldest first; the rest stay.
    pub fn take_band_light_dirty(&mut self, max: usize) -> Vec<(i32, i32, i32)> {
        let n = max.min(self.band_light_dirty.len());
        let out: Vec<_> = self.band_light_dirty.drain(..n).collect();
        for k in &out {
            self.band_light_seen.remove(k);
        }
        out
    }

    /// WG-D5b: forgets the recorded band light writes (nobody is listening).
    pub fn clear_band_light_dirty(&mut self) {
        self.band_light_dirty.clear();
        self.band_light_seen.clear();
    }

    /// The column's height at a block column, if its chunk is loaded.
    fn bl_height(&self, x: i32, z: i32) -> Option<i32> {
        if !in_world(x, z) {
            return None;
        }
        let c = self.chunks.get(&(x >> 4, z >> 4))?;
        Some(c.height_map[((z & 15) << 4 | (x & 15)) as usize])
    }

    /// The cell has sky access (it is at or above its column's height).
    fn bl_access(&self, x: i32, y: i32, z: i32) -> bool {
        self.has_sky_light && self.bl_height(x, z).is_some_and(|h| y >= h)
    }

    /// The light the cell's own sources and neighbours give it (vanilla `findLight`), for a cell in memory.
    fn bl_calc(&self, t: LightType, x: i32, y: i32, z: i32) -> Option<u8> {
        let id = self.bl_block(x, y, z)?;
        if t == LightType::Sky {
            if !self.has_sky_light {
                return Some(0);
            }
            if self.bl_access(x, y, z) {
                return Some(15);
            }
        }
        let emit = if t == LightType::Sky { 0 } else { block::light(id) };
        let op = effective_opacity(id);
        if op >= 15 {
            return Some(0);
        }
        let mut light = emit;
        if light >= 14 {
            return Some(light as u8);
        }
        for (dx, dy, dz) in DIRS {
            let v = i32::from(self.bl_get(t, x + dx, y + dy, z + dz)) - op;
            if v > light {
                light = v;
            }
        }
        Some(light.clamp(0, 15) as u8)
    }

    /// Whether the cell makes its own light (so a removal flood must keep it).
    fn bl_is_source(&self, t: LightType, x: i32, y: i32, z: i32) -> bool {
        match t {
            LightType::Sky => self.bl_access(x, y, z),
            LightType::Block => self.bl_block(x, y, z).is_some_and(|id| block::light(id) > 0),
        }
    }

    /// The increase flood: every seed's light spreads to the cells in memory around it that it improves.
    fn bl_flood(&mut self, t: LightType, seeds: Vec<Cell>) {
        let mut q: VecDeque<Cell> = seeds.into();
        while let Some((x, y, z, lv)) = q.pop_front() {
            if lv <= 1 || self.bl_get(t, x, y, z) != lv {
                continue;
            }
            for (dx, dy, dz) in DIRS {
                let (nx, ny, nz) = (x + dx, y + dy, z + dz);
                let Some(id) = self.bl_block(nx, ny, nz) else { continue };
                let op = effective_opacity(id);
                if op >= 15 {
                    continue;
                }
                let nl = i32::from(lv) - op;
                if nl <= 0 || nl <= i32::from(self.bl_get(t, nx, ny, nz)) {
                    continue;
                }
                if self.bl_set(t, nx, ny, nz, nl as u8) {
                    q.push_back((nx, ny, nz, nl as u8));
                }
            }
        }
    }

    /// One light type of one cell changed (a block, or the column's sky access): the standard removal flood, then the increase flood.
    fn bl_relight_type(&mut self, t: LightType, x: i32, y: i32, z: i32) {
        let Some(want) = self.bl_calc(t, x, y, z) else { return };
        let cur = self.bl_get(t, x, y, z);
        if want == cur {
            return;
        }
        if want > cur {
            if self.bl_set(t, x, y, z, want) {
                self.bl_flood(t, vec![(x, y, z, want)]);
            }
            return;
        }
        // the light that came through this cell goes; what has its own source or enough light elsewhere stays and spreads back
        self.bl_set(t, x, y, z, 0);
        let mut dec: VecDeque<Cell> = VecDeque::from([(x, y, z, cur)]);
        let mut seeds: Vec<Cell> = Vec::new();
        while let Some((cx, cy, cz, lv)) = dec.pop_front() {
            for (dx, dy, dz) in DIRS {
                let (nx, ny, nz) = (cx + dx, cy + dy, cz + dz);
                if self.bl_block(nx, ny, nz).is_none() {
                    continue;
                }
                let nl = self.bl_get(t, nx, ny, nz);
                if nl == 0 {
                    continue;
                }
                if nl < lv && !self.bl_is_source(t, nx, ny, nz) {
                    self.bl_set(t, nx, ny, nz, 0);
                    dec.push_back((nx, ny, nz, nl));
                } else {
                    seeds.push((nx, ny, nz, nl));
                }
            }
        }
        // (what the cell gets now that the light that came through it is gone: its own source, or what survived around it)
        if let Some(now) = self.bl_calc(t, x, y, z) {
            if now > 0 && self.bl_set(t, x, y, z, now) {
                seeds.push((x, y, z, now));
            }
        }
        self.bl_flood(t, seeds);
    }

    /// A block changed at (x, y, z), or its sky access did: both light types are made right again (see the module docs).
    pub(super) fn band_relight_cell(&mut self, x: i32, y: i32, z: i32) {
        let before = crate::hang_note::set_at(crate::hang_note::Note::BandRelight, x, y, z);
        if self.has_sky_light {
            self.bl_relight_type(LightType::Sky, x, y, z);
        }
        self.bl_relight_type(LightType::Block, x, y, z);
        crate::hang_note::set(before);
    }

    /// The height of column (x, z) changed from `old` to `new` (a band write): the cells between changed their sky access.
    pub fn band_height_changed(&mut self, x: i32, z: i32, old: i32, new: i32) {
        if !self.has_sky_light || old == new {
            return;
        }
        let (lo, hi) = (old.min(new), old.max(new));
        let (lo, hi) = (lo.max(self.bounds.min_y), hi.min(self.bounds.max_y));
        if new < old {
            // open to the sky now: 15 (the cell's own value is changed, then it spreads)
            let mut seeds = Vec::new();
            for y in lo..hi {
                if self.bl_block(x, y, z).is_some() && self.bl_get(LightType::Sky, x, y, z) != 15 && self.bl_set(LightType::Sky, x, y, z, 15) {
                    seeds.push((x, y, z, 15));
                }
            }
            self.bl_flood(LightType::Sky, seeds);
        } else {
            // shaded now: from the top down, so each cell sees the one above it already updated
            for y in (lo..hi).rev() {
                self.bl_relight_type(LightType::Sky, x, y, z);
            }
        }
    }

    /// The cells of column (cx, cz) between rows y0 and y1 (inclusive) whose light is not what [`World::bl_calc`] says it must be (a fixed point
    /// of the light rules): (x, y, z, 's' or 'b', stored, expected). Cells whose band is not in memory are skipped. For the tests.
    #[doc(hidden)]
    pub fn band_light_violations(&self, cx: i32, cz: i32, y0: i32, y1: i32) -> Vec<(i32, i32, i32, char, u8, u8)> {
        let mut out = Vec::new();
        for y in y0.max(self.bounds.min_y)..=y1.min(self.bounds.max_y - 1) {
            for lz in 0..16 {
                for lx in 0..16 {
                    let (x, z) = ((cx << 4) + lx, (cz << 4) + lz);
                    for (t, name) in [(LightType::Sky, 's'), (LightType::Block, 'b')] {
                        if t == LightType::Sky && !self.has_sky_light {
                            continue;
                        }
                        let Some(want) = self.bl_calc(t, x, y, z) else { continue };
                        let have = self.bl_get(t, x, y, z);
                        if have != want {
                            out.push((x, y, z, name, have, want));
                        }
                    }
                }
            }
        }
        out
    }

    /// Computes the light of a band that just became readable, and spreads it into / pulls it from what is around (see the module docs).
    pub(super) fn band_light_load(&mut self, cx: i32, cz: i32, band: Band) {
        let has_sky = self.has_sky_light;
        let (ox, oz) = (cx << 4, cz << 4);
        let Some(range) = self.chunks.get(&(cx, cz)).and_then(|c| c.ext.as_deref()).map(|e| e.band_sections(band)) else { return };
        let bounds = self.bounds;
        let (band_lo, band_hi) = (range.start << 4, range.end << 4);
        let mut seeds_sky: Vec<Cell> = Vec::new();
        let mut seeds_block: Vec<Cell> = Vec::new();
        // 1. every section of the band that exists: its light is reset to what its sources make (emitters, open sky)
        {
            let Some(c) = self.chunks.get_mut(&(cx, cz)) else { return };
            let heights = c.height_map.clone();
            for sy in range.clone() {
                let y0 = sy << 4;
                let Some(s) = c.section_at_light_mut(y0) else { continue };
                s.block_light.fill(0);
                if let Some(sky) = s.sky_light.as_mut() {
                    sky.fill(0);
                }
                // (WG-D9, found by the fuzzer: an emitter in a solid section (glowstone, a lit furnace) still lights its own cell; the shortcut is for stone only)
                if s.non_air_block_count() == 4096
                    && (0..4096).all(|i| {
                        let id = s.get_block(i & 15, i >> 8, i >> 4 & 15);
                        block::opacity(id) >= 15 && block::light(id) == 0
                    })
                {
                    // a solid section holds no light (the deep band's stone)
                    continue;
                }
                if has_sky {
                    relight_ext::init_section_sky(s, &heights);
                }
                if s.is_empty() {
                    continue;
                }
                for ly in 0..16 {
                    for lz in 0..16 {
                        for lx in 0..16 {
                            let id = s.get_block(lx, ly, lz);
                            if id == 0 {
                                continue;
                            }
                            let em = block::light(id);
                            if em > 0 {
                                s.set_block_light(lx, ly, lz, em);
                                seeds_block.push((ox + lx, y0 + ly, oz + lz, em as u8));
                            }
                        }
                    }
                }
            }
        }
        // 2. open sky next to shaded cells: the column's open cells in the band whose neighbours are lower than the height
        if has_sky {
            for lz in 0..16 {
                for lx in 0..16 {
                    let (x, z) = (ox + lx, oz + lz);
                    let Some(h) = self.bl_height(x, z) else { continue };
                    let open_lo = h.max(band_lo);
                    let mut shaded_to = h;
                    for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                        if let Some(hn) = self.bl_height(x + dx, z + dz) {
                            shaded_to = shaded_to.max(hn);
                        }
                    }
                    // the open cells of this band from the height up to the highest neighbouring shade, and the open cell on top of the column's
                    // last opaque block (its light goes down into translucent blocks)
                    let top = shaded_to.min(band_hi);
                    for y in open_lo..top {
                        seeds_sky.push((x, y, z, 15));
                    }
                    if (band_lo..band_hi).contains(&h) {
                        seeds_sky.push((x, h, z, 15));
                    }
                }
            }
            // the seeds must really hold 15 (a missing section reads as the approximation, which is 15 for an open cell)
            seeds_sky.retain(|&(x, y, z, _)| self.bl_get(LightType::Sky, x, y, z) == 15);
        }
        // 3. light that comes in from outside the band: from the core band across the edge, and from the neighbouring columns' loaded bands
        let heights = self.chunks.get(&(cx, cz)).map(|c| c.height_map.clone()).unwrap_or_default();
        for sy in range.clone() {
            let y0 = sy << 4;
            // every cell of the section is open sky: only block light from a neighbour's section can add anything
            let all_open = heights.iter().all(|&h| h <= y0);
            for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                let Some(n) = self.chunks.get(&(cx + dx, cz + dz)) else { continue };
                let holds = Self::bl_parsed(n, y0) && n.section_at(y0).is_some();
                if all_open && !holds {
                    continue;
                }
                for ly in 0..16 {
                    for k in 0..16 {
                        let (lx, lz) = if dx != 0 { (if dx < 0 { 0 } else { 15 }, k) } else { (k, if dz < 0 { 0 } else { 15 }) };
                        self.bl_pull(&mut seeds_sky, &mut seeds_block, ox + lx, y0 + ly, oz + lz, (dx, 0, dz));
                    }
                }
            }
            for dy in [-1, 1] {
                let ny = if dy < 0 { y0 - 1 } else { y0 + 16 };
                if dy > 0 && ny >= bounds.max_y && has_sky {
                    // WG-D9 (found by the fuzzer): the sky above the world's top row is open (`bl_get` says 15), so a translucent block in the top row
                    // (water, leaves) takes 15 less its opacity from it; a band load that skipped this left such cells darker than a block change makes them
                    for lz in 0..16 {
                        for lx in 0..16 {
                            let (x, y, z) = (ox + lx, y0 + 15, oz + lz);
                            let Some(id) = self.bl_block(x, y, z) else { continue };
                            let from = 15 - effective_opacity(id);
                            if from > 0 && from > i32::from(self.bl_get(LightType::Sky, x, y, z)) && self.bl_set(LightType::Sky, x, y, z, from as u8) {
                                seeds_sky.push((x, y, z, from as u8));
                            }
                        }
                    }
                    continue;
                }
                // neighbour sections of the same band are part of step 1 already
                if (band_lo..band_hi).contains(&ny) || ny < bounds.min_y || ny >= bounds.max_y {
                    continue;
                }
                let ly = if dy < 0 { 0 } else { 15 };
                for lz in 0..16 {
                    for lx in 0..16 {
                        self.bl_pull(&mut seeds_sky, &mut seeds_block, ox + lx, y0 + ly, oz + lz, (0, dy, 0));
                    }
                }
            }
        }
        // 4. the floods
        if has_sky {
            self.bl_flood(LightType::Sky, seeds_sky);
        }
        self.bl_flood(LightType::Block, seeds_block);
    }

    /// The light of the cell outside (x, y, z) in direction `d` reaches the cell if it is more than the cell has: the cell is raised and seeded.
    fn bl_pull(&mut self, seeds_sky: &mut Vec<Cell>, seeds_block: &mut Vec<Cell>, x: i32, y: i32, z: i32, d: (i32, i32, i32)) {
        let Some(id) = self.bl_block(x, y, z) else { return };
        let op = effective_opacity(id);
        if op >= 15 {
            return;
        }
        let (nx, ny, nz) = (x + d.0, y + d.1, z + d.2);
        for t in [LightType::Sky, LightType::Block] {
            if t == LightType::Sky && !self.has_sky_light {
                continue;
            }
            let from = i32::from(self.bl_get(t, nx, ny, nz)) - op;
            if from > i32::from(self.bl_get(t, x, y, z)) && self.bl_set(t, x, y, z, from as u8) {
                match t {
                    LightType::Sky => seeds_sky.push((x, y, z, from as u8)),
                    LightType::Block => seeds_block.push((x, y, z, from as u8)),
                }
            }
        }
    }
}
