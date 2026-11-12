//! The client relight for drawing (VK-L; **not vanilla**, an extension: launcher option `client_relight`, default off).
//!
//! Vanilla leaves light values stale (dark lava lakes, shadows under overhangs, trees whose chunk was sent before they grew:
//! `docs/decisions/pending/vk-l-relight.md` shows where they come from) until some block update nearby makes the game
//! recompute them. This overlay keeps a second set of light values per loaded chunk, computed from the client's blocks with the
//! same rule vanilla's own `World.updateLight` converges to ([`mc_core::relight`]: Starlight's queue algorithm over `findLight`),
//! and the drawing reads them where it would have read the world's: the mesher (`ChunkMapView::light` and
//! `raw_brightness`), the entity and particle brightness (`Game::light_color`, `raw_brightness`), the rain splash. Levels, the
//! brightness table and shading are vanilla's: only the values differ, and only where vanilla's were stale.
//!
//! The client `World`'s own light is never touched (it stays what the server sent and the client's vanilla updates make), and
//! neither is the server's. A chunk without overlay data (before its arrival hook ran, or with the option off) is read from the
//! world as before, so with the option off every read costs one atomic load and the output is vanilla's.
//!
//! Hooks (all in `net_client/chunks.rs`, where the client world changes): [`on_chunk_loaded`] (packets 51 / 56: the chunk's
//! sources are set, light from the neighbours already loaded flows in and the chunk's own flows out: pure increases),
//! [`on_chunk_unloaded`] (the light the chunk fed into its neighbours is withdrawn), [`on_block_changed`] (packets 52 / 53 and the
//! client's own predictions: Starlight's decrease / increase queues around the cell, the sky column re-derived). Sections whose
//! drawn light changed are pushed to the world's `light_dirty` log, which the render chunk queue already follows.
//!
//! What the overlay does not know is what lies beyond the loaded chunks: light that would enter from an unloaded chunk is missing
//! within 15 blocks of the edge of the loaded area until that chunk arrives (then it flows in).

use crate::gfx_options;
use mc_core::chunk::Chunk;
use mc_core::pos_hash::ChunkMap;
use mc_core::relight::{BlockGrid, Kind, LightGrid, Relighter};
use mc_core::world::World;
use std::sync::{RwLock, RwLockReadGuard};

/// One section's light: 2048 bytes, two cells a byte (`y << 8 | z << 4 | x`).
type Nibbles = Box<[u8; 2048]>;

/// The overlay's light of one chunk.
#[derive(Clone)]
pub struct LightChunk {
    /// All 16 sections are there in a live chunk (a copy for a mesh worker holds only the sections it reads).
    sky: [Option<Nibbles>; 16],
    /// `None`: all zero.
    block: [Option<Nibbles>; 16],
    /// The height of each column (`z << 4 | x`): the first y with open sky, from the blocks.
    heights: [u16; 256],
    /// HZ-1: the revision of this chunk's overlay: a number no overlay chunk has had when it is made, bumped on every change of its light or heights
    /// (`set`, `block_changed`). A mesh worker's copy keeps the revision it was copied at, so equal revisions mean equal cells.
    rev: u64,
}

/// The next fresh revision (process-wide: an overlay that starts over never repeats one).
fn fresh_rev() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) << 32
}

fn nib(a: &[u8; 2048], i: usize) -> i32 {
    ((a[i >> 1] >> ((i & 1) * 4)) & 15) as i32
}

fn nib_set(a: &mut [u8; 2048], i: usize, v: i32) -> bool {
    let b = &mut a[i >> 1];
    let old = if i & 1 == 0 { *b & 15 } else { *b >> 4 };
    let v = v as u8 & 15;
    if old == v {
        return false;
    }
    *b = if i & 1 == 0 { *b & 0xF0 | v } else { *b & 0x0F | v << 4 };
    true
}

/// The height of a column of a client chunk: the first y above its highest block with opacity above 0.
fn column_height(c: &Chunk, lx: i32, lz: i32) -> u16 {
    let top = (c.highest_section_offset() + 16).min(256);
    for y in (0..top).rev() {
        if mc_core::block::opacity(c.get_block(lx, y, lz)) != 0 {
            return (y + 1) as u16;
        }
    }
    0
}

impl LightChunk {
    /// A chunk's overlay before any light flows: sky light 15 from each column's height up (none in a dimension without sky),
    /// nothing else.
    pub(crate) fn new(c: &Chunk, has_sky: bool) -> Self {
        let mut heights = [0u16; 256];
        for lz in 0..16 {
            for lx in 0..16 {
                heights[(lz << 4 | lx) as usize] = column_height(c, lx, lz);
            }
        }
        let top = heights.iter().copied().max().unwrap_or(0) as i32;
        let mut sky: [Option<Nibbles>; 16] = Default::default();
        for (s, slot) in sky.iter_mut().enumerate() {
            let mut a: Nibbles = Box::new([0; 2048]);
            if !has_sky {
                // (all dark)
            } else if s as i32 * 16 >= top {
                a.fill(0xFF);
            } else {
                for y in 0..16usize {
                    for (col, &h) in heights.iter().enumerate() {
                        if (s * 16 + y) as u16 >= h {
                            nib_set(&mut a, y << 8 | col, 15);
                        }
                    }
                }
            }
            *slot = Some(a);
        }
        Self { sky, block: Default::default(), heights, rev: fresh_rev() }
    }

    /// Whether the copy `b` (sections `lo..=hi` only) holds what this chunk holds there.
    fn same_cells(&self, b: &LightChunk, lo: i32, hi: i32) -> bool {
        self.heights == b.heights && (lo.max(0)..=hi.min(15)).all(|s| self.sky[s as usize] == b.sky[s as usize] && self.block[s as usize] == b.block[s as usize])
    }

    /// Bumps the revision (a write that did not come through `set`; the tests).
    #[cfg(test)]
    fn touch(&mut self) {
        self.rev = self.rev.wrapping_add(1);
    }

    fn get(&self, kind: Kind, lx: i32, y: i32, lz: i32) -> i32 {
        let (s, i) = ((y >> 4) as usize, ((y & 15) << 8 | lz << 4 | lx) as usize);
        match kind {
            Kind::Sky => self.sky[s].as_ref().map_or(0, |a| nib(a, i)),
            Kind::Block => self.block[s].as_ref().map_or(0, |a| nib(a, i)),
        }
    }

