//! V2-4, surface-true coarse geometry (docs/extensions/lod/V2-PLAN.md D3, "fill plane"): where a section of level >= 1 carries a fill plane ([`Section::fill`]), the
//! top face of a column's topmost opaque voxel is drawn at the voxel's fill height instead of at the voxel's top, so the coarse ground lies where the mean ground is
//! (the mip rounds the ground *up* by up to a whole voxel otherwise, and the land jumps at every level border).
//!
//! - **Top height** ([`top16`]): in 16ths of the voxel (1..=16), `round(fill * 16 / 255)`, at least 1. Only a *top* (an opaque voxel with nothing opaque above it) is
//!   lowered; any other voxel is full.
//! - **On the quad** (opaque faces only): [`FLAG_SURF`] (word 0 bit 30, the leaf depth's bit, which an opaque face never uses) says the biome byte of word 1 holds
//!   `drop << 4 | lift` (both in 16ths of a voxel): the face's *top* edge is `drop` lower than the voxel's top (the up face, the top edge of the side faces) and its
//!   *bottom* edge `lift` higher than the voxel's floor (a step wall). Quads merge only with the same byte. Faces of a skirt carry their drop in the low three bits of their marker
//!   byte instead ([`crate::mesh::SKIRT_BIOME`], eighths of a voxel).
//! - **Step walls** (`mesh.rs` `step_wall`): two opaque voxels side by side have no face between them. When the voxel beside a lowered top is full (or lower),
//!   the face of the taller one between the two tops is the wall that closes the slit, from the lower top (`lift`) to its own top.
//!
//! A section gets all of this when it, or a neighbour it meshes against, holds a plane ([`enabled`]); without any plane the mesh is the old one, bit for bit.

use crate::mesh::Neighbors;
use crate::section::Section;
use crate::voxel::ClassTable;
use crate::SECTION_DIM;

/// Word 0 bit 30 of an opaque quad: the biome byte is `drop << 4 | lift` (see the module docs).
pub const FLAG_SURF: u32 = 1 << 30;

/// The height, in 16ths of a voxel (1..=16), a fill byte stands for.
#[inline]
pub const fn quant16(fill: u8) -> u8 {
    let h = (fill as u32 * 16 + 127) / 255;
    if h < 1 {
        1
    } else if h > 16 {
        16
    } else {
        h as u8
    }
}

/// The biome byte of a surface quad: its top edge `drop` and its bottom edge `lift` (16ths of a voxel, 0..=15 each).
#[inline]
pub const fn surf_byte(drop: u8, lift: u8) -> u8 {
    (drop << 4) | (lift & 15)
}

/// `(drop, lift)` of a surface quad ([`FLAG_SURF`] set), `None` for any other. Only meaningful for an opaque quad (a quad of leaves keeps its depth in the same bit).
pub fn quad_surf(q: &[u32; 2]) -> Option<(u8, u8)> {
    if q[0] & FLAG_SURF == 0 {
        return None;
    }
    let b = (q[1] >> 24) as u8;
    Some((b >> 4, b & 15))
}

/// The marker byte of a skirt whose top edge is lowered to the owner's fill height `h16` (16ths): `SKIRT_BIOME | drop`, the drop in eighths of a voxel, rounded so the
/// skirt reaches at least the ground (`ceil(h / 2) / 8`).
#[inline]
pub const fn skirt_byte(h16: u8) -> u8 {
    crate::mesh::SKIRT_BIOME | (8 - h16.div_ceil(2))
}

/// The drop, in voxels, of a skirt byte (0 for the plain marker).
#[inline]
pub fn skirt_drop(byte: u8) -> f32 {
    (byte & 7) as f32 / 8.0
}

/// Whether sections of this mesh get surface-true tops and step walls: level >= 1 and the section or one of its neighbours holds a fill plane, or level 0 and it or a neighbour holds a snow layer.
pub fn enabled(s: &Section, n: &Neighbors<'_>, table: &ClassTable) -> bool {
    if s.key.level() == 0 {
        // (LOD-PT0718-A: a level-0 section has no plane; a snow layer in it or beside it is a thin top, 1 to 8 eighths of its block: [`crate::section::derived_fill_l0`];
        // LOD-SHAPES: so is a slab or a stair)
        let any = |o: &Section| o.has_block(crate::section::SNOW_LAYER) || o.has_shaped(table);
        return any(s) || n.sides.iter().flatten().any(|o| o.key.level() == 0 && any(o));
    }
    s.fill().is_some() || n.sides.iter().flatten().any(|o| o.fill().is_some())
}

