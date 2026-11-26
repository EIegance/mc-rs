//! LOD F2 (`docs/extensions/lod/PT22-PLAN.md` section 2, slice 7; **not vanilla**, an extension): the surface sampler's column planes. A far node (level >= 3,
//! [`COLUMN_MIN_LEVEL`]) gets, beside its voxels, the column plane F1 defined ([`mc_lod::colplane`]): per 32 x 32 column up to four segments with exact block heights,
//! written straight from the surface sample, not derived from the voxels (whose heights are multiples of the voxel size).
//!
//! A column of the surface sample is, from the bottom: the **ground** (stone up to `g`, the highest stone block of the generator's terrain stage, whose top block is
//! the biome's surface block, or the snow layer of a cold biome), the **water** over it up to the sea surface `s` (a cold biome's top block is ice, a segment of its
//! own), and on dry plantable land the **canopy**: a leaves segment from the ground up to the leaf top of the forest statistics ([`super::forest`]; at level 3 the
//! rasterized trees' top, the same leaves the voxels hold), its state carrying the fill quartile and the leaf type as the mips' leaf voxels do. No caves, ores or
//! trunks: the surface only. The segments go through [`colplane::normalize`], so a plane made here obeys the rules the mips' planes obey.
//!
//! The ground height at a column is what the generator's terrain stage gives there (`corner_tops`, the number the real chunk shows when it replaces the seed land:
//! `heights_equal_the_generator`), sampled at the column's middle block (the density grid's cell of 4 blocks that holds it).

use super::*;
use mc_lod::colplane::{self, ColumnPlane, Segment};

/// A run of one block state over `bottom..top` blocks (absolute heights), with the sky light above it.
#[derive(Clone, Copy)]
struct Run {
    bottom: i32,
    top: i32,
    state: u16,
    sky: u8,
}

/// The leaf cover of a voxel column: the underside of its lowest and the surface of its highest leaf block (absolute blocks) and the leaves' state (type, fill quartile).
#[derive(Clone, Copy)]
pub(super) struct Leaf {
    pub bottom: i32,
    pub top: i32,
    pub state: u16,
}

/// The leaf cover of every voxel column of a node (`vz * 32 + vx`) from its canopy; `None` where the column holds no leaves.
pub(super) fn leaves_of(canopy: Option<&forest::Canopy>, level: u8) -> Vec<Option<Leaf>> {
    let mut out = vec![None; 32 * 32];
    let Some(can) = canopy else { return out };
    let size = 1i64 << level;
    for (i, slot) in out.iter_mut().enumerate() {
        let top = can.tops[i];
        if top <= 0 {
            continue;
        }
        let (vx, vz) = (i % 32, i / 32);
        // (the voxel that holds the top leaf block: its fill and type)
        let Some((blocks, leaf)) = can.get(vx, (top as i64 - 1).div_euclid(size), vz) else { continue };
        let fill = (blocks / (size * size * size) as f32).min(1.0);
        *slot = Some(Leaf { bottom: can.bottoms[i], top, state: (forest::LEAVES as u16) << 4 | (leaf_fill_code(fill) as u16) << 2 | (leaf & 3) as u16 });
    }
    out
}

/// The runs of one surface column, highest first (leaves, ice, water, ground).
fn runs_of(c: &FarCol, leaf: Option<Leaf>) -> ([Run; 4], usize) {
    let mut out = [Run { bottom: 0, top: 0, state: 0, sky: 15 }; 4];
    let mut n = 0;
    let (g, s) = (c.g, c.s);
    // (the canopy stands over the ground or, where a tree leans over the shore, over the water: never inside them)
    if let Some(l) = leaf {
        let bottom = l.bottom.max(s + 1);
        if l.top > bottom {
            out[n] = Run { bottom, top: l.top, state: l.state, sky: 15 };
            n += 1;
        }
    }
    if s > g {
        // (the water over the floor: `FarCol::voxel`'s sky falloff: a floor under d blocks of water gets 3 less light a block)
        if c.cold {
            out[n] = Run { bottom: s, top: s + 1, state: (ICE as u16) << 4, sky: 15 };
            n += 1;
            out[n] = Run { bottom: g + 1, top: s, state: (WATER_STILL as u16) << 4, sky: 15 };
        } else {
            out[n] = Run { bottom: g + 1, top: s + 1, state: (WATER_STILL as u16) << 4, sky: 15 };
        }
        n += 1;
    }
    let sky = if s > g { (15 - 3 * (s - g - 1)).max(0) as u8 } else { 15 };
    out[n] = Run { bottom: 0, top: g + 1, state: voxel::state(c.voxel(g as i64, 1)), sky };
    n += 1;
    (out, n)
}

