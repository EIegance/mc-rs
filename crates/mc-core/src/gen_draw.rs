//! Decimal counts and chances of the world generator (WG-DEC): the draws behind `mc_worldgen_config::decimal`.
//!
//! A whole count draws nothing extra and a whole "1 in N" is `nextInt(N) == 0`, so every config that holds only whole numbers keeps the
//! exact vanilla `Random` draw sequence. A fractional count `n + f` draws `nextInt(FIXED)` once (only then) and is `n + 1` with
//! probability `f`; a fractional N is `nextInt(FIXED) < FIXED / N`. `FIXED` is 2^20.

use mc_jvm::JavaRandom;
use mc_worldgen_config::decimal::{draw_count, Chance};

/// A count per chunk drawn from the generator's Random: the integer part, plus one with the fractional probability.
pub fn count(rnd: &JavaRandom, v: f64) -> i32 {
    draw_count(v, |b| rnd.next_int_bounded(b))
}

/// A "1 in N" chance drawn from the generator's Random.
pub fn one_in(rnd: &JavaRandom, n: f64) -> bool {
    Chance::new(n).hit(|b| rnd.next_int_bounded(b))
}
