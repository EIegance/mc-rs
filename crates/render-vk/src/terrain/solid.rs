//! Solid quads (SOD-10, `vk_solid_split`): the opaque layer's quads whose every texel passes the alpha test are stored apart from the cut-out ones and drawn
//! by a fragment entry point without `discard`, so that a GPU may test and write depth before it runs the fragment shader (early-Z).
//!
//! **Which quads.** Axis-aligned quads of the opaque layer (0) whose texture rectangle lies inside sprites that are fully opaque in every animation frame
//! ([`SolidMap`], made by the client from its atlas: the same data as the occlusion culling's `OpaqueMap`) and whose four vertices have alpha 255. Such a
//! quad has `texel alpha * colour alpha * lightmap alpha = 1` at every level of the atlas' mip chain (an opaque tile stays opaque when it is
//! averaged) and for every tap of the anisotropic filter (each tap is wrapped into its own sprite), so the alpha test (`alpha > 0.1`) never discards
//! it; the pass checks the other two factors it cannot see here (the reference below 1, the lightmap's alpha 255) and draws the solid quads with
//! the alpha-tested pipeline when one fails.
//!
//! **Order.** The solid quads are drawn before the cut-out ones, which moves a solid quad ahead of the cut-out quads that were drawn before it. A depth
//! test `LEQUAL` lets the later of two fragments of equal depth win, so the move changes a pixel only where a solid and a cut-out quad can have equal depth: where
//! they share a point (they overlap, cross or touch: coplanar overlays like the grass block's side, creases and T-junctions, at a distance where one depth step is
//! a pixel wide). [`solid_flags`] keeps every such pair in its order ([`QuadBox::can_tie`]): going through the quads in the order they are drawn (facing, then the
//! mesher's), a solid candidate that can tie with a cut-out quad drawn before it becomes cut-out too (it keeps its place behind that quad, and so does everything
//! that can tie with it). Quads that touch the section's box are never solid: their neighbours in the next section are drawn in another order, and the two
//! can share a point on the seam.
//!
//! Measured (`MC_GFX_DIFF=vk_solid_split` over the SOD-6/7/15 scenes, 2 000 random cameras each, the CPU lists): treating every touching pair as a possible tie is
//! exact; letting coplanar unit faces that meet in a whole edge pass (the floors) is exact too; letting the quads of different planes that meet in a whole edge or
//! a point pass is not (a few pixels in some cameras), although the rasteriser's edge rule says it should be. The code is the exact one.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

/// A summed-area table over the block atlas of the texels whose sprite is opaque in every animation frame.
#[derive(Debug)]
pub struct SolidMap {
    w: i32,
    h: i32,
    /// `(w + 1) * (h + 1)`: the number of NOT opaque texels above and left of each corner.
    holes: Vec<u32>,
}

impl SolidMap {
    /// `rects` are the sprites that are fully opaque in all their frames, `[x, y, width, height]` in atlas texels.
    pub fn new(w: i32, h: i32, rects: &[[i32; 4]]) -> SolidMap {
        let (w, h) = (w.max(1), h.max(1));
        let mut opaque = vec![false; (w * h) as usize];
        for r in rects {
            for y in r[1].max(0)..(r[1] + r[3]).min(h) {
                for x in r[0].max(0)..(r[0] + r[2]).min(w) {
                    opaque[(y * w + x) as usize] = true;
                }
            }
        }
        let stride = (w + 1) as usize;
        let mut holes = vec![0u32; stride * (h + 1) as usize];
        for y in 0..h as usize {
            let mut row = 0u32;
            for x in 0..w as usize {
                row += u32::from(!opaque[y * w as usize + x]);
                holes[(y + 1) * stride + x + 1] = holes[y * stride + x + 1] + row;
            }
        }
        SolidMap { w, h, holes }
    }

    /// Whether every texel the texture rectangle `[umin, umax] x [vmin, vmax]` can sample is opaque (the rectangle is widened to whole texels: a
    /// texel is reachable up to, not including, the integer `umax * w` when that is one).
    pub fn rect_opaque(&self, umin: f32, umax: f32, vmin: f32, vmax: f32) -> bool {
        if !(umin.is_finite() && umax.is_finite() && vmin.is_finite() && vmax.is_finite()) {
            return false;
        }
        let x0 = (f64::from(umin) * f64::from(self.w)).floor() as i64;
        let x1 = (f64::from(umax) * f64::from(self.w)).ceil() as i64;
        let y0 = (f64::from(vmin) * f64::from(self.h)).floor() as i64;
        let y1 = (f64::from(vmax) * f64::from(self.h)).ceil() as i64;
        // (a rectangle of no width samples the texel it is on: at least one texel each way)
        let (x1, y1) = (x1.max(x0 + 1), y1.max(y0 + 1));
        if x0 < 0 || y0 < 0 || x1 > i64::from(self.w) || y1 > i64::from(self.h) {
            return false;
        }
        let at = |x: i64, y: i64| self.holes[(y * i64::from(self.w + 1) + x) as usize];
        at(x1, y1) + at(x0, y0) == at(x0, y1) + at(x1, y0)
    }
}