    /// Whether the value changed.
    fn set(&mut self, kind: Kind, lx: i32, y: i32, lz: i32, v: i32) -> bool {
        let (s, i) = ((y >> 4) as usize, ((y & 15) << 8 | lz << 4 | lx) as usize);
        let changed = match kind {
            Kind::Sky => match self.sky[s].as_mut() {
                Some(a) => nib_set(a, i, v),
                None => false,
            },
            Kind::Block => {
                if self.block[s].is_none() && v == 0 {
                    return false;
                }
                nib_set(self.block[s].get_or_insert_with(|| Box::new([0; 2048])), i, v)
            }
        };
        self.rev += changed as u64;
        changed
    }
}

/// The overlay: the light of every loaded chunk.
#[derive(Clone)]
pub struct LightMap {
    has_sky: bool,
    chunks: ChunkMap<LightChunk>,
}

/// The blocks of the client world and the overlay's light as a relight grid.
struct Grid<'a> {
    blocks: &'a ChunkMap<Chunk>,
    map: &'a mut LightMap,
    /// The sections (and their neighbours across a section side) whose light changed.
    touched: Vec<(i32, i32, i32)>,
}

impl BlockGrid for Grid<'_> {
    fn id(&self, x: i32, y: i32, z: i32) -> Option<i32> {
        let k = (x >> 4, z >> 4);
        self.map.chunks.get(&k)?;
        Some(self.blocks.get(&k)?.get_block(x & 15, y, z & 15))
    }

    fn height(&self, x: i32, z: i32) -> i32 {
        if !self.map.has_sky {
            // (a dimension without sky: no cell sees it)
            return 256;
        }
        self.map.chunks.get(&(x >> 4, z >> 4)).map_or(256, |c| c.heights[((z & 15) << 4 | (x & 15)) as usize] as i32)
    }

    fn block_top(&self, cx: i32, cz: i32) -> i32 {
        self.blocks.get(&(cx, cz)).map_or(0, |c| c.highest_section_offset() + 16)
    }
}

impl LightGrid for Grid<'_> {
    fn light(&self, kind: Kind, x: i32, y: i32, z: i32) -> i32 {
        self.map.chunks.get(&(x >> 4, z >> 4)).map_or(0, |c| c.get(kind, x & 15, y, z & 15))
    }

    fn set_light(&mut self, kind: Kind, x: i32, y: i32, z: i32, v: i32) {
        let Some(c) = self.map.chunks.get_mut(&(x >> 4, z >> 4)) else { return };
        if c.set(kind, x & 15, y, z & 15, v) {
            let (lx, ly, lz) = (x & 15, y & 15, z & 15);
            let (sx, sy, sz) = (x >> 4, y >> 4, z >> 4);
            // (a drawn cell reads its neighbours: a change on a section's side marks the section beside it too)
            let edge = |l: i32| if l == 0 { -1 } else if l == 15 { 1 } else { 0 };
            for (dx, dy, dz) in [(edge(lx), 0, 0), (0, edge(ly), 0), (0, 0, edge(lz))] {
                if (dx, dy, dz) != (0, 0, 0) {
                    self.touched.push((sx + dx, sy + dy, sz + dz));
                }
            }
            if self.touched.last() != Some(&(sx, sy, sz)) {
                self.touched.push((sx, sy, sz));
            }
        }
    }

    fn fill_sky_above(&mut self, _x: i32, _z: i32, _from_y: i32) {
        // (a new chunk's overlay starts with open sky lit)
    }
}

