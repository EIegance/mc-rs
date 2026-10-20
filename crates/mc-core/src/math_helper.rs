//! `net.minecraft.util.math.MathHelper`, bug-for-bug.
//!
//! Java semantics kept on purpose: `floor(-inf)` wraps to `i32::MAX` (`MIN - 1`), `abs(i32::MIN)` is `MIN`,
//! comparisons promote the int to float (`x < i as f32`), and `sin`/`cos` read a 65536-entry table.

use mc_jvm::JavaRandom;
use std::sync::OnceLock;

const TABLE_SIZE: usize = 65536;

fn sine_table() -> &'static [f32; TABLE_SIZE] {
    static TABLE: OnceLock<Box<[f32; TABLE_SIZE]>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = Box::new([0.0f32; TABLE_SIZE]);
        for (i, v) in t.iter_mut().enumerate() {
            // (float)Math.sin(i * Math.PI * 2.0 / 65536.0), evaluated in the same order as Java.
            *v = mc_jvm::java_math::sin((i as i32) as f64 * std::f64::consts::PI * 2.0 / 65536.0) as f32;
        }
        t
    })
}

/// The raw table, for differential tests.
pub fn sine_table_entry(index: usize) -> f32 {
    sine_table()[index]
}

pub fn sin(x: f32) -> f32 {
    sine_table()[((x * 10430.378f32) as i32 & 65535) as usize]
}

pub fn cos(x: f32) -> f32 {
    sine_table()[((x * 10430.378f32 + 16384.0f32) as i32 & 65535) as usize]
}

pub fn sqrt_f(x: f32) -> f32 {
    mc_jvm::java_math::sqrt(x as f64) as f32
}

pub fn sqrt_d(x: f64) -> f32 {
    mc_jvm::java_math::sqrt(x) as f32
}

pub fn floor_f(x: f32) -> i32 {
    let i = x as i32;
    if x < i as f32 { i.wrapping_sub(1) } else { i }
}

pub fn fast_floor(x: f64) -> i32 {
    ((x + 1024.0) as i32).wrapping_sub(1024)
}

pub fn floor_d(x: f64) -> i32 {
    let i = x as i32;
    if x < i as f64 { i.wrapping_sub(1) } else { i }
}

pub fn lfloor(x: f64) -> i64 {
    let i = x as i64;
    if x < i as f64 { i.wrapping_sub(1) } else { i }
}

pub fn abs_f(x: f32) -> f32 {
    if x >= 0.0 { x } else { -x }
}

pub fn abs_i(x: i32) -> i32 {
    if x >= 0 { x } else { x.wrapping_neg() }
}

pub fn ceil_f(x: f32) -> i32 {
    let i = x as i32;
    if x > i as f32 { i.wrapping_add(1) } else { i }
}

pub fn ceil_d(x: f64) -> i32 {
    let i = x as i32;
    if x > i as f64 { i.wrapping_add(1) } else { i }
}

pub fn clamp_i(x: i32, min: i32, max: i32) -> i32 {
    if x < min {
        min
    } else if x > max {
        max
    } else {
        x
    }
}

pub fn clamp_f(x: f32, min: f32, max: f32) -> f32 {
    if x < min {
        min
    } else if x > max {
        max
    } else {
        x
    }
}

pub fn abs_max(mut a: f64, mut b: f64) -> f64 {
    if a < 0.0 {
        a = -a;
    }
    if b < 0.0 {
        b = -b;
    }
    if a > b { a } else { b }
}

pub fn floor_div(a: i32, b: i32) -> i32 {
    if a < 0 {
        a.wrapping_neg().wrapping_sub(1).wrapping_div(b).wrapping_neg().wrapping_sub(1)
    } else {
        a.wrapping_div(b)
    }
}

pub fn next_int(random: &JavaRandom, min: i32, max: i32) -> i32 {
    if min >= max {
        min
    } else {
        random.next_int_bounded(max.wrapping_sub(min).wrapping_add(1)).wrapping_add(min)
    }
}

pub fn next_double(random: &JavaRandom, min: f64, max: f64) -> f64 {
    if min >= max { min } else { random.next_double() * (max - min) + min }
}

pub fn wrap_degrees_f(degrees: f32) -> f32 {
    let mut d = mc_jvm::java_frem(degrees, 360.0);
    if d >= 180.0 {
        d -= 360.0;
    }
    if d < -180.0 {
        d += 360.0;
    }
    d
}

pub fn wrap_degrees_d(degrees: f64) -> f64 {
    let mut d = mc_jvm::java_drem(degrees, 360.0);
    if d >= 180.0 {
        d -= 360.0;
    }
    if d < -180.0 {
        d += 360.0;
    }
    d
}

#[cfg(test)]
mod tests {
    /// FNV-1a 64 of the table's f32 bits (little-endian), taken from the oracle's table (sine.golden). The table
    /// is built with the platform's `f64::sin`; this pins it on every platform even without golden files.
    const ORACLE_SINE_TABLE_FNV1A: u64 = 0x115b_15b6_ad9d_2006;

    #[test]
    fn sine_table_is_pinned() {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for i in 0..super::TABLE_SIZE {
            for b in super::sine_table_entry(i).to_bits().to_le_bytes() {
                h ^= b as u64;
                h = h.wrapping_mul(0x100_0000_01b3);
            }
        }
        assert_eq!(
            h, ORACLE_SINE_TABLE_FNV1A,
            "this platform's f64::sin builds a different MathHelper sine table than the original game"
        );
    }
}
