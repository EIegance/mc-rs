//! The Item Model Fix (slice GFXFIX-1; **not vanilla**, Rust-only, default ON): the option `item_model_fix` (page Video > Fixes). It is the 1.6.4
//! form of what the "modelfix" mods do for held and dropped items.
//!
//! What 1.6.4 does (`ItemInHandRenderer.render`, port `entity_render::extruded_batches`): an item's slab is a front and a back quad and, per pixel
//! column and row, one strip across the whole slab at `x = i / width` (or `y = i / height`) whose texture coordinate is the centre of that texel.
//! The sprite's coordinates are inset by 0.01 atlas texel per side (`TextureAtlasSprite.init`), so the texel edges of the front face lie at
//! `(k - 0.01) / (width - 0.02)`, not at `k / width`. Where a solid texel ends towards a transparent one the strip and the front face's alpha
//! edge leave a slit up to 6e-4 slab units wide: a line of background pixels that flickers along the edge of a sword or a stick.
//!
//! With the option on (and a solid mask known for the sprite) the front and back quads are vanilla's, and the four side batches hold only the
//! exposed boundary segments, merged into runs, on the planes of the true texel edges. Every side quad is grown by [`EPS`] in z and along its run
//! so it overlaps the front and back faces; the grown vertices keep the texture coordinates of the ungrown corner. The outermost planes are the
//! front face's own edges 0 and 1 (the true outer texel edge lies 6e-4 outside it, where a wall would leave a gap). The glint passes (255 / 256
//! strips in vanilla, which coincide with the item's 16 only at every 16th) draw the item's own geometry with the glint's coordinates, so the
//! `EQUAL` depth test matches everywhere. Off, none of this code runs: `extruded_batches` is vanilla's, call for call.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::atlas::Sprite;

/// The overlap of a side quad with the faces and with its neighbours, in slab units (2^-12, about 0.15 px at 600 px per unit).
pub const EPS: f32 = 1.0 / 4096.0;

static ENABLED: AtomicBool = AtomicBool::new(true);

/// Whether items are built without the gaps.
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// Sets the switch (at start from the options, and live from the settings).
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

/// A texel is solid when the alpha test passes it (`alpha / 255 > 0.1`, the same threshold as `atlas_mip::ALPHA_PASS_MIN`).
const SOLID_MIN: u32 = crate::atlas_mip::ALPHA_PASS_MIN;

/// Which texels of a sprite can be seen: solid in any frame of the sprite (the clock and the compass move their needles).
#[derive(Debug, PartialEq, Eq)]
pub struct Mask {
    pub w: i32,
    pub h: i32,
    /// `w * h` cells, row 0 at the top of the image.
    pub solid: Vec<bool>,
}

impl Mask {
    /// The union over `sprite.frames`. None for a sprite without a usable frame.
    pub fn from_sprite(sprite: &Sprite) -> Option<Mask> {
        let (w, h) = (sprite.width, sprite.height);
        if w <= 0 || h <= 0 {
            return None;
        }
        let n = (w * h) as usize;
        let mut solid = vec![false; n];
        let mut any = false;
        for f in sprite.frames.iter().filter(|f| f.len() >= n) {
            any = true;
            for (s, c) in solid.iter_mut().zip(f.iter()) {
                *s |= *c >> 24 >= SOLID_MIN;
            }
        }
        any.then_some(Mask { w, h, solid })
    }

    /// The mask on the `gw` x `gh` grid a caller draws strips for: a cell is solid when any texel in it is (the same grid: a copy).
    pub fn on_grid(&self, gw: i32, gh: i32) -> Vec<bool> {
        if (gw, gh) == (self.w, self.h) {
            return self.solid.clone();
        }
        let mut out = vec![false; (gw * gh) as usize];
        for ty in 0..self.h {
            for tx in 0..self.w {
                if self.solid[(ty * self.w + tx) as usize] {
                    let cx = (i64::from(tx) * i64::from(gw) / i64::from(self.w)) as i32;
                    let cy = (i64::from(ty) * i64::from(gh) / i64::from(self.h)) as i32;
                    out[(cy * gw + cx) as usize] = true;
                }
            }
        }
        out
    }
}

