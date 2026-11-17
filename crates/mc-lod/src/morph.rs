//! LOD v2, level morph (T1 without a format change; docs/extensions/lod/MORPH.md): the data the mesher gives the vertex shader so that the land of level L
//! turns into the land of level L + 1 *before* the place where the renderer switches levels, instead of jumping there.
//!
//! The mip rounds the ground up ("opaque wins", [`crate::mip`] rule 3): a voxel of level L + 1 is solid when any of its eight children is, so its top lies up to
//! one child voxel (and with an overhang more) above the children's ground. For every **column top** of level L (an opaque voxel with a non-opaque voxel above)
//! the mesher finds where the parent's top will be over that column, the *rise* in whole child voxels (0..=[`RISE_MAX`]), with the mip's own function
//! ([`crate::mip::reduce_group_level`]) on the 2 x 2 x 2 groups above the top. Groups never cross a section, so the section and its up neighbour are enough: no
//! parent section is read, meshing a leaf does not wait for its ancestors.
//!
//! The rise travels in the quad's biome byte (word 1 bits 24..32, 0 on every face since LK-4; `0xFE` is a skirt):
//! - `0xF0 | rise` (rise 1..=3): the up face of a column top, and the side faces of that voxel (their top edge follows);
//! - `0xE0 | bottom << 2 | top`: a **morph wall**, a side face of no height above the owner voxel, between two column tops of the same height whose rises
//!   differ (`top` the owner's rise, `bottom` the neighbour's): it closes the slit that opens between them while they rise by different amounts.
//!
//! The shader moves a vertex up by `rise * m`, `m` 0..1 from the distance (`render-vk` `lod/look.rs` `morph_weight`); with `m = 0` everything is where it was
//! and a morph wall is degenerate.

use crate::mesh::{Neighbors, Quad};
use crate::mip::reduce_group_level;
use crate::section::Section;
use crate::voxel::{ClassTable, Voxel};
use crate::{SECTION_DIM, SECTION_VOLUME};

/// The most a top rises, in voxels of its level (two bits of the quad).
pub const RISE_MAX: u8 = 3;
/// The biome byte of a risen face: `MORPH_TOP | rise`.
pub const MORPH_TOP: u8 = 0xF0;
/// The biome byte of a morph wall: `MORPH_WALL | bottom << 2 | top`.
pub const MORPH_WALL: u8 = 0xE0;
/// [`RiseMap`]: the voxel is not a column top.
pub const NOT_TOP: u8 = 0xFF;

/// The biome byte of a face of a column top that rises `rise` voxels (0 = the plain byte).
pub const fn top_byte(rise: u8) -> u8 {
    if rise == 0 {
        0
    } else {
        MORPH_TOP | rise
    }
}

/// The biome byte of a morph wall whose top edge rises `top` and whose bottom edge rises `bottom` (`bottom < top`).
pub const fn wall_byte(top: u8, bottom: u8) -> u8 {
    MORPH_WALL | bottom << 2 | top
}

/// The rise of a quad's top edge (0 for a plain face, a skirt, a morph wall).
pub fn quad_rise(q: &Quad) -> u8 {
    let b = (q[1] >> 24) as u8;
    if b & 0xFC == MORPH_TOP {
        b & 3
    } else {
        0
    }
}

/// `(top, bottom)` of a morph wall, `None` for any other quad.
pub fn quad_wall(q: &Quad) -> Option<(u8, u8)> {
    let b = (q[1] >> 24) as u8;
    (b & 0xF0 == MORPH_WALL && (q[0] >> 25) & 7 < 6).then_some((b & 3, (b >> 2) & 3))
}

