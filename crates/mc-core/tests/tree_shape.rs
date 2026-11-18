//! The free-form tree base (`TreeBase::Shape`): every trunk, canopy and root style grows logs and leaves, the same seed grows the same tree, the
//! size cap holds, and a tree without clear space (or on bad ground) does not grow.

#![allow(clippy::field_reassign_with_default)]

use mc_core::tree_custom::place_custom;
use mc_core::tree_shape::{plan, Need};
use mc_core::world::{ChunkSource, World};
use mc_jvm::JavaRandom;
use mc_worldgen_config::{CanopyShape, CustomTree, RootStyle, TreeBase, TreeShape, TrunkStyle, MAX_SHAPE_HEIGHT, MAX_SHAPE_REACH};

const X: i32 = 8;
const Z: i32 = 8;
const R: i32 = 14;
const H: i32 = 100;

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
                    if id != self.col[y as usize] {
                        v.push((x, y, z, id, self.w.get_block_metadata(x, y, z)));
                    }
                }
            }
        }
        v
    }

    fn restore(&mut self, cells: &[Cell]) {
        for &(x, y, z, ..) in cells {
            self.w.set_block_with_metadata(x, y, z, self.col[y as usize], 0, 2);
        }
        // (the dirt under a trunk and the roots that dug into the ground: put the whole column back)
        for x in X - R..=X + R {
            for z in Z - R..=Z + R {
                for y in 0..self.ty {
                    if self.w.get_block(x, y, z) != self.col[y as usize] {
                        self.w.set_block_with_metadata(x, y, z, self.col[y as usize], 0, 2);
                    }
                }
            }
        }
    }

    fn grow(&mut self, tree: &CustomTree, seed: i64) -> (bool, Vec<Cell>) {
        let r = JavaRandom::new(seed * 7919 + 5);
        let ok = place_custom(&mut self.w, &r, tree, X, self.ty, Z);
        (ok, self.diff())
    }
}

fn tree(shape: TreeShape) -> CustomTree {
    let mut t = CustomTree::new("s", TreeBase::Shape);
    t.shape = Some(shape);
    t
}

fn count(cells: &[Cell], id: i32) -> usize {
    cells.iter().filter(|c| c.3 == id).count()
}

/// Grows `n` seeds of `t`; each grown tree's cells go to `f`. Returns how many grew.
fn each(t: &CustomTree, n: i64, mut f: impl FnMut(i64, &[Cell])) -> usize {
    let mut rig = Rig::new();
    let mut grew = 0;
    for seed in 0..n {
        let (ok, cells) = rig.grow(t, seed);
        if ok {
            grew += 1;
            f(seed, &cells);
        }
        rig.restore(&cells);
        assert!(rig.diff().is_empty(), "restored");
    }
    grew
}

fn kinds() -> Vec<(String, TreeShape)> {
    let mut out = Vec::new();
    for style in TrunkStyle::ALL {
        for thick in [1, 2] {
            let mut s = TreeShape::default();
            s.trunk.style = style;
            s.trunk.thickness = thick;
            s.trunk.random_lean = if style == TrunkStyle::Straight { 10 } else { 0 };
            s.branches.count = [2, 4];
            out.push((format!("trunk {style:?} x{thick}"), s));
        }
    }
    for shape in CanopyShape::ALL {
        let mut s = TreeShape::default();
        s.canopy.shape = shape;
        s.canopy.radius = [3, 4];
        s.canopy.height = 5;
        s.canopy.density = 0.8;
        s.branches.count = [2, 3];
        s.canopy.at_branch_ends = true;
        out.push((format!("canopy {shape:?}"), s));
    }
    for roots in RootStyle::ALL {
        let mut s = TreeShape::default();
        s.roots = roots;
        out.push((format!("roots {roots:?}"), s));
    }
    out
}

#[test]
fn every_style_grows_logs_and_leaves_and_the_same_seed_grows_the_same_tree() {
    for (name, shape) in kinds() {
        let t = tree(shape);
        let mut first: Vec<Vec<Cell>> = Vec::new();
        let grew = each(&t, 12, |_, c| {
            assert!(count(c, 17) >= 3, "{name}: logs");
            assert!(count(c, 18) >= 1, "{name}: leaves");
            first.push(c.to_vec());
        });
        assert!(grew >= 10, "{name}: grew {grew} of 12");
        let mut again: Vec<Vec<Cell>> = Vec::new();
        each(&t, 12, |_, c| again.push(c.to_vec()));
        assert_eq!(first, again, "{name}: deterministic");
        assert!(first.windows(2).any(|w| w[0] != w[1]), "{name}: seeds differ");
    }
}

