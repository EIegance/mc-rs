//! Light recomputed from the blocks (VK-L, the client relight; **not vanilla**, an extension of the client track).
//!
//! The rule is vanilla's own: the value a cell settles on is `World.findLight` applied until nothing changes, which is what the
//! incremental `World.updateLight` converges to after a block update:
//! - sky light is 15 where `y >= height` (the column's first y with open sky, recomputed from the blocks);
//! - block light starts at the block's emission (`Block.LIGHT`);
//! - a cell takes the brightest neighbour less its opacity (at least 1; an opaque cell lets nothing through, an opaque emitter
//!   counts as opacity 1: `findLight`'s adjustments).
//!
//! The algorithm is Starlight's (PaperMC): one FIFO queue of increase entries (a cell whose value rose: its neighbours may rise),
//! one of decrease entries (a cell whose value fell: neighbours that were fed by it are cleared and re-fed by the brighter ones
//! around them), no per-block-update flood of `getLight` calls, light never enters an unloaded column.
//!
//! This module is pure: it works on a [`LightGrid`] (blocks, heights, light cells). [`Dense`] is a box of cells for tests and for
//! the oracle comparison of the original's chunk light (`oracle_lightorigin`); the client's grid reads its chunk map.

use crate::block;
use std::collections::VecDeque;

/// The two light layers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Sky = 0,
    Block = 1,
}

/// The six neighbours in `Directions` order (x-, x+, y-, y+, z-, z+).
const DIRS: [(i32, i32, i32); 6] = [(-1, 0, 0), (1, 0, 0), (0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1)];

/// What the relight needs of a world: the blocks and the sky heights.
pub trait BlockGrid {
    /// The block id at a cell, or `None` where the column is not loaded (light neither enters nor leaves it).
    fn id(&self, x: i32, y: i32, z: i32) -> Option<i32>;
    /// The column's height: the first y with open sky (highest block with opacity above 0, plus 1; 0 for none). Only asked for
    /// loaded columns.
    fn height(&self, x: i32, z: i32) -> i32;
    /// The first y above which a freshly loaded chunk (cx, cz) holds no block with light: the scan of its sources stops there.
    fn block_top(&self, _cx: i32, _cz: i32) -> i32 {
        256
    }
}

/// A [`BlockGrid`] with light values to read and write (0 where nothing is loaded).
pub trait LightGrid: BlockGrid {
    fn light(&self, kind: Kind, x: i32, y: i32, z: i32) -> i32;
    fn set_light(&mut self, kind: Kind, x: i32, y: i32, z: i32, v: i32);
    /// Sets the sky light of the column (x, z) from `from_y` up to 15 (a grid that starts with those cells lit can skip it).
    fn fill_sky_above(&mut self, x: i32, z: i32, from_y: i32) {
        for y in from_y.max(0)..256 {
            if self.id(x, y, z).is_some() {
                self.set_light(Kind::Sky, x, y, z, 15);
            }
        }
    }
}

/// `findLight`'s opacity: the block's, 1 for an opaque emitter, at least 1.
pub fn opacity_of(id: i32) -> i32 {
    let mut v = block::opacity(id);
    if v >= 15 && block::light(id) > 0 {
        v = 1;
    }
    v.max(1)
}

/// What a cell is on its own: 15 under open sky (sky light), the emission (block light; none for an opaque block).
pub fn source(kind: Kind, id: i32, y: i32, height: i32) -> i32 {
    match kind {
        Kind::Sky => {
            if y >= height {
                15
            } else {
                0
            }
        }
        Kind::Block => {
            if opacity_of(id) >= 15 {
                0
            } else {
                block::light(id)
            }
        }
    }
}

/// The height of a column from its blocks (`y -> id`): the highest y with a block of opacity above 0, plus 1; 0 for none.
pub fn column_height(id_at: impl Fn(i32) -> i32) -> i32 {
    for y in (0..256).rev() {
        if block::opacity(id_at(y)) != 0 {
            return y + 1;
        }
    }
    0
}

