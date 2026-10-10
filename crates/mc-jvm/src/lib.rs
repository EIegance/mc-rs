//! Bit-exact Java 8 runtime semantics needed by the Minecraft 1.6.4 port.
//!
//! Java ↔ Rust rules used throughout the port (see docs/FIDELITY.md):
//! - `int`/`long` arithmetic wraps: use `wrapping_*` (including `/` and `%`: `MIN / -1` is `MIN` in Java).
//! - `(int)`/`(long)` casts of float/double saturate and map NaN to 0: identical to Rust `as`.
//! - Mixed int/float comparisons promote the int (`x < i` with float `x` is `x < i as f32`).
//! - float/double `%` is truncated remainder (C `fmod`), but use [`java_frem`]/[`java_drem`] for exact NaN bits.
//! - `StrictMath` = fdlibm: use [`strict_math`], never the platform libm.

pub mod hash_map;
pub mod io;
pub mod jstring;
pub mod random;
pub mod strict_math;
pub mod strict_trig;

pub use hash_map::{JavaHashMap, JavaKey};
pub use jstring::JString;
pub use random::JavaRandom;

/// Java `float %` (`frem`). Same value as Rust `%` (truncated remainder), but NaN bit patterns differ: for an
/// invalid operation (`inf % x`, `x % 0`) the JVM returns the default NaN carrying the *dividend's* sign
/// (`+inf % 360` -> `0x7fc00000`, `-inf % 360` -> `0xffc00000`); a NaN operand is returned quieted.
/// Verified against oracle/golden/math.golden.
#[inline]
pub fn java_frem(a: f32, b: f32) -> f32 {
    let r = a % b;
    if !r.is_nan() {
        r
    } else if a.is_nan() {
        f32::from_bits(a.to_bits() | 0x0040_0000) // NaN operands come back quieted, payload kept
    } else if b.is_nan() {
        f32::from_bits(b.to_bits() | 0x0040_0000)
    } else {
        f32::from_bits(0x7fc0_0000 | (a.to_bits() & 0x8000_0000))
    }
}

/// Java `double %` (`drem`); see [`java_frem`]. Default NaN is `0x7ff8000000000000` plus the dividend's sign.
#[inline]
pub fn java_drem(a: f64, b: f64) -> f64 {
    let r = a % b;
    if !r.is_nan() {
        r
    } else if a.is_nan() {
        f64::from_bits(a.to_bits() | 0x0008_0000_0000_0000)
    } else if b.is_nan() {
        f64::from_bits(b.to_bits() | 0x0008_0000_0000_0000)
    } else {
        f64::from_bits(0x7ff8_0000_0000_0000 | (a.to_bits() & 0x8000_0000_0000_0000))
    }
}
