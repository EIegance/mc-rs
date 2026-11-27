//! LOD F3 (`docs/extensions/lod/PT22-PLAN.md` section 2, slice 8): the **column mesher**. A section of level >= 3 ([`crate::colplane::COLUMN_MIN_LEVEL`]) is drawn from its
//! column plane ([`crate::colplane`]) like Distant Horizons draws its far land: per 32 x 32 column the **top face** at the segment's exact height and only the
//! **exposed parts of the sides** (the part of a segment's side that the neighbour column does not cover), greedy-merged over equal neighbours. No voxel faces, no
//! 8-64 block cube steps: a far mountain keeps its silhouette. Colours are the shader's flat per-state colours (tile mean x tint), light the segment's sky light.
//!
//! The quads are the 8-byte quads of [`crate::mesh`] with a different layout, marked by **both** flag bits 28 and 29 of word 0 ([`COLUMN_FLAGS`]; a voxel quad never has
//! both: a water surface is never a cut wall). Heights are whole blocks / [`height_unit`] (1 block at levels 3 and 4, 2 at level 5, 4 at 6, 8 at 7: 10 bits hold a
//! section's height at every level), measured from the section's bottom edge:
//!
//! ```text
//! word 0: x 0..5 | B 5..10 (side faces: the low 5 bits of the top) | z 10..15 | w-1 15..20 | (up face: h-1, side face: the high 5 bits of the top) 20..25 | face 25..28
//!         | 11 28..30 | the high 2 bits of A 30..32
//! word 1: state 0..16 | light 16..24 (sky << 4 | flags: bit 0 [`LIGHT_CUT`], bit 1 [`LIGHT_SKIRT`]) | the low 8 bits of A 24..32
//! ```
//! `x z` is the column that owns the face (the lowest one of a merged run), `w` the columns along the face's first axis ([`crate::mesh::face_axes`]); an **up** face is a w x h
//! rectangle of columns at height `A` (= its top); a **side** face is `w` columns wide from height `A` (bottom) to `B` (top). There are no down faces (nothing sees them from
//! the ground at this range). Water faces go to the water list, the rest to the solid one; the solid list is ordered like the voxel mesher's (up faces, the four sides,
//! then the skirts of each side), so the renderer's face runs apply unchanged.
//!
//! **Cut walls** ([`LIGHT_CUT`], levels <= [`CUT_MAX_LEVEL`]): where a column lies against a chunk plane the part of its wall that the plain mesh hides, down two voxels
//! from the lower top, is kept for the cover mask of the real terrain (the shader draws it only where the column in front is real terrain). **Skirts** ([`LIGHT_SKIRT`]):
//! the hidden walls of the border columns against the same-level neighbour, drawn where that neighbour is drawn at another level (as `mesh::skirts`).

use std::borrow::Cow;

use crate::colplane::{derive_column, kind_of, plane_of, Kind, Segment, Work};
use crate::mesh::{Neighbors, Quad, SectionMesh, CUT_MAX_LEVEL, FACE_EAST, FACE_NORTH, FACE_SOUTH, FACE_UP, FACE_WEST, SKIRT_MAX};
use crate::section::Section;
use crate::voxel::ClassTable;

/// Word 0 bits 28 and 29 both set: the quad is a column quad (see the module docs).
pub const COLUMN_FLAGS: u32 = 3 << 28;
/// Light flag: a cut wall of the LOD / real seam.
pub const LIGHT_CUT: u8 = 1;
/// Light flag: a level skirt.
pub const LIGHT_SKIRT: u8 = 2;

/// The blocks one height step of a column quad of `level` stands for (the shader's `max(1, scale / 16)`).
pub const fn height_unit(level: u8) -> u32 {
    1 << level.saturating_sub(4)
}

/// True for a column quad.
#[inline]
pub fn is_column(q: &Quad) -> bool {
    q[0] & COLUMN_FLAGS == COLUMN_FLAGS
}

/// True for a column quad that is a skirt.
#[inline]
pub fn is_skirt(q: &Quad) -> bool {
    is_column(q) && (q[1] >> 16) as u8 & LIGHT_SKIRT != 0
}

/// A column quad's fields (heights in [`height_unit`]s; an up face has `bottom == top`, `h` is the rectangle's second extent; a side face has `h == 1`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ColumnQuad {
    pub face: u8,
    pub x: u32,
    pub z: u32,
    pub w: u32,
    pub h: u32,
    pub bottom: u32,
    pub top: u32,
    pub state: u16,
    pub light: u8,
}

