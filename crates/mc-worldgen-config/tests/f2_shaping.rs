//! The shaping toolkit in the config (WG-F2): hash neutrality, the file format, validation.

use mc_worldgen_config::*;

fn with_shaped() -> WorldgenConfig {
    let mut c = WorldgenConfig::vanilla();
    let mut a = BandBiome::frozen_peaks();
    a.name = "high_ridges".into();
    a.id = 40;
    a.decorator.biome = 40;
    a.base_height = Some(0.5);
    a.height_variation = Some(1.0);
    a.shaping = Some(BiomeShaping {
        ridged: Some(NoiseTerm::new(200.0, 60.0, 4)),
        billow: Some(NoiseTerm::new(90.0, 12.0, 2)),
        height_curve: Some(HeightCurve {
            input: CurveInput::Noise,
            scale: 400.0,
            octaves: 2,
            points: vec![CurvePoint { at: -1.0, offset: -10.0 }, CurvePoint { at: 0.2, offset: 5.0 }, CurvePoint { at: 1.0, offset: 90.0 }],
            smooth: false,
        }),
        terraces: Some(Terraces { step: 8.0, smoothness: 0.25 }),
        cliffs: Some(Cliffs { scale: 150.0, height: 20.0, threshold: 0.55, sharpness: 0.9 }),
        overhang: Some(0.4),
        peak_height: Some(120),
        blend_radius: Some(64),
        interior_rise: None,
    });
    let mut rule = SurfaceRule::new(1, 1);
    rule.min_y = Some(90);
    rule.max_slope = Some(3.0);
    rule.noise = Some(RuleNoise { scale: 32.0, octaves: 2, threshold: 0.1, above: false });
    a.surface_rules = vec![rule, SurfaceRule::new(13, 3)];
    c.gen.band_biomes = vec![a];
    c.gen.layers.placements = vec![BiomePlacement { biome: 40, climate: Climate::Any, weight: 1.0 }];
    c
}

fn bad(edit: &dyn Fn(&mut BandBiome)) -> Vec<String> {
    let mut c = with_shaped();
    edit(&mut c.gen.band_biomes[0]);
    let mut v: Vec<String> = c.validate().iter().map(|i| i.path.clone()).collect();
    v.dedup();
    v
}

fn shaping(b: &mut BandBiome) -> &mut BiomeShaping {
    b.shaping.as_mut().unwrap()
}

#[test]
fn configs_without_shaping_hash_and_print_as_before() {
    let v = WorldgenConfig::vanilla();
    assert_eq!(v.content_hash(), "15e51225ee32624c");
    let mut c = with_shaped();
    let with = c.hash_input();
    for key in ["shaping", "surface_rules", "ridged", "blend_radius"] {
        assert!(with.contains(key), "{key}");
    }
    // the F1 form of the same biome: the keys leave the document
    c.gen.band_biomes[0].shaping = None;
    c.gen.band_biomes[0].surface_rules.clear();
    let without = c.hash_input();
    for key in ["shaping", "surface_rules", "ridged", "blend_radius", "terraces"] {
        assert!(!without.contains(key), "{key} is left out while absent");
    }
    // an empty shaping object is still a different document (it says "shaped, nothing yet"), and prints as such
    c.gen.band_biomes[0].shaping = Some(BiomeShaping::default());
    assert!(c.hash_input().contains("\"shaping\":{}"));
}

#[test]
fn a_shaped_config_survives_a_round_trip_and_validates() {
    let c = with_shaped();
    assert_eq!(c.validate(), Vec::<Issue>::new());
    let text = c.canonical_json();
    let back = WorldgenConfig::load(&text).unwrap();
    assert_eq!(back, c);
    assert_eq!(back.content_hash(), c.content_hash());
    // a file that only names a few fields is completed
    let mut doc: serde_json::Value = serde_json::from_str(&text).unwrap();
    let shaping = &mut doc["band_biomes"][0]["shaping"];
    shaping.as_object_mut().unwrap().retain(|k, _| k == "overhang");
    let partial = WorldgenConfig::load(&doc.to_string()).unwrap();
    let s = partial.gen.band_biomes[0].shaping.as_ref().unwrap();
    assert_eq!((s.overhang, s.ridged, s.blend_radius), (Some(0.4), None, None));
    // an unknown key is refused
    let wrong = text.replace("\"overhang\"", "\"overhangs\"");
    assert!(matches!(WorldgenConfig::load(&wrong), Err(ConfigError::Structure(_))), "unknown shaping key");
}