static SPLIT: AtomicBool = AtomicBool::new(false);
static MAP: RwLock<Option<Arc<SolidMap>>> = RwLock::new(None);

/// Whether the meshing workers sort solid quads into their own buckets (`vk_solid_split`; read by `compact_with`).
pub fn split_enabled() -> bool {
    SPLIT.load(Ordering::Relaxed)
}

pub fn set_split_enabled(on: bool) {
    SPLIT.store(on, Ordering::Relaxed);
}

/// The atlas' opaque sprites for the workers (None: no quad is solid).
pub fn set_map(map: Option<Arc<SolidMap>>) {
    *MAP.write().unwrap_or_else(|e| e.into_inner()) = map;
}

/// The map the workers classify with, when the split is on.
pub fn active_map() -> Option<Arc<SolidMap>> {
    if !split_enabled() {
        return None;
    }
    MAP.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The size of a section in the quantised positions of a layer (1/1024 block).
pub const SECTION_UNITS: i32 = 16 * 1024;
/// The size of a cell of the box index, in the same units (one block).
const CELL: i32 = 1024;

/// What [`solid_flags`] needs of one quad of the opaque layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuadBox {
    /// The quad's bucket among the cut-out ones in the order they are drawn: 0..6 the facings, 6 the quads that are not axis-aligned.
    pub bucket: u8,
    /// The smallest and the largest quantised corner on each axis.
    pub lo: [i32; 3],
    pub hi: [i32; 3],
    /// Texels, vertex alpha and shape allow the quad to be solid.
    pub candidate: bool,
    /// Every corner is exactly on the 1/1024 grid it was quantised to, so that two corners with the same quantised position are the same `f32` (and the
    /// vertex shader makes the same clip position of them).
    pub exact: bool,
}

impl QuadBox {
    /// Whether the box reaches the section's own box (the quad may share a point with a quad of the next section).
    fn on_the_seam(&self) -> bool {
        (0..3).any(|k| self.lo[k] <= 0 || self.hi[k] >= SECTION_UNITS)
    }

    fn touches(&self, o: &QuadBox) -> bool {
        (0..3).all(|k| self.lo[k] <= o.hi[k] && o.lo[k] <= self.hi[k])
    }

    /// The axis a flat box is flat in: the only one on which it has no extent.
    fn flat_axis(&self) -> Option<usize> {
        let flat: Vec<usize> = (0..3).filter(|&k| self.lo[k] == self.hi[k]).collect();
        (flat.len() == 1).then(|| flat[0])
    }

    /// Whether two quads can have a fragment of equal depth at a pixel, so that the order they are drawn in can matter. Boxes that do not touch cannot.
    /// Two coplanar quads whose corners are exactly on the grid and that meet in one point, or along the whole edge of both (the unit faces of a floor), cannot
    /// either: they get the same clip positions on the shared edge and the rasteriser gives a pixel on it to one of them. Everything else that touches can: an
    /// overlay, a quad that covers part of the other's edge (a T-junction), and every contact of two quads in different planes (a crease, a quad through
    /// another, a wall on a floor), which measurement showed to tie in a few pixels of a few cameras in 2 000 even where the corners are shared.
    fn can_tie(&self, o: &QuadBox) -> bool {
        if !self.touches(o) {
            return false;
        }
        let (Some(a), Some(b)) = (self.flat_axis(), o.flat_axis()) else { return true };
        if a != b || !self.exact || !o.exact {
            return true;
        }
        // coplanar (the boxes touch, so the planes are one): the overlap on the two axes in the plane is an area, a segment or a point
        let axes: Vec<usize> = (0..3).filter(|&k| k != a).collect();
        let len = |k: usize| self.hi[k].min(o.hi[k]) - self.lo[k].max(o.lo[k]);
        let whole = |k: usize| self.lo[k] == o.lo[k] && self.hi[k] == o.hi[k];
        match (len(axes[0]) > 0, len(axes[1]) > 0) {
            (true, true) => true,
            (true, false) => !whole(axes[0]),
            (false, true) => !whole(axes[1]),
            (false, false) => false,
        }
    }
}