/// Packs an up face: `w` x `h` columns from (`x`, `z`) at height `top`.
pub fn pack_up(x: u32, z: u32, w: u32, h: u32, top: u32, state: u16, light: u8) -> Quad {
    debug_assert!(x < 32 && z < 32 && (1..=32).contains(&w) && (1..=32).contains(&h) && top < 1024);
    [x | z << 10 | (w - 1) << 15 | (h - 1) << 20 | (FACE_UP as u32) << 25 | COLUMN_FLAGS | (top >> 8) << 30, state as u32 | (light as u32) << 16 | (top & 255) << 24]
}

/// Packs a side face (`face` 2..=5) of `w` columns from (`x`, `z`) along its axis, from height `bottom` to `top`.
#[allow(clippy::too_many_arguments)]
pub fn pack_side(face: u8, x: u32, z: u32, w: u32, bottom: u32, top: u32, state: u16, light: u8) -> Quad {
    debug_assert!(x < 32 && z < 32 && (1..=32).contains(&w) && bottom < top && top < 1024 && (FACE_NORTH..=FACE_EAST).contains(&face));
    [
        x | (top & 31) << 5 | z << 10 | (w - 1) << 15 | (top >> 5) << 20 | (face as u32) << 25 | COLUMN_FLAGS | (bottom >> 8) << 30,
        state as u32 | (light as u32) << 16 | (bottom & 255) << 24,
    ]
}

/// The fields of a column quad (see [`ColumnQuad`]).
pub fn unpack(q: Quad) -> ColumnQuad {
    debug_assert!(is_column(&q));
    let face = ((q[0] >> 25) & 7) as u8;
    let a = (q[1] >> 24) | (q[0] >> 30) << 8;
    let (x, z, w) = (q[0] & 31, (q[0] >> 10) & 31, ((q[0] >> 15) & 31) + 1);
    let (state, light) = (q[1] as u16, (q[1] >> 16) as u8);
    if face == FACE_UP {
        ColumnQuad { face, x, z, w, h: ((q[0] >> 20) & 31) + 1, bottom: a, top: a, state, light }
    } else {
        ColumnQuad { face, x, z, w, h: 1, bottom: a, top: ((q[0] >> 5) & 31) | ((q[0] >> 20) & 31) << 5, state, light }
    }
}

/// One side-face cell of a column (heights quantised), before the merge along the border.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Side {
    water: bool,
    face: u8,
    line: u8,
    lo: u16,
    hi: u16,
    state: u16,
    light: u8,
    u: u8,
}

/// The kind of a segment (`Solid` for one the table no longer knows).
fn kind(s: &Segment, table: &ClassTable) -> Kind {
    kind_of(s.state, table).unwrap_or(Kind::Solid)
}

/// Whether a neighbour of kind `nb` hides the side of a segment of kind `k` (opaque ground hides everything, translucent kinds hide their own).
fn hides(nb: Kind, k: Kind) -> bool {
    nb == Kind::Solid || nb == k
}

/// `[lo, hi)` minus `cover`, appended to `out` (the pieces, lowest first).
fn subtract(lo: u16, hi: u16, cover: &[(u16, u16)], out: &mut Vec<(u16, u16)>) {
    let mut cut: Vec<(u16, u16)> = cover.iter().copied().filter(|&(a, b)| b > lo && a < hi).collect();
    cut.sort_unstable();
    let mut at = lo;
    for (a, b) in cut {
        if a > at {
            out.push((at, a.min(hi)));
        }
        at = at.max(b);
        if at >= hi {
            return;
        }
    }
    if at < hi {
        out.push((at, hi));
    }
}

/// The border columns of a neighbour section on one side: column `i` along the border, the stored plane's or derived from its voxels.
fn border(nb: &Section, face: u8, table: &ClassTable) -> Vec<Vec<Segment>> {
    let plane = nb.columns();
    let mut runs: Vec<Work> = Vec::with_capacity(8);
    (0..32usize)
        .map(|i| {
            // (the neighbour's row next to us: the +Z neighbour's z = 0, the -Z one's z = 31; the same for x)
            let (x, z) = match face {
                FACE_NORTH => (i, 31),
                FACE_SOUTH => (i, 0),
                FACE_WEST => (31, i),
                _ => (0, i),
            };
            match plane {
                Some(p) => p.column(x, z).to_vec(),
                None => derive_column(nb, table, x, z, &mut runs),
            }
        })
        .collect()
}