impl LightMap {
    pub fn new(has_sky: bool) -> Self {
        Self { has_sky, chunks: ChunkMap::default() }
    }

    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }

    pub fn has_chunk(&self, cx: i32, cz: i32) -> bool {
        self.chunks.contains_key(&(cx, cz))
    }

    /// The overlay's light at a cell (y 0..255), or `None` where the chunk has no overlay.
    pub fn get(&self, kind: Kind, x: i32, y: i32, z: i32) -> Option<i32> {
        self.chunks.get(&(x >> 4, z >> 4)).map(|c| c.get(kind, x & 15, y, z & 15))
    }

    /// The (sky, block) light at a cell (y 0..255), or `None` where the chunk has no overlay.
    pub fn cell(&self, x: i32, y: i32, z: i32) -> Option<(i32, i32)> {
        self.chunks.get(&(x >> 4, z >> 4)).map(|c| (c.get(Kind::Sky, x & 15, y, z & 15), c.get(Kind::Block, x & 15, y, z & 15)))
    }

    /// The sections (chunk x, section, chunk z) the relight changed, sorted and without repeats.
    fn dirty(mut touched: Vec<(i32, i32, i32)>) -> Vec<(i32, i32, i32)> {
        touched.retain(|t| (0..16).contains(&t.1));
        touched.sort_unstable();
        touched.dedup();
        touched
    }

    /// The border light the chunk (cx, cz) fed its loaded neighbours, as decrease entries (it is about to go).
    fn withdraw(&self, cx: i32, cz: i32, r: &mut Relighter) {
        let Some(old) = self.chunks.get(&(cx, cz)) else { return };
        for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
            if !self.chunks.contains_key(&(cx + dx, cz + dz)) {
                continue;
            }
            for t in 0..16 {
                let (lx, lz) = match (dx, dz) {
                    (-1, 0) => (0, t),
                    (1, 0) => (15, t),
                    (0, -1) => (t, 0),
                    _ => (t, 15),
                };
                for y in 0..256 {
                    for kind in [Kind::Sky, Kind::Block] {
                        let l = old.get(kind, lx, y, lz);
                        if l > 0 {
                            r.push_decrease(kind, (cx << 4) + lx, y, (cz << 4) + lz, l);
                        }
                    }
                }
            }
        }
    }

    /// A chunk arrived (or was sent again): `blocks` holds it. Returns the sections whose light changed (the chunk's own included).
    pub fn chunk_loaded(&mut self, blocks: &ChunkMap<Chunk>, cx: i32, cz: i32) -> Vec<(i32, i32, i32)> {
        self.chunk_loaded_with(blocks, cx, cz, None)
    }

    /// [`Self::chunk_loaded`] with the chunk's first light (`LightChunk::new` of its blocks, made on the decoder thread: C7 `chunk_prep_thread`).
    pub fn chunk_loaded_with(&mut self, blocks: &ChunkMap<Chunk>, cx: i32, cz: i32, prepared: Option<LightChunk>) -> Vec<(i32, i32, i32)> {
        let Some(c) = blocks.get(&(cx, cz)) else { return Vec::new() };
        // WG-D6: the overlay covers the core band only; a chunk with bands is drawn with the light the server sent (readers find no entry)
        if c.ext.is_some() {
            return Vec::new();
        }
        let mut touched = Vec::new();
        if self.chunks.contains_key(&(cx, cz)) {
            // sent again: what the old one fed its neighbours goes first
            let mut r = Relighter::new();
            self.withdraw(cx, cz, &mut r);
            self.chunks.remove(&(cx, cz));
            let mut g = Grid { blocks, map: self, touched: Vec::new() };
            r.run(&mut g);
            touched = g.touched;
        }
        let first = match prepared {
            // (the revision is the one this thread would have drawn: a number no overlay chunk has had)
            Some(mut l) => {
                l.rev = fresh_rev();
                crate::frame_log::count("#chunk_prelit", 1);
                l
            }
            None => LightChunk::new(c, self.has_sky),
        };
        self.chunks.insert((cx, cz), first);
        let mut r = Relighter::new();
        let mut g = Grid { blocks, map: self, touched };
        r.chunk_loaded(&mut g, cx, cz);
        r.run(&mut g);
        let mut touched = g.touched;
        touched.extend((0..16).map(|s| (cx, s, cz)));
        Self::dirty(touched)
    }

    /// A chunk went (`blocks` no longer holds it). Returns the sections whose light changed.
    pub fn chunk_unloaded(&mut self, blocks: &ChunkMap<Chunk>, cx: i32, cz: i32) -> Vec<(i32, i32, i32)> {
        let mut r = Relighter::new();
        self.withdraw(cx, cz, &mut r);
        if self.chunks.remove(&(cx, cz)).is_none() {
            return Vec::new();
        }
        let mut g = Grid { blocks, map: self, touched: Vec::new() };
        r.run(&mut g);
        Self::dirty(g.touched)
    }

    /// The block at (x, y, z) changed (`blocks` holds the new one). Returns the sections whose light changed.
    pub fn block_changed(&mut self, blocks: &ChunkMap<Chunk>, x: i32, y: i32, z: i32) -> Vec<(i32, i32, i32)> {
        let k = (x >> 4, z >> 4);
        let (Some(lc), Some(c)) = (self.chunks.get_mut(&k), blocks.get(&k)) else { return Vec::new() };
        let col = ((z & 15) << 4 | (x & 15)) as usize;
        let old_h = lc.heights[col] as i32;
        lc.heights[col] = column_height(c, x & 15, z & 15);
        lc.rev += 1;
        let old_h = if self.has_sky { old_h } else { 256 };
        let mut r = Relighter::new();
        let mut g = Grid { blocks, map: self, touched: Vec::new() };
        r.block_changed(&mut g, x, y, z, old_h);
        r.run(&mut g);
        Self::dirty(g.touched)
    }

    /// The overlay of the 3 x 3 chunks round (cx, cz), sections `lo..=hi` only, for a mesh worker.
    #[cfg_attr(not(feature = "perf-layer"), allow(dead_code))]
    pub fn window(&self, cx: i32, cz: i32, lo: i32, hi: i32) -> LightMap {
        let mut out = LightMap::new(self.has_sky);
        for dz in -1..=1 {
            for dx in -1..=1 {
                let k = (cx.wrapping_add(dx), cz.wrapping_add(dz));
                if let Some(c) = self.chunks.get(&k) {
                    let mut t = LightChunk { sky: Default::default(), block: Default::default(), heights: c.heights, rev: c.rev };
                    for s in lo.max(0)..=hi.min(15) {
                        t.sky[s as usize] = c.sky[s as usize].clone();
                        t.block[s as usize] = c.block[s as usize].clone();
                    }
                    out.chunks.insert(k, t);
                }
            }
        }
        out
    }

    /// Whether a [`LightMap::window`] copy still equals this map.
    #[cfg_attr(not(feature = "perf-layer"), allow(dead_code))]
    pub fn window_matches(&self, copy: &LightMap, cx: i32, cz: i32, lo: i32, hi: i32, check: bool) -> bool {
        for dz in -1..=1 {
            for dx in -1..=1 {
                let k = (cx.wrapping_add(dx), cz.wrapping_add(dz));
                match (self.chunks.get(&k), copy.chunks.get(&k)) {
                    (None, None) => {}
                    (Some(a), Some(b)) => {
                        // (HZ-1: the same revision is the same cells; the cross-check compares them anyway)
                        let same = if crate::mesh_rev::use_rev() && a.rev == b.rev && !check {
                            crate::mesh_rev::count_rev(true);
                            true
                        } else {
                            let same = a.same_cells(b, lo, hi);
                            if crate::mesh_rev::use_rev() && a.rev == b.rev {
                                crate::mesh_rev::rev_agrees(same, "light");
                            } else {
                                crate::mesh_rev::count_rev(false);
                            }
                            same
                        };
                        if !same {
                            return false;
                        }
                    }
                    _ => return false,
                }
            }
        }
        true
    }
}

/// The overlay as the drawing code holds it: the process-wide map under a read lock, or a worker's copy.
pub enum OverlayRef<'a> {
    Held(RwLockReadGuard<'a, LightMap>),
    Copy(&'a LightMap),
}

impl std::ops::Deref for OverlayRef<'_> {
    type Target = LightMap;
    fn deref(&self) -> &LightMap {
        match self {
            OverlayRef::Held(g) => g,
            OverlayRef::Copy(m) => m,
        }
    }
}

#[cfg(not(test))]
fn global() -> &'static RwLock<LightMap> {
    static MAP: std::sync::OnceLock<RwLock<LightMap>> = std::sync::OnceLock::new();
    MAP.get_or_init(|| RwLock::new(LightMap::new(true)))
}

/// Test builds: the overlay of the test's own thread. Tests share a process, so one process-wide overlay let the chunks, resets and
/// restarts of the other tests into this one's; each test runs on its own thread, and the map it leaks is small.
#[cfg(test)]
fn global() -> &'static RwLock<LightMap> {
    thread_local! {
        static MAP: &'static RwLock<LightMap> = Box::leak(Box::new(RwLock::new(LightMap::new(true))));
    }
    MAP.with(|m| *m)
}

