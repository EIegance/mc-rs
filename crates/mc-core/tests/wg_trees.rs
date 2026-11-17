//! WG-TREES: custom trees and the conditions of a feature rule. With default parameters every custom tree is the vanilla generator: the same
//! blocks and the same random numbers over 10 000 seeds (with obstacles in a third of them, so the refusals match too). The parameters
//! change what they say; rules with a tree line, density or cave floors drop attempts without touching the random stream.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::tree::*;
use mc_core::tree_custom::place_custom;
use mc_core::world::{ChunkSource, World};
use mc_jvm::JavaRandom;
use mc_worldgen_config::{BandBiome, BiomeColors, BiomeKind, BlockState, CustomTree, DecorationExt, FeatureKind, FeatureRule, ForceBiome, GenConfig, MushroomVariant, Placement, TreeBase, TreeKind, TreeWeight};
use std::sync::Arc;

const SEEDS: i64 = 10_000;
const X: i32 = 8;
const Z: i32 = 8;
/// The window around the tree compared after each placement (blocks from the trunk, and rows above the ground).
const R: i32 = 10;
const H: i32 = 52;

type Cell = (i32, i32, i32, i32, i32);

/// A flat world and the column of ids a pristine column has.
struct Rig {
    w: World,
    /// y of the first air block over the ground.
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
        let col: Vec<i32> = (0..=H + 16).map(|y| w.get_block(X, y, Z)).collect();
        let ty = col.iter().position(|&b| b == 0).expect("air above the flat ground") as i32;
        assert!(col[..ty as usize].iter().all(|&b| b != 0));
        for dx in [-R, R] {
            assert_eq!(w.get_block(X + dx, ty - 1, Z), col[ty as usize - 1], "flat in the window");
        }
        Self { w, ty, col }
    }

    /// Every cell of the window that is not the pristine one.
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
    }

    fn put(&mut self, x: i32, y: i32, z: i32, id: i32) {
        self.w.set_block_with_metadata(x, y, z, id, 0, 2);
    }
}

/// Some stone and leaves around the tree, the same in both rigs: a third of the seeds.
fn obstacles(a: &mut Rig, b: &mut Rig, seed: i64) {
    if seed % 3 != 0 {
        return;
    }
    let r = JavaRandom::new(seed * 31 + 7);
    for _ in 0..1 + r.next_int_bounded(6) {
        let x = X + r.next_int_bounded(9) - 4;
        let y = a.ty + r.next_int_bounded(18);
        let z = Z + r.next_int_bounded(9) - 4;
        let id = if r.next_int_bounded(2) == 0 { 1 } else { 18 };
        a.put(x, y, z, id);
        b.put(x, y, z, id);
    }
}

fn equals(tree: CustomTree, vanilla: impl Fn(&mut World, &JavaRandom, i32, i32, i32) -> bool) {
    let (mut a, mut b) = (Rig::new(), Rig::new());
    let mut grew = 0;
    for seed in 0..SEEDS {
        obstacles(&mut a, &mut b, seed);
        let (ra, rb) = (JavaRandom::new(seed * 7919 + 13), JavaRandom::new(seed * 7919 + 13));
        let (ty, ok_a) = (a.ty, vanilla(&mut a.w, &ra, X, a.ty, Z));
        let ok_b = place_custom(&mut b.w, &rb, &tree, X, ty, Z);
        assert_eq!(ok_a, ok_b, "seed {seed}: placed");
        assert_eq!(ra.state(), rb.state(), "seed {seed}: random numbers drawn");
        let (da, db) = (a.diff(), b.diff());
        assert_eq!(da, db, "seed {seed}: blocks");
        grew += usize::from(ok_a);
        a.restore(&da);
        b.restore(&db);
    }
    assert!(grew > SEEDS as usize / 4, "{} grew in {SEEDS} seeds", grew);
}

macro_rules! same_as_vanilla {
    ($name:ident, $base:expr, $vanilla:expr) => {
        #[test]
        fn $name() {
            equals(CustomTree::new("t", $base), $vanilla);
        }
    };
}