/// The segments of the column beside (`x`, `z`) in direction `face` (2..=5), `None` when that column lies in a section that is not there.
fn beside<'a>(own: &'a crate::colplane::ColumnPlane, borders: &'a [Option<Vec<Vec<Segment>>>; 4], face: u8, x: usize, z: usize) -> Option<&'a [Segment]> {
    match face {
        FACE_NORTH if z > 0 => Some(own.column(x, z - 1)),
        FACE_SOUTH if z < 31 => Some(own.column(x, z + 1)),
        FACE_WEST if x > 0 => Some(own.column(x - 1, z)),
        FACE_EAST if x < 31 => Some(own.column(x + 1, z)),
        FACE_NORTH | FACE_SOUTH => borders[face as usize - 2].as_ref().map(|b| &b[x][..]),
        _ => borders[face as usize - 2].as_ref().map(|b| &b[z][..]),
    }
}

/// Meshes a section of level >= 3 from its column plane. `cut` adds the cut walls of the LOD / real seam (what the renderer draws). `table` classifies the plane's states.
pub fn mesh_columns(s: &Section, n: &Neighbors<'_>, table: &ClassTable, cut: bool) -> SectionMesh {
    let level = s.key.level();
    debug_assert!(level >= crate::colplane::COLUMN_MIN_LEVEL);
    let mut out = SectionMesh::default();
    let own: Cow<'_, crate::colplane::ColumnPlane> = plane_of(s, table);
    if own.is_empty() {
        return out;
    }
    let unit = height_unit(level);
    let full = (32u32 << level) as u16;
    // (AUDIT-0723 F6: a height past the section is clamped to its top, so it never spills into the face bits of pack_up / pack_side)
    let q = |h: u16| -> u16 { ((h.min(full) as u32 + unit / 2) / unit) as u16 };
    let borders: [Option<Vec<Vec<Segment>>>; 4] = std::array::from_fn(|i| n.sides[i + 2].map(|nb| border(nb, (i + 2) as u8, table)));
    let up = n.sides[FACE_UP as usize];
    let mut runs: Vec<Work> = Vec::with_capacity(8);
    // (up faces: (water, height, state, light, z, x); sides and skirts and cut walls below)
    let mut tops: Vec<(bool, u16, u16, u8, u8, u8)> = Vec::new();
    let mut sides: Vec<Side> = Vec::new();
    let mut skirts: Vec<Side> = Vec::new();
    let mut spans: Vec<(u16, u16)> = Vec::new();
    let mut cover: Vec<(u16, u16)> = Vec::new();
    let cut_level = cut && level <= CUT_MAX_LEVEL;
    for z in 0..32usize {
        for x in 0..32usize {
            let segs = own.column(x, z);
            if segs.is_empty() {
                continue;
            }
            // up faces: a top is hidden by the opaque or leafy segment right above it (also across the section's top edge)
            for (i, seg) in segs.iter().enumerate() {
                let k = kind(seg, table);
                let covered = |ok: Kind| ok == Kind::Solid || ok == Kind::Leaves || ok == k;
                let hidden = if i > 0 {
                    segs[i - 1].bottom <= seg.top && covered(kind(&segs[i - 1], table))
                } else if seg.top >= full {
                    up.is_some_and(|u| {
                        let col = match u.columns() {
                            Some(p) => p.column(x, z).to_vec(),
                            None => derive_column(u, table, x, z, &mut runs),
                        };
                        col.last().is_some_and(|c| c.bottom == 0 && covered(kind(c, table)))
                    })
                } else {
                    false
                };
                if !hidden {
                    tops.push((k == Kind::Water, q(seg.top), seg.state, seg.sky << 4, z as u8, x as u8));
                }
            }
            for face in [FACE_NORTH, FACE_SOUTH, FACE_WEST, FACE_EAST] {
                let nbc = beside(&own, &borders, face, x, z);
                let (line, u) = if face < FACE_WEST { (z, x) } else { (x, z) };
                let plane_idx = match face {
                    FACE_NORTH => z,
                    FACE_SOUTH => z + 1,
                    FACE_WEST => x,
                    _ => x + 1,
                };
                let at_border = match face {
                    FACE_NORTH => z == 0,
                    FACE_SOUTH => z == 31,
                    FACE_WEST => x == 0,
                    _ => x == 31,
                };
                let on_chunk_plane = level <= CUT_MAX_LEVEL && (plane_idx % (16usize >> level)) == 0;
                let mut first_solid = true;
                for seg in segs {
                    let k = kind(seg, table);
                    let water = k == Kind::Water;
                    let cell = |lo: u16, hi: u16, light: u8, list: &mut Vec<Side>| {
                        let (lo, hi) = (q(lo), q(hi));
                        if hi > lo {
                            list.push(Side { water, face, line: line as u8, lo, hi, state: seg.state, light, u: u as u8 });
                        }
                    };
                    // the exposed part: the segment minus what the neighbour column covers; an absent neighbour is open air, except for water (no wall at the edge of what is there)
                    spans.clear();
                    match nbc {
                        Some(nb) => {
                            cover.clear();
                            cover.extend(nb.iter().filter(|o| hides(kind(o, table), k)).map(|o| (o.bottom, o.top)));
                            subtract(seg.bottom, seg.top, &cover, &mut spans);
                        }
                        None if water => {}
                        None => spans.push((seg.bottom, seg.top)),
                    }
                    for &(lo, hi) in &spans {
                        cell(lo, hi, seg.sky << 4, &mut sides);
                    }
                    if k != Kind::Solid {
                        continue;
                    }
                    let Some(nb) = nbc else { continue };
                    // the hidden walls: the skirts (the section's border only: every solid part against the neighbour section's solid) and, on a chunk plane, the cut wall of the top two voxels
                    let mut nb_top = 0u16;
                    for o in nb.iter().filter(|o| kind(o, table) == Kind::Solid) {
                        nb_top = nb_top.max(o.top);
                        let (lo, hi) = (seg.bottom.max(o.bottom), seg.top.min(o.top));
                        if hi > lo && at_border {
                            cell(lo, hi, seg.sky << 4 | LIGHT_SKIRT, &mut skirts);
                        }
                    }
                    if cut_level && on_chunk_plane && first_solid && nb_top > 0 {
                        let hi = seg.top.min(nb_top);
                        let lo = seg.bottom.max(hi.saturating_sub((2u32 << level) as u16));
                        if hi > lo {
                            cell(lo, hi, seg.sky << 4 | LIGHT_CUT, &mut sides);
                        }
                    }
                    first_solid = false;
                }
            }
        }
    }
    emit_tops(&mut tops, &mut out);
    emit_sides(&mut sides, &mut out.solid, &mut out.water);
    // (the skirts: sorted by side, at the end; the renderer's table holds SKIRT_MAX a side)
    let mut skirt_quads = Vec::new();
    let mut none = Vec::new();
    emit_sides(&mut skirts, &mut skirt_quads, &mut none);
    for (i, face) in [FACE_NORTH, FACE_SOUTH, FACE_WEST, FACE_EAST].into_iter().enumerate() {
        let mine: Vec<Quad> = skirt_quads.iter().copied().filter(|q| ((q[0] >> 25) & 7) as u8 == face).take(SKIRT_MAX).collect();
        out.skirts[i] = mine.len() as u16;
        out.solid.extend(mine);
    }
    out.surface = crate::mesh::surface_of(s, n);
    out
}