// Test builds: the relight option of this thread, when a test sets it (`None`: the process's live value). The live value is shared
// by the whole process (another test switches it while this one loads chunks), so the tests set it here.
#[cfg(test)]
thread_local! {
    static OPTION_HERE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Test builds: sets this thread's option (see `OPTION_HERE`).
#[cfg(test)]
pub(crate) fn set_option_here(on: Option<bool>) {
    OPTION_HERE.with(|c| c.set(on));
}

/// Whether the option is on.
pub fn enabled() -> bool {
    #[cfg(test)]
    if let Some(on) = OPTION_HERE.with(|c| c.get()) {
        return on;
    }
    gfx_options::client_relight()
}

/// The overlay for a read, or `None` (option off, or nothing loaded). Held for the read only: the hooks below write from the
/// same thread, never while a view is alive.
pub fn read() -> Option<OverlayRef<'static>> {
    if !enabled() {
        return None;
    }
    let g = global().read().unwrap_or_else(|e| e.into_inner());
    if g.is_empty() {
        return None;
    }
    Some(OverlayRef::Held(g))
}

/// A new client world (a login or a dimension change): the overlay starts empty.
pub fn reset(has_sky: bool) {
    if !enabled() {
        return;
    }
    *global().write().unwrap_or_else(|e| e.into_inner()) = LightMap::new(has_sky);
}

/// A world was left: the overlay's chunks are freed (whether or not the option is on).
pub fn release() {
    *global().write().unwrap_or_else(|e| e.into_inner()) = LightMap::new(true);
}

/// The overlay for a world (a map made for another kind of sky starts over).
fn with_map<R>(world: &World, f: impl FnOnce(&mut LightMap) -> R) -> R {
    let mut g = global().write().unwrap_or_else(|e| e.into_inner());
    if g.has_sky != world.has_sky_light {
        *g = LightMap::new(world.has_sky_light);
    }
    f(&mut g)
}

/// The sections to the world's render log (`notifyLightChanged` at their middle marks the section).
fn mark(world: &mut World, dirty: Vec<(i32, i32, i32)>) {
    if world.track_dirty {
        world.light_dirty.extend(dirty.into_iter().map(|(cx, sy, cz)| (cx * 16 + 8, sy * 16 + 8, cz * 16 + 8)));
    }
}

/// LIVE-GFX: the option was switched while the game runs. The overlay starts empty and, with the option on, takes every chunk of `chunks`
/// (as at the start of a scene); with the option off it stays empty, so the hooks and the readers find nothing.
pub fn restart(chunks: &ChunkMap<Chunk>, has_sky: bool) {
    *global().write().unwrap_or_else(|e| e.into_inner()) = LightMap::new(has_sky);
    ensure_loaded(chunks, has_sky);
}

/// The overlay holds every chunk of `chunks` (a world that was not built from packets: a scene's, a saved world viewed): the ones it
/// lacks are loaded, in position order. Nothing with the option off.
pub fn ensure_loaded(chunks: &ChunkMap<Chunk>, has_sky: bool) {
    if !enabled() {
        return;
    }
    let mut g = global().write().unwrap_or_else(|e| e.into_inner());
    if g.has_sky != has_sky {
        *g = LightMap::new(has_sky);
    }
    let mut keys: Vec<(i32, i32)> = chunks.keys().copied().filter(|k| !g.has_chunk(k.0, k.1)).collect();
    keys.sort_unstable();
    for (cx, cz) in keys {
        g.chunk_loaded(chunks, cx, cz);
    }
    if std::env::var_os("MC_RELIGHT_REPORT").is_some() {
        report(&g, chunks);
    }
}

/// `MC_RELIGHT_REPORT=1`: what the overlay changes against the world's own light, and air cells the world leaves dark beside a
/// bright source (spots for before / after screenshots), on stderr.
fn report(m: &LightMap, chunks: &ChunkMap<Chunk>) {
    let (mut lit, mut dimmed, mut cells) = ([0u64; 2], [0u64; 2], 0u64);
    type Spot = (i32, i32, i32, i32, i32, i32, i32, i32);
    let mut spots: Vec<Spot> = Vec::new();
    let mut keys: Vec<&(i32, i32)> = chunks.keys().collect();
    keys.sort();
    for &(cx, cz) in keys {
        let c = &chunks[&(cx, cz)];
        for lz in 0..16 {
            for lx in 0..16 {
                for y in 0..256 {
                    let (x, z) = ((cx << 4) + lx, (cz << 4) + lz);
                    let Some((os, ob)) = m.cell(x, y, z) else { continue };
                    let (ws, wb) = match &c.sections[(y >> 4) as usize] {
                        Some(sec) => (if sec.sky_light.is_some() { sec.get_sky_light(lx, y & 15, lz) } else { 0 }, sec.get_block_light(lx, y & 15, lz)),
                        None => (if c.has_sky_access_at(lx, y, lz) { 15 } else { 0 }, 0),
                    };
                    cells += 1;
                    for (k, (o, w)) in [(os, ws), (ob, wb)].into_iter().enumerate() {
                        lit[k] += (o > w) as u64;
                        dimmed[k] += (o < w) as u64;
                    }
                    if (1..120).contains(&y) && c.get_block(lx, y, lz) == 0 && ob >= 13 && wb <= 1 && spots.len() < 4000 {
                        // the light source within 2 blocks that does it
                        let src = (-2..=2).flat_map(|dx| (-2..=2).flat_map(move |dy| (-2..=2).map(move |dz| (dx, dy, dz)))).find(|&(dx, dy, dz)| {
                            let (px, py, pz) = (x + dx, y + dy, z + dz);
                            blocks_at(chunks, px, py, pz).is_some_and(|id| mc_core::block::light(id) >= 14)
                        });
                        if let Some((dx, dy, dz)) = src {
                            spots.push((x, y, z, ob, wb, dx, dy, dz));
                        }
                    }
                }
            }
        }
    }
    eprintln!("[client_light] {cells} cells; overlay brighter: sky {} block {}; darker: sky {} block {}", lit[0], lit[1], dimmed[0], dimmed[1]);
    for (x, y, z, ob, wb, dx, dy, dz) in spots.iter().step_by((spots.len() / 40).max(1)) {
        eprintln!("[client_light] air spot {x} {y} {z}: block light {wb} in the world, {ob} in the overlay; a source at {dx} {dy} {dz}");
    }
}

/// The block at a cell of a chunk map (`None` where the chunk is not there).
fn blocks_at(chunks: &ChunkMap<Chunk>, x: i32, y: i32, z: i32) -> Option<i32> {
    if !(0..256).contains(&y) {
        return None;
    }
    chunks.get(&(x >> 4, z >> 4)).map(|c| c.get_block(x & 15, y, z & 15))
}

