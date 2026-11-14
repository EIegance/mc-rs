//! The light engine of the extension `server-relight` (P7-14 v2; **not vanilla**): Starlight's model, written for the port's chunks.
//! [`super::relight_ext`] decides when it runs; this module is the run itself.
//!
//! - A run works on a **window** of 3 x 3 chunks around a centre chunk (local x and z in `0..48`): light never travels more than 15
//!   blocks, so nothing a run starts in the centre chunk (a block change, an initial lighting, its border check) reaches further.
//!   Only lit chunks are in the window; the others are absent (light neither enters nor leaves them). Each section is reached
//!   through raw pointers to its arrays (no `Option` / `Box` chains, no bounds checks per cell).
//! - **Queue entries** are one `u64`: x (6 bits), z (6), y above the world's floor (10: a world's rows span at most 640), level (4),
//!   the directions still to try (6: Starlight's "not back where it came from"). An increase entry is skipped when its cell no longer holds its level (raised again later, or cleared).
//! - **Increase**: a neighbour already at `level - 1` or more is skipped before its block is read; otherwise it takes
//!   `level - opacity` if that is more. **Decrease**: a neighbour that this cell could have fed (`light <= level - opacity`) goes
//!   back to its own source and is decreased in turn; a brighter one stands on its own and refills the cleared cells. Per layer all
//!   decreases run before the increases.
//! - The rules are `World.findLight`'s ([`crate::relight::find`]): sky 15 at or above the column's stored height, block light the
//!   emission of a block that is not opaque (an opaque emitter counts as opacity 1), opacity at least 1. So a finished run is the
//!   fixed point [`crate::relight::Dense::relight_all`] computes from scratch.
//! - A missing section reads vanilla's implicit light (sky 15 at or above the height, else 0; block 0). A brighter value creates
//!   the section (as vanilla's `setLightAt`), its sky set to those implicit values; nothing is ever written below them.
//! - **The world's real rows** (RELIGHT-AUDIT): a run covers `min_y..max_y` of the world's bounds (vanilla `0..256`; a world with
//!   bands `-128..512`), the sections of the deep and high bands through the chunk's `ext`. A band that is not in memory (its blob not
//!   parsed, the deep layer not generated) is *frozen*: it reads its implicit light and a run writes nothing into it
//!   (`World::band_light_load` computes it when it loads, as it always did). Rows outside the bounds do not exist.

use crate::chunk::{Chunk, Section};
use crate::nibbles::Nibbles;
use crate::relight;
use std::sync::OnceLock;

pub(crate) const SKY: usize = 0;
pub(crate) const BLOCK: usize = 1;

/// The six directions, `Directions` order (x-, x+, y-, y+, z-, z+); the opposite of `d` is `d ^ 1`.
const DIRS: [(i32, i32, i32); 6] = [(-1, 0, 0), (1, 0, 0), (0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1)];
const ALL: u64 = 0x3F;
const DOWN: u64 = 1 << 2;

struct Tables {
    /// `findLight`'s opacity (at least 1; an opaque emitter 1; capped at 15).
    opac: [u8; 4096],
    /// The block light a block is on its own (its emission unless opaque).
    emit: [u8; 4096],
}

fn tables() -> &'static Tables {
    static T: OnceLock<Box<Tables>> = OnceLock::new();
    T.get_or_init(|| {
        let mut t = Box::new(Tables { opac: [0; 4096], emit: [0; 4096] });
        for id in 0..4096 {
            let o = relight::opacity_of(id as i32);
            t.opac[id] = o.min(15) as u8;
            t.emit[id] = relight::source(relight::Kind::Block, id as i32, 0, 0).clamp(0, 15) as u8;
        }
        t
    })
}