/// The greedy merge of the up faces: cells of one (water, height, state, light) group become maximal rectangles, scanned row by row.
fn emit_tops(tops: &mut [(bool, u16, u16, u8, u8, u8)], out: &mut SectionMesh) {
    tops.sort_unstable();
    let mut i = 0;
    while i < tops.len() {
        let g = tops[i];
        let mut j = i;
        let mut rows = [0u32; 32];
        while j < tops.len() && (tops[j].0, tops[j].1, tops[j].2, tops[j].3) == (g.0, g.1, g.2, g.3) {
            rows[tops[j].4 as usize] |= 1 << tops[j].5;
            j += 1;
        }
        for z in 0..32usize {
            while rows[z] != 0 {
                let x = rows[z].trailing_zeros();
                let w = (rows[z] >> x).trailing_ones();
                let mask = if w == 32 { u32::MAX } else { ((1u32 << w) - 1) << x };
                let mut h = 1;
                while z + h < 32 && rows[z + h] & mask == mask {
                    h += 1;
                }
                for r in &mut rows[z..z + h] {
                    *r &= !mask;
                }
                let q = pack_up(x, z as u32, w, h as u32, g.1 as u32, g.2, g.3);
                if g.0 {
                    out.water.push(q);
                } else {
                    out.solid.push(q);
                }
            }
        }
        i = j;
    }
}