/// `World.findLight`: the value a cell should have, given its neighbours' (0 for an unloaded cell).
pub fn find<G: LightGrid>(g: &G, kind: Kind, x: i32, y: i32, z: i32) -> i32 {
    let Some(id) = g.id(x, y, z) else { return 0 };
    let src = source(kind, id, y, g.height(x, z));
    if kind == Kind::Sky && src == 15 {
        return 15;
    }
    let v = opacity_of(id);
    if v >= 15 || src >= 14 {
        return src;
    }
    let mut best = src;
    for (dx, dy, dz) in DIRS {
        let ny = y + dy;
        if !(0..256).contains(&ny) {
            continue;
        }
        let l = g.light(kind, x + dx, ny, z + dz) - v;
        if l > best {
            best = l;
        }
    }
    best
}

/// The queues of one light layer.
#[derive(Default, Debug)]
struct Queues {
    /// Cells whose value rose (their neighbours may rise).
    inc: VecDeque<(i32, i32, i32)>,
    /// Cells whose value was `lvl` before they fell (neighbours fed by them are cleared).
    dec: VecDeque<(i32, i32, i32, i32)>,
}

/// The relight work in progress: queues for both layers. Fill them through [`Relighter::block_changed`],
/// [`Relighter::chunk_loaded`] and [`Relighter::chunk_removed`], then [`Relighter::run`].
#[derive(Default, Debug)]
pub struct Relighter {
    q: [Queues; 2],
    /// The number of cells the last [`Relighter::run`] visited (a cost measure for tests and logs).
    pub visited: usize,
}

