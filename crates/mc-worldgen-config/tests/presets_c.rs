//! WG-PRESETS-C (PRESETS-3): the config side of the two massifs, the New Lands, the four cave worlds, and the noise domain warp.

use mc_worldgen_config::*;
use std::collections::BTreeSet;

const NEW: [&str; 11] = [
    "jagged-peaks",
    "jagged-peaks-tall",
    "stony-peaks",
    "stony-peaks-tall",
    "peaks-and-valleys",
    "peaks-and-valleys-tall",
    "new-lands",
    "winding-caverns",
    "cheese-hollows",
    "underground-rivers",
    "cathedral-halls",
];

fn g(id: &str) -> GenConfig {
    preset(id).unwrap_or_else(|| panic!("preset {id}")).gen
}

#[test]
fn every_new_preset_validates_round_trips_and_hashes_apart() {
    let mut hashes = BTreeSet::new();
    for id in PLACE_PRESET_IDS {
        hashes.insert(preset(id).unwrap().content_hash_full());
    }
    assert_eq!(hashes.len(), PLACE_PRESET_IDS.len(), "every place preset hashes differently");
    for id in NEW {
        let p = preset(id).unwrap_or_else(|| panic!("preset {id}"));
        assert!(PRESETS.iter().any(|i| i.id == id) && PLACE_PRESET_IDS.contains(&id), "{id} is listed");
        assert_eq!(p.name, id);
        assert!(p.validate().is_empty(), "{id}: {:?}", p.validate());
        assert_eq!(WorldgenConfig::load(&p.canonical_json()).unwrap(), p, "{id}");
        assert_eq!(WorldgenConfig::load(&p.pretty_json()).unwrap().content_hash(), p.content_hash(), "{id}");
        assert_ne!(p.content_hash(), WorldgenConfig::vanilla().content_hash(), "{id} is not vanilla");
        let c = &p.gen;
        let ids: BTreeSet<i32> = c.band_biomes.iter().map(|b| b.id).collect();
        let names: BTreeSet<&str> = c.band_biomes.iter().map(|b| b.name.as_str()).collect();
        assert_eq!((ids.len(), names.len()), (c.band_biomes.len(), c.band_biomes.len()), "{id}");
        assert!(c.band_biomes.len() <= 32, "{id}");
        assert_eq!(c.terrain.max_height > 256, id.ends_with("-tall"), "{id}: tall presets need a tall world, the others not");
    }
    // the older presets are what they were
    assert_eq!(WorldgenConfig::vanilla().content_hash(), "15e51225ee32624c");
    assert_eq!(g("wonders").band_biomes.len(), 23);
    assert_eq!(g("wonders-plus").band_biomes.len(), 32);
}

#[test]
fn the_massifs_are_ringed_regions_with_river_valleys_warped_crags_and_troughs() {
    for (id, name, core, cold) in [("jagged-peaks", "Jagged Peaks", "jagged_peaks", true), ("stony-peaks", "Stony Peaks", "stony_peaks", false)] {
        let c = g(id);
        assert_eq!(c.layers.regions.len(), 1, "{id}");
        let r = &c.layers.regions[0];
        assert_eq!((r.name.as_str(), r.rivers), (name, RiverMode::Normal));
        assert!(r.max_extent() * 2.0 <= r.spacing as f32, "{id}");
        // the rivers: kept out of the peaks and the belt round them, valleys in the meadow belt
        let mode = |b: i32| c.layers.biome_rivers.iter().find(|e| e.biome == b).map(|e| (e.rivers, e.width));
        let RegionInterior::Rings { rings, .. } = &r.interior else { panic!("{id}: rings") };
        assert_eq!(mode(rings[0].biome), Some((RiverMode::Avoid, None)), "{id}");
        assert_eq!(mode(rings[1].biome), Some((RiverMode::Avoid, None)), "{id}");
        assert_eq!(mode(rings[2].biome), Some((RiverMode::Valley, Some(160.0))), "{id}");
        let RegionInterior::Rings { rings, wobble } = &r.interior else { panic!("{id}: rings") };
        assert_eq!(rings.len(), 3);
        assert!(*wobble > 0.0 && rings[0].from == 0.0 && rings[2].to == 1.0);
        let peaks = c.band_biome_named(core).unwrap();
        assert_eq!(peaks.id, rings[0].biome);
        // the dome reads the region, the crags are warped ridged noise only high up, the troughs a warped-noise curve that fades out at the rim
        let dome = peaks.layers.iter().find(|l| l.name == "Massif dome").unwrap();
        assert!(matches!(&dome.kind, LayerKind::Curve { input: CurveSource::Region { field }, .. } if field == "radial"));
        let crags = peaks.layers.iter().find(|l| l.name == "Crags").unwrap();
        assert!(matches!(crags.kind, LayerKind::Noise { shape: NoiseShape::Ridged, warp, .. } if warp > 0.0), "{id}");
        assert!(crags.masks.iter().any(|m| matches!(m, LayerMask::Height { .. })));
        let troughs = peaks.layers.iter().find(|l| l.name == "Glacial troughs").unwrap();
        assert!(matches!(&troughs.kind, LayerKind::Curve { input: CurveSource::Noise { warp, .. }, points, .. } if *warp > 0.0 && points.iter().any(|p| p.offset < -20.0)));
        assert!(troughs.masks.iter().any(|m| matches!(m, LayerMask::Region { .. })));
        // every belt shares the dome and the troughs (the same salts), so the ground runs on across the belts
        for ring in rings {
            let b = c.band_biomes.iter().find(|b| b.id == ring.biome).unwrap();
            let salts: Vec<Option<u32>> = b.layers.iter().filter(|l| l.name == "Massif dome" || l.name == "Glacial troughs").map(|l| l.salt).collect();
            assert_eq!(salts, [Some(81), Some(82)], "{id}: {}", b.name);
        }
        // the surface: rock on the faces, scree on the slopes, snow and ice only on the cold one
        let has = |top: i32, f: &dyn Fn(&SurfaceRule) -> bool| peaks.surface_rules.iter().any(|s| s.top == top && f(s));
        assert!(has(1, &|s| s.min_slope.is_some()) && has(13, &|s| s.min_slope.is_some() && s.max_slope.is_some()), "{id}");
        assert_eq!(has(80, &|s| s.snow_layer), cold, "{id}");
        assert_eq!(has(79, &|_| true), cold, "{id}");
        assert_eq!(c.bands.len(), usize::from(cold), "{id}: the snow band");
        if !cold {
            assert!(!peaks.strata.is_empty() && peaks.strata[0].bands.iter().all(|b| [1, 13, 159].contains(&b.block)));
        }
    }
    // the tall twins are taller and wider
    for (a, b) in [("jagged-peaks", "jagged-peaks-tall"), ("stony-peaks", "stony-peaks-tall")] {
        let (ra, rb) = (g(a).layers.regions[0].clone(), g(b).layers.regions[0].clone());
        assert!(rb.radius[0] > ra.radius[0]);
    }
    // the combined preset holds both massifs apart and the three lands
    let c = g("peaks-and-valleys");
    assert_eq!(c.layers.regions.len(), 2);
    assert_eq!(c.layers.regions[1].allow.not_within, 512);
    assert_eq!(c.layers.rare_variants.len(), 3);
}

