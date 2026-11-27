//! LOD F1 (`docs/extensions/lod/PT22-PLAN.md` section 2, slice 6): the **column plane**, the data of Distant-Horizons-style far terrain. A section of level >= 3
//! ([`COLUMN_MIN_LEVEL`]) holds, besides its voxels, per 32 x 32 column up to [`MAX_SEGMENTS`] vertical **segments** `{top, bottom, state, sky}` whose heights are
//! exact blocks, not multiples of the level's voxel size: the far mountain keeps its silhouette instead of 8-32 block steps. Data only: the seed sampler (F2) writes
//! planes directly ([`ColumnPlane::set_column`], [`normalize`]), the mesher and the shader (F3) read them ([`plane_of`], [`ColumnPlane::column`]).
//!
//! - Heights are blocks above the section's bottom edge (`key.origin()[1]`): `0..=32 << level`. `top` is the surface of the segment's top block, `bottom` the underside
//!   of its lowest block; `top > bottom`. A column's segments are listed from the highest down and do not overlap.
//! - A segment is a run of one **kind** (see [`Kind`]): ground (opaque), water, leaves, other translucent (glass, ice). `state` is the top block's state (block id << 4 |
//!   meta; a leaves segment carries the fill quartile of the mip in its meta bits 2..3: the canopy's darker colour), `sky` the sky light (0..=15) above the top.
//! - **Merge rule** ([`normalize`]): segments of one kind whose gap is below the column width (`1 << level` blocks) merge (the highest top wins: its state and
//!   sky are kept); a canopy or water never merges into the ground under it (they stay segments of their own); where kinds overlap the higher one keeps the
//!   overlap; past 4 segments the pair with the smallest gap merges.
//! - **Mip** ([`mip`]): a parent column (2 x 2 child columns over both vertical children) is the [`normalize`]d union of the child segments (offset by the child's
//!   half). Level 3 reads the level-2 children's voxels and fill planes (exact: [`derive`]), above that the children's own planes.
//! - A section without a stored plane has the one [`derive`]d from its voxels (a mip stores its plane only when it differs: [`crate::Section::with_columns`]).

use std::borrow::Cow;

use crate::key::SectionKey;
use crate::mesh::water_fill;
use crate::section::Section;
use crate::voxel::{self, Class, ClassTable};

/// The lowest level that has a column plane (levels 0-2 stay voxels: caves, overhangs, trees).
pub const COLUMN_MIN_LEVEL: u8 = 3;
/// Segments a column holds at most.
pub const MAX_SEGMENTS: usize = 4;
/// Columns in a plane (32 x 32), index `z * 32 + x`.
pub const COLUMNS: usize = 32 * 32;
/// Bytes of one segment in the codec.
pub const SEGMENT_BYTES: usize = 7;
/// The most bytes an encoded plane takes.
pub const MAX_ENCODED: usize = COLUMNS + COLUMNS * MAX_SEGMENTS * SEGMENT_BYTES;

/// One vertical run of a column (heights in blocks above the section's bottom edge).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Segment {
    pub top: u16,
    pub bottom: u16,
    pub state: u16,
    pub sky: u8,
}

/// What a segment is made of: segments of different kinds never merge ([`normalize`]).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Kind {
    Solid = 0,
    Water = 1,
    Leaves = 2,
    /// Other translucent blocks (glass, ice).
    Glass = 3,
}

/// The kind of a block state; `None` for air and plants (not part of a column).
pub fn kind_of(state: u16, table: &ClassTable) -> Option<Kind> {
    let v = voxel::pack(state, 0, 0);
    match table.class(v) {
        Class::Air | Class::Plant => None,
        Class::Opaque => Some(Kind::Solid),
        Class::Translucent if table.is_water(v) => Some(Kind::Water),
        Class::Translucent if table.is_leaves(v) => Some(Kind::Leaves),
        Class::Translucent => Some(Kind::Glass),
    }
}

/// The segments of every column of a section: counts and fixed slots of [`MAX_SEGMENTS`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ColumnPlane {
    counts: Box<[u8]>,
    segs: Box<[Segment]>,
}

impl Default for ColumnPlane {
    fn default() -> Self {
        Self::empty()
    }
}

impl ColumnPlane {
    /// A plane with no segment in any column.
    pub fn empty() -> ColumnPlane {
        ColumnPlane { counts: vec![0; COLUMNS].into_boxed_slice(), segs: vec![Segment::default(); COLUMNS * MAX_SEGMENTS].into_boxed_slice() }
    }