#[test]
fn the_default_shape_is_a_round_oak() {
    let t = CustomTree::new("s", TreeBase::Shape);
    let mut heights = (99, 0);
    each(&t, 30, |_, c| {
        let trunk = c.iter().filter(|b| b.3 == 17 && b.0 == X && b.2 == Z).count() as i32;
        assert!((5..=8).contains(&trunk), "{trunk}");
        heights = (heights.0.min(trunk), heights.1.max(trunk));
        // straight trunk logs stand up
        assert!(c.iter().filter(|b| b.3 == 17).all(|b| b.4 == 0));
        let leaf_xs: Vec<i32> = c.iter().filter(|b| b.3 == 18).map(|b| b.0).collect();
        let (lo, hi) = (*leaf_xs.iter().min().unwrap(), *leaf_xs.iter().max().unwrap());
        assert!(hi - lo <= 6 && lo >= X - 3 && hi <= X + 3, "leaves {lo}..{hi}");
    });
    assert!(heights.0 <= 6 && heights.1 >= 7, "{heights:?}");
}

#[test]
fn a_thick_trunk_is_two_by_two_and_branches_lie_along_their_line() {
    let mut s = TreeShape::default();
    s.trunk.thickness = 2;
    s.branches.count = [4, 4];
    s.branches.length = [4, 6];
    s.branches.angle = 10;
    let t = tree(s);
    let mut lying = 0;
    each(&t, 20, |_, c| {
        for dx in 0..2 {
            for dz in 0..2 {
                assert!(c.iter().any(|b| b.3 == 17 && b.0 == X + dx && b.2 == Z + dz), "foot cell {dx},{dz}");
            }
        }
        lying += c.iter().filter(|b| b.3 == 17 && (b.4 == 4 || b.4 == 8)).count();
    });
    assert!(lying > 20, "branch logs along x or z: {lying}");
}

#[test]
fn the_other_blocks_are_the_trees_own() {
    let mut t = tree(TreeShape::default());
    t.log = Some(mc_worldgen_config::BlockState { id: 5, meta: 1 });
    t.leaves = Some(mc_worldgen_config::BlockState { id: 18, meta: 2 });
    each(&t, 8, |_, c| {
        assert_eq!(count(c, 17), 0);
        assert!(count(c, 5) >= 5);
        assert!(c.iter().filter(|b| b.3 == 5).all(|b| b.4 == 1), "planks keep their metadata");
        assert!(c.iter().filter(|b| b.3 == 18).all(|b| b.4 & 3 == 2));
    });
}

#[test]
fn a_big_canopy_keeps_its_far_leaves_from_decaying() {
    let mut s = TreeShape::default();
    s.canopy.shape = CanopyShape::Sphere;
    s.canopy.radius = [8, 8];
    s.canopy.height = 12;
    let p = plan(&s, &JavaRandom::new(3), 8);
    assert!(p.leaves.values().any(|&keep| keep), "far leaves are permanent");
    assert!(p.leaves.values().any(|&keep| !keep), "near leaves are ordinary");
    // a small oak needs none
    let p = plan(&TreeShape::default(), &JavaRandom::new(3), 6);
    assert!(p.leaves.values().all(|&keep| !keep));
}

#[test]
fn the_size_cap_holds_for_the_biggest_tree_a_config_may_ask_for() {
    let mut s = TreeShape::default();
    s.trunk.style = TrunkStyle::Forked;
    s.trunk.thickness = 2;
    s.trunk.lean_angle = 60;
    s.trunk.tops = 3;
    s.trunk.random_lean = 30;
    s.branches.count = [12, 12];
    s.branches.length = [10, 10];
    s.branches.angle = 0;
    s.canopy.radius = [8, 8];
    s.canopy.height = 16;
    s.canopy.at_branch_ends = true;
    s.roots = RootStyle::Exposed;
    assert!(s.problems().is_empty(), "{:?}", s.problems());
    for seed in 0..40 {
        let p = plan(&s, &JavaRandom::new(seed), MAX_SHAPE_HEIGHT + 20);
        assert!(p.max_reach() <= MAX_SHAPE_REACH, "reach {}", p.max_reach());
        assert!(p.max_dy() <= MAX_SHAPE_HEIGHT + 24, "height {}", p.max_dy());
        assert!(p.logs.keys().all(|c| c.1 >= -3));
    }
    // and in the world: nothing lies beyond the reach
    let mut t = tree(s);
    t.height = Some([32, 32]);
    let grew = each(&t, 6, |_, c| {
        assert!(c.iter().all(|b| (b.0 - X).abs() <= MAX_SHAPE_REACH + 1 && (b.2 - Z).abs() <= MAX_SHAPE_REACH + 1));
        assert!(c.iter().filter(|b| b.3 == 17 && b.0 == X && b.2 == Z).count() >= 10);
    });
    assert!(grew >= 1, "the giant grew");
}

