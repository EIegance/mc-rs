//! Per-carver placement in the deep (`ExtraCarver::placement`): rare carvers cover about 1 in N of the area, a group never puts two of its members in
//! one region, the regions do not depend on the generation order, and a config without placement is the one it always was.

use mc_core::deep_gen::{carve_seed, DeepGenerator};
use mc_core::overworld::{placement_present_at, placement_weights};
use mc_worldgen_config::*;

const SEED: i64 = 20_261_031;

fn placed(kind: ExtraKind, one_in: f64, edge: f64, size: f64, group: &str) -> ExtraCarver {
    let mut e = ExtraCarver::new(kind, true);
    e.placement = Some(CarverPlacement { one_in, edge, region_size: size, group: group.to_string(), ..CarverPlacement::default() });
    e
}

/// The share of a `side` x `side` block area (sampled every `step` blocks) where carver `idx` has weight above zero.
fn share(list: &[ExtraCarver], idx: usize, side: i32, step: i32) -> f64 {
    let n = (side / step) as usize;
    let w = placement_weights(carve_seed(SEED) as u64, list, idx, (-side / 2, -side / 2), (n, n), step).expect("limited to regions");
    w.iter().filter(|&&v| v > 0.0).count() as f64 / w.len() as f64
}

#[test]
fn a_rare_carver_covers_about_one_in_n_of_a_large_area() {
    for (n, tol) in [(2.0, 0.04), (4.0, 0.03), (10.0, 0.025), (30.0, 0.02)] {
        let list = vec![placed(ExtraKind::Cheese, n, 0.0, 256.0, "")];
        let s = share(&list, 0, 16_384, 32);
        assert!((s - 1.0 / n).abs() < tol, "1 in {n}: covers {s}");
    }
    // another region size covers the same share
    let list = vec![placed(ExtraKind::Cheese, 4.0, 0.0, 64.0, "")];
    let s = share(&list, 0, 8192, 16);
    assert!((s - 0.25).abs() < 0.03, "64-block regions: {s}");
}

#[test]
fn everywhere_is_not_limited() {
    let list = vec![ExtraCarver::new(ExtraKind::Cheese, true), placed(ExtraKind::Noodles, 1.0, 32.0, 256.0, "")];
    assert!(placement_weights(1, &list, 0, (0, 0), (4, 4), 1).is_none());
    assert!(placement_weights(1, &list, 1, (0, 0), (4, 4), 1).is_none());
    assert!(placement_present_at(1, &list, 0, 5, 5));
}

#[test]
fn a_group_never_places_two_members_in_one_region_and_shares_follow_the_rarities() {
    // "normal deep" everywhere, a rare crystal deep, a very rare flooded deep
    let list = vec![placed(ExtraKind::Cheese, 1.0, 0.0, 256.0, "deep"), placed(ExtraKind::Geode, 10.0, 0.0, 256.0, "deep"), placed(ExtraKind::FluidZone, 30.0, 0.0, 256.0, "deep")];
    let (side, step) = (16_384, 32);
    let n = (side / step) as usize;
    let w: Vec<Vec<f32>> = (0..3).map(|i| placement_weights(carve_seed(SEED) as u64, &list, i, (-side / 2, -side / 2), (n, n), step).unwrap()).collect();
    let mut counts = [0usize; 3];
    for (s, ((a, b), c)) in w[0].iter().zip(&w[1]).zip(&w[2]).enumerate() {
        let vals = [*a, *b, *c];
        let here: Vec<usize> = (0..3).filter(|&i| vals[i] > 0.0).collect();
        assert!(here.len() <= 1, "sample {s} has members {here:?}");
        for i in here {
            counts[i] += 1;
        }
    }
    let f = |i: usize| counts[i] as f64 / (n * n) as f64;
    assert!((f(1) - 0.1).abs() < 0.025, "rare: {}", f(1));
    assert!((f(2) - 1.0 / 30.0).abs() < 0.02, "very rare: {}", f(2));
    assert!((f(0) - (1.0 - 0.1 - 1.0 / 30.0)).abs() < 0.04, "normal: {}", f(0));
}

