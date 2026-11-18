//! Custom trees and rule conditions in the config (WG-TREES): the file format, hash neutrality, validation.
#![allow(clippy::disallowed_methods)] // a test checking against the platform's math; worldgen itself uses mc_jvm::det_math

use mc_worldgen_config::*;

fn config() -> WorldgenConfig {
    let mut c = WorldgenConfig::vanilla();
    let mut a = BandBiome::frozen_peaks();
    a.name = "glade".into();
    a.id = 40;
    a.decorator.biome = 40;
    a.base_height = Some(0.2);
    a.height_variation = Some(0.4);
    let mut tall = CustomTree::new("tall_birch", TreeBase::Birch);
    tall.height = Some([8, 12]);
    let mut mega = CustomTree::new("mega", TreeBase::MegaSpruce);
    mega.weight = 3;
    mega.log = Some(BlockState { id: 17, meta: 1 });
    mega.soil = vec![2, 3];
    let mut line = FeatureRule::new(FeatureKind::Tree, 6.0);
    line.tree = Some("tall_birch".into());
    line.max_y = Some(120);
    line.y_blend = 24.0;
    line.y_jitter = Some(NoiseTerm::new(64.0, 6.0, 2));
    line.density = Some(DensityNoise { scale: 128.0, octaves: 2, cutoff: 0.0, soft: 0.3 });
    line.biomes = vec![40];
    line.slope_max = Some(3);
    line.on = vec![2, 3];
    let mut cave = FeatureRule::new(FeatureKind::BrownMushroom, 4.0);
    cave.place = Placement::CaveFloor;
    cave.lava_gap = Some(3);
    a.decoration = Some(DecorationExt { custom_trees: vec![tall, mega], features: vec![line, cave, FeatureRule::new(FeatureKind::Melon, 1.0)], ..DecorationExt::default() });
    c.gen.band_biomes = vec![a];
    c.gen.layers.placements = vec![BiomePlacement { biome: 40, climate: Climate::Any, weight: 1.0 }];
    c
}

fn bad(edit: &dyn Fn(&mut DecorationExt)) -> Vec<String> {
    let mut c = config();
    edit(c.gen.band_biomes[0].decoration.as_mut().unwrap());
    let mut v: Vec<String> = c.validate().iter().map(|i| i.path.clone()).collect();
    v.dedup();
    v
}

#[test]
fn old_configs_hash_and_print_as_before() {
    // the same pin as the F4 test: the new keys leave the document while they are absent
    assert_eq!(WorldgenConfig::vanilla().content_hash(), "15e51225ee32624c");
    let r = serde_json::to_value(FeatureRule::new(FeatureKind::Tree, 3.0)).unwrap();
    let mut keys: Vec<&String> = r.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(keys, ["count", "feature"], "{r}");
    let d = serde_json::to_value(DecorationExt::default()).unwrap();
    assert!(d.as_object().unwrap().is_empty());
    let t = serde_json::to_value(CustomTree::new("a", TreeBase::Oak)).unwrap();
    let mut keys: Vec<&String> = t.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(keys, ["base", "name"], "{t}");
}