impl Relighter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether any work is queued.
    pub fn is_idle(&self) -> bool {
        self.q.iter().all(|q| q.inc.is_empty() && q.dec.is_empty())
    }

    /// A cell that held `lvl` and no longer exists (an unloaded chunk's border): its loaded neighbours that it fed are cleared.
    pub fn push_decrease(&mut self, kind: Kind, x: i32, y: i32, z: i32, lvl: i32) {
        if lvl > 0 {
            self.q[kind as usize].dec.push_back((x, y, z, lvl));
        }
    }

    /// A cell whose light may now lift its neighbours.
    pub fn push_increase(&mut self, kind: Kind, x: i32, y: i32, z: i32) {
        self.q[kind as usize].inc.push_back((x, y, z));
    }

    /// The light of one cell after its block changed (the grid already holds the new block and heights): the cell takes the
    /// value `findLight` gives it; a fall clears what it fed (and the brighter cells around refill), a rise spreads.
    fn seed_cell<G: LightGrid>(&mut self, g: &mut G, kind: Kind, x: i32, y: i32, z: i32) {
        let Some(id) = g.id(x, y, z) else { return };
        let old = g.light(kind, x, y, z);
        let new = find(g, kind, x, y, z);
        let q = &mut self.q[kind as usize];
        if new < old {
            // (the floor is the cell's own source: whatever else it gets comes back from the brighter neighbours)
            let src = source(kind, id, y, g.height(x, z));
            g.set_light(kind, x, y, z, src);
            q.dec.push_back((x, y, z, old));
            if src > 1 {
                q.inc.push_back((x, y, z));
            }
        } else if new > old {
            g.set_light(kind, x, y, z, new);
            if new > 1 {
                q.inc.push_back((x, y, z));
            }
        }
    }

    /// The block at (x, y, z) changed: `old_height` is the column's height before, the grid already holds the new block and
    /// the new height. Sky light follows the column (cells that lost the open sky are cleared, cells that gained it are 15),
    /// block light and the cell itself follow `findLight`.
    pub fn block_changed<G: LightGrid>(&mut self, g: &mut G, x: i32, y: i32, z: i32, old_height: i32) {
        if g.id(x, y, z).is_none() {
            return;
        }
        let new_height = g.height(x, z);
        let mut in_range = false;
        if new_height > old_height {
            in_range = (old_height..new_height).contains(&y);
            for yy in old_height..new_height {
                let old = g.light(Kind::Sky, x, yy, z);
                if old > 0 {
                    g.set_light(Kind::Sky, x, yy, z, 0);
                    self.q[0].dec.push_back((x, yy, z, old));
                }
            }
        } else if new_height < old_height {
            in_range = (new_height..old_height).contains(&y);
            for yy in new_height..old_height {
                if g.light(Kind::Sky, x, yy, z) < 15 {
                    g.set_light(Kind::Sky, x, yy, z, 15);
                    self.q[0].inc.push_back((x, yy, z));
                }
            }
        }
        if !in_range {
            self.seed_cell(g, Kind::Sky, x, y, z);
        }
        self.seed_cell(g, Kind::Block, x, y, z);
    }

    /// The chunk (cx, cz) is now in the grid (its blocks and heights; its light cells are all 0): its sources are set, light from the
    /// loaded chunks beside it flows in, its own flows out.
    pub fn chunk_loaded<G: LightGrid>(&mut self, g: &mut G, cx: i32, cz: i32) {
        let (x0, z0) = (cx << 4, cz << 4);
        // the cells above every height of this chunk and the four beside it are open sky and border nothing else
        let mut top = 0;
        for (dx, dz) in [(0, 0), (-1, 0), (1, 0), (0, -1), (0, 1)] {
            let (bx, bz) = (x0 + dx * 16, z0 + dz * 16);
            if g.id(bx, 0, bz).is_none() {
                continue;
            }
            for z in bz..bz + 16 {
                for x in bx..bx + 16 {
                    top = top.max(g.height(x, z) + 1);
                }
            }
        }
        let top = top.min(256);
        let top_block = g.block_top(cx, cz).min(256);
        for z in z0..z0 + 16 {
            for x in x0..x0 + 16 {
                let h = g.height(x, z);
                for y in 0..top.max(top_block) {
                    let Some(id) = g.id(x, y, z) else { continue };
                    let b = source(Kind::Block, id, y, h);
                    if b > 0 {
                        g.set_light(Kind::Block, x, y, z, b);
                        if b > 1 {
                            self.q[1].inc.push_back((x, y, z));
                        }
                    }
                    if y >= h {
                        g.set_light(Kind::Sky, x, y, z, 15);
                        // a source matters only where a neighbour is not one (below it, or a column with a higher height)
                        let mut edge = y == h;
                        if !edge {
                            for (dx, _, dz) in [DIRS[0], DIRS[1], DIRS[4], DIRS[5]] {
                                let (nx, nz) = (x + dx, z + dz);
                                if g.id(nx, y, nz).is_some() && g.height(nx, nz) > y {
                                    edge = true;
                                    break;
                                }
                            }
                        }
                        if edge {
                            self.q[0].inc.push_back((x, y, z));
                        }
                    }
                }
                g.fill_sky_above(x, z, top.max(top_block).max(h));
            }
        }
        // the loaded chunks beside it feed it
        for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
            let (ncx, nz0) = (cx + dx, cz + dz);
            if g.id(ncx << 4, 0, nz0 << 4).is_none() {
                continue;
            }
            for t in 0..16 {
                // the neighbour's cells beside our border
                let (x, z) = match (dx, dz) {
                    (-1, 0) => (x0 - 1, z0 + t),
                    (1, 0) => (x0 + 16, z0 + t),
                    (0, -1) => (x0 + t, z0 - 1),
                    _ => (x0 + t, z0 + 16),
                };
                for y in 0..256 {
                    for kind in [Kind::Sky, Kind::Block] {
                        if g.light(kind, x, y, z) > 1 {
                            self.q[kind as usize].inc.push_back((x, y, z));
                        }
                    }
                }
            }
        }
    }

    /// Drains both layers' queues: decreases first, then the increases they and the seeds queued.
    pub fn run<G: LightGrid>(&mut self, g: &mut G) {
        self.visited = 0;
        for k in 0..2 {
            let kind = if k == 0 { Kind::Sky } else { Kind::Block };
            self.run_kind(g, kind);
        }
    }

    fn run_kind<G: LightGrid>(&mut self, g: &mut G, kind: Kind) {
        let q = &mut self.q[kind as usize];
        while let Some((x, y, z, lvl)) = q.dec.pop_front() {
            self.visited += 1;
            for (dx, dy, dz) in DIRS {
                let (nx, ny, nz) = (x + dx, y + dy, z + dz);
                if !(0..256).contains(&ny) {
                    continue;
                }
                let Some(id) = g.id(nx, ny, nz) else { continue };
                let ln = g.light(kind, nx, ny, nz);
                if ln == 0 {
                    continue;
                }
                if ln <= lvl - opacity_of(id) {
                    // it was fed by this cell: back to its own source
                    let src = source(kind, id, ny, g.height(nx, nz));
                    g.set_light(kind, nx, ny, nz, src);
                    if ln > src {
                        q.dec.push_back((nx, ny, nz, ln));
                    }
                    if src > 1 {
                        q.inc.push_back((nx, ny, nz));
                    }
                } else if ln > 1 {
                    // it stands on its own: it refills what was cleared
                    q.inc.push_back((nx, ny, nz));
                }
            }
        }
        while let Some((x, y, z)) = q.inc.pop_front() {
            self.visited += 1;
            let l = g.light(kind, x, y, z);
            if l <= 1 {
                continue;
            }
            for (dx, dy, dz) in DIRS {
                let (nx, ny, nz) = (x + dx, y + dy, z + dz);
                if !(0..256).contains(&ny) {
                    continue;
                }
                let Some(id) = g.id(nx, ny, nz) else { continue };
                let c = l - opacity_of(id);
                if c > g.light(kind, nx, ny, nz) {
                    g.set_light(kind, nx, ny, nz, c);
                    q.inc.push_back((nx, ny, nz));
                }
            }
        }
    }
}