same_as_vanilla!(oak_is_the_vanilla_oak, TreeBase::Oak, |w, r, x, y, z| TreeFeature::oak().place(w, r, x, y, z));
same_as_vanilla!(birch_is_the_vanilla_birch, TreeBase::Birch, |w, r, x, y, z| BirchTreeFeature.place(w, r, x, y, z));
same_as_vanilla!(spruce_is_the_vanilla_spruce, TreeBase::Spruce, |w, r, x, y, z| SpruceTreeFeature.place(w, r, x, y, z));
same_as_vanilla!(pine_is_the_vanilla_pine, TreeBase::Pine, |w, r, x, y, z| PineTreeFeature.place(w, r, x, y, z));
same_as_vanilla!(swamp_is_the_vanilla_swamp_tree, TreeBase::Swamp, |w, r, x, y, z| SwampTreeFeature.place(w, r, x, y, z));
same_as_vanilla!(bush_is_the_vanilla_jungle_bush, TreeBase::JungleBush, |w, r, x, y, z| BushFeature { log_variant: 3, leaves_variant: 0 }.place(w, r, x, y, z));
same_as_vanilla!(huge_mushroom_is_the_vanilla_one, TreeBase::HugeMushroom, |w, r, x, y, z| HugeMushroomFeature.place(w, r, x, y, z));
same_as_vanilla!(jungle_tree_is_the_vanilla_one, TreeBase::Jungle, |w, r, x, y, z| {
    let base = 4 + r.next_int_bounded(7);
    TreeFeature { base_height: base, log_variant: 3, leaves_variant: 3, place_vines: true }.place(w, r, x, y, z)
});
same_as_vanilla!(giant_jungle_is_the_vanilla_one, TreeBase::GiantJungle, |w, r, x, y, z| {
    let size = 10 + r.next_int_bounded(20);
    GiantTreeFeature { size, log_variant: 3, leaves_variant: 3 }.place(w, r, x, y, z)
});
// (the vanilla big oak keeps one instance per biome; the custom one is a fresh instance, which is what to compare with)
same_as_vanilla!(big_oak_is_a_fresh_vanilla_big_oak, TreeBase::BigOak, |w, r, x, y, z| {
    let mut f = LargeOakTreeFeature::new();
    f.prepare(1.0, 1.0, 1.0);
    f.place(w, r, x, y, z)
});

// ---------------------------------------------------------------------------------------------------------------------------------
// parameters

fn grow_tree(rig: &mut Rig, tree: &CustomTree, seed: i64) -> (bool, Vec<Cell>) {
    let r = JavaRandom::new(seed * 7919 + 5);
    let ty = rig.ty;
    let ok = place_custom(&mut rig.w, &r, tree, X, ty, Z);
    (ok, rig.diff())
}

fn count(cells: &[Cell], id: i32) -> usize {
    cells.iter().filter(|c| c.3 == id).count()
}

/// The logs in the trunk's own column.
fn trunk(cells: &[Cell]) -> usize {
    cells.iter().filter(|c| c.3 == 17 && c.0 == X && c.2 == Z).count()
}

/// Runs `n` seeds of `tree`, handing each grown tree's cells to `f`.
fn each(tree: &CustomTree, n: i64, mut f: impl FnMut(&[Cell])) -> usize {
    let mut rig = Rig::new();
    let mut grew = 0;
    for seed in 0..n {
        let (ok, cells) = grow_tree(&mut rig, tree, seed);
        if ok {
            grew += 1;
            f(&cells);
        }
        rig.restore(&cells);
    }
    grew
}

#[test]
fn a_tall_birch_is_as_tall_as_it_says() {
    let mut t = CustomTree::new("tall", TreeBase::Birch);
    t.height = Some([8, 12]);
    let (mut lo, mut hi) = (99, 0);
    let grew = each(&t, 400, |c| {
        let n = trunk(c);
        assert!((8..=12).contains(&n), "{n} logs");
        lo = lo.min(n);
        hi = hi.max(n);
    });
    assert!(grew > 300 && lo <= 9 && hi >= 11, "grew {grew}, trunks {lo}..{hi}");
}