    /// The segments of column (`x`, `z`), 0..32 each, the highest first.
    #[inline]
    pub fn column(&self, x: usize, z: usize) -> &[Segment] {
        self.column_at(z * 32 + x)
    }

    /// [`Self::column`] by index (`z * 32 + x`).
    #[inline]
    pub fn column_at(&self, i: usize) -> &[Segment] {
        &self.segs[i * MAX_SEGMENTS..i * MAX_SEGMENTS + self.counts[i] as usize]
    }

    /// The highest `top` of any segment (0 for an empty plane).
    pub fn max_top(&self) -> u16 {
        (0..COLUMNS).flat_map(|i| self.column_at(i)).map(|s| s.top).max().unwrap_or(0)
    }

    /// Replaces the segments of column (`x`, `z`) (at most [`MAX_SEGMENTS`], highest first, `top > bottom`; use [`normalize`] to get there from any list).
    pub fn set_column(&mut self, x: usize, z: usize, segs: &[Segment]) {
        assert!(segs.len() <= MAX_SEGMENTS, "a column holds at most {MAX_SEGMENTS} segments");
        debug_assert!(segs.iter().all(|s| s.top > s.bottom) && segs.windows(2).all(|w| w[0].bottom >= w[1].top), "{segs:?}");
        let i = z * 32 + x;
        self.counts[i] = segs.len() as u8;
        let slot = &mut self.segs[i * MAX_SEGMENTS..(i + 1) * MAX_SEGMENTS];
        slot.fill(Segment::default());
        slot[..segs.len()].copy_from_slice(segs);
    }

    /// The top height of column (`x`, `z`) (its highest segment), `None` for an empty column.
    pub fn top_height(&self, x: usize, z: usize) -> Option<u16> {
        self.column(x, z).first().map(|s| s.top)
    }

    /// True when no column has a segment.
    pub fn is_empty(&self) -> bool {
        self.counts.iter().all(|&c| c == 0)
    }

    /// Segments over all columns.
    pub fn segment_count(&self) -> usize {
        self.counts.iter().map(|&c| c as usize).sum()
    }

    /// A stable hash of the content (FNV-1a), mixed into the section's version.
    pub fn content_hash(&self) -> u32 {
        let mut h: u64 = 0xCBF2_9CE4_8422_2325;
        let mut eat = |w: u64| h = (h ^ w).wrapping_mul(0x0000_0100_0000_01B3);
        for i in 0..COLUMNS {
            eat(self.counts[i] as u64);
            for s in self.column_at(i) {
                eat(s.top as u64 | (s.bottom as u64) << 16 | (s.state as u64) << 32 | (s.sky as u64) << 48);
            }
        }
        (h ^ (h >> 32)) as u32
    }

    /// The codec bytes: the 1024 counts, then every column's segments (`top`, `bottom`, `state` u16 LE, `sky`) in column order.
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.counts);
        for i in 0..COLUMNS {
            for s in self.column_at(i) {
                out.extend_from_slice(&s.top.to_le_bytes());
                out.extend_from_slice(&s.bottom.to_le_bytes());
                out.extend_from_slice(&s.state.to_le_bytes());
                out.push(s.sky);
            }
        }
    }

    /// Reads [`Self::encode_into`]'s bytes back; `None` when they are not exactly a valid plane (a count above 4, a segment without height, a wrong length).
    pub fn decode(b: &[u8]) -> Option<ColumnPlane> {
        if b.len() < COLUMNS {
            return None;
        }
        let (counts, mut rest) = b.split_at(COLUMNS);
        if counts.iter().any(|&c| c as usize > MAX_SEGMENTS) || rest.len() != counts.iter().map(|&c| c as usize).sum::<usize>() * SEGMENT_BYTES {
            return None;
        }
        let mut p = ColumnPlane::empty();
        p.counts.copy_from_slice(counts);
        for (i, &c) in counts.iter().enumerate() {
            for k in 0..c as usize {
                let u = |j: usize| u16::from_le_bytes([rest[j], rest[j + 1]]);
                let s = Segment { top: u(0), bottom: u(2), state: u(4), sky: rest[6] };
                if s.top <= s.bottom {
                    return None;
                }
                p.segs[i * MAX_SEGMENTS + k] = s;
                rest = &rest[SEGMENT_BYTES..];
            }
        }
        Some(p)
    }
}

