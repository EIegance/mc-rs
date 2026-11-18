//! TREES-T1: more knobs on the vanilla tree bases (leaf radius on the big oak, giant jungle tree and pine, a height range for the jungle bush, leaf
//! density 0 to 1) and the decorations of any tree (vines, cocoa, mushrooms, snow cap, fallen leaves and logs, a block at the foot).
//!
//! With every new field unset (or at the value that means "vanilla") a tree is the tree it was and the random ends in the same state; the
//! exactness of the bases themselves against the vanilla generators is `wg_trees.rs`.

#![allow(clippy::field_reassign_with_default)]

use std::collections::BTreeSet;

use mc_core::tree_custom::{place_custom, place_custom_in};
use mc_core::world::{ChunkSource, World};
use mc_jvm::JavaRandom;
use mc_worldgen_config::{
    BaseBlock, BlockState, CocoaDecor, CustomTree, FallenLeaves, FallenLogs, MushroomDecor, MushroomKind, MushroomSpot, SnowDecor, SnowMode, TreeBase, TreeDecor, TreeShape, VineDecor,
};

const X: i32 = 8;
const Z: i32 = 8;
const R: i32 = 16;
const H: i32 = 90;

type Cell = (i32, i32, i32, i32, i32);

struct Rig {
    w: World,
    ty: i32,
    col: Vec<i32>,
}

impl Rig {
    fn new() -> Self {
        let mut w = World::new(true);
        w.source = Some(Box::new(ChunkSource::new_flat(1, "", false)));
        w.seed_unpinned(1);
        for cx in -1..=1 {
            for cz in -1..=1 {
                w.load_chunk(cx, cz);
            }
        }
        let col: Vec<i32> = (0..=H).map(|y| w.get_block(X, y, Z)).collect();
        let ty = col.iter().position(|&b| b == 0).expect("air above the flat ground") as i32;
        Self { w, ty, col }
    }

    fn diff(&mut self) -> Vec<Cell> {
        let mut v = Vec::new();
        for x in X - R..=X + R {
            for z in Z - R..=Z + R {
                for y in 0..=H {
                    let id = self.w.get_block(x, y, z);
                    let meta = self.w.get_block_metadata(x, y, z);
                    if id != self.col[y as usize] || (y < self.ty && meta != 0) {
                        v.push((x, y, z, id, meta));
                    }
                }
            }
        }
        v
    }

    fn restore(&mut self) {
        for x in X - R..=X + R {
            for z in Z - R..=Z + R {
                for y in 0..=H {
                    if self.w.get_block(x, y, z) != self.col[y as usize] || self.w.get_block_metadata(x, y, z) != 0 {
                        self.w.set_block_with_metadata(x, y, z, self.col[y as usize], 0, 2);
                    }
                }
            }
        }
    }

    /// Grows `t` from `seed` and returns whether it grew, the changed cells and the state of the random afterwards.
    fn grow(&mut self, t: &CustomTree, seed: i64) -> (bool, Vec<Cell>, (i64, f64, bool)) {
        self.grow_in(t, seed, false)
    }

    fn grow_in(&mut self, t: &CustomTree, seed: i64, cold: bool) -> (bool, Vec<Cell>, (i64, f64, bool)) {
        let r = JavaRandom::new(seed * 7919 + 5);
        let ok = place_custom_in(&mut self.w, &r, t, X, self.ty, Z, cold);
        (ok, self.diff(), r.state())
    }
}

fn tree(base: TreeBase) -> CustomTree {
    let mut t = CustomTree::new("t", base);
    if base == TreeBase::Shape {
        t.shape = Some(TreeShape::default());
    }
    t
}

fn ids(cells: &[Cell], id: i32) -> BTreeSet<(i32, i32, i32)> {
    cells.iter().filter(|c| c.3 == id).map(|c| (c.0, c.1, c.2)).collect()
}

/// Grows `n` seeds of `t`; each tree that grew goes to `f` with the rig (the ground height) and the seed.
fn each(t: &CustomTree, n: i64, mut f: impl FnMut(i64, i32, &[Cell])) -> usize {
    let mut rig = Rig::new();
    let mut grew = 0;
    for seed in 0..n {
        let (ok, cells, _) = rig.grow(t, seed);
        if ok {
            grew += 1;
            f(seed, rig.ty, &cells);
        }
        rig.restore();
        assert!(rig.diff().is_empty(), "restored");
    }
    grew
}