#[test]
fn blocks_and_the_leaf_radius_follow_the_parameters() {
    // a spruce of planks (5:1) with leaves 18:2
    let mut t = CustomTree::new("planks", TreeBase::Spruce);
    t.log = Some(BlockState { id: 5, meta: 1 });
    t.leaves = Some(BlockState { id: 18, meta: 2 });
    let grew = each(&t, 200, |c| {
        assert_eq!(count(c, 17), 0);
        assert!(count(c, 5) >= 4);
        assert!(c.iter().filter(|b| b.3 == 5).all(|b| b.4 == 1));
        assert!(c.iter().filter(|b| b.3 == 18).all(|b| b.4 & 3 == 2));
    });
    assert!(grew > 100);
    // a wider oak: the leaves reach 4 blocks, the vanilla ones 2
    let reach = |t: &CustomTree| {
        let mut m = 0;
        each(t, 300, |c| m = c.iter().filter(|b| b.3 == 18).map(|b| (b.0 - X).abs().max((b.2 - Z).abs())).max().unwrap().max(m));
        m
    };
    let mut wide = CustomTree::new("wide", TreeBase::Oak);
    wide.leaf_radius = Some(4);
    assert_eq!(reach(&CustomTree::new("o", TreeBase::Oak)), 2);
    assert_eq!(reach(&wide), 4);
}

/// "Leaf radius" is a parameter of the oak, birch, swamp, jungle and bush: the widest layer of the leaves reaches exactly that far from the
/// trunk (a stronger tree reaches further, a radius of 1 never past 1), the same with leaves and logs of another block.
#[test]
fn the_leaf_radius_of_every_base_that_takes_it_is_the_reach_of_its_leaves() {
    let reach = |t: &CustomTree| {
        let (mut m, mut leaves) = (0, 0);
        let grew = each(t, 300, |c| {
            leaves += count(c, 18);
            m = c.iter().filter(|b| b.3 == 18).map(|b| (b.0 - X).abs().max((b.2 - Z).abs())).max().unwrap().max(m);
        });
        assert!(grew > 20 && leaves > 0, "{:?}: grew {grew}, leaves {leaves}", t.base);
        m
    };
    for base in [TreeBase::Oak, TreeBase::Birch, TreeBase::Swamp, TreeBase::Jungle, TreeBase::JungleBush] {
        assert!(base.takes(mc_worldgen_config::TreeParam::LeafRadius), "{base:?}");
        let top = if base == TreeBase::JungleBush { 3 } else { 4 };
        let mut last = 0;
        for lr in 1..=top {
            let mut t = CustomTree::new("r", base);
            t.leaf_radius = Some(lr);
            let m = reach(&t);
            assert_eq!(m, lr, "{base:?}: leaf radius {lr} reaches {m}");
            assert!(m > last, "{base:?}: a larger radius reaches further");
            last = m;
        }
    }
}

#[test]
fn vines_can_be_switched_off() {
    let vines = |t: &CustomTree| {
        let mut n = 0;
        each(t, 300, |c| n += count(c, 106) + count(c, 127));
        n
    };
    let plain = CustomTree::new("j", TreeBase::Jungle);
    let mut bare = plain.clone();
    bare.vines = Some(false);
    assert!(vines(&plain) > 0);
    assert_eq!(vines(&bare), 0);
}

