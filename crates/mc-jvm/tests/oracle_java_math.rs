//! Differential test: `mc_jvm::java_math` vs. java.lang.Math on the platform this runs on (oracle/golden/javamath2.golden,
//! captured per machine by `oracle.py javamath2`; the records come from an -Xint child JVM, see JavaMath2Probe).
//! Raw bits: Math.sin / cos (dense below pi/4, +-70 ulps around the pi/4 boundary, random, specials), `%` on floats and
//! doubles (NaN signs, infinities, signed zeros), Math.pow(x, 2.0) and the 2^y of NoteBlock / the dragon's wings.

use mc_golden::load;
use mc_jvm::{java_math, soft_math};

#[test]
fn java_math_matches_oracle() {
    let (mut sins, mut coss, mut frems, mut drems, mut pow2s, mut powgs) = (0, 0, 0, 0, 0, 0);
    let (mut pow2_off, mut powg_off, mut powg_float_off) = (0, 0, 0);
    let (mut soft_off, mut soft_n) = (0, 0);
    for r in load("javamath2.golden") {
        match r.op.as_str() {
            "msin" | "mcos" => {
                let x = r.v(0).d();
                let got = if r.op == "msin" { java_math::sin(x) } else { java_math::cos(x) };
                assert_eq!(got.to_bits(), r.v(1).d_bits(), "line {}: {}({x:e} = {:016x}) = {got:e}", r.line, r.op, x.to_bits());
                if java_math::LINUX_X87 && x.abs() < std::f64::consts::FRAC_PI_4 {
                    // the software model of the x87 (what every host runs; `got` above) must give the bits of the recorded run
                    let soft = if r.op == "msin" { soft_math::fsin(x) } else { soft_math::fcos(x) };
                    if soft.to_bits() != r.v(1).d_bits() {
                        eprintln!("SOFT MISMATCH line {}: {}({:016x}) soft {:016x} golden {:016x}", r.line, r.op, x.to_bits(), soft.to_bits(), r.v(1).d_bits());
                        soft_off += 1;
                    }
                    soft_n += 1;
                }
                if r.op == "msin" {
                    sins += 1
                } else {
                    coss += 1
                }
            }
            "mfrem" => {
                let (a, b) = (r.v(0).f(), r.v(1).f());
                let got = java_math::frem(a, b);
                assert_eq!(got.to_bits(), r.v(2).f_bits(), "line {}: {:08x} % {:08x}", r.line, a.to_bits(), b.to_bits());
                frems += 1;
            }
            "mdrem" => {
                let (a, b) = (r.v(0).d(), r.v(1).d());
                let got = java_math::drem(a, b);
                assert_eq!(got.to_bits(), r.v(2).d_bits(), "line {}: {:016x} % {:016x}", r.line, a.to_bits(), b.to_bits());
                drems += 1;
            }
            "mpow2" => {
                // Math.pow(x, 2.0): x * x on Windows; the Linux interpreter is 1 ulp off x * x on ~2e-4 of the inputs
                // (C2 compiles it to x * x), so the model is x * x and the deviation is counted, not asserted
                let x = r.v(0).d();
                if java_math::pow2(x).to_bits() != r.v(1).d_bits() {
                    pow2_off += 1;
                }
                pow2s += 1;
            }
            "mpowg" => {
                // the 2^y sites cast to float: the Rust pow may be an ulp off Java's, the float must be identical
                let (x, y) = (r.v(0).d(), r.v(1).d());
                // (only the base 2 of the game's sites is ported; the other recorded bases are counted, not run)
                let want = r.v(2).d();
                if x == 2.0 {
                    let got = java_math::pow(x, y);
                    if got.to_bits() != want.to_bits() {
                        powg_off += 1;
                    }
                    if (got as f32).to_bits() != (want as f32).to_bits() {
                        powg_float_off += 1;
                    }
                }
                powgs += 1;
            }
            other => panic!("line {}: unknown op {other}", r.line),
        }
    }
    assert!(sins > 50_000 && coss > 50_000 && frems > 500 && drems > 500 && pow2s == 150 && powgs == 150);
    assert_eq!(soft_off, 0, "the x87 software model differs from the recorded run on {soft_off} of {soft_n} x87-range inputs");
    assert_eq!(powg_float_off, 0, "Math.pow(2, y) cast to float differs from the platform pow");
    if cfg!(windows) {
        assert_eq!(pow2_off, 0, "Math.pow(x, 2.0) is not x * x on Windows");
    }
    eprintln!(
        "java_math ({}): {sins} sin + {coss} cos + {frems} frem + {drems} drem bit-identical; pow(x, 2.0) {pow2_off} of {pow2s} \
         not x * x; pow(x, y) {powg_off} of {powgs} off by an ulp (floats of 2^y identical)",
        if java_math::LINUX_X87 { "linux x87" } else { "fdlibm" }
    );
}
