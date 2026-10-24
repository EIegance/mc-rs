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
//! **Order.** A section's solid quads of a facing are drawn before its cut-out ones. Depth ties decide the picture only between *coplanar* quads of
//! the same facing that overlap (the grass block's side and its overlay): the later draw wins with `LEQUAL`. So a section in which a cut-out quad precedes a
//! coplanar overlapping solid quad in the mesher's order keeps all its quads cut-out ([`order_conflict`], the guard); the quads of the section then
//! draw in the order they always did.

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
        if x0 < 0 || y0 < 0 || x1 > i64::from(self.w) || y1 > i64::from(self.h) || x1 <= x0 || y1 <= y0 {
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

/// What the order guard needs of one axis-aligned quad: its facing (0..6), its plane and its extent on the other two axes, in 1/1024 block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Flat {
    pub facing: u8,
    pub plane: i32,
    pub lo: [i32; 2],
    pub hi: [i32; 2],
    pub solid: bool,
}

/// Whether some cut-out quad comes before a solid quad of the same facing and plane whose extent touches or overlaps its own (`quads` in the mesher's
/// order; a quad that is not axis-aligned is `None`). Drawing the solid quads first would then let the cut-out quad win their depth tie.
pub fn order_conflict(quads: &[Option<Flat>]) -> bool {
    let mut at: Vec<usize> = (0..quads.len()).filter(|&i| quads[i].is_some()).collect();
    at.sort_by_key(|&i| {
        let q = quads[i].as_ref().expect("filtered");
        (q.facing, q.plane, i)
    });
    let mut s = 0;
    while s < at.len() {
        let key = |i: usize| quads[i].as_ref().map(|q| (q.facing, q.plane));
        let mut e = s + 1;
        while e < at.len() && key(at[e]) == key(at[s]) {
            e += 1;
        }
        let group = &at[s..e];
        s = e;
        // (a conflict needs a cut-out quad before a solid one: the first cut-out and the last solid of the group tell)
        let Some(first_cut) = group.iter().position(|&i| !quads[i].as_ref().is_some_and(|q| q.solid)) else { continue };
        let Some(last_solid) = group.iter().rposition(|&i| quads[i].as_ref().is_some_and(|q| q.solid)) else { continue };
        if first_cut > last_solid {
            continue;
        }
        for (a, &ci) in group.iter().enumerate() {
            let c = quads[ci].as_ref().expect("flat");
            if c.solid {
                continue;
            }
            for &si in &group[a + 1..] {
                let s = quads[si].as_ref().expect("flat");
                if s.solid && (0..2).all(|k| c.lo[k] <= s.hi[k] && s.lo[k] <= c.hi[k]) {
                    return true;
                }
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(plane: i32, lo: [i32; 2], hi: [i32; 2], solid: bool) -> Option<Flat> {
        Some(Flat { facing: 1, plane, lo, hi, solid })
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
        assert!(!m.rect_opaque(0.25, 0.25, 0.0, 0.25), "an empty rectangle");
        assert!(!m.rect_opaque(f32::NAN, 0.5, 0.0, 0.25));
        assert!(!m.rect_opaque(-0.01, 0.1, 0.25, 0.3), "outside the atlas");
    }

    #[test]
    fn a_cutout_quad_before_a_coplanar_overlapping_solid_one_is_a_conflict() {
        // the grass side overlay (cut-out) first, the dirt side (solid) after it: the dirt would be drawn first and the overlay win the tie
        assert!(order_conflict(&[flat(5, [0, 0], [1024, 1024], false), flat(5, [0, 0], [1024, 1024], true)]));
        // solid first: the order stays
        assert!(!order_conflict(&[flat(5, [0, 0], [1024, 1024], true), flat(5, [0, 0], [1024, 1024], false)]));
        // a partial overlap and a touching edge count
        assert!(order_conflict(&[flat(5, [0, 0], [600, 600], false), flat(5, [500, 500], [1024, 1024], true)]));
        assert!(order_conflict(&[flat(5, [0, 0], [512, 1024], false), flat(5, [512, 0], [1024, 1024], true)]));
        // apart, other planes, other facings
        assert!(!order_conflict(&[flat(5, [0, 0], [500, 500], false), flat(5, [501, 0], [1024, 1024], true)]));
        assert!(!order_conflict(&[flat(5, [0, 0], [1024, 1024], false), flat(6, [0, 0], [1024, 1024], true)]));
        let mut other = flat(5, [0, 0], [1024, 1024], true);
        other.as_mut().expect("some").facing = 2;
        assert!(!order_conflict(&[flat(5, [0, 0], [1024, 1024], false), other]));
        // a quad that is not axis-aligned takes no part; none, one kind only
        assert!(!order_conflict(&[None, flat(5, [0, 0], [1, 1], true), None]));
        assert!(!order_conflict(&[flat(5, [0, 0], [1024, 1024], false); 3]));
        assert!(!order_conflict(&[]));
    }

    #[test]
    fn the_conflict_is_found_among_many_quads_of_a_plane() {
        // a flat floor of solid quads with one cut-out quad over the middle block, drawn after the floor: no conflict; before the last floor block: conflict
        let floor = |x: i32, y: i32, solid: bool| flat(64 * 1024, [x * 1024, y * 1024], [x * 1024 + 1024, y * 1024 + 1024], solid);
        let mut quads: Vec<_> = (0..16).flat_map(|x| (0..16).map(move |y| (x, y))).map(|(x, y)| floor(x, y, true)).collect();
        quads.push(floor(8, 8, false));
        assert!(!order_conflict(&quads));
        quads.insert(10, floor(8, 8, false));
        assert!(order_conflict(&quads));
    }
}