/// The voxel at section-local `(x, y, z)`; one coordinate may leave the section by up to a section (the neighbour on that side). `None`: the neighbour is absent,
/// or two coordinates leave (a diagonal section, which the mesher does not have).
pub fn get_ext(s: &Section, n: &Neighbors<'_>, x: i32, y: i32, z: i32) -> Option<Voxel> {
    const D: i32 = SECTION_DIM as i32;
    let c = [x, y, z];
    let mut axis = usize::MAX;
    for (i, v) in c.iter().enumerate() {
        if !(0..D).contains(v) {
            if axis != usize::MAX || !(-D..2 * D).contains(v) {
                return None;
            }
            axis = i;
        }
    }
    if axis == usize::MAX {
        return Some(s.get(x as usize, y as usize, z as usize));
    }
    // (faces: 0 -Y, 1 +Y, 2 -Z, 3 +Z, 4 -X, 5 +X)
    let face = [[4usize, 5], [0, 1], [2, 3]][axis][usize::from(c[axis] >= D)];
    let mut q = c;
    q[axis] = c[axis].rem_euclid(D);
    n.sides[face].map(|o| o.get(q[0] as usize, q[1] as usize, q[2] as usize))
}

#[inline]
fn opaque(s: &Section, n: &Neighbors<'_>, table: &ClassTable, x: i32, y: i32, z: i32) -> bool {
    get_ext(s, n, x, y, z).is_some_and(|v| table.is_opaque(v))
}

/// True when the voxel is a column top: opaque, the voxel above it not (an absent section above is open sky, as in the mesher).
pub fn is_top(s: &Section, n: &Neighbors<'_>, table: &ClassTable, x: i32, y: i32, z: i32) -> bool {
    opaque(s, n, table, x, y, z) && !opaque(s, n, table, x, y + 1, z)
}

/// True when the parent voxel of the 2 x 2 x 2 group whose lowest corner is `(gx, gy, gz)` (even) is opaque: the mip's rule, by the mip's function. A group
/// in a section the mesher does not have is open.
fn parent_opaque(s: &Section, n: &Neighbors<'_>, table: &ClassTable, gx: i32, gy: i32, gz: i32) -> bool {
    let mut g: [Voxel; 8] = [0; 8];
    let mut any = false;
    for (i, slot) in g.iter_mut().enumerate() {
        // (the mip's group index: dx | dz << 1 | dy << 2)
        let (dx, dz, dy) = ((i & 1) as i32, ((i >> 1) & 1) as i32, (i >> 2) as i32);
        let v = get_ext(s, n, gx + dx, gy + dy, gz + dz).unwrap_or(0);
        any |= table.is_opaque(v);
        *slot = v;
    }
    any && table.is_opaque(reduce_group_level(&g, table, s.key.level()))
}

/// The rise of the column top at `(x, y, z)`: how many voxels above its own top the parent's top lies over this column, at most [`RISE_MAX`]. The parent's
/// column is walked up from the cell above the top, two groups at most (a third solid group is an overhang the morph leaves to the level switch).
pub fn rise_at(s: &Section, n: &Neighbors<'_>, table: &ClassTable, x: i32, y: i32, z: i32) -> u8 {
    let (gx, gz) = (x & !1, z & !1);
    let mut top = y + 1;
    for _ in 0..2 {
        let gy = top & !1;
        if !parent_opaque(s, n, table, gx, gy, gz) {
            break;
        }
        top = gy + 2;
    }
    ((top - y - 1) as u8).min(RISE_MAX)
}

/// The rise of every column top of a section ([`NOT_TOP`] elsewhere).
pub struct RiseMap {
    rise: Vec<u8>,
}

impl RiseMap {
    /// The rise of the voxel, [`NOT_TOP`] when it is not a column top.
    #[inline]
    pub fn get(&self, p: [usize; 3]) -> u8 {
        self.rise[crate::voxel::index(p[0], p[1], p[2])]
    }
    /// [`Self::get`] for signed coordinates, `None` outside the section.
    #[inline]
    pub fn at(&self, x: i32, y: i32, z: i32) -> Option<u8> {
        const D: i32 = SECTION_DIM as i32;
        ((0..D).contains(&x) && (0..D).contains(&y) && (0..D).contains(&z)).then(|| self.get([x as usize, y as usize, z as usize]))
    }
}

