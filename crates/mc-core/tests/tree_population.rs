//! Custom trees inside a population (audit 2026-11-17, #1 #2 #9 #10 #17): a tree whose foot lies where a population puts it (8 to 23 blocks
//! into the 2 x 2 chunks it has loaded) grows and is decorated the same whether or not the chunks around it are loaded, and never loads or
//! touches one of them, so a world grows the same trees whichever way it was explored. A Shape tree's leaves without the no-decay bit all
//! have a placed log within reach, and the metadata bits go only on leaf and log blocks.

#![allow(clippy::field_reassign_with_default)]

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use mc_core::tree_custom::place_custom;
use mc_core::world::{ChunkSource, World};
use mc_jvm::JavaRandom;
use mc_worldgen_config::{
    BaseBlock, BlockState, CanopyShape, CocoaDecor, CustomTree, FallenLeaves, FallenLogs, MushroomDecor, MushroomKind, MushroomSpot, RootStyle, SnowDecor, SnowMode, TreeBase, TreeDecor,
    TreeShape, TrunkStyle, VineDecor,
};

/// The rows looked at (the flat ground is at 4, the tallest tree 32 logs and a canopy).
const H: i32 = 100;

type Block = (i32, i32, i32, i32, i32);

fn world(chunks: std::ops::RangeInclusive<i32>) -> World {
    let mut w = World::new(true);
    w.source = Some(Box::new(ChunkSource::new_flat(1, "", false)));
    w.seed_unpinned(1);
    for cx in chunks.clone() {
        for cz in chunks.clone() {
            w.load_chunk(cx, cz);
        }
    }
    w
}

/// Every block of the square `lo..hi` (x and z), rows 0 to H.
fn blocks(w: &mut World, lo: i32, hi: i32) -> Vec<Block> {
    let mut v = Vec::with_capacity(((hi - lo) * (hi - lo) * (H + 1)) as usize);
    for x in lo..hi {
        for z in lo..hi {
            for y in 0..=H {
                v.push((x, y, z, w.get_block(x, y, z), w.get_block_metadata(x, y, z)));
            }
        }
    }
    v
}

fn loaded(w: &World) -> BTreeSet<(i32, i32)> {
    (-3..=4).flat_map(|a| (-3..=4).map(move |b| (a, b))).filter(|&(a, b)| w.is_chunk_loaded_at(a, b)).collect()
}

fn every_decoration() -> TreeDecor {
    TreeDecor {
        vines: Some(VineDecor { trunk: 1.0, leaves: 1.0, length: 10 }),
        mushrooms: Some(MushroomDecor { chance: 1.0, kind: MushroomKind::Both, at: MushroomSpot::Both }),
        snow: Some(SnowDecor { mode: SnowMode::Always, chance: 1.0 }),
        fallen_leaves: Some(FallenLeaves { chance: 1.0, radius: 6 }),
        fallen_logs: Some(FallenLogs { count: 4, chance: 1.0 }),
        base_block: Some(BaseBlock { block: BlockState { id: 48, meta: 0 }, radius: 3, chance: 1.0 }),
        cocoa: Some(CocoaDecor { chance: 1.0 }),
    }
}

/// The biggest Shape tree a config may ask for.
fn biggest() -> TreeShape {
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
    s.canopy.shape = CanopyShape::Droopy;
    s.roots = RootStyle::Exposed;
    s
}

