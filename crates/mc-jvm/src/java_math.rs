//! `java.lang.Math` as the oracle JVM (HotSpot 8, Zulu 8.0.504) computes it, per platform (D220, D240).
//!
//! The same Java code gives different bits on different operating systems, because HotSpot 8 does not run fdlibm for
//! `Math.sin` / `Math.cos` / `%` everywhere:
//!
//! | operation | Windows x86_64 | Linux x86_64 |
//! |---|---|---|
//! | `Math.sin` / `Math.cos` | the interpreter and C1: fdlibm (= `StrictMath`); C2 differs on ~1 % of inputs (x87 at 53-bit precision) | x87 `fsin` / `fcos` at 64-bit precision for \|x\| < pi/4 (`MacroAssembler::trigfunc`), fdlibm otherwise; the same in every tier |
//! | `float % float` / `double % double`, invalid (`inf % x`, `x % 0`) | the default NaN, positive unless the dividend is -infinity (`+inf % 360`, `-0.0 % 0.0`, `1 % 0` -> `0x7fc00000`, `-inf % 360` -> `0xffc00000`) | glibc `fmod`: the x86 default NaN, sign set (`0xffc00000`) |
//! | `Math.pow(x, 2.0)` | `x * x` | interpreter 1 ulp off `x * x` on 44 of 200000 inputs, C2 `x * x`: depends on the JIT state |
//!
//! This module picks the behaviour of the platform the port runs on, so a Linux `mc_serve` computes like Java-on-Linux
//! and a Windows one like Java-on-Windows (the goldens are captured per platform; D220). Windows uses the
//! interpreter / C1 behaviour: it is what the cold call sites of the game get (a player's `dropItem`, a world-gen
//! feature), it is deterministic, and the C2 variant is JIT-timing dependent in the original itself (D29).
//!
//! Platforms other than Windows and Linux x86_64 use the Windows column (no oracle exists for them).

use crate::strict_trig;
use crate::soft_math;