/// Which way a run faces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    MinusX,
    PlusX,
    PlusY,
    MinusY,
}

/// One side quad before it is grown: the boundary index (`k`: the plane `x_k` or `y_k`) and the cells `from..to` it spans along the plane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    pub face: Face,
    pub boundary: usize,
    pub from: usize,
    pub to: usize,
}

/// Whether a boundary segment is exposed towards `face`, from the cells on its two sides (`before`: left of an X boundary / below a Y boundary,
/// `after`: right / above; outside the grid is transparent): `MinusX` / `MinusY` face away from a solid texel on the right / above, `PlusX` /
/// `PlusY` away from one on the left / below.
fn exposed(face: Face, before: bool, after: bool) -> bool {
    match face {
        Face::MinusX | Face::MinusY => after && !before,
        Face::PlusX | Face::PlusY => before && !after,
    }
}

/// The exposed boundary segments of `solid` (`gw` x `gh`, column `i` counted from `x = 0`, row `j` from `y = 0`; outside is transparent), merged
/// into runs of the same facing, in the order of the batches (`MinusX`, `PlusX`, `PlusY`, `MinusY`). Between two solid texels there is no wall:
/// the front and back faces and the walls round the outline close the slab.
pub fn runs(solid: &[bool], gw: usize, gh: usize) -> Vec<Run> {
    let at = |i: isize, j: isize| i >= 0 && j >= 0 && (i as usize) < gw && (j as usize) < gh && solid[j as usize * gw + i as usize];
    let mut out = Vec::new();
    for face in [Face::MinusX, Face::PlusX] {
        for k in 0..=gw {
            let wanted = |j: usize| exposed(face, at(k as isize - 1, j as isize), at(k as isize, j as isize));
            let mut j = 0;
            while j < gh {
                if wanted(j) {
                    let from = j;
                    while j < gh && wanted(j) {
                        j += 1;
                    }
                    out.push(Run { face, boundary: k, from, to: j });
                } else {
                    j += 1;
                }
            }
        }
    }
    for face in [Face::PlusY, Face::MinusY] {
        for k in 0..=gh {
            let wanted = |i: usize| exposed(face, at(i as isize, k as isize - 1), at(i as isize, k as isize));
            let mut i = 0;
            while i < gw {
                if wanted(i) {
                    let from = i;
                    while i < gw && wanted(i) {
                        i += 1;
                    }
                    out.push(Run { face, boundary: k, from, to: i });
                } else {
                    i += 1;
                }
            }
        }
    }
    out
}

/// How the texture coordinates of the side quads are made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UvMode {
    /// The item's: vanilla's centre-of-texel coordinate of the solid column or row.
    Texel,
    /// The glint's: the linear map of the vertex's own `x` and `y`.
    Linear,
}

/// The geometry of one sprite's fixed slab: its mask and where the sprite lies in the atlas.
#[derive(Clone, Debug)]
pub struct FixedItem {
    mask: Rc<Mask>,
    /// The sprite's rectangle in its atlas, in texels, and the atlas's size.
    rect: [i32; 4],
    atlas: [i32; 2],
    /// `draw_extruded`'s `u0 v0 u1 v1` for the item (the glint passes keep these for the positions).
    uv: [f32; 4],
    /// The strip grid of the caller (`draw_extruded`'s `width` and `height` for the item: 16 x 16).
    grid: (i32, i32),
    /// A hash of all of the above: part of the mesh key of the native path.
    id: u64,
}

impl FixedItem {
    pub fn new(mask: Rc<Mask>, sprite: &Sprite, atlas_w: i32, atlas_h: i32, uv: [f32; 4], grid: (i32, i32)) -> FixedItem {
        let rect = [sprite.x, sprite.y, sprite.width, sprite.height];
        let mut h = DefaultHasher::new();
        mask.solid.hash(&mut h);
        (mask.w, mask.h, rect, atlas_w, atlas_h, grid).hash(&mut h);
        uv.map(f32::to_bits).hash(&mut h);
        // (0 is the key of the vanilla slab)
        let id = h.finish() | 1;
        FixedItem { mask, rect, atlas: [atlas_w, atlas_h], uv, grid, id }
    }

