//! WG-BF1: the feature rules of a band biome (vertical biome) run in the cells it occupies. A band rule places only where the cell holding the
//! attempt names the band; a config whose band biomes have no rules decorates as before; a rule that cannot reach the band's rows draws nothing.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::world::{ChunkSource, World};
use mc_worldgen_config::{BandBiome, BandRule, BiomeColors, BiomeKind, DecorationExt, FeatureKind, FeatureRule, ForceBiome, GenConfig, Placement, TreeKind, TreeWeight, WorldBounds, YRange};
use std::collections::BTreeMap;
use std::sync::Arc;

const SEED: i64 = 20261030;
const GLADE: i32 = 40;
const OVERLAY: i32 = 41;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

fn oak_only() -> Vec<TreeWeight> {
    vec![TreeWeight { tree: TreeKind::Oak, weight: 1 }]
}

/// A surface biome that grows nothing by itself, forced over the whole area, and the band biome `overlay` (id 41) with `ext`, in the cells the rule gives it.
fn config(ext: Option<DecorationExt>, rule: BandRule) -> GenConfig {
    let mut c = GenConfig::default();
    let mut b = BandBiome::frozen_peaks();
    b.name = "glade".into();
    b.id = GLADE;
    b.title = "glade".into();
    b.kind = BiomeKind::Forest;
    b.temperature = 0.7;
    b.rainfall = 0.8;
    b.snowy = false;
    b.rainy = true;
    b.top_block = 2;
    b.filler_block = 3;
    b.colors = BiomeColors::new(0x66AA66, 0x449944, 0x3F76E4, 0x78A7FF);
    b.decorator.biome = GLADE;
    b.decorator.kind = BiomeKind::Forest;
    b.decorator.tree_attempts = 0.0;
    b.decorator.grass_attempts = 0.0;
    b.base_height = Some(0.1);
    b.height_variation = Some(0.2);
    c.band_biomes.push(b);
    let mut o = BandBiome::frozen_peaks();
    o.name = "overlay".into();
    o.id = OVERLAY;
    o.title = "overlay".into();
    o.decorator.biome = OVERLAY;
    // (grass ground and no snow, so a tree can stand in its cells)
    o.top_block = 2;
    o.filler_block = 3;
    o.snowy = false;
    o.rainy = true;
    o.decorator.tree_attempts = 0.0;
    o.decorator.grass_attempts = 0.0;
    o.decoration = ext;
    c.band_biomes.push(o);
    c.bands.push(rule);
    c.layers.test_bed = Some(ForceBiome { biome: GLADE, cx: 0, cz: 0, radius: 1 << 24 });
    assert!(mc_worldgen_config::validate(&c).is_empty(), "{:?}", mc_worldgen_config::validate(&c));
    c
}

fn rule(above: Option<i32>, where_surface_above: Option<i32>) -> BandRule {
    BandRule { biome: "overlay".into(), below: None, above, where_surface_above, parents: vec![] }
}

fn oak_rule(count: f64) -> DecorationExt {
    DecorationExt { trees: oak_only(), features: vec![FeatureRule::new(FeatureKind::Tree, count)] }
}

fn world(cfg: GenConfig, bounds: Option<WorldBounds>) -> World {
    let mut w = World::new(true);
    w.source = Some(Box::new(ChunkSource::with_config(SEED, WorldGeneratorType::Default, false, Arc::new(cfg))));
    if let Some(b) = bounds {
        w.set_bounds(b);
        w.enable_deep_generation();
    }
    w.seed_unpinned(SEED);
    for cx in -2..=2 {
        for cz in -2..=2 {
            w.load_chunk(cx, cz);
        }
    }
    w
}

/// Every non-air block of the middle 3x3 chunks from `lo` up: (x, y, z, id, meta).
fn blocks(w: &mut World, lo: i32) -> Vec<(i32, i32, i32, i32, i32)> {
    let mut v = Vec::new();
    for x in -16..32 {
        for z in -16..32 {
            for y in lo..160 {
                let id = w.get_block(x, y, z);
                if id != 0 {
                    v.push((x, y, z, id, w.get_block_metadata(x, y, z)));
                }
            }
        }
    }
    v
}