#[test]
fn a_soil_list_replaces_grass_and_dirt_and_keeps_the_ground() {
    let mut rig = Rig::new();
    let ground = rig.ty - 1;
    rig.put(X, ground, Z, 12);
    let mut on_sand = CustomTree::new("palm", TreeBase::Oak);
    on_sand.soil = vec![12];
    let (mut grew, mut vanilla_grew) = (0, 0);
    for seed in 0..60 {
        let (ok, cells) = grow_tree(&mut rig, &on_sand, seed);
        if ok {
            grew += 1;
            assert_eq!(rig.w.get_block(X, ground, Z), 12, "the sand stays");
        }
        rig.restore(&cells);
        rig.put(X, ground, Z, 12);
        let (ok, cells) = grow_tree(&mut rig, &CustomTree::new("o", TreeBase::Oak), seed);
        vanilla_grew += usize::from(ok);
        rig.restore(&cells);
        rig.put(X, ground, Z, 12);
    }
    assert!(grew > 30 && vanilla_grew == 0, "sand-soil trees {grew}, grass-soil trees on sand {vanilla_grew}");
}

#[test]
fn a_big_oak_keeps_to_its_height_range() {
    let height = |t: &CustomTree| {
        let mut m = 0;
        each(t, 300, |c| m = m.max(trunk(c)));
        m
    };
    let mut low = CustomTree::new("low", TreeBase::BigOak);
    low.height = Some([5, 8]);
    assert!(height(&low) <= 8, "{}", height(&low));
    assert!(height(&CustomTree::new("big", TreeBase::BigOak)) > 10);
    // thick foliage has more leaves than thin
    let leaves = |d: f64| {
        let mut t = CustomTree::new("d", TreeBase::BigOak);
        t.leaf_density = Some(d);
        let mut n = 0;
        each(&t, 100, |c| n += count(c, 18));
        n
    };
    assert!(leaves(1.5) > leaves(0.5));
}

#[test]
fn the_mushroom_colour_can_be_fixed() {
    for (v, id, other) in [(MushroomVariant::Red, 100, 99), (MushroomVariant::Brown, 99, 100)] {
        let mut t = CustomTree::new("m", TreeBase::HugeMushroom);
        t.variant = Some(v);
        let grew = each(&t, 200, |c| assert!(count(c, id) > 5 && count(c, other) == 0));
        assert!(grew > 100);
    }
}