/// A box of cells: x in `x0..x0 + w`, z in `z0..z0 + d`, y in `0..256`. A cell holds a block id or is not loaded; light is
/// stored per layer. Heights are those of [`column_height`] and are kept by [`Dense::set_block`].
#[derive(Clone, Debug)]
pub struct Dense {
    pub x0: i32,
    pub z0: i32,
    pub w: i32,
    pub d: i32,
    ids: Vec<i16>,
    heights: Vec<i32>,
    light: [Vec<u8>; 2],
}

impl Dense {
    /// An empty box (every cell air, loaded, unlit; heights 0).
    pub fn new(x0: i32, z0: i32, w: i32, d: i32) -> Self {
        let n = (w * d * 256) as usize;
        Self { x0, z0, w, d, ids: vec![0; n], heights: vec![0; (w * d) as usize], light: [vec![0; n], vec![0; n]] }
    }

    fn at(&self, x: i32, y: i32, z: i32) -> Option<usize> {
        let (lx, lz) = (x - self.x0, z - self.z0);
        if lx < 0 || lz < 0 || lx >= self.w || lz >= self.d || !(0..256).contains(&y) {
            return None;
        }
        Some(((y * self.d + lz) * self.w + lx) as usize)
    }

    fn col(&self, x: i32, z: i32) -> usize {
        ((z - self.z0) * self.w + (x - self.x0)) as usize
    }

    /// Marks a column (an unloaded one has id -1 in every cell).
    pub fn unload_column(&mut self, x: i32, z: i32) {
        for y in 0..256 {
            let i = self.at(x, y, z).expect("in the box");
            self.ids[i] = -1;
            self.light[0][i] = 0;
            self.light[1][i] = 0;
        }
    }

    /// Sets a block without touching light; heights follow.
    pub fn set_block(&mut self, x: i32, y: i32, z: i32, id: i32) {
        let i = self.at(x, y, z).expect("in the box");
        self.ids[i] = id as i16;
        self.update_height(x, z);
    }

    /// Fills a whole column from `id_at(y)` and recomputes its height once.
    pub fn fill_column(&mut self, x: i32, z: i32, id_at: impl Fn(i32) -> i32) {
        for y in 0..256 {
            let i = self.at(x, y, z).expect("in the box");
            self.ids[i] = id_at(y) as i16;
        }
        self.update_height(x, z);
    }

    /// Overrides a column's height (the stored height map of a world, which can differ from the blocks').
    pub fn set_height(&mut self, x: i32, z: i32, h: i32) {
        let c = self.col(x, z);
        self.heights[c] = h;
    }

    /// The block (-1 when unloaded).
    pub fn block(&self, x: i32, y: i32, z: i32) -> i32 {
        self.at(x, y, z).map_or(-1, |i| self.ids[i] as i32)
    }

    pub fn update_height(&mut self, x: i32, z: i32) {
        let h = column_height(|y| self.ids[self.at(x, y, z).expect("in the box")].max(0) as i32);
        let c = self.col(x, z);
        self.heights[c] = h;
    }

    pub fn update_all_heights(&mut self) {
        for z in self.z0..self.z0 + self.d {
            for x in self.x0..self.x0 + self.w {
                self.update_height(x, z);
            }
        }
    }

    /// The light of a layer at a cell (0 outside the box).
    pub fn get(&self, kind: Kind, x: i32, y: i32, z: i32) -> i32 {
        self.at(x, y, z).map_or(0, |i| self.light[kind as usize][i] as i32)
    }

