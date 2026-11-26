//! LOD-ORDER (user 2026-11-25, `docs/extensions/lod/V2-PLAN.md` "Load order"; **not vanilla**, an extension): the rings the distant terrain is loaded in.
//!
//! The plan's nodes are put in rings round the camera. The **base** is every node of level [`BASE_LEVEL`] or more: one cheap coarse picture of the whole
//! view, so the far land is never empty. PT22 (L3): the base does not gate the near rings (a coarse node costs ~1 s on a weak machine and the base's membership
//! changes with every step of a moving camera, so it never reached its share and the near detail was never made in new land): the two nearest rings come first
//! (their nodes are level 0-1, a quick land of a few ms), the base is one more ring right after them ([`Rings::base_ring`]), the rest follow it. The rest go in rings by distance: a ring starts at the first leaf past the previous ring's end and is two leaf sizes of
//! that leaf's level wide (finer leaves near the camera, so the rings are narrow near and wide far). The leaves are the plan's selection; the ancestors the walk
//! needs to reach them (a node refines only when its four children are ready, `render-vk` `CullPass::refines`) take the ring of the nearest leaf under their parent,
//! so the siblings of a chain are made with it and a ring that is ready draws all its detail, not a stand-in over it.
//!
//! The seed asks, the mesh jobs and the uploads all sort by the ring first ([`Rings::ring_of`]); the horizon class and "behind the eye" only reorder inside a
//! ring. The seed source is given a ring only once the one before is [`RELEASE`] ready ([`Rings::released`]).

use mc_lod::hash::FxMap;
use mc_lod::select::Node;

/// Nodes of this level and coarser are the base.
pub const BASE_LEVEL: u8 = 4;
/// A ring is released (its nodes may be asked of the seed source) when the ring before it has this share of its nodes seeded.
pub const RELEASE_PERCENT: usize = 95;
/// The populated pass of a near node (after its quick land) sorts as if its ring were this many rings further out: the populated detail of the first rings is made
/// while the outer rings fill, and no ring waits for it.
pub const POPULATE_LAG: u16 = 2;

/// How many of the nearest rings are made before the base.
pub const RINGS_BEFORE_BASE: u16 = 2;

/// The ring of every node of a plan.
#[derive(Default)]
pub struct Rings {
    ring: FxMap<Node, u16>,
    /// The ring of the base nodes (level [`BASE_LEVEL`] and coarser): after the [`RINGS_BEFORE_BASE`] nearest rings.
    #[cfg_attr(not(test), allow(dead_code))]
    base: u16,
    /// Nodes in each ring.
    totals: Vec<u32>,
}

impl Rings {
    /// The rings of the plan `nodes` (the whole pyramid) with `leaves` (its selection) for a camera at `cam` (blocks).
    pub fn compute(nodes: &[Node], leaves: &[Node], cam: (f64, f64)) -> Rings {
        // the leaves' own rings, nearest first
        let mut near: Vec<(f64, Node)> = leaves.iter().filter(|n| n.level < BASE_LEVEL).map(|&n| (n.distance(cam.0, cam.1), n)).collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        // m: the smallest leaf ring under a node (the leaf itself included)
        let mut under: FxMap<Node, u16> = FxMap::default();
        let (mut r, mut end) = (0u16, f64::NEG_INFINITY);
        for (i, &(d, n)) in near.iter().enumerate() {
            if i == 0 {
                end = d + 2.0 * n.size() as f64;
            } else if d >= end {
                r += 1;
                end = d + 2.0 * n.size() as f64;
            }
            let mut a = n;
            loop {
                let e = under.entry(a).or_insert(r);
                *e = (*e).min(r);
                if a.level >= BASE_LEVEL {
                    break;
                }
                a = a.ancestor(1);
            }
        }
        let outer = near.last().map_or(0, |_| r + 1);
        // (the base goes in after the nearest rings: the ring numbers from there on are one more)
        let base = outer.min(RINGS_BEFORE_BASE);
        let shift = |j: u16| if j < base { j } else { j + 1 };
        let mut ring: FxMap<Node, u16> = FxMap::default();
        ring.reserve(nodes.len());
        let mut totals: Vec<u32> = Vec::new();
        for &n in nodes {
            let k = if n.level >= BASE_LEVEL {
                base
            } else {
                // (the ring of the nearest leaf under the parent: the siblings of a chain are made with it)
                shift(under.get(&n.ancestor(1)).or_else(|| under.get(&n)).copied().unwrap_or(outer))
            };
            ring.insert(n, k);
            if totals.len() <= k as usize {
                totals.resize(k as usize + 1, 0);
            }
            totals[k as usize] += 1;
        }
        Rings { ring, base, totals }
    }

