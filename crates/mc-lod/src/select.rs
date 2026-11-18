//! LOD slice L3: which part of the world is drawn at which level (PLAN section 5, "node selection", on the CPU for now).
//!
//! The world is a quadtree of **column nodes**: a node at level L is the square of `32 << L` blocks whose vertical stack of sections (all heights) is
//! drawn together. [`select`] walks it from the top level: a node is drawn when its nearest point is far enough that one of its voxels (`2^L` blocks)
//! is no bigger than `quality` pixels on screen; otherwise it splits into four finer nodes. Nodes wholly inside the square the real chunks cover
//! (the cover) are dropped: the exact renderer draws them. The result has no hole and no overlap, whatever the numbers.
//!
//! [`Layers`] is the frame thread's bookkeeping on top: which resident sections may go, because a ready node replaced them or because they are out
//! of range. Pure data and hash lookups, no I/O.

use crate::hash::{FxMap, FxSet};

use crate::key::SectionKey;
use crate::DEFAULT_TOP_LEVEL;

/// A column node: the `32 << level` square at node coordinates (x, z) of that level.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct Node {
    pub level: u8,
    pub x: i32,
    pub z: i32,
}

impl Node {
    pub fn size(self) -> i64 {
        32i64 << self.level
    }
    /// The block rectangle `(x0, z0, x1, z1)`, the end exclusive.
    pub fn rect(self) -> (i64, i64, i64, i64) {
        let s = self.size();
        (self.x as i64 * s, self.z as i64 * s, (self.x as i64 + 1) * s, (self.z as i64 + 1) * s)
    }
    /// The ancestor `up` levels above.
    pub fn ancestor(self, up: u8) -> Node {
        Node { level: self.level + up, x: self.x >> up, z: self.z >> up }
    }
    pub fn of_key(k: SectionKey) -> Node {
        Node { level: k.level(), x: k.x(), z: k.z() }
    }
    /// The four children one level down (not for level 0).
    pub fn children(self) -> [Node; 4] {
        let l = self.level - 1;
        [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(dx, dz)| Node { level: l, x: self.x * 2 + dx, z: self.z * 2 + dz })
    }
    /// Whether the two nodes share ground.
    pub fn overlaps(self, o: Node) -> bool {
        let (a, b) = (self.rect(), o.rect());
        a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3
    }
    /// The nearest horizontal distance (blocks) from (cx, cz) to the node.
    pub fn distance(self, cx: f64, cz: f64) -> f64 {
        let (x0, z0, x1, z1) = self.rect();
        let dx = (x0 as f64 - cx).max(cx - x1 as f64).max(0.0);
        let dz = (z0 as f64 - cz).max(cz - z1 as f64).max(0.0);
        dx.hypot(dz)
    }
}

/// What the selection depends on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SelectParams {
    /// The camera, blocks.
    pub cx: f64,
    pub cz: f64,
    /// The square the real chunks cover, blocks `(x0, z0, x1, z1)`, end exclusive (`None`: nothing covered).
    pub cover: Option<(i64, i64, i64, i64)>,
    /// Nothing farther than this (blocks) is drawn.
    pub max_distance: f64,
    /// Pixels a block is high at distance 1 (the focal length in pixels: `height / 2 / tan(fov / 2)`).
    pub focal_px: f64,
    /// A voxel may be this many pixels (`lod_quality`: 4 / 2 / 1).
    pub quality_px: f64,
    pub top_level: u8,
    /// L5 (`crate::zoom`): the view cone of a zoomed plan; nodes touching it use `focal_px * factor`. None: the base rule everywhere.
    pub zoom: Option<crate::zoom::ZoomSel>,
}

impl SelectParams {
    pub fn new(cx: f64, cz: f64, cover: Option<(i64, i64, i64, i64)>, max_distance: f64, quality_px: f64) -> SelectParams {
        // (a 70 degree field of view on a 1080 pixel high screen)
        SelectParams { cx, cz, cover, max_distance, focal_px: crate::zoom::ref_focal_px(), quality_px, top_level: DEFAULT_TOP_LEVEL, zoom: None }
    }
}

/// The finest level a voxel of which still counts as small enough at distance `d` blocks: `floor(log2(quality * d / focal))`, 0 when below.
pub fn level_for_distance(d: f64, focal_px: f64, quality_px: f64) -> u8 {
    let ratio = quality_px * d / focal_px;
    if ratio < 2.0 {
        0
    } else {
        (ratio.log2().floor() as i64).clamp(0, 7) as u8
    }
}