#[test]
fn a_tree_needs_clear_space_and_the_right_ground() {
    let t = tree(TreeShape::default());
    let mut rig = Rig::new();
    // a stone block in the trunk's way: no tree, and nothing changed
    rig.w.set_block_with_metadata(X, rig.ty + 3, Z, 1, 0, 2);
    let r = JavaRandom::new(1);
    assert!(!place_custom(&mut rig.w, &r, &t, X, rig.ty, Z));
    assert_eq!(rig.diff().len(), 1);
    rig.w.set_block_with_metadata(X, rig.ty + 3, Z, 0, 0, 2);
    // stone ground
    rig.w.set_block_with_metadata(X, rig.ty - 1, Z, 1, 0, 2);
    assert!(!place_custom(&mut rig.w, &r, &t, X, rig.ty, Z));
    assert_eq!(rig.diff().len(), 1);
    // water ground
    rig.w.set_block_with_metadata(X, rig.ty - 1, Z, 9, 0, 2);
    assert!(!place_custom(&mut rig.w, &r, &t, X, rig.ty, Z));
    rig.w.set_block_with_metadata(X, rig.ty - 1, Z, 2, 0, 2);
    // a soil list names other ground
    let mut sand = t.clone();
    sand.soil = vec![12];
    assert!(!place_custom(&mut rig.w, &r, &sand, X, rig.ty, Z));
    rig.w.set_block_with_metadata(X, rig.ty - 1, Z, 12, 0, 2);
    assert!(place_custom(&mut rig.w, &r, &sand, X, rig.ty, Z));
    assert_eq!(rig.w.get_block(X, rig.ty - 1, Z), 12, "a soil list keeps the ground");
    // a branch that meets a wall is cut short but the tree grows
    let mut s = TreeShape::default();
    s.branches.count = [6, 6];
    s.branches.length = [8, 8];
    s.branches.angle = 0;
    let wide = tree(s);
    let mut rig = Rig::new();
    for y in rig.ty..rig.ty + 12 {
        for x in X - 5..=X + 5 {
            for z in [Z - 5, Z + 5] {
                rig.put_stone(x, y, z);
            }
        }
        for z in Z - 5..=Z + 5 {
            for x in [X - 5, X + 5] {
                rig.put_stone(x, y, z);
            }
        }
    }
    assert!(place_custom(&mut rig.w, &JavaRandom::new(4), &wide, X, rig.ty, Z));
    assert!(rig.diff().iter().all(|b| b.3 == 1 || (b.0 - X).abs() < 5 && (b.2 - Z).abs() < 5 || b.1 < rig.ty), "nothing grew through the wall");
}

impl Rig {
    fn put_stone(&mut self, x: i32, y: i32, z: i32) {
        self.w.set_block_with_metadata(x, y, z, 1, 0, 2);
    }
}

#[test]
fn roots_dig_into_the_ground_and_flare_over_it() {
    let mut s = TreeShape::default();
    s.roots = RootStyle::Exposed;
    let mut dug = 0;
    each(&tree(s), 20, |_, c| {
        dug += c.iter().filter(|b| b.3 == 17 && b.1 < 4).count();
    });
    let rig = Rig::new();
    assert!(dug > 20, "root logs in or on the ground: {dug}");
    let mut f = TreeShape::default();
    f.roots = RootStyle::Flare;
    let ty = rig.ty;
    let mut flare = 0;
    each(&tree(f), 20, |_, c| {
        flare += c.iter().filter(|b| b.3 == 17 && b.1 == ty && (b.0 != X || b.2 != Z)).count();
    });
    assert!(flare > 20, "flare logs round the foot: {flare}");
}

#[test]
fn the_plan_marks_trunk_cells_as_clear_only_and_roots_as_supported() {
    let mut s = TreeShape::default();
    s.roots = RootStyle::Exposed;
    let p = plan(&s, &JavaRandom::new(9), 6);
    for c in &p.trunk {
        assert_eq!(p.logs[c].1, Need::Clear);
    }
    assert!(p.logs.values().any(|v| v.1 == Need::Dig));
}

#[test]
fn a_shape_tree_without_its_shape_grows_from_the_frozen_v1_table() {
    // (the validator refuses such a tree; an old file that has one still grows the tree it always did)
    let bare = CustomTree::new("s", TreeBase::Shape);
    let frozen = tree(TreeShape::frozen_v1());
    let (mut a, mut b) = (Vec::new(), Vec::new());
    each(&bare, 8, |_, c| a.push(c.to_vec()));
    each(&frozen, 8, |_, c| b.push(c.to_vec()));
    assert!(!a.is_empty());
    assert_eq!(a, b);
}

#[test]
fn oak_leaves_with_a_foreign_log_never_decay() {
    // the decay rule only counts LOG 17: without the no-decay bit the whole canopy would fall at the first leaf update
    for base in [TreeBase::Shape, TreeBase::Oak] {
        let mut t = CustomTree::new("s", base);
        t.log = Some(mc_worldgen_config::BlockState { id: 162, meta: 0 });
        let grew = each(&t, 6, |_, c| {
            assert!(count(c, 18) > 4, "{base:?}: leaves grew");
            assert!(c.iter().filter(|b| b.3 == 18).all(|b| b.4 & 4 != 0), "{base:?}: every leaf is persistent");
        });
        assert!(grew > 0, "{base:?}: nothing grew");
    }
    // the plain oak (LOG + LEAVES) keeps vanilla's leaves: some are ordinary
    let t = CustomTree::new("s", TreeBase::Oak);
    each(&t, 4, |_, c| assert!(c.iter().filter(|b| b.3 == 18).any(|b| b.4 & 4 == 0)));
}
