//! Tests of the custom feature shape engine (`custom_feature.rs`): the primitives, carve, rotate / mirror, mixes, erosion, points, clusters.

use super::*;
use mc_worldgen_config::custom_features::*;

/// A feature of one primitive with exact sizes, no variation.
fn one(kind: PrimKind, size: [f32; 3]) -> CustomFeature {
    let mut p = Primitive::new(kind);
    p.size = [[size[0]; 2], [size[1]; 2], [size[2]; 2]];
    p.material = vec![MixEntry::new(4, 0, 1.0)];
    let mut f = CustomFeature::new();
    f.variants = vec![FeatureVariant::new(vec![p])];
    f.variation = Variation { rotate: false, mirror: false, scale: [1.0, 1.0], erosion: 0.0 };
    f
}

fn blocks_of(g: &FeatureGrid) -> Vec<(i32, i32, i32)> {
    g.blocks().map(|(x, y, z, _, _)| (x, y, z)).collect()
}

#[test]
fn a_box_fills_its_extents() {
    let g = build_grid(&one(PrimKind::Cuboid, [3.0, 3.0, 3.0]), 0, 1);
    assert_eq!(g.count(), 27);
    assert!(g.blocks().all(|(x, y, z, b, _)| x.abs() <= 1 && y.abs() <= 1 && z.abs() <= 1 && b == 4));
    let g = build_grid(&one(PrimKind::Cuboid, [5.0, 1.0, 3.0]), 0, 1);
    assert_eq!(g.count(), 15);
}

#[test]
fn a_sphere_is_round_and_an_ellipsoid_follows_its_sizes() {
    let g = build_grid(&one(PrimKind::Sphere, [7.0, 7.0, 7.0]), 0, 1);
    let n = g.count() as f64;
    let ideal = 4.0 / 3.0 * std::f64::consts::PI * 3.5f64.powi(3);
    assert!((n - ideal).abs() < ideal * 0.25, "{n} vs {ideal}");
    assert_eq!(g.get(3, 0, 0) != 0, g.get(-3, 0, 0) != 0);
    assert_eq!(g.get(0, 0, 3) != 0, g.get(0, 3, 0) != 0);
    assert_eq!(g.get(5, 0, 0), 0);
    let e = build_grid(&one(PrimKind::Sphere, [11.0, 3.0, 3.0]), 0, 1);
    let xs: Vec<i32> = e.blocks().map(|b| b.0).collect();
    let (zs, ys): (Vec<i32>, Vec<i32>) = (e.blocks().map(|b| b.2).collect(), e.blocks().map(|b| b.1).collect());
    assert!(xs.iter().max().unwrap() >= &4 && zs.iter().max().unwrap() <= &1 && ys.iter().max().unwrap() <= &1);
}

#[test]
fn cylinders_cones_and_lines_follow_their_axis() {
    let c = build_grid(&one(PrimKind::Cylinder, [3.0, 5.0, 3.0]), 0, 1);
    assert_eq!(c.count(), 45);
    let mut flat = one(PrimKind::Cylinder, [5.0, 3.0, 3.0]);
    flat.variants[0].primitives[0].axis = Axis::X;
    let c = build_grid(&flat, 0, 1);
    assert_eq!(c.count(), 45);
    assert!(c.blocks().all(|(x, y, z, _, _)| x.abs() <= 2 && y.abs() <= 1 && z.abs() <= 1));
    // a cone narrows towards +y (tip up) and towards -y when flipped
    let mut cone = one(PrimKind::Cone, [7.0, 7.0, 7.0]);
    let layer = |g: &FeatureGrid, y: i32| g.blocks().filter(|b| b.1 == y).count();
    let g = build_grid(&cone, 0, 1);
    assert!(layer(&g, -2) > layer(&g, 0) && layer(&g, 0) > layer(&g, 2) && layer(&g, 2) >= 1, "{} {} {}", layer(&g, -2), layer(&g, 0), layer(&g, 2));
    cone.variants[0].primitives[0].flip = true;
    let g = build_grid(&cone, 0, 1);
    assert!(layer(&g, -2) < layer(&g, 2));
    // a line is one block wide
    let l = build_grid(&one(PrimKind::Line, [7.0, 1.0, 1.0]), 0, 1);
    assert_eq!(l.count(), 7);
    assert!(l.blocks().all(|(_, y, z, _, _)| y == 0 && z == 0));
}