/// Chunk (cx, cz) was written into the world (a chunk packet).
pub fn on_chunk_loaded(world: &mut World, cx: i32, cz: i32) {
    on_chunk_loaded_with(world, cx, cz, None);
}

/// [`on_chunk_loaded`] with the chunk's first light made beforehand (`prepare_chunk`, on the decoder thread).
pub fn on_chunk_loaded_with(world: &mut World, cx: i32, cz: i32, prepared: Option<LightChunk>) {
    if !enabled() {
        return;
    }
    let dirty = with_map(world, |m| m.chunk_loaded_with(world.chunk_map(), cx, cz, prepared));
    mark(world, dirty);
}

/// The first light of a new chunk, when the overlay is on and would make it (`None`: the option is off, or a chunk with bands has no overlay). A pure
/// function of the chunk's blocks and the sky: the decoder thread makes it while the chunk is built.
pub fn prepare_chunk(c: &Chunk, has_sky: bool) -> Option<LightChunk> {
    (enabled() && c.ext.is_none()).then(|| LightChunk::new(c, has_sky))
}

/// Chunk (cx, cz) was removed from the world.
pub fn on_chunk_unloaded(world: &mut World, cx: i32, cz: i32) {
    if !enabled() {
        return;
    }
    let dirty = with_map(world, |m| m.chunk_unloaded(world.chunk_map(), cx, cz));
    mark(world, dirty);
}

/// The block at (x, y, z) was stored in the world (a block change packet, or the client's own change).
pub fn on_block_changed(world: &mut World, x: i32, y: i32, z: i32) {
    if !enabled() {
        return;
    }
    let dirty = with_map(world, |m| m.block_changed(world.chunk_map(), x, y, z));
    mark(world, dirty);
}

/// The overlay's copy for a mesh worker (`None` with the option off or nothing loaded).
#[cfg_attr(not(feature = "perf-layer"), allow(dead_code))]
pub fn window(cx: i32, cz: i32, lo: i32, hi: i32) -> Option<LightMap> {
    read().map(|o| o.window(cx, cz, lo, hi))
}

