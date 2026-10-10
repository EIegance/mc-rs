//! Differential test: the biome layer stack (`Layer.init` + `getArea`) vs. the original game
//! (oracle/golden/layers.golden: generation layer and voronoi layer areas for 7 seeds x 3 world types).

use mc_core::biome_layer::{Layer, WorldGeneratorType};
use mc_golden::load;

#[test]
fn layers_match_oracle() {
    let types = [WorldGeneratorType::Default, WorldGeneratorType::LargeBiomes, WorldGeneratorType::Default11];
    let mut checked = 0usize;
    let mut cells = 0usize;
    for r in load("layers.golden") {
        assert_eq!(r.op, "layers", "line {}", r.line);
        let (seed, t, which) = (r.v(0).l(), r.v(1).i(), r.v(2).i());
        let (x, z, sx, sz) = (r.v(3).i(), r.v(4).i(), r.v(5).i(), r.v(6).i());
        let (mut generation, mut voronoi) = Layer::init(seed, types[t as usize]);
        let layer = if which == 0 { &mut generation } else { &mut voronoi };
        let got = layer.get_area(x, z, sx, sz);
        let want: Vec<i32> = r.section("out").iter().map(|v| v.i()).collect();
        assert_eq!(got, want, "line {}: seed {seed} type {t} layer {which} at ({x},{z}) {sx}x{sz}", r.line);
        checked += 1;
        cells += want.len();
    }
    assert_eq!(checked, 210);
    eprintln!("layers: {checked} areas, {cells} biome ids identical");
}

/// `java.util.Arrays.hashCode(int[])`.
fn java_hash(a: &[i32]) -> i32 {
    a.iter().fold(1i32, |h, &v| h.wrapping_mul(31).wrapping_add(v))
}

#[test]
fn layer_hashes_match_oracle() {
    let types = [WorldGeneratorType::Default, WorldGeneratorType::LargeBiomes, WorldGeneratorType::Default11];
    let mut checked = 0usize;
    let mut totals = [0usize; 23];
    for r in load("layerhash.golden") {
        assert_eq!(r.op, "layerhash", "line {}", r.line);
        let (seed, t, which) = (r.v(0).l(), r.v(1).i(), r.v(2).i());
        let (x, z, sx, sz) = (r.v(3).i(), r.v(4).i(), r.v(5).i(), r.v(6).i());
        let (mut generation, mut voronoi) = Layer::init(seed, types[t as usize]);
        let layer = if which == 0 { &mut generation } else { &mut voronoi };
        let got = layer.get_area(x, z, sx, sz);
        let mut hist = [0i32; 23];
        for &id in &got {
            hist[id as usize] += 1;
        }
        let want: Vec<i32> = r.section("out").iter().map(|v| v.i()).collect();
        assert_eq!(hist.to_vec(), want, "line {}: histogram", r.line);
        assert_eq!(java_hash(&got), r.v(7).i(), "line {}: hash", r.line);
        for (k, c) in want.iter().enumerate() {
            totals[k] += *c as usize;
        }
        checked += 1;
    }
    assert_eq!(checked, 1080);
    // Every id the overworld layers can produce must have been exercised (8 HELL and 9 THE_END never appear).
    for (id, n) in totals.iter().enumerate() {
        assert_eq!(*n == 0, id == 8 || id == 9, "biome id {id}: {n} cells");
    }
    eprintln!("layerhash: {checked} areas, {} biome ids identical; per id {totals:?}", totals.iter().sum::<usize>());
}

/// Java int arithmetic wraps; debug builds (overflow-checks) must not panic at extreme coordinates
/// (review finding; unreachable in vanilla, but the API takes any int).
#[test]
fn extreme_coordinates_do_not_panic() {
    let (mut generation, mut voronoi) = Layer::init(42, WorldGeneratorType::Default);
    for (x, z) in [(0, i32::MIN), (i32::MAX - 8, 0), (i32::MIN + 1, 0), (i32::MAX, i32::MAX), (i32::MIN, i32::MIN)] {
        assert_eq!(generation.get_area(x, z, 16, 16).len(), 256);
        assert_eq!(voronoi.get_area(x, z, 16, 16).len(), 256);
    }
}