/// The section and index of the voxel at section-local `(x, y, z)`; one coordinate may leave the section by up to a section (the neighbour on that side). `None`: that
/// neighbour is absent, or two coordinates leave (a diagonal section, which the mesher does not have).
pub fn locate<'a>(s: &'a Section, n: &Neighbors<'a>, x: i32, y: i32, z: i32) -> Option<(&'a Section, usize)> {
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
        return Some((s, crate::voxel::index(x as usize, y as usize, z as usize)));
    }
    // (faces: 0 -Y, 1 +Y, 2 -Z, 3 +Z, 4 -X, 5 +X)
    let face = [[4usize, 5], [0, 1], [2, 3]][axis][usize::from(c[axis] >= D)];
    let mut q = c;
    q[axis] = c[axis].rem_euclid(D);
    n.sides[face].map(|o| (o, crate::voxel::index(q[0] as usize, q[1] as usize, q[2] as usize)))
}

/// The top height (16ths of a voxel, 1..=16) of the opaque voxel at `(x, y, z)` (see [`locate`] for the reach): its fill when it is a top (nothing opaque above it; a
/// voxel above that is in a section the mesher does not have counts as open), else 16. A voxel that is not there is full.
pub fn top16(s: &Section, n: &Neighbors<'_>, table: &ClassTable, x: i32, y: i32, z: i32) -> u8 {
    let Some((sec, i)) = locate(s, n, x, y, z) else { return 16 };
    let h = quant16(sec.fill_at(i, table));
    if h >= 16 {
        return 16;
    }
    let up_opaque = locate(s, n, x, y + 1, z).is_some_and(|(s2, j)| table.is_opaque(s2.get_index(j)));
    if up_opaque {
        16
    } else {
        h
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heights_quantize_to_sixteenths_and_never_vanish() {
        assert_eq!(quant16(255), 16);
        assert_eq!(quant16(248), 16, "within a 32nd of full");
        assert_eq!(quant16(247), 15);
        assert_eq!(quant16(128), 8);
        assert_eq!(quant16(0), 1, "a top is never thinner than 1/16");
        assert_eq!(quant16(1), 1);
        for f in 0..=255u8 {
            let h = quant16(f) as f32 / 16.0;
            let t = f as f32 / 255.0;
            assert!(((h - t).abs() <= 1.0 / 32.0 + 1e-6) || f < 8, "fill {f}: {h} vs {t}");
        }
    }

    #[test]
    fn the_byte_holds_both_edges() {
        for d in 0..16u8 {
            for l in 0..16u8 {
                let q = [FLAG_SURF, (surf_byte(d, l) as u32) << 24];
                assert_eq!(quad_surf(&q), Some((d, l)));
            }
        }
        assert_eq!(quad_surf(&[0, 0xF3 << 24]), None);
        assert_eq!(skirt_byte(16), crate::mesh::SKIRT_BIOME);
        assert_eq!(skirt_byte(1), crate::mesh::SKIRT_BIOME | 7);
        assert_eq!(skirt_byte(8) & 7, 4);
        // the skirt reaches at least the ground
        for h in 1..=16u8 {
            assert!(1.0 - skirt_drop(skirt_byte(h)) >= h as f32 / 16.0 - 1e-6, "h {h}");
        }
    }

    use crate::key::SectionKey;
    use crate::mesh::{is_skirt, mesh_section_cut, unpack_quad, SectionMesh, FACE_NORTH, FACE_UP, FACE_WEST};
    use crate::section::Source;
    use crate::testutil::{table, v, STONE};
    use crate::voxel::{index, pack};

    /// A level-1 section whose column `(x, z)` has `top(x, z)` = (voxel row of the top voxel, its fill byte): stone up to and including it, open sky above.
    fn hills(key: SectionKey, top: impl Fn(usize, usize) -> (usize, u8)) -> Section {
        let t = table();
        let mut vox = vec![pack(0, 1, 0xF0); crate::SECTION_VOLUME];
        let mut fill = vec![0u8; crate::SECTION_VOLUME];
        for z in 0..32 {
            for x in 0..32 {
                let (ty, f) = top(x, z);
                for y in 0..=ty {
                    vox[index(x, y, z)] = v(STONE);
                    fill[index(x, y, z)] = if y == ty { f } else { 255 };
                }
            }
        }
        Section::from_voxels_fill(key, Source::Real, 1, vox, fill, &t)
    }

    fn mesh(s: &Section, n: &Neighbors<'_>) -> SectionMesh {
        mesh_section_cut(s, n, &table(), &|_, _| false)
    }

    fn key() -> SectionKey {
        SectionKey::new(0, 1, 0, 0, 0)
    }

    /// The height of the top face drawn over column `(x, z)`, in voxels of the section.
    fn drawn_top(m: &SectionMesh, x: u32, z: u32) -> Option<f32> {
        m.solid.iter().find_map(|q| {
            let (qx, qy, qz, w, h, face, ..) = unpack_quad(*q);
            (face == FACE_UP && (qx..qx + w).contains(&x) && (qz..qz + h).contains(&z)).then(|| {
                let drop = quad_surf(q).map_or(0, |d| d.0);
                qy as f32 + 1.0 - drop as f32 / 16.0
            })
        })
    }

    #[test]
    fn a_partly_full_top_is_drawn_at_its_fill_and_a_full_one_where_it_was() {
        // column x < 16: the top voxel (row 5) is half full; x >= 16: full
        let s = hills(key(), |x, _| (5, if x < 16 { 128 } else { 255 }));
        let m = mesh(&s, &Neighbors::default());
        assert_eq!(drawn_top(&m, 3, 4), Some(5.0 + 8.0 / 16.0));
        assert_eq!(drawn_top(&m, 20, 4), Some(6.0));
        let ups: Vec<_> = m.solid.iter().filter(|q| unpack_quad(**q).5 == FACE_UP).collect();
        assert_eq!(ups.len(), 2, "each half is one merged quad");
        assert!(ups.iter().any(|q| quad_surf(q) == Some((8, 0))));
        assert!(ups.iter().any(|q| quad_surf(q).is_none()), "a full top carries no byte: the old quad");
    }

    #[test]
    fn a_wall_closes_the_step_between_a_lowered_top_and_a_full_one() {
        let s = hills(key(), |x, _| (5, if x < 16 { 128 } else { 255 }));
        let m = mesh(&s, &Neighbors::default());
        // the full column at x = 16 shows its west face against the lowered top at x = 15, from its fill (8/16) up to the voxel top
        let w: Vec<_> = m.solid.iter().filter(|q| {
            let u = unpack_quad(**q);
            u.5 == FACE_WEST && u.0 == 16 && u.1 == 5
        }).collect();
        assert_eq!(w.len(), 1);
        assert_eq!(quad_surf(w[0]), Some((0, 8)));
        // none in the other direction: the lowered top's own east face is hidden behind the taller one
        assert!(m.solid.iter().all(|q| {
            let u = unpack_quad(*q);
            q[0] & crate::mesh::FLAG_CUT != 0 || !(u.5 == crate::mesh::FACE_EAST && u.0 == 15 && u.1 == 5)
        }));
    }

    #[test]
    fn two_tops_of_the_same_height_have_no_wall() {
        let s = hills(key(), |_, _| (5, 128));
        let m = mesh(&s, &Neighbors::default());
        // the section's border sides are open (no neighbour): their faces are the lowered side faces of the top voxel; inside, nothing
        for q in &m.solid {
            if q[0] & crate::mesh::FLAG_CUT != 0 {
                continue;
            }
            let u = unpack_quad(*q);
            if u.5 != FACE_UP && u.5 != crate::mesh::FACE_DOWN {
                assert!(u.0 == 0 || u.0 == 31 || u.2 == 0 || u.2 == 31 || u.1 < 5, "no inner wall at {u:?}");
            }
        }
        assert!(m.solid.iter().filter(|q| unpack_quad(**q).5 == FACE_UP).all(|q| quad_surf(q) == Some((8, 0))));
    }

    #[test]
    fn the_side_faces_of_a_lowered_top_lose_the_same_height() {
        let s = hills(key(), |_, _| (5, 128));
        let m = mesh(&s, &Neighbors::default());
        let sides: Vec<_> = m.solid.iter().filter(|q| unpack_quad(**q).5 == FACE_WEST && unpack_quad(**q).1 == 5).collect();
        assert!(!sides.is_empty());
        assert!(sides.iter().all(|q| quad_surf(q) == Some((8, 0))), "the row of the top voxel is lowered");
        // the rows below are plain voxels
        assert!(m.solid.iter().filter(|q| unpack_quad(**q).5 == FACE_WEST && unpack_quad(**q).1 < 5).all(|q| quad_surf(q).is_none()));
    }

    /// V2-4 test of the row: on a slope the top face lies within 1/16 voxel of the mean ground.
    #[test]
    fn the_top_of_a_mipped_slope_is_within_a_sixteenth_of_the_mean_ground() {
        let t = table();
        let p = key();
        // level 0 ground: each 2 x 2 group of columns has heights between 2k and 2k + 2 (the mean lies inside the voxel row k), a rolling pattern of k
        let mut seed = 99u64;
        let mut rnd = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize
        };
        let mut groups = vec![(0usize, [0usize; 4]); 16 * 16];
        for g in groups.iter_mut() {
            let k = 3 + rnd() % 6;
            *g = (k, [2 * k + rnd() % 3, 2 * k + rnd() % 3, 2 * k + rnd() % 3, 2 * k + rnd() % 3]);
        }
        let height = |x: usize, z: usize| groups[(z / 2) * 16 + x / 2].1[(x & 1) | (z & 1) << 1];
        let mut vox = vec![pack(0, 1, 0xF0); crate::SECTION_VOLUME];
        for z in 0..32 {
            for x in 0..32 {
                for y in 0..height(x, z) {
                    vox[index(x, y, z)] = v(STONE);
                }
            }
        }
        let child = Section::from_voxels(p.child(0), Source::Real, 1, vox, &t);
        let parent = crate::mip::downsample(p, &[Some(&child), None, None, None, None, None, None, None], &t);
        assert!(parent.fill().is_some());
        let m = mesh(&parent, &Neighbors::default());
        for gz in 0..8usize {
            for gx in 0..8usize {
                let (_, hs) = groups[gz * 16 + gx];
                let mean = hs.iter().sum::<usize>() as f32 / 4.0; // in blocks
                let top = drawn_top(&m, gx as u32, gz as u32).expect("a top face") * 2.0;
                assert!((top - mean).abs() <= 2.0 / 16.0 + 1e-4, "group ({gx}, {gz}): drawn {top} vs mean ground {mean}");
            }
        }
    }

    #[test]
    fn without_a_plane_in_reach_the_mesh_is_the_plain_one() {
        let t = table();
        let vox: Vec<_> = (0..crate::SECTION_VOLUME).map(|i| if (i >> 10) < 6 { v(STONE) } else { pack(0, 1, 0xF0) }).collect();
        let s = Section::from_voxels(key(), Source::Real, 1, vox, &t);
        assert!(!enabled(&s, &Neighbors::default(), &table()));
        let m = mesh(&s, &Neighbors::default());
        assert!(m.solid.iter().all(|q| q[0] & FLAG_SURF == 0));
        assert_eq!(drawn_top(&m, 4, 4), Some(6.0));
    }

    #[test]
    fn a_plane_next_door_turns_the_walls_on_in_a_section_without_one() {
        let t = table();
        // west: a section with lowered tops at its east edge; east: plain full ground of the same row
        let west = hills(key(), |_, _| (5, 128));
        let vox: Vec<_> = (0..crate::SECTION_VOLUME).map(|i| if (i >> 10) < 6 { v(STONE) } else { pack(0, 1, 0xF0) }).collect();
        let east = Section::from_voxels(SectionKey::new(0, 1, 1, 0, 0), Source::Real, 1, vox, &t);
        let mut n = Neighbors::default();
        n.sides[crate::mesh::FACE_WEST as usize] = Some(&west);
        assert!(enabled(&east, &n, &table()));
        let m = mesh(&east, &n);
        let w: Vec<_> = m.solid.iter().filter(|q| {
            let u = unpack_quad(**q);
            u.5 == FACE_WEST && u.0 == 0 && u.1 == 5
        }).collect();
        assert_eq!(w.len(), 1, "one merged wall along the border");
        assert_eq!(quad_surf(w[0]), Some((0, 8)));
        let u = unpack_quad(*w[0]);
        assert_eq!((u.3, u.4), (32, 1), "32 columns, the one voxel row");
        // and the other way round: the lowered section meets a taller neighbour on its east: nothing of its own to add
        let mut n2 = Neighbors::default();
        n2.sides[crate::mesh::FACE_EAST as usize] = Some(&east);
        let m2 = mesh(&west, &n2);
        assert!(m2.solid.iter().all(|q| {
            let u = unpack_quad(*q);
            q[0] & crate::mesh::FLAG_CUT != 0 || is_skirt(q) || !(u.5 == crate::mesh::FACE_EAST && u.0 == 31 && u.1 == 5 && quad_surf(q) != Some((8, 0)))
        }));
    }

    #[test]
    fn a_skirt_over_a_lowered_top_stops_at_the_ground() {
        let west = hills(key(), |_, _| (5, 128));
        let east = hills(SectionKey::new(0, 1, 1, 0, 0), |_, _| (5, 255));
        let mut n = Neighbors::default();
        n.sides[crate::mesh::FACE_EAST as usize] = Some(&east);
        let m = mesh(&west, &n);
        let skirts: Vec<_> = m.solid.iter().filter(|q| is_skirt(q)).collect();
        assert!(!skirts.is_empty());
        // (the east side: the owner voxels at x = 31 are lowered tops (fill 8/16): a skirt reaches 4/8 of the voxel)
        assert!(skirts.iter().any(|q| unpack_quad(**q).1 == 5 && (q[1] >> 24) as u8 == skirt_byte(8)), "{skirts:?}");
        // and a surface quad with a byte above 0xF8 is not taken for a skirt
        assert!(!is_skirt(&[FLAG_SURF | (FACE_UP as u32) << 25, (surf_byte(15, 15) as u32) << 24]));
    }

    #[test]
    fn an_empty_or_absent_neighbourhood_does_not_panic() {
        let s = hills(key(), |_, _| (31, 100));
        let m = mesh(&s, &Neighbors::default());
        assert!(m.quads() > 0);
        let empty = Section::empty(SectionKey::new(0, 1, 0, 1, 0), Source::Real, 0);
        let mut n = Neighbors::default();
        n.sides[crate::mesh::FACE_UP as usize] = Some(&empty);
        assert!(mesh(&s, &n).quads() > 0);
        assert!(mesh(&empty, &Neighbors::default()).is_empty());
    }

    /// V2-4 metric: the step at a level border in blocks, `mean |top(level L) - top(level L + 1)|` over every column, where `top` is the height the mesher draws the top
    /// face at (the voxel's top before V2-4, `y + fill` now). Hills of 128 x 128 blocks through three levels (level 0 -> 1 -> 2 by the mip). Prints the numbers
    /// (`--nocapture`); the new rule must at least halve the old step at both borders.
    #[test]
    fn the_level_border_step_halves_with_the_fill_plane() {
        use crate::mip::downsample;
        use std::collections::HashMap;
        let t = table();
        let ground = |x: i64, z: i64| -> i64 {
            let (xf, zf) = (x as f64, z as f64);
            (30.0 + 10.0 * (xf / 17.0).sin() * (zf / 23.0).cos() + 5.0 * (xf / 5.0 + zf / 7.0).sin() + 4.0 * (xf / 9.0).cos()).round() as i64
        };
        let mut l0: HashMap<SectionKey, Section> = HashMap::new();
        for sx in 0..4 {
            for sz in 0..4 {
                for sy in 0..2 {
                    let mut vox = vec![pack(0, 1, 0xF0); crate::SECTION_VOLUME];
                    for z in 0..32usize {
                        for x in 0..32usize {
                            let h = ground(sx as i64 * 32 + x as i64, sz as i64 * 32 + z as i64);
                            for y in 0..32usize {
                                if (sy as i64 * 32 + y as i64) < h {
                                    vox[index(x, y, z)] = v(STONE);
                                }
                            }
                        }
                    }
                    let k = SectionKey::new(0, 0, sx, sy, sz);
                    l0.insert(k, Section::from_voxels(k, Source::Real, 1, vox, &t));
                }
            }
        }
        let mut l1: HashMap<SectionKey, Section> = HashMap::new();
        for px in 0..2 {
            for pz in 0..2 {
                let k = SectionKey::new(0, 1, px, 0, pz);
                let kids: [Option<&Section>; 8] = std::array::from_fn(|i| l0.get(&k.child(i)));
                l1.insert(k, downsample(k, &kids, &t));
            }
        }
        let k2 = SectionKey::new(0, 2, 0, 0, 0);
        let kids: [Option<&Section>; 8] = std::array::from_fn(|i| l1.get(&k2.child(i)));
        let l2 = downsample(k2, &kids, &t);
        // the drawn top of voxel column (x, z) of a section stack (one row), in blocks, with the voxel size `size`; `fill` false = the voxel's top
        let top = |sec: &Section, x: usize, z: usize, size: f64, fill: bool| -> f64 {
            for y in (0..32usize).rev() {
                if t.is_opaque(sec.get(x, y, z)) {
                    let f = if fill { quant16(sec.fill_at(index(x, y, z), &t)) as f64 / 16.0 } else { 1.0 };
                    // (a lowered top only when nothing opaque is above, which the scan from above guarantees)
                    return (y as f64 + f) * size;
                }
            }
            0.0
        };
        let mut report = String::new();
        let mut ratios = vec![];
        for fill in [false, true] {
            // level 1 -> 2: every level-1 column under its level-2 column
            let (mut s12, mut n12) = (0.0, 0.0);
            for c in l1.values() {
                let (px, pz) = (c.key.x() as usize, c.key.z() as usize);
                for z in 0..32usize {
                    for x in 0..32usize {
                        let (gx, gz) = (px * 32 + x, pz * 32 + z);
                        let a = top(c, x, z, 2.0, fill);
                        let b = top(&l2, gx / 2, gz / 2, 4.0, fill);
                        s12 += (a - b).abs();
                        n12 += 1.0;
                    }
                }
            }
            // level 0 -> 1
            let (mut s01, mut n01) = (0.0, 0.0);
            for (k, c) in l0.iter().filter(|(k, _)| k.y() == 0) {
                for z in 0..32usize {
                    for x in 0..32usize {
                        let (gx, gz) = (k.x() as usize * 32 + x, k.z() as usize * 32 + z);
                        let p = &l1[&SectionKey::new(0, 1, (gx / 64) as i32, 0, (gz / 64) as i32)];
                        // (the level-0 stack of two rows: the top is in row 1 where the ground reaches it)
                        let a = if let Some(up) = l0.get(&SectionKey::new(0, 0, k.x(), 1, k.z())).filter(|u| t.is_opaque(u.get(x, 0, z))) { 32.0 + top(up, x, z, 1.0, false) } else { top(c, x, z, 1.0, false) };
                        let b = top(p, (gx % 64) / 2, (gz % 64) / 2, 2.0, fill);
                        s01 += (a - b).abs();
                        n01 += 1.0;
                    }
                }
            }
            report += &format!("fill {fill}: step L0|L1 {:.3} blocks, L1|L2 {:.3} blocks\n", s01 / n01, s12 / n12);
            ratios.push((s01 / n01, s12 / n12));
        }
        println!("{report}");
        assert!(ratios[1].0 < ratios[0].0 * 0.5, "L0|L1: {report}");
        assert!(ratios[1].1 < ratios[0].1 * 0.5, "L1|L2: {report}");
    }

    /// LOD-PT0718-A (L-d): a level-0 section of ground with snow layers on it (and on leaves): the snow is its real thickness, not a cube.
    fn snow_ground(snow_meta: impl Fn(usize, usize) -> u16, over_leaves: bool) -> Section {
        let t = {
            let mut t = table();
            t.set(78, crate::voxel::Class::Opaque, false);
            t
        };
        let mut vox = vec![pack(0, 1, 0xF0); crate::SECTION_VOLUME];
        for z in 0..32 {
            for x in 0..32 {
                vox[index(x, 0, z)] = v(STONE);
                vox[index(x, 1, z)] = if over_leaves { v(crate::testutil::LEAVES) } else { v(STONE) };
                vox[index(x, 2, z)] = pack(78 << 4 | snow_meta(x, z), 1, 0xF0);
            }
        }
        Section::from_voxels(SectionKey::new(0, 0, 0, 0, 0), Source::Real, 1, vox, &t)
    }

    fn snow_mesh(s: &Section, n: &Neighbors<'_>) -> SectionMesh {
        let mut t = table();
        t.set(78, crate::voxel::Class::Opaque, false);
        mesh_section_cut(s, n, &t, &|_, _| false)
    }

    #[test]
    fn a_snow_layer_at_level_0_is_drawn_at_its_height_on_ground_and_on_leaves() {
        for over_leaves in [false, true] {
            // meta 0: one eighth (2 sixteenths); meta 3: four eighths; meta 7: a full block
            let s = snow_ground(|x, _| [0, 3, 7, 7][x / 8], over_leaves);
            let t = {
                let mut t = table();
                t.set(78, crate::voxel::Class::Opaque, false);
                t
            };
            assert_eq!(s.fill_at(index(0, 2, 0), &t), 32);
            assert_eq!(s.fill_at(index(9, 2, 0), &t), 128);
            assert_eq!(s.fill_at(index(20, 2, 0), &t), 255);
            assert_eq!(s.fill_at(index(0, 0, 0), &t), 255, "stone is full");
            assert!(enabled(&s, &Neighbors::default(), &table()));
            let m = snow_mesh(&s, &Neighbors::default());
            // (the highest top face over a column: under the leaves the stone's top is drawn too, through the see-through leaves)
            let top = |x: u32, z: u32| {
                m.solid
                    .iter()
                    .filter_map(|q| {
                        let (qx, qy, qz, w, h, face, ..) = unpack_quad(*q);
                        (face == FACE_UP && (qx..qx + w).contains(&x) && (qz..qz + h).contains(&z)).then(|| qy as f32 + 1.0 - quad_surf(q).map_or(0, |d| d.0) as f32 / 16.0)
                    })
                    .fold(f32::MIN, f32::max)
            };
            assert_eq!(top(3, 4), 2.0 + 2.0 / 16.0, "over_leaves {over_leaves}: one eighth");
            assert_eq!(top(12, 4), 2.0 + 8.0 / 16.0);
            assert_eq!(top(20, 4), 3.0, "a full layer is a block");
        }
    }

    /// LOD-SHAPES: a table with slab (44) and stair (67) ids.
    fn shape_table() -> ClassTable {
        let mut t = table();
        t.set(44, crate::voxel::Class::Opaque, false);
        t.set_shape(44, crate::voxel::Shape::Slab);
        t.set(67, crate::voxel::Class::Opaque, false);
        t.set_shape(67, crate::voxel::Shape::Stair);
        t
    }

    /// Level-0 stone floor (row 0) with a row-1 block per column: columns x 0..8 a lower slab, 8..16 an upper slab, 16..24 an upright stair, 24..32 an upside-down stair;
    /// z 0..16 as it is, z 16..32 a full stone block (the reference).
    fn shaped_ground() -> Section {
        let t = shape_table();
        let mut vox = vec![pack(0, 1, 0xF0); crate::SECTION_VOLUME];
        for z in 0..32 {
            for x in 0..32 {
                vox[index(x, 0, z)] = v(STONE);
                vox[index(x, 1, z)] = if z >= 16 {
                    v(STONE)
                } else {
                    match x / 8 {
                        0 => pack(44 << 4, 1, 0xF0),
                        1 => pack(44 << 4 | 8, 1, 0xF0),
                        2 => pack(67 << 4 | 1, 1, 0xF0),
                        _ => pack(67 << 4 | 5, 1, 0xF0),
                    }
                };
            }
        }
        Section::from_voxels(SectionKey::new(0, 0, 0, 0, 0), Source::Real, 1, vox, &t)
    }

    /// The top of the highest up face over column `(x, z)` in blocks of the section.
    fn top_over(m: &SectionMesh, x: u32, z: u32) -> f32 {
        m.solid
            .iter()
            .filter_map(|q| {
                let (qx, qy, qz, w, h, face, ..) = unpack_quad(*q);
                (face == FACE_UP && (qx..qx + w).contains(&x) && (qz..qz + h).contains(&z)).then(|| qy as f32 + 1.0 - quad_surf(q).map_or(0, |d| d.0) as f32 / 16.0)
            })
            .fold(f32::MIN, f32::max)
    }

    #[test]
    fn a_lower_slab_is_half_a_block_high_a_stair_three_quarters_and_the_flipped_ones_full() {
        let t = shape_table();
        let s = shaped_ground();
        assert_eq!(s.fill_at(index(2, 1, 2), &t), crate::voxel::SLAB_FILL);
        assert_eq!(s.fill_at(index(10, 1, 2), &t), 255);
        assert_eq!(s.fill_at(index(18, 1, 2), &t), crate::voxel::STAIR_FILL);
        assert_eq!(s.fill_at(index(26, 1, 2), &t), 255);
        assert!(enabled(&s, &Neighbors::default(), &t));
        let m = mesh_section_cut(&s, &Neighbors::default(), &t, &|_, _| false);
        assert_eq!(top_over(&m, 2, 2), 1.0 + 8.0 / 16.0, "lower slab");
        assert_eq!(top_over(&m, 10, 2), 2.0, "upper slab");
        assert_eq!(top_over(&m, 18, 2), 1.0 + 12.0 / 16.0, "stair");
        assert_eq!(top_over(&m, 26, 2), 2.0, "upside-down stair");
        assert_eq!(top_over(&m, 2, 20), 2.0, "stone");
        // the full stone beside a lowered slab shows its wall above the slab (the step wall): a side face facing -Z of the stone at z 16, from the slab's top up
        let wall = m.solid.iter().any(|q| {
            let (qx, qy, qz, w, _, face, ..) = unpack_quad(*q);
            face == FACE_NORTH && qz == 16 && qy == 1 && (qx..qx + w).contains(&2) && quad_surf(q).is_some_and(|(drop, lift)| drop == 0 && lift == 8)
        });
        assert!(wall, "the stone block above the lowered slab keeps its wall");
    }

    #[test]
    fn a_section_of_plain_blocks_has_no_shapes_and_a_shaped_neighbour_turns_them_on() {
        let t = shape_table();
        let mut vox = vec![pack(0, 1, 0xF0); crate::SECTION_VOLUME];
        for z in 0..32 {
            for x in 0..32 {
                vox[index(x, 0, z)] = v(STONE);
            }
        }
        let plain = Section::from_voxels(SectionKey::new(0, 0, 0, 0, 0), Source::Real, 1, vox, &t);
        assert!(!enabled(&plain, &Neighbors::default(), &t));
        let shaped = shaped_ground();
        let mut n = Neighbors::default();
        n.sides[crate::mesh::FACE_WEST as usize] = Some(&shaped);
        assert!(enabled(&plain, &n, &t), "a slab next door");
        // a table without the shape bits (a hand-made one) leaves the old mesh
        assert!(!enabled(&shaped, &Neighbors::default(), &table()));
    }

    #[test]
    fn a_section_without_snow_is_the_old_mesh_and_a_neighbours_snow_turns_the_step_walls_on() {
        let t = table();
        let mut vox = vec![pack(0, 1, 0xF0); crate::SECTION_VOLUME];
        for z in 0..32 {
            for x in 0..32 {
                vox[index(x, 0, z)] = v(STONE);
            }
        }
        let plain = Section::from_voxels(SectionKey::new(0, 0, 0, 0, 0), Source::Real, 1, vox, &t);
        assert!(!enabled(&plain, &Neighbors::default(), &table()));
        let snowy = snow_ground(|_, _| 0, false);
        let mut n = Neighbors::default();
        n.sides[crate::mesh::FACE_EAST as usize] = Some(&snowy);
        assert!(enabled(&plain, &n, &table()), "a snow layer next door");
        // (a section of a coarser level never counts its neighbour's level-0 snow)
        assert!(!enabled(&Section::empty(SectionKey::new(0, 1, 0, 0, 0), Source::Real, 1), &n, &table()));
    }
}
