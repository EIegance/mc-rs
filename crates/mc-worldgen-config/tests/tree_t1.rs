//! TREES-T1 in the config: the new tree keys (`leaf_keep`, `decor`, the wider `leaf_radius` and `height`) load next to old documents, print only when
//! set, refuse unknown keys and bad numbers on their own field.

use mc_worldgen_config::*;

fn config(trees: Vec<CustomTree>) -> WorldgenConfig {
    let mut c = WorldgenConfig::vanilla();
    let mut a = BandBiome::frozen_peaks();
    a.name = "glade".into();
    a.id = 40;
    a.decorator.biome = 40;
    a.base_height = Some(0.2);
    a.height_variation = Some(0.4);
    a.decoration = Some(DecorationExt { custom_trees: trees, ..DecorationExt::default() });
    c.gen.band_biomes = vec![a];
    c.gen.layers.placements = vec![BiomePlacement { biome: 40, climate: Climate::Any, weight: 1.0 }];
    c
}

fn problems(t: CustomTree) -> Vec<String> {
    let mut v: Vec<String> = config(vec![t]).validate().iter().map(|i| i.path.replace("band_biomes[0].decoration.custom_trees[0].", "")).collect();
    v.dedup();
    v
}

#[test]
fn an_old_tree_document_loads_and_prints_as_before() {
    let old = r#"{"name": "a", "base": "oak", "height": [4, 6], "leaf_radius": 2, "log": {"id": 17}}"#;
    let t: CustomTree = serde_json::from_str(old).unwrap();
    assert_eq!((t.leaf_keep, t.decor), (None, None));
    let back = serde_json::to_value(&t).unwrap();
    assert_eq!(back, serde_json::from_str::<serde_json::Value>(old).unwrap());
    let keys: Vec<String> = serde_json::to_value(CustomTree::new("a", TreeBase::Oak)).unwrap().as_object().unwrap().keys().cloned().collect();
    assert_eq!(keys.len(), 2, "{keys:?}");
    // a hash of a config without the new keys is the one it was
    assert_eq!(WorldgenConfig::vanilla().content_hash(), "15e51225ee32624c");
}

#[test]
fn the_new_keys_round_trip_and_unknown_ones_are_refused() {
    let doc = r#"{"name": "a", "base": "birch", "leaf_keep": 0.6, "decor": {"vines": {"trunk": 0.5}, "snow": {"mode": "always"}, "base_block": {"block": {"id": 48}}}}"#;
    let t: CustomTree = serde_json::from_str(doc).unwrap();
    let d = t.decor.unwrap();
    assert_eq!(t.leaf_keep, Some(0.6));
    assert_eq!(d.vines, Some(VineDecor { trunk: 0.5, ..VineDecor::default() }), "an absent number reads its frozen default");
    assert_eq!(d.snow.unwrap().mode, SnowMode::Always);
    assert_eq!(d.base_block.unwrap().block, BlockState { id: 48, meta: 0 });
    let again: CustomTree = serde_json::from_value(serde_json::to_value(&t).unwrap()).unwrap();
    assert_eq!(again, t);
    for bad in [
        r#"{"name": "a", "base": "oak", "decor": {"moss": {}}}"#,
        r#"{"name": "a", "base": "oak", "decor": {"vines": {"colour": 1}}}"#,
        r#"{"name": "a", "base": "oak", "leafkeep": 0.5}"#,
        r#"{"name": "a", "base": "oak", "decor": {"snow": {"mode": "sometimes"}}}"#,
    ] {
        assert!(serde_json::from_str::<CustomTree>(bad).is_err(), "{bad}");
    }
    assert!(config(vec![t]).validate().is_empty(), "valid");
}