/// A population of chunk (0, 0) has chunks (0..=1, 0..=1) loaded and puts a tree's foot at 8..=23: the tree (and its decorations) is the
/// same in a world where only those four chunks exist and in one where every chunk around is loaded, nothing outside the square changes,
/// and no chunk gets loaded.
#[test]
fn a_tree_in_a_population_grows_the_same_whatever_else_is_loaded() {
    let mut shape = CustomTree::new("big", TreeBase::Shape);
    shape.shape = Some(biggest());
    shape.height = Some([20, 32]);
    shape.decor = Some(every_decoration());
    let mut jungle = CustomTree::new("j", TreeBase::Jungle);
    jungle.decor = Some(every_decoration());
    let square: BTreeSet<(i32, i32)> = [(0, 0), (0, 1), (1, 0), (1, 1)].into_iter().collect();
    let mut grew = 0;
    for t in [&shape, &jungle] {
        for (fx, fz) in [(8, 8), (23, 23), (8, 23), (23, 8), (15, 16)] {
            for seed in 0..4 {
                let mut a = world(0..=1);
                let mut b = world(-1..=2);
                assert_eq!(loaded(&a), square);
                let ty = (0..H).find(|&y| a.get_block(fx, y, fz) == 0).expect("air above the ground");
                let outside_before: Vec<Block> = blocks(&mut b, -8, 40).into_iter().filter(|c| !(0..32).contains(&c.0) || !(0..32).contains(&c.2)).collect();
                let ga = place_custom(&mut a, &JavaRandom::new(seed), t, fx, ty, fz);
                let gb = place_custom(&mut b, &JavaRandom::new(seed), t, fx, ty, fz);
                let what = format!("{:?} foot ({fx}, {fz}) seed {seed}", t.base);
                assert_eq!(ga, gb, "{what}");
                grew += usize::from(ga);
                assert_eq!(loaded(&a), square, "{what}: no chunk was loaded");
                assert!(blocks(&mut a, 0, 32) == blocks(&mut b, 0, 32), "{what}: the same blocks");
                let outside_after: Vec<Block> = blocks(&mut b, -8, 40).into_iter().filter(|c| !(0..32).contains(&c.0) || !(0..32).contains(&c.2)).collect();
                assert!(outside_before == outside_after, "{what}: nothing outside the population's square changed");
            }
        }
    }
    assert!(grew >= 20, "{grew} trees grew");
}

/// Every leaf without the no-decay bit is held: a log within 3 steps through leaves (else a neighbour update would decay it).
fn unheld_leaves(cells: &BTreeMap<(i32, i32, i32), (i32, i32)>, log: i32, leaf: i32) -> Vec<(i32, i32, i32)> {
    let mut dist: BTreeMap<(i32, i32, i32), i32> = BTreeMap::new();
    let mut q: VecDeque<(i32, i32, i32)> = VecDeque::new();
    for (p, &(id, _)) in cells {
        if id == log {
            dist.insert(*p, 0);
            q.push_back(*p);
        }
    }
    while let Some(p) = q.pop_front() {
        let d = dist[&p];
        if d >= 3 {
            continue;
        }
        for n in [(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)] {
            let r = (p.0 + n.0, p.1 + n.1, p.2 + n.2);
            if cells.get(&r).is_some_and(|c| c.0 == leaf) && !dist.contains_key(&r) {
                dist.insert(r, d + 1);
                q.push_back(r);
            }
        }
    }
    cells.iter().filter(|(p, c)| c.0 == leaf && c.1 & 4 == 0 && !dist.contains_key(p)).map(|(p, _)| *p).collect()
}

/// Branches cut short by a wall hold no leaves up: the no-decay bit counts only the logs that were placed.
#[test]
fn leaves_by_a_cut_branch_keep_the_no_decay_bit() {
    let mut s = TreeShape::default();
    s.branches.count = [8, 8];
    s.branches.length = [7, 7];
    s.branches.angle = 10;
    s.canopy.radius = [3, 3];
    s.canopy.height = 4;
    s.canopy.at_branch_ends = true;
    let mut t = CustomTree::new("cut", TreeBase::Shape);
    t.shape = Some(s);
    t.height = Some([10, 12]);
    let mut grew = 0;
    for seed in 0..12 {
        let mut w = world(-1..=2);
        let (x, z) = (16, 16);
        let ty = (0..H).find(|&y| w.get_block(x, y, z) == 0).unwrap();
        // a stone ring 3 blocks out cuts every branch
        for y in ty..ty + 20 {
            for d in -3..=3 {
                for (px, pz) in [(x + d, z - 3), (x + d, z + 3), (x - 3, z + d), (x + 3, z + d)] {
                    w.set_block_with_metadata(px, y, pz, 1, 0, 2);
                }
            }
        }
        if !place_custom(&mut w, &JavaRandom::new(seed), &t, x, ty, z) {
            continue;
        }
        grew += 1;
        let mut cells = BTreeMap::new();
        for c in blocks(&mut w, 0, 32) {
            if matches!(c.3, 17 | 18) {
                cells.insert((c.0, c.1, c.2), (c.3, c.4));
            }
        }
        let bad = unheld_leaves(&cells, 17, 18);
        assert!(bad.is_empty(), "seed {seed}: {} leaves would decay, e.g. {:?}", bad.len(), bad.first());
    }
    assert!(grew >= 4, "{grew} trees grew");
}