#[test]
fn shaping_numbers_are_range_checked() {
    assert_eq!(bad(&|b| shaping(b).ridged.as_mut().unwrap().scale = 4.0), ["band_biomes[0].shaping.ridged.scale"]);
    assert_eq!(bad(&|b| shaping(b).ridged.as_mut().unwrap().octaves = 9), ["band_biomes[0].shaping.ridged.octaves"]);
    assert_eq!(bad(&|b| shaping(b).billow.as_mut().unwrap().amplitude = 9000.0), ["band_biomes[0].shaping.billow.amplitude"]);
    assert_eq!(bad(&|b| shaping(b).terraces.as_mut().unwrap().step = 1.0), ["band_biomes[0].shaping.terraces.step"]);
    assert_eq!(bad(&|b| shaping(b).terraces.as_mut().unwrap().smoothness = 1.5), ["band_biomes[0].shaping.terraces.smoothness"]);
    assert_eq!(bad(&|b| shaping(b).cliffs.as_mut().unwrap().sharpness = -0.1), ["band_biomes[0].shaping.cliffs.sharpness"]);
    assert_eq!(bad(&|b| shaping(b).cliffs.as_mut().unwrap().height = 999.0), ["band_biomes[0].shaping.cliffs.height"]);
    assert_eq!(bad(&|b| shaping(b).overhang = Some(3.0)), ["band_biomes[0].shaping.overhang"]);
    assert_eq!(bad(&|b| shaping(b).blend_radius = Some(100)), ["band_biomes[0].shaping.blend_radius"]);
    // the peak height must fit the grid: the config's terrain.max_height is 128
    assert_eq!(bad(&|b| shaping(b).peak_height = Some(300)), ["band_biomes[0].shaping.peak_height"]);
    assert_eq!(bad(&|b| shaping(b).peak_height = Some(40)), ["band_biomes[0].shaping.peak_height"]);
    let mut tall = with_shaped();
    tall.gen.terrain.max_height = 256;
    tall.gen.band_biomes[0].shaping.as_mut().unwrap().peak_height = Some(250);
    assert!(tall.validate().is_empty(), "{:?}", tall.validate());
    // NaN is caught as a non-finite number
    assert_eq!(bad(&|b| shaping(b).overhang = Some(f32::NAN)), ["band_biomes[0].shaping.overhang"]);
}

#[test]
fn height_curves_are_checked() {
    let curve = |b: &mut BandBiome| shaping(b).height_curve.as_mut().unwrap().points.clone();
    let mut c = with_shaped();
    let pts = curve(&mut c.gen.band_biomes[0]);
    assert_eq!(pts.len(), 3);
    assert_eq!(bad(&|b| shaping(b).height_curve.as_mut().unwrap().points.clear()), ["band_biomes[0].shaping.height_curve.points"]);
    assert_eq!(
        bad(&|b| shaping(b).height_curve.as_mut().unwrap().points.swap(0, 2)),
        ["band_biomes[0].shaping.height_curve.points[1].at", "band_biomes[0].shaping.height_curve.points[2].at"]
    );
    assert_eq!(bad(&|b| shaping(b).height_curve.as_mut().unwrap().points[2].at = 1.5), ["band_biomes[0].shaping.height_curve.points[2].at"]);
    assert_eq!(bad(&|b| shaping(b).height_curve.as_mut().unwrap().points = (0..20).map(|i| CurvePoint { at: -1.0 + 0.09 * i as f32, offset: 0.0 }).collect()), ["band_biomes[0].shaping.height_curve.points"]);
    // a y curve may not fold the world over itself
    let steep = |b: &mut BandBiome| {
        let hc = shaping(b).height_curve.as_mut().unwrap();
        hc.input = CurveInput::Y;
        hc.points = vec![CurvePoint { at: 60.0, offset: 0.0 }, CurvePoint { at: 70.0, offset: 20.0 }];
    };
    assert_eq!(bad(&steep), ["band_biomes[0].shaping.height_curve.points[1].offset"]);
    let gentle = |b: &mut BandBiome| {
        let hc = shaping(b).height_curve.as_mut().unwrap();
        hc.input = CurveInput::Y;
        hc.points = vec![CurvePoint { at: 60.0, offset: 0.0 }, CurvePoint { at: 100.0, offset: 30.0 }, CurvePoint { at: 160.0, offset: -20.0 }];
    };
    assert!(bad(&gentle).is_empty());
    // the curve evaluates piecewise-linearly and is flat beyond its ends
    let hc = HeightCurve { input: CurveInput::Noise, scale: 100.0, octaves: 1, points: pts, smooth: false };
    assert_eq!(hc.eval(-5.0), -10.0);
    assert_eq!(hc.eval(5.0), 90.0);
    assert!((hc.eval(0.2) - 5.0).abs() < 1e-6);
    assert!((hc.eval(0.6) - 47.5).abs() < 1e-4);
}