#[test]
fn the_new_lands_are_placed_the_way_the_doc_says() {
    let c = g("new-lands");
    let names: Vec<&str> = c.band_biomes.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, ["sandstone_canyons", "atoll", "highland_lochs"]);
    let id = |n: &str| c.band_biome_named(n).unwrap().id;
    let variant = |n: &str| c.layers.rare_variants.iter().find(|v| v.biome == id(n)).unwrap_or_else(|| panic!("{n}")).clone();
    assert_eq!((variant("sandstone_canyons").parents, variant("sandstone_canyons").odds), (vec![2], 4.0));
    assert_eq!((variant("atoll").parents, variant("atoll").odds), (vec![0], 7.0));
    assert_eq!((variant("highland_lochs").parents, variant("highland_lochs").odds), (vec![5, 3], 5.0));
    // the canyons: slot canyons round the rivers, sandstone bands, no trees
    let river = |n: &str| c.layers.biome_rivers.iter().find(|r| r.biome == id(n)).unwrap().rivers;
    assert_eq!((river("sandstone_canyons"), river("atoll")), (RiverMode::Canyon, RiverMode::Avoid));
    let canyons = c.band_biome_named("sandstone_canyons").unwrap();
    assert!(canyons.strata[0].bands.iter().all(|b| b.block == 24 || b.block == 159) && !canyons.rainy && canyons.decorator.tree_attempts < 0.0);
    // the atoll sits below the sea with a ring curve that rises over it
    let atoll = c.band_biome_named("atoll").unwrap();
    assert!(atoll.base_height.unwrap() < 0.0);
    let ring = atoll.layers.iter().find(|l| l.name == "Reef ring").unwrap();
    assert!(matches!(&ring.kind, LayerKind::Curve { input: CurveSource::Interior { .. }, points, .. } if points.iter().any(|p| p.offset > 1.0) && points[0].offset < 0.0));
    // the lochs: basins that reach below the sea, shingle shores, boulders
    let lochs = c.band_biome_named("highland_lochs").unwrap();
    let basins = lochs.layers.iter().find(|l| l.name == "Loch basins").unwrap();
    assert!(matches!(&basins.kind, LayerKind::Curve { points, .. } if points[0].offset <= -15.0));
    assert!(lochs.surface_rules.iter().any(|s| s.top == 13 && s.min_y.is_some() && s.max_y.is_some()));
    assert_eq!(c.formations.len(), 1);
    assert_eq!(c.formations[0].filter.biomes, [id("highland_lochs")]);
}

