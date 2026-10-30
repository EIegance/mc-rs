//! WG-INTERIOR: the interior rise in the config document: absent = the old text and hash, present = round-trip, validation, packs.

use mc_worldgen_config::pack::{read_pack, write_pack, PackMeta};
use mc_worldgen_config::*;

fn with_rise() -> WorldgenConfig {
    let mut c = WorldgenConfig::vanilla();
    let mut a = BandBiome::frozen_peaks();
    a.name = "valley".into();
    a.id = 40;
    a.decorator.biome = 40;
    let mut r = InteriorRise::new(40.0, 240.0, 120.0);
    r.easing = Easing::Custom;
    r.curve = vec![CurvePoint { at: 0.0, offset: 0.0 }, CurvePoint { at: 0.5, offset: 0.2 }, CurvePoint { at: 1.0, offset: 1.0 }];
    r.summit = Some(SummitNoise { ridged: true, scale: 64.0, amplitude: 20.0, octaves: 2 });
    r.sharpness = Some(0.4);
    a.shaping = Some(BiomeShaping { interior_rise: Some(r), ..Default::default() });
    c.gen.band_biomes = vec![a];
    c.gen.layers.placements = vec![BiomePlacement { biome: 40, climate: Climate::Any, weight: 1.0 }];
    c.gen.terrain.max_height = 256;
    c
}

fn bad(edit: &dyn Fn(&mut InteriorRise)) -> Vec<String> {
    let mut c = with_rise();
    edit(c.gen.band_biomes[0].shaping.as_mut().unwrap().interior_rise.as_mut().unwrap());
    let mut v: Vec<String> = c.validate().iter().map(|i| i.path.clone()).collect();
    v.dedup();
    v
}

#[test]
fn without_a_rise_the_document_and_the_hash_are_unchanged() {
    assert_eq!(WorldgenConfig::vanilla().content_hash(), "15e51225ee32624c");
    let mut c = with_rise();
    assert!(c.hash_input().contains("interior_rise"));
    c.gen.band_biomes[0].shaping.as_mut().unwrap().interior_rise = None;
    assert!(!c.hash_input().contains("interior_rise"));
    assert!(!c.hash_input().contains("sharpness"));
}

#[test]
fn a_rise_survives_the_file_and_a_pack() {
    let c = with_rise();
    assert_eq!(c.validate(), Vec::<Issue>::new());
    let back = WorldgenConfig::load(&c.canonical_json()).unwrap();
    assert_eq!(back, c);
    assert_eq!(back.content_hash(), c.content_hash());
    let bytes = write_pack(&c, &PackMeta { name: "Rise".into(), ..PackMeta::default() }, "test", None).unwrap();
    let pack = read_pack(&bytes).unwrap();
    assert_eq!(pack.config.gen.band_biomes[0].shaping, c.gen.band_biomes[0].shaping);
    assert_eq!(pack.config.content_hash(), c.content_hash());
    // a minimal rise is completed with the default easing
    let text = r#"{"start":10.0,"full":100.0,"height":50.0}"#;
    let r: InteriorRise = serde_json::from_str(text).unwrap();
    assert_eq!((r.easing, r.curve.is_empty(), r.summit, r.sharpness), (Easing::Smoothstep, true, None, None));
}

#[test]
fn the_rise_numbers_are_range_checked() {
    assert!(bad(&|_| {}).is_empty());
    assert_eq!(bad(&|r| r.start = -1.0), ["band_biomes[0].shaping.interior_rise.start"]);
    assert_eq!(bad(&|r| r.full = 900.0), ["band_biomes[0].shaping.interior_rise.full"]);
    assert_eq!(bad(&|r| r.full = r.start + 1.0), ["band_biomes[0].shaping.interior_rise.full"]);
    assert_eq!(bad(&|r| r.height = 700.0), ["band_biomes[0].shaping.interior_rise.height"]);
    assert_eq!(bad(&|r| r.sharpness = Some(2.0)), ["band_biomes[0].shaping.interior_rise.sharpness"]);
    assert_eq!(bad(&|r| r.summit.as_mut().unwrap().scale = 2.0), ["band_biomes[0].shaping.interior_rise.summit.scale"]);
    assert_eq!(bad(&|r| r.summit.as_mut().unwrap().octaves = 9), ["band_biomes[0].shaping.interior_rise.summit.octaves"]);
    assert_eq!(bad(&|r| r.curve.clear()), ["band_biomes[0].shaping.interior_rise.curve"]);
    assert_eq!(bad(&|r| r.curve.swap(0, 2)), ["band_biomes[0].shaping.interior_rise.curve[1].at", "band_biomes[0].shaping.interior_rise.curve[2].at"]);
    assert_eq!(bad(&|r| r.curve[1].offset = 1.5), ["band_biomes[0].shaping.interior_rise.curve[1].offset"]);
    // only a custom easing has a curve
    assert_eq!(bad(&|r| r.easing = Easing::Linear), ["band_biomes[0].shaping.interior_rise.curve"]);
}

#[test]
fn the_easings_are_exact_at_the_ends() {
    for e in Easing::ALL {
        let mut r = InteriorRise::new(10.0, 110.0, 5.0);
        r.easing = e;
        if e == Easing::Custom {
            r.curve = vec![CurvePoint { at: 0.0, offset: 0.0 }, CurvePoint { at: 1.0, offset: 1.0 }];
        }
        assert_eq!(r.factor(0.0), 0.0);
        assert_eq!(r.factor(10.0), 0.0);
        assert!((r.factor(110.0) - 1.0).abs() < 1e-12);
        assert!((r.factor(1e6) - 1.0).abs() < 1e-12);
    }
    let mut lin = InteriorRise::new(0.0, 100.0, 1.0);
    lin.easing = Easing::Linear;
    assert!((lin.factor(25.0) - 0.25).abs() < 1e-12);
}
