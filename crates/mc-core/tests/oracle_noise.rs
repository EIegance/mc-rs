//! Differential tests: ImprovedNoise / PerlinNoise vs. the original game (oracle/golden/noise.golden).

use mc_core::noise::{ImprovedNoise, PerlinNoise};
use mc_golden::{load, Value};
use mc_jvm::JavaRandom;

/// Raw bits, except that every NaN compares equal to every NaN: accepted deviation (DECISIONS D16) - with
/// infinite/NaN inputs LLVM may produce a NaN of the other sign. Unreachable from vanilla world generation.
fn bits(v: &[f64]) -> Vec<u64> {
    v.iter().map(|d| if d.is_nan() { u64::MAX } else { d.to_bits() }).collect()
}

fn want_bits(v: &[Value]) -> Vec<u64> {
    v.iter().map(|x| if x.d().is_nan() { u64::MAX } else { x.d_bits() }).collect()
}

#[test]
fn noise_matches_oracle() {
    let mut checked = 0usize;
    for r in load("noise.golden") {
        match r.op.as_str() {
            "improvedOffsets" => {
                let n = ImprovedNoise::new(&mut JavaRandom::new(r.v(0).l()));
                assert_eq!(
                    [n.offset_x.to_bits(), n.offset_y.to_bits(), n.offset_z.to_bits()],
                    [r.v(1).d_bits(), r.v(2).d_bits(), r.v(3).d_bits()],
                    "line {}: offsets",
                    r.line
                );
            }
            "improvedAdd" => {
                let n = ImprovedNoise::new(&mut JavaRandom::new(r.v(0).l()));
                let mut values: Vec<f64> = r.section("in").iter().map(|v| v.d()).collect();
                n.add(
                    &mut values,
                    r.v(1).d(),
                    r.v(2).d(),
                    r.v(3).d(),
                    r.v(4).i(),
                    r.v(5).i(),
                    r.v(6).i(),
                    r.v(7).d(),
                    r.v(8).d(),
                    r.v(9).d(),
                    r.v(10).d(),
                );
                assert_eq!(bits(&values), want_bits(&r.section("out")), "line {}: improvedAdd", r.line);
            }
            "perlin3" => {
                let p = PerlinNoise::new(&mut JavaRandom::new(r.v(0).l()), r.v(1).i() as usize);
                let got = p.get_region(
                    None,
                    r.v(2).i(),
                    r.v(3).i(),
                    r.v(4).i(),
                    r.v(5).i(),
                    r.v(6).i(),
                    r.v(7).i(),
                    r.v(8).d(),
                    r.v(9).d(),
                    r.v(10).d(),
                );
                assert_eq!(bits(&got), want_bits(&r.section("out")), "line {}: perlin3", r.line);
            }
            "perlin2" => {
                let p = PerlinNoise::new(&mut JavaRandom::new(r.v(0).l()), r.v(1).i() as usize);
                let got = p.get_region_2d(
                    None,
                    r.v(2).i(),
                    r.v(3).i(),
                    r.v(4).i(),
                    r.v(5).i(),
                    r.v(6).d(),
                    r.v(7).d(),
                    0.5,
                );
                assert_eq!(bits(&got), want_bits(&r.section("out")), "line {}: perlin2", r.line);
            }
            "perlin3reuse" => {
                // Same parameters as Probe.java: getRegion(buf, 13, 7, -9, 2, 2, 2, 8.5, 4.25, 8.5)
                let p = PerlinNoise::new(&mut JavaRandom::new(r.v(0).l()), r.v(1).i() as usize);
                let buf: Vec<f64> = r.section("in").iter().map(|v| v.d()).collect();
                let got = p.get_region(Some(buf), 13, 7, -9, 2, 2, 2, 8.5, 4.25, 8.5);
                assert_eq!(bits(&got), want_bits(&r.section("out")), "line {}: perlin3reuse", r.line);
            }
            other => panic!("line {}: unknown op {other}", r.line),
        }
        checked += 1;
    }
    assert!(checked > 300, "suspiciously few checks: {checked}");
    println!("{checked} noise records identical to the original");
}