#[test]
fn surface_rules_are_checked() {
    assert_eq!(bad(&|b| b.surface_rules[0].top = 0), ["band_biomes[0].surface_rules[0].top"]);
    assert_eq!(bad(&|b| b.surface_rules[1].filler = 0), ["band_biomes[0].surface_rules[1].filler"]);
    assert_eq!(
        bad(&|b| {
            b.surface_rules[0].min_y = Some(200);
            b.surface_rules[0].max_y = Some(100);
        }),
        ["band_biomes[0].surface_rules[0].max_y"]
    );
    assert_eq!(bad(&|b| b.surface_rules[0].max_slope = Some(-1.0)), ["band_biomes[0].surface_rules[0].max_slope"]);
    assert_eq!(
        bad(&|b| {
            b.surface_rules[0].min_depth = Some(5);
            b.surface_rules[0].max_depth = Some(2);
        }),
        ["band_biomes[0].surface_rules[0].max_depth"]
    );
    assert_eq!(bad(&|b| b.surface_rules[0].noise.as_mut().unwrap().threshold = 2.0), ["band_biomes[0].surface_rules[0].noise.threshold"]);
    assert_eq!(bad(&|b| b.surface_rules[0].noise.as_mut().unwrap().octaves = 0), ["band_biomes[0].surface_rules[0].noise.octaves"]);
    assert_eq!(bad(&|b| b.surface_rules = (0..20).map(|_| SurfaceRule::new(1, 1)).collect()), ["band_biomes[0].surface_rules"]);
}

#[test]
fn at_most_max_shaped_biomes_carry_shaping() {
    // (WG-PRESETS-B raised the limit from 16 to 24: Wonders+ shapes 19 biomes)
    let mut c = with_shaped();
    let first = c.gen.band_biomes[0].clone();
    for i in 1..=MAX_SHAPED_BIOMES as i32 {
        let mut b = first.clone();
        b.name = format!("shaped_{i}");
        b.id = 40 + i;
        b.decorator.biome = b.id;
        c.gen.band_biomes.push(b);
    }
    assert!(c.validate().iter().any(|i| i.path.ends_with(".shaping") && i.message.contains(&format!("at most {MAX_SHAPED_BIOMES}"))), "{:?}", c.validate());
}

// ---- WG-T1: the smooth (monotone cubic) height curve

fn pts_of(v: &[(f32, f32)]) -> Vec<CurvePoint> {
    v.iter().map(|&(at, offset)| CurvePoint { at, offset }).collect()
}