#[test]
fn the_new_numbers_are_checked_on_their_field() {
    let mut t = CustomTree::new("a", TreeBase::Oak);
    t.leaf_keep = Some(1.2);
    assert_eq!(problems(t), ["leaf_keep"]);
    let mut t = CustomTree::new("a", TreeBase::Oak);
    t.leaf_keep = Some(-0.1);
    assert_eq!(problems(t), ["leaf_keep"]);
    // a base without leaves of its own does not take it
    let mut t = CustomTree::new("a", TreeBase::FallenLog);
    t.leaf_keep = Some(0.5);
    assert_eq!(problems(t), ["leaf_keep"]);
    let mut t = CustomTree::new("a", TreeBase::Oak);
    t.decor = Some(TreeDecor { snow: Some(SnowDecor { mode: SnowMode::Always, chance: 2.0 }), ..TreeDecor::default() });
    assert_eq!(problems(t), ["decor.snow.chance"]);
    let mut t = CustomTree::new("a", TreeBase::Oak);
    t.decor = Some(TreeDecor { base_block: Some(BaseBlock { block: BlockState { id: 9999, meta: 0 }, radius: 1, chance: 0.5 }), ..TreeDecor::default() });
    assert_eq!(problems(t), ["decor.base_block.block.id"]);
    // every base takes decorations (a huge mushroom and the free-form shape too)
    for b in TreeBase::ALL {
        let mut t = CustomTree::new("a", b);
        if b == TreeBase::Shape {
            t.shape = Some(TreeShape::default());
        }
        t.decor = Some(TreeDecor { vines: Some(VineDecor::default()), cocoa: Some(CocoaDecor::default()), mushrooms: Some(MushroomDecor::default()), snow: Some(SnowDecor::default()), fallen_leaves: Some(FallenLeaves::default()), fallen_logs: Some(FallenLogs::default()), base_block: Some(BaseBlock::default()) });
        assert!(problems(t).is_empty(), "{b:?}");
    }
}

#[test]
fn the_leaf_radius_and_the_height_have_a_range_on_the_bases_that_gained_them() {
    for (base, lo, hi) in [(TreeBase::Pine, 1, 6), (TreeBase::GiantJungle, 1, 5), (TreeBase::BigOak, 2, 4), (TreeBase::Oak, 1, 4), (TreeBase::JungleBush, 1, 3)] {
        assert_eq!(base.leaf_radius_range(), (lo, hi));
        assert!(base.takes(TreeParam::LeafRadius));
        for r in lo..=hi {
            let mut t = CustomTree::new("a", base);
            t.leaf_radius = Some(r);
            assert!(problems(t).is_empty(), "{base:?} {r}");
        }
        for r in [lo - 1, hi + 1] {
            let mut t = CustomTree::new("a", base);
            t.leaf_radius = Some(r);
            assert_eq!(problems(t), ["leaf_radius"], "{base:?} {r}");
        }
    }
    assert_eq!(TreeBase::BigOak.default_leaf_radius(), 3);
    assert!(!TreeBase::Spruce.takes(TreeParam::LeafRadius) && !TreeBase::MegaSpruce.takes(TreeParam::LeafRadius));
    // the bush's height range: 1 to 4 logs
    let mut t = CustomTree::new("b", TreeBase::JungleBush);
    assert_eq!(t.height(), [1, 1]);
    t.height = Some([1, 4]);
    assert!(problems(t.clone()).is_empty());
    t.height = Some([1, 5]);
    assert_eq!(problems(t.clone()), ["height"]);
    t.height = Some([3, 2]);
    assert_eq!(problems(t), ["height"]);
}

/// The foot block lies in the ground: a fluid, a falling block, fire or a tile-entity block is refused on its field; a solid block passes.
#[test]
fn the_foot_block_must_be_solid_and_stay_put() {
    let with = |id: i32| {
        let mut t = CustomTree::new("a", TreeBase::Oak);
        t.decor = Some(TreeDecor { base_block: Some(BaseBlock { block: BlockState { id, meta: 0 }, radius: 1, chance: 0.5 }), ..TreeDecor::default() });
        t
    };
    for bad in [8, 9, 10, 11, 12, 13, 51, 54, 52, 145] {
        assert!(problems(with(bad)).contains(&"decor.base_block.block.id".to_string()), "{bad}: {:?}", problems(with(bad)));
    }
    for good in [1, 3, 4, 5, 48, 82, 98] {
        assert!(problems(with(good)).is_empty(), "{good}: {:?}", problems(with(good)));
    }
}