/// The merge of the side cells along their border: runs of consecutive columns with the same face, line, span, state and light become one quad; sorted by face.
fn emit_sides(cells: &mut [Side], solid: &mut Vec<Quad>, water: &mut Vec<Quad>) {
    cells.sort_unstable();
    let mut i = 0;
    while i < cells.len() {
        let c = cells[i];
        let mut j = i + 1;
        while j < cells.len() && cells[j].water == c.water && (cells[j].face, cells[j].line, cells[j].lo, cells[j].hi, cells[j].state, cells[j].light) == (c.face, c.line, c.lo, c.hi, c.state, c.light) && cells[j].u == cells[j - 1].u + 1 {
            j += 1;
        }
        let (x, z) = if c.face < FACE_WEST { (c.u as u32, c.line as u32) } else { (c.line as u32, c.u as u32) };
        let q = pack_side(c.face, x, z, (j - i) as u32, c.lo as u32, c.hi as u32, c.state, c.light);
        if c.water {
            water.push(q);
        } else {
            solid.push(q);
        }
        i = j;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::colplane::ColumnPlane;
    use crate::key::SectionKey;
    use crate::section::Source;
    use crate::testutil::{table, v, LEAVES, STONE, WATER};
    use crate::{voxel, SECTION_VOLUME};

    const GROUND: u16 = STONE << 4;

    fn seg(bottom: u16, top: u16, state: u16) -> Segment {
        Segment { top, bottom, state, sky: 15 }
    }

    /// A section of `level` whose columns are `f(x, z)` (a stone voxel keeps it from being all air; the planes are the seed's, exact).
    fn section(level: u8, f: impl Fn(usize, usize) -> Vec<Segment>) -> Section {
        let mut vox = vec![0u32; SECTION_VOLUME];
        vox[voxel::index(0, 0, 0)] = v(STONE);
        let mut plane = ColumnPlane::empty();
        for z in 0..32 {
            for x in 0..32 {
                plane.set_column(x, z, &f(x, z));
            }
        }
        Section::from_voxels(SectionKey::new(0, level, 0, 0, 0), Source::Real, 1, vox, &table()).with_seed_columns(plane)
    }

    fn mesh(s: &Section, sides: [Option<&Section>; 6], cut: bool) -> SectionMesh {
        mesh_columns(s, &Neighbors { sides }, &table(), cut)
    }

    /// The four horizontal neighbours.
    fn ring(s: &Section) -> [Option<&Section>; 6] {
        [None, None, Some(s), Some(s), Some(s), Some(s)]
    }

    /// The non-skirt solid quads of a face.
    fn quads(m: &SectionMesh, face: u8) -> Vec<ColumnQuad> {
        m.solid.iter().filter(|q| !is_skirt(q)).map(|&q| unpack(q)).filter(|c| c.face == face).collect()
    }

    /// The same without the cut walls.
    fn exposed(m: &SectionMesh, face: u8) -> Vec<ColumnQuad> {
        quads(m, face).into_iter().filter(|c| c.light & LIGHT_CUT == 0).collect()
    }

    #[test]
    fn a_flat_plain_is_one_top_quad_and_no_sides_beside_equal_neighbours() {
        let flat = section(3, |_, _| vec![seg(0, 50, GROUND)]);
        let m = mesh(&flat, ring(&flat), true);
        let tops = quads(&m, FACE_UP);
        assert_eq!(tops.len(), 1);
        assert_eq!((tops[0].x, tops[0].z, tops[0].w, tops[0].h, tops[0].top), (0, 0, 32, 32, 50));
        for f in FACE_NORTH..=FACE_EAST {
            assert!(exposed(&m, f).is_empty(), "no exposed side beside an equal neighbour (face {f})");
        }
        assert!(m.water.is_empty());
    }

    #[test]
    fn a_step_has_its_exact_height_and_only_the_exposed_side() {
        let neigh = section(3, |_, _| vec![seg(0, 50, GROUND)]);
        let s = section(3, |x, z| vec![seg(0, if (x, z) == (10, 10) { 61 } else { 50 }, GROUND)]);
        let m = mesh(&s, ring(&neigh), false);
        let tops = quads(&m, FACE_UP);
        let hill: Vec<_> = tops.iter().filter(|c| c.top == 61).collect();
        assert_eq!(hill.len(), 1);
        assert_eq!((hill[0].x, hill[0].z, hill[0].w, hill[0].h), (10, 10, 1, 1), "the top is at 61 blocks exactly, not a multiple of the 8 block voxel");
        assert_eq!(tops.iter().map(|c| (c.w * c.h) as usize).sum::<usize>(), 1024, "every column has a top");
        for f in FACE_NORTH..=FACE_EAST {
            let sides = quads(&m, f);
            assert_eq!(sides.len(), 1, "face {f}");
            assert_eq!((sides[0].bottom, sides[0].top, sides[0].w), (50, 61, 1), "only the part over the neighbour column");
        }
    }

    #[test]
    fn a_wall_of_equal_columns_merges_along_the_border() {
        let neigh = section(3, |_, _| vec![seg(0, 40, GROUND)]);
        let s = section(3, |x, _| vec![seg(0, if (4..20).contains(&x) { 70 } else { 40 }, GROUND)]);
        let m = mesh(&s, ring(&neigh), false);
        // (the north side of the raised band: the columns 4..20 at z = 0 face the neighbour at 40: one wall 16 columns wide)
        let north: Vec<_> = quads(&m, FACE_NORTH).into_iter().filter(|c| c.z == 0).collect();
        assert_eq!(north.len(), 1);
        assert_eq!((north[0].x, north[0].w, north[0].bottom, north[0].top), (4, 16, 40, 70));
        let west = quads(&m, FACE_WEST);
        assert_eq!(west.len(), 1, "the band's west wall: 32 rows, one run along z");
        assert_eq!((west[0].x, west[0].z, west[0].w), (4, 0, 32));
    }

    #[test]
    fn a_canopy_is_its_own_segment_with_its_top_and_exposed_sides() {
        let leaves = LEAVES << 4;
        // ground to 50, leaves from 50 (on the ground) to 66 in column x = 5 of every row; beside: ground only
        let neigh = section(4, |_, _| vec![seg(0, 50, GROUND)]);
        let s = section(4, |x, _| if x == 5 { vec![seg(50, 66, leaves), seg(0, 50, GROUND)] } else { vec![seg(0, 50, GROUND)] });
        let m = mesh(&s, ring(&neigh), false);
        let tops = quads(&m, FACE_UP);
        assert!(tops.iter().any(|c| c.top == 66 && c.state == leaves && c.w == 1 && c.h == 32), "the canopy's top at its exact height");
        let ground_cells: usize = tops.iter().filter(|c| c.state == GROUND).map(|c| (c.w * c.h) as usize).sum();
        assert_eq!(ground_cells, 1024 - 32, "the ground under a canopy that rests on it is hidden");
        let west: Vec<_> = quads(&m, FACE_WEST).into_iter().filter(|c| c.state == leaves).collect();
        assert_eq!(west.len(), 1, "{west:?}");
        assert_eq!((west[0].bottom, west[0].top, west[0].w), (50, 66, 32));
        // a canopy that floats: the ground's top shows under it
        let s2 = section(4, |x, _| if x == 5 { vec![seg(56, 66, leaves), seg(0, 50, GROUND)] } else { vec![seg(0, 50, GROUND)] });
        let m2 = mesh(&s2, ring(&neigh), false);
        let ground_cells2: usize = quads(&m2, FACE_UP).iter().filter(|c| c.state == GROUND).map(|c| (c.w * c.h) as usize).sum();
        assert_eq!(ground_cells2, 1024);
    }

    #[test]
    fn water_goes_to_its_own_list_and_has_no_wall_at_the_edge_of_what_is_there() {
        let water = WATER << 4;
        let s = section(3, |_, _| vec![seg(60, 63, water), seg(0, 60, GROUND)]);
        let m = mesh(&s, [None; 6], false);
        let wt: Vec<_> = m.water.iter().map(|&q| unpack(q)).collect();
        assert!(wt.iter().all(|c| c.state == water && c.face == FACE_UP), "an absent neighbour: only the top");
        assert_eq!((wt.len(), wt[0].top, wt[0].w * wt[0].h), (1, 63, 1024));
        // the ground under the water keeps its top in the solid list, and its borders are walls (open sky beyond the ingested land)
        assert!(quads(&m, FACE_UP).iter().all(|c| c.top == 60));
        assert!(!quads(&m, FACE_NORTH).is_empty());
        // beside water of the same height there is no wall at all
        let both = mesh(&s, ring(&s), false);
        assert_eq!(both.water.len(), 1);
    }

    #[test]
    fn heights_are_measured_in_the_levels_unit() {
        assert_eq!((height_unit(3), height_unit(4), height_unit(5), height_unit(6), height_unit(7)), (1, 1, 2, 4, 8));
        let s = section(6, |_, _| vec![seg(0, 1000, GROUND)]);
        let m = mesh(&s, [None; 6], false);
        let t = quads(&m, FACE_UP);
        assert_eq!((t.len(), t[0].top), (1, 250), "1000 blocks in units of 4");
        let full = section(7, |_, _| vec![seg(0, 4096, GROUND)]);
        assert_eq!(quads(&mesh(&full, [None; 6], false), FACE_UP)[0].top, 512, "a full section height fits the 10 bits");
    }

    #[test]
    fn a_top_at_the_sections_edge_is_hidden_by_the_ground_above() {
        let s = section(3, |_, _| vec![seg(0, 256, GROUND)]);
        let above = section(3, |_, _| vec![seg(0, 30, GROUND)]);
        assert!(quads(&mesh(&s, [None, Some(&above), None, None, None, None], false), FACE_UP).is_empty());
        assert_eq!(quads(&mesh(&s, [None; 6], false), FACE_UP).len(), 1);
    }

    #[test]
    fn the_cut_walls_and_the_skirts_are_marked_and_the_skirts_sort_last() {
        let flat = section(3, |_, _| vec![seg(0, 50, GROUND)]);
        let m = mesh(&flat, ring(&flat), true);
        // (level 3: a chunk plane every two columns: the cut wall is the top two voxels, 16 blocks, of every column against a plane)
        let cutq: Vec<_> = m.solid.iter().filter(|q| !is_skirt(q)).map(|&q| unpack(q)).filter(|c| c.light & LIGHT_CUT != 0).collect();
        assert!(!cutq.is_empty() && cutq.iter().all(|c| (c.bottom, c.top) == (34, 50)));
        assert!(mesh(&flat, ring(&flat), false).solid.iter().all(|q| unpack(*q).light & LIGHT_CUT == 0));
        let n_skirts: usize = m.skirts.iter().map(|&n| n as usize).sum();
        assert!(n_skirts > 0 && m.solid[m.solid.len() - n_skirts..].iter().all(is_skirt) && m.solid[..m.solid.len() - n_skirts].iter().all(|q| !is_skirt(q)));
        assert!(m.skirts.iter().all(|&n| n == 1), "a flat border is one skirt a side: {:?}", m.skirts);
        // the skirt wall closes the whole hidden border down to the section's bottom
        assert!(m.solid[m.solid.len() - n_skirts..].iter().all(|&q| (unpack(q).bottom, unpack(q).top, unpack(q).w) == (0, 50, 32)));
    }

    #[test]
    fn a_plane_that_moved_at_a_border_reaches_that_neighbour_only() {
        use crate::mesh::{FACE_DOWN, FACE_EAST, FACE_NORTH, FACE_SOUTH, FACE_WEST};
        let a = section(3, |_, _| vec![seg(10, 50, GROUND)]);
        let same = section(3, |_, _| vec![seg(10, 50, GROUND)]);
        assert_eq!(crate::mip::plane_reach(&a, &same, &table()), 0);
        // a column deep inside: nothing outside is told
        let deep = section(3, |x, z| vec![seg(10, if (x, z) == (10, 10) { 55 } else { 50 }, GROUND)]);
        assert_eq!(crate::mip::plane_reach(&a, &deep, &table()), 0);
        // a column on the west border; and one that reaches the section's bottom tells the section below
        let west = section(3, |x, z| vec![seg(10, if (x, z) == (0, 7) { 55 } else { 50 }, GROUND)]);
        assert_eq!(crate::mip::plane_reach(&a, &west, &table()), 1 << FACE_WEST);
        let low = section(3, |x, z| vec![seg(if (x, z) == (31, 31) { 0 } else { 10 }, 50, GROUND)]);
        assert_eq!(crate::mip::plane_reach(&a, &low, &table()), (1 << FACE_DOWN) | (1 << FACE_SOUTH) | (1 << FACE_EAST));
        let _ = FACE_NORTH;
    }

    #[test]
    fn nothing_crashes_on_an_empty_section_or_absent_neighbours() {
        let empty = Section::empty(SectionKey::new(0, 4, 0, 0, 0), Source::Real, 0);
        assert!(mesh(&empty, [None; 6], true).is_empty());
        let s = section(5, |x, z| if (x + z) % 3 == 0 { vec![seg(10, 100, GROUND)] } else { vec![] });
        let m = mesh(&s, [None; 6], true);
        assert!(!m.solid.is_empty());
    }

    #[test]
    fn quads_round_trip_and_are_told_from_voxel_quads() {
        for top in [1u32, 31, 32, 255, 256, 511, 1023] {
            let q = pack_up(31, 2, 1, 32, top, 0xABCD, 0xF0);
            let c = unpack(q);
            assert_eq!((c.face, c.x, c.z, c.w, c.h, c.top, c.state, c.light), (FACE_UP, 31, 2, 1, 32, top, 0xABCD, 0xF0));
            assert!(is_column(&q) && !is_skirt(&q));
        }
        for (b, t) in [(0u32, 1u32), (5, 1023), (300, 700), (1022, 1023)] {
            let q = pack_side(FACE_EAST, 3, 29, 17, b, t, 0x1234, 0x72);
            let c = unpack(q);
            assert_eq!((c.face, c.x, c.z, c.w, c.bottom, c.top, c.state, c.light), (FACE_EAST, 3, 29, 17, b, t, 0x1234, 0x72));
            assert!(is_column(&q) && is_skirt(&q) && crate::mesh::is_skirt(&q));
        }
        // a voxel quad is never a column quad, and a voxel skirt is still one
        let voxel_quad = crate::mesh::pack_quad(1, 2, 3, 4, 5, FACE_NORTH, 7, 0xF0, 0);
        assert!(!is_column(&voxel_quad) && !crate::mesh::is_skirt(&voxel_quad));
        assert!(crate::mesh::is_skirt(&crate::mesh::pack_quad(1, 2, 3, 4, 5, FACE_NORTH, 7, 0xF0, crate::mesh::SKIRT_BIOME)));
        let mut wt = crate::mesh::pack_quad(1, 2, 3, 4, 5, FACE_UP, 7, 0xF0, 0);
        wt[0] |= crate::mesh::FLAG_WATER_TOP;
        assert!(!is_column(&wt));
    }

    #[test]
    fn a_height_past_the_section_is_clamped_to_its_top() {
        // a stored top of 4000 at level 3 (the section is 256 blocks high): every quad stays a column quad inside the 10-bit units
        let s = section(3, |x, _| if x == 0 { vec![seg(0, 4000, GROUND)] } else { vec![seg(0, 50, GROUND)] });
        let m = mesh(&s, [None; 6], false);
        assert!(!m.solid.is_empty());
        for &q in m.solid.iter().chain(m.water.iter()) {
            let c = unpack(q);
            assert!(is_column(&q) && c.face <= 5 && c.top <= 512, "{c:?}");
        }
    }

    #[test]
    fn the_renderer_entry_points_draw_columns_from_level_3_and_voxels_below() {
        let s = section(3, |_, _| vec![seg(0, 50, GROUND)]);
        let m = crate::mesh::mesh_section_cut(&s, &Neighbors::default(), &table(), &|_, _| false);
        assert!(!m.solid.is_empty() && m.solid.iter().all(is_column));
        crate::mesh::COLUMNS_TEST.with(|c| c.set(Some(false)));
        let off = crate::mesh::mesh_section_cut(&s, &Neighbors::default(), &table(), &|_, _| false);
        crate::mesh::COLUMNS_TEST.with(|c| c.set(None));
        assert!(!off.solid.is_empty() && off.solid.iter().all(|q| !is_column(q)), "MC_LOD_COLUMNS=0: the voxel quads of before");
        let low = section(2, |_, _| vec![]);
        let m2 = crate::mesh::mesh_section_cut(&low, &Neighbors::default(), &table(), &|_, _| false);
        assert!(m2.solid.iter().all(|q| !is_column(q)));
    }
}