    /// The part of a mesh key that tells this geometry from vanilla's and from other sprites'.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// The solid cells on the `gw` x `gh` grid in drawing order (column `i` from `x = 0`, row `j` from `y = 0`).
    fn drawn_cells(&self, gw: i32, gh: i32) -> Vec<bool> {
        let image = self.mask.on_grid(gw, gh);
        let [u0, v0, u1, v1] = self.uv;
        let (flip_u, y0_at_bottom) = (u1 < u0, v1 > v0);
        let mut out = Vec::with_capacity(image.len());
        for j in 0..gh {
            let ir = if y0_at_bottom { gh - 1 - j } else { j };
            for i in 0..gw {
                let ic = if flip_u { gw - 1 - i } else { i };
                out.push(image[(ir * gw + ic) as usize]);
            }
        }
        out
    }

    /// The planes of the boundaries in slab units: `x_k` for `k` in `0..=gw` and `y_j` for `j` in `0..=gh`, the true texel edges mapped through the
    /// front face's linear map (computed in f64). The outermost edges of the sprite lie a hair outside the front face (its coordinates are inset by
    /// 0.01 texel), where it has no pixels: they are clamped to the face's own edges 0 and 1, or a gap of up to 6e-4 would open between the face and
    /// the outer wall.
    pub fn planes(&self, gw: i32, gh: i32) -> (Vec<f32>, Vec<f32>) {
        let [u0, v0, u1, v1] = self.uv.map(f64::from);
        let [sx, sy, sw, sh] = self.rect.map(f64::from);
        let [aw, ah] = self.atlas.map(f64::from);
        let (flip_u, y0_at_bottom) = (u1 < u0, v1 > v0);
        let xs = (0..=gw)
            .map(|k| {
                let b = if flip_u { gw - k } else { k };
                let edge = (sx + f64::from(b) * sw / f64::from(gw)) / aw;
                ((edge - u0) / (u1 - u0)).clamp(0.0, 1.0) as f32
            })
            .collect();
        let ys = (0..=gh)
            .map(|j| {
                let b = if y0_at_bottom { gh - j } else { j };
                let edge = (sy + f64::from(b) * sh / f64::from(gh)) / ah;
                ((edge - v1) / (v0 - v1)).clamp(0.0, 1.0) as f32
            })
            .collect();
        (xs, ys)
    }

