//! WG-F4: the decoration toolkit of a custom biome (tree mix, feature rules), through the real population. A config without the F4 fields decorates
//! exactly as before; the biome is forced over the whole area (the Studio's slice hook) so every chunk is the biome under test.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::world::{ChunkSource, World};
use mc_worldgen_config::{BandBiome, BiomeColors, BiomeKind, DecorationExt, FeatureKind, FeatureRule, ForceBiome, GenConfig, Placement, TreeKind, TreeWeight, YRange};
use std::sync::Arc;

const SEED: i64 = 20261029;
const CUSTOM: i32 = 40;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

/// A forested, temperate surface biome; `base` is its ground height (below -0.1 or so it floods).
fn config(base: f32, trees: f64) -> GenConfig {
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
    b.decorator.grass_attempts = 2.0;
    b.base_height = Some(base);
    b.height_variation = Some(0.2);
    c.band_biomes.push(b);
    c.layers.test_bed = Some(ForceBiome { biome: CUSTOM, cx: 0, cz: 0, radius: 1 << 24 });
    c
}

fn with_ext(mut c: GenConfig, ext: DecorationExt) -> GenConfig {
    c.band_biomes[0].decoration = Some(ext);
    assert!(mc_worldgen_config::validate(&c).is_empty(), "{:?}", mc_worldgen_config::validate(&c));
    c
}

/// A populated 3x3 chunk square (the middle of a 5x5 load), as a world.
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

/// Every block of the middle 3x3 chunks: (x, y, z, id, meta).
fn blocks(w: &mut World) -> Vec<(i32, i32, i32, i32, i32)> {
    let mut v = Vec::new();
    for x in -16..32 {
        for z in -16..32 {
            for y in 0..160 {
                let id = w.get_block(x, y, z);
                if id != 0 {
                    v.push((x, y, z, id, w.get_block_metadata(x, y, z)));
                }
            }
        }
    }
    v
}

fn count(v: &[(i32, i32, i32, i32, i32)], id: i32) -> usize {
    v.iter().filter(|b| b.3 == id).count()
}

