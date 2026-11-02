//! Surface rules v2, strata and distance conditions in the config (WG-SURF2): keys leave the document while unused, the file format, validation.

use mc_worldgen_config::*;

fn base() -> WorldgenConfig {
    let mut c = WorldgenConfig::vanilla();
    let mut a = BandBiome::frozen_peaks();
    a.name = "grand_peaks".into();
    a.id = 40;
    a.decorator.biome = 40;
    a.surface_rules = vec![SurfaceRule::new(1, 1), SurfaceRule::new(2, 3)];
    c.gen.band_biomes = vec![a];
    c.gen.layers.placements = vec![BiomePlacement { biome: 40, climate: Climate::Any, weight: 1.0 }];
    c
}

fn bad(edit: &dyn Fn(&mut BandBiome)) -> Vec<String> {
    let mut c = base();
    edit(&mut c.gen.band_biomes[0]);
    let mut v: Vec<String> = c.validate().iter().map(|i| i.path.clone()).collect();
    v.dedup();
    v
}

#[test]
fn unused_keys_leave_the_document_and_the_hash() {
    let plain = serde_json::to_value(SurfaceRule::new(1, 1)).unwrap();
    assert_eq!(plain.as_object().unwrap().keys().collect::<Vec<_>>(), ["filler", "top"]);
    let b = serde_json::to_value(&base().gen.band_biomes[0]).unwrap();
    assert!(b.get("strata").is_none());
    // an explicit "nothing" equals absent
    let mut c = base();
    let h = c.content_hash();
    c.gen.band_biomes[0].strata = Vec::new();
    c.gen.band_biomes[0].surface_rules[0].snow_layer = false;
    assert_eq!(c.content_hash(), h);
    // and a used key changes it
    c.gen.band_biomes[0].surface_rules[0].top_meta = Some(1);
    assert_ne!(c.content_hash(), h);
}

#[test]
fn the_new_keys_round_trip_through_the_file_format() {
    let mut c = base();
    let r = &mut c.gen.band_biomes[0].surface_rules[0];
    r.top_meta = Some(11);
    r.filler_meta = Some(3);
    r.depth = Some(4);
    r.y_blend = Some(12.0);
    r.y_jitter = Some(NoiseTerm::new(48.0, 10.0, 2));
    r.ocean_distance = Some(DistRange { min: Some(2.0), max: Some(40.0) });
    r.distance = Some(DistanceCond { to: DistanceTarget::Ids(vec![7, 11]), min: None, max: Some(30.0) });
    r.snow_layer = true;
    r.under_water = Some(UnderWater { block: 82, meta: 0 });
    let mut s = Strata::new(vec![StrataBand::new(172, 0, 2), StrataBand::new(159, 8, 1)]);
    s.min_y = Some(60);
    s.tilt = 0.5;
    s.wobble = Some(NoiseTerm::new(160.0, 2.0, 2));
    s.shuffle = true;
    c.gen.band_biomes[0].strata = vec![s];
    assert!(c.validate().is_empty(), "{:?}", c.validate());
    let text = serde_json::to_string(&c.gen).unwrap();
    let back: GenConfig = serde_json::from_str(&text).unwrap();
    assert!(back == c.gen);
    assert!(text.contains("\"ids\":[7,11]") && text.contains("\"ocean_distance\""));
    // the target keywords
    assert_eq!(serde_json::to_string(&DistanceTarget::Ocean).unwrap(), "\"ocean\"");
    assert!(DistanceTarget::Ocean.members()[24] && !DistanceTarget::Land.members()[0] && DistanceTarget::Land.members()[1] && DistanceTarget::River.members()[11]);
}

#[test]
fn v2_fields_and_strata_are_checked() {
    assert_eq!(bad(&|b| b.surface_rules[0].top_meta = Some(16)), ["band_biomes[0].surface_rules[0].top_meta"]);
    assert_eq!(bad(&|b| b.surface_rules[0].y_blend = Some(0.0)), ["band_biomes[0].surface_rules[0].y_blend"]);
    assert_eq!(bad(&|b| b.surface_rules[0].depth = Some(0)), ["band_biomes[0].surface_rules[0].depth"]);
    assert_eq!(bad(&|b| b.surface_rules[0].y_jitter = Some(NoiseTerm::new(1.0, 5.0, 2))), ["band_biomes[0].surface_rules[0].y_jitter.scale"]);
    assert_eq!(
        bad(&|b| b.surface_rules[0].ocean_distance = Some(DistRange { min: Some(30.0), max: Some(10.0) })),
        ["band_biomes[0].surface_rules[0].ocean_distance.max"]
    );
    assert_eq!(
        bad(&|b| b.surface_rules[1].distance = Some(DistanceCond { to: DistanceTarget::Ids(vec![]), min: None, max: Some(9.0) })),
        ["band_biomes[0].surface_rules[1].distance.to"]
    );
    assert_eq!(bad(&|b| b.surface_rules[0].under_water = Some(UnderWater { block: 0, meta: 0 })), ["band_biomes[0].surface_rules[0].under_water.block"]);
    let strata = |f: &dyn Fn(&mut Strata)| {
        let mut s = Strata::new(vec![StrataBand::new(172, 0, 2)]);
        f(&mut s);
        s
    };
    assert_eq!(bad(&|b| b.strata = vec![strata(&|s| s.bands.clear())]), ["band_biomes[0].strata[0].bands"]);
    assert_eq!(bad(&|b| b.strata = vec![strata(&|s| s.bands[0].thickness = 0)]), ["band_biomes[0].strata[0].bands[0].thickness"]);
    assert_eq!(bad(&|b| b.strata = vec![strata(&|s| s.bands[0].block = 0)]), ["band_biomes[0].strata[0].bands[0].block"]);
    assert_eq!(bad(&|b| b.strata = vec![strata(&|s| s.bands[0].meta = 16)]), ["band_biomes[0].strata[0].bands[0].meta"]);
    assert_eq!(bad(&|b| b.strata = (0..5).map(|_| strata(&|_| {})).collect()), ["band_biomes[0].strata"]);
    assert_eq!(
        bad(&|b| {
            b.strata = vec![strata(&|s| {
                s.min_y = Some(90);
                s.max_y = Some(50);
            })]
        }),
        ["band_biomes[0].strata[0].max_y"]
    );
}
