//! `java.lang.Math` as the oracle JVM (HotSpot 8, Zulu 8.0.504) computes it, per platform (D220, D23x).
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

/// True when [`sin`] / [`cos`] use the x87 instructions and the invalid-`%` NaN has its sign bit set (Linux x86_64).
pub const LINUX_X87: bool = cfg!(all(target_os = "linux", target_arch = "x86_64"));

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod x87 {
    use core::arch::asm;

    /// `fsin` on the x87 stack at the process' precision control (Linux: extended, 64-bit mantissa), rounded to a
    /// double by `fstp qword`.
    pub fn fsin(x: f64) -> f64 {
        let mut out = 0.0f64;
        // SAFETY: the pointers are to live locals; the x87 stack is empty on entry and left empty.
        unsafe {
            asm!(
                "fld qword ptr [{x}]",
                "fsin",
                "fstp qword ptr [{o}]",
                x = in(reg) &x,
                o = in(reg) &mut out,
                out("st(0)") _, out("st(1)") _, out("st(2)") _, out("st(3)") _,
                out("st(4)") _, out("st(5)") _, out("st(6)") _, out("st(7)") _,
                options(nostack)
            );
        }
        out
    }

    /// `fcos`, see [`fsin`].
    pub fn fcos(x: f64) -> f64 {
        let mut out = 0.0f64;
        // SAFETY: as in `fsin`.
        unsafe {
            asm!(
                "fld qword ptr [{x}]",
                "fcos",
                "fstp qword ptr [{o}]",
                x = in(reg) &x,
                o = in(reg) &mut out,
                out("st(0)") _, out("st(1)") _, out("st(2)") _, out("st(3)") _,
                out("st(4)") _, out("st(5)") _, out("st(6)") _, out("st(7)") _,
                options(nostack)
            );
        }
        out
    }
}

/// `Math.sin(x)`.
#[inline]
pub fn sin(x: f64) -> f64 {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    if x.abs() < std::f64::consts::FRAC_PI_4 {
        // HotSpot's trigfunc compares |x| with the double pi/4; the boundary records of javamath2 pin the test
        return x87::fsin(x);
    }
    strict_trig::sin(x)
}

/// `Math.cos(x)`.
#[inline]
pub fn cos(x: f64) -> f64 {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    if x.abs() < std::f64::consts::FRAC_PI_4 {
        return x87::fcos(x);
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

/// `Math.pow(x, y)` for the sites that use it with a base of 2 (`NoteBlock` pitch, the ender dragon's wings): the
/// platform libm's `pow`, which is correctly rounded to within an ulp. Java's own `pow` is x87-based on Linux and
/// differs on ~10 % of `2^y` inputs by an ulp; every site casts the result to `float`, which hides it (checked in
/// `oracle_java_math` over the recorded `mpowg` inputs).
#[inline]
pub fn pow(x: f64, y: f64) -> f64 {
    x.powf(y)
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
    } else if LINUX_X87 {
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
    } else if LINUX_X87 {
        f64::from_bits(0xfff8_0000_0000_0000)
    } else {
        f64::from_bits(if a == f64::NEG_INFINITY { 0xfff8_0000_0000_0000 } else { 0x7ff8_0000_0000_0000 })
    }
}