    /// The four side batches (`-X`, `+X`, `+Y`, `-Y`) as quads of `[x, y, z, u, v]`, for the item's `uv` (`draw_extruded`'s parameters) or the glint's.
    pub fn side_quads(&self, gw: i32, gh: i32, uv: [f32; 4], depth: f32, mode: UvMode) -> [Vec<[[f32; 5]; 4]>; 4] {
        let cells = self.drawn_cells(gw, gh);
        let (xs, ys) = self.planes(gw, gh);
        let [u0, v0, u1, v1] = uv;
        let (w, h) = (gw as usize, gh as usize);
        let var8 = 0.5 * (u0 - u1) / gw as f32;
        let var9 = 0.5 * (v1 - v0) / gh as f32;
        let u_lin = |x: f32| u0 + (u1 - u0) * x;
        let v_lin = |y: f32| v1 + (v0 - v1) * y;
        // vanilla's centre of column i / row i
        let u_col = |i: usize| {
            let f = i as f32 / gw as f32;
            u0 + (u1 - u0) * f - var8
        };
        let v_row = |i: usize| {
            let f = i as f32 / gh as f32;
            v1 + (v0 - v1) * f - var9
        };
        let (z_back, z_front) = (0.0 - depth - EPS, EPS);
        let mut out: [Vec<[[f32; 5]; 4]>; 4] = Default::default();
        for r in runs(&cells, w, h) {
            match r.face {
                Face::MinusX | Face::PlusX => {
                    let x = xs[r.boundary];
                    let (ya, yb) = (ys[r.from], ys[r.to]);
                    let u = match (mode, r.face) {
                        (UvMode::Linear, _) => u_lin(x),
                        (UvMode::Texel, Face::MinusX) => u_col(r.boundary),
                        (UvMode::Texel, _) => u_col(r.boundary - 1),
                    };
                    let (va, vb) = (v_lin(ya), v_lin(yb));
                    let (ya_g, yb_g) = (ya - EPS, yb + EPS);
                    let q = if r.face == Face::MinusX {
                        [[x, ya_g, z_back, u, va], [x, ya_g, z_front, u, va], [x, yb_g, z_front, u, vb], [x, yb_g, z_back, u, vb]]
                    } else {
                        [[x, yb_g, z_back, u, vb], [x, yb_g, z_front, u, vb], [x, ya_g, z_front, u, va], [x, ya_g, z_back, u, va]]
                    };
                    out[usize::from(r.face == Face::PlusX)].push(q);
                }
                Face::PlusY | Face::MinusY => {
                    let y = ys[r.boundary];
                    let (xa, xb) = (xs[r.from], xs[r.to]);
                    let v = match (mode, r.face) {
                        (UvMode::Linear, _) => v_lin(y),
                        (UvMode::Texel, Face::PlusY) => v_row(r.boundary - 1),
                        (UvMode::Texel, _) => v_row(r.boundary),
                    };
                    let (ua, ub) = (u_lin(xa), u_lin(xb));
                    let (xa_g, xb_g) = (xa - EPS, xb + EPS);
                    let q = if r.face == Face::PlusY {
                        [[xa_g, y, z_front, ua, v], [xb_g, y, z_front, ub, v], [xb_g, y, z_back, ub, v], [xa_g, y, z_back, ua, v]]
                    } else {
                        [[xb_g, y, z_front, ub, v], [xa_g, y, z_front, ua, v], [xa_g, y, z_back, ua, v], [xb_g, y, z_back, ub, v]]
                    };
                    out[2 + usize::from(r.face == Face::MinusY)].push(q);
                }
            }
        }
        out
    }