#[test]
fn a_smooth_curve_passes_through_its_points_and_never_overshoots() {
    let p = pts_of(&[(-1.0, -10.0), (-0.5, -9.0), (0.0, 20.0), (0.3, 21.0), (1.0, 60.0)]);
    let hc = HeightCurve { input: CurveInput::Noise, scale: 100.0, octaves: 1, points: p.clone(), smooth: true };
    for q in &p {
        assert!((hc.eval(q.at as f64) - q.offset as f64).abs() < 1e-9, "through ({}, {})", q.at, q.offset);
    }
    assert_eq!((hc.eval(-3.0), hc.eval(3.0)), (-10.0, 60.0), "flat beyond the ends");
    // monotone input -> monotone curve, and every value stays between the end values
    let mut prev = f64::MIN;
    for i in 0..=2000 {
        let x = -1.0 + i as f64 * 0.001;
        let y = hc.eval(x);
        assert!(y >= prev - 1e-9, "x {x}: {y} fell below {prev}");
        assert!((-10.0 - 1e-9..=60.0 + 1e-9).contains(&y));
        prev = y;
    }
    // it differs from the straight lines between the points (that is the point of it)
    let lin = HeightCurve { smooth: false, ..hc.clone() };
    assert!((0..100).any(|i| (hc.eval(-0.95 + i as f64 * 0.019) - lin.eval(-0.95 + i as f64 * 0.019)).abs() > 0.5));
    // a turning point (valley) is flat there: no overshoot below the lowest point
    let v = HeightCurve { points: pts_of(&[(-1.0, 30.0), (0.0, -12.0), (1.0, 30.0)]), ..hc.clone() };
    assert!((0..=200).all(|i| v.eval(-1.0 + i as f64 * 0.01) >= -12.0 - 1e-9));
    // one point, two points
    assert_eq!(HeightCurve { points: pts_of(&[(0.0, 7.0)]), ..hc.clone() }.eval(0.5), 7.0);
    let two = HeightCurve { points: pts_of(&[(0.0, 0.0), (1.0, 10.0)]), ..hc.clone() };
    assert!((two.eval(0.5) - 5.0).abs() < 1e-9, "two points: a straight line");
}

#[test]
fn smooth_is_off_the_document_while_false_and_round_trips_when_true() {
    let mut c = with_shaped();
    assert!(!c.canonical_json().contains("\"smooth\":"), "an old curve keeps its text and hash");
    let h0 = c.content_hash();
    c.gen.band_biomes[0].shaping.as_mut().unwrap().height_curve.as_mut().unwrap().smooth = true;
    assert!(c.canonical_json().contains("\"smooth\":true"));
    assert_ne!(c.content_hash(), h0);
    let back = WorldgenConfig::load(&c.canonical_json()).unwrap();
    assert_eq!(back, c);
    c.gen.band_biomes[0].shaping.as_mut().unwrap().height_curve.as_mut().unwrap().smooth = false;
    assert_eq!(c.content_hash(), h0);
}

#[test]
fn a_smooth_y_curve_is_checked_by_its_real_steepest_slope() {
    let steep_points = pts_of(&[(60.0, 0.0), (80.0, 0.0), (100.0, 18.0), (120.0, 18.0)]);
    let make = |smooth: bool, points: Vec<CurvePoint>| {
        move |b: &mut BandBiome| {
            let hc = shaping(b).height_curve.as_mut().unwrap();
            hc.input = CurveInput::Y;
            hc.smooth = smooth;
            hc.points = points.clone();
        }
    };
    assert!(bad(&make(false, steep_points.clone())).is_empty(), "0.9 blocks per block is allowed as straight lines");
    assert!(!bad(&make(true, steep_points.clone())).is_empty(), "the cubic rises faster than 0.95 in the middle");
    assert!(bad(&make(true, pts_of(&[(60.0, 0.0), (100.0, 10.0), (140.0, 20.0)]))).is_empty());
    // the validator's number is the true maximum of the derivative
    let hc = HeightCurve { input: CurveInput::Y, scale: 0.0, octaves: 0, points: steep_points, smooth: true };
    let sampled = (0..4000).map(|i| 80.0 + i as f64 * 0.005).map(|x| (hc.eval(x + 0.001) - hc.eval(x)) / 0.001).fold(f64::MIN, f64::max);
    assert!((hc.segment_max_slope(1) - sampled).abs() < 0.01, "{} vs {sampled}", hc.segment_max_slope(1));
}