/// A Shape tree of wool leaves and plank logs keeps their colours: the no-decay and axis bits are only for leaves and logs.
#[test]
fn metadata_bits_only_go_on_leaves_and_logs() {
    let mut s = TreeShape::default();
    s.branches.count = [4, 4];
    s.canopy.radius = [6, 6];
    s.canopy.height = 8;
    let mut t = CustomTree::new("wool", TreeBase::Shape);
    t.shape = Some(s);
    t.log = Some(BlockState { id: 5, meta: 2 });
    t.leaves = Some(BlockState { id: 35, meta: 5 });
    t.decor = Some(TreeDecor { fallen_logs: Some(FallenLogs { count: 4, chance: 1.0 }), fallen_leaves: Some(FallenLeaves { chance: 1.0, radius: 4 }), ..TreeDecor::default() });
    let (mut planks, mut wool) = (0, 0);
    for seed in 0..10 {
        let mut w = world(-1..=2);
        let ty = (0..H).find(|&y| w.get_block(16, y, 16) == 0).unwrap();
        if !place_custom(&mut w, &JavaRandom::new(seed), &t, 16, ty, 16) {
            continue;
        }
        for c in blocks(&mut w, 0, 32) {
            match c.3 {
                5 => {
                    planks += 1;
                    assert_eq!(c.4, 2, "seed {seed}: planks keep their kind at {:?}", (c.0, c.1, c.2));
                }
                35 => {
                    wool += 1;
                    assert_eq!(c.4, 5, "seed {seed}: wool keeps its colour at {:?}", (c.0, c.1, c.2));
                }
                _ => {}
            }
        }
    }
    assert!(planks > 20 && wool > 100, "{planks} planks, {wool} wool");
}

/// A base without leaves drops none, and the huge mushroom (no logs) drops no logs.
#[test]
fn bases_without_leaves_or_logs_drop_none() {
    let d = TreeDecor { fallen_leaves: Some(FallenLeaves { chance: 1.0, radius: 6 }), fallen_logs: Some(FallenLogs { count: 4, chance: 1.0 }), ..TreeDecor::default() };
    for base in [TreeBase::HugeMushroom, TreeBase::DeadTree, TreeBase::FallenLog] {
        let mut plain = CustomTree::new("p", base);
        let mut t = plain.clone();
        t.decor = Some(d);
        plain.decor = None;
        for seed in 0..8 {
            let (mut a, mut b) = (world(-1..=2), world(-1..=2));
            let ty = (0..H).find(|&y| a.get_block(16, y, 16) == 0).unwrap();
            place_custom(&mut a, &JavaRandom::new(seed), &plain, 16, ty, 16);
            place_custom(&mut b, &JavaRandom::new(seed), &t, 16, ty, 16);
            let leaves = |w: &mut World| blocks(w, 0, 32).into_iter().filter(|c| c.3 == 18).count();
            assert_eq!(leaves(&mut a), leaves(&mut b), "{base:?} seed {seed}: no fallen leaves");
            if base == TreeBase::HugeMushroom {
                let logs = |w: &mut World| blocks(w, 0, 32).into_iter().filter(|c| c.3 == 17).count();
                assert_eq!(logs(&mut a), logs(&mut b), "{base:?} seed {seed}: no fallen logs");
            }
        }
    }
}