/// The plane of the section of row `sy` (blocks `sy * 32 << level` up) of a node whose surface columns are `cols`, with the leaf cover `leaves`. A run is cut to the
/// row (a cut top has the open sky above it, as the voxels' top edge: sky 15), heights are blocks above the row's bottom edge.
pub(super) fn row_plane(level: u8, sy: i32, cols: &[FarCol], leaves: &[Option<Leaf>]) -> ColumnPlane {
    let table = class_table();
    let span = 32i64 << level;
    let (lo, hi) = (sy as i64 * span, (sy as i64 + 1) * span);
    let mut plane = ColumnPlane::empty();
    let mut segs: Vec<Segment> = Vec::with_capacity(4);
    for (i, c) in cols.iter().enumerate() {
        // (a column that stays below the row: nothing of it here)
        if (c.s as i64 + 1).max(leaves[i].map_or(0, |l| l.top as i64)) <= lo {
            continue;
        }
        segs.clear();
        let (runs, n) = runs_of(c, leaves[i]);
        for r in &runs[..n] {
            let (b, t) = ((r.bottom as i64).max(lo), (r.top as i64).min(hi));
            if t > b {
                segs.push(Segment { top: (t - lo) as u16, bottom: (b - lo) as u16, state: r.state, sky: if r.top as i64 > hi { 15 } else { r.sky } });
            }
        }
        if !segs.is_empty() {
            let col = colplane::normalize(&segs, level, table);
            plane.set_column(i % 32, i / 32, &col);
        }
    }
    plane
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cols(c: FarCol) -> Vec<FarCol> {
        vec![c; 1024]
    }

    fn none() -> Vec<Option<Leaf>> {
        vec![None; 1024]
    }

    const GRASS: u8 = 2;
    const DIRT: u8 = 3;

    #[test]
    fn dry_land_is_one_ground_segment_with_the_surface_block_on_top() {
        let p = row_plane(4, 0, &cols(FarCol::new(70, 70, 63, 1, GRASS, DIRT, false)), &none());
        let c = p.column(3, 4);
        assert_eq!(c.len(), 1);
        assert_eq!((c[0].bottom, c[0].top, c[0].state, c[0].sky), (0, 71, (GRASS as u16) << 4, 15));
        // (a row above the ground: nothing)
        assert!(row_plane(4, 1, &cols(FarCol::new(70, 70, 63, 1, GRASS, DIRT, false)), &none()).is_empty());
    }

    #[test]
    fn a_sea_is_water_over_a_sand_or_filler_floor_with_the_light_falling_off() {
        let shallow = row_plane(3, 0, &cols(FarCol::new(60, 62, 63, 0, GRASS, DIRT, false)), &none());
        let c = shallow.column(0, 0);
        assert_eq!(c.len(), 2);
        assert_eq!((c[0].bottom, c[0].top, c[0].state >> 4), (61, 63, WATER_STILL as u16));
        // (the floor: sand near the shore, 2 blocks of water over it: light 15 - 3)
        assert_eq!((c[1].bottom, c[1].top, c[1].state >> 4, c[1].sky), (0, 61, 12, 12));
        let deep = row_plane(3, 0, &cols(FarCol::new(30, 62, 63, 0, GRASS, DIRT, false)), &none());
        assert_eq!(deep.column(9, 9)[1].state >> 4, DIRT as u16);
        assert_eq!(deep.column(9, 9)[1].sky, 0);
    }

    #[test]
    fn a_cold_sea_has_its_ice_as_a_segment_of_its_own_and_cold_land_its_snow() {
        let sea = row_plane(4, 0, &cols(FarCol::new(40, 62, 63, 0, GRASS, DIRT, true)), &none());
        let c = sea.column(1, 1);
        assert_eq!(c.len(), 3);
        assert_eq!((c[0].bottom, c[0].top, c[0].state >> 4), (62, 63, ICE as u16));
        assert_eq!((c[1].bottom, c[1].top, c[1].state >> 4), (41, 62, WATER_STILL as u16));
        assert_eq!((c[2].bottom, c[2].top), (0, 41));
        let land = row_plane(4, 0, &cols(FarCol::new(80, 80, 63, 12, GRASS, DIRT, true)), &none());
        assert_eq!(land.column(0, 0)[0].state >> 4, SNOW_LAYER as u16);
    }

    #[test]
    fn a_canopy_stands_over_the_ground_or_the_water_as_leaves() {
        let leaf = Some(Leaf { bottom: 71, top: 92, state: (forest::LEAVES as u16) << 4 | 2 << 2 | 1 });
        let mut leaves = none();
        leaves[5] = leaf;
        let mut c = cols(FarCol::new(70, 70, 63, 4, GRASS, DIRT, false));
        let p = row_plane(4, 0, &c, &leaves);
        let col = p.column(5, 0);
        assert_eq!(col.len(), 2);
        assert_eq!((col[0].bottom, col[0].top, col[0].state), (71, 92, leaf.unwrap().state));
        assert_eq!((col[1].bottom, col[1].top), (0, 71));
        assert_eq!(p.column(6, 0).len(), 1);
        // (a canopy that leans over a sea stands over the water, not in it: from the surface up)
        c[5] = FarCol::new(50, 62, 63, 0, GRASS, DIRT, false);
        let p = row_plane(4, 0, &c, &leaves);
        let col = p.column(5, 0);
        assert_eq!(col.len(), 3);
        assert_eq!((col[0].bottom, col[0].top), (71, 92));
        // (one that hangs inside the ground is gone)
        let mut inside = none();
        inside[5] = Some(Leaf { bottom: 60, top: 64, state: leaf.unwrap().state });
        assert_eq!(row_plane(4, 0, &cols(FarCol::new(70, 70, 63, 4, GRASS, DIRT, false)), &inside).column(5, 0).len(), 1);
    }

    fn kind_of(state: u16) -> Option<colplane::Kind> {
        colplane::kind_of(state, class_table())
    }

    #[test]
    fn a_tall_column_is_cut_to_each_row_and_a_cut_top_has_open_sky_above() {
        // (level 3: a row is 256 blocks; the ground reaches 300)
        let c = cols(FarCol::new(300, 300, 63, 3, GRASS, DIRT, false));
        let low = row_plane(3, 0, &c, &none());
        let s = low.column(0, 0);
        assert_eq!((s[0].bottom, s[0].top, s[0].sky), (0, 256, 15));
        let high = row_plane(3, 1, &c, &none());
        let s = high.column(0, 0);
        assert_eq!((s[0].bottom, s[0].top, s[0].state >> 4), (0, 301 - 256, GRASS as u16));
        // (a canopy over a ground that crosses the row edge: it is in the row where it stands)
        let mut leaves = none();
        leaves[0] = Some(Leaf { bottom: 301, top: 320, state: (forest::LEAVES as u16) << 4 });
        let low = row_plane(3, 0, &c, &leaves);
        assert_eq!(low.column(0, 0).len(), 1, "the ground fills the row, the canopy starts above it");
        let high = row_plane(3, 1, &c, &leaves);
        assert_eq!(high.column(0, 0).len(), 2);
        assert_eq!((high.column(0, 0)[0].bottom, high.column(0, 0)[0].top), (301 - 256, 320 - 256));
    }
}