/// A segment with its kind, while a column is being built.
pub(crate) type Work = (Segment, Kind);

/// The canonical column from any list of segments (the four child columns of a mip, a surface sampler's runs): see the module doc for the rules. `level` gives the
/// column width (`1 << level` blocks). Segments with `top <= bottom` and of kinds the table does not know are dropped. The result is highest first.
pub fn normalize(segs: &[Segment], level: u8, table: &ClassTable) -> Vec<Segment> {
    let work: Vec<Work> = segs.iter().filter_map(|s| kind_of(s.state, table).map(|k| (*s, k))).collect();
    normalize_work(work, 1u32 << level)
}

fn normalize_work(mut work: Vec<Work>, width: u32) -> Vec<Segment> {
    work.retain(|(s, _)| s.top > s.bottom);
    // 1. per kind, highest top first (the winner of a merge keeps its state and sky; ties by state, then sky, so the result does not depend on the input order)
    work.sort_by(|(a, ka), (b, kb)| (ka, b.top, b.bottom, b.state, b.sky).cmp(&(kb, a.top, a.bottom, a.state, a.sky)));
    let mut merged: Vec<Work> = Vec::with_capacity(work.len());
    for (s, k) in work {
        if let Some((acc, ak)) = merged.last_mut() {
            if *ak == k && (acc.bottom as i64 - s.top as i64) < width as i64 {
                acc.bottom = acc.bottom.min(s.bottom);
                continue;
            }
        }
        merged.push((s, k));
    }
    // 2. kinds against each other: the higher segment keeps an overlap
    merged.sort_by_key(|(s, _)| std::cmp::Reverse((s.top, s.bottom, s.state, s.sky)));
    let mut placed: Vec<Work> = Vec::with_capacity(merged.len());
    for (mut s, k) in merged {
        for (p, _) in &placed {
            if s.top > p.bottom && s.bottom < p.top {
                s.top = p.bottom;
            }
        }
        if s.top > s.bottom {
            placed.push((s, k));
        }
    }
    // 3. past the cap the pair with the smallest gap (the lowest on a tie) merges
    while placed.len() > MAX_SEGMENTS {
        let i = (0..placed.len() - 1).min_by_key(|&i| (placed[i].0.bottom.saturating_sub(placed[i + 1].0.top), std::cmp::Reverse(i))).unwrap();
        let lower = placed.remove(i + 1).0;
        placed[i].0.bottom = lower.bottom;
    }
    placed.into_iter().map(|(s, _)| s).collect()
}

/// The height of a voxel's top above its own bottom, in blocks (`h` = the voxel's edge, `1 << level`): the fill plane for ground, the water level, a whole voxel for
/// leaves and glass. Level 0 water has no fill nibble: a whole block.
fn voxel_top(v: voxel::Voxel, fill: u8, level: u8, kind: Kind) -> u32 {
    let h = 1u32 << level;
    match kind {
        Kind::Solid => (fill as u32 * h + 127) / 255,
        Kind::Water if level >= 1 => h * water_fill(voxel::meta(v)) as u32 / 16,
        _ => h,
    }
}

/// A run being built by [`derive`]: kind, top, bottom, state, sky.
type Run = (Kind, u32, u32, u16, u8);

fn flush_run(cur: &mut Option<Run>, runs: &mut Vec<Work>) {
    if let Some((k, top, bottom, state, sky)) = cur.take() {
        if top > bottom {
            runs.push((Segment { top: top as u16, bottom: bottom as u16, state, sky }, k));
        }
    }
}

/// The plane of a section made from its own voxels and fill plane (what a section without a stored plane stands for): per column runs of one kind, with the heights
/// of [`voxel_top`]. Meant for levels >= 1 (the mips read the level-2 children this way).
pub fn derive(s: &Section, table: &ClassTable) -> ColumnPlane {
    let mut plane = ColumnPlane::empty();
    let mut runs: Vec<Work> = Vec::with_capacity(8);
    for z in 0..32usize {
        for x in 0..32usize {
            let col = derive_column(s, table, x, z, &mut runs);
            plane.set_column(x, z, &col);
        }
    }
    plane
}