#[test]
fn the_new_shapes_look_as_described() {
    // mega spruce: a 2 x 2 trunk, spruce wood, leaves
    let mega = CustomTree::new("mega", TreeBase::MegaSpruce);
    let grew = each(&mega, 200, |c| {
        let col = |x: i32, z: i32| c.iter().filter(|b| b.3 == 17 && b.0 == x && b.2 == z).count();
        assert!(col(X, Z) >= 14 && col(X + 1, Z) >= 13 && col(X, Z + 1) >= 13 && col(X + 1, Z + 1) >= 13);
        assert!(c.iter().filter(|b| b.3 == 17).all(|b| b.4 & 3 == 1), "spruce wood");
        assert!(count(c, 18) > 60);
    });
    assert!(grew > 80, "grew {grew}");
    // fallen log: 2 to 6 logs on their side at one height
    let log = CustomTree::new("log", TreeBase::FallenLog);
    let grew = each(&log, 300, |c| {
        let logs: Vec<&Cell> = c.iter().filter(|b| b.3 == 17).collect();
        assert!((2..=6).contains(&logs.len()), "{} logs", logs.len());
        assert!(logs.iter().all(|b| b.1 == logs[0].1 && matches!(b.4 & 12, 4 | 8)));
    });
    assert!(grew > 150, "grew {grew}");
    // dead tree: wood, no leaves
    let dead = CustomTree::new("dead", TreeBase::DeadTree);
    let grew = each(&dead, 300, |c| {
        assert_eq!(count(c, 18), 0);
        assert!(count(c, 17) >= 4);
    });
    assert!(grew > 150, "grew {grew}");
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the cave floor scan

#[test]
fn a_cave_floor_is_the_first_air_over_rock_and_keeps_away_from_lava() {
    use mc_core::placement_ext::cave_floor;
    let mut rig = Rig::new();
    let g = rig.ty;
    // 30 blocks of rock over the whole window with a chamber of air from g + 6 to g + 9
    for x in X - 6..=X + 6 {
        for z in Z - 6..=Z + 6 {
            for y in g..g + 30 {
                rig.put(x, y, z, 1);
            }
        }
    }
    for x in X - 3..=X + 3 {
        for z in Z - 3..=Z + 3 {
            for y in g + 6..g + 10 {
                rig.put(x, y, z, 0);
            }
        }
    }
    let floor = g + 6;
    assert_eq!(cave_floor(&mut rig.w, X, g + 20, Z, 0), Some(floor), "from rock above the chamber");
    assert_eq!(cave_floor(&mut rig.w, X, g + 8, Z, 0), Some(floor), "from inside the chamber");
    assert_eq!(cave_floor(&mut rig.w, X, g + 2, Z, 0), None, "from rock below it: nothing within the scan reaches a floor");
    // lava under the floor
    rig.put(X + 1, floor - 2, Z, 11);
    assert_eq!(cave_floor(&mut rig.w, X, g + 20, Z, 1), Some(floor));
    assert_eq!(cave_floor(&mut rig.w, X, g + 20, Z, 2), None);
    // no rock above (the open surface): not a cave
    assert_eq!(cave_floor(&mut rig.w, X + 8, g + 20, Z, 0), None);
}

// ---------------------------------------------------------------------------------------------------------------------------------
// through the population

const SEED: i64 = 20261101;
const CUSTOM: i32 = 40;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

fn config(trees: f64, ext: DecorationExt) -> GenConfig {
    let mut c = GenConfig::default();
    let mut b = BandBiome::frozen_peaks();
    b.name = "glade".into();
    b.id = CUSTOM;
    b.title = "glade".into();
    b.kind = BiomeKind::Forest;
    b.temperature = 0.7;
    b.rainfall = 0.8;
    b.snowy = false;
    b.rainy = true;
    b.top_block = 2;
    b.filler_block = 3;
    b.colors = BiomeColors::new(0x66AA66, 0x449944, 0x3F76E4, 0x78A7FF);
    b.decorator.biome = CUSTOM;
    b.decorator.kind = BiomeKind::Forest;
    b.decorator.tree_attempts = trees;
    b.decorator.grass_attempts = 0.0;
    b.base_height = Some(0.1);
    b.height_variation = Some(0.35);
    b.decoration = Some(ext);
    c.band_biomes.push(b);
    c.layers.test_bed = Some(ForceBiome { biome: CUSTOM, cx: 0, cz: 0, radius: 1 << 24 });
    assert!(mc_worldgen_config::validate(&c).is_empty(), "{:?}", mc_worldgen_config::validate(&c));
    c
}

fn world(cfg: GenConfig) -> World {
    let mut w = World::new(true);
    w.source = Some(Box::new(ChunkSource::with_config(SEED, WorldGeneratorType::Default, false, Arc::new(cfg))));
    w.seed_unpinned(SEED);
    for cx in -2..=2 {
        for cz in -2..=2 {
            w.load_chunk(cx, cz);
        }
    }
    w
}

fn blocks(w: &mut World) -> Vec<Cell> {
    let mut v = Vec::new();
    for x in -16..32 {
        for z in -16..32 {
            for y in 0..200 {
                let id = w.get_block(x, y, z);
                if id != 0 {
                    v.push((x, y, z, id, w.get_block_metadata(x, y, z)));
                }
            }
        }
    }
    v
}

fn fnv(blocks: &[Cell]) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for b in blocks {
        for n in [b.0, b.1, b.2, b.3, b.4] {
            for byte in n.to_le_bytes() {
                h ^= byte as u64;
                h = h.wrapping_mul(0x100000001b3);
            }
        }
    }
    h
}

fn mix(trees: Vec<TreeWeight>, custom: Vec<CustomTree>) -> DecorationExt {
    DecorationExt { trees, custom_trees: custom, ..DecorationExt::default() }
}