#[test]
fn a_blob_is_lumpy_and_the_same_for_the_same_seed() {
    let f = one(PrimKind::Blob, [7.0, 7.0, 7.0]);
    let a = build_grid(&f, 0, 77);
    assert_eq!(a, build_grid(&f, 0, 77));
    assert_ne!(a, build_grid(&f, 0, 78));
    let sphere = build_grid(&one(PrimKind::Sphere, [7.0, 7.0, 7.0]), 0, 77);
    assert_ne!(a, sphere);
}

#[test]
fn carve_cuts_the_shape_built_so_far_and_later_adds_fill_it_again() {
    let mut f = one(PrimKind::Cuboid, [7.0, 7.0, 7.0]);
    let mut hole = Primitive::new(PrimKind::Sphere);
    hole.mode = PrimMode::Carve;
    hole.size = [[3.0; 2]; 3];
    f.variants[0].primitives.push(hole.clone());
    let g = build_grid(&f, 0, 5);
    assert_eq!(g.get(0, 0, 0), 0, "the hollow is empty");
    assert!(g.count() < 343 && g.count() > 343 - 30);
    assert_ne!(g.get(3, 0, 0), 0);
    // an arch: a carved tunnel through a box leaves the walls and the roof
    let mut tunnel = Primitive::new(PrimKind::Cylinder);
    tunnel.mode = PrimMode::Carve;
    tunnel.axis = Axis::Z;
    tunnel.size = [[3.0; 2], [3.0; 2], [9.0; 2]];
    let mut arch = one(PrimKind::Cuboid, [7.0, 7.0, 5.0]);
    arch.variants[0].primitives.push(tunnel);
    let g = build_grid(&arch, 0, 5);
    assert_eq!(g.get(0, 0, 0), 0);
    assert_eq!(g.get(0, 0, 2), 0, "open at both ends");
    assert_ne!(g.get(0, 3, 0), 0, "the roof stays");
    // an add after the carve fills the hollow again
    let mut refill = Primitive::new(PrimKind::Cuboid);
    refill.size = [[1.0; 2]; 3];
    f.variants[0].primitives.push(refill);
    assert_ne!(build_grid(&f, 0, 5).get(0, 0, 0), 0);
}

#[test]
fn rotate_and_mirror_move_a_lopsided_shape_to_every_side() {
    let mut p = Primitive::new(PrimKind::Cuboid);
    p.size = [[1.0; 2]; 3];
    p.offset = [[5.0; 2], [0.0; 2], [0.0; 2]];
    let mut f = CustomFeature::new();
    f.variants = vec![FeatureVariant::new(vec![p])];
    f.variation = Variation { rotate: false, mirror: false, scale: [1.0; 2], erosion: 0.0 };
    assert_eq!(blocks_of(&build_grid(&f, 0, 9)), vec![(5, 0, 0)]);
    f.variation.rotate = true;
    f.variation.mirror = true;
    let mut sides = std::collections::BTreeSet::new();
    for seed in 0..80u64 {
        let g = build_grid(&f, 0, seed);
        let b = blocks_of(&g);
        assert_eq!(b.len(), 1);
        sides.insert((b[0].0, b[0].2));
    }
    let want: std::collections::BTreeSet<(i32, i32)> = [(5, 0), (-5, 0), (0, 5), (0, -5)].into_iter().collect();
    assert_eq!(sides, want, "every side of the four");
    // mirror alone only flips x
    f.variation.rotate = false;
    let seen: std::collections::BTreeSet<i32> = (0..40u64).map(|s| blocks_of(&build_grid(&f, 0, s))[0].0).collect();
    let want: std::collections::BTreeSet<i32> = [5, -5].into_iter().collect();
    assert_eq!(seen, want);
    // the orientation of a log follows a quarter turn
    let mut log = CustomFeature::new();
    log.variants = vec![FeatureVariant::new(vec![Primitive::new(PrimKind::Line)])];
    log.variation = Variation { rotate: true, mirror: false, scale: [1.0; 2], erosion: 0.0 };
    let mut metas = std::collections::BTreeSet::new();
    for seed in 0..40u64 {
        let g = build_grid(&log, 0, seed);
        let along_x = g.blocks().map(|b| b.0).max() != g.blocks().map(|b| b.0).min();
        let m = g.blocks().next().unwrap().4;
        assert_eq!(m, if along_x { 4 } else { 8 }, "the log lies along the axis the meta says");
        metas.insert(m);
    }
    assert_eq!(metas.len(), 2);
}

