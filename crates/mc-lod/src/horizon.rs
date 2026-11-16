//! LOD v2 slice V2-2 / T7 (`docs/extensions/lod/LOD-TECH-2-HORIZON.md`, corrected by `LOD-TECH-HARDENED.md` T7): the **horizon field**, a conservative
//! terrain-horizon visibility test on the CPU that only *orders* LOD work (what the eye can see, or is about to see, is refined first). It never culls and
//! never evicts: a wrong "hidden" costs a delay, not a hole. Pure data in, data out: no GPU, no clock, no I/O.
//!
//! - [`HeightField`]: a world-anchored grid of 16-block cells (one chunk) with two heights each, `lo` (every column of the cell is opaque-solid up to it:
//!   a minimum) and `hi` (nothing of the cell is drawn above it). Unknown cells occlude nothing and always count as visible. Stored in 32 x 32 cell
//!   tiles (one tile = one level-4 seed node = 512 blocks).
//! - [`Tile::from_heights`]: the seed's heights are mid-cell samples, **not** minima (`Sampler::heights`): the cell's `lo` is the minimum of the sample and
//!   its eight neighbours less 8 blocks, and the tile's border cells lose another 8 (their neighbours are in other tiles).
//! - [`sweep`] / [`Horizon::classify`]: 512 azimuth sectors, outwards in 16-block rings, the running maximum slope of the eroded `lo` values.
//!
//! **Soundness (the property test in this file, tolerance 0):** for every eye `E'` within [`HULL`] blocks of the sweep eye `E` (height within
//! `[ey - EYE_DOWN, ey + EYE_UP]`), a point `T` of a node that block-exact ray marching sees is never `Hidden`, and in the strong form its
//! [`Horizon::margin`] is not negative. Proof sketch: for ring `j` in front of `T` take `q_j` on the segment `E'T` at the fraction where the line `E -> T`
//! is at the ring's centre distance `m_j`; `q_j` lies within 8 (eye offset) + `m_j * pi / 512` (half a sector) blocks of the sample point, so with the
//! erosion radius of 2 cells (3 beyond 2400 blocks) its cell is in the eroded neighbourhood, and its distance from `E'` is `m_j +- 8`, which is exactly
//! the ring's `d0` / `d1`; the terrain at `q_j` is at least the eroded `lo`, so a ray below `(lo - eye_top) / d1` (above the eye) or `(lo - eye_top) / d0`
//! (below it) is blocked. `T` itself is judged from the nearest and farthest point of its rectangle with the same 8-block slack.

use crate::hash::FxMap;

/// Blocks a cell and a ring.
pub const CELL: i32 = 16;
/// Cells along a tile edge (one level-4 node of 512 blocks).
pub const TILE: i32 = 32;
/// Azimuth sectors.
pub const AZ: usize = 512;
/// Rings that never occlude (the eye's own surroundings).
pub const SKIP_R: usize = 2;
/// A node whose top is within this slope under the horizon is "about to be seen".
pub const PRE: f32 = 0.03;
/// The eye may move this far (blocks) from the sweep's eye before the sweep is stale.
pub const HULL: f32 = 8.0;
pub const EYE_DOWN: f32 = 2.0;
pub const EYE_UP: f32 = 3.0;
/// Trees to come on unpopulated seed land.
pub const TREE_ALLOWANCE: i32 = 40;
/// Unknown cell heights.
pub const UNKNOWN_LO: i16 = i16::MIN;
pub const UNKNOWN_HI: i16 = i16::MAX;

/// How far the eye may leave the sweep's position vertically before a new sweep is due.
pub const RESWEEP_DY: f32 = 2.0;

/// The erosion radius (cells) for a field that reaches `radius_blocks` from the eye.
pub fn erode_for(radius_blocks: f32) -> i32 {
    if radius_blocks > 2400.0 { 3 } else { 2 }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord)]
pub enum Vis {
    Seen,
    Near,
    Hidden,
}

/// One 32 x 32 cell tile: index `(cz * TILE + cx)`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Tile {
    pub lo: Box<[i16]>,
    pub hi: Box<[i16]>,
}

impl Tile {
    pub fn unknown() -> Tile {
        let n = (TILE * TILE) as usize;
        Tile { lo: vec![UNKNOWN_LO; n].into_boxed_slice(), hi: vec![UNKNOWN_HI; n].into_boxed_slice() }
    }