/// LK-0 (a debug aid, not a setting): `MC_LOD_DEBUG_LEVEL=n` raises the finest drawn level to at least `n` (a level sweep: every level can be put
/// next to the real chunks for a comparison). Unset or 0: the selection is exactly the distance rule.
pub fn debug_min_level() -> u8 {
    static V: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var("MC_LOD_DEBUG_LEVEL").ok().and_then(|v| v.parse::<u8>().ok()).unwrap_or(0).min(crate::MAX_LEVEL))
}

/// Seam fix: a node nearer than this (Chebyshev, blocks) to the cover is level 0; the limit doubles with each level (32, 64, 128 ... blocks for L1, L2, L3 ...), a
/// staircase 0, 1, 2 ... away from the real chunks instead of a jump. Level 0 is block exact, so heights, shores and silhouettes match the real terrain by construction.
/// Mirrored by `lod_cull.wgsl` `accepted` and `render-vk` `cull.rs`.
pub const SEAM_L0: f64 = 32.0;

/// The Chebyshev distance from the node's square to the cover rectangle (0 where they overlap).
pub fn cover_gap(r: (i64, i64, i64, i64), c: (i64, i64, i64, i64)) -> f64 {
    let dx = (c.0 - r.2).max(r.0 - c.2).max(0);
    let dz = (c.1 - r.3).max(r.1 - c.3).max(0);
    dx.max(dz) as f64
}

/// Whether a node of level `level` may be drawn this close to the cover: level 0 always, level `l` only farther than `SEAM_L0 * 2^(l-1)` blocks.
pub fn seam_allows(level: u8, gap: f64) -> bool {
    level == 0 || gap > SEAM_L0 * (1u64 << (level - 1)) as f64
}

fn inside(r: (i64, i64, i64, i64), c: (i64, i64, i64, i64)) -> bool {
    r.0 >= c.0 && r.1 >= c.1 && r.2 <= c.2 && r.3 <= c.3
}

/// The column nodes to draw, nearest first.
pub fn select(p: &SelectParams) -> Vec<Node> {
    let mut out = Vec::new();
    let top = p.top_level.min(crate::MAX_LEVEL);
    let size = 32f64 * (1u64 << top) as f64;
    let (x0, x1) = (((p.cx - p.max_distance) / size).floor() as i32, ((p.cx + p.max_distance) / size).floor() as i32);
    let (z0, z1) = (((p.cz - p.max_distance) / size).floor() as i32, ((p.cz + p.max_distance) / size).floor() as i32);
    for z in z0..=z1 {
        for x in x0..=x1 {
            walk(Node { level: top, x, z }, p, &mut out);
        }
    }
    out.sort_by(|a, b| a.distance(p.cx, p.cz).total_cmp(&b.distance(p.cx, p.cz)).then(a.cmp(b)));
    out
}

fn walk(n: Node, p: &SelectParams, out: &mut Vec<Node>) {
    let d = n.distance(p.cx, p.cz);
    if d > p.max_distance {
        return;
    }
    if p.cover.is_some_and(|c| inside(n.rect(), c)) {
        return;
    }
    // (L5: inside the zoomed plan's view cone the focal length is the zoomed one)
    let focal = match p.zoom {
        Some(z) if z.factor > 1.0 && z.touches(n, p.cx, p.cz) => p.focal_px * z.factor,
        _ => p.focal_px,
    };
    let natural = n.level <= level_for_distance(d, focal, p.quality_px) && p.cover.is_none_or(|c| seam_allows(n.level, cover_gap(n.rect(), c)));
    if n.level == 0 || natural || n.level <= debug_min_level() {
        out.push(n);
        return;
    }
    for c in n.children() {
        walk(c, p, out);
    }
}

/// The pyramid the GPU walk needs: the wanted nodes (the leaves of the selection) and their ancestors up to `top`, ancestors first (coarsest level first), then
/// the leaves nearest first. Each node once.
pub fn pyramid(leaves: &[Node], top: u8) -> Vec<Node> {
    let mut seen: FxSet<Node> = leaves.iter().copied().collect();
    let mut above: Vec<Node> = Vec::new();
    for &n in leaves {
        for up in 1..=top.min(crate::MAX_LEVEL).saturating_sub(n.level) {
            let a = n.ancestor(up);
            if seen.insert(a) {
                above.push(a);
            }
        }
    }
    above.sort();
    above.sort_by_key(|n| std::cmp::Reverse(n.level));
    above.extend_from_slice(leaves);
    above
}