#[test]
fn scale_multiplies_the_sizes() {
    let mut f = one(PrimKind::Cuboid, [3.0, 3.0, 3.0]);
    f.variation.scale = [2.0, 2.0];
    assert_eq!(build_grid(&f, 0, 1).count(), 125);
    f.variation.scale = [0.5, 3.0];
    let sizes: std::collections::BTreeSet<usize> = (0..30u64).map(|s| build_grid(&f, 0, s).count()).collect();
    assert!(sizes.len() > 3, "{sizes:?}");
}

#[test]
fn the_block_mix_follows_its_weights_per_block() {
    let mut f = one(PrimKind::Cuboid, [11.0, 11.0, 11.0]);
    f.variants[0].primitives[0].material = vec![MixEntry::new(4, 0, 60.0), MixEntry::new(48, 0, 30.0), MixEntry::new(13, 0, 10.0)];
    let g = build_grid(&f, 0, 31);
    let (mut n, mut tot) = ([0usize; 3], 0usize);
    for (_, _, _, b, _) in g.blocks() {
        tot += 1;
        match b {
            4 => n[0] += 1,
            48 => n[1] += 1,
            13 => n[2] += 1,
            other => panic!("block {other}"),
        }
    }
    assert_eq!(tot, 1331);
    for (got, want) in n.iter().zip([0.6, 0.3, 0.1]) {
        let share = *got as f64 / tot as f64;
        assert!((share - want).abs() < 0.04, "{share} vs {want}");
    }
    // an air entry leaves gaps
    f.variants[0].primitives[0].material = vec![MixEntry::new(4, 0, 1.0), MixEntry::new(0, 0, 1.0)];
    let half = build_grid(&f, 0, 31).count();
    assert!((half as i32 - 665).abs() < 90, "{half}");
}

#[test]
fn erosion_drops_the_surface_blocks_by_chance() {
    let mut f = one(PrimKind::Cuboid, [7.0, 7.0, 7.0]);
    assert_eq!(build_grid(&f, 0, 3).count(), 343);
    f.variation.erosion = 1.0;
    assert_eq!(build_grid(&f, 0, 3).count(), 125, "every block with an air neighbour is gone, the core stays");
    f.variation.erosion = 0.5;
    let n = build_grid(&f, 0, 3).count();
    assert!(n > 125 && n < 343 - 60, "{n}");
    assert_eq!(n, build_grid(&f, 0, 3).count());
}

#[test]
fn a_shape_is_clipped_to_the_build_box() {
    let g = build_grid(&one(PrimKind::Cuboid, [24.0, 24.0, 24.0]), 0, 1);
    assert!(g.blocks().all(|(x, y, z, _, _)| x.abs() <= FEATURE_HALF && z.abs() <= FEATURE_HALF && (FEATURE_Y_MIN..FEATURE_Y_MIN + FEATURE_Y_CELLS).contains(&y)));
    assert!(g.count() > 0);
}

#[test]
fn a_primitive_with_a_chance_is_sometimes_left_out() {
    let mut f = one(PrimKind::Cuboid, [1.0; 3]);
    f.variants[0].primitives[0].chance = 0.5;
    let present = (0..200u64).filter(|&s| build_grid(&f, 0, s).count() == 1).count();
    assert!((70..130).contains(&present), "{present}");
}

fn lattice() -> CustomFeature {
    let mut f = one(PrimKind::Sphere, [3.0; 3]);
    f.placement.spacing = 32;
    f.placement.chance = 0.4;
    f
}

#[test]
fn lattice_points_are_a_pure_function_of_the_seed_and_the_cell() {
    let f = lattice();
    let a = candidates(&f, 0, 123, 4, -7);
    assert_eq!(a, candidates(&f, 0, 123, 4, -7));
    let hits = (-20..20).flat_map(|x| (-20..20).map(move |z| (x, z))).filter(|&(x, z)| !candidates(&f, 0, 123, x, z).is_empty()).count();
    assert!((0.3..0.5).contains(&(hits as f64 / 1600.0)), "{hits}");
    // other seeds and other feature indices give other points
    let all = |seed: u64, fi: usize| -> Vec<Candidate> { (-6..6).flat_map(|x| (-6..6).flat_map(move |z| candidates(&lattice(), fi, seed, x, z))).collect() };
    assert_ne!(all(1, 0), all(2, 0));
    assert_ne!(all(1, 0), all(1, 1));
    // points are snapped to the 4-block grid
    for c in all(5, 0) {
        assert_eq!(c.wx & 3, 0);
        assert_eq!(c.wz & 3, 0);
    }
}