/// One column of [`derive`] (`runs`: scratch space, reused between calls): what the column mesher reads of a neighbour section's border without deriving the whole plane.
pub(crate) fn derive_column(s: &Section, table: &ClassTable, x: usize, z: usize, runs: &mut Vec<Work>) -> Vec<Segment> {
    let level = s.key.level();
    let h = 1u32 << level;
    runs.clear();
    // (kind, top, bottom, state, sky) of the run being built
    let mut cur: Option<Run> = None;
    for vy in (0..32usize).rev() {
        let i = voxel::index(x, vy, z);
        let v = s.get_index(i);
        let kind = kind_of(voxel::state(v), table);
        match kind {
            Some(k) if cur.is_some_and(|c| c.0 == k) => {
                if let Some(c) = cur.as_mut() {
                    c.2 = vy as u32 * h;
                }
            }
            Some(k) => {
                flush_run(&mut cur, runs);
                let sky = if vy < 31 { voxel::sky_light(s.get_index(voxel::index(x, vy + 1, z))) } else { 15 };
                let bottom = vy as u32 * h;
                cur = Some((k, bottom + voxel_top(v, s.fill_at(i, table), level, k), bottom, voxel::state(v), sky));
            }
            None => flush_run(&mut cur, runs),
        }
    }
    flush_run(&mut cur, runs);
    normalize_work(std::mem::take(runs), h)
}

/// The plane of `s`: the stored one, else the one derived from its voxels.
pub fn plane_of<'a>(s: &'a Section, table: &ClassTable) -> Cow<'a, ColumnPlane> {
    match s.columns() {
        Some(c) => Cow::Borrowed(c),
        None => Cow::Owned(derive(s, table)),
    }
}