/// The cells (a block each, `lo..=hi` per axis) a box with a unit of slack lies in, packed; None when it covers too many to list.
fn cells(b: &QuadBox) -> Option<impl Iterator<Item = u32>> {
    let c = |v: i32| v.div_euclid(CELL);
    let (x0, x1) = (c(b.lo[0] - 1), c(b.hi[0] + 1));
    let (y0, y1) = (c(b.lo[1] - 1), c(b.hi[1] + 1));
    let (z0, z1) = (c(b.lo[2] - 1), c(b.hi[2] + 1));
    if i64::from(x1 - x0 + 1) * i64::from(y1 - y0 + 1) * i64::from(z1 - z0 + 1) > 64 {
        return None;
    }
    Some((x0..=x1).flat_map(move |x| (y0..=y1).flat_map(move |y| (z0..=z1).map(move |z| ((x & 63) as u32) << 12 | ((y & 63) as u32) << 6 | (z & 63) as u32))))
}

/// Which quads are solid (`quads` in the mesher's order): the candidates that no cut-out quad drawn before them touches, and that are not on the seam.
/// The quads are drawn by bucket, in the mesher's order inside one (`vertex.rs`); a candidate that touches a cut-out quad drawn before it (a cut-out
/// quad of a lower bucket, or an earlier one of its own) stays cut-out, which keeps the pair in its order.
pub fn solid_flags(quads: &[QuadBox]) -> Vec<bool> {
    let mut order: Vec<usize> = (0..quads.len()).collect();
    order.sort_by_key(|&i| (quads[i].bucket, i));
    let mut solid = vec![false; quads.len()];
    // the cut-out quads so far: by cell, and the few that are too big for the cells
    let mut grid: HashMap<u32, Vec<u32>> = HashMap::new();
    let mut big: Vec<u32> = Vec::new();
    for &i in &order {
        let q = &quads[i];
        let mut is_solid = q.candidate && !q.on_the_seam();
        if is_solid {
            is_solid = !big.iter().any(|&j| quads[j as usize].can_tie(q))
                && match cells(q) {
                    Some(mut it) => !it.any(|c| grid.get(&c).is_some_and(|l| l.iter().any(|&j| quads[j as usize].can_tie(q)))),
                    None => grid.values().all(|l| !l.iter().any(|&j| quads[j as usize].can_tie(q))),
                };
        }
        solid[i] = is_solid;
        if !is_solid {
            match cells(q) {
                Some(it) => {
                    for c in it {
                        grid.entry(c).or_default().push(i as u32);
                    }
                }
                None => big.push(i as u32),
            }
        }
    }
    solid
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A candidate quad: a unit square facing +Y at height `y` blocks, at block (x, z) of the section, in `bucket`.
    fn top(x: i32, y: i32, z: i32, bucket: u8, candidate: bool) -> QuadBox {
        QuadBox { bucket, lo: [x * 1024, y * 1024, z * 1024], hi: [x * 1024 + 1024, y * 1024, z * 1024 + 1024], candidate, exact: true }
    }

    #[test]
    fn a_rectangle_is_solid_only_inside_opaque_sprites() {
        // a 64 x 64 atlas of 16-texel tiles; the tile at (16, 0) and the one at (0, 16) are opaque
        let m = SolidMap::new(64, 64, &[[16, 0, 16, 16], [0, 16, 16, 16]]);
        assert!(m.rect_opaque(0.25, 0.5, 0.0, 0.25), "the whole tile");
        assert!(m.rect_opaque(0.3, 0.4, 0.05, 0.2), "inside it");
        assert!(!m.rect_opaque(0.0, 0.25, 0.0, 0.25), "a tile that is not opaque");
        assert!(!m.rect_opaque(0.24, 0.5, 0.0, 0.25), "a texel of the neighbour tile");
        assert!(!m.rect_opaque(0.25, 0.51, 0.0, 0.25), "the right edge reaches the next texel");
        assert!(!m.rect_opaque(0.25, 0.5, 0.0, 0.2501), "a bit into the tile below");
        assert!(m.rect_opaque(0.25, 0.25, 0.1, 0.1), "a rectangle of no size samples the texel it is on");
        assert!(!m.rect_opaque(0.125, 0.125, 0.1, 0.1), "...which may be a transparent one");
        assert!(!m.rect_opaque(1.0, 1.0, 0.0, 0.0), "...or none");
        assert!(!m.rect_opaque(f32::NAN, 0.5, 0.0, 0.25));
        assert!(!m.rect_opaque(-0.01, 0.1, 0.25, 0.3), "outside the atlas");
    }

    #[test]
    fn quads_nowhere_near_a_cutout_one_are_solid() {
        let q = [top(3, 5, 3, 1, true), top(8, 5, 8, 1, false), top(3, 9, 9, 1, true)];
        assert_eq!(solid_flags(&q), vec![true, false, true]);
        // a candidate that is not one stays cut-out
        assert_eq!(solid_flags(&[top(3, 5, 3, 1, false)]), vec![false]);
        assert_eq!(solid_flags(&[]), Vec::<bool>::new());
    }

    #[test]
    fn a_cutout_quad_before_a_solid_one_it_touches_keeps_the_solid_one_behind_it() {
        // the grass side overlay (cut-out) first, the dirt side (solid) on the same plane after it
        let overlay = top(4, 6, 4, 1, false);
        let side = top(4, 6, 4, 1, true);
        assert_eq!(solid_flags(&[overlay, side]), vec![false, false]);
        // solid first: the order stays
        assert_eq!(solid_flags(&[side, overlay]), vec![true, false]);
        // a neighbour in the same plane that shares the whole edge cannot tie with it (one pixel on the edge is one triangle's)
        assert_eq!(solid_flags(&[top(4, 6, 4, 1, false), top(5, 6, 4, 1, true)]), vec![false, true]);
        // ... but half a block over it can: the edge of one is part of the edge of the other
        let half = QuadBox { lo: [5 * 1024, 6 * 1024, 4 * 1024], hi: [6 * 1024, 6 * 1024, 4 * 1024 + 512], ..top(5, 6, 4, 1, true) };
        assert_eq!(solid_flags(&[top(4, 6, 4, 1, false), half]), vec![false, false]);
        // and one whose corners are not on the grid can not be trusted to share its edge
        let loose = QuadBox { exact: false, ..top(5, 6, 4, 1, true) };
        assert_eq!(solid_flags(&[top(4, 6, 4, 1, false), loose]), vec![false, false]);
        assert_eq!(solid_flags(&[QuadBox { exact: false, ..top(4, 6, 4, 1, false) }, top(5, 6, 4, 1, true)]), vec![false, false]);
        // two blocks apart, nothing touches
        assert_eq!(solid_flags(&[top(4, 6, 4, 1, false), top(6, 6, 4, 1, true)]), vec![false, true]);
        // a quad of another plane that crosses or touches the box (the box of a vertical quad on x = 5 spans y 5..7)
        let wall = QuadBox { bucket: 0, lo: [5 * 1024, 5 * 1024, 4 * 1024], hi: [5 * 1024, 7 * 1024, 5 * 1024], candidate: true, exact: true };
        assert_eq!(solid_flags(&[top(4, 6, 4, 1, false), wall]), vec![false, true], "bucket 0 is drawn before bucket 1: the wall comes first");
        assert_eq!(solid_flags(&[top(4, 6, 4, 0, false), QuadBox { bucket: 1, ..wall }]), vec![false, false], "the cut-out quad is drawn first now");
    }

    #[test]
    fn the_order_is_by_bucket_then_mesher_order() {
        // the cut-out quad is bucket 0 (drawn first) though it is the later quad of the mesher: the solid quad of bucket 1 that touches it stays behind
        let q = [top(4, 6, 4, 1, true), top(4, 6, 4, 0, false)];
        assert_eq!(solid_flags(&q), vec![false, false]);
        // and the other way round, the solid quad is in the earlier bucket: both keep their order
        let q = [top(4, 6, 4, 0, true), top(4, 6, 4, 1, false)];
        assert_eq!(solid_flags(&q), vec![true, false]);
    }

    #[test]
    fn staying_behind_spreads_along_a_chain_of_overlapping_quads() {
        // a quad moved half a block along the plane: x from a * 512
        let at = |a: i32, candidate: bool| QuadBox { lo: [a * 512, 6 * 1024, 4 * 1024], hi: [a * 512 + 1024, 6 * 1024, 5 * 1024], ..top(0, 6, 4, 1, candidate) };
        // cut-out at 4..5, then solid candidates at 4.5, 5, 5.5 each overlapping the one before, then 7.5 (apart from all)
        let q = [at(8, false), at(9, true), at(10, true), at(11, true), at(15, true)];
        assert_eq!(solid_flags(&q), vec![false, false, false, false, true]);
        // not against the mesher's order: the same chain with the cut-out quad last leaves the solid ones solid
        let q = [at(9, true), at(10, true), at(11, true), at(8, false)];
        assert_eq!(solid_flags(&q), vec![true, true, true, false]);
    }

    #[test]
    fn coplanar_quads_meeting_in_a_whole_edge_or_a_point_cannot_tie_and_the_rest_can() {
        let a = top(4, 6, 4, 1, false);
        let ok = |p: QuadBox, q: QuadBox| !p.can_tie(&q) && !q.can_tie(&p);
        let bad = |p: QuadBox, q: QuadBox| p.can_tie(&q) && q.can_tie(&p);
        // beside it, in line, a block away, at a corner
        assert!(ok(a, top(5, 6, 4, 1, true)) && ok(a, top(4, 6, 5, 1, true)) && ok(a, top(5, 6, 5, 1, true)) && ok(a, top(6, 6, 4, 1, true)) && ok(a, top(4, 7, 4, 1, true)));
        // on top of it, half over it, with a part of its edge
        assert!(bad(a, top(4, 6, 4, 1, true)));
        assert!(bad(a, QuadBox { lo: [4608, 6144, 4096], hi: [5632, 6144, 5120], ..a }));
        assert!(bad(a, QuadBox { lo: [5120, 6144, 4096], hi: [6144, 6144, 4608], ..a }));
        // not exactly on the grid: not to be trusted
        assert!(bad(a, QuadBox { exact: false, ..top(5, 6, 4, 1, true) }));
        // in other planes every contact counts: a wall on its far edge, through the plane, hanging from it, at a corner
        let wall = |y0: i32, y1: i32| QuadBox { bucket: 0, lo: [5 * 1024, y0, 4096], hi: [5 * 1024, y1, 5120], candidate: true, exact: true };
        assert!(bad(a, wall(6144, 7168)) && bad(a, wall(5120, 7168)) && bad(a, wall(5120, 6144)));
        assert!(bad(a, QuadBox { lo: [5 * 1024, 6144, 5120], hi: [5 * 1024, 7168, 6144], ..wall(0, 0) }), "at a corner");
        // a wall away from it
        assert!(ok(a, QuadBox { lo: [6 * 1024, 6144, 4096], hi: [6 * 1024, 7168, 5120], ..wall(0, 0) }));
    }

    #[test]
    fn a_quad_on_the_seam_is_never_solid() {
        let edge_x = QuadBox { lo: [0, 5 * 1024, 4 * 1024], hi: [1024, 5 * 1024, 5 * 1024], ..top(0, 5, 4, 1, true) };
        let edge_far = QuadBox { lo: [15 * 1024, 5 * 1024, 4 * 1024], hi: [SECTION_UNITS, 5 * 1024, 5 * 1024], ..top(15, 5, 4, 1, true) };
        let top_plane = QuadBox { lo: [4 * 1024, SECTION_UNITS, 4 * 1024], hi: [5 * 1024, SECTION_UNITS, 5 * 1024], ..top(4, 16, 4, 1, true) };
        let outside = QuadBox { lo: [-100, 5 * 1024, 4 * 1024], hi: [900, 5 * 1024, 5 * 1024], ..top(0, 5, 4, 1, true) };
        assert_eq!(solid_flags(&[edge_x, edge_far, top_plane, outside, top(7, 5, 7, 1, true)]), vec![false, false, false, false, true]);
    }

    #[test]
    fn a_floor_of_solid_quads_with_one_cutout_in_it_keeps_the_rest_solid_but_the_quad_under_it() {
        // a flat floor of 12 x 12 candidates (blocks 2..14), the cut-out quad at (8, 8) drawn after it: nothing is touched before it
        let mut q: Vec<QuadBox> = (2..14).flat_map(|x| (2..14).map(move |z| top(x, 64 / 8, z, 1, true))).collect();
        q.push(top(8, 8, 8, 1, false));
        assert!(solid_flags(&q).iter().take(144).all(|&s| s));
        // drawn first: the floor quad under it (the same place) stays behind it, the others (only meeting it along whole edges) are solid
        let mut r = vec![top(8, 8, 8, 1, false)];
        r.extend(q.iter().take(144).copied());
        let f = solid_flags(&r);
        assert_eq!(f.iter().filter(|&&s| !s).count(), 2, "the cut-out quad and the floor quad it lies on");
        assert_eq!(f.iter().filter(|&&s| s).count(), 143);
    }
}