    /// The six tesselator batches of the fixed slab: vanilla's front and back quads, then the side runs, each handed to `end` (`tesselator.end()`).
    /// `uv` is the caller's `u0 v0 u1 v1` (the item's, or the glint's with [`UvMode::Linear`]).
    pub fn batches(&self, t: &mut render_gl::Tesselator, uv: [f32; 4], depth: f32, mode: UvMode, end: &mut dyn FnMut(&mut render_gl::Tesselator)) {
        let [u0, v0, u1, v1] = uv;
        let tvx = |t: &mut render_gl::Tesselator, x: f32, y: f32, z: f32, u: f32, v: f32| t.vertex_uv(f64::from(x), f64::from(y), f64::from(z), f64::from(u), f64::from(v));
        t.begin();
        t.normal(0.0, 0.0, 1.0);
        tvx(t, 0.0, 0.0, 0.0, u0, v1);
        tvx(t, 1.0, 0.0, 0.0, u1, v1);
        tvx(t, 1.0, 1.0, 0.0, u1, v0);
        tvx(t, 0.0, 1.0, 0.0, u0, v0);
        end(t);
        t.begin();
        t.normal(0.0, 0.0, -1.0);
        tvx(t, 0.0, 1.0, 0.0 - depth, u0, v0);
        tvx(t, 1.0, 1.0, 0.0 - depth, u1, v0);
        tvx(t, 1.0, 0.0, 0.0 - depth, u1, v1);
        tvx(t, 0.0, 0.0, 0.0 - depth, u0, v1);
        end(t);
        let sides = self.side_quads(self.grid.0, self.grid.1, uv, depth, mode);
        for (quads, normal) in sides.iter().zip([(-1.0, 0.0, 0.0), (1.0, 0.0, 0.0), (0.0, 1.0, 0.0), (0.0, -1.0, 0.0)]) {
            t.begin();
            t.normal(normal.0, normal.1, normal.2);
            for q in quads {
                for v in q {
                    tvx(t, v[0], v[1], v[2], v[3], v[4]);
                }
            }
            end(t);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lcg(seed: &mut u64) -> u64 {
        *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        *seed >> 33
    }

    fn random_mask(seed: &mut u64, w: usize, h: usize) -> Vec<bool> {
        let density = 20 + lcg(seed) % 60;
        (0..w * h).map(|_| lcg(seed) % 100 < density).collect()
    }

    /// Every exposed segment is covered by exactly one run, of the right facing, and no run lies on a segment that is not exposed.
    fn check_runs(solid: &[bool], w: usize, h: usize) {
        let at = |i: isize, j: isize| i >= 0 && j >= 0 && (i as usize) < w && (j as usize) < h && solid[j as usize * w + i as usize];
        let mut cover = std::collections::HashMap::new();
        for r in runs(solid, w, h) {
            assert!(r.from < r.to, "{r:?}");
            for c in r.from..r.to {
                *cover.entry((r.face as u8, r.boundary, c)).or_insert(0) += 1;
            }
        }
        let mut exposed = 0;
        for k in 0..=w {
            for j in 0..h {
                let (l, r) = (at(k as isize - 1, j as isize), at(k as isize, j as isize));
                for (face, want) in [(Face::MinusX, r && !l), (Face::PlusX, l && !r)] {
                    let n = cover.get(&(face as u8, k, j)).copied().unwrap_or(0);
                    assert_eq!(n, i32::from(want), "x boundary {k} row {j} {face:?}");
                    exposed += i32::from(want);
                }
            }
        }
        for k in 0..=h {
            for i in 0..w {
                let (below, above) = (at(i as isize, k as isize - 1), at(i as isize, k as isize));
                for (face, want) in [(Face::PlusY, below && !above), (Face::MinusY, above && !below)] {
                    let n = cover.get(&(face as u8, k, i)).copied().unwrap_or(0);
                    assert_eq!(n, i32::from(want), "y boundary {k} column {i} {face:?}");
                    exposed += i32::from(want);
                }
            }
        }
        assert_eq!(cover.len() as i32, exposed, "a run lies on a segment that is not exposed");
    }

    #[test]
    fn runs_cover_every_exposed_segment_once_on_random_masks() {
        let mut seed = 0x5eed;
        for _ in 0..400 {
            let (w, h) = (16, 16);
            let m = random_mask(&mut seed, w, h);
            check_runs(&m, w, h);
        }
        check_runs(&[true; 256], 16, 16);
        check_runs(&[false; 256], 16, 16);
        check_runs(&[true, false, true, false, true, false], 3, 2);
    }

    #[test]
    fn a_solid_block_has_one_run_per_side() {
        let r = runs(&[true; 256], 16, 16);
        assert_eq!(r.len(), 4);
        assert!(r.iter().all(|r| r.from == 0 && r.to == 16));
    }

    fn sprite_with(w: i32, frames: Vec<Vec<u32>>) -> Sprite {
        let mut s = Sprite::test_sprite("t", 32, 48, w);
        s.frames = frames;
        s
    }

    #[test]
    fn the_mask_is_the_union_of_the_frames_and_uses_the_alpha_test() {
        let mut a = vec![0u32; 256];
        let mut b = vec![0u32; 256];
        a[0] = 0xFF00_0000;
        a[1] = 0x1900_0000; // alpha 25: fails GREATER 0.1
        b[2] = 0x1A00_0000; // alpha 26: passes
        let m = Mask::from_sprite(&sprite_with(16, vec![a, b])).unwrap();
        assert!(m.solid[0] && !m.solid[1] && m.solid[2]);
        assert_eq!(m.solid.iter().filter(|s| **s).count(), 2);
        assert!(Mask::from_sprite(&sprite_with(16, Vec::new())).is_none());
    }

    #[test]
    fn a_coarser_caller_grid_is_solid_where_any_texel_is() {
        let mut solid = vec![false; 32 * 32];
        solid[(5 * 32 + 3) as usize] = true;
        let m = Mask { w: 32, h: 32, solid };
        let g = m.on_grid(16, 16);
        assert_eq!(g.iter().filter(|s| **s).count(), 1);
        assert!(g[2 * 16 + 1]);
        assert_eq!(m.on_grid(32, 32), m.solid);
    }

    /// An item the way `item_in_hand` draws it: `u_max, v_min, u_min, v_max` of a sprite at (32, 48) in a 256 x 128 atlas.
    fn item(solid: Vec<bool>) -> (FixedItem, [f32; 4]) {
        let s = Sprite::test_sprite_uv("t", 32, 48, 16, 256, 128);
        let (u_min, u_max, v_min, v_max) = (s.u_min(), s.u_max(), s.v_min(), s.v_max());
        let uv = [u_max, v_min, u_min, v_max];
        (FixedItem::new(Rc::new(Mask { w: 16, h: 16, solid }), &s, 256, 128, uv, (16, 16)), uv)
    }

    #[test]
    fn the_planes_map_back_to_the_true_texel_edges() {
        let (it, uv) = item(vec![true; 256]);
        let (xs, ys) = it.planes(16, 16);
        let [u0, v0, u1, v1] = uv;
        for (k, x) in xs.iter().enumerate().skip(1).take(15) {
            // x_k goes through the front face's map to the texel edge: (32 + 16 - k) / 256 (u runs backwards)
            let u = f64::from(u0) + (f64::from(u1) - f64::from(u0)) * f64::from(*x);
            let want = f64::from(32 + 16 - k as i32) / 256.0;
            assert!((u - want).abs() < 2.0 * f64::from(f32::EPSILON) * want, "x_{k}: {u} vs {want}");
        }
        for (j, y) in ys.iter().enumerate().skip(1).take(15) {
            let v = f64::from(v1) + (f64::from(v0) - f64::from(v1)) * f64::from(*y);
            let want = f64::from(48 + 16 - j as i32) / 128.0;
            assert!((v - want).abs() < 2.0 * f64::from(f32::EPSILON) * want, "y_{j}: {v} vs {want}");
        }
        assert!(xs[0] == 0.0 && xs[16] == 1.0 && ys[0] == 0.0 && ys[16] == 1.0, "the outer planes are the face's own edges: {xs:?} {ys:?}");
        assert!(xs.windows(2).all(|p| p[0] < p[1]) && ys.windows(2).all(|p| p[0] < p[1]));
    }

    #[test]
    fn the_side_u_and_v_are_vanillas_strip_formula_and_grown_vertices_keep_them() {
        let mut seed = 99;
        let (it, uv) = item(random_mask(&mut seed, 16, 16));
        let [u0, v0, u1, v1] = uv;
        let var8 = 0.5 * (u0 - u1) / 16.0;
        let var9 = 0.5 * (v1 - v0) / 16.0;
        let sides = it.side_quads(16, 16, uv, 0.0625, UvMode::Texel);
        let (xs, ys) = it.planes(16, 16);
        let mut seen = 0;
        for q in &sides[0] {
            // -X: u is the centre of the column right of the plane
            let k = xs.iter().position(|x| *x == q[0][0]).unwrap();
            let f = k as f32 / 16.0;
            assert_eq!(q[0][3], u0 + (u1 - u0) * f - var8);
            seen += 1;
        }
        for q in &sides[1] {
            let k = xs.iter().position(|x| *x == q[0][0]).unwrap();
            let f = (k - 1) as f32 / 16.0;
            assert_eq!(q[0][3], u0 + (u1 - u0) * f - var8);
            seen += 1;
        }
        for q in &sides[2] {
            let j = ys.iter().position(|y| *y == q[0][1]).unwrap();
            let f = (j - 1) as f32 / 16.0;
            assert_eq!(q[0][4], v1 + (v0 - v1) * f - var9);
            seen += 1;
        }
        for q in &sides[3] {
            let j = ys.iter().position(|y| *y == q[0][1]).unwrap();
            let f = j as f32 / 16.0;
            assert_eq!(q[0][4], v1 + (v0 - v1) * f - var9);
            seen += 1;
        }
        assert!(seen > 10);
        // grown in z by EPS on both faces, and along the run: the vertices lie outside the ungrown run but carry its coordinates
        for q in sides.iter().flatten() {
            let zs: Vec<f32> = q.iter().map(|v| v[2]).collect();
            assert!(zs.contains(&(0.0 - 0.0625 - EPS)) && zs.contains(&EPS));
        }
        for q in &sides[0] {
            assert_eq!(q[0][4], q[1][4]);
            assert_eq!(q[2][4], q[3][4]);
            let (ya, yb) = (q[0][1], q[2][1]);
            let near = |y: f32| ys.iter().any(|p| (p - y).abs() < 1e-6);
            assert!(near(ya + EPS) && near(yb - EPS), "the run ends are plane edges grown by EPS");
            assert!((q[0][4] - (v1 + (v0 - v1) * (ya + EPS))).abs() < 1e-5, "the grown vertex keeps the coordinate of the ungrown corner");
        }
    }

    #[test]
    fn the_glint_uses_the_linear_map_of_the_vertex_on_the_same_positions() {
        let mut seed = 7;
        let (it, uv) = item(random_mask(&mut seed, 16, 16));
        let item_sides = it.side_quads(16, 16, uv, 0.0625, UvMode::Texel);
        let glint = it.side_quads(16, 16, [0.0, 0.0, 1.0, 1.0], 0.0625, UvMode::Linear);
        for (a, b) in item_sides.iter().zip(glint.iter()) {
            assert_eq!(a.len(), b.len());
            for (qa, qb) in a.iter().zip(b.iter()) {
                for (va, vb) in qa.iter().zip(qb.iter()) {
                    assert_eq!(va[..3], vb[..3], "EQUAL depth needs the item's own positions");
                }
            }
        }
        for q in &glint[0] {
            assert!((q[0][3] - q[0][0]).abs() < 1e-6, "u of an X plane is its x");
        }
    }

    #[test]
    fn the_batches_keep_vanillas_order_and_a_blank_sprite_still_has_six() {
        let (it, uv) = item(vec![false; 256]);
        let mut t = render_gl::Tesselator::new();
        let mut counts = Vec::new();
        it.batches(&mut t, uv, 0.0625, UvMode::Texel, &mut |t| counts.push(t.take().vertex_count));
        assert_eq!(counts, [4, 4, 0, 0, 0, 0]);
        let (it, uv) = item(vec![true; 256]);
        counts.clear();
        it.batches(&mut t, uv, 0.0625, UvMode::Texel, &mut |t| counts.push(t.take().vertex_count));
        assert_eq!(counts, [4, 4, 4, 4, 4, 4]);
    }

    /// The item sink's contract (v0.6.10 crash): every slab, vanilla's or the fixed one, for item and glint, blank or not, is a mesh of the sink.
    #[test]
    fn every_slab_conforms_to_the_item_sinks_mesh_contract() {
        let mut seed = 11;
        let mut masks = vec![vec![false; 256], vec![true; 256]];
        let mut one = vec![false; 256];
        one[0] = true;
        masks.push(one);
        for _ in 0..30 {
            masks.push(random_mask(&mut seed, 16, 16));
        }
        for solid in masks {
            let (it, uv) = item(solid);
            for (mode, uv) in [(UvMode::Texel, uv), (UvMode::Linear, [0.0, 0.0, 1.0, 1.0])] {
                let mut t = render_gl::Tesselator::new();
                let mut batches = Vec::new();
                it.batches(&mut t, uv, 0.0625, mode, &mut |t| batches.push(t.take()));
                assert!(crate::item_sink::mesh_bytes(&batches).is_some(), "fixed slab {mode:?}");
            }
        }
        for (w, h) in [(16, 16), (32, 32), (1, 1), (16, 32)] {
            let mut t = render_gl::Tesselator::new();
            let mut batches = Vec::new();
            crate::entity_render::extruded_batches(&mut t, 0.25, 0.5, 0.3125, 0.5625, w, h, 0.0625, &mut |t| batches.push(t.take()));
            assert!(crate::item_sink::mesh_bytes(&batches).is_some(), "vanilla slab {w} x {h}");
        }
    }

    /// Quads per item mesh (vanilla: 66) for the exposed segments of random masks: the fix never makes more than 2 + 4 * 16 * 16 / 2.
    #[test]
    fn a_fixed_mesh_has_at_most_the_quads_of_an_alternating_mask() {
        let mut seed = 3;
        for _ in 0..50 {
            let (it, uv) = item(random_mask(&mut seed, 16, 16));
            let q: usize = it.side_quads(16, 16, uv, 0.0625, UvMode::Texel).iter().map(Vec::len).sum();
            assert!(q <= 4 * 16 * 16 / 2 + 4, "{q}");
        }
    }

    /// Every sprite of the real items atlas (1.6.4's own textures): the walls cover each exposed segment once, the planes are increasing and map back
    /// to the texel edges, and the quads per slab are counted (vanilla: 66). Prints min / mean / max (`--nocapture`).
    #[test]
    fn every_vanilla_item_sprite_builds_a_closed_slab() {
        let jar = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor-private/1.6.4/client.jar");
        if !jar.exists() {
            eprintln!("no client jar: skipped");
            return;
        }
        let mut res = crate::resources::Resources::open(&jar).expect("resources");
        let atlas = crate::atlas::Atlas::stitch_items(&mut res, 16384);
        let (mut n, mut min, mut max, mut sum) = (0usize, usize::MAX, 0usize, 0usize);
        for sprite in atlas.sprites.iter().filter(|s| s.width == 16 && s.height == 16) {
            let Some(mask) = Mask::from_sprite(sprite) else { continue };
            let uv = [sprite.u_max(), sprite.v_min(), sprite.u_min(), sprite.v_max()];
            let it = FixedItem::new(Rc::new(mask), sprite, atlas.width, atlas.height, uv, (16, 16));
            let cells = it.drawn_cells(16, 16);
            check_runs(&cells, 16, 16);
            let (xs, ys) = it.planes(16, 16);
            assert!(xs.windows(2).all(|p| p[0] < p[1]) && ys.windows(2).all(|p| p[0] < p[1]), "{}: planes {xs:?} {ys:?}", sprite.name);
            for (k, x) in xs.iter().enumerate().skip(1).take(15) {
                let u = f64::from(uv[0]) + (f64::from(uv[2]) - f64::from(uv[0])) * f64::from(*x);
                let want = f64::from(sprite.x + 16 - k as i32) / f64::from(atlas.width);
                assert!((u - want).abs() < 2e-6 * want.max(1e-3), "{} x_{k}: {u} vs {want}", sprite.name);
            }
            for (mode, uv) in [(UvMode::Texel, uv), (UvMode::Linear, [0.0, 0.0, 1.0, 1.0])] {
                let mut t = render_gl::Tesselator::new();
                let mut batches = Vec::new();
                it.batches(&mut t, uv, 0.0625, mode, &mut |t| batches.push(t.take()));
                assert!(crate::item_sink::mesh_bytes(&batches).is_some(), "{}: the slab is a mesh of the item sink ({mode:?})", sprite.name);
            }
            let quads: usize = 2 + it.side_quads(16, 16, uv, 0.0625, UvMode::Texel).iter().map(Vec::len).sum::<usize>();
            let glint: usize = 2 + it.side_quads(16, 16, [0.0, 0.0, 1.0, 1.0], 0.0625, UvMode::Linear).iter().map(Vec::len).sum::<usize>();
            assert_eq!(quads, glint, "{}: the glint draws the item's own geometry", sprite.name);
            n += 1;
            sum += quads;
            min = min.min(quads);
            max = max.max(quads);
        }
        assert!(n > 100, "{n} sprites");
        eprintln!("[item_model_fix] quads per slab over {n} item sprites: min {min}, mean {:.1}, max {max} (vanilla: 66)", sum as f64 / n as f64);
    }

    #[test]
    fn the_id_tells_geometries_apart_and_is_never_zero() {
        let (a, _) = item(vec![true; 256]);
        let mut half = vec![true; 256];
        half[0] = false;
        let (b, _) = item(half);
        assert_ne!(a.id(), b.id());
        assert_ne!(a.id(), 0);
    }
}
