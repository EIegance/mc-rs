//! Platform-independent software maths (double-double arithmetic: only IEEE `+ - * /`, no FMA, no libm: the same bits on every
//! platform). [`fsin`] / [`fcos`]: a software model of the x87 `fsin` / `fcos` instructions for |x| < pi/4, as HotSpot 8 on Linux x86_64 executes `Math.sin` /
//! `Math.cos` there (`MacroAssembler::trigfunc`, see [`crate::java_math`]): the value the x87 unit computes at 64-bit mantissa
//! precision, rounded to a double by `fstp qword`.
//!
//! The port runs this model on every host, x86_64 included: the x87 microcode is not host-independent (an Intel Xeon
//! returns 1 ulp more than the AMD EPYC that recorded `javamath2.golden` on two of its inputs, pinned in
//! `java_math::tests::the_x87_range_is_host_independent`). The model is the definition; [`hardware`] keeps the instructions
//! for the measurement test only.
//!
//! aarch64 has no x87 unit, and no libm gives these bits, so the port computes the true sine / cosine in double-double
//! arithmetic (about 106 bits; only IEEE `+ - * /`, no FMA, no libm: the same bits on every platform), rounds it to a 64-bit
//! mantissa and then to a 53-bit one (double rounding, exactly like `fld`, `fsin`, `fstp`). The x87 microcode returns the
//! correctly rounded extended value for practically every input; a 1 ulp (extended) miss only shows after the second rounding
//! once in ~2000 of those, and the 126000 recorded inputs of `javamath2.golden` (`oracle_java_math`) are all reproduced.
//! Measured against the real instructions (`float_parity::the_x87_model_matches_the_hardware`): the extended result differs from the
//! correctly rounded one in ~1 % of the inputs, always when the true value lies within 0.03 ulp of a rounding tie, and that
//! changes the double in ~8 in a million calls; those cannot be predicted without the microcode (accepted residual).
//! [`exp2`]: `2^y`, correctly rounded (what `Math.pow(2.0, y)` is within an ulp; the callers cast to `float`).

// Constants are written exactly as in the usual references.
#![allow(clippy::excessive_precision, clippy::approx_constant)]

#[derive(Clone, Copy)]
struct Dd {
    hi: f64,
    lo: f64,
}

fn quick_two_sum(a: f64, b: f64) -> Dd {
    let s = a + b;
    Dd { hi: s, lo: b - (s - a) }
}

fn two_sum(a: f64, b: f64) -> Dd {
    let s = a + b;
    let bb = s - a;
    Dd { hi: s, lo: (a - (s - bb)) + (b - bb) }
}

/// Veltkamp split into two 26-bit halves (Dekker's exact product without FMA).
fn split(a: f64) -> (f64, f64) {
    let t = 134217729.0 * a;
    let hi = t - (t - a);
    (hi, a - hi)
}

fn two_prod(a: f64, b: f64) -> Dd {
    let p = a * b;
    let (ah, al) = split(a);
    let (bh, bl) = split(b);
    Dd { hi: p, lo: ((ah * bh - p) + ah * bl + al * bh) + al * bl }
}

fn add(a: Dd, b: Dd) -> Dd {
    let s = two_sum(a.hi, b.hi);
    let t = two_sum(a.lo, b.lo);
    let e = s.lo + t.hi;
    let s = quick_two_sum(s.hi, e);
    quick_two_sum(s.hi, s.lo + t.lo)
}

fn neg(a: Dd) -> Dd {
    Dd { hi: -a.hi, lo: -a.lo }
}

fn mul(a: Dd, b: Dd) -> Dd {
    let p = two_prod(a.hi, b.hi);
    quick_two_sum(p.hi, p.lo + (a.hi * b.lo + a.lo * b.hi))
}

/// `a / b` for a small integer-valued `b`, to double-double accuracy.
fn div_small(a: Dd, b: f64) -> Dd {
    let q1 = a.hi / b;
    let r = add(a, neg(two_prod(q1, b)));
    let q2 = r.hi / b;
    let r = add(r, neg(two_prod(q2, b)));
    let q3 = r.hi / b;
    add(quick_two_sum(q1, q2), Dd { hi: q3, lo: 0.0 })
}

/// sin(x) for the double `x`, |x| < pi/4, as a double-double (Taylor series, 15 terms: x^31/31! < 2^-110).
fn sin_dd(x: f64) -> Dd {
    let x2 = two_prod(x, x);
    let mut term = Dd { hi: x, lo: 0.0 };
    let mut sum = term;
    let mut k = 2.0;
    for _ in 0..15 {
        term = neg(div_small(div_small(mul(term, x2), k), k + 1.0));
        sum = add(sum, term);
        k += 2.0;
    }
    sum
}

/// cos(x), see [`sin_dd`].
fn cos_dd(x: f64) -> Dd {
    let x2 = two_prod(x, x);
    let mut term = Dd { hi: 1.0, lo: 0.0 };
    let mut sum = term;
    let mut k = 1.0;
    for _ in 0..15 {
        term = neg(div_small(div_small(mul(term, x2), k), k + 1.0));
        sum = add(sum, term);
        k += 2.0;
    }
    sum
}

/// Round to nearest even, dropping the low `d` bits of the non-negative `s`.
fn round_drop(s: u128, d: u32) -> u128 {
    if d == 0 {
        return s;
    }
    let q = s >> d;
    let rem = s & ((1u128 << d) - 1);
    let half = 1u128 << (d - 1);
    if rem > half || (rem == half && q & 1 == 1) {
        q + 1
    } else {
        q
    }
}