#[test]
fn a_group_whose_shares_add_up_to_more_than_one_is_scaled_and_still_exclusive() {
    let list = vec![placed(ExtraKind::Cheese, 1.2, 0.0, 128.0, "g"), placed(ExtraKind::Geode, 1.2, 0.0, 128.0, "g")];
    let n = 256usize;
    let a = placement_weights(carve_seed(SEED) as u64, &list, 0, (0, 0), (n, n), 32).unwrap();
    let b = placement_weights(carve_seed(SEED) as u64, &list, 1, (0, 0), (n, n), 32).unwrap();
    let (mut ca, mut cb) = (0, 0);
    for (x, y) in a.iter().zip(&b) {
        assert!(!(*x > 0.0 && *y > 0.0));
        ca += (*x > 0.0) as usize;
        cb += (*y > 0.0) as usize;
    }
    // every region goes to one of them (half each)
    assert_eq!(ca + cb, n * n);
    assert!(ca.abs_diff(cb) < n * n / 5, "{ca} {cb}");
}

#[test]
fn the_edge_fades_inside_the_region_and_never_reaches_past_it() {
    let hard = vec![placed(ExtraKind::Cheese, 4.0, 0.0, 256.0, "")];
    let soft = vec![placed(ExtraKind::Cheese, 4.0, 48.0, 256.0, "")];
    let n = 512usize;
    let (h, s) = (placement_weights(9, &hard, 0, (0, 0), (n, n), 4).unwrap(), placement_weights(9, &soft, 0, (0, 0), (n, n), 4).unwrap());
    let mut partial = 0;
    for (i, (soft, hard)) in s.iter().zip(&h).enumerate() {
        if *soft > 0.0 {
            assert!(*hard > 0.0, "the fade reaches outside the region at {i}");
        }
        if *soft > 0.0 && *soft < 1.0 {
            partial += 1;
        }
        assert!(*soft <= *hard + 1e-6);
    }
    assert!(partial > 100, "no fade: {partial}");
}

#[test]
fn the_regions_depend_on_the_position_alone() {
    let list = vec![placed(ExtraKind::Cheese, 3.0, 24.0, 160.0, ""), placed(ExtraKind::Noodles, 5.0, 24.0, 90.0, "")];
    for idx in 0..2 {
        let big = placement_weights(77, &list, idx, (-500, -500), (200, 200), 5).unwrap();
        // a small window inside the big one gives the same values
        let small = placement_weights(77, &list, idx, (-500 + 40 * 5, -500 + 60 * 5), (30, 20), 5).unwrap();
        for j in 0..20 {
            for i in 0..30 {
                assert_eq!(small[j * 30 + i], big[(j + 60) * 200 + i + 40]);
            }
        }
    }
    // another seed makes other regions
    let a = placement_weights(1, &list, 0, (0, 0), (64, 64), 16).unwrap();
    let b = placement_weights(2, &list, 0, (0, 0), (64, 64), 16).unwrap();
    assert_ne!(a, b);
}

fn cfg(extra: Vec<ExtraCarver>) -> DeepConfig {
    let mut d = DeepConfig::default();
    d.carvers.extra = extra;
    d
}

fn changed(a: &[u8], b: &[u8]) -> Vec<usize> {
    (0..a.len()).filter(|&i| a[i] != b[i]).collect()
}