/// One section's arrays (`blocks` null: the section is missing; `frozen`: and it may not be made, see the module doc).
#[derive(Clone, Copy)]
struct Sec {
    blocks: *const u8,
    add: *const u8,
    /// Read pointers: the dense array, or the shared static slice of a uniform one (never written through: a write that changes a
    /// nibble first makes the array dense via the section's `Nibbles`, `Engine::nibs`, SECTION-UNIFORM).
    sky: *const u8,
    blk: *const u8,
    frozen: bool,
}

const MISSING: Sec = Sec {
    blocks: std::ptr::null(),
    add: std::ptr::null(),
    sky: std::ptr::null(),
    blk: std::ptr::null(),
    frozen: false,
};
const FROZEN: Sec = Sec { frozen: true, ..MISSING };

fn sec_of(s: &mut Section) -> Sec {
    assert!(s.blocks.len() >= 4096 && s.block_light.len() >= 2048, "a section with short arrays");
    Sec {
        blocks: s.blocks.as_ptr(),
        add: s.add.as_ref().filter(|a| a.len() >= 2048).map_or(std::ptr::null(), |a| a.as_ptr()),
        sky: s.sky_light.as_ref().filter(|v| v.len() >= 2048).map_or(std::ptr::null(), |v| v.as_ptr()),
        blk: s.block_light.as_ptr(),
        frozen: false,
    }
}

/// The section's own sky / block light arrays (for the write that makes a uniform one dense); `Engine::nibs` keeps them apart from `Sec`
/// so the read side stays small.
fn nibs_of(s: &mut Section) -> [*mut Nibbles; 2] {
    [s.sky_light.as_mut().filter(|v| v.len() >= 2048).map_or(std::ptr::null_mut(), |v| v as *mut Nibbles), &mut s.block_light as *mut Nibbles]
}

/// Queue entry layout: x (0..6), z (6..12), y above the floor (12..22), level (22..26), directions (26..32).
#[inline(always)]
fn enc(x: i32, yo: i32, z: i32, level: i32, dirs: u64) -> u64 {
    (x as u64) | (z as u64) << 6 | (yo as u64) << 12 | (level as u64) << 22 | dirs << 26
}

/// The run's state: the window and the queues (kept between runs to reuse their buffers).
#[derive(Default)]
pub(crate) struct Engine {
    chunks: [usize; 9],
    secs: Vec<Sec>,
    /// Per `secs` entry: the `Nibbles` of (sky, block) light.
    nibs: Vec<[*mut Nibbles; 2]>,
    has_sky: bool,
    /// The world's rows (`min_y` a multiple of 16) and the sections of one window chunk (`stride`, from section `min_y >> 4`).
    min_y: i32,
    max_y: i32,
    stride: usize,
    inc: [Vec<u64>; 2],
    dec: [Vec<u64>; 2],
    /// Per window chunk, the sections whose light a write changed during this run (bit = section index above the world's floor, i.e.
    /// `(y >> 4) - (min_y >> 4)`; in a vanilla-bounds world the section itself).
    pub changed: [u64; 9],
    /// Writes per window chunk and section (index `slot * stride + section index`).
    pub writes: Vec<u16>,
}

impl Engine {
    #[inline(always)]
    fn chunk_ptr(&self, slot: usize) -> *mut Chunk {
        self.chunks[slot] as *mut Chunk
    }