    /// The tile of a level-4 seed node from `Sampler::heights(4, x, z)`: `(ground, surface)` of the 32 x 32 voxel columns (index `vz * 32 + vx`, one
    /// sample in the middle of each 16-block cell). `sea`: sea level; a top at or under it is water (it does not occlude: the ground does).
    pub fn from_heights(h: &[(u16, u16)], sea: i32) -> Tile {
        let n = TILE as usize;
        assert_eq!(h.len(), n * n, "a level-4 node has 32 x 32 columns");
        // (what occludes at the sample: the top of the land, or the sea floor under water)
        let opaque = |i: usize| -> i32 {
            let (g, s) = (i32::from(h[i].0), i32::from(h[i].1));
            if s <= sea + 1 { g } else { s.max(g) }
        };
        let mut t = Tile::unknown();
        for z in 0..n {
            for x in 0..n {
                let (mut lo, mut hi) = (i32::MAX, i32::MIN);
                for dz in -1i32..=1 {
                    for dx in -1i32..=1 {
                        let (px, pz) = ((x as i32 + dx).clamp(0, n as i32 - 1) as usize, (z as i32 + dz).clamp(0, n as i32 - 1) as usize);
                        lo = lo.min(opaque(pz * n + px));
                        hi = hi.max(i32::from(h[pz * n + px].1.max(h[pz * n + px].0)));
                    }
                }
                let border = x == 0 || z == 0 || x == n - 1 || z == n - 1;
                let (lo, hi) = (lo - 8 - if border { 8 } else { 0 }, hi + TREE_ALLOWANCE + if border { 8 } else { 0 });
                t.lo[z * n + x] = lo.clamp(-4096, 4096) as i16;
                t.hi[z * n + x] = hi.clamp(-4096, 4096) as i16;
            }
        }
        t
    }
}

/// The cells of the loaded tiles; world-anchored (cell `(cx, cz)` is the chunk `(cx, cz)`).
#[derive(Default, Clone)]
pub struct HeightField {
    tiles: FxMap<(i32, i32), Tile>,
}

impl HeightField {
    pub fn new() -> HeightField {
        HeightField::default()
    }

    pub fn set_tile(&mut self, tx: i32, tz: i32, t: Tile) {
        self.tiles.insert((tx, tz), t);
    }

    pub fn has_tile(&self, tx: i32, tz: i32) -> bool {
        self.tiles.contains_key(&(tx, tz))
    }

    pub fn tiles(&self) -> usize {
        self.tiles.len()
    }

    /// `(lo, hi)` of a cell; unknown: `(UNKNOWN_LO, UNKNOWN_HI)`.
    pub fn cell(&self, cx: i32, cz: i32) -> (i16, i16) {
        match self.tiles.get(&(cx.div_euclid(TILE), cz.div_euclid(TILE))) {
            Some(t) => {
                let i = (cz.rem_euclid(TILE) * TILE + cx.rem_euclid(TILE)) as usize;
                (t.lo[i], t.hi[i])
            }
            None => (UNKNOWN_LO, UNKNOWN_HI),
        }
    }

    /// Sets one cell (an observed section: exact numbers replace the seed's estimate). Makes the tile when it is new.
    pub fn set_cell(&mut self, cx: i32, cz: i32, lo: i16, hi: i16) {
        let t = self.tiles.entry((cx.div_euclid(TILE), cz.div_euclid(TILE))).or_insert_with(Tile::unknown);
        let i = (cz.rem_euclid(TILE) * TILE + cx.rem_euclid(TILE)) as usize;
        t.lo[i] = lo;
        t.hi[i] = hi;
    }

    /// The `(2r + 1)^2` cells around cell `(ecx, ecz)`.
    pub fn window(&self, ecx: i32, ecz: i32, r: i32) -> Window {
        let w = (2 * r + 1) as usize;
        let mut lo = vec![UNKNOWN_LO; w * w];
        let mut hi = vec![UNKNOWN_HI; w * w];
        for z in -r..=r {
            for x in -r..=r {
                let (l, h) = self.cell(ecx + x, ecz + z);
                let i = (z + r) as usize * w + (x + r) as usize;
                lo[i] = l;
                hi[i] = h;
            }
        }
        Window { r, ecx, ecz, lo, hi }
    }
}

/// A dense copy of the field around the eye's cell: cell `(0, 0)` holds the eye.
pub struct Window {
    pub r: i32,
    pub ecx: i32,
    pub ecz: i32,
    pub lo: Vec<i16>,
    pub hi: Vec<i16>,
}