/// A mix entry for a vanilla kind and the custom tree that must equal it.
fn pair(kind: TreeKind, base: TreeBase) -> (DecorationExt, DecorationExt) {
    (mix(vec![TreeWeight { tree: kind, weight: 1 }], vec![]), mix(vec![], vec![CustomTree::new("t", base)]))
}

fn same_world(kind: TreeKind, base: TreeBase) {
    let (v, c) = pair(kind, base);
    let (a, b) = big(move || (fnv(&blocks(&mut world(config(6.0, v)))), fnv(&blocks(&mut world(config(6.0, c))))));
    assert_eq!(a, b, "{kind:?}: a custom tree with no parameters populates the world like the vanilla entry");
}

#[test]
fn populating_with_default_custom_trees_equals_the_vanilla_mix() {
    same_world(TreeKind::Oak, TreeBase::Oak);
    same_world(TreeKind::Spruce, TreeBase::Spruce);
    same_world(TreeKind::Jungle, TreeBase::Jungle);
}

#[test]
fn populating_with_default_custom_trees_equals_the_vanilla_mix_for_the_rest() {
    same_world(TreeKind::Birch, TreeBase::Birch);
    same_world(TreeKind::Pine, TreeBase::Pine);
    same_world(TreeKind::Swamp, TreeBase::Swamp);
    same_world(TreeKind::GiantJungle, TreeBase::GiantJungle);
    same_world(TreeKind::JungleBush, TreeBase::JungleBush);
}

#[test]
fn a_config_without_the_new_fields_populates_as_before() {
    // an empty custom list and a rule with no conditions change nothing
    let base = mix(vec![TreeWeight { tree: TreeKind::Birch, weight: 1 }], vec![]);
    let mut with_rule = base.clone();
    with_rule.features.push(FeatureRule::new(FeatureKind::Tree, 3.0));
    let mut with_empty_gates = with_rule.clone();
    with_empty_gates.features[0].on = vec![];
    let (a, b) = big(move || (fnv(&blocks(&mut world(config(2.0, with_rule)))), fnv(&blocks(&mut world(config(2.0, with_empty_gates))))));
    assert_eq!(a, b);
}

/// The y of the lowest log of each trunk column (columns with logs, any wood).
fn bases(v: &[Cell]) -> Vec<i32> {
    let mut cols = std::collections::BTreeMap::<(i32, i32), i32>::new();
    for b in v.iter().filter(|b| b.3 == 17 && b.4 & 3 == 1) {
        let e = cols.entry((b.0, b.2)).or_insert(b.1);
        *e = (*e).min(b.1);
    }
    cols.into_values().collect()
}

fn oak_rule(configure: impl FnOnce(&mut FeatureRule)) -> DecorationExt {
    let mut r = FeatureRule::new(FeatureKind::Tree, 8.0);
    r.tree = Some("oak".into());
    configure(&mut r);
    // (the biome's own tree attempts keep growing oaks: the spruce has no weight in the mix, only the rule places it)
    let mut spruce = CustomTree::new("oak", TreeBase::Spruce);
    spruce.weight = 0;
    DecorationExt { trees: vec![TreeWeight { tree: TreeKind::Oak, weight: 1000 }], custom_trees: vec![spruce], features: vec![r] }
}