    /// Sets up the window: `win[i]` is the lit chunk at window slot `i` (`dz * 3 + dx`), or null.
    ///
    /// # Safety
    /// The pointers must be distinct live chunks that nothing else reads or writes until [`Engine::finish`].
    pub(crate) unsafe fn start(&mut self, win: [*mut Chunk; 9], has_sky: bool, min_y: i32, max_y: i32) {
        self.has_sky = has_sky;
        self.min_y = min_y;
        self.max_y = max_y;
        self.stride = ((max_y - min_y) >> 4) as usize;
        self.changed = [0; 9];
        self.writes.clear();
        self.writes.resize(9 * self.stride, 0);
        self.secs.clear();
        self.secs.resize(9 * self.stride, MISSING);
        self.nibs.clear();
        self.nibs.resize(9 * self.stride, [std::ptr::null_mut(); 2]);
        let (min_sec, max_sec) = (min_y >> 4, max_y >> 4);
        for (slot, &p) in win.iter().enumerate() {
            self.chunks[slot] = p as usize;
            if p.is_null() {
                continue;
            }
            // SAFETY: the caller's contract
            let c = unsafe { &mut *p };
            let base = slot * self.stride;
            for sy in min_sec..max_sec {
                let i = base + (sy - min_sec) as usize;
                if (0..16).contains(&sy) {
                    if let Some(s) = c.sections[sy as usize].as_deref_mut() {
                        self.secs[i] = sec_of(s);
                        self.nibs[i] = nibs_of(s);
                    }
                    continue;
                }
                // a band section: in memory (a parsed band), made on demand (a parsed band without it), or frozen (not parsed)
                self.secs[i] = match c.ext.as_deref_mut() {
                    Some(e) if e.band_parsed(sy) => match e.section_light_mut(sy) {
                        Some(sec) => {
                            self.nibs[i] = nibs_of(sec);
                            sec_of(sec)
                        }
                        None => MISSING,
                    },
                    _ => FROZEN,
                };
            }
        }
    }

    /// The rows of the run: `min_y..max_y`.
    #[inline(always)]
    fn in_rows(&self, y: i32) -> bool {
        ((y - self.min_y) as u32) < ((self.max_y - self.min_y) as u32)
    }

    /// Ends the run: no pointer is kept.
    pub(crate) fn finish(&mut self) {
        self.chunks = [0; 9];
        self.secs.clear();
    }

    #[inline(always)]
    fn present(&self, x: i32, z: i32) -> bool {
        (0..48).contains(&x) && (0..48).contains(&z) && self.chunks[((z >> 4) * 3 + (x >> 4)) as usize] != 0
    }

    #[inline(always)]
    pub(crate) fn height(&self, x: i32, z: i32) -> i32 {
        let slot = ((z >> 4) * 3 + (x >> 4)) as usize;
        // SAFETY: a present chunk (`start`'s contract)
        unsafe { (&(*self.chunk_ptr(slot)).height_map)[((z & 15) << 4 | (x & 15)) as usize] }
    }

    #[inline(always)]
    fn sec_index(&self, x: i32, y: i32, z: i32) -> usize {
        ((z >> 4) * 3 + (x >> 4)) as usize * self.stride + ((y - self.min_y) >> 4) as usize
    }

    #[inline(always)]
    fn sec(&self, x: i32, y: i32, z: i32) -> Sec {
        self.secs[self.sec_index(x, y, z)]
    }

    /// The block id of a present cell.
    #[inline(always)]
    pub(crate) fn id(&self, x: i32, y: i32, z: i32) -> usize {
        let s = self.sec(x, y, z);
        if s.blocks.is_null() {
            return 0;
        }
        let i = ((y & 15) << 8 | (z & 15) << 4 | (x & 15)) as usize;
        // SAFETY: `sec_of` checked the lengths; the arrays live as long as the run
        unsafe {
            let lower = *s.blocks.add(i) as usize;
            if s.add.is_null() {
                lower
            } else {
                let b = *s.add.add(i >> 1) as usize;
                lower | (if i & 1 == 0 { b & 15 } else { b >> 4 }) << 8
            }
        }
    }

    /// The light of a present cell (`y` inside the rows).
    #[inline(always)]
    pub(crate) fn light(&self, k: usize, x: i32, y: i32, z: i32) -> i32 {
        let s = self.sec(x, y, z);
        if s.blocks.is_null() {
            return if k == SKY && y >= self.height(x, z) { 15 } else { 0 };
        }
        let arr = if k == SKY { s.sky } else { s.blk };
        if arr.is_null() {
            return 0;
        }
        let i = ((y & 15) << 8 | (z & 15) << 4 | (x & 15)) as usize;
        // SAFETY: as in `id`
        let b = unsafe { *arr.add(i >> 1) } as i32;
        if i & 1 == 0 { b & 15 } else { b >> 4 & 15 }
    }