/// True when [`sin`] / [`cos`] use the x87 instructions and the invalid-`%` NaN has its sign bit set (Linux x86_64).
///
/// aarch64 Linux (the AWS / Oracle build VMs) takes the Linux column too, because the goldens are the x86_64 Linux JVM's:
/// it has no x87 unit, so [`soft_math`] models `fsin` / `fcos` (D-pending arm-float-parity).
pub const LINUX_X87: bool = cfg!(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")));

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod x87 {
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

/// `Math.sin(x)`.
#[inline]
pub fn sin(x: f64) -> f64 {
    #[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
    if x.abs() < std::f64::consts::FRAC_PI_4 {
        // HotSpot's trigfunc compares |x| with the double pi/4; the boundary records of javamath2 pin the test
        #[cfg(target_arch = "x86_64")]
        return x87::fsin(x);
        #[cfg(not(target_arch = "x86_64"))]
        return soft_math::fsin(x);
    }
    strict_trig::sin(x)
}

/// `Math.cos(x)`.
#[inline]
pub fn cos(x: f64) -> f64 {
    #[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
    if x.abs() < std::f64::consts::FRAC_PI_4 {
        #[cfg(target_arch = "x86_64")]
        return x87::fcos(x);
        #[cfg(not(target_arch = "x86_64"))]
        return soft_math::fcos(x);
    }
    strict_trig::cos(x)
}

/// `Math.pow(x, 2.0)`: `x * x` on both platforms (C2's strength reduction; the interpreter on Linux is 1 ulp off on
/// about 2e-4 of the inputs, which cannot be reproduced without modelling the JIT; the golden records the first 150
/// calls, all interpreted, in `mpow2`).
#[inline]
pub fn pow2(x: f64) -> f64 {
    x * x
}

/// `Math.pow(x, y)` for the sites that use it with a base of 2 (`NoteBlock` pitch, the ender dragon's wings): `2^y`
/// correctly rounded by [`soft_math::exp2`] (no platform libm: its `pow` differs between glibc / musl / macOS / MSVC).
/// Java's own `pow` is x87-based on Linux and differs on ~10 % of `2^y` inputs by an ulp; every site casts the result to
/// `float`, which hides it (checked in `oracle_java_math` over the recorded `mpowg` inputs). Other bases are not ported.
#[inline]
pub fn pow(x: f64, y: f64) -> f64 {
    if x != 2.0 {
        panic!("Math.pow with a base other than 2.0 is not ported");
    }
    soft_math::exp2(y)
}

/// The NaN an invalid operation (`0.0 / 0.0`, `inf - inf`, `sqrt(-1)`) produces on x86: the "default NaN", sign bit SET
/// (`0xFFF8000000000000`). aarch64 hardware produces the positive `0x7FF8...` instead, so every site where the port can
/// divide or take a root of a value that may be zero / negative goes through [`div`], [`sqrt`] ... and gets the x86 bits on
/// every platform (the bits are observable: `Double.doubleToRawLongBits` in the oracle's entity records, D-pending arm-float-parity).
pub const X86_DEFAULT_NAN64: f64 = f64::from_bits(0xFFF8_0000_0000_0000);

/// [`X86_DEFAULT_NAN64`] for `float`.
pub const X86_DEFAULT_NAN32: f32 = f32::from_bits(0xFFC0_0000);

/// The result `r` of an operation on `a` and `b`, with the x86 NaN bits: a NaN made from two non-NaN operands (an invalid
/// operation) is the x86 default NaN; a NaN operand is propagated by the hardware the same way on both architectures
/// (quieted, payload and sign kept).
#[inline]
pub fn x86_nan64(r: f64, a: f64, b: f64) -> f64 {
    if r.is_nan() && !a.is_nan() && !b.is_nan() {
        X86_DEFAULT_NAN64
    } else {
        r
    }
}

/// [`x86_nan64`] for `float`.
#[inline]
pub fn x86_nan32(r: f32, a: f32, b: f32) -> f32 {
    if r.is_nan() && !a.is_nan() && !b.is_nan() {
        X86_DEFAULT_NAN32
    } else {
        r
    }
}

/// Java `double / double`: `0.0 / 0.0` and `inf / inf` give the x86 default NaN (negative) on every platform.
#[inline]
pub fn div(a: f64, b: f64) -> f64 {
    x86_nan64(a / b, a, b)
}

/// Java `float / float`, see [`div`].
#[inline]
pub fn divf(a: f32, b: f32) -> f32 {
    x86_nan32(a / b, a, b)
}

/// Java `a - b` for doubles: `inf - inf` gives the x86 default NaN.
#[inline]
pub fn sub(a: f64, b: f64) -> f64 {
    x86_nan64(a - b, a, b)
}

/// Java `a * b` for doubles: `0 * inf` gives the x86 default NaN.
#[inline]
pub fn mul(a: f64, b: f64) -> f64 {
    x86_nan64(a * b, a, b)
}

/// `Math.sqrt(x)`: IEEE square root (identical everywhere); the root of a negative number is the x86 default NaN.
#[inline]
pub fn sqrt(x: f64) -> f64 {
    x86_nan64(x.sqrt(), x, 0.0)
}

/// Java `float %` (`frem`). Same value as Rust `%` (truncated remainder, exact), but the NaN bit patterns are the
/// platform's: for an invalid operation (`inf % x`, `x % 0`) Windows (`SharedRuntime::frem` -> MSVC `fmod`) returns
/// the default NaN `0x7fc00000`, negative only for a `-inf` dividend; Linux (glibc `fmod`) the x86 default NaN
/// `0xffc00000` always. A NaN operand is returned quieted (the first NaN, dividend before divisor).
/// Not pinned: a *signalling* NaN operand (the interpreter's runtime call returns it as it is on Windows, compiled code
/// quiets it - `math.golden` was captured in the latter state) and NaN % NaN; the game never produces either.
/// Verified against oracle/golden/math.golden and javamath2.golden.
#[inline]
pub fn frem(a: f32, b: f32) -> f32 {
    let r = a % b;
    if !r.is_nan() {
        r
    } else if a.is_nan() {
        f32::from_bits(a.to_bits() | 0x0040_0000) // NaN operands come back quieted, payload kept
    } else if b.is_nan() {
        f32::from_bits(b.to_bits() | 0x0040_0000)
    } else {
        invalid_nan32(a, LINUX_X87)
    }
}

/// The NaN of an invalid `float %` (`a` is the dividend) on Linux (`x87`: always the x86 default NaN, sign set) or on Windows
/// (positive, except for a -infinity dividend). A function of the platform flag so that both rules are tested on either.
fn invalid_nan32(a: f32, x87: bool) -> f32 {
    if x87 {
        f32::from_bits(0xffc0_0000)
    } else {
        // Windows (MSVC fmod): positive, except for a -infinity dividend
        f32::from_bits(if a == f32::NEG_INFINITY { 0xffc0_0000 } else { 0x7fc0_0000 })
    }
}

/// Java `double %` (`drem`); see [`frem`]. The default NaN is `0x7ff8000000000000`, with the sign rule of [`frem`].
#[inline]
pub fn drem(a: f64, b: f64) -> f64 {
    let r = a % b;
    if !r.is_nan() {
        r
    } else if a.is_nan() {
        f64::from_bits(a.to_bits() | 0x0008_0000_0000_0000)
    } else if b.is_nan() {
        f64::from_bits(b.to_bits() | 0x0008_0000_0000_0000)
    } else {
        invalid_nan64(a, LINUX_X87)
    }
}

/// [`invalid_nan32`] for `double %`.
fn invalid_nan64(a: f64, x87: bool) -> f64 {
    if x87 {
        f64::from_bits(0xfff8_0000_0000_0000)
    } else {
        f64::from_bits(if a == f64::NEG_INFINITY { 0xfff8_0000_0000_0000 } else { 0x7ff8_0000_0000_0000 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The invalid-`%` NaN rule of both platforms, whichever one this runs on (the mutation runs are on Linux, where the Windows rule
    /// is otherwise never executed): Linux always has the sign set, Windows only for a -infinity dividend.
    #[test]
    fn the_invalid_remainder_nan_follows_the_platform_rule() {
        for a in [f32::INFINITY, f32::NEG_INFINITY, 1.0, -1.0, 0.0, -0.0] {
            assert_eq!(invalid_nan32(a, true).to_bits(), 0xffc0_0000);
            let win = if a == f32::NEG_INFINITY { 0xffc0_0000 } else { 0x7fc0_0000 };
            assert_eq!(invalid_nan32(a, false).to_bits(), win, "{a}");
        }
        for a in [f64::INFINITY, f64::NEG_INFINITY, 1.0, -1.0, 0.0, -0.0] {
            assert_eq!(invalid_nan64(a, true).to_bits(), 0xfff8_0000_0000_0000);
            let win = if a == f64::NEG_INFINITY { 0xfff8_0000_0000_0000 } else { 0x7ff8_0000_0000_0000 };
            assert_eq!(invalid_nan64(a, false).to_bits(), win, "{a}");
        }
        // and the public functions use this platform's rule
        assert_eq!(frem(f32::NEG_INFINITY, 360.0).to_bits(), invalid_nan32(f32::NEG_INFINITY, LINUX_X87).to_bits());
        assert_eq!(frem(f32::INFINITY, 360.0).to_bits(), invalid_nan32(f32::INFINITY, LINUX_X87).to_bits());
        assert_eq!(drem(1.0, 0.0).to_bits(), invalid_nan64(1.0, LINUX_X87).to_bits());
        assert_eq!(drem(f64::NEG_INFINITY, 2.0).to_bits(), invalid_nan64(f64::NEG_INFINITY, LINUX_X87).to_bits());
    }

    /// The pi/4 boundary: HotSpot's `trigfunc` takes the x87 path for |x| < pi/4 only (the double pi/4). At pi/4 itself the x87 result and
    /// fdlibm's are the same bits for sin and cos (measured on the Oracle VM: sin 3fe6a09e667f3bcc, cos 3fe6a09e667f3bcd), so `<` -> `<=`
    /// in [`sin`] / [`cos`] is an equivalent mutant; the test pins the agreement, and that the next doubles below pi/4 take the x87 path.
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    #[test]
    fn the_pi_over_4_boundary_is_strict() {
        let x = std::f64::consts::FRAC_PI_4;
        assert_eq!(x87::fsin(x).to_bits(), strict_trig::sin(x).to_bits());
        assert_eq!(x87::fcos(x).to_bits(), strict_trig::cos(x).to_bits());
        let below = f64::from_bits(x.to_bits() - 1);
        assert_eq!(sin(below).to_bits(), x87::fsin(below).to_bits());
        assert_eq!(cos(below).to_bits(), x87::fcos(below).to_bits());
        assert_eq!(sin(x).to_bits(), strict_trig::sin(x).to_bits());
        assert_eq!(cos(x).to_bits(), strict_trig::cos(x).to_bits());
        assert_eq!(sin(-x).to_bits(), strict_trig::sin(-x).to_bits());
        assert_eq!(cos(-x).to_bits(), strict_trig::cos(-x).to_bits());
    }
}