#[test]
fn per_chunk_points_follow_the_count() {
    let mut f = lattice();
    f.placement.spread = Spread::PerChunk;
    f.placement.chance = 1.0;
    f.placement.count = [2, 4];
    for (x, z) in [(0, 0), (3, -5), (-9, 9)] {
        let c = candidates(&f, 0, 9, x, z);
        assert!((2..=4).contains(&c.len()), "{}", c.len());
        assert!(c.iter().all(|c| c.wx >= x * 16 - 3 && c.wx < x * 16 + 16 && c.wz >= z * 16 - 3 && c.wz < z * 16 + 16));
    }
}

#[test]
fn clusters_make_a_group_round_the_point() {
    let mut f = lattice();
    f.placement.chance = 1.0;
    f.placement.cluster = Some(Cluster { count: [4, 6], radius: 6.0 });
    for (x, z) in [(0, 0), (2, 3), (-4, 1)] {
        let c = candidates(&f, 0, 9, x, z);
        assert!((4..=6).contains(&c.len()), "{}", c.len());
        for a in &c {
            for b in &c {
                assert!((a.wx - b.wx).abs() <= 2 * 6 + 8 && (a.wz - b.wz).abs() <= 2 * 6 + 8);
            }
        }
        assert!(c.windows(2).any(|w| (w[0].wx, w[0].wz) != (w[1].wx, w[1].wz)), "the members are spread");
    }
}

#[test]
fn variants_are_picked_by_weight() {
    let mut f = lattice();
    let v = f.variants[0].clone();
    f.variants = vec![FeatureVariant { weight: 3.0, ..v.clone() }, FeatureVariant { weight: 1.0, ..v }];
    let n = (0..4000).filter(|&i| pick_variant(&f, (i as f64 + 0.5) / 4000.0) == 0).count();
    assert_eq!(n, 3000);
}

#[test]
fn samples_grow_side_by_side_and_differ() {
    let mut f = one(PrimKind::Blob, [5.0; 3]);
    f.variation = Variation::default();
    let b = grow_samples(&f, 42, 4);
    assert_eq!((b.w, b.h, b.d), (4 * GX + 3 * 2, GY, GX));
    assert_eq!(b, grow_samples(&f, 42, 4));
    let per = |k: usize| -> Vec<u16> {
        let mut v = Vec::new();
        for y in 0..b.h {
            for z in 0..b.d {
                for x in 0..GX {
                    v.push(b.get(k * (GX + 2) + x, y, z));
                }
            }
        }
        v
    };
    assert!(per(0).iter().any(|&c| c != 0));
    assert_ne!(per(0), per(1));
    assert!(grow_samples(&CustomFeature::new(), 1, 0).w >= GX);
}

#[test]
fn the_presets_validate_build_and_round_trip() {
    for (id, f) in presets() {
        let list = vec![f.clone()];
        let known = |_: i32| true;
        assert!(problems(&list, &known).is_empty(), "{id}: {:?}", problems(&list, &known));
        for vi in 0..f.variants.len() {
            for seed in 0..6u64 {
                assert!(build_grid(&f, vi, seed).count() >= 1, "{id} variant {vi} seed {seed}");
            }
        }
        let json = serde_json::to_string(&f).unwrap();
        assert_eq!(serde_json::from_str::<CustomFeature>(&json).unwrap(), f, "{id}");
    }
}

#[test]
fn a_fallen_log_lies_down_with_a_log_orientation() {
    let g = build_grid(&fallen_log(), 0, 3);
    assert!(g.blocks().filter(|b| b.1 == 0).all(|(_, _, _, b, m)| b == 17 && (m == 4 || m == 8)));
}