    /// Writes the light of a present cell; a missing section is created for a value above its implicit one.
    #[inline]
    pub(crate) fn set(&mut self, k: usize, x: i32, y: i32, z: i32, v: i32) {
        if k == SKY && !self.has_sky {
            return;
        }
        let slot = ((z >> 4) * 3 + (x >> 4)) as usize;
        let si = self.sec_index(x, y, z);
        let mut s = self.secs[si];
        if s.blocks.is_null() {
            let implicit = if k == SKY && y >= self.height(x, z) { 15 } else { 0 };
            if v <= implicit || s.frozen {
                return;
            }
            // SAFETY: a present chunk; the new section's heap arrays stay where they are for the rest of the run
            let c = unsafe { &mut *self.chunk_ptr(slot) };
            let sy = y >> 4;
            if (0..16).contains(&sy) {
                let mut sec = Section::new(sy << 4, self.has_sky);
                if self.has_sky {
                    init_section_sky(&mut sec, &c.height_map);
                }
                let mut b = Box::new(sec);
                s = sec_of(&mut b);
                self.nibs[si] = nibs_of(&mut b);
                c.sections[sy as usize] = Some(b);
            } else {
                let heights = &c.height_map;
                let Some(sec) = c.ext.as_deref_mut().and_then(|e| e.section_or_create(sy, self.has_sky)) else {
                    self.secs[si] = FROZEN;
                    return;
                };
                if self.has_sky {
                    init_section_sky(sec, heights);
                }
                s = sec_of(sec);
                self.nibs[si] = nibs_of(sec);
            }
            self.secs[si] = s;
            // (every value of the new section is what the missing one read: only the write below changes one)
        }
        let arr = if k == SKY { s.sky } else { s.blk };
        let i = ((y & 15) << 8 | (z & 15) << 4 | (x & 15)) as usize;
        // SAFETY: as in `id`
        unsafe {
            let b = *arr.add(i >> 1) as i32;
            let (old, nb) = if i & 1 == 0 { (b & 15, b & 0xF0 | v & 15) } else { (b >> 4 & 15, b & 15 | (v & 15) << 4) };
            if old != v {
                // a uniform array reads through a static slice: make it dense first (the section's own `Nibbles`, which outlives the run)
                let nib = self.nibs[si][(k != SKY) as usize];
                let base = if (*nib).is_dense() {
                    arr as *mut u8
                } else {
                    let d = (*nib).make_dense().as_mut_ptr();
                    if k == SKY {
                        self.secs[si].sky = d;
                    } else {
                        self.secs[si].blk = d;
                    }
                    d
                };
                *base.add(i >> 1) = nb as u8;
                let sec_i = si - slot * self.stride;
                self.changed[slot] |= 1 << sec_i;
                let w = &mut self.writes[si];
                *w = w.saturating_add(1);
            }
        }
    }

    /// What a present cell is on its own: 15 under open sky (sky light), its emission (block light).
    #[inline(always)]
    fn source(&self, k: usize, x: i32, y: i32, z: i32, id: usize) -> i32 {
        if k == SKY {
            if y >= self.height(x, z) { 15 } else { 0 }
        } else {
            tables().emit[id] as i32
        }
    }

    /// `findLight` of a present cell (absent neighbours give nothing).
    pub(crate) fn find(&self, k: usize, x: i32, y: i32, z: i32) -> i32 {
        let id = self.id(x, y, z);
        let src = self.source(k, x, y, z, id);
        if k == SKY && src == 15 {
            return 15;
        }
        let op = tables().opac[id] as i32;
        if op >= 15 || src >= 14 {
            return src;
        }
        let mut best = src;
        for (dx, dy, dz) in DIRS {
            let (nx, ny, nz) = (x + dx, y + dy, z + dz);
            if !self.in_rows(ny) || !self.present(nx, nz) {
                continue;
            }
            best = best.max(self.light(k, nx, ny, nz) - op);
        }
        best
    }

