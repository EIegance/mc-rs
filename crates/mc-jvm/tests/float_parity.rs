//! Cross-architecture guard (arm-float-parity): the port's transcendental functions and NaN bits against a fixed table of
//! results of the original JVM on x86_64 (sampled from the oracle goldens by tools/scripts/gen_float_table.py; no golden is
//! needed to run this). It runs on x86_64 and on aarch64: a platform libm call or hardware NaN creeping into the game maths
//! shows up as a difference here.

mod table {
    include!("float_table.rs");
}

use mc_jvm::{java_math, soft_math, strict_math, strict_trig};

const PI_4: f64 = std::f64::consts::FRAC_PI_4;

#[test]
fn sin_cos_match_the_x86_jvm() {
    for (op, rows) in [("sin", table::MSIN), ("cos", table::MCOS)] {
        let (mut x87, mut strict) = (0, 0);
        for &(x, want) in rows {
            let x = f64::from_bits(x);
            let got = if op == "sin" { java_math::sin(x) } else { java_math::cos(x) };
            if java_math::LINUX_X87 {
                // the table is the Linux x86_64 JVM's: x87 below pi/4, fdlibm above
                assert_eq!(got.to_bits(), want, "{op}({:016x}) = {got:e}", x.to_bits());
            }
            if x.abs() < PI_4 {
                // the x87 model, on every platform
                let soft = if op == "sin" { soft_math::fsin(x) } else { soft_math::fcos(x) };
                assert_eq!(soft.to_bits(), want, "x87 model {op}({:016x}) = {soft:e}", x.to_bits());
                x87 += 1;
            } else {
                let s = if op == "sin" { strict_trig::sin(x) } else { strict_trig::cos(x) };
                assert_eq!(s.to_bits(), want, "fdlibm {op}({:016x})", x.to_bits());
                strict += 1;
            }
        }
        assert!(x87 > 100 && strict > 100, "{op}: {x87} x87-range rows, {strict} fdlibm rows");
    }
}

#[test]
fn strict_functions_match_the_jvm() {
    for &(x, want) in table::SSIN {
        assert_eq!(strict_trig::sin(f64::from_bits(x)).to_bits(), want, "StrictMath.sin({x:016x})");
    }
    for &(x, want) in table::SCOS {
        assert_eq!(strict_trig::cos(f64::from_bits(x)).to_bits(), want, "StrictMath.cos({x:016x})");
    }
    for &(y, x, want) in table::SATAN2 {
        assert_eq!(strict_trig::atan2(f64::from_bits(y), f64::from_bits(x)).to_bits(), want, "atan2({y:016x}, {x:016x})");
    }
    for &(x, want) in table::SLOG {
        assert_eq!(strict_math::log(f64::from_bits(x)).to_bits(), want, "StrictMath.log({x:016x})");
    }
}

#[test]
fn pow_of_two_matches_as_a_float() {
    for &(y, want) in table::MPOW2 {
        let (y, want) = (f64::from_bits(y), f64::from_bits(want));
        let got = java_math::pow(2.0, y);
        assert_eq!((got as f32).to_bits(), (want as f32).to_bits(), "pow(2, {y:e}) = {got:e} vs {want:e}");
        // and within an ulp of the JVM's double
        assert!((got.to_bits() as i64 - want.to_bits() as i64).abs() <= 1, "pow(2, {y:e}) = {got:e} vs {want:e}");
    }
}

#[test]
fn invalid_operations_give_the_x86_default_nan() {
    for &(x, want) in table::SQRTF {
        let got = java_math::sqrt(f32::from_bits(x) as f64) as f32;
        assert_eq!(got.to_bits(), want, "MathHelper.sqrt_float({x:08x})");
    }
    for &(x, want) in table::SQRTD {
        let got = java_math::sqrt(f64::from_bits(x)) as f32;
        assert_eq!(got.to_bits(), want, "MathHelper.sqrt_double({x:016x})");
    }
    let nan = 0xFFF8_0000_0000_0000u64;
    let zero = std::hint::black_box(0.0f64);
    let inf = std::hint::black_box(f64::INFINITY);
    assert_eq!(java_math::sqrt(-1.0).to_bits(), nan);
    assert_eq!(java_math::div(zero, zero).to_bits(), nan);
    assert_eq!(java_math::div(inf, inf).to_bits(), nan);
    assert_eq!(java_math::sub(inf, inf).to_bits(), nan);
    assert_eq!(java_math::mul(zero, inf).to_bits(), nan);
    assert_eq!(java_math::divf(0.0, std::hint::black_box(0.0)).to_bits(), 0xFFC0_0000);
    // a NaN operand is propagated as it is
    let pos = std::hint::black_box(f64::from_bits(0x7FF8_0000_0000_0001));
    assert_eq!(java_math::div(pos, 2.0).to_bits(), 0x7FF8_0000_0000_0001);
    assert_eq!(java_math::sqrt(pos).to_bits(), 0x7FF8_0000_0000_0001);
    // the remainder's NaN follows the platform rule (Linux: sign set)
    if java_math::LINUX_X87 {
        assert_eq!(java_math::drem(1.0, zero).to_bits(), nan);
        assert_eq!(java_math::frem(1.0, 0.0).to_bits(), 0xFFC0_0000);
    }
}

/// On x86_64 Linux the real x87 instructions are available: the software model must give the same bits on a large
/// pseudo-random sample (the table above pins the model on every platform; this checks it beyond the recorded inputs).
/// The hardware's own extended result is 1 ulp off the correctly rounded one in ~1 % of the inputs, and that changes the double
/// in ~1e-5 of them (29 of 3 million measured on the Oracle VM): the model is expected to differ there, never more often.
/// (The misses depend on the CPU vendor's microcode, which is why the game runs the model, not the instructions.)
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn the_x87_model_matches_the_hardware() {
    let mut s = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        s
    };
    let mut bad = Vec::new();
    for i in 0..3_000_000u64 {
        let u = next();
        // uniform in (-pi/4, pi/4), every 4th one with a random magnitude down to 2^-60
        let mut x = ((u >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0) * PI_4;
        if i % 4 == 0 {
            x *= f64::from_bits((1023 - (next() % 60)) << 52);
        }
        if x.abs() >= PI_4 {
            continue;
        }
        let (hs, hc) = (soft_math::hardware::fsin(x), soft_math::hardware::fcos(x));
        if soft_math::fsin(x).to_bits() != hs.to_bits() || soft_math::fcos(x).to_bits() != hc.to_bits() {
            bad.push(x.to_bits());
        }
    }
    assert!(bad.len() < 100, "{} of 3000000 differ (about 30 expected), first {:016x?}", bad.len(), &bad[..bad.len().min(5)]);
    eprintln!("x87 model vs hardware: {} of 3000000 differ", bad.len());
}