/// The double-double `v` (positive, normal, not near the exponent limits) rounded to a 64-bit mantissa (the x87 extended
/// format) and then to a double.
fn round_extended_then_double(v: Dd) -> f64 {
    let bits = v.hi.to_bits();
    let ebits = (bits >> 52) as i64;
    let m = (bits & ((1u64 << 52) - 1)) | (1u64 << 52);
    // value = S * 2^(ebits - 1075 - 64)
    let scale = f64::from_bits(((1023 + 64 + 1075 - ebits) as u64) << 52);
    let s = ((m as i128) << 64) + (v.lo * scale) as i128;
    let s = s as u128;
    let p = 127 - s.leading_zeros();
    let drop1 = p - 63;
    let ext = round_drop(s, drop1) << drop1; // the 64-bit-mantissa value, in the same unit (may have carried to 65 bits)
    let p2 = 127 - ext.leading_zeros();
    let drop2 = p2 - 52;
    let r = round_drop(ext, drop2); // 53 bits (2^53 after a carry)
    let exp = drop2 as i64 + ebits - 1075 - 64;
    r as f64 * f64::from_bits(((1023 + exp) as u64) << 52)
}

/// The double-double `v` (nonzero) rounded like the x87 does, keeping its sign.
fn finish(v: Dd) -> f64 {
    if v.hi < 0.0 {
        -round_extended_then_double(neg(v))
    } else {
        round_extended_then_double(v)
    }
}

/// `fsin` of a double with |x| < pi/4 (the caller checks), rounded to a double.
pub fn fsin(x: f64) -> f64 {
    if x.abs() < 1.0 / 134217728.0 {
        // |x| < 2^-27: sin x = x (1 - x^2/6) is within 2^-55 relative of x: the double is x itself (also +-0, subnormals)
        return x;
    }
    finish(sin_dd(x))
}

/// `fcos` of a double with |x| < pi/4, rounded to a double.
pub fn fcos(x: f64) -> f64 {
    if x.abs() < 1.0 / 134217728.0 {
        return 1.0; // cos x = 1 - x^2/2 with x^2/2 < 2^-55: rounds to 1
    }
    finish(cos_dd(x))
}

/// The real x87 `fsin` / `fcos` of this CPU, for measuring the model against the hardware
/// (`float_parity::the_x87_model_matches_the_hardware`). Never call them from game code: their bits depend on the CPU vendor.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[doc(hidden)]
pub mod hardware {
    use core::arch::asm;

    /// `fsin` on the x87 stack at the process' precision control (Linux: extended, 64-bit mantissa), rounded to a
    /// double by `fstp qword`.
    pub fn fsin(x: f64) -> f64 {
        let mut out = core::mem::MaybeUninit::<f64>::uninit();
        // SAFETY: the pointers are to live locals; the x87 stack is empty on entry and left empty; `fstp qword` writes all 8 bytes.
        unsafe {
            asm!(
                "fld qword ptr [{x}]",
                "fsin",
                "fstp qword ptr [{o}]",
                x = in(reg) &x,
                o = in(reg) out.as_mut_ptr(),
                out("st(0)") _, out("st(1)") _, out("st(2)") _, out("st(3)") _,
                out("st(4)") _, out("st(5)") _, out("st(6)") _, out("st(7)") _,
                options(nostack)
            );
            out.assume_init()
        }
    }

    /// `fcos`, see [`fsin`].
    pub fn fcos(x: f64) -> f64 {
        let mut out = core::mem::MaybeUninit::<f64>::uninit();
        // SAFETY: as in `fsin`.
        unsafe {
            asm!(
                "fld qword ptr [{x}]",
                "fcos",
                "fstp qword ptr [{o}]",
                x = in(reg) &x,
                o = in(reg) out.as_mut_ptr(),
                out("st(0)") _, out("st(1)") _, out("st(2)") _, out("st(3)") _,
                out("st(4)") _, out("st(5)") _, out("st(6)") _, out("st(7)") _,
                options(nostack)
            );
            out.assume_init()
        }
    }
}

/// exp(t) for |t| <= 0.35 as a double-double (Taylor series, 24 terms).
fn exp_dd(t: Dd) -> Dd {
    let mut term = Dd { hi: 1.0, lo: 0.0 };
    let mut sum = term;
    let mut k = 1.0;
    for _ in 0..24 {
        term = div_small(mul(term, t), k);
        sum = add(sum, term);
        k += 1.0;
    }
    sum
}

/// `2^y` rounded to the nearest double (the exact rounding of the true value; Java's `Math.pow(2.0, y)` is within an ulp of it
/// and every caller casts to `float`). `2^y = 2^n * exp(f * ln 2)` with `n = round(y)`, `f = y - n` exact.
pub fn exp2(y: f64) -> f64 {
    const LN2: Dd = Dd { hi: 6.931471805599452862e-01, lo: 2.319046813846299558e-17 };
    if y.is_nan() {
        return y;
    }
    if y >= 1024.0 {
        return f64::INFINITY;
    }
    if y <= -1080.0 {
        return 0.0;
    }
    let n = y.round();
    let f = y - n; // exact: |f| <= 0.5, same binade or smaller
    let e = exp_dd(mul(Dd { hi: f, lo: 0.0 }, LN2));
    let r = e.hi + e.lo;
    // scale by 2^n in two exact steps (a single power of two may not be representable)
    let n = n as i32;
    let (a, b) = (n / 2, n - n / 2);
    r * f64::from_bits(((1023 + a) as u64) << 52) * f64::from_bits(((1023 + b) as u64) << 52)
}