    #[inline(always)]
    pub(crate) fn push_inc(&mut self, k: usize, x: i32, y: i32, z: i32, level: i32, dirs: u64) {
        self.inc[k].push(enc(x, y - self.min_y, z, level, dirs));
    }

    #[inline(always)]
    pub(crate) fn push_dec(&mut self, k: usize, x: i32, y: i32, z: i32, level: i32, dirs: u64) {
        self.dec[k].push(enc(x, y - self.min_y, z, level, dirs));
    }

    /// A cell whose block changed (or whose light disagrees with its neighbours): it takes its `findLight`; a fall withdraws what it
    /// fed, a rise spreads.
    pub(crate) fn seed_cell(&mut self, k: usize, x: i32, y: i32, z: i32) {
        let old = self.light(k, x, y, z);
        let new = self.find(k, x, y, z);
        if new < old {
            let id = self.id(x, y, z);
            let src = self.source(k, x, y, z, id);
            self.set(k, x, y, z, src);
            self.push_dec(k, x, y, z, old, ALL);
            if src > 1 {
                self.push_inc(k, x, y, z, src, ALL);
            }
        } else if new > old {
            self.set(k, x, y, z, new);
            if new > 1 {
                self.push_inc(k, x, y, z, new, ALL);
            }
        }
    }

    /// The sky light of the column (x, z) after its height changed from `old` to the stored one: cells that gained the open sky are 15
    /// and spread, cells that lost it withdraw their 15 (a missing section's cell held it implicitly).
    pub(crate) fn column_changed(&mut self, x: i32, z: i32, old: i32) {
        let new = self.height(x, z);
        if new > old {
            for y in old.max(self.min_y)..new.min(self.max_y) {
                self.set(SKY, x, y, z, 0);
                self.push_dec(SKY, x, y, z, 15, ALL);
            }
        } else {
            for y in new.max(self.min_y)..old.min(self.max_y) {
                self.set(SKY, x, y, z, 15);
                self.push_inc(SKY, x, y, z, 15, ALL);
            }
        }
    }

    /// Initial lighting of the centre chunk (cleared beforehand: its sky 15 at or above the height, the rest 0): its sources and the lit
    /// neighbours' border light are queued (`top`: one above the highest block of the centre and its neighbours, the scan bound).
    pub(crate) fn seed_chunk(&mut self, top: i32) {
        let t = tables();
        // the open sky spreads where a neighbour column is higher, and down from the first cell
        if self.has_sky {
            for z in 16..32 {
                for x in 16..32 {
                    let h = self.height(x, z);
                    let mut hn = [0; 4];
                    for (i, d) in [0usize, 1, 4, 5].into_iter().enumerate() {
                        let (nx, nz) = (x + DIRS[d].0, z + DIRS[d].2);
                        hn[i] = if self.present(nx, nz) { self.height(nx, nz) } else { 0 };
                    }
                    let hmax = hn.iter().copied().max().unwrap().max(h + 1).min(self.max_y);
                    for y in h.max(self.min_y)..hmax {
                        let mut dirs = if y == h { DOWN } else { 0 };
                        for (i, d) in [0usize, 1, 4, 5].into_iter().enumerate() {
                            if hn[i] > y {
                                dirs |= 1 << d;
                            }
                        }
                        if dirs != 0 {
                            self.push_inc(SKY, x, y, z, 15, dirs);
                        }
                    }
                }
            }
        }
        // the emitters
        for si in 0..self.stride {
            let s = self.secs[4 * self.stride + si];
            if s.blocks.is_null() {
                continue;
            }
            let y0 = self.min_y + ((si as i32) << 4);
            for i in 0..4096usize {
                // SAFETY: as in `id`
                let lower = unsafe { *s.blocks.add(i) } as usize;
                let id = if s.add.is_null() {
                    lower
                } else {
                    let b = unsafe { *s.add.add(i >> 1) } as usize;
                    lower | (if i & 1 == 0 { b & 15 } else { b >> 4 }) << 8
                };
                let e = t.emit[id] as i32;
                if e > 0 {
                    let (x, y, z) = (16 + (i & 15) as i32, y0 + (i >> 8) as i32, 16 + (i >> 4 & 15) as i32);
                    self.set(BLOCK, x, y, z, e);
                    if e > 1 {
                        self.push_inc(BLOCK, x, y, z, e, ALL);
                    }
                }
            }
        }
        // the lit neighbours' border light flows in
        for d in [0usize, 1, 4, 5] {
            let (dx, dz) = (DIRS[d].0, DIRS[d].2);
            if !self.present(16 + dx * 16, 16 + dz * 16) {
                continue;
            }
            // the neighbour's cells beside the centre, and the direction towards it
            let toward = 1u64 << (d ^ 1);
            for t2 in 0..16 {
                let (x, z) = match d {
                    0 => (15, 16 + t2),
                    1 => (32, 16 + t2),
                    4 => (16 + t2, 15),
                    _ => (16 + t2, 32),
                };
                for y in self.min_y..top {
                    for k in [SKY, BLOCK] {
                        if k == SKY && !self.has_sky {
                            continue;
                        }
                        let v = self.light(k, x, y, z);
                        if v > 1 {
                            self.push_inc(k, x, y, z, v, toward);
                        }
                    }
                }
            }
        }
    }