    /// The raw light array of a layer.
    pub fn layer(&self, kind: Kind) -> &[u8] {
        &self.light[kind as usize]
    }

    pub fn clear_light(&mut self) {
        self.light[0].fill(0);
        self.light[1].fill(0);
    }

    /// Light from scratch over the whole box: the sources, then the increase queue (the reference the oracle compares with).
    pub fn relight_all(&mut self) {
        self.clear_light();
        let mut r = Relighter::new();
        for z in self.z0..self.z0 + self.d {
            for x in self.x0..self.x0 + self.w {
                let h = self.heights[self.col(x, z)];
                for y in 0..256 {
                    let Some(id) = self.id(x, y, z) else { continue };
                    let b = source(Kind::Block, id, y, h);
                    if b > 0 {
                        self.set_light(Kind::Block, x, y, z, b);
                        r.push_increase(Kind::Block, x, y, z);
                    }
                    if y >= h {
                        self.set_light(Kind::Sky, x, y, z, 15);
                        // (a source that borders only sources lights nothing)
                        let mut edge = y == h;
                        for (dx, _, dz) in [DIRS[0], DIRS[1], DIRS[4], DIRS[5]] {
                            if !edge && self.id(x + dx, y, z + dz).is_some() && self.heights[self.col(x + dx, z + dz)] > y {
                                edge = true;
                            }
                        }
                        if edge {
                            r.push_increase(Kind::Sky, x, y, z);
                        }
                    }
                }
            }
        }
        r.run(self);
    }

    /// The same by plain relaxation (every cell takes `findLight` until nothing changes): slow and independent of the queues.
    pub fn relight_all_by_relaxation(&mut self) {
        self.clear_light();
        for kind in [Kind::Sky, Kind::Block] {
            loop {
                let mut changed = false;
                for z in self.z0..self.z0 + self.d {
                    for x in self.x0..self.x0 + self.w {
                        for y in 0..256 {
                            if self.id(x, y, z).is_none() {
                                continue;
                            }
                            let v = find(self, kind, x, y, z);
                            if v > self.get(kind, x, y, z) {
                                self.set_light(kind, x, y, z, v);
                                changed = true;
                            }
                        }
                    }
                }
                if !changed {
                    break;
                }
            }
        }
    }
}

impl BlockGrid for Dense {
    fn id(&self, x: i32, y: i32, z: i32) -> Option<i32> {
        let i = self.at(x, y, z)?;
        let id = self.ids[i];
        (id >= 0).then_some(id as i32)
    }

    fn height(&self, x: i32, z: i32) -> i32 {
        self.heights[self.col(x, z)]
    }
}

impl LightGrid for Dense {
    fn light(&self, kind: Kind, x: i32, y: i32, z: i32) -> i32 {
        self.get(kind, x, y, z)
    }