/// The plane of the section `parent` (level >= [`COLUMN_MIN_LEVEL`]) over its eight children (index = [`SectionKey::child_index`], `None` = absent): each column is
/// the [`normalize`]d union of the four child columns under it, over both vertical children. A column the children leave empty takes `base`'s (the seed's terrain
/// the children know nothing of yet, `downsample_over`).
pub fn mip(parent: SectionKey, kids: &[Option<&Section>; 8], table: &ClassTable, base: Option<&Section>) -> ColumnPlane {
    let level = parent.level();
    debug_assert!(level >= COLUMN_MIN_LEVEL);
    let width = 1u32 << level;
    let half = 32u32 << (level - 1);
    let planes: [Option<Cow<ColumnPlane>>; 8] = std::array::from_fn(|i| kids[i].map(|k| plane_of(k, table)));
    let base_plane = base.map(|b| plane_of(b, table));
    let mut out = ColumnPlane::empty();
    let mut work: Vec<Work> = Vec::with_capacity(16);
    for z in 0..32usize {
        for x in 0..32usize {
            work.clear();
            let octant = (x >> 4) | (z >> 4) << 1;
            for cy in 0..2usize {
                let Some(p) = &planes[octant | cy << 2] else { continue };
                let off = cy as u32 * half;
                for (dx, dz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    for s in p.column(2 * (x & 15) + dx, 2 * (z & 15) + dz) {
                        if let Some(k) = kind_of(s.state, table) {
                            let up = |h: u16| (h as u32 + off).min(u16::MAX as u32) as u16;
                            work.push((Segment { top: up(s.top), bottom: up(s.bottom), ..*s }, k));
                        }
                    }
                }
            }
            let col = normalize_work(std::mem::take(&mut work), width);
            if col.is_empty() {
                if let Some(b) = &base_plane {
                    out.set_column(x, z, b.column(x, z));
                }
            } else {
                out.set_column(x, z, &col);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mip::{downsample, downsample_over};
    use crate::section::Source;
    use crate::testutil::{table, v, GRASS, ICE, LEAVES, STONE, WATER};
    use crate::voxel::{pack, Voxel};
    use crate::SECTION_VOLUME;

    const AIR: Voxel = pack(0, 1, 0xF0);

    fn seg(top: u16, bottom: u16, id: u16) -> Segment {
        Segment { top, bottom, state: id << 4, sky: 15 }
    }

    /// A section from `f(x, y, z) -> (voxel, fill)`.
    fn make(key: SectionKey, source: Source, f: impl Fn(usize, usize, usize) -> (Voxel, u8)) -> Section {
        let t = table();
        let (mut vox, mut fill) = (Vec::with_capacity(SECTION_VOLUME), Vec::with_capacity(SECTION_VOLUME));
        for y in 0..32 {
            for z in 0..32 {
                for x in 0..32 {
                    let (a, b) = f(x, y, z);
                    vox.push(a);
                    fill.push(b);
                }
            }
        }
        Section::from_voxels_fill(key, source, 1, vox, fill, &t)
    }

    /// The ground height in blocks of level-2 voxel column (x, z) in the slope tests.
    fn slope(x: usize, z: usize) -> usize {
        21 + (x * 3 + z * 5) % 40
    }

    /// A level-2 section whose ground in column (x, z) reaches `slope(x, z)` blocks: whole voxels of stone, the top one filled to the remainder.
    fn slope_kid(key: SectionKey) -> Section {
        make(key, Source::Real, |x, y, z| {
            let h = slope(x, z);
            if y < h / 4 {
                (v(STONE), 255)
            } else if y == h / 4 && !h.is_multiple_of(4) {
                (v(STONE), [0, 64, 128, 191][h % 4])
            } else {
                (AIR, 0)
            }
        })
    }

    #[test]
    fn a_flat_section_derives_one_segment_per_column() {
        let t = table();
        let s = make(SectionKey::new(0, 3, 0, 0, 0), Source::Real, |_, y, _| if y < 10 { (v(STONE), 255) } else { (AIR, 0) });
        let p = derive(&s, &t);
        assert_eq!(p.column(5, 7), &[Segment { top: 80, bottom: 0, state: STONE << 4, sky: 15 }]);
        assert_eq!(p.segment_count(), COLUMNS);
        // a section of air has no segment, and a full one reaches the top
        assert!(derive(&make(SectionKey::new(0, 3, 0, 0, 0), Source::Real, |_, _, _| (AIR, 0)), &t).is_empty());
        let full = make(SectionKey::new(0, 4, 0, 0, 0), Source::Real, |_, _, _| (v(STONE), 255));
        assert_eq!(derive(&full, &t).column(0, 0), &[Segment { top: 512, bottom: 0, state: STONE << 4, sky: 15 }]);
    }

    #[test]
    fn a_frozen_lake_keeps_its_ice_top_over_the_floor() {
        // PT22-WATER: the ice surface is a segment of its own over the water and the floor, at its exact top
        let t = table();
        let s = make(SectionKey::new(0, 3, 0, 0, 0), Source::Real, |_, y, _| match y {
            0..=2 => (v(STONE), 255),
            3 => (v(WATER), 255),
            4 => (v(ICE), 255),
            _ => (AIR, 0),
        });
        let col = derive(&s, &t).column(3, 3).to_vec();
        assert_eq!(col.first().map(|c| (c.top, c.state >> 4)), Some((40, ICE)), "{col:?}");
        assert_eq!(col.last().map(|c| c.state >> 4), Some(STONE));
    }

    #[test]
    fn the_fill_plane_gives_the_exact_top_inside_the_voxel() {
        let t = table();
        let s = slope_kid(SectionKey::new(0, 2, 0, 0, 0));
        let p = derive(&s, &t);
        for (x, z) in [(0, 0), (3, 9), (31, 31), (12, 5)] {
            assert_eq!(p.top_height(x, z), Some(slope(x, z) as u16), "column {x},{z}");
        }
    }

    #[test]
    fn same_kind_segments_merge_when_the_gap_is_below_the_column_width() {
        let t = table();
        // level 3: a column is 8 blocks wide
        let gap7 = normalize(&[seg(100, 60, STONE), seg(53, 0, STONE)], 3, &t);
        assert_eq!(gap7, vec![Segment { top: 100, bottom: 0, state: STONE << 4, sky: 15 }], "gap 7 < 8 merges");
        let gap8 = normalize(&[seg(100, 60, GRASS), seg(52, 0, STONE)], 3, &t);
        assert_eq!(gap8.len(), 2, "gap 8 stays a gap");
        // overlapping runs merge, and the highest top keeps its state, whatever the input order
        let a = normalize(&[seg(50, 0, STONE), seg(90, 40, GRASS)], 3, &t);
        let b = normalize(&[seg(90, 40, GRASS), seg(50, 0, STONE)], 3, &t);
        assert_eq!(a, b);
        assert_eq!(a, vec![Segment { top: 90, bottom: 0, state: GRASS << 4, sky: 15 }]);
        // the width follows the level
        assert_eq!(normalize(&[seg(100, 60, STONE), seg(40, 0, STONE)], 3, &t).len(), 2);
        assert_eq!(normalize(&[seg(100, 60, STONE), seg(40, 0, STONE)], 5, &t).len(), 1, "gap 20 < 32");
        // zero-height segments are dropped
        assert!(normalize(&[seg(10, 10, STONE)], 3, &t).is_empty());
    }

    #[test]
    fn a_canopy_and_water_stay_segments_of_their_own() {
        let t = table();
        // leaves 3 blocks over the ground: closer than the width, still two segments, the canopy on top
        let c = normalize(&[seg(100, 0, STONE), seg(110, 103, LEAVES)], 3, &t);
        assert_eq!(c.iter().map(|s| (s.top, s.bottom, s.state >> 4)).collect::<Vec<_>>(), vec![(110, 103, LEAVES), (100, 0, STONE)]);
        // water on the sea floor, touching
        let w = normalize(&[seg(56, 0, STONE), seg(64, 56, WATER)], 3, &t);
        assert_eq!(w.iter().map(|s| (s.top, s.bottom, s.state >> 4)).collect::<Vec<_>>(), vec![(64, 56, WATER), (56, 0, STONE)]);
        // where kinds overlap the higher one keeps the overlap
        let o = normalize(&[seg(100, 0, STONE), seg(110, 90, LEAVES)], 3, &t);
        assert_eq!(o.iter().map(|s| (s.top, s.bottom)).collect::<Vec<_>>(), vec![(110, 90), (90, 0)]);
    }

    #[test]
    fn past_four_segments_the_smallest_gap_merges_and_the_tops_stay() {
        let t = table();
        // the gaps between the runs are 20, 20, 18, 18, 20
        let runs = [seg(200, 190, STONE), seg(170, 160, STONE), seg(140, 130, STONE), seg(110, 98, STONE), seg(80, 70, STONE), seg(50, 40, STONE)];
        let c = normalize(&runs, 3, &t);
        assert_eq!(c.len(), MAX_SEGMENTS);
        assert_eq!(c.iter().map(|s| s.top).collect::<Vec<_>>(), vec![200, 170, 140, 110], "every top stays");
        // the smallest gap (98 - 80 = 18) merges first, then the four 20s tie and the lowest pair goes
        assert_eq!((c[3].top, c[3].bottom), (110, 40));
        assert!(c.windows(2).all(|w| w[0].bottom >= w[1].top));
    }

    #[test]
    fn the_mip_of_a_slope_keeps_exact_heights() {
        let t = table();
        let p3 = SectionKey::new(0, 3, 0, 0, 0);
        let kid = slope_kid(p3.child(0));
        let m = downsample(p3, &[Some(&kid), None, None, None, None, None, None, None], &t);
        let plane = m.columns().expect("a slope's heights are not the voxels' multiples of 8: the plane is stored");
        let mut off_grid = 0;
        for z in 0..16 {
            for x in 0..16 {
                let want = (0..4).map(|i| slope(2 * x + (i & 1), 2 * z + (i >> 1))).max().unwrap() as u16;
                let col = plane.column(x, z);
                assert_eq!(col.len(), 1, "column {x},{z}");
                assert_eq!((col[0].top, col[0].bottom), (want, 0), "column {x},{z}");
                off_grid += (!want.is_multiple_of(8)) as usize;
            }
            // (the octants without a child have no segment)
            assert!(plane.column(16 + z, z).is_empty());
        }
        assert!(off_grid > 100, "most heights are not multiples of the level's 8 blocks ({off_grid})");
        // and one level up the heights are still exact
        let p4 = SectionKey::new(0, 4, 0, 0, 0);
        let m4 = downsample(p4, &[Some(&m), None, None, None, None, None, None, None], &t);
        let plane4 = m4.columns().expect("stored");
        for z in 0..8 {
            for x in 0..8 {
                let want = (0..16).map(|i| slope(4 * x + (i & 3), 4 * z + (i >> 2))).max().unwrap() as u16;
                assert_eq!(plane4.top_height(x, z), Some(want), "L4 column {x},{z}");
            }
        }
        assert!(plane4.column(8, 0).is_empty());
    }

    #[test]
    fn the_mip_joins_the_two_vertical_children_and_keeps_the_canopy_apart() {
        let t = table();
        let p3 = SectionKey::new(0, 3, 0, 0, 0);
        // ground over the whole lower child (level 2: 32 voxels of 4 blocks = 128 blocks) and 3 voxels into the upper one; a leaf voxel row (4 blocks) two voxels above it
        let lo = make(p3.child(0), Source::Real, |_, _, _| (v(STONE), 255));
        let hi = make(p3.child(4), Source::Real, |_, y, _| match y {
            0..=2 => (v(STONE), 255),
            4 => (v(LEAVES), 255),
            _ => (AIR, 0),
        });
        let m = downsample(p3, &[Some(&lo), None, None, None, Some(&hi), None, None, None], &t);
        let col = plane_of(&m, &t).column(3, 3).to_vec();
        assert_eq!(col.len(), 2, "{col:?}");
        assert_eq!((col[0].top, col[0].bottom, col[0].state >> 4), (128 + 20, 128 + 16, LEAVES), "the canopy");
        assert_eq!((col[1].top, col[1].bottom, col[1].state >> 4), (128 + 12, 0, STONE), "the ground, joined across the two children");
    }

    #[test]
    fn a_plane_that_is_the_derived_one_is_not_stored_and_a_voxel_write_drops_it() {
        let t = table();
        let p3 = SectionKey::new(0, 3, 0, 0, 0);
        let flat = make(p3.child(0), Source::Real, |_, y, _| if y < 8 { (v(STONE), 255) } else { (AIR, 0) });
        let m = downsample(p3, &[Some(&flat), None, None, None, None, None, None, None], &t);
        assert!(m.columns().is_none(), "ground on the voxel grid: nothing to store");
        // empty children: nothing either
        let none = downsample(p3, &[None; 8], &t);
        assert!(none.columns().is_none());
        // a stored plane follows into the version, and a write to a voxel forgets it
        let kid = slope_kid(p3.child(0));
        let mut s = downsample(p3, &[Some(&kid), None, None, None, None, None, None, None], &t);
        assert!(s.columns().is_some());
        let plain = Section::from_voxels_fill(p3, s.source, s.stamp, s.to_dense(), s.fill_dense(&t), &t);
        assert_ne!(s.version(), plain.version(), "the plane is part of the version");
        assert!(!s.same_content(&plain));
        s.set(0, 0, 0, v(GRASS));
        s.refresh(&t);
        assert!(s.columns().is_none());
    }

    #[test]
    fn a_column_the_children_know_nothing_of_takes_the_seed_base() {
        let t = table();
        let p3 = SectionKey::new(0, 3, 0, 0, 0);
        let base = make(p3, Source::Seed, |_, y, _| if y < 16 { (v(STONE), 255) } else { (AIR, 0) });
        let kid = make(p3.child(0), Source::Real, |_, y, _| if y < 4 { (v(STONE), 255) } else { (AIR, 0) });
        let m = downsample_over(p3, &[Some(&kid), None, None, None, None, None, None, None], &t, Some(&base));
        let plane = plane_of(&m, &t);
        assert_eq!(plane.top_height(3, 3), Some(16), "the real child: 4 voxels of 4 blocks");
        assert_eq!(plane.top_height(20, 20), Some(128), "no child there: the base's 16 voxels of 8 blocks");
    }

    #[test]
    fn the_codec_bytes_round_trip_and_reject_damage() {
        let mut p = ColumnPlane::empty();
        p.set_column(3, 4, &[seg(110, 103, LEAVES), seg(100, 0, STONE)]);
        p.set_column(31, 31, &[seg(7, 1, WATER)]);
        let mut b = Vec::new();
        p.encode_into(&mut b);
        assert_eq!(b.len(), COLUMNS + 3 * SEGMENT_BYTES);
        assert_eq!(ColumnPlane::decode(&b), Some(p.clone()));
        assert_eq!(p.content_hash(), ColumnPlane::decode(&b).unwrap().content_hash());
        assert!(ColumnPlane::decode(&b[..b.len() - 1]).is_none(), "short");
        let mut long = b.clone();
        long.push(0);
        assert!(ColumnPlane::decode(&long).is_none(), "long");
        let mut five = b.clone();
        five[0] = 5;
        assert!(ColumnPlane::decode(&five).is_none(), "a count above 4");
        let mut flat = b.clone();
        // the first segment (column 3,4 is at index 4 * 32 + 3; its bytes start after the counts): top = bottom
        let (at, bottom) = (COLUMNS, [b[COLUMNS + 2], b[COLUMNS + 3]]);
        flat[at..at + 2].copy_from_slice(&bottom);
        assert!(ColumnPlane::decode(&flat).is_none(), "a segment without height");
        assert!(ColumnPlane::decode(&[]).is_none());
    }
}