impl Window {
    fn w(&self) -> i32 {
        2 * self.r + 1
    }
    fn at(&self, x: i32, z: i32) -> usize {
        ((z + self.r) * self.w() + x + self.r) as usize
    }
    /// `lo` / `hi` of a relative cell; outside the window: unknown.
    pub fn get(&self, x: i32, z: i32) -> (i16, i16) {
        if x.abs() > self.r || z.abs() > self.r {
            (UNKNOWN_LO, UNKNOWN_HI)
        } else {
            let i = self.at(x, z);
            (self.lo[i], self.hi[i])
        }
    }

    /// Separable min filter of radius `e` over `lo`; cells outside the window count as unknown, so occluders only ever shrink.
    fn eroded(&self, e: i32) -> Vec<i16> {
        let pass = |src: &[i16], dx: i32, dz: i32| -> Vec<i16> {
            let mut out = vec![UNKNOWN_LO; src.len()];
            for z in -self.r..=self.r {
                for x in -self.r..=self.r {
                    let mut m = i16::MAX;
                    for k in -e..=e {
                        let (px, pz) = (x + k * dx, z + k * dz);
                        m = m.min(if px.abs() > self.r || pz.abs() > self.r { UNKNOWN_LO } else { src[self.at(px, pz)] });
                    }
                    out[self.at(x, z)] = m;
                }
            }
            out
        };
        pass(&pass(&self.lo, 1, 0), 0, 1)
    }

    /// Whether an eye at height `y` stands under the ground of its own cell (a cave, a mine): `lo` of the cell is above the eye's feet.
    pub fn underground(&self, y: f32) -> bool {
        let (lo, _) = self.get(0, 0);
        lo != UNKNOWN_LO && y + 1.0 < f32::from(lo)
    }

    /// The eye height the sweep is done with: the eye itself, or (underground) as if standing on the surface above.
    pub fn sweep_height(&self, y: f32) -> f32 {
        if self.underground(y) {
            let (lo, _) = self.get(0, 0);
            f32::from(lo) + 10.0
        } else {
            y
        }
    }
}

/// The horizon in front of each ring of each sector.
pub struct Horizon {
    n: usize,
    eye: [f32; 3],
    hz: Vec<f32>,
    /// Cells of the window (radius), for the `hi` lookups of a classification.
    win_hi: Vec<i16>,
    ecx: i32,
    ecz: i32,
}

/// `eye`: x, z in blocks from the corner of cell (0, 0) (0..16), y = the height of the eye (already lifted to the surface when underground).
pub fn sweep(win: &Window, eye: [f32; 3]) -> Horizon {
    let n = win.r.max(0) as usize;
    let e = erode_for(win.r as f32 * CELL as f32);
    let lo = win.eroded(e);
    let mut hz = vec![f32::NEG_INFINITY; AZ * (n + 1)];
    for s in 0..AZ {
        let (dz, dx) = ((s as f32 + 0.5) * std::f32::consts::TAU / AZ as f32).sin_cos();
        let mut h = f32::NEG_INFINITY;
        for k in 0..=n {
            hz[s * (n + 1) + k] = h;
            if k < SKIP_R || k == n {
                continue;
            }
            let (d0, d1) = (k as f32 * CELL as f32, (k + 1) as f32 * CELL as f32);
            let m = d0 + CELL as f32 * 0.5;
            let (x, z) = (((eye[0] + dx * m) / CELL as f32).floor() as i32, ((eye[2] + dz * m) / CELL as f32).floor() as i32);
            if x.abs() > win.r || z.abs() > win.r {
                continue;
            }
            let y = lo[win.at(x, z)];
            if y == UNKNOWN_LO {
                continue;
            }
            let dy = f32::from(y) - (eye[1] + EYE_UP); // (the highest eye sees the most over it)
            h = h.max(if dy > 0.0 { dy / d1 } else { dy / d0 }); // (the lowest slope this ring can block with)
        }
    }
    Horizon { n, eye, hz, win_hi: win.hi.clone(), ecx: win.ecx, ecz: win.ecz }
}

impl Horizon {
    pub fn eye(&self) -> [f32; 3] {
        self.eye
    }

