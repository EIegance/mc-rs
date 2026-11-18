//! WG-PRESETS-D: the eight wild biomes, one preset each (`presets/wilds.rs`): every one is listed, validates with no issue, round-trips, and
//! holds exactly one biome with its own placement row.

use mc_worldgen_config::*;
use std::collections::BTreeSet;

/// (preset, biome name, title)
const WILDS: [(&str, &str, &str); 8] = [
    ("alpine-tarns", "alpine_tarns", "Alpine Tarns"),
    ("maple-ridges", "maple_ridges", "Maple Ridges"),
    ("terraced-hills", "terraced_hills", "Terraced Hills"),
    ("red-arches", "red_arches", "Red Arches"),
    ("basalt-shore", "basalt_shore", "Basalt Shore"),
    ("fungal-hollow", "fungal_hollow", "Fungal Hollow"),
    ("dune-sea", "dune_sea", "Dune Sea"),
    ("ice-needles", "ice_needles", "Ice Needles"),
];

#[test]
fn every_wild_biome_preset_is_listed_validates_and_round_trips() {
    let mut hashes = BTreeSet::new();
    for (id, name, title) in WILDS {
        let p = preset(id).unwrap_or_else(|| panic!("preset {id}"));
        let info = PRESETS.iter().find(|i| i.id == id).unwrap_or_else(|| panic!("{id} is listed"));
        assert_eq!(info.title, title, "{id}");
        assert!(PLACE_PRESET_IDS.contains(&id), "{id}");
        assert_eq!(p.name, id);
        assert!(p.validate().is_empty(), "{id}: {:?}", p.validate());
        assert!(validate(&p.gen).is_empty(), "{id}: {:?}", validate(&p.gen));
        assert_eq!(WorldgenConfig::load(&p.canonical_json()).unwrap(), p, "{id}");
        assert_eq!(WorldgenConfig::load(&p.pretty_json()).unwrap().content_hash(), p.content_hash(), "{id}");
        assert_ne!(p.content_hash(), WorldgenConfig::vanilla().content_hash(), "{id} is not vanilla");
        assert!(hashes.insert(p.content_hash_full()), "{id} hashes like another wild biome");
        // one biome (the first custom id), named as the table says, with the vanilla world height
        let c = &p.gen;
        assert_eq!(c.band_biomes.len(), 1, "{id}");
        let b = &c.band_biomes[0];
        assert_eq!((b.id, b.name.as_str(), b.title.as_str()), (40, name, title), "{id}");
        assert_eq!(b.decorator.biome, 40, "{id}");
        assert_eq!(c.terrain.max_height, 128, "{id}");
        // exactly one placement: a rare variant of a vanilla biome, or (the shore) a shore variant
        let rare = c.layers.rare_variants.iter().filter(|v| v.biome == 40).count();
        let shore = c.layers.shore_variants.iter().filter(|v| v.biome == 40).count();
        let region = c.layers.regions.iter().filter(|r| r.interior.biomes() == [40]).count();
        assert_eq!(rare + shore + region, 1, "{id}");
        assert_eq!(shore == 1, id == "basalt-shore", "{id}");
        assert_eq!(region == 1, id == "alpine-tarns", "{id}");
        // every formation of the preset belongs to the biome (by its biome filter or by a distance to it)
        for f in &c.formations {
            let near = f.filter.distance.iter().any(|d| matches!(&d.to, DistanceTarget::Ids(ids) if ids == &[40]));
            assert!(f.filter.biomes == [40] || near, "{id}: {}", f.name);
        }
    }
    // vanilla is untouched
    assert_eq!(WorldgenConfig::vanilla().content_hash(), "15e51225ee32624c");
}

#[test]
fn the_alpine_tarns_are_a_grand_bowl_with_big_lakes_rocks_and_sparse_conifers() {
    let c = preset("alpine-tarns").unwrap().gen;
    let sea = c.terrain.sea_level;
    let b = c.band_biome_named("alpine_tarns").unwrap();
    // one big region (not a scatter of small cells), 700+ blocks across, rivers kept out
    let r = &c.layers.regions[0];
    assert!(r.radius[0] >= 350.0 && r.rivers == RiverMode::Avoid);
    // the lake is the terrain: a curve on the region's radial distance that goes far below the water line and climbs high above it, no stamped lakes
    let bowl = b.layers.iter().find(|l| l.name == "Tarn bowl").unwrap();
    assert!(matches!(&bowl.kind, LayerKind::Curve { input: CurveSource::Region { field }, points, .. }
        if field == "radial" && points.iter().any(|p| p.offset <= -30.0) && points.iter().any(|p| p.offset >= 20.0)));
    assert!(b.layers.iter().any(|l| l.name == "Lake divide"));
    assert!(!b.decorator.place_lakes);
    assert!(!b.decoration.as_ref().unwrap().features.iter().any(|r| r.feature == FeatureKind::WaterLake));
    let crags = b.layers.iter().find(|l| l.name == "Crags").unwrap();
    assert!(matches!(crags.kind, LayerKind::Noise { shape: NoiseShape::Ridged, .. }) && crags.masks.iter().any(|m| matches!(m, LayerMask::Height { .. })));
    // shingle at the water line, rock on the faces, scree under them
    let has = |top: i32, f: &dyn Fn(&SurfaceRule) -> bool| b.surface_rules.iter().any(|s| s.top == top && f(s));
    assert!(has(13, &|s| s.min_y == Some(sea - 2) && s.max_y == Some(sea + 1)));
    assert!(has(1, &|s| s.min_slope.is_some()) && has(13, &|s| s.min_slope.is_some() && s.max_slope.is_some()));
    // the trees come from rules only, and the mix is custom conifers
    let d = b.decoration.as_ref().unwrap();
    assert!(b.decorator.tree_attempts < 0.0 && d.trees.is_empty());
    assert!(d.custom_trees.iter().any(|t| t.base == TreeBase::Spruce && t.radius == Some([1, 2])) && d.custom_trees.iter().any(|t| t.base == TreeBase::Pine));
    assert!(d.features.iter().any(|r| r.feature == FeatureKind::Tree && r.count <= 1.0 && r.density.is_some()));
    // boulders of three kinds, all on dry ground (none in the water)
    assert_eq!(c.formations.iter().filter(|f| f.kind == FormationKind::Boulder).count(), 3);
    assert!(c.formations.iter().all(|f| f.filter.ground_y.is_some_and(|g| g.min.is_some_and(|m| m > sea as f32))));
}

#[test]
fn the_wild_biomes_differ_in_blocks_and_colours() {
    let biomes: Vec<BandBiome> = WILDS.iter().map(|(id, ..)| preset(id).unwrap().gen.band_biomes[0].clone()).collect();
    let colours: BTreeSet<(u32, u32)> = biomes.iter().map(|b| (b.colors.grass, b.colors.foliage)).collect();
    assert!(colours.len() >= 7, "{colours:?}");
    let by = |name: &str| biomes.iter().find(|b| b.name == name).unwrap();
    // the autumn canopy is the foliage colour: more red than green
    let f = by("maple_ridges").colors.foliage;
    assert!((f >> 16) & 0xFF > (f >> 8) & 0xFF);
    assert!(by("ice_needles").snowy && by("ice_needles").top_block == 80);
    assert!(!by("dune_sea").rainy && !by("red_arches").rainy);
    assert_eq!(by("red_arches").top_block, 172);
    assert!(by("basalt_shore").surface_rules.iter().any(|s| s.top == 159 && s.top_meta == Some(15)));
    assert!(by("fungal_hollow").surface_rules.iter().any(|s| s.top == 110));
}