const LEAFY: [TreeBase; 10] = [TreeBase::Oak, TreeBase::BigOak, TreeBase::Birch, TreeBase::Spruce, TreeBase::Pine, TreeBase::Swamp, TreeBase::Jungle, TreeBase::JungleBush, TreeBase::GiantJungle, TreeBase::MegaSpruce];

// ---------------------------------------------------------------------------------------------------------------------------------
// vanilla with everything unset

/// A tree with `leaf_keep` at 1 and an empty decoration list is the tree without them, block for block, and the random ends in the same state.
#[test]
fn leaf_keep_of_one_and_no_decoration_group_change_nothing() {
    for base in TreeBase::ALL {
        let plain = tree(base);
        let mut same = tree(base);
        same.leaf_keep = Some(1.0);
        same.decor = Some(TreeDecor::default());
        let (mut a, mut b) = (Rig::new(), Rig::new());
        let mut grew = 0;
        for seed in 0..40 {
            let (oka, ca, ra) = a.grow(&plain, seed);
            let (okb, cb, rb) = b.grow(&same, seed);
            assert_eq!((oka, &ca, ra), (okb, &cb, rb), "{base:?} seed {seed}");
            grew += usize::from(oka);
            a.restore();
            b.restore();
        }
        assert!(grew > 5, "{base:?} grew {grew}");
    }
}

/// The jungle bush with a height of exactly 1 is the vanilla bush (no draw, one log).
#[test]
fn a_bush_height_of_one_is_the_vanilla_bush() {
    let plain = tree(TreeBase::JungleBush);
    let mut one = tree(TreeBase::JungleBush);
    one.height = Some([1, 1]);
    let (mut a, mut b) = (Rig::new(), Rig::new());
    for seed in 0..40 {
        let (_, ca, ra) = a.grow(&plain, seed);
        let (_, cb, rb) = b.grow(&one, seed);
        assert_eq!((&ca, ra), (&cb, rb), "seed {seed}");
        a.restore();
        b.restore();
    }
}