/// The rises of a section, `None` when no top of it rises (nothing to tag, no wall of its own: the mesh is the plain one).
pub fn rise_map(s: &Section, n: &Neighbors<'_>, table: &ClassTable) -> Option<RiseMap> {
    let mut rise = vec![NOT_TOP; SECTION_VOLUME];
    let mut any = false;
    for y in 0..SECTION_DIM {
        for z in 0..SECTION_DIM {
            for x in 0..SECTION_DIM {
                if !table.is_opaque(s.get(x, y, z)) {
                    continue;
                }
                let (xi, yi, zi) = (x as i32, y as i32, z as i32);
                if opaque(s, n, table, xi, yi + 1, zi) {
                    continue;
                }
                let r = rise_at(s, n, table, xi, yi, zi);
                any |= r > 0;
                rise[crate::voxel::index(x, y, z)] = r;
            }
        }
    }
    any.then_some(RiseMap { rise })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::key::SectionKey;
    use crate::section::Source;
    use crate::testutil::{table, v, LEAVES, STONE};
    use crate::voxel;

    fn section(f: impl Fn(usize, usize, usize) -> Voxel) -> Section {
        let mut vox = vec![0u32; SECTION_VOLUME];
        for y in 0..32 {
            for z in 0..32 {
                for x in 0..32 {
                    vox[voxel::index(x, y, z)] = f(x, y, z);
                }
            }
        }
        Section::from_voxels(SectionKey::new(0, 0, 0, 0, 0), Source::Real, 1, vox, &table())
    }

    fn none() -> Neighbors<'static> {
        Neighbors::default()
    }

    #[test]
    fn the_bytes_round_trip_and_never_look_like_a_skirt() {
        for r in 1..=RISE_MAX {
            let q: Quad = [1 << 25, (top_byte(r) as u32) << 24];
            assert_eq!(quad_rise(&q), r);
            assert_eq!(quad_wall(&q), None);
            assert!(!crate::mesh::is_skirt(&q));
            for b in 0..r {
                let w: Quad = [3 << 25, (wall_byte(r, b) as u32) << 24];
                assert_eq!(quad_wall(&w), Some((r, b)));
                assert_eq!(quad_rise(&w), 0);
                assert!(!crate::mesh::is_skirt(&w));
            }
        }
        assert_eq!(top_byte(0), 0, "no rise: the plain byte, the quad is the old one bit for bit");
        let skirt: Quad = [3 << 25, (crate::mesh::SKIRT_BIOME as u32) << 24];
        assert_eq!((quad_rise(&skirt), quad_wall(&skirt)), (0, None));
    }

    #[test]
    fn a_top_in_the_lower_half_of_its_group_rises_one_and_one_in_the_upper_half_none() {
        // ground to y = 10 (even: the lower voxel of the group 10..11): the parent voxel is solid to 12
        let low = section(|_, y, _| if y <= 10 { v(STONE) } else { 0 });
        assert_eq!(rise_at(&low, &none(), &table(), 5, 10, 7), 1);
        let m = rise_map(&low, &none(), &table()).expect("the tops rise");
        assert_eq!(m.get([5, 10, 7]), 1);
        assert_eq!(m.get([5, 9, 7]), NOT_TOP, "a voxel under the top");
        assert_eq!(m.get([5, 11, 7]), NOT_TOP, "air");
        // ground to y = 11 (odd): the parent's top is the child's
        let high = section(|_, y, _| if y <= 11 { v(STONE) } else { 0 });
        assert_eq!(rise_at(&high, &none(), &table(), 5, 11, 7), 0);
        assert!(rise_map(&high, &none(), &table()).is_none(), "nothing rises: no map, the plain mesh");
    }

    #[test]
    fn a_block_in_the_group_above_lifts_the_columns_beside_it_by_two() {
        // ground to 11, one block at (4, 12, 4): the group x 4..5, y 12..13, z 4..5 becomes a solid parent voxel
        let s = section(|x, y, z| if y <= 11 || (x, y, z) == (4, 12, 4) { v(STONE) } else { 0 });
        let t = table();
        for (x, z) in [(5, 4), (4, 5), (5, 5)] {
            assert_eq!(rise_at(&s, &none(), &t, x, 11, z), 2, "column {x} {z}: from 12 to 14");
        }
        assert_eq!(rise_at(&s, &none(), &t, 4, 12, 4), 1, "the block itself: from 13 to 14");
        assert_eq!(rise_at(&s, &none(), &t, 6, 11, 4), 0, "the next group is untouched");
        assert!(!is_top(&s, &none(), &t, 4, 11, 4), "the ground under the block is no top");
    }

    #[test]
    fn the_rise_follows_the_mips_rule_not_any_opaque() {
        // (mip rule 8: a group with leaves is leaves unless four of its children are opaque) one log among leaves does not make a solid parent
        let s = section(|x, y, z| {
            if y <= 11 {
                v(STONE)
            } else if (x, y, z) == (4, 12, 4) {
                v(STONE)
            } else if (4..6).contains(&x) && (12..14).contains(&y) && (4..6).contains(&z) {
                v(LEAVES)
            } else {
                0
            }
        });
        assert_eq!(rise_at(&s, &none(), &table(), 8, 11, 8), 0);
        // the top of the single block: its own group is a leaves group at the next level, so it does not rise
        assert_eq!(rise_at(&s, &none(), &table(), 4, 12, 4), 0);
    }

    #[test]
    fn the_groups_above_the_section_come_from_the_up_neighbour_and_an_absent_one_is_open() {
        // ground to 31 (odd): the group above is in the section above
        let s = section(|_, _, _| v(STONE));
        let up = section(|x, y, z| if (x, y, z) == (0, 0, 0) { v(STONE) } else { 0 });
        let nb = Neighbors { sides: [None, Some(&up), None, None, None, None] };
        assert_eq!(rise_at(&s, &nb, &table(), 1, 31, 1), 2, "the block at (0, 32, 0) fills the parent voxel over the column (1, 1)");
        assert_eq!(rise_at(&s, &nb, &table(), 2, 31, 1), 0);
        assert_eq!(rise_at(&s, &none(), &table(), 1, 31, 1), 0, "no section above: open sky");
        assert!(!is_top(&s, &nb, &table(), 0, 31, 0), "covered by the neighbour's block");
        assert!(is_top(&s, &none(), &table(), 0, 31, 0));
    }

    #[test]
    fn get_ext_reads_one_neighbour_and_no_diagonal() {
        let s = section(|_, _, _| 0);
        let east = section(|x, _, _| if x == 0 { v(STONE) } else { 0 });
        let nb = Neighbors { sides: [None, None, None, None, None, Some(&east)] };
        assert_eq!(get_ext(&s, &nb, 32, 3, 3).map(voxel::state), Some(voxel::state(v(STONE))));
        assert_eq!(get_ext(&s, &nb, 33, 3, 3).map(voxel::state), Some(0));
        assert_eq!(get_ext(&s, &nb, -1, 3, 3), None, "no west neighbour");
        assert_eq!(get_ext(&s, &nb, 32, 32, 3), None, "a diagonal section");
        assert_eq!(get_ext(&s, &nb, 5, 3, 3), Some(0));
    }

    #[test]
    fn the_rise_is_capped() {
        // a column top at 11 under a tall overhang that starts in the next column of its group: groups 12..13 and 14..15 are solid parents
        let s = section(|x, y, z| if y <= 11 || ((x, z) == (4, 4) && y <= 20) { v(STONE) } else { 0 });
        assert_eq!(rise_at(&s, &none(), &table(), 5, 11, 4), RISE_MAX, "4 voxels to the parent's top, 3 kept");
    }
}