/// Log blocks of one tree type: the wood's metadata (0 oak, 1 spruce, 2 birch, 3 jungle).
fn logs(v: &[(i32, i32, i32, i32, i32)], wood: i32) -> usize {
    v.iter().filter(|b| b.3 == 17 && b.4 & 3 == wood).count()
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

fn rule(feature: FeatureKind, count: f64) -> FeatureRule {
    FeatureRule::new(feature, count)
}

/// A config with no F4 field decorates as the code before F4 did; an empty `decoration` object changes nothing either.
#[test]
fn a_config_without_f4_fields_decorates_as_before() {
    let (plain, empty) = big(|| {
        let a = fnv(&blocks(&mut world(config(0.1, 6.0))));
        let b = fnv(&blocks(&mut world(with_ext(config(0.1, 6.0), DecorationExt::default()))));
        (a, b)
    });
    println!("PIN decorated {plain:016x}");
    assert_eq!(plain, empty, "an empty decoration object is the same as none");
    assert_eq!(format!("{plain:016x}"), PIN_DECORATED, "decorated F3 config (taken from the code before F4)");
}

/// The hash of `a_config_without_f4_fields_decorates_as_before` on the code of the commit before WG-F4 (30a42092).
const PIN_DECORATED: &str = "0226b1fba4714a2c";

#[test]
fn a_tree_mix_picks_only_its_trees_by_weight() {
    big(|| {
        let mix = |trees: Vec<TreeWeight>| with_ext(config(0.1, 8.0), DecorationExt { trees, features: vec![], ..DecorationExt::default() });
        let all = |tree| TreeWeight { tree, weight: 1 };
        // the class (forest) grows oak, big oak and birch; a spruce-only mix grows only spruce
        let classic = blocks(&mut world(config(0.1, 8.0)));
        assert!(logs(&classic, 0) > 0 && logs(&classic, 2) > 0 && logs(&classic, 1) == 0);
        let spruce = blocks(&mut world(mix(vec![all(TreeKind::Spruce)])));
        assert!(logs(&spruce, 1) > 20, "spruce logs: {}", logs(&spruce, 1));
        assert_eq!((logs(&spruce, 0), logs(&spruce, 2), logs(&spruce, 3)), (0, 0, 0), "nothing else grows");
        // jungle and birch in 1 : 3
        let w = blocks(&mut world(mix(vec![TreeWeight { tree: TreeKind::Jungle, weight: 1 }, TreeWeight { tree: TreeKind::Birch, weight: 3 }])));
        let (j, b) = (logs(&w, 3), logs(&w, 2));
        assert!(j > 0 && b > 0 && logs(&w, 0) == 0 && logs(&w, 1) == 0, "jungle {j} birch {b}");
        // a heavier birch weight gives more birch (counted in logs: a jungle tree is taller, so compare the birch share loosely)
        let birchy = blocks(&mut world(mix(vec![TreeWeight { tree: TreeKind::Jungle, weight: 1 }, TreeWeight { tree: TreeKind::Birch, weight: 30 }])));
        assert!(logs(&birchy, 2) as f64 / (logs(&birchy, 3).max(1) as f64) > b as f64 / j as f64, "more weight, more birch");
        // deterministic
        assert_eq!(fnv(&spruce), fnv(&blocks(&mut world(mix(vec![all(TreeKind::Spruce)])))));
    });
}

#[test]
fn feature_rules_place_their_feature_in_their_height_range() {
    big(|| {
        let none = blocks(&mut world(config(0.1, 0.0)));
        assert_eq!(count(&none, 57), 0, "no diamond blocks without the rule");
        let mut ore = rule(FeatureKind::Ore, 40.0);
        ore.block = Some(57);
        ore.size = Some(6);
        ore.y = Some(YRange::new(20, 30));
        let w = blocks(&mut world(with_ext(config(0.1, 0.0), DecorationExt { trees: vec![], features: vec![ore], ..DecorationExt::default() })));
        let blocks57: Vec<_> = w.iter().filter(|b| b.3 == 57).collect();
        assert!(blocks57.len() > 100, "{}", blocks57.len());
        // a vein reaches size/8 blocks round its centre, so the centres lie in 20..30 and the blocks within a few of it
        assert!(blocks57.iter().all(|b| (16..=34).contains(&b.1)), "heights {:?}", blocks57.iter().map(|b| b.1).min().zip(blocks57.iter().map(|b| b.1).max()));
        // a cactus rule on sand grows cacti where the biome grew none
        let mut cfg = config(0.1, 0.0);
        cfg.band_biomes[0].top_block = 12;
        let cactus = blocks(&mut world(with_ext(cfg.clone(), DecorationExt { trees: vec![], features: vec![rule(FeatureKind::Cactus, 10.0)], ..DecorationExt::default() })));
        assert!(count(&cactus, 81) > 0, "cacti");
        assert_eq!(count(&blocks(&mut world(cfg)), 81), 0);
        // a pumpkin rule, a flower rule
        let pf = blocks(&mut world(with_ext(config(0.1, 0.0), DecorationExt { trees: vec![], features: vec![rule(FeatureKind::Pumpkin, 3.0), rule(FeatureKind::Rose, 20.0)], ..DecorationExt::default() })));
        assert!(count(&pf, 86) > 0 && count(&pf, 38) > 0, "pumpkins {} roses {}", count(&pf, 86), count(&pf, 38));
    });
}

#[test]
fn a_rule_can_be_limited_to_dry_ground_or_to_water() {
    big(|| {
        let diamond = |place: Placement| {
            let mut r = rule(FeatureKind::Ore, 30.0);
            r.block = Some(57);
            r.size = Some(5);
            r.place = place;
            r
        };
        let run = |base: f32, place: Placement| {
            let cfg = with_ext(config(base, 0.0), DecorationExt { trees: vec![], features: vec![diamond(place)], ..DecorationExt::default() });
            let v = blocks(&mut world(cfg));
            count(&v, 57)
        };
        // dry land: `anywhere` and `surface` place; `underwater` only in the few columns a lake or a pond covers (a skipped attempt does not draw
        // the vein's numbers, so the counts are not equal, only of the same size). A flooded biome (ground well under the sea) is the other way round.
        let (dry_any, dry_surface, dry_under) = (run(0.1, Placement::Anywhere), run(0.1, Placement::Surface), run(0.1, Placement::Underwater));
        println!("dry: any {dry_any} surface {dry_surface} under {dry_under}");
        assert!(dry_any > 200 && dry_surface > 200 && dry_under * 20 < dry_any, "{dry_any} {dry_surface} {dry_under}");
        let (wet_any, wet_surface, wet_under) = (run(-0.8, Placement::Anywhere), run(-0.8, Placement::Surface), run(-0.8, Placement::Underwater));
        println!("wet: any {wet_any} surface {wet_surface} under {wet_under}");
        assert!(wet_any > 200 && wet_under > 200 && wet_surface * 20 < wet_any, "{wet_any} {wet_surface} {wet_under}");
    });
}