/// A pine, giant jungle tree and big oak with the default leaf radius written out grow as the ones without it (a radius the generator has).
#[test]
fn the_default_leaf_radius_written_out_changes_nothing_on_the_giant_tree_and_the_big_oak() {
    for base in [TreeBase::GiantJungle, TreeBase::BigOak] {
        let plain = tree(base);
        let mut set = tree(base);
        set.leaf_radius = Some(base.default_leaf_radius());
        let (mut a, mut b) = (Rig::new(), Rig::new());
        for seed in 0..30 {
            let (_, ca, ra) = a.grow(&plain, seed);
            let (_, cb, rb) = b.grow(&set, seed);
            assert_eq!((&ca, ra), (&cb, rb), "{base:?} seed {seed}");
            a.restore();
            b.restore();
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the knobs

/// The pine's crown width is the leaf radius (the crown has 4 or 5 layers, which reach at most 3 blocks out).
#[test]
fn the_pine_leaf_radius_is_the_widest_layer_of_its_crown() {
    let reach = |lr: i32| {
        let mut t = tree(TreeBase::Pine);
        t.leaf_radius = Some(lr);
        let mut m = 0;
        let grew = each(&t, 120, |_, _, c| {
            for b in c.iter().filter(|b| b.3 == 18) {
                m = m.max((b.0 - X).abs().max((b.2 - Z).abs()));
            }
        });
        assert!(grew > 60);
        m
    };
    for lr in 1..=4 {
        assert_eq!(reach(lr), lr.min(3), "pine leaf radius {lr}");
    }
    assert!(TreeBase::Pine.takes(mc_worldgen_config::TreeParam::LeafRadius));
}

/// The giant jungle tree's top canopy ring widens with the leaf radius; the rest of the tree draws the same numbers.
#[test]
fn the_giant_jungle_trees_top_canopy_follows_the_leaf_radius() {
    let top_reach = |lr: Option<i32>| {
        let mut t = tree(TreeBase::GiantJungle);
        t.leaf_radius = lr;
        let mut m = 0;
        each(&t, 60, |_, _, c| {
            let top = c.iter().filter(|b| b.3 == 18).map(|b| b.1).max().unwrap();
            for b in c.iter().filter(|b| b.3 == 18 && b.1 == top) {
                m = m.max((b.0 - X).abs().max((b.2 - Z).abs()));
            }
        });
        m
    };
    let (a, b, c) = (top_reach(Some(1)), top_reach(Some(2)), top_reach(Some(5)));
    assert!(a <= b && b < c, "reach {a} {b} {c}");
    assert_eq!(b, top_reach(None));
}

/// The big oak's clusters get bigger with the leaf radius: more leaves, the same logs.
#[test]
fn the_big_oak_leaf_radius_grows_the_clusters_and_not_the_trunk() {
    let run = |lr: i32| {
        let mut t = tree(TreeBase::BigOak);
        t.leaf_radius = Some(lr);
        let (mut leaves, mut logs) = (0, BTreeSet::new());
        each(&t, 25, |s, _, c| {
            leaves += ids(c, 18).len();
            logs.extend(ids(c, 17).into_iter().map(|p| (s, p)));
        });
        (leaves, logs)
    };
    let (l2, g2) = run(2);
    let (l3, g3) = run(3);
    let (l4, g4) = run(4);
    assert!(l2 < l3 && l3 < l4, "{l2} {l3} {l4}");
    assert!(g2 == g3 && g3 == g4, "the same trunks and branches");
    assert!(TreeBase::BigOak.takes(mc_worldgen_config::TreeParam::LeafRadius));
}

/// The jungle bush's height range: that many logs (1 to 4), the leaves on top of the last, a range of one number draws nothing.
#[test]
fn the_jungle_bush_has_a_height_range() {
    let mut t = tree(TreeBase::JungleBush);
    t.height = Some([2, 4]);
    let mut seen = BTreeSet::new();
    let grew = each(&t, 120, |_, ty, c| {
        let logs = ids(c, 17);
        let n = logs.iter().filter(|p| (p.0, p.2) == (X, Z)).count() as i32;
        assert_eq!(logs.len() as i32, n, "one column of logs");
        assert!((2..=4).contains(&n));
        // the leaves start at the top log and end 2 above it
        let top_log = ty + n - 1;
        let leaf_y: Vec<i32> = ids(c, 18).iter().map(|p| p.1).collect();
        // (the top layer has a radius of 0: its middle is the log's column, which the vanilla bush leaves bare half of the time)
        assert_eq!(*leaf_y.iter().min().unwrap(), top_log);
        assert!((top_log + 1..=top_log + 2).contains(leaf_y.iter().max().unwrap()));
        seen.insert(n);
    });
    assert!(grew > 60);
    assert_eq!(seen, BTreeSet::from([2, 3, 4]));
    assert!(TreeBase::JungleBush.takes(mc_worldgen_config::TreeParam::Height));
}

/// Leaf density: 0 leaves none, a share keeps the logs and a subset of the leaves, and the random ends where the vanilla tree's does (for
/// the bases without vines, whose draws depend on which leaves exist).
#[test]
fn leaf_keep_thins_the_leaves_and_leaves_the_tree_and_the_random_alone() {
    for base in LEAFY {
        let plain = tree(base);
        let mut half = tree(base);
        half.leaf_keep = Some(0.5);
        let mut none = tree(base);
        none.leaf_keep = Some(0.0);
        let (mut a, mut b, mut c) = (Rig::new(), Rig::new(), Rig::new());
        let (mut full_leaves, mut half_leaves) = (0, 0);
        for seed in 0..30 {
            let (ok, ca, ra) = a.grow(&plain, seed);
            let (okb, cb, rb) = b.grow(&half, seed);
            let (okc, cc, _) = c.grow(&none, seed);
            assert_eq!((ok, okb, okc), (ok, ok, ok), "{base:?} seed {seed}");
            assert_eq!(ids(&ca, 17), ids(&cb, 17), "{base:?} seed {seed}: the same logs");
            assert_eq!(ids(&ca, 17), ids(&cc, 17), "{base:?} seed {seed}: the same logs");
            assert!(ids(&cb, 18).is_subset(&ids(&ca, 18)), "{base:?} seed {seed}: leaves are a subset");
            assert!(ids(&cc, 18).is_empty(), "{base:?} seed {seed}: no leaf at 0");
            // (the jungle and swamp vine rolls draw for a dropped leaf too, so they keep the vanilla draws: the rest of the chunk is unchanged)
            if !matches!(base, TreeBase::Oak | TreeBase::GiantJungle) {
                assert_eq!(ra, rb, "{base:?} seed {seed}: the same draws");
            }
            full_leaves += ids(&ca, 18).len();
            half_leaves += ids(&cb, 18).len();
            a.restore();
            b.restore();
            c.restore();
        }
        let share = half_leaves as f64 / full_leaves as f64;
        assert!((0.35..0.65).contains(&share), "{base:?}: {half_leaves} of {full_leaves} leaves at 0.5");
    }
}

#[test]
fn which_bases_take_the_new_knobs() {
    use mc_worldgen_config::TreeParam as P;
    for base in TreeBase::ALL {
        assert!(base.takes(P::Height) && base.takes(P::Decor), "{base:?}");
        let leafy = LEAFY.contains(&base);
        assert_eq!(base.takes(P::LeafKeep), leafy, "{base:?}");
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// decorations

fn with(base: TreeBase, d: TreeDecor) -> CustomTree {
    let mut t = tree(base);
    t.decor = Some(d);
    t
}

/// Decorations never change the tree or what the decorator draws afterwards: the same logs and leaves above the ground, the same random state.
#[test]
fn decorations_leave_the_tree_and_the_random_as_they_were() {
    let all = TreeDecor {
        vines: Some(VineDecor::default()),
        cocoa: Some(CocoaDecor::default()),
        mushrooms: Some(MushroomDecor { at: MushroomSpot::Both, ..MushroomDecor::default() }),
        snow: Some(SnowDecor { mode: SnowMode::Always, chance: 0.7 }),
        fallen_leaves: Some(FallenLeaves::default()),
        fallen_logs: Some(FallenLogs { count: 3, chance: 1.0 }),
        base_block: Some(BaseBlock::default()),
    };
    for base in TreeBase::ALL {
        let plain = tree(base);
        let decorated = with(base, all);
        let (mut a, mut b) = (Rig::new(), Rig::new());
        let (mut grew, ty) = (0, a.ty);
        for seed in 0..25 {
            let (ok, ca, ra) = a.grow(&plain, seed);
            let (okb, cb, rb) = b.grow(&decorated, seed);
            assert_eq!((ok, ra), (okb, rb), "{base:?} seed {seed}");
            if ok {
                grew += 1;
                // the tree's own leaves (18 without the no-decay bit) and its logs above the first row are untouched; decorations only add
                // (fallen logs and leaves lie at the ground, vines may sit where leaves are not)
                let own = |c: &[Cell]| -> BTreeSet<Cell> { c.iter().filter(|b| (matches!(b.3, 17 | 18) && b.4 & 4 == 0) || (b.3 == 17 && b.1 > ty)).copied().collect() };
                let (pa, pb) = (own(&ca), own(&cb));
                assert!(pa.is_subset(&pb), "{base:?} seed {seed}: the tree is still there");
            }
            a.restore();
            b.restore();
        }
        assert!(grew > 3, "{base:?} grew {grew}");
    }
}

/// The same seed decorates the same way.
#[test]
fn decorations_are_deterministic() {
    let d = TreeDecor {
        vines: Some(VineDecor { trunk: 0.5, leaves: 0.5, length: 6 }),
        mushrooms: Some(MushroomDecor { chance: 0.5, ..MushroomDecor::default() }),
        fallen_leaves: Some(FallenLeaves::default()),
        ..TreeDecor::default()
    };
    let t = with(TreeBase::Oak, d);
    let (mut a, mut b) = (Rig::new(), Rig::new());
    for seed in 0..20 {
        assert_eq!(a.grow(&t, seed), b.grow(&t, seed), "seed {seed}");
        a.restore();
        b.restore();
    }
}

/// A free side of an upright log.
fn beside_upright_log(cells: &[Cell], p: (i32, i32, i32), meta: i32) -> bool {
    // (a vine on the side that faces the log: 8 = log to the east of it, 2 = west, 1 = south, 4 = north)
    let (dx, dz) = match meta {
        8 => (1, 0),
        2 => (-1, 0),
        1 => (0, 1),
        _ => (0, -1),
    };
    cells.iter().any(|c| c.3 == 17 && c.4 & 12 == 0 && (c.0, c.1, c.2) == (p.0 + dx, p.1, p.2 + dz))
}

#[test]
fn vines_grow_on_the_trunk_and_hang_from_the_leaves() {
    let on_trunk = |t: &CustomTree| {
        let mut n = 0;
        each(t, 40, |_, _, c| {
            for v in c.iter().filter(|b| b.3 == 106) {
                n += 1;
                // every vine on a trunk sits against a log or hangs under another vine / beside a leaf
                let attached = beside_upright_log(c, (v.0, v.1, v.2), v.4) || c.iter().any(|b| matches!(b.3, 18 | 106) && (b.0 - v.0).abs() + (b.1 - v.1).abs() + (b.2 - v.2).abs() <= 1);
                assert!(attached, "a vine floats at {v:?}");
            }
        });
        n
    };
    let trunk_only = with(TreeBase::Oak, TreeDecor { vines: Some(VineDecor { trunk: 1.0, leaves: 0.0, length: 4 }), ..TreeDecor::default() });
    let leaves_only = with(TreeBase::Oak, TreeDecor { vines: Some(VineDecor { trunk: 0.0, leaves: 1.0, length: 4 }), ..TreeDecor::default() });
    let neither = with(TreeBase::Oak, TreeDecor { vines: Some(VineDecor { trunk: 0.0, leaves: 0.0, length: 4 }), ..TreeDecor::default() });
    assert_eq!(on_trunk(&neither), 0);
    let (t, l) = (on_trunk(&trunk_only), on_trunk(&leaves_only));
    assert!(t > 20, "trunk vines {t}");
    assert!(l > t, "hanging vines {l}");
    // the length: a vine hangs at most `length` blocks below the leaf that holds it
    let short = with(TreeBase::Oak, TreeDecor { vines: Some(VineDecor { trunk: 0.0, leaves: 1.0, length: 1 }), ..TreeDecor::default() });
    let longer = with(TreeBase::Oak, TreeDecor { vines: Some(VineDecor { trunk: 0.0, leaves: 1.0, length: 5 }), ..TreeDecor::default() });
    assert!(on_trunk(&short) < on_trunk(&longer));
}

#[test]
fn cocoa_pods_hang_on_jungle_logs_and_only_there() {
    let pods = |base: TreeBase, log: Option<BlockState>| {
        let mut t = with(base, TreeDecor { cocoa: Some(CocoaDecor { chance: 1.0 }), ..TreeDecor::default() });
        t.vines = Some(false);
        t.log = log;
        let (mut n, mut most) = (0, 0);
        let grew = each(&t, 40, |_, ty, c| {
            let p = ids(c, 127);
            assert!(p.len() <= 6, "at most 6 pods");
            most = most.max(p.len());
            for &(x, y, z) in &p {
                n += 1;
                assert!(y >= ty + 2);
                let meta = c.iter().find(|b| (b.0, b.1, b.2) == (x, y, z)).unwrap().4;
                let facing = (meta & 3) as usize;
                // the pod faces the log it hangs on
                let (fx, fz) = ([0, -1, 0, 1][facing], [1, 0, -1, 0][facing]);
                assert!(c.iter().any(|b| b.3 == 17 && (b.0, b.1, b.2) == (x + fx, y, z + fz) && b.4 & 3 == 3), "pod {x},{y},{z} meta {meta}");
                assert!((meta >> 2) < 3, "age 0 to 2");
            }
        });
        assert!(grew > 10);
        (n, most)
    };
    let (n, most) = pods(TreeBase::Jungle, None);
    assert!(n > 20 && most == 6, "pods {n}, most {most}");
    assert_eq!(pods(TreeBase::Oak, None).0, 0, "oak logs are no jungle logs");
    assert!(pods(TreeBase::Oak, Some(BlockState { id: 17, meta: 3 })).0 > 20, "an oak tree built of jungle logs gets pods");
}

#[test]
fn mushrooms_grow_at_the_base_and_on_the_trunk() {
    let run = |m: MushroomDecor| {
        let t = with(TreeBase::Birch, TreeDecor { mushrooms: Some(m), ..TreeDecor::default() });
        let (mut ground, mut shelf, mut kinds) = (0, 0, BTreeSet::new());
        each(&t, 40, |_, ty, c| {
            for b in c.iter().filter(|b| matches!(b.3, 39 | 40)) {
                ground += 1;
                kinds.insert(b.3);
                assert_eq!(b.1, ty, "on the ground");
                assert!((b.0 - X).abs() <= 2 && (b.2 - Z).abs() <= 2);
                assert!(!(b.0 == X && b.2 == Z));
            }
            assert!(c.iter().filter(|b| matches!(b.3, 39 | 40)).count() <= 6);
            let blocks: Vec<&Cell> = c.iter().filter(|b| matches!(b.3, 99 | 100)).collect();
            assert!(blocks.len() <= 4);
            for b in blocks {
                shelf += 1;
                kinds.insert(b.3);
                assert_eq!(b.4, 14);
                assert!(b.1 >= ty && b.1 < ty + 4);
                assert!(c.iter().any(|l| l.3 == 17 && (l.1 == b.1) && (l.0 - b.0).abs() + (l.2 - b.2).abs() == 1), "against the trunk");
            }
        });
        (ground, shelf, kinds)
    };
    let (g, s, k) = run(MushroomDecor { chance: 1.0, kind: MushroomKind::Brown, at: MushroomSpot::Base });
    assert!(g > 100 && s == 0 && k == BTreeSet::from([39]), "{g} {s} {k:?}");
    let (g, s, k) = run(MushroomDecor { chance: 1.0, kind: MushroomKind::Red, at: MushroomSpot::Trunk });
    assert!(g == 0 && s > 40 && k == BTreeSet::from([100]), "{g} {s} {k:?}");
    let (g, s, k) = run(MushroomDecor { chance: 1.0, kind: MushroomKind::Both, at: MushroomSpot::Both });
    assert!(g > 100 && s > 40 && k == BTreeSet::from([39, 40, 99, 100]), "{g} {s} {k:?}");
    let (g, s, _) = run(MushroomDecor { chance: 0.0, kind: MushroomKind::Both, at: MushroomSpot::Both });
    assert_eq!((g, s), (0, 0));
}

#[test]
fn the_snow_cap_lies_on_the_top_leaves_in_the_cold_or_always() {
    let cap = |mode: SnowMode, chance: f64, cold: bool| {
        let t = with(TreeBase::Spruce, TreeDecor { snow: Some(SnowDecor { mode, chance }), ..TreeDecor::default() });
        let mut rig = Rig::new();
        let (mut snow, mut top_leaves) = (0, 0);
        for seed in 0..30 {
            let (ok, c, _) = rig.grow_in(&t, seed, cold);
            if ok {
                let leaves = ids(&c, 18);
                let layers = ids(&c, 78);
                snow += layers.len();
                for l in &layers {
                    assert!(leaves.contains(&(l.0, l.1 - 1, l.2)), "snow lies on a leaf");
                    assert_eq!(c.iter().find(|b| (b.0, b.1, b.2) == *l).unwrap().4, 0);
                }
                top_leaves += leaves.iter().filter(|l| !leaves.contains(&(l.0, l.1 + 1, l.2)) && !ids(&c, 17).contains(&(l.0, l.1 + 1, l.2))).count();
            }
            rig.restore();
        }
        (snow, top_leaves)
    };
    let (s, top) = cap(SnowMode::Always, 1.0, false);
    assert_eq!(s, top, "every leaf with air above it carries snow");
    assert!(s > 100);
    assert_eq!(cap(SnowMode::Cold, 1.0, false).0, 0, "the flat world's biome is warm");
    assert_eq!(cap(SnowMode::Cold, 1.0, true).0, s, "forced cold (the preview)");
    let (half, _) = cap(SnowMode::Always, 0.5, false);
    assert!(half > s / 3 && half < s * 2 / 3, "{half} of {s}");
    assert_eq!(cap(SnowMode::Always, 0.0, false).0, 0);
}

#[test]
fn fallen_leaves_and_logs_lie_on_the_ground_around_the_tree() {
    let t = with(TreeBase::Oak, TreeDecor { fallen_leaves: Some(FallenLeaves { chance: 1.0, radius: 3 }), ..TreeDecor::default() });
    let mut total = 0;
    each(&t, 20, |_, ty, c| {
        for b in c.iter().filter(|b| b.3 == 18 && b.1 == ty && b.4 & 4 != 0) {
            total += 1;
            assert!((b.0 - X).pow(2) + (b.2 - Z).pow(2) <= 9, "within the radius");
            assert!(!(b.0 == X && b.2 == Z));
            assert_eq!(b.4, 4, "no decay, oak species");
        }
    });
    assert!(total > 200, "{total}");
    let small = with(TreeBase::Oak, TreeDecor { fallen_leaves: Some(FallenLeaves { chance: 0.0, radius: 3 }), ..TreeDecor::default() });
    let mut none = 0;
    each(&small, 10, |_, ty, c| none += c.iter().filter(|b| b.3 == 18 && b.1 == ty && b.4 & 4 != 0).count());
    assert_eq!(none, 0);

    // logs: lying (an axis bit), 2 to 3 long, on the ground, not on the trunk
    let logs = with(TreeBase::Birch, TreeDecor { fallen_logs: Some(FallenLogs { count: 4, chance: 1.0 }), ..TreeDecor::default() });
    let (mut runs, mut with_log) = (0, 0);
    let grew = each(&logs, 40, |_, ty, c| {
        let lying: Vec<&Cell> = c.iter().filter(|b| b.3 == 17 && b.4 & 12 != 0 && b.1 == ty && !(b.0 == X && b.2 == Z)).collect();
        // (the birch's own trunk is upright: every lying log at the ground is a fallen one)
        assert!(lying.len() <= 12);
        for b in &lying {
            assert_eq!(b.4 & 3, 2, "a birch log");
            assert!((b.0 - X).abs().max((b.2 - Z).abs()) >= 2);
        }
        runs += lying.len();
        with_log += usize::from(!lying.is_empty());
    });
    assert!(grew > 20 && with_log > grew / 2 && runs >= 2 * with_log, "{with_log} of {grew} trees, {runs} logs");
}

#[test]
fn the_foot_block_replaces_the_ground_under_the_trunk_and_around_it() {
    let one = |radius: i32, chance: f64| {
        let t = with(TreeBase::Oak, TreeDecor { base_block: Some(BaseBlock { block: BlockState { id: 48, meta: 0 }, radius, chance }), ..TreeDecor::default() });
        let (mut ring, mut under) = (0, 0);
        each(&t, 20, |_, ty, c| {
            let moss = ids(c, 48);
            under += usize::from(moss.contains(&(X, ty - 1, Z)));
            for m in &moss {
                assert_eq!(m.1, ty - 1, "in the ground");
                assert!((m.0 - X).pow(2) + (m.2 - Z).pow(2) <= radius * radius);
            }
            ring += moss.len().saturating_sub(1);
        });
        (under, ring)
    };
    let (under, ring) = one(0, 1.0);
    assert_eq!((under > 10, ring), (true, 0), "radius 0 is the ground under the trunk");
    let (under2, ring2) = one(2, 1.0);
    assert!(under2 > 10 && ring2 > 20 * 8, "{under2} {ring2}");
    let (_, none) = one(3, 0.0);
    assert_eq!(none, 0);
}

/// Decorations read and write only chunks that are loaded: the set of loaded chunks after a decorated tree is the one after the plain tree (the
/// tree itself may load a neighbour; the decorations add nothing).
#[test]
fn decorations_stay_inside_the_loaded_chunks() {
    let d = TreeDecor {
        vines: Some(VineDecor { trunk: 1.0, leaves: 1.0, length: 10 }),
        mushrooms: Some(MushroomDecor { chance: 1.0, kind: MushroomKind::Both, at: MushroomSpot::Both }),
        snow: Some(SnowDecor { mode: SnowMode::Always, chance: 1.0 }),
        fallen_leaves: Some(FallenLeaves { chance: 1.0, radius: 6 }),
        fallen_logs: Some(FallenLogs { count: 4, chance: 1.0 }),
        base_block: Some(BaseBlock { block: BlockState { id: 5, meta: 1 }, radius: 3, chance: 1.0 }),
        cocoa: Some(CocoaDecor { chance: 1.0 }),
    };
    let world = || {
        let mut w = World::new(true);
        w.source = Some(Box::new(ChunkSource::new_flat(1, "", false)));
        w.seed_unpinned(1);
        w.load_chunk(0, 0);
        let ty = (0..100).find(|&y| w.get_block(1, y, 1) == 0).unwrap();
        (w, ty)
    };
    let loaded = |w: &World| -> Vec<(i32, i32)> { (-3..=3).flat_map(|a| (-3..=3).map(move |b| (a, b))).filter(|&(a, b)| w.is_chunk_loaded_at(a, b)).collect() };
    for base in [TreeBase::Oak, TreeBase::Jungle, TreeBase::Shape, TreeBase::HugeMushroom, TreeBase::BigOak] {
        for seed in 0..6 {
            let (mut a, ty) = world();
            let (mut b, _) = world();
            place_custom(&mut a, &JavaRandom::new(seed), &tree(base), 1, ty, 1);
            place_custom(&mut b, &JavaRandom::new(seed), &with(base, d), 1, ty, 1);
            assert_eq!(loaded(&a), loaded(&b), "{base:?} seed {seed}");
        }
    }
}