#[test]
fn the_generated_deep_follows_the_placement_in_any_order() {
    let mut cheese = ExtraCarver::new(ExtraKind::Cheese, true);
    let base = DeepGenerator::new(SEED, &cfg(Vec::new()), -128);
    let every = DeepGenerator::new(SEED, &cfg(vec![cheese.clone()]), -128);
    cheese.placement = Some(CarverPlacement { one_in: 4.0, edge: 0.0, region_size: 64.0, ..CarverPlacement::default() });
    let list = vec![cheese.clone()];
    let rare = DeepGenerator::new(SEED, &cfg(list.clone()), -128);
    let (mut absent, mut full, mut partial) = (0, 0, 0);
    let chunks: Vec<(i32, i32)> = (0..14).flat_map(|x| (0..14).map(move |z| (x, z))).collect();
    let mut columns = Vec::new();
    for &(cx, cz) in &chunks {
        let (b, e, r) = (base.column(cx, cz), every.column(cx, cz), rare.column(cx, cz));
        let (de, dr) = (changed(&b, &e), changed(&b, &r));
        if de.is_empty() {
            assert!(dr.is_empty());
            columns.push(r);
            continue;
        }
        let rows = b.len() / 256;
        for &i in &dr {
            assert!(de.binary_search(&i).is_ok(), "the rare carver changed a cell the everywhere one did not");
            let col = i / rows;
            let (x, z) = ((col / 16) as i32, (col % 16) as i32);
            assert!(placement_present_at(carve_seed(SEED) as u64, &list, 0, cx * 16 + x, cz * 16 + z), "carved outside its region at {cx},{cz} {x},{z}");
        }
        if dr.is_empty() {
            absent += 1;
        } else if dr.len() == de.len() {
            full += 1;
        } else {
            partial += 1;
        }
        columns.push(r);
    }
    assert!(absent > 20 && full >= 1, "absent {absent}, full {full}, partial {partial}");
    // the same chunks made in the opposite order by a fresh generator
    let again = DeepGenerator::new(SEED, &cfg(list), -128);
    for (k, &(cx, cz)) in chunks.iter().enumerate().rev() {
        assert!(again.column(cx, cz) == columns[k], "chunk {cx},{cz} differs when made in another order");
    }
}

#[test]
fn a_placement_that_changes_nothing_is_the_old_output() {
    // (y_range over every row and no regions = the carver as before)
    let plain = cfg(vec![ExtraCarver::new(ExtraKind::Cheese, true), ExtraCarver::new(ExtraKind::Noodles, true)]);
    let mut inert = plain.clone();
    inert.carvers.extra[0].placement = Some(CarverPlacement::default());
    inert.carvers.extra[1].placement = Some(CarverPlacement { y_range: Some([0, 127]), ..CarverPlacement::default() });
    let (a, b) = (DeepGenerator::new(SEED, &plain, -128), DeepGenerator::new(SEED, &inert, -128));
    for cx in -1..=2 {
        for cz in -1..=2 {
            assert!(a.column(cx, cz) == b.column(cx, cz));
        }
    }
}

#[test]
fn a_y_range_keeps_the_carver_in_its_rows() {
    let base = DeepGenerator::new(SEED, &cfg(Vec::new()), -128);
    let mut e = ExtraCarver::new(ExtraKind::Caverns, true);
    e.frequency = 0.5;
    let wide = DeepGenerator::new(SEED, &cfg(vec![e.clone()]), -128);
    e.placement = Some(CarverPlacement { y_range: Some([40, 60]), ..CarverPlacement::default() });
    let ranged = DeepGenerator::new(SEED, &cfg(vec![e]), -128);
    let mut any = false;
    for cx in 0..4 {
        for cz in 0..4 {
            let (b, w, r) = (base.column(cx, cz), wide.column(cx, cz), ranged.column(cx, cz));
            let rows = b.len() / 256;
            for i in changed(&b, &r) {
                any = true;
                assert!((40..=60).contains(&(i % rows)), "row {}", i % rows);
            }
            assert!(changed(&b, &r).len() <= changed(&b, &w).len());
        }
    }
    assert!(any, "nothing carved in the range");
}

#[test]
fn the_config_with_a_placement_round_trips_and_validates() {
    let mut cfg = WorldgenConfig::vanilla();
    cfg.gen.deep.carvers.extra = vec![placed(ExtraKind::Cheese, 10.0, 32.0, 300.0, "rare"), ExtraCarver::new(ExtraKind::Noodles, true)];
    assert!(cfg.validate().is_empty(), "{:?}", cfg.validate());
    let text = cfg.pretty_json();
    assert!(text.contains("\"placement\""));
    let back = WorldgenConfig::load(&text).expect("loads");
    assert_eq!(back.gen.deep.carvers.extra, cfg.gen.deep.carvers.extra);
    // a carver without one has no placement key (older files and their hashes are unchanged)
    cfg.gen.deep.carvers.extra.remove(0);
    assert!(!cfg.pretty_json().contains("\"placement\""));
    // out-of-range numbers are refused
    cfg.gen.deep.carvers.extra = vec![placed(ExtraKind::Cheese, 0.5, -1.0, 4.0, "")];
    assert!(cfg.validate().len() >= 3);
}
