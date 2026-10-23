//! The only floating-point helpers `ench_ext` uses beyond IEEE `+ - * /`: no platform libm (`powf`, `exp`, `ln`), so a
//! client and a server on different systems compute bit-identical numbers (design 1.1).

/// `ln 2` as the double `Math.log(2.0)` / `math.log(2.0)` return (the correctly rounded value).
pub const LN_2: f64 = std::f64::consts::LN_2;

/// `1 / ln 2`, computed as `ench_sim.py` does (`LOG2E = 1.0 / math.log(2.0)`).
pub const LOG2_E: f64 = 1.0 / LN_2;

/// `x^n` by repeated multiplication from `1.0` (n multiplications, left to right: the order is part of the result).
pub fn ipow(x: f64, n: i32) -> f64 {
    let mut r = 1.0;
    for _ in 0..n {
        r *= x;
    }
    r
}

/// `2^y`, correctly rounded (`mc_jvm::soft_math::exp2`: pure IEEE arithmetic, identical on every platform).
pub fn exp2(y: f64) -> f64 {
    mc_jvm::soft_math::exp2(y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ipow_is_repeated_multiplication() {
        assert_eq!(ipow(3.0, 0), 1.0);
        assert_eq!(ipow(3.0, 4), 81.0);
        let x = 2.0 / 3.0;
        assert_eq!(ipow(x, 2).to_bits(), (x * x).to_bits());
        assert_eq!(ipow(x, 3).to_bits(), ((1.0 * x * x) * x).to_bits());
    }

    #[test]
    fn exp2_of_integers_is_exact() {
        for n in -20..=20 {
            assert_eq!(exp2(f64::from(n)), 2f64.powi(n));
        }
    }

    #[test]
    fn constants_are_the_python_doubles() {
        // math.log(2.0) = 0x1.62e42fefa39efp-1, 1.0 / math.log(2.0) = 0x1.71547652b82fep+0
        assert_eq!(LN_2.to_bits(), 0x3FE6_2E42_FEFA_39EF);
        assert_eq!(LOG2_E.to_bits(), 0x3FF7_1547_652B_82FE);
    }
}