    /// The cells of the lit neighbours beside the centre chunk that disagree with `findLight` are seeded as changed cells.
    pub(crate) fn seed_edges(&mut self, top: i32) {
        for d in [0usize, 1, 4, 5] {
            let (dx, dz) = (DIRS[d].0, DIRS[d].2);
            if !self.present(16 + dx * 16, 16 + dz * 16) {
                continue;
            }
            for t2 in 0..16 {
                let (x, z) = match d {
                    0 => (15, 16 + t2),
                    1 => (32, 16 + t2),
                    4 => (16 + t2, 15),
                    _ => (16 + t2, 32),
                };
                for y in self.min_y..top {
                    for k in [SKY, BLOCK] {
                        if (k == SKY && !self.has_sky) || self.find(k, x, y, z) == self.light(k, x, y, z) {
                            continue;
                        }
                        self.seed_cell(k, x, y, z);
                    }
                }
            }
        }
    }

    /// Drains one layer's queues: the decreases, then the increases.
    fn run_layer(&mut self, k: usize) {
        let t = tables();
        let mut h = 0;
        while h < self.dec[k].len() {
            let e = self.dec[k][h];
            h += 1;
            let (x, z, y) = ((e & 63) as i32, (e >> 6 & 63) as i32, (e >> 12 & 1023) as i32 + self.min_y);
            let level = (e >> 22 & 15) as i32;
            let dirs = e >> 26 & ALL;
            for (d, &(dx, dy, dz)) in DIRS.iter().enumerate() {
                if dirs & 1 << d == 0 {
                    continue;
                }
                let (nx, ny, nz) = (x + dx, y + dy, z + dz);
                if !self.in_rows(ny) || !self.present(nx, nz) {
                    continue;
                }
                let cur = self.light(k, nx, ny, nz);
                if cur == 0 {
                    continue;
                }
                let id = self.id(nx, ny, nz);
                if cur <= level - t.opac[id] as i32 {
                    // (it may have been fed by this cell: back to its own source, what it fed is withdrawn in turn)
                    let src = self.source(k, nx, ny, nz, id);
                    self.set(k, nx, ny, nz, src);
                    if cur > src {
                        self.push_dec(k, nx, ny, nz, cur, ALL ^ 1 << (d ^ 1));
                    }
                    if src > 1 {
                        self.push_inc(k, nx, ny, nz, src, ALL);
                    }
                } else if cur > 1 {
                    // (it stands on its own: it refills what was cleared)
                    self.push_inc(k, nx, ny, nz, cur, ALL);
                }
            }
        }
        self.dec[k].clear();
        let mut h = 0;
        while h < self.inc[k].len() {
            let e = self.inc[k][h];
            h += 1;
            let (x, z, y) = ((e & 63) as i32, (e >> 6 & 63) as i32, (e >> 12 & 1023) as i32 + self.min_y);
            let level = (e >> 22 & 15) as i32;
            let dirs = e >> 26 & ALL;
            if self.light(k, x, y, z) != level {
                continue;
            }
            for (d, &(dx, dy, dz)) in DIRS.iter().enumerate() {
                if dirs & 1 << d == 0 {
                    continue;
                }
                let (nx, ny, nz) = (x + dx, y + dy, z + dz);
                if !self.in_rows(ny) || !self.present(nx, nz) {
                    continue;
                }
                let cur = self.light(k, nx, ny, nz);
                if cur >= level - 1 {
                    continue;
                }
                let v = level - t.opac[self.id(nx, ny, nz)] as i32;
                if v > cur {
                    self.set(k, nx, ny, nz, v);
                    if v > 1 {
                        self.push_inc(k, nx, ny, nz, v, ALL ^ 1 << (d ^ 1));
                    }
                }
            }
        }
        self.inc[k].clear();
    }