/// Whether a worker's copy (`None`: made with the option off) still equals the overlay.
#[cfg_attr(not(feature = "perf-layer"), allow(dead_code))]
pub fn window_matches(copy: &Option<LightMap>, cx: i32, cz: i32, lo: i32, hi: i32, check: bool) -> bool {
    match (read(), copy) {
        (None, None) => true,
        (Some(o), Some(c)) => o.window_matches(c, cx, cz, lo, hi, check),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_core::chunk::Section;
    use mc_core::relight::Dense;

    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> u32 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (self.0 >> 33) as u32
        }
        fn below(&mut self, n: u32) -> u32 {
            self.next() % n
        }
    }

    const PALETTE: [i32; 14] = [0, 0, 0, 0, 1, 1, 20, 18, 9, 89, 50, 11, 74, 0];

    fn put(c: &mut Chunk, lx: i32, y: i32, lz: i32, id: i32) {
        let s = c.sections[(y >> 4) as usize].get_or_insert_with(|| Box::new(Section::new((y >> 4) << 4, true)));
        s.set_block(lx, y & 15, lz, id);
    }

    /// A chunk of random terrain (columns of stone and stuff up to a random top, caves, floaters).
    fn random_chunk(g: &mut Lcg, cx: i32, cz: i32) -> Chunk {
        let mut c = Chunk::empty(cx, cz);
        for lz in 0..16 {
            for lx in 0..16 {
                let top = 20 + g.below(30) as i32;
                for y in 0..top {
                    let id = if y < top - 6 {
                        if g.below(6) == 0 {
                            0
                        } else {
                            1
                        }
                    } else {
                        PALETTE[g.below(PALETTE.len() as u32) as usize]
                    };
                    if id != 0 {
                        put(&mut c, lx, y, lz, id);
                    }
                }
                if g.below(8) == 0 {
                    put(&mut c, lx, top + 2 + g.below(10) as i32, lz, PALETTE[g.below(PALETTE.len() as u32) as usize]);
                }
            }
        }
        c
    }

    /// A dense box of the loaded chunks, relit from scratch.
    fn reference(blocks: &ChunkMap<Chunk>, cx0: i32, cz0: i32, n: i32) -> Dense {
        let mut d = Dense::new(cx0 << 4, cz0 << 4, n * 16, n * 16);
        for a in 0..n {
            for b in 0..n {
                let (cx, cz) = (cx0 + a, cz0 + b);
                match blocks.get(&(cx, cz)) {
                    Some(c) => {
                        for lz in 0..16 {
                            for lx in 0..16 {
                                d.fill_column((cx << 4) + lx, (cz << 4) + lz, |y| c.get_block(lx, y, lz));
                            }
                        }
                    }
                    None => {
                        for lz in 0..16 {
                            for lx in 0..16 {
                                d.unload_column((cx << 4) + lx, (cz << 4) + lz);
                            }
                        }
                    }
                }
            }
        }
        d.relight_all();
        d
    }

    fn assert_matches(m: &LightMap, blocks: &ChunkMap<Chunk>, cx0: i32, cz0: i32, n: i32, what: &str) {
        let d = reference(blocks, cx0, cz0, n);
        for &(cx, cz) in blocks.keys() {
            for lz in 0..16 {
                for lx in 0..16 {
                    for y in 0..256 {
                        for kind in [Kind::Sky, Kind::Block] {
                            let (x, z) = ((cx << 4) + lx, (cz << 4) + lz);
                            let have = m.get(kind, x, y, z).expect("overlay chunk");
                            let want = d.get(kind, x, y, z);
                            assert_eq!(have, want, "{what}: {kind:?} at ({x}, {y}, {z})");
                        }
                    }
                }
            }
        }
    }

    /// Every cell whose light changed between `before` and `after` (in a chunk `before` had), and the cells beside it (a drawn cell reads its
    /// neighbours), lie in sections the relight reported.
    fn assert_marked(before: &LightMap, after: &LightMap, dirty: &[(i32, i32, i32)], what: &str) {
        let marked: std::collections::HashSet<(i32, i32, i32)> = dirty.iter().copied().collect();
        let mut changed = 0;
        for (&(cx, cz), lc) in after.chunks.iter() {
            for lz in 0..16 {
                for lx in 0..16 {
                    for y in 0..256 {
                        for kind in [Kind::Sky, Kind::Block] {
                            let (x, z) = ((cx << 4) + lx, (cz << 4) + lz);
                            let now = lc.get(kind, lx, y, lz);
                            if before.get(kind, x, y, z).is_none_or(|v| v == now) {
                                continue;
                            }
                            changed += 1;
                            for (dx, dy, dz) in [(0, 0, 0), (-1, 0, 0), (1, 0, 0), (0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1)] {
                                let (nx, ny, nz) = (x + dx, y + dy, z + dz);
                                if (0..256).contains(&ny) {
                                    assert!(marked.contains(&(nx >> 4, ny >> 4, nz >> 4)), "{what}: {kind:?} changed at ({x}, {y}, {z}), section of ({nx}, {ny}, {nz}) not marked");
                                }
                            }
                        }
                    }
                }
            }
        }
        assert!(dirty.iter().all(|t| (0..16).contains(&t.1)), "{what}: sections 0..16 only");
        let _ = changed;
    }

    #[test]
    fn chunks_in_any_order_then_block_changes_equal_a_relight_from_scratch() {
        let mut g = Lcg(11);
        for round in 0..3 {
            let mut blocks: ChunkMap<Chunk> = ChunkMap::default();
            let mut m = LightMap::new(true);
            let mut order: Vec<(i32, i32)> = (-1..2).flat_map(|a| (-1..2).map(move |b| (a, b))).collect();
            for i in (1..order.len()).rev() {
                order.swap(i, g.below(i as u32 + 1) as usize);
            }
            for &(cx, cz) in &order {
                blocks.insert((cx, cz), random_chunk(&mut g, cx, cz));
                m.chunk_loaded(&blocks, cx, cz);
            }
            assert_matches(&m, &blocks, -1, -1, 3, &format!("round {round} arrival"));
            // block changes (placing and breaking, near the chunk borders and in the middle)
            for step in 0..40 {
                let x = g.below(48) as i32 - 16;
                let z = g.below(48) as i32 - 16;
                let y = if g.below(3) == 0 { 20 + g.below(40) as i32 } else { g.below(30) as i32 };
                let id = PALETTE[g.below(PALETTE.len() as u32) as usize];
                let c = blocks.get_mut(&(x >> 4, z >> 4)).unwrap();
                put(c, x & 15, y, z & 15, id);
                let before = m.clone();
                let dirty = m.block_changed(&blocks, x, y, z);
                assert_marked(&before, &m, &dirty, &format!("round {round} step {step}"));
                if step % 8 == 7 {
                    assert_matches(&m, &blocks, -1, -1, 3, &format!("round {round} step {step}"));
                }
            }
            assert_matches(&m, &blocks, -1, -1, 3, &format!("round {round} changes"));
            // a chunk sent again with other blocks, then one unloaded
            blocks.insert((0, 0), random_chunk(&mut g, 0, 0));
            let before = m.clone();
            let dirty = m.chunk_loaded(&blocks, 0, 0);
            assert_marked(&before, &m, &dirty, "resent");
            assert_matches(&m, &blocks, -1, -1, 3, &format!("round {round} resent"));
            blocks.remove(&(1, 0));
            let before = m.clone();
            let dirty = m.chunk_unloaded(&blocks, 1, 0);
            assert_marked(&before, &m, &dirty, "unloaded");
            assert!(!m.has_chunk(1, 0));
            assert_matches(&m, &blocks, -1, -1, 3, &format!("round {round} unloaded"));
        }
    }

    #[test]
    fn a_dimension_without_sky_has_no_sky_light() {
        let mut g = Lcg(3);
        let mut blocks: ChunkMap<Chunk> = ChunkMap::default();
        let mut m = LightMap::new(false);
        for cx in 0..2 {
            blocks.insert((cx, 0), random_chunk(&mut g, cx, 0));
            m.chunk_loaded(&blocks, cx, 0);
        }
        assert!((0..256).all(|y| (0..32).all(|x| m.get(Kind::Sky, x, y, 5) == Some(0))), "no sky light");
        assert!((0..256).any(|y| (0..32).any(|x| m.get(Kind::Block, x, y, 5).unwrap() > 0)), "block light still flows");
    }

    #[test]
    fn a_window_copy_matches_until_a_cell_it_holds_changes() {
        let mut g = Lcg(5);
        let mut blocks: ChunkMap<Chunk> = ChunkMap::default();
        let mut m = LightMap::new(true);
        for cx in -1..2 {
            for cz in -1..2 {
                blocks.insert((cx, cz), random_chunk(&mut g, cx, cz));
                m.chunk_loaded(&blocks, cx, cz);
            }
        }
        let w = m.window(0, 0, 2, 4);
        // (each answer by the revisions and, with `check`, by the cells too: they agree)
        let both = |m: &LightMap| {
            let (fast, exact) = (m.window_matches(&w, 0, 0, 2, 4, false), m.window_matches(&w, 0, 0, 2, 4, true));
            assert_eq!(fast, exact);
            fast
        };
        assert!(both(&m));
        let mut m2 = m.clone();
        let c2 = m2.chunks.get_mut(&(1, 1)).unwrap();
        c2.sky[3].as_mut().unwrap()[7] ^= 0x10;
        c2.touch();
        assert!(!both(&m2), "a sky value in the window");
        let mut m3 = m.clone();
        let c3 = m3.chunks.get_mut(&(1, 1)).unwrap();
        c3.sky[9].as_mut().unwrap()[7] ^= 0x10;
        c3.touch();
        assert!(both(&m3), "a section outside the window");
        let mut m4 = m.clone();
        let c4 = m4.chunks.get_mut(&(-1, 0)).unwrap();
        c4.heights[5] += 1;
        c4.touch();
        assert!(!both(&m4), "a height");
        let mut m5 = m.clone();
        m5.chunks.remove(&(0, 1));
        assert!(!both(&m5), "a chunk gone");
        // the overlay's own writes bump the revision: a changed cell, a changed height
        let mut m6 = m.clone();
        let c6 = m6.chunks.get_mut(&(0, 0)).unwrap();
        let old = c6.get(Kind::Block, 3, 70, 3);
        assert!(c6.set(Kind::Block, 3, 70, 3, (old + 1) & 15));
        assert!(!both(&m6), "a block light value set through `set`");
        assert!(both(&m), "the original overlay still matches");
        let mut m7 = m.clone();
        m7.chunks.insert((0, 0), LightChunk::new(blocks.get(&(0, 0)).unwrap(), true));
        assert!(!m7.window_matches(&w, 0, 0, 2, 4, false), "an overlay chunk made anew has a revision of its own, equal cells or not");
    }

    /// A column whose top block (leaves) is at the top cell of a section, so its height is the next section's floor: the cell above it is a
    /// source that lights the leaves.
    #[test]
    fn a_top_block_at_the_edge_of_a_section_is_lit() {
        for top in [16, 32, 48] {
            let mut blocks: ChunkMap<Chunk> = ChunkMap::default();
            let mut c = Chunk::empty(0, 0);
            for lz in 0..16 {
                for lx in 0..16 {
                    for y in 0..top - 1 {
                        put(&mut c, lx, y, lz, 1);
                    }
                    put(&mut c, lx, top - 1, lz, 18);
                }
            }
            blocks.insert((0, 0), c);
            let mut m = LightMap::new(true);
            m.chunk_loaded(&blocks, 0, 0);
            assert_matches(&m, &blocks, 0, 0, 1, &format!("top {top}"));
            assert_eq!(m.get(Kind::Sky, 5, top - 1, 5), Some(14), "the leaves at the top of the section are lit from above");
        }
    }

    #[test]
    fn ensure_loaded_loads_what_is_missing_and_only_with_the_option_on() {
        let mut g = Lcg(21);
        let mut blocks: ChunkMap<Chunk> = ChunkMap::default();
        for cx in 0..2 {
            blocks.insert((cx, 0), random_chunk(&mut g, cx, 0));
        }
        let before = OPTION_HERE.with(|c| c.get());
        set_option(Some(false));
        reset(true);
        ensure_loaded(&blocks, true);
        assert!(global().read().unwrap().is_empty(), "the option off: nothing is loaded");
        set_option(Some(true));
        reset(true);
        ensure_loaded(&blocks, true);
        assert!(read().is_some_and(|o| o.has_chunk(0, 0) && o.has_chunk(1, 0) && !o.has_chunk(2, 0)));
        assert_matches(&read().unwrap(), &blocks, 0, 0, 2, "ensure_loaded");
        // a chunk it has is left alone (its overlay is not rebuilt), a new one is added
        let sentinel = global().write().unwrap().chunks.get_mut(&(0, 0)).map(|c| c.set(Kind::Block, 3, 0, 3, 9));
        assert_eq!(sentinel, Some(true));
        blocks.insert((2, 0), random_chunk(&mut g, 2, 0));
        ensure_loaded(&blocks, true);
        assert_eq!(read().unwrap().get(Kind::Block, 3, 0, 3), Some(9), "an existing chunk is not reloaded");
        assert!(read().unwrap().has_chunk(2, 0));
        // a dimension without sky starts the overlay over
        ensure_loaded(&blocks, false);
        assert!(!read().unwrap().has_sky && read().unwrap().has_chunk(2, 0));
        set_option(before);
    }

    /// LIVE-GFX: switching the option while the game runs: `restart` builds the overlay from the chunks that are there (the same light a fresh start with
    /// the option on gives them) or leaves it empty with the option off.
    #[test]
    fn restart_builds_the_overlay_from_the_loaded_chunks_or_drops_it() {
        let mut g = Lcg(33);
        let mut blocks: ChunkMap<Chunk> = ChunkMap::default();
        for cx in 0..2 {
            blocks.insert((cx, 0), random_chunk(&mut g, cx, 0));
        }
        let before = OPTION_HERE.with(|c| c.get());
        // the option off, then on: the overlay is built
        set_option(Some(false));
        restart(&blocks, true);
        assert!(read().is_none(), "off: nothing to read");
        set_option(Some(true));
        restart(&blocks, true);
        assert!(read().is_some_and(|o| o.has_chunk(0, 0) && o.has_chunk(1, 0)));
        assert_matches(&read().unwrap(), &blocks, 0, 0, 2, "restart");
        // a stale chunk is thrown away, not kept: a sentinel in the overlay is gone after the next restart
        let sentinel = global().write().unwrap().chunks.get_mut(&(0, 0)).map(|c| c.set(Kind::Block, 3, 0, 3, 9));
        assert_eq!(sentinel, Some(true));
        restart(&blocks, true);
        assert_ne!(read().unwrap().get(Kind::Block, 3, 0, 3), Some(9), "the overlay starts over");
        // off again: empty
        set_option(Some(false));
        restart(&blocks, true);
        assert!(global().read().unwrap().is_empty());
        set_option(before);
    }

    fn set_option(on: Option<bool>) {
        OPTION_HERE.with(|c| c.set(on));
    }

    /// Runs `f` with the option on and a fresh overlay (both are this thread's: see `set_option`).
    fn with_option_on<R>(f: impl FnOnce() -> R) -> R {
        let before = OPTION_HERE.with(|c| c.get());
        set_option(Some(true));
        reset(true);
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
        set_option(before);
        match r {
            Ok(v) => v,
            Err(e) => std::panic::resume_unwind(e),
        }
    }

    /// Generated terrain (seed 3: cliffs, lakes, caves, lava) sent chunk by chunk to a client world through the real packet
    /// path ends up, in the overlay, as a relight from scratch of the client's blocks; so do block changes and unloads through
    /// the hooks; the mesher's view reads the overlay with the option on and the world's light with it off; the hooks log the
    /// sections they changed in the world's render log.
    #[test]
    fn terrain_through_the_chunk_hooks_equals_a_relight_and_the_view_reads_it() {
        use crate::block_renderer::{BlockView, ChunkMapView};
        use crate::net_client::chunks;
        use mc_core::biome_layer::WorldGeneratorType;
        let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
        let server = started.world;
        let (sx, sz) = (started.spawn.0 >> 4, started.spawn.2 >> 4);
        with_option_on(|| {
            let mut client = World::new(true);
            client.track_dirty = true;
            let mut cols: Vec<(i32, i32)> = Vec::new();
            for dx in -3..=3 {
                for dz in -3..=3 {
                    cols.push((sx + dx, sz + dz));
                }
            }
            let mut g = Lcg(8);
            for i in (1..cols.len()).rev() {
                cols.swap(i, g.below(i as u32 + 1) as usize);
            }
            let started_at = std::time::Instant::now();
            for &(cx, cz) in &cols {
                let p = mc_server::data::chunk_packet(&server, cx, cz, true, 65535);
                chunks::apply_chunk(&mut client, &p).expect("chunk");
            }
            let took = started_at.elapsed();
            eprintln!("{} chunks arrived in {:.1} ms ({:.2} ms a chunk, overlay hooks included)", cols.len(), took.as_secs_f64() * 1e3, took.as_secs_f64() * 1e3 / cols.len() as f64);
            let check = |client: &World, what: &str| {
                let o = read().expect("the overlay");
                assert_matches(&o, client.chunk_map(), sx - 3, sz - 3, 7, what);
            };
            check(&client, "arrival");
            assert!(!client.light_dirty.is_empty(), "the hooks log the sections they changed");
            // what the overlay changes: cells whose light differs from the world's (stale in the original's sense)
            let o = read().expect("the overlay");
            let (mut dark, mut bright, mut cells) = (0, 0, 0);
            for (&(cx, cz), c) in client.chunk_map().iter() {
                if (cx - sx).abs() > 2 || (cz - sz).abs() > 2 {
                    continue;
                }
                for lz in 0..16 {
                    for lx in 0..16 {
                        for y in 0..256 {
                            let (x, z) = ((cx << 4) + lx, (cz << 4) + lz);
                            let (os, ob) = o.cell(x, y, z).unwrap();
                            let ws = client.get_light(mc_core::world::LightType::Sky, x, y, z);
                            let wb = client.get_light(mc_core::world::LightType::Block, x, y, z);
                            cells += 1;
                            dark += (os > ws) as i32 + (ob > wb) as i32;
                            bright += (os < ws) as i32 + (ob < wb) as i32;
                            let _ = c;
                        }
                    }
                }
            }
            eprintln!("over {cells} cells: {dark} lit by the overlay that the world has darker, {bright} darker than the world");
            assert!(dark > 0, "the terrain has stale dark cells for the overlay to fix");
            drop(o);

            // block changes through the hooks (the packet path's `set_block`)
            let mut g = Lcg(9);
            for _ in 0..30 {
                let x = (sx - 2) * 16 + g.below(5 * 16) as i32;
                let z = (sz - 2) * 16 + g.below(5 * 16) as i32;
                let y = 50 + g.below(40) as i32;
                let id = PALETTE[g.below(PALETTE.len() as u32) as usize];
                client.light_dirty.clear();
                chunks::set_block(&mut client, x, y, z, id, 0);
            }
            check(&client, "block changes");
            // an unload
            chunks::unload(&mut client, sx + 3, sz);
            check(&client, "unload");
            assert!(!read().unwrap().has_chunk(sx + 3, sz));

            // the view: the overlay's light with the option on, the world's with it off
            let o = read().expect("the overlay");
            let mut found = None;
            'find: for lz in 0..16 {
                for lx in 0..16 {
                    for y in 1..120 {
                        let (x, z) = (sx * 16 + lx, sz * 16 + lz);
                        let (os, ob) = o.cell(x, y, z).unwrap();
                        let ws = client.get_light(mc_core::world::LightType::Sky, x, y, z);
                        let wb = client.get_light(mc_core::world::LightType::Block, x, y, z);
                        let id = client.chunk(sx, sz).unwrap().get_block(lx, y, lz);
                        if (os, ob) != (ws, wb) && !mc_core::block::uses_neighbor_light(id) {
                            found = Some((x, y, z, os, ob, ws, wb));
                            break 'find;
                        }
                    }
                }
            }
            drop(o);
            let (x, y, z, os, ob, ws, wb) = found.expect("a cell where the overlay and the world differ");
            let view = ChunkMapView::new(client.chunk_map(), true);
            assert_eq!(view.light_color(x, y, z, 0), os << 20 | ob << 4, "the view reads the overlay");
            // the brightness the neighbour rules read, and a dimension without sky
            let id = client.chunk(sx, sz).unwrap().get_block(x & 15, y, z & 15);
            if ![44, 126, 60, 53, 67].contains(&id) {
                assert_eq!(view.raw_brightness(x, y, z), os.max(ob), "raw brightness is the brighter layer of the overlay");
            }
            drop(view);
            let nosky = ChunkMapView::new(client.chunk_map(), false);
            assert_eq!(nosky.light_color(x, y, z, 0), ob << 4, "no sky light in a dimension without sky");
            drop(nosky);
            set_option(Some(false));
            let view = ChunkMapView::new(client.chunk_map(), true);
            assert_eq!(view.light_color(x, y, z, 0), ws << 20 | wb << 4, "the view reads the world's light with the option off");
            drop(view);
            // hooks do nothing with the option off
            let snapshot = global().read().unwrap().clone();
            chunks::set_block(&mut client, x, y + 30, z, 1, 0);
            assert!(global().read().unwrap().window_matches(&snapshot, sx, sz, 0, 15, true), "the option off: the hooks leave the overlay alone");
            set_option(Some(true));
        });
    }
}