    fn set_light(&mut self, kind: Kind, x: i32, y: i32, z: i32, v: i32) {
        if let Some(i) = self.at(x, y, z) {
            self.light[kind as usize][i] = v as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small deterministic generator (the tests need no external crate).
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

    /// Stone (1), glass (20: opacity 0), leaves (18: opacity 1), water (9: opacity 3), glowstone (89: emits 15, opaque), torch
    /// (50: emits 14), lava (11: emits 15), a lit redstone ore (74: emits 9, opaque): air is the most frequent.
    const PALETTE: [i32; 14] = [0, 0, 0, 0, 1, 1, 20, 18, 9, 89, 50, 11, 74, 0];

    /// A box 20 x 20 with random terrain: columns of random stuff up to a random top, some caves and floaters.
    fn random_box(g: &mut Lcg, x0: i32, z0: i32, w: i32, d: i32) -> Dense {
        let mut b = Dense::new(x0, z0, w, d);
        for z in b.z0..b.z0 + b.d {
            for x in b.x0..b.x0 + b.w {
                let top = 20 + g.below(30) as i32;
                for y in 0..top {
                    let id = if y < top - 6 { if g.below(6) == 0 { 0 } else { 1 } } else { PALETTE[g.below(PALETTE.len() as u32) as usize] };
                    b.set_block(x, y, z, id);
                }
                // floaters
                if g.below(8) == 0 {
                    b.set_block(x, top + 2 + g.below(10) as i32, z, PALETTE[g.below(PALETTE.len() as u32) as usize]);
                }
            }
        }
        b
    }

    fn assert_same(a: &Dense, b: &Dense, what: &str) {
        for kind in [Kind::Sky, Kind::Block] {
            if a.layer(kind) != b.layer(kind) {
                let i = a.layer(kind).iter().zip(b.layer(kind)).position(|(p, q)| p != q).unwrap();
                let (x, rest) = (i as i32 % a.w, i as i32 / a.w);
                let (z, y) = (rest % a.d, rest / a.d);
                panic!("{what}: {kind:?} differs at ({}, {y}, {}): {} / {}", x + a.x0, z + a.z0, a.layer(kind)[i], b.layer(kind)[i]);
            }
        }
    }

    #[test]
    fn the_queue_relight_is_the_fixed_point_of_find_light() {
        let mut g = Lcg(7);
        for round in 0..6 {
            let mut a = random_box(&mut g, -3, 5, 12, 11);
            let mut b = a.clone();
            a.relight_all();
            b.relight_all_by_relaxation();
            assert_same(&a, &b, &format!("round {round}"));
            assert!(a.layer(Kind::Sky).contains(&15) && a.layer(Kind::Block).iter().any(|&v| v > 5), "the volume has light");
        }
    }

    #[test]
    fn open_sky_is_15_and_a_roof_darkens() {
        let mut b = Dense::new(0, 0, 20, 20);
        for x in 8..14 {
            for z in 8..14 {
                b.set_block(x, 40, z, 1);
            }
        }
        b.update_all_heights();
        b.relight_all();
        assert_eq!(b.get(Kind::Sky, 10, 41, 10), 15);
        assert_eq!(b.get(Kind::Sky, 10, 40, 10), 0);
        // under the slab: lit sideways from the open columns beside it, 3 cells in
        assert_eq!(b.get(Kind::Sky, 10, 39, 10), 12);
        assert_eq!(b.get(Kind::Sky, 9, 39, 10), 13);
        assert_eq!(b.get(Kind::Sky, 7, 39, 10), 15);
        assert_eq!(b.get(Kind::Sky, 8, 40, 7), 15);
    }

    #[test]
    fn block_light_falls_off_by_one_and_water_by_three() {
        let mut b = Dense::new(0, 0, 40, 10);
        for x in 0..40 {
            for z in 0..10 {
                b.set_block(x, 0, z, 1);
                b.set_block(x, 1, z, 1);
                b.set_block(x, 10, z, 1); // a roof
            }
        }
        b.set_block(5, 5, 5, 89);
        for x in 6..9 {
            b.set_block(x, 5, 5, 9);
        }
        b.update_all_heights();
        b.relight_all();
        assert_eq!(b.get(Kind::Block, 5, 5, 5), 15);
        assert_eq!(b.get(Kind::Block, 5, 5, 6), 14);
        assert_eq!(b.get(Kind::Block, 5, 6, 5), 14);
        assert_eq!(b.get(Kind::Block, 6, 5, 5), 12);
        assert_eq!(b.get(Kind::Block, 7, 5, 5), 9);
        // (the third water cell is fed round the water too: 15, 14, 13, 12, 11 in the air beside it, less 3)
        assert_eq!(b.get(Kind::Block, 8, 5, 5), 8);
    }

    /// The incremental updates after random block changes equal a relight from scratch.
    #[test]
    fn block_changes_equal_a_relight_from_scratch() {
        let mut g = Lcg(99);
        for round in 0..8 {
            let mut live = random_box(&mut g, -3, 5, 18, 17);
            live.relight_all();
            let mut r = Relighter::new();
            for step in 0..60 {
                // changes near the middle (so the light has room), at random heights, sometimes in a row
                let n = 1 + g.below(3);
                for _ in 0..n {
                    let x = live.x0 + 3 + g.below(12) as i32;
                    let z = live.z0 + 3 + g.below(11) as i32;
                    let y = if g.below(3) == 0 { 20 + g.below(40) as i32 } else { g.below(30) as i32 };
                    let id = PALETTE[g.below(PALETTE.len() as u32) as usize];
                    let old_h = live.height(x, z);
                    live.set_block(x, y, z, id);
                    r.block_changed(&mut live, x, y, z, old_h);
                }
                r.run(&mut live);
                let mut want = live.clone();
                want.relight_all();
                assert_same(&live, &want, &format!("round {round} step {step}"));
            }
        }
    }

    /// An emitter replaced by a weaker one, a stronger one, and an opaque block: the light it fed is withdrawn and the new one spreads.
    #[test]
    fn an_emitter_replaced_by_another_block() {
        for (first, then) in [(89, 50), (50, 89), (89, 1), (11, 50), (50, 0), (0, 89)] {
            let mut live = Dense::new(0, 0, 40, 40);
            for x in 0..40 {
                for z in 0..40 {
                    live.set_block(x, 0, z, 1);
                    live.set_block(x, 12, z, 1);
                }
            }
            live.set_block(20, 5, 20, first);
            live.set_block(22, 5, 20, 89);
            live.update_all_heights();
            live.relight_all();
            let mut r = Relighter::new();
            let old_h = live.height(20, 20);
            live.set_block(20, 5, 20, then);
            r.block_changed(&mut live, 20, 5, 20, old_h);
            r.run(&mut live);
            let mut want = live.clone();
            want.relight_all();
            assert_same(&live, &want, &format!("{first} -> {then}"));
        }
    }

    /// A column built up and dug out again: the big sky-light moves.
    #[test]
    fn a_tower_and_its_removal() {
        let mut live = Dense::new(0, 0, 24, 24);
        for x in 0..24 {
            for z in 0..24 {
                live.set_block(x, 0, z, 1);
            }
        }
        live.relight_all();
        let mut r = Relighter::new();
        for y in 1..80 {
            let old_h = live.height(12, 12);
            live.set_block(12, y, 12, 1);
            r.block_changed(&mut live, 12, y, 12, old_h);
            r.run(&mut live);
        }
        let mut want = live.clone();
        want.relight_all();
        assert_same(&live, &want, "tower");
        for y in (1..80).rev() {
            let old_h = live.height(12, 12);
            live.set_block(12, y, 12, 0);
            r.block_changed(&mut live, 12, y, 12, old_h);
            r.run(&mut live);
        }
        let mut want = live.clone();
        want.relight_all();
        assert_same(&live, &want, "tower removed");
        assert_eq!(live.get(Kind::Sky, 12, 1, 12), 15);
    }

    /// Chunks arriving one by one (the light of the loaded ones feeds the new one and back) end up as a relight of the whole.
    #[test]
    fn chunks_arriving_in_any_order_equal_a_relight_of_all() {
        let mut g = Lcg(5);
        for round in 0..4 {
            let full = random_box(&mut g, -16, 32, 48, 48);
            let mut want = full.clone();
            want.relight_all();
            // an empty copy: every column unloaded
            let mut live = Dense::new(full.x0, full.z0, 48, 48);
            for z in 0..48 {
                for x in 0..48 {
                    live.unload_column(live.x0 + x, live.z0 + z);
                }
            }
            // the box starts at x0 = -3, which is not a chunk boundary: chunks of 16 columns are relative to the box
            let mut order: Vec<(i32, i32)> = (0..3).flat_map(|a| (0..3).map(move |b| (a, b))).collect();
            for i in (1..order.len()).rev() {
                order.swap(i, g.below(i as u32 + 1) as usize);
            }
            let mut r = Relighter::new();
            for (a, b) in order {
                let (bx, bz) = (full.x0 + a * 16, full.z0 + b * 16);
                for z in bz..bz + 16 {
                    for x in bx..bx + 16 {
                        for y in 0..256 {
                            let id = full.block(x, y, z);
                            let i = live.at(x, y, z).unwrap();
                            live.ids[i] = id as i16;
                        }
                        live.update_height(x, z);
                    }
                }
                chunk_loaded_at(&mut r, &mut live, bx, bz);
                r.run(&mut live);
            }
            assert_same(&live, &want, &format!("round {round}"));
        }
    }

    /// `chunk_loaded` takes chunk coordinates (multiples of 16); the tests' box is offset, so they call the body with a corner.
    fn chunk_loaded_at(r: &mut Relighter, g: &mut Dense, bx: i32, bz: i32) {
        let (cx, cz) = (bx.div_euclid(16), bz.div_euclid(16));
        assert_eq!((cx << 4, cz << 4), (bx, bz), "the test box must start on chunk boundaries");
        r.chunk_loaded(g, cx, cz);
    }
}