    /// Runs the queued work of one layer.
    pub(crate) fn run(&mut self, k: usize) {
        if k == SKY && !self.has_sky {
            self.inc[k].clear();
            self.dec[k].clear();
            return;
        }
        self.run_layer(k);
    }

    pub(crate) fn has_sky(&self) -> bool {
        self.has_sky
    }
}

/// A section's sky light set to the implicit values of a missing one: 15 at or above the column's height, 0 below.
pub(crate) fn init_section_sky(s: &mut Section, height_map: &[i32]) {
    let y0 = s.offset_y();
    if s.sky_light.is_none() {
        return;
    }
    // SECTION-UNIFORM: a section wholly at or above every column's height is all 15, wholly below all 0 (no dense array made)
    let (lo, hi) = height_map.iter().take(256).fold((i32::MAX, i32::MIN), |(lo, hi), &h| (lo.min(h), hi.max(h)));
    if hi <= y0 {
        s.sky_light.as_mut().expect("sky").fill(0xFF);
        return;
    }
    if lo >= y0 + 16 {
        s.sky_light.as_mut().expect("sky").fill(0);
        return;
    }
    let Some(sky) = s.sky_light.as_mut() else { return };
    for lz in 0..16 {
        for lx in 0..16 {
            let h = height_map[(lz << 4 | lx) as usize];
            for ly in 0..16 {
                let v: u8 = if y0 + ly >= h { 15 } else { 0 };
                let i = (ly << 8 | lz << 4 | lx) as usize;
                let b = &mut sky[i >> 1];
                *b = if i & 1 == 0 { *b & 0xF0 | v } else { *b & 15 | v << 4 };
            }
        }
    }
}

/// `block::light` / `opacity` are what the tables hold (kept close to the tables for the tests).
#[cfg(test)]
mod tests {
    use super::*;
    use crate::block;

    #[test]
    fn the_tables_are_find_lights_rules() {
        let t = tables();
        for id in 0..256 {
            assert_eq!(t.opac[id] as i32, relight::opacity_of(id as i32).min(15), "opacity {id}");
            assert_eq!(t.emit[id] as i32, relight::source(relight::Kind::Block, id as i32, 0, 0), "emission {id}");
        }
        assert_eq!(t.emit[89], 15, "glowstone emits although opaque");
        assert_eq!(t.opac[1], 15);
        assert!(block::light(50) == 14 && t.emit[50] == 14);
    }
}