#[cfg(test)]
mod cost_bench {
    use super::*;

    /// VK-L2: the main-thread cost of the overlay hook per arriving chunk (`MC_VKL2_BENCH=1`, `-k vk_l2_cost`): the same chunk
    /// packets through `apply_chunk` with the option off and on (the difference is the light), then the hook alone on the filled world.
    #[test]
    fn vk_l2_cost() {
        if std::env::var_os("MC_VKL2_BENCH").is_none() {
            return;
        }
        use crate::net_client::chunks;
        use mc_core::biome_layer::WorldGeneratorType;
        let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
        let server = started.world;
        let (sx, sz) = (started.spawn.0 >> 4, started.spawn.2 >> 4);
        let mut packets = Vec::new();
        for dx in -6..=6 {
            for dz in -6..=6 {
                packets.push(mc_server::data::chunk_packet(&server, sx + dx, sz + dz, true, 65535));
            }
        }
        let mut out: Vec<String> = Vec::new();
        for round in 0..3 {
            for on in [false, true] {
                OPTION_HERE.with(|c| c.set(Some(on)));
                reset(true);
                let mut client = World::new(true);
                client.track_dirty = true;
                let t = std::time::Instant::now();
                for p in &packets {
                    chunks::apply_chunk(&mut client, p).expect("chunk");
                }
                let all = t.elapsed();
                let n = packets.len() as f64;
                if on {
                    let t = std::time::Instant::now();
                    for p in &packets {
                        on_chunk_loaded(&mut client, p.chunkX, p.chunkZ);
                    }
                    let again = t.elapsed();
                    out.push(format!("round {round} on : {:.3} ms a chunk through apply_chunk; hook alone on the filled world {:.3} ms a chunk", all.as_secs_f64() * 1e3 / n, again.as_secs_f64() * 1e3 / n));
                } else {
                    out.push(format!("round {round} off: {:.3} ms a chunk through apply_chunk", all.as_secs_f64() * 1e3 / n));
                }
            }
        }
        OPTION_HERE.with(|c| c.set(None));
        panic!("BENCH {}", out.join(" | "));
    }
}
