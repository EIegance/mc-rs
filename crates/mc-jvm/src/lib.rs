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