#[test]
fn bad_numbers_are_named_by_the_validator() {
    let mut f = CustomFeature::new();
    f.variants[0].primitives[0].size[1] = [9.0, 3.0];
    f.variants[0].primitives[0].material = vec![MixEntry::new(7777, 0, 1.0), MixEntry::new(1, 99, 1.0)];
    f.variation.erosion = 2.0;
    f.placement.spacing = 3;
    f.placement.biomes = vec![999];
    f.placement.cluster = Some(Cluster { count: [5, 2], radius: 99.0 });
    let paths: Vec<String> = problems(&[f], &|id| id < 100).into_iter().map(|p| p.0).collect();
    for want in [
        "custom_features[0].variants[0].primitives[0].size[1]",
        "custom_features[0].variants[0].primitives[0].material[0].block",
        "custom_features[0].variants[0].primitives[0].material[1].meta",
        "custom_features[0].variation.erosion",
        "custom_features[0].placement.spacing",
        "custom_features[0].placement.biomes[0]",
        "custom_features[0].placement.cluster.count",
        "custom_features[0].placement.cluster.radius",
    ] {
        assert!(paths.iter().any(|p| p == want), "{want} in {paths:?}");
    }
    let mut none = CustomFeature::new();
    none.variants.clear();
    assert!(!problems(&[none], &|_| true).is_empty());
}

#[test]
fn an_old_config_without_the_field_loads_and_an_empty_list_leaves_the_document() {
    let c: mc_worldgen_config::GenConfig = serde_json::from_str(&serde_json::to_string(&mc_worldgen_config::GenConfig::default()).unwrap()).unwrap();
    assert!(c.custom_features.is_empty());
    assert!(!serde_json::to_string(&c).unwrap().contains("custom_features"));
    // a feature written by hand with almost nothing in it gets its defaults
    let f: CustomFeature = serde_json::from_str(r#"{"variants":[{"primitives":[{"kind":"box"}]}]}"#).unwrap();
    assert_eq!(f.variants[0].primitives[0].kind, PrimKind::Cuboid);
    assert_eq!(f.variants[0].weight, 1.0);
    assert!(f.variation.rotate && f.variation.mirror);
    assert_eq!(f.placement.spacing, 32);
    assert!(problems(&[f], &|_| true).is_empty());
}

#[test]
fn unknown_keys_are_refused_at_every_level_like_the_rest_of_the_config() {
    let ok = r#"{"variants":[{"primitives":[{"kind":"box"}]}]}"#;
    assert!(serde_json::from_str::<CustomFeature>(ok).is_ok());
    for bad in [
        r#"{"colour":1,"variants":[]}"#,
        r#"{"variants":[{"wieght":2,"primitives":[]}]}"#,
        r#"{"variants":[{"primitives":[{"kind":"box","shape":1}]}]}"#,
        r#"{"variants":[{"primitives":[{"material":[{"block":1,"amount":2}]}]}]}"#,
        r#"{"variation":{"twist":1}}"#,
        r#"{"placement":{"altitude":[1,2]}}"#,
        r#"{"placement":{"cluster":{"count":[1,2],"radius":3,"shape":1}}}"#,
    ] {
        assert!(serde_json::from_str::<CustomFeature>(bad).is_err(), "{bad} should be refused");
    }
    // a whole config with a misspelt key inside a feature is refused too
    let mut v = serde_json::to_value(mc_worldgen_config::GenConfig { custom_features: vec![CustomFeature::new()], ..Default::default() }).unwrap();
    v["custom_features"][0]["placement"]["typo"] = serde_json::json!(1);
    assert!(serde_json::from_value::<mc_worldgen_config::GenConfig>(v).is_err());
}

#[test]
fn a_sample_is_the_copy_of_its_slot_and_draws_sink_and_lift_in_range() {
    let mut f = one(PrimKind::Blob, [5.0; 3]);
    f.placement.sink = [-2, 3];
    f.placement.height = [6, 9];
    let b = grow_samples(&f, 7, 3);
    for k in 0..3 {
        let s = sample(&f, 7, k);
        assert_eq!(s, sample(&f, 7, k));
        assert!((-2..=3).contains(&s.sink) && (6..=9).contains(&s.lift), "{} {}", s.sink, s.lift);
        for (x, y, z, bl, m) in s.grid.blocks() {
            let cell = b.get(k * (GX + 2) + (x + FEATURE_HALF) as usize, (y - FEATURE_Y_MIN) as usize, (z + FEATURE_HALF) as usize);
            assert_eq!(cell, (bl as u16) << 8 | m as u16);
        }
    }
    // the rule of what a copy may overwrite
    assert!(writable(0, Replace::Soft) && writable(9, Replace::Soft) && !writable(2, Replace::Soft));
    assert!(writable(2, Replace::Ground) && !writable(4, Replace::Ground) && writable(4, Replace::Anything) && !writable(7, Replace::Anything));
}