    /// The ring of the base nodes.
    #[cfg(test)]
    pub fn base_ring(&self) -> u16 {
        self.base
    }

    /// The ring of `n`: by distance, with the base ([`Rings::base_ring`]) after the nearest [`RINGS_BEFORE_BASE`]; a node the plan does not list is in the outermost ring.
    pub fn ring_of(&self, n: Node) -> u16 {
        self.ring.get(&n).copied().unwrap_or(self.totals.len().saturating_sub(1) as u16)
    }

    /// The number of rings, the base included.
    pub fn count(&self) -> usize {
        self.totals.len()
    }

    /// The outermost ring that may be asked for: ring `k + 1` is released when ring `k` has [`RELEASE_PERCENT`] of its nodes for which `seeded` holds (a ring
    /// with no node counts as seeded); ring 0 is always released. Both counts are over the nodes of this plan only (a node that left it is not in the map, so a camera
    /// that moves and changes the base's members never holds a ring back with nodes that are not wanted any more).
    pub fn released(&self, seeded: impl Fn(Node) -> bool) -> u16 {
        let mut have = vec![0u32; self.totals.len()];
        for (&n, &k) in &self.ring {
            if seeded(n) {
                have[k as usize] += 1;
            }
        }
        let mut r = 0usize;
        while r + 1 < self.totals.len() && have[r] as usize * 100 >= self.totals[r] as usize * RELEASE_PERCENT {
            r += 1;
        }
        r as u16
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_lod::select::{pyramid, select, SelectParams};

    fn plan(cam: (f64, f64), blocks: f64) -> (Vec<Node>, Vec<Node>) {
        let sp = SelectParams::new(cam.0, cam.1, Some((-256, -256, 256, 256)), blocks, 2.0);
        let leaves = select(&sp);
        (pyramid(&leaves, sp.top_level), leaves)
    }

    #[test]
    fn the_base_is_the_coarse_levels_and_the_rings_grow_outward_from_the_camera() {
        let cam = (8.0, 8.0);
        let (nodes, leaves) = plan(cam, 1280.0);
        let rings = Rings::compute(&nodes, &leaves, cam);
        assert!(rings.count() > 3, "{} rings", rings.count());
        for &n in &nodes {
            assert_eq!(rings.ring_of(n) == rings.base_ring(), n.level >= BASE_LEVEL, "{n:?}");
        }
        // the chain of the nearest leaf is in its ring: the leaf's ancestors below the base and its siblings
        let first = *leaves.iter().filter(|n| n.level < BASE_LEVEL).min_by(|a, b| a.distance(cam.0, cam.1).total_cmp(&b.distance(cam.0, cam.1))).unwrap();
        assert_eq!(rings.ring_of(first), 0, "the nearest ring comes before the base");
        assert_eq!(rings.base_ring(), RINGS_BEFORE_BASE);
        for up in 1..(BASE_LEVEL - first.level) {
            let a = first.ancestor(up);
            assert_eq!(rings.ring_of(a), 0, "{a:?}");
            for sib in a.ancestor(1).children() {
                if nodes.contains(&sib) {
                    assert_eq!(rings.ring_of(sib), 0, "sibling {sib:?} of the chain");
                }
            }
        }
    }

    /// A fill that follows the rule: only released rings are asked, the asks go ring by ring, nearest ring first. Every node is made in the end, and no node of a ring
    /// is asked before the ring before it had 95 % (or nothing else was left to ask).
    #[test]
    fn a_simulated_fill_never_asks_a_ring_before_the_one_before_is_95_percent_ready() {
        let cam = (8.0, 8.0);
        let (nodes, leaves) = plan(cam, 1600.0);
        let rings = Rings::compute(&nodes, &leaves, cam);
        let mut seeded: std::collections::HashSet<Node> = std::collections::HashSet::new();
        let mut steps = 0;
        while seeded.len() < nodes.len() {
            let released = rings.released(|n| seeded.contains(&n));
            let mut asks: Vec<Node> = nodes.iter().copied().filter(|n| !seeded.contains(n) && rings.ring_of(*n) <= released).collect();
            assert!(!asks.is_empty(), "stuck: {} of {} seeded, released {released} of {}", seeded.len(), nodes.len(), rings.count());
            asks.sort_by_key(|n| (rings.ring_of(*n), n.level, n.x, n.z));
            // (the worker makes 7 nodes a step)
            for n in asks.into_iter().take(7) {
                let k = rings.ring_of(n);
                if k > 0 {
                    let ring_nodes: Vec<Node> = nodes.iter().copied().filter(|m| rings.ring_of(*m) == k - 1).collect();
                    let have = ring_nodes.iter().filter(|m| seeded.contains(m)).count();
                    assert!(have * 100 >= ring_nodes.len() * RELEASE_PERCENT, "ring {k} asked with ring {} at {have} of {}", k - 1, ring_nodes.len());
                }
                seeded.insert(n);
            }
            steps += 1;
            assert!(steps < 100_000);
        }
        // PT22: the two nearest rings are made first, the base is one more ring after them
        let base = rings.base_ring();
        assert_eq!(rings.released(|_| false), 0, "nothing is seeded: only ring 0 is released");
        assert_eq!(rings.released(|n| rings.ring_of(n) == 0), 1, "ring 0 is done: ring 1 starts, the base waits");
        assert_eq!(rings.released(|n| rings.ring_of(n) < base), base, "the rings before the base are done: the base is released");
        assert_eq!(rings.released(|n| rings.ring_of(n) <= base && !(rings.ring_of(n) == base && n.x % 2 == 0)), base, "a base that is half done does not release the ring after it");
    }

    /// PT22 (L3): a camera that moves changes the base's members and every ring's nodes; the rings of each new plan are counted over its own nodes, so the near rings
    /// are released at once however much of the old base is unseeded, and nothing the old plan listed is counted.
    #[test]
    fn a_moving_camera_never_stalls_the_near_rings_on_the_base() {
        let mut seeded: std::collections::HashSet<Node> = std::collections::HashSet::new();
        for step in 0..12 {
            let cam = (8.0 + f64::from(step) * 700.0, 8.0);
            let (nodes, leaves) = plan(cam, 1600.0);
            let rings = Rings::compute(&nodes, &leaves, cam);
            // nothing of the new land is seeded (only nodes the previous plans had): ring 0 is the one that is asked, whatever the base is
            let released = rings.released(|n| seeded.contains(&n));
            let nearest_unseeded = nodes.iter().filter(|n| !seeded.contains(n)).map(|n| rings.ring_of(*n)).min();
            assert!(nearest_unseeded.is_none_or(|k| k <= released.max(rings.base_ring())), "step {step}: ring {nearest_unseeded:?} not released ({released})");
            // the near rings are made in a few asks each; the base is not made at all
            for n in nodes.iter().filter(|n| rings.ring_of(**n) < rings.base_ring()) {
                seeded.insert(*n);
            }
            assert!(rings.released(|n| seeded.contains(&n)) >= rings.base_ring(), "step {step}: the base is released once the rings before it are done");
        }
    }

    #[test]
    fn no_plan_and_a_plan_of_the_base_alone_have_one_ring() {
        let rings = Rings::compute(&[], &[], (0.0, 0.0));
        assert_eq!((rings.count(), rings.released(|_| false)), (0, 0));
        let n = Node { level: 5, x: 0, z: 0 };
        let rings = Rings::compute(&[n], &[n], (0.0, 0.0));
        assert_eq!((rings.count(), rings.ring_of(n), rings.released(|_| false)), (1, 0, 0));
    }
}