#[test]
fn the_cave_presets_apply_validate_on_both_pages_and_differ() {
    let base = CarverConfig::default();
    let deep_base = DeepConfig::default().carvers;
    let mut seen = Vec::new();
    for id in ["winding-caverns", "cheese-hollows", "underground-rivers", "cathedral-halls"] {
        let p = CAVE_PRESETS.iter().find(|p| p.id == id).unwrap();
        assert!(!p.deep_only);
        for (deep, b) in [(false, &base), (true, &deep_base)] {
            let k = apply_cave_preset(b, id, deep).unwrap();
            assert!(!k.extra.is_empty() && k != *b, "{id}");
            assert_eq!(matching_cave_preset(&k, deep), Some(id));
            assert_eq!(apply_cave_preset(&k, id, deep).unwrap(), k, "applying twice changes nothing");
            let mut cfg = GenConfig::default();
            if deep {
                cfg.deep.carvers = k.clone();
            } else {
                cfg.carvers = k.clone();
            }
            assert!(validate(&cfg).is_empty(), "{id} (deep {deep}): {:?}", validate(&cfg));
            // the vanilla caves stay in every one of them
            assert!(k.caves.enabled && k.ravines.enabled, "{id}");
            if !deep {
                seen.push(k);
            }
        }
    }
    assert!(seen.iter().enumerate().all(|(i, a)| seen.iter().skip(i + 1).all(|b| a != b)));
    let kinds = |id: &str| apply_cave_preset(&base, id, false).unwrap().extra.iter().map(|e| e.kind).collect::<Vec<_>>();
    assert_eq!(kinds("winding-caverns"), [ExtraKind::NoiseCaves, ExtraKind::Caverns]);
    assert_eq!(kinds("cheese-hollows"), [ExtraKind::Cheese, ExtraKind::Noodles]);
    assert_eq!(kinds("underground-rivers"), [ExtraKind::Tubes, ExtraKind::FluidZone]);
    assert_eq!(kinds("cathedral-halls"), [ExtraKind::Recipe, ExtraKind::Shafts]);
    // the simple two place no block but gravel; the rivers are water
    let simple: Vec<i32> = ["winding-caverns", "cheese-hollows"].iter().flat_map(|id| apply_cave_preset(&base, id, false).unwrap().extra).flat_map(|e| e.rules).map(|r| r.block).collect();
    assert!(simple.iter().all(|&b| b == 13), "{simple:?}");
    let rivers = apply_cave_preset(&base, "underground-rivers", false).unwrap();
    assert!(rivers.extra.iter().all(|e| e.fill == Fill::Water));
}

#[test]
fn the_noise_warp_is_absent_at_zero_and_round_trips() {
    let plain = TerrainLayer::new(LayerKind::Noise { shape: NoiseShape::Ridged, scale: 160.0, octaves: 4, amplitude: 50.0, warp: 0.0 });
    let warped = TerrainLayer::new(LayerKind::Noise { shape: NoiseShape::Ridged, scale: 160.0, octaves: 4, amplitude: 50.0, warp: 40.0 });
    let (jp, jw) = (serde_json::to_string(&plain).unwrap(), serde_json::to_string(&warped).unwrap());
    assert!(!jp.contains("warp") && jw.contains("\"warp\":40.0"), "{jp} {jw}");
    assert_eq!(serde_json::from_str::<TerrainLayer>(&jw).unwrap(), warped);
    assert_eq!(serde_json::from_str::<TerrainLayer>(&jp).unwrap(), plain);
    // the compiled node carries the parameter only when set, and a graph with it converts back to a warped layer
    let (gp, gw) = (compile_terrain(std::slice::from_ref(&plain)).unwrap().graph, compile_terrain(std::slice::from_ref(&warped)).unwrap().graph);
    let node = |g: &Graph| g.nodes.iter().find(|n| n.kind == NodeKind::Noise).unwrap().clone();
    assert!(node(&gp).opt("warp").is_none() && node(&gw).opt("warp") == Some(40.0));
    assert_ne!(gp.semantic_key(), gw.semantic_key());
    let back = layers_from_graph(&gw);
    assert!(matches!(back[0].kind, LayerKind::Noise { warp: 40.0, .. }), "{back:?}");
    // the curve source too
    let curve = TerrainLayer::new(LayerKind::Curve { input: CurveSource::Noise { scale: 400.0, octaves: 2, warp: 120.0 }, points: vec![CurvePoint { at: -1.0, offset: -30.0 }, CurvePoint { at: 1.0, offset: 0.0 }], smooth: true });
    let gc = compile_terrain(std::slice::from_ref(&curve)).unwrap().graph;
    assert_eq!(node(&gc).opt("warp"), Some(120.0));
    assert_eq!(layers_from_graph(&gc)[0].kind, curve.kind);
    // out of range is refused
    let mut b = BandBiome::frozen_peaks();
    b.layers = vec![TerrainLayer::new(LayerKind::Noise { shape: NoiseShape::Plain, scale: 160.0, octaves: 2, amplitude: 10.0, warp: 300.0 })];
    let cfg = GenConfig { band_biomes: vec![b], ..GenConfig::default() };
    assert!(validate(&cfg).iter().any(|i| i.path.contains("warp")), "{:?}", validate(&cfg));
}