#[test]
fn a_tree_line_thins_the_trees_out_without_changing_the_draws() {
    let (all, hard, soft, again) = big(|| {
        let all = blocks(&mut world(config(0.0, oak_rule(|_| {}))));
        let limit = {
            let mut h: Vec<i32> = bases(&all);
            h.sort_unstable();
            h[h.len() / 2]
        };
        let hard = blocks(&mut world(config(0.0, oak_rule(|r| r.max_y = Some(limit)))));
        let soft = blocks(&mut world(config(0.0, oak_rule(|r| {
            r.max_y = Some(limit);
            r.y_blend = 6.0;
        }))));
        let again = blocks(&mut world(config(0.0, oak_rule(|r| {
            r.max_y = Some(limit);
            r.y_blend = 6.0;
        }))));
        ((all, limit), hard, soft, again)
    });
    let ((all, limit), hard, soft) = (all, hard, soft);
    let (b_all, b_hard, b_soft) = (bases(&all), bases(&hard), bases(&soft));
    assert!(b_all.len() > 12, "{} trees without a limit", b_all.len());
    assert!(b_all.iter().any(|&y| y > limit), "the unlimited world has trees above the limit {limit}");
    assert!(b_hard.iter().all(|&y| y <= limit), "no tree above {limit}: {b_hard:?}");
    assert!(!b_hard.is_empty());
    // the blend keeps the trees under the limit and thins the ones near it: fewer than the hard cut
    assert!(b_soft.iter().all(|&y| y <= limit));
    assert!(b_soft.len() < b_hard.len() && !b_soft.is_empty(), "hard {} soft {}", b_hard.len(), b_soft.len());
    // deterministic
    assert_eq!(fnv(&soft), fnv(&again));
}

#[test]
fn density_noise_thins_and_a_slope_limit_keeps_trees_off_steep_ground() {
    let (all, thin, flat) = big(|| {
        let all = bases(&blocks(&mut world(config(0.0, oak_rule(|_| {})))));
        let thin = bases(&blocks(&mut world(config(0.0, oak_rule(|r| r.density = Some(mc_worldgen_config::DensityNoise { scale: 48.0, octaves: 2, cutoff: 0.1, soft: 0.0 }))))));
        let flat = bases(&blocks(&mut world(config(0.0, oak_rule(|r| r.slope_max = Some(0))))));
        (all, thin, flat)
    });
    assert!(thin.len() < all.len() && !thin.is_empty(), "all {} thin {}", all.len(), thin.len());
    assert!(flat.len() < all.len(), "all {} flat {}", all.len(), flat.len());
}

#[test]
fn rules_with_on_blocks_and_biome_lists() {
    let (on_sand, in_other, in_this) = big(|| {
        let on_sand = bases(&blocks(&mut world(config(0.0, oak_rule(|r| r.on = vec![7])))));
        let in_other = bases(&blocks(&mut world(config(0.0, oak_rule(|r| r.biomes = vec![3])))));
        let in_this = bases(&blocks(&mut world(config(0.0, oak_rule(|r| r.biomes = vec![CUSTOM])))));
        (on_sand, in_other, in_this)
    });
    assert!(on_sand.is_empty(), "the ground is never bedrock");
    assert!(in_other.is_empty(), "the biome is not in the list");
    assert!(in_this.len() > 12, "{}", in_this.len());
}

#[test]
fn cave_floor_rules_place_on_cave_floors_only() {
    let (base, caves) = big(|| {
        let none = DecorationExt::default();
        let base = blocks(&mut world(config(0.0, none)));
        let mut r = FeatureRule::new(FeatureKind::BrownMushroom, 40.0);
        r.place = Placement::CaveFloor;
        r.y = Some(mc_worldgen_config::YRange::new(8, 56));
        let caves = blocks(&mut world(config(0.0, DecorationExt { features: vec![r], ..DecorationExt::default() })));
        (base, caves)
    });
    let had: std::collections::HashSet<(i32, i32, i32)> = base.iter().filter(|b| b.3 == 39).map(|b| (b.0, b.1, b.2)).collect();
    let new: Vec<&Cell> = caves.iter().filter(|b| b.3 == 39 && !had.contains(&(b.0, b.1, b.2))).collect();
    assert!(new.len() > 3, "{} mushrooms", new.len());
    let top: std::collections::HashMap<(i32, i32), i32> = {
        let mut m = std::collections::HashMap::new();
        for b in &caves {
            let e = m.entry((b.0, b.2)).or_insert(0);
            *e = (*e).max(b.1);
        }
        m
    };
    assert!(new.iter().all(|b| b.1 + 1 < top[&(b.0, b.2)]), "every mushroom has rock over it");
}