fn fnv(blocks: &[(i32, i32, i32, i32, i32)]) -> u64 {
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

/// The lowest oak log of every column that has one: the base of a tree (the band biome grows only oaks, the surface biome nothing).
fn tree_bases(v: &[(i32, i32, i32, i32, i32)]) -> Vec<(i32, i32, i32)> {
    let mut low: BTreeMap<(i32, i32), i32> = BTreeMap::new();
    for &(x, y, z, id, _) in v {
        if id == 17 {
            let e = low.entry((x, z)).or_insert(y);
            *e = (*e).min(y);
        }
    }
    low.into_iter().map(|((x, z), y)| (x, y, z)).collect()
}

#[test]
fn a_band_rule_grows_trees_only_in_its_cells() {
    big(|| {
        // cells everywhere above y 0: every column's ground is in a cell
        let mut all = world(config(Some(oak_rule(6.0)), rule(Some(0), None)), None);
        let all_blocks = blocks(&mut all, 0);
        let all_bases = tree_bases(&all_blocks);
        assert!(all_bases.len() > 15, "trees with cells at the ground: {}", all_bases.len());
        // cells only where the terrain surface of the cell's centre column is at the median height: some columns, not others
        let mut heights: Vec<i32> = (-16..32).flat_map(|x| (-16..32).map(move |z| (x, z))).map(|(x, z)| all.get_height(x, z)).collect();
        heights.sort_unstable();
        let median = heights[heights.len() / 2];
        let mut part = world(config(Some(oak_rule(6.0)), rule(Some(0), Some(median))), None);
        let bases = tree_bases(&blocks(&mut part, 0));
        assert!(!bases.is_empty() && bases.len() < all_bases.len(), "partial cells grow fewer trees: {} of {}", bases.len(), all_bases.len());
        for &(x, y, z) in &bases {
            assert_eq!(part.band_id_at(x, y, z), Some(OVERLAY as u8), "the tree at {x},{y},{z} stands outside the band's cells");
        }
        // cells far above the ground: nothing grows, though the rule asks for attempts
        let mut high = world(config(Some(oak_rule(6.0)), rule(Some(200), None)), None);
        assert_eq!(tree_bases(&blocks(&mut high, 0)).len(), 0, "no cell at the ground, no tree");
    });
}

/// A config whose band biomes have no feature rules (an empty object, a tree mix only, rules out of the band's rows, cells outside the world)
/// decorates exactly as one without.
#[test]
fn without_band_rules_or_cells_the_world_is_as_before() {
    big(|| {
        let plain = fnv(&blocks(&mut world(config(None, rule(Some(0), None)), None), 0));
        let empty = fnv(&blocks(&mut world(config(Some(DecorationExt::default()), rule(Some(0), None)), None), 0));
        let mix = fnv(&blocks(&mut world(config(Some(DecorationExt { trees: oak_only(), features: vec![] }), rule(Some(0), None)), None), 0));
        assert_eq!(plain, empty);
        assert_eq!(plain, mix);
        // rules, but no cell anywhere in this world (the band lies above the world's top)
        let nowhere = fnv(&blocks(&mut world(config(Some(oak_rule(6.0)), rule(Some(300), None)), None), 0));
        let nowhere_plain = fnv(&blocks(&mut world(config(None, rule(Some(300), None)), None), 0));
        assert_eq!(nowhere_plain, nowhere, "cells outside the world: no draw, no change");
        // a rule whose heights miss the band's rows is skipped whole (cells 100..: the rule asks for 0..40)
        let mut miss = oak_rule(6.0);
        miss.features[0].y = Some(YRange::new(0, 40));
        let missed = fnv(&blocks(&mut world(config(Some(miss), rule(Some(100), None)), None), 0));
        let base = fnv(&blocks(&mut world(config(None, rule(Some(100), None)), None), 0));
        assert_eq!(base, missed);
        // and rules that do place change the world
        assert_ne!(plain, fnv(&blocks(&mut world(config(Some(oak_rule(6.0)), rule(Some(0), None)), None), 0)));
    });
}

/// The same config twice gives the same world (the rules use the chunk's Random in a fixed order).
#[test]
fn band_rules_are_deterministic() {
    big(|| {
        let a = fnv(&blocks(&mut world(config(Some(oak_rule(4.0)), rule(Some(0), None)), None), 0));
        let b = fnv(&blocks(&mut world(config(Some(oak_rule(4.0)), rule(Some(0), None)), None), 0));
        assert_eq!(a, b);
    });
}

/// The typical use: ore only inside The Deep (below y 0) of a tall world; a rule with a negative `y`.
#[test]
fn deep_ore_grows_only_inside_the_deep() {
    big(|| {
        let deep_world = |features: Vec<FeatureRule>| {
            let mut c = GenConfig::default();
            assert!(c.ensure_deep_biome());
            let id = c.band_biome_named(BandBiome::THE_DEEP).unwrap().id;
            let b = c.band_biomes.iter_mut().find(|b| b.id == id).unwrap();
            b.decoration = Some(DecorationExt { trees: vec![], features });
            assert!(mc_worldgen_config::validate(&c).is_empty(), "{:?}", mc_worldgen_config::validate(&c));
            world(c, Some(WorldBounds::TALL))
        };
        let emerald = |y: Option<YRange>| {
            let mut r = FeatureRule::new(FeatureKind::Ore, 40.0);
            r.block = Some(129);
            r.size = Some(6);
            r.place = Placement::Anywhere;
            r.y = y;
            r
        };
        let count = |w: &mut World| {
            let v = blocks(w, -128);
            let e: Vec<_> = v.iter().filter(|b| b.3 == 129).collect();
            (e.len(), e.iter().filter(|b| b.1 >= 0).count(), e.iter().map(|b| b.1).max().unwrap_or(-999))
        };
        let (n, above, top) = count(&mut deep_world(vec![emerald(Some(YRange::new(-100, -10)))]));
        println!("emerald blocks in the Deep: {n}, at or above y 0: {above}, highest {top}");
        assert!(n > 30, "ore in the deep: {n}");
        assert_eq!(above, 0, "none above the band");
        // no `y`: draws over the rows of the band's cells (-128..0)
        let (n2, above2, _) = count(&mut deep_world(vec![emerald(None)]));
        assert!(n2 > 30 && above2 == 0, "ore over the band's own rows: {n2}, above {above2}");
        // a rule above the band places nothing and leaves the world as without the rule
        let mut plain = deep_world(vec![]);
        let mut high = deep_world(vec![emerald(Some(YRange::new(60, 100)))]);
        assert_eq!(fnv(&blocks(&mut plain, -128)), fnv(&blocks(&mut high, -128)));
        assert_eq!(count(&mut plain).0, 0);
    });
}

#[test]
fn zz_cost() {
    big(|| {
        let mk = |rules: bool| {
            let mut c = GenConfig::default();
            c.ensure_deep_biome();
            let id = c.band_biome_named(BandBiome::THE_DEEP).unwrap().id;
            if rules {
                let mut o1 = FeatureRule::new(FeatureKind::Ore, 30.0);
                o1.block = Some(129);
                o1.size = Some(6);
                let mut o2 = FeatureRule::new(FeatureKind::Ore, 10.0);
                o2.block = Some(56);
                o2.size = Some(12);
                let lava = FeatureRule::new(FeatureKind::LavaLake, 2.0);
                let spring = FeatureRule::new(FeatureKind::LavaSpring, 6.0);
                c.band_biomes.iter_mut().find(|b| b.id == id).unwrap().decoration = Some(DecorationExt { trees: vec![], features: vec![o1, o2, lava, spring] });
            }
            c
        };
        let mut out = String::new();
        for round in 0..3 {
            for rules in [false, true] {
                let t = std::time::Instant::now();
                let w = world(mk(rules), Some(WorldBounds::TALL));
                drop(w);
                out += &format!("round {round} rules {rules}: {:.1} ms (25 chunks, 16 populated)
", t.elapsed().as_secs_f64() * 1000.0);
            }
        }
        panic!("{out}");
    });
}
