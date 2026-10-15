//! Differential test: StrictMath.sin / cos (fdlibm) vs. the JVM (oracle/golden/javamath.golden), raw bits,
//! including range reduction of huge arguments and NaN/infinity; plus the recorded facts about java.lang.Math.

use mc_golden::load;
use mc_jvm::strict_trig;

#[test]
fn strict_trig_matches_oracle() {
    let records = load("javamath.golden");
    let (mut sins, mut coss, mut atans) = (0, 0, 0);
    for r in &records {
        match r.op.as_str() {
            "jmath" => {
                // HotSpot's Math.sin/cos are within 1 ulp of StrictMath; Math.pow(x, 2.0) == x * x (D29). The last fact
                // holds for the Windows JVM only: on Linux the interpreter's pow(x, 2.0) is 1 ulp off x * x on some
                // inputs (C2 compiles it to x * x), so which holds depends on the JIT state (D220 / java_math::pow2).
                assert!(r.v(1).z() && r.v(2).z(), "line {}: java.lang.Math facts changed", r.line);
                assert!(r.v(3).z() || cfg!(not(windows)), "line {}: Math.pow(x, 2.0) is not x * x on Windows", r.line);
            }
            "ssin" | "scos" => {
                let x = r.v(0).d();
                let got = if r.op == "ssin" { strict_trig::sin(x) } else { strict_trig::cos(x) };
                assert_eq!(
                    got.to_bits(),
                    r.v(1).d_bits(),
                    "line {}: {}({x:e} = {:016x}) = {got:e}",
                    r.line,
                    r.op,
                    x.to_bits()
                );
                if r.op == "ssin" {
                    sins += 1
                } else {
                    coss += 1
                }
            }
            "jatan2" => assert!(r.v(0).z(), "line {}: Math.atan2 is not StrictMath.atan2 on the oracle JVM", r.line),
            "satan2" => {
                let (y, x) = (r.v(0).d(), r.v(1).d());
                let got = strict_trig::atan2(y, x);
                assert_eq!(got.to_bits(), r.v(2).d_bits(), "line {}: atan2({y:e}, {x:e}) = {got:e}", r.line);
                atans += 1;
            }
            other => panic!("unknown op {other}"),
        }
    }
    assert_eq!((sins, coss, atans), (40016, 40016, 30169));
    eprintln!("strict trig: {sins} sin + {coss} cos + {atans} atan2 results bit-identical");
}
