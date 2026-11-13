//! Deterministic floating-point math for the generators that are not vanilla (Studio presets, regions, volcanoes, formations, cavities,
//! stamps, the Deep, config-time curves).
//!
//! Rust's `f64::{sin, cos, atan2, hypot, powf, exp, ln, log2}` call the platform C runtime: glibc on a Linux server, `ucrtbase.dll` on
//! a Windows client. Neither is correctly rounded, and the two differ by one ulp on a fraction of inputs, which flips a block now and then.
//! The client's seed-based LOD must make exactly what the server makes, so the generators call these instead: pure Rust (the `libm`
//! crate, a port of musl's fdlibm-derived code, pinned in `Cargo.toml`) that uses only IEEE `+ - * /`, exact `sqrt` and correctly rounded
//! fused multiply-add, so every target gives the same bits. Vanilla worldgen does not use this module (it is oracle-tested against Java).
//!
//! `clippy.toml` bans the std methods in the worldgen crates (`disallowed-methods`); a call that must stay (a test comparing against the
//! platform, UI code) carries `#[allow(clippy::disallowed_methods)]`.

/// `sin(x)`, x in radians.
#[inline]
pub fn sin(x: f64) -> f64 {
    libm::sin(x)
}

/// `cos(x)`, x in radians.
#[inline]
pub fn cos(x: f64) -> f64 {
    libm::cos(x)
}

/// `atan2(y, x)`: the angle of the vector `(x, y)`.
#[inline]
pub fn atan2(y: f64, x: f64) -> f64 {
    libm::atan2(y, x)
}

/// `sqrt(x*x + y*y)` without undue overflow.
#[inline]
pub fn hypot(x: f64, y: f64) -> f64 {
    libm::hypot(x, y)
}

/// `x` to the power `y`.
#[inline]
pub fn powf(x: f64, y: f64) -> f64 {
    libm::pow(x, y)
}

/// `e^x`.
#[inline]
pub fn exp(x: f64) -> f64 {
    libm::exp(x)
}

/// Natural logarithm.
#[inline]
pub fn ln(x: f64) -> f64 {
    libm::log(x)
}

/// Base-2 logarithm (exact for powers of two).
#[inline]
pub fn log2(x: f64) -> f64 {
    libm::log2(x)
}

/// A hash of every function over a fixed pseudo-random set of inputs (1M calls): the same on every platform, pinned by a test and
/// printed by the cross-platform digest test. FNV-1a over the output bits.
pub fn canary_digest() -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |v: f64| {
        h ^= v.to_bits();
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    };
    let mut s: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        (s >> 11) as f64 / (1u64 << 53) as f64
    };
    for _ in 0..125_000 {
        let a = next() * 40.0 - 20.0;
        let b = next() * 40.0 - 20.0;
        let p = next() * 6.0;
        let q = next() * 100.0 + 1e-3;
        feed(sin(a * 7.5));
        feed(cos(a * 7.5));
        feed(atan2(a, b));
        feed(hypot(a, b));
        feed(powf(q, p * 0.5 - 1.0));
        feed(exp(a * 0.5));
        feed(ln(q));
        feed(log2(q));
    }
    h
}

/// The same hash made with the platform's std methods: differs between Linux and Windows when their libms differ. Only for the
/// cross-platform digest test (it prints both, so a run on each OS shows whether the libms disagree).
#[allow(clippy::disallowed_methods)]
pub fn platform_canary_digest() -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |v: f64| {
        h ^= v.to_bits();
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    };
    let mut s: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        (s >> 11) as f64 / (1u64 << 53) as f64
    };
    for _ in 0..125_000 {
        let a = next() * 40.0 - 20.0;
        let b = next() * 40.0 - 20.0;
        let p = next() * 6.0;
        let q = next() * 100.0 + 1e-3;
        feed((a * 7.5).sin());
        feed((a * 7.5).cos());
        feed(a.atan2(b));
        feed(a.hypot(b));
        feed(q.powf(p * 0.5 - 1.0));
        feed((a * 0.5).exp());
        feed(q.ln());
        feed(q.log2());
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_values() {
        assert_eq!(sin(0.0), 0.0);
        assert_eq!(cos(0.0), 1.0);
        assert_eq!(powf(2.0, 10.0), 1024.0);
        assert_eq!(powf(9.0, 0.5), 3.0);
        assert_eq!(log2(8.0), 3.0);
        assert_eq!(log2(1024.0), 10.0);
        assert_eq!(hypot(3.0, 4.0), 5.0);
        assert_eq!(exp(0.0), 1.0);
        assert_eq!(ln(1.0), 0.0);
        assert!((atan2(1.0, 1.0) - std::f64::consts::FRAC_PI_4).abs() < 1e-15);
        assert!((ln(std::f64::consts::E) - 1.0).abs() < 1e-15);
        assert!((sin(std::f64::consts::FRAC_PI_2) - 1.0).abs() < 1e-15);
    }

    #[test]
    fn close_to_the_fdlibm_ports() {
        // the StrictMath ports in this crate (also pure Rust) agree to an ulp or two
        for i in -2000..2000 {
            let x = f64::from(i) * 0.0173;
            assert!((sin(x) - crate::strict_trig::sin(x)).abs() <= 4e-16, "sin {x}");
            assert!((cos(x) - crate::strict_trig::cos(x)).abs() <= 4e-16, "cos {x}");
            assert!((atan2(x, 1.3) - crate::strict_trig::atan2(x, 1.3)).abs() <= 4e-16, "atan2 {x}");
            let q = x.abs() + 0.01;
            assert!((ln(q) - crate::strict_math::log(q)).abs() <= 4e-15, "ln {q}");
        }
    }

    /// The same bits on Linux and Windows, debug and release: if this fails on one platform the generators are no longer portable.
    #[test]
    fn canary_digest_is_pinned() {
        assert_eq!(canary_digest(), 9_840_661_232_782_537_017, "det_math output changed: the generators are no longer portable");
    }
}