#[test]
fn a_config_with_custom_trees_round_trips_and_validates() {
    let c = config();
    assert_eq!(c.validate(), Vec::<Issue>::new());
    let back = WorldgenConfig::load(&c.canonical_json()).unwrap();
    assert_eq!(back, c);
    assert_eq!(back.content_hash(), c.content_hash());
    assert_ne!(c.content_hash(), "15e51225ee32624c");
    // a tree entered by hand: only its name and base are needed
    let text = r#"{"name": "x", "base": "pine"}"#;
    let t: CustomTree = serde_json::from_str(text).unwrap();
    assert_eq!(t, CustomTree::new("x", TreeBase::Pine));
    assert!(serde_json::from_str::<CustomTree>(r#"{"name": "x", "base": "pine", "bogus": 1}"#).is_err());
}

#[test]
fn bases_know_their_vanilla_twins_and_defaults() {
    for b in TreeBase::ALL {
        let mut t = CustomTree::new("x", b);
        if b == TreeBase::Shape {
            // (a shape tree carries its shape; the validator refuses one without)
            t.shape = Some(mc_worldgen_config::TreeShape::default());
        }
        assert!(t.problems().is_empty(), "{b:?}: {:?}", t.problems());
        let h = t.height();
        assert!(h[0] <= h[1]);
        if let Some(k) = b.vanilla() {
            assert_eq!(k.id(), b.id(), "the document names agree");
        }
    }
    // the generators' own numbers
    assert_eq!(TreeBase::Oak.default_height(), [4, 6]);
    assert_eq!(TreeBase::Birch.default_height(), [5, 7]);
    assert_eq!(TreeBase::Spruce.default_height(), [6, 9]);
    assert_eq!(TreeBase::Pine.default_height(), [7, 11]);
    assert_eq!(TreeBase::Swamp.default_height(), [5, 8]);
    assert_eq!(TreeBase::BigOak.default_height(), [5, 16]);
    assert_eq!(CustomTree::new("j", TreeBase::Jungle).log(), BlockState { id: 17, meta: 3 });
    assert_eq!(CustomTree::new("b", TreeBase::Birch).leaves(), BlockState { id: 18, meta: 2 });
}

#[test]
fn bad_trees_and_rules_are_refused_on_the_field() {
    let p = "band_biomes[0].decoration";
    assert_eq!(bad(&|d| d.custom_trees[1].name = "tall_birch".into()), [format!("{p}.custom_trees[1].name")]);
    assert_eq!(bad(&|d| d.custom_trees[0].name = "a b".into()), [format!("{p}.features[0].tree"), format!("{p}.custom_trees[0].name")]);
    assert_eq!(bad(&|d| d.custom_trees[0].height = Some([12, 8])), [format!("{p}.custom_trees[0].height")]);
    assert_eq!(bad(&|d| d.custom_trees[0].height = Some([2, 40])), [format!("{p}.custom_trees[0].height")]);
    // a parameter the base does not take
    assert_eq!(bad(&|d| d.custom_trees[0].bare = Some([1, 2])), [format!("{p}.custom_trees[0].bare")]);
    assert_eq!(bad(&|d| d.custom_trees[0].vines = Some(true)), [format!("{p}.custom_trees[0].vines")]);
    assert_eq!(bad(&|d| d.custom_trees[1].leaf_radius = Some(3)), [format!("{p}.custom_trees[1].leaf_radius")]);
    // the big oak stays inside the chunks a population has loaded
    assert_eq!(bad(&|d| {
        let mut t = CustomTree::new("big", TreeBase::BigOak);
        t.height = Some([5, 30]);
        d.custom_trees.push(t);
    }), [format!("{p}.custom_trees[2].height")]);
    assert_eq!(bad(&|d| d.custom_trees[0].log = Some(BlockState { id: 400, meta: 0 })), [format!("{p}.custom_trees[0].log.id")]);
    assert_eq!(bad(&|d| d.custom_trees[0].soil = vec![0]), [format!("{p}.custom_trees[0].soil[0]")]);
    assert_eq!(bad(&|d| d.custom_trees[0].leaves = Some(BlockState { id: 18, meta: 16 })), [format!("{p}.custom_trees[0].leaves")]);
    let mut many = vec![format!("{p}.features[0].tree"), format!("{p}.custom_trees")];
    many.extend((1..=MAX_CUSTOM_TREES).map(|i| format!("{p}.custom_trees[{i}].name")));
    assert_eq!(bad(&|d| d.custom_trees = vec![CustomTree::new("a", TreeBase::Oak); MAX_CUSTOM_TREES + 1]), many);
    // rules
    assert_eq!(bad(&|d| d.features[0].tree = Some("nope".into())), [format!("{p}.features[0].tree")]);
    assert_eq!(bad(&|d| d.features[2].tree = Some("tall_birch".into())), [format!("{p}.features[2].tree")]);
    assert_eq!(bad(&|d| d.features[0].min_y = Some(130)), [format!("{p}.features[0].max_y")]);
    assert_eq!(bad(&|d| d.features[0].y_blend = 100.0), [format!("{p}.features[0].y_blend")]);
    assert_eq!(bad(&|d| {
        d.features[0].max_y = None;
        d.features[0].y_jitter = None;
    }), [format!("{p}.features[0].y_blend")]);
    assert_eq!(bad(&|d| d.features[0].density = Some(DensityNoise { scale: 2.0, octaves: 2, cutoff: 0.0, soft: 0.3 })), [format!("{p}.features[0].density.scale")]);
    assert_eq!(bad(&|d| d.features[0].biomes = vec![999]), [format!("{p}.features[0].biomes[0]")]);
    assert_eq!(bad(&|d| d.features[0].slope_max = Some(-1)), [format!("{p}.features[0].slope_max")]);
    assert_eq!(bad(&|d| d.features[0].on = vec![0]), [format!("{p}.features[0].on[0]")]);
    assert_eq!(bad(&|d| d.features[1].lava_gap = Some(40)), [format!("{p}.features[1].lava_gap")]);
    assert_eq!(bad(&|d| d.features[2].lava_gap = Some(2)), [format!("{p}.features[2].lava_gap")]);
    assert_eq!(bad(&|d| d.features[2].place = Placement::CaveFloor), Vec::<String>::new());
    assert_eq!(bad(&|d| {
        d.features[2].feature = FeatureKind::Ore;
        d.features[2].place = Placement::CaveFloor;
    }), [format!("{p}.features[2].place")]);
    // a mix with no weight at all
    assert_eq!(bad(&|d| d.custom_trees.iter_mut().for_each(|t| t.weight = 0)), [format!("{p}.custom_trees")]);
}

/// Studio fix D: a giant jungle tree's leaf radius stops at 4 (its top ring would cross the population window), and a tree's log and leaves
/// must be blocks that can stand in the world (no sand or gravel leaves, no water, no chest).
#[test]
fn a_giant_jungle_radius_and_unsafe_log_or_leaf_blocks_are_refused() {
    let p = "band_biomes[0].decoration";
    let giant = |lr: i32| {
        move |d: &mut DecorationExt| {
            let mut t = CustomTree::new("giant", TreeBase::GiantJungle);
            t.leaf_radius = Some(lr);
            d.custom_trees.push(t);
        }
    };
    assert!(bad(&giant(4)).is_empty());
    assert_eq!(bad(&giant(5)), [format!("{p}.custom_trees[2].leaf_radius")]);
    for id in [12, 13, 9, 54] {
        assert_eq!(bad(&|d| d.custom_trees[0].leaves = Some(BlockState { id, meta: 0 })), [format!("{p}.custom_trees[0].leaves.id")], "leaves {id}");
        assert_eq!(bad(&|d| d.custom_trees[0].log = Some(BlockState { id, meta: 0 })), [format!("{p}.custom_trees[0].log.id")], "log {id}");
    }
    // planks, logs and the second leaf family stay fine
    assert!(bad(&|d| d.custom_trees[0].log = Some(BlockState { id: 162, meta: 0 })).is_empty());
    assert!(bad(&|d| d.custom_trees[0].leaves = Some(BlockState { id: 161, meta: 0 })).is_empty());
}