    /// The cell `hi` of a rectangle of relative cells (inclusive), `UNKNOWN_HI` when a cell is outside the window or unknown.
    fn rect_hi(&self, x0: i32, z0: i32, x1: i32, z1: i32) -> i16 {
        let r = self.n as i32;
        let w = 2 * r + 1;
        let mut m = i16::MIN;
        for z in z0..=z1 {
            for x in x0..=x1 {
                if x.abs() > r || z.abs() > r {
                    return UNKNOWN_HI;
                }
                m = m.max(self.win_hi[((z + r) * w + x + r) as usize]);
            }
        }
        m
    }

    /// The highest `hi` of the chunk cells `[cx0, cx1) x [cz0, cz1)` (world chunk coordinates, end exclusive).
    pub fn hi_of_chunks(&self, cx0: i64, cz0: i64, cx1: i64, cz1: i64) -> i16 {
        let c = |v: i64, e: i32| -> i32 { (v - i64::from(e)).clamp(-(1 << 20), 1 << 20) as i32 };
        let (x0, z0, x1, z1) = (c(cx0, self.ecx), c(cz0, self.ecz), c(cx1 - 1, self.ecx), c(cz1 - 1, self.ecz));
        let r = self.n as i32;
        if x1 < x0 || z1 < z0 || x0.abs() > r || z0.abs() > r || x1.abs() > r || z1.abs() > r {
            return UNKNOWN_HI;
        }
        self.rect_hi(x0, z0, x1, z1)
    }

    /// How far above the horizon the top of a rectangle is: positive = seen, small negative = about to be seen, `NEG_INFINITY`-ish = hidden.
    /// `rect`: x0, z0, x1, z1 in blocks on the same origin as `eye`; `hi`: nothing of the node is drawn above it. `None`: the answer is "seen" without
    /// a number (unknown heights, or the eye is inside / next to the rectangle).
    pub fn margin(&self, rect: [f32; 4], hi: i16) -> Option<f32> {
        let (ex, ez) = (self.eye[0], self.eye[2]);
        let (nx, nz) = (ex.clamp(rect[0], rect[2]), ez.clamp(rect[1], rect[3]));
        let d0 = (nx - ex).hypot(nz - ez);
        if hi == UNKNOWN_HI || d0 <= (SKIP_R as f32 + 1.0) * CELL as f32 {
            return None;
        }
        let corners = [(rect[0], rect[1]), (rect[2], rect[1]), (rect[0], rect[3]), (rect[2], rect[3])];
        let d1 = corners.iter().map(|c| (c.0 - ex).hypot(c.1 - ez)).fold(0.0f32, f32::max);
        // (a point of the node can be this much nearer to / farther from a hull eye than from the sweep's eye)
        let dy = f32::from(hi) - (self.eye[1] - EYE_DOWN);
        let slope = if dy > 0.0 { dy / (d0 - HULL) } else { dy / (d1 + HULL) };
        // the sectors the rectangle spans as seen from the eye: walk from the middle both ways over the corner angles
        let ang = |x: f32, z: f32| (z - ez).atan2(x - ex);
        let mid = ang((rect[0] + rect[2]) * 0.5, (rect[1] + rect[3]) * 0.5);
        let (mut lo_a, mut hi_a) = (0.0f32, 0.0f32);
        for c in corners {
            let mut d = ang(c.0, c.1) - mid;
            while d > std::f32::consts::PI {
                d -= std::f32::consts::TAU;
            }
            while d < -std::f32::consts::PI {
                d += std::f32::consts::TAU;
            }
            lo_a = lo_a.min(d);
            hi_a = hi_a.max(d);
        }
        let per = std::f32::consts::TAU / AZ as f32;
        let s0 = ((mid + lo_a) / per).floor() as i32 - 1;
        let s1 = ((mid + hi_a) / per).floor() as i32 + 1;
        // the rings whose centre is nearer than the nearest point: every one of them lies in front of every point of the rectangle
        let k = (((d0 - CELL as f32 * 0.5) / CELL as f32).ceil().max(0.0) as usize).min(self.n);
        let mut best = f32::NEG_INFINITY;
        for s in s0..=s1 {
            let s = s.rem_euclid(AZ as i32) as usize;
            best = best.max(slope - self.hz[s * (self.n + 1) + k]);
        }
        Some(best)
    }

    /// `rect`: see [`Horizon::margin`].
    pub fn classify(&self, rect: [f32; 4], hi: i16) -> Vis {
        match self.margin(rect, hi) {
            None => Vis::Seen,
            Some(m) if m > 0.0 => Vis::Seen,
            Some(m) if m > -PRE => Vis::Near,
            Some(_) => Vis::Hidden,
        }
    }
}

#[cfg(test)]
mod tests;