/// The sections of a node's column that can hold anything: the world is -128..512 blocks high (20 level-0 sections).
pub fn column_y_range(level: u8) -> std::ops::RangeInclusive<i32> {
    let s = 32i32 << level;
    (-128i32).div_euclid(s)..=511i32.div_euclid(s)
}

/// The frame thread's picture of what is resident, and what may leave.
#[derive(Default)]
pub struct Layers {
    /// Resident sections by level, then by column.
    levels: [FxMap<(i32, i32), FxSet<SectionKey>>; 8],
    total: usize,
}

impl Layers {
    pub fn add(&mut self, k: SectionKey) {
        if self.levels[k.level() as usize].entry((k.x(), k.z())).or_default().insert(k) {
            self.total += 1;
        }
    }
    pub fn remove(&mut self, k: SectionKey) {
        let m = &mut self.levels[k.level() as usize];
        if let Some(s) = m.get_mut(&(k.x(), k.z())) {
            if s.remove(&k) {
                self.total -= 1;
            }
            if s.is_empty() {
                m.remove(&(k.x(), k.z()));
            }
        }
    }
    pub fn contains(&self, k: SectionKey) -> bool {
        self.levels[k.level() as usize].get(&(k.x(), k.z())).is_some_and(|s| s.contains(&k))
    }
    pub fn len(&self) -> usize {
        self.total
    }
    pub fn is_empty(&self) -> bool {
        self.total == 0
    }
    pub fn sections(&self) -> impl Iterator<Item = SectionKey> + '_ {
        self.levels.iter().flat_map(|m| m.values().flat_map(|s| s.iter().copied()))
    }

    /// The resident sections of other levels that share ground with `n`: what a ready `n` replaces.
    pub fn overlapping(&self, n: Node) -> Vec<SectionKey> {
        let mut out = Vec::new();
        for up in 1..=(crate::MAX_LEVEL - n.level) {
            let a = n.ancestor(up);
            if let Some(s) = self.levels[a.level as usize].get(&(a.x, a.z)) {
                out.extend(s.iter().copied());
            }
        }
        for l in 0..n.level {
            let m = &self.levels[l as usize];
            if m.is_empty() {
                continue;
            }
            let shift = n.level - l;
            let (x0, z0, side) = (n.x << shift, n.z << shift, 1i32 << shift);
            if (side as usize) * (side as usize) <= m.len() {
                for dz in 0..side {
                    for dx in 0..side {
                        if let Some(s) = m.get(&(x0 + dx, z0 + dz)) {
                            out.extend(s.iter().copied());
                        }
                    }
                }
            } else {
                for (&(x, z), s) in m {
                    if x >= x0 && x < x0 + side && z >= z0 && z < z0 + side {
                        out.extend(s.iter().copied());
                    }
                }
            }
        }
        out
    }

    /// The pyramid kind of keeping: resident sections that are neither a leaf of the selection nor an ancestor of one (the finer ones under a leaf, and what left
    /// the range or went under the real chunks): the walk on the GPU has no use for them, and the ancestors that stay are what it falls back to.
    pub fn unwanted_pyramid(&self, leaves: &[Node]) -> Vec<SectionKey> {
        let set: FxSet<Node> = leaves.iter().copied().collect();
        let mut above: FxSet<Node> = FxSet::default();
        for &w in leaves {
            for up in 1..=(crate::MAX_LEVEL - w.level) {
                above.insert(w.ancestor(up));
            }
        }
        let mut out = Vec::new();
        for (l, m) in self.levels.iter().enumerate() {
            for (&(x, z), keys) in m {
                let n = Node { level: l as u8, x, z };
                if !set.contains(&n) && !above.contains(&n) {
                    out.extend(keys.iter().copied());
                }
            }
        }
        out
    }

    /// Resident sections that no wanted node covers or is covered by: they have nothing to show any more.
    pub fn unwanted(&self, wanted: &[Node]) -> Vec<SectionKey> {
        let mut set: FxSet<Node> = FxSet::default();
        let mut above: FxSet<Node> = FxSet::default();
        for &w in wanted {
            set.insert(w);
            for up in 1..=(crate::MAX_LEVEL - w.level) {
                above.insert(w.ancestor(up));
            }
        }
        let mut out = Vec::new();
        for (l, m) in self.levels.iter().enumerate() {
            for (&(x, z), keys) in m {
                let n = Node { level: l as u8, x, z };
                // a wanted node over it, or the same, or wanted nodes below it
                let covered = (0..=(crate::MAX_LEVEL - n.level)).any(|up| set.contains(&n.ancestor(up))) || above.contains(&n);
                if !covered {
                    out.extend(keys.iter().copied());
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(cx: f64, cz: f64, rd_chunks: i64, max_chunks: i64, q: f64) -> SelectParams {
        let (ccx, ccz) = ((cx.floor() as i64) >> 4, (cz.floor() as i64) >> 4);
        let cover = ((ccx - rd_chunks) * 16, (ccz - rd_chunks) * 16, (ccx + rd_chunks + 1) * 16, (ccz + rd_chunks + 1) * 16);
        SelectParams::new(cx, cz, Some(cover), (max_chunks * 16) as f64, q)
    }

    #[test]
    fn the_level_grows_with_the_distance_and_with_the_pixels_allowed() {
        let f = 771.0;
        assert_eq!(level_for_distance(10.0, f, 2.0), 0);
        assert_eq!(level_for_distance(384.0, f, 2.0), 0);
        assert_eq!(level_for_distance(800.0, f, 2.0), 1);
        assert_eq!(level_for_distance(1600.0, f, 2.0), 2);
        // fast (4 px) coarsens twice as early, fine (1 px) twice as late
        assert_eq!(level_for_distance(400.0, f, 4.0), 1);
        assert_eq!(level_for_distance(800.0, f, 1.0), 0);
        assert_eq!(level_for_distance(1e9, f, 4.0), 7);
    }

    /// Every block in the annulus between the cover and the range is in exactly one node; nothing outside the range plus a node's size is.
    #[test]
    fn the_nodes_tile_the_ring_without_a_hole_or_an_overlap() {
        for (rd, max, q) in [(12, 80, 2.0), (32, 80, 2.0), (8, 40, 4.0), (24, 80, 1.0)] {
            let p = params(100.5, -300.25, rd, max, q);
            let nodes = select(&p);
            assert!(!nodes.is_empty());
            for (i, a) in nodes.iter().enumerate() {
                for b in &nodes[i + 1..] {
                    assert!(!a.overlaps(*b), "{a:?} overlaps {b:?} (rd {rd} max {max})");
                }
            }
            let cover = p.cover.unwrap();
            // sample chunk columns
            for cz in -150i64..150 {
                for cx in -150i64..150 {
                    let (bx, bz) = (cx * 16 + 8, cz * 16 + 8);
                    let in_cover = bx >= cover.0 && bx < cover.2 && bz >= cover.1 && bz < cover.3;
                    let dist = ((bx as f64 - p.cx).powi(2) + (bz as f64 - p.cz).powi(2)).sqrt();
                    let hit = nodes.iter().any(|n| {
                        let r = n.rect();
                        bx >= r.0 && bx < r.2 && bz >= r.1 && bz < r.3
                    });
                    if !in_cover && dist <= p.max_distance - 32.0 {
                        assert!(hit, "hole at chunk ({cx}, {cz}) (rd {rd} max {max} q {q})");
                    }
                }
            }
        }
    }

    #[test]
    fn finer_nodes_lie_nearer_and_the_list_is_nearest_first() {
        let p = params(0.0, 0.0, 12, 80, 2.0);
        let nodes = select(&p);
        let d: Vec<f64> = nodes.iter().map(|n| n.distance(p.cx, p.cz)).collect();
        assert!(d.windows(2).all(|w| w[0] <= w[1]));
        // the nearest nodes are level 0, the farthest the coarsest the distance allows
        assert_eq!(nodes[0].level, 0);
        let far = nodes.last().unwrap();
        assert!(far.level >= 1, "{far:?}");
        // a node's level never exceeds what its nearest point allows
        for n in &nodes {
            assert!(n.level == 0 || n.level <= level_for_distance(n.distance(p.cx, p.cz), p.focal_px, p.quality_px), "{n:?}");
        }
    }

    /// Seam fix: no node above level 0 within 32 blocks of the cover, level 1 within 64, level 2 within 128, whatever the distance rule says; far away nothing changes.
    #[test]
    fn the_seam_is_level_zero_with_a_staircase_up_to_the_distance_rule() {
        // a camera far inside a big cover, so the distance rule alone would accept coarse levels right at the cover edge
        let mut p = params(0.0, 0.0, 12, 80, 8.0);
        let cover = p.cover.unwrap();
        let nodes = select(&p);
        for n in &nodes {
            let gap = cover_gap(n.rect(), cover);
            assert!(seam_allows(n.level, gap), "{n:?} at {gap} blocks from the cover");
            assert!(n.level == 0 || n.level <= level_for_distance(n.distance(p.cx, p.cz), p.focal_px, p.quality_px));
        }
        // the nodes touching the cover are level 0 and the staircase is used (a coarser node somewhere farther out)
        assert!(nodes.iter().filter(|n| cover_gap(n.rect(), cover) == 0.0).all(|n| n.level == 0));
        assert!(nodes.iter().any(|n| n.level >= 2));
        // the same without the rule is coarser at the cover (the test checks something)
        assert!(!seam_allows(1, 32.0) && seam_allows(1, 33.0) && !seam_allows(2, 64.0) && seam_allows(2, 65.0) && seam_allows(0, 0.0));
        // and it still tiles: no hole, no overlap (the node tiling test's check on this configuration)
        let cov = |bx: i64, bz: i64| nodes.iter().filter(|n| {
            let r = n.rect();
            bx >= r.0 && bx < r.2 && bz >= r.1 && bz < r.3
        }).count();
        for bz in (-200..400).step_by(23) {
            for bx in (-200..400).step_by(29) {
                let in_cover = bx >= cover.0 && bx < cover.2 && bz >= cover.1 && bz < cover.3;
                let d = ((bx as f64 - p.cx).powi(2) + (bz as f64 - p.cz).powi(2)).sqrt();
                if !in_cover && d <= p.max_distance - 64.0 {
                    assert_eq!(cov(bx, bz), 1, "({bx}, {bz})");
                }
            }
        }
        p.cover = None;
        assert!(select(&p).iter().any(|n| n.level >= 1), "no cover: the rule is off");
    }

    #[test]
    fn nodes_wholly_inside_the_cover_are_dropped_and_no_cover_draws_the_middle() {
        let p = params(0.0, 0.0, 12, 80, 2.0);
        let cover = p.cover.unwrap();
        assert!(select(&p).iter().all(|n| !inside(n.rect(), cover)));
        let mut q = p;
        q.cover = None;
        let nodes = select(&q);
        assert!(nodes.iter().any(|n| n.distance(0.0, 0.0) == 0.0), "the camera's own node is drawn without a cover");
        assert!(nodes.len() > select(&p).len());
    }

    #[test]
    fn nothing_beyond_the_range_is_selected_and_a_zero_range_selects_nothing_useful() {
        let p = params(0.0, 0.0, 12, 40, 2.0);
        assert!(select(&p).iter().all(|n| n.distance(0.0, 0.0) <= 640.0));
        let none = SelectParams::new(0.0, 0.0, None, 0.0, 2.0);
        assert!(select(&none).len() <= 4, "at most the nodes touching the point");
    }

    #[test]
    fn the_node_count_stays_small_at_the_full_range() {
        let p = params(0.0, 0.0, 12, 80, 2.0);
        assert!(select(&p).len() < 4000, "{}", select(&p).len());
        let fine = params(0.0, 0.0, 12, 80, 1.0);
        assert!(select(&fine).len() < 12000, "{}", select(&fine).len());
    }

    fn key(l: u8, x: i32, y: i32, z: i32) -> SectionKey {
        SectionKey::new(0, l, x, y, z)
    }

    #[test]
    fn a_ready_node_replaces_the_other_levels_over_its_ground() {
        let mut l = Layers::default();
        l.add(key(0, 0, 0, 0)); // L0 column (0,0)
        l.add(key(0, 1, 0, 1)); // L0 column (1,1)
        l.add(key(0, 3, 0, 0)); // elsewhere
        l.add(key(1, 0, 0, 0)); // L1 column (0,0) covers L0 (0..2, 0..2)
        l.add(key(2, 0, 0, 0)); // L2 column (0,0) covers L0 (0..4, 0..4)
        let n1 = Node { level: 1, x: 0, z: 0 };
        let mut over = l.overlapping(n1);
        over.sort();
        let mut want = vec![key(0, 0, 0, 0), key(0, 1, 0, 1), key(2, 0, 0, 0)];
        want.sort();
        assert_eq!(over, want);
        let n0 = Node { level: 0, x: 3, z: 0 };
        let mut over = l.overlapping(n0);
        over.sort();
        let mut want = vec![key(2, 0, 0, 0)];
        want.sort();
        assert_eq!(over, want, "only the L2 column reaches x = 3");
    }

    #[test]
    fn what_no_wanted_node_covers_is_unwanted() {
        let mut l = Layers::default();
        l.add(key(0, 0, 0, 0));
        l.add(key(0, 9, 0, 9));
        l.add(key(1, 0, 0, 0));
        l.add(key(3, 5, 0, 5));
        // wanted: L1 (0,0) and L2 (4,4) (which holds the L0 column (9,9) and the L3 ... no, (5,5) at L3 is not under (4,4) at L2)
        let wanted = [Node { level: 1, x: 0, z: 0 }, Node { level: 2, x: 2, z: 2 }];
        let mut un = l.unwanted(&wanted);
        un.sort();
        // L0 (0,0) lies under the wanted L1 (0,0): kept (it still shows until the node is ready); L0 (9,9) lies under L2 (2,2): kept; L3 (5,5) is not near
        assert_eq!(un, vec![key(3, 5, 0, 5)]);
        l.remove(key(3, 5, 0, 5));
        assert!(l.unwanted(&wanted).is_empty());
        assert_eq!(l.len(), 3);
        assert!(l.contains(key(1, 0, 0, 0)) && !l.contains(key(1, 0, 1, 0)));
    }

    #[test]
    fn the_pyramid_lists_the_ancestors_first_and_each_node_once() {
        let leaves = [Node { level: 0, x: 5, z: 5 }, Node { level: 0, x: 4, z: 5 }, Node { level: 2, x: 3, z: 1 }];
        let p = pyramid(&leaves, 5);
        let mut sorted = p.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), p.len(), "each once");
        // the leaves, their parents (1: (2,2), 2: (1,1), ...) and L2 (3,1)'s ancestors up to level 5
        assert!(p.contains(&Node { level: 5, x: 0, z: 0 }) && p.contains(&Node { level: 1, x: 2, z: 2 }));
        assert_eq!(p.iter().filter(|n| n.level == 2).count(), 2, "L2 (1,1) and the leaf (3,1)");
        // coarse first, the leaves last
        let first_leaf = p.iter().position(|n| leaves.contains(n)).unwrap();
        assert!(p[..first_leaf].windows(2).all(|w| w[0].level >= w[1].level));
        assert_eq!(&p[p.len() - 3..], &leaves);
    }

    #[test]
    fn the_pyramid_keeps_leaves_and_ancestors_and_drops_what_is_below_a_leaf() {
        let mut l = Layers::default();
        l.add(key(0, 0, 0, 0)); // a leaf
        l.add(key(1, 0, 0, 0)); // its parent
        l.add(key(3, 0, 0, 0)); // an ancestor
        l.add(key(2, 4, 0, 4)); // a leaf
        l.add(key(1, 8, 0, 8)); // under that leaf: unneeded
        l.add(key(0, 9, 0, 9)); // elsewhere: unneeded
        let leaves = [Node { level: 0, x: 0, z: 0 }, Node { level: 2, x: 4, z: 4 }];
        let mut un = l.unwanted_pyramid(&leaves);
        un.sort();
        let mut want = vec![key(1, 8, 0, 8), key(0, 9, 0, 9)];
        want.sort();
        assert_eq!(un, want);
    }

    #[test]
    fn the_column_stack_follows_the_world_bounds() {
        assert_eq!(column_y_range(0), -4..=15);
        assert_eq!(column_y_range(1), -2..=7);
        assert_eq!(column_y_range(5), -1..=0);
    }

    #[test]
    fn parents_children_and_overlap_agree() {
        let n = Node { level: 2, x: -1, z: 3 };
        for c in n.children() {
            assert_eq!(c.ancestor(1), n);
            assert!(n.overlaps(c));
        }
        assert!(!n.overlaps(Node { level: 2, x: 0, z: 3 }));
        assert_eq!(Node::of_key(SectionKey::new(0, 3, -2, 1, 5)), Node { level: 3, x: -2, z: 5 });
    }
}
