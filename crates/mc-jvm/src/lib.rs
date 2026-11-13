//! Bit-exact Java 8 runtime semantics needed by the Minecraft 1.6.4 port.
//!
//! Java ↔ Rust rules used throughout the port (see docs/FIDELITY.md):
//! - `int`/`long` arithmetic wraps: use `wrapping_*` (including `/` and `%`: `MIN / -1` is `MIN` in Java).
//! - `(int)`/`(long)` casts of float/double saturate and map NaN to 0: identical to Rust `as`.
//! - Mixed int/float comparisons promote the int (`x < i` with float `x` is `x < i as f32`).
//! - float/double `%` is truncated remainder (C `fmod`), but use [`java_frem`]/[`java_drem`] for exact NaN bits.
//! - `StrictMath` = fdlibm: use [`strict_math`], never the platform libm.
//! - `java.lang.Math.sin/cos/pow` and `%` NaN bits depend on the JVM's operating system: use [`java_math`] (D240).

pub mod det_math;
pub mod hash_map;
pub mod io;
pub mod jdouble;
pub mod java_math;
pub mod jstring;
pub mod random;
pub mod strict_math;
pub mod strict_trig;
pub mod soft_math;

pub use hash_map::{JavaHashMap, JavaKey};
pub use jstring::JString;
pub use random::JavaRandom;

/// Java `float %` (`frem`) of the platform the port runs on: [`java_math::frem`].
#[inline]
pub fn java_frem(a: f32, b: f32) -> f32 {
    java_math::frem(a, b)
}

/// Java `double %` (`drem`) of the platform the port runs on: [`java_math::drem`].
#[inline]
pub fn java_drem(a: f64, b: f64) -> f64 {
    java_math::drem(a, b)
}

/// `Math.min(double, double)`: NaN when either operand is NaN (Rust's `f64::min` drops the NaN), and `-0.0` below `0.0`.
#[inline]
pub fn jmin_d(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a == 0.0 && b == 0.0 {
        if a.is_sign_negative() {
            a
        } else {
            b
        }
    } else if a <= b {
        a
    } else {
        b
    }
}

/// `Math.max(double, double)`: NaN when either operand is NaN, and `0.0` above `-0.0`.
#[inline]
pub fn jmax_d(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a == 0.0 && b == 0.0 {
        if a.is_sign_negative() {
            b
        } else {
            a
        }
    } else if a >= b {
        a
    } else {
        b
    }
}

/// `Math.min(float, float)`: see [`jmin_d`].
#[inline]
pub fn jmin_f(a: f32, b: f32) -> f32 {
    jmin_d(f64::from(a), f64::from(b)) as f32
}

/// `Math.max(float, float)`: see [`jmax_d`].
#[inline]
pub fn jmax_f(a: f32, b: f32) -> f32 {
    jmax_d(f64::from(a), f64::from(b)) as f32
}

#[cfg(test)]
mod java_min_max_tests {
    use super::*;

    #[test]
    fn min_and_max_keep_nan_and_signed_zero_like_java() {
        assert!(jmin_d(f64::NAN, 1.0).is_nan() && jmin_d(1.0, f64::NAN).is_nan());
        assert!(jmax_d(f64::NAN, 1.0).is_nan() && jmax_d(1.0, f64::NAN).is_nan());
        assert!(jmin_f(f32::NAN, 1.0).is_nan() && jmax_f(2.0, f32::NAN).is_nan());
        assert!(jmin_d(-0.0, 0.0).is_sign_negative() && jmin_d(0.0, -0.0).is_sign_negative());
        assert!(jmax_d(-0.0, 0.0).is_sign_positive() && jmax_d(0.0, -0.0).is_sign_positive());
        assert_eq!((jmin_d(1.0, 2.0), jmax_d(1.0, 2.0), jmin_f(-3.0, 4.0), jmax_f(-3.0, 4.0)), (1.0, 2.0, -3.0, 4.0));
        assert_eq!(jmin_d(f64::INFINITY, 5.0), 5.0);
        assert_eq!(jmax_d(f64::NEG_INFINITY, 5.0), 5.0);
    }
}
