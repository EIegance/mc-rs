//! Bit-exact `java.util.Random` (JDK 8). Every game RNG (world gen, mob AI, drops) is one of these.

use std::cell::Cell;

use crate::strict_math;

const MULTIPLIER: i64 = 0x5_DEEC_E66D;
const ADDEND: i64 = 0xB;
const MASK: i64 = (1 << 48) - 1;

/// The state is in `Cell`s and every method takes `&self`, so one Random can be shared like the original's object
/// (e.g. the chunk generator's Random, reseeded by terrain generation in the middle of a population that is using
/// it - see `populate`). `&mut JavaRandom` still works everywhere (it coerces to `&`).
#[derive(Clone, Debug)]
pub struct JavaRandom {
    seed: Cell<i64>,
    next_next_gaussian: Cell<f64>,
    have_next_next_gaussian: Cell<bool>,
    /// `(bound, value)`: a probe's `Random` subclass whose `nextInt(bound)` returns `value` (after making the draw)
    /// for that bound; bound 0: none. Only the oracle's pinned rolls use it (an iron golem spawning, a siege).
    pin: Cell<(i32, i32)>,
}

impl JavaRandom {
    /// `new Random(seed)`.
    pub fn new(seed: i64) -> Self {
        Self { seed: Cell::new(scramble(seed)), next_next_gaussian: Cell::new(0.0), have_next_next_gaussian: Cell::new(false), pin: Cell::new((0, 0)) }
    }

    /// `setSeed(seed)`: also clears the cached Gaussian, like the JDK.
    pub fn set_seed(&self, seed: i64) {
        self.seed.set(scramble(seed));
        self.have_next_next_gaussian.set(false);
    }

    /// Pins `nextInt(bound)` to `value` (bound 0 unpins): the draw is made, its result replaced (see `oracle.PinRandom`).
    pub fn pin_next_int(&self, bound: i32, value: i32) {
        self.pin.set((bound, value));
    }

    /// Takes over another Random's whole state (the seed and the cached Gaussian), not its pin: the performance
    /// layer hands back a generator Random computed on a worker thread.
    pub fn copy_state_from(&self, other: &JavaRandom) {
        self.seed.set(other.seed.get());
        self.next_next_gaussian.set(other.next_next_gaussian.get());
        self.have_next_next_gaussian.set(other.have_next_next_gaussian.get());
    }

    /// The whole state (seed, cached Gaussian and its flag), to be put back with [`set_state`](Self::set_state).
    pub fn state(&self) -> (i64, f64, bool) {
        (self.seed.get(), self.next_next_gaussian.get(), self.have_next_next_gaussian.get())
    }

    /// Puts back a state taken with [`state`](Self::state) (not the pin).
    pub fn set_state(&self, s: (i64, f64, bool)) {
        self.seed.set(s.0);
        self.next_next_gaussian.set(s.1);
        self.have_next_next_gaussian.set(s.2);
    }

    /// The internal 48-bit state (`Random.seed`'s value), for comparing with the original's.
    pub fn internal_seed(&self) -> i64 {
        self.seed.get()
    }

    /// `next(bits)`: the LCG step. Result is `(int)(seed >>> (48 - bits))`.
    pub fn next(&self, bits: u32) -> i32 {
        let s = self.seed.get().wrapping_mul(MULTIPLIER).wrapping_add(ADDEND) & MASK;
        self.seed.set(s);
        ((s as u64) >> (48 - bits)) as i32
    }

    pub fn next_int(&self) -> i32 {
        self.next(32)
    }

    /// `nextInt(bound)`. Panics on `bound <= 0` where Java throws `IllegalArgumentException`.
    pub fn next_int_bounded(&self, bound: i32) -> i32 {
        let r = self.next_int_unpinned(bound);
        let (pb, pv) = self.pin.get();
        if pb == bound {
            pv
        } else {
            r
        }
    }

    fn next_int_unpinned(&self, bound: i32) -> i32 {
        assert!(bound > 0, "bound must be positive");
        let mut r = self.next(31);
        let m = bound - 1;
        if bound & m == 0 {
            // Power of two: take the high bits.
            return ((bound as i64 * r as i64) >> 31) as i32;
        }
        // Rejection loop; `u - r + m < 0` detects int overflow exactly as Java does.
        let mut u = r;
        loop {
            r = u % bound;
            if u.wrapping_sub(r).wrapping_add(m) >= 0 {
                return r;
            }
            u = self.next(31);
        }
    }

    pub fn next_long(&self) -> i64 {
        ((self.next(32) as i64) << 32).wrapping_add(self.next(32) as i64)
    }

    pub fn next_boolean(&self) -> bool {
        self.next(1) != 0
    }

    pub fn next_float(&self) -> f32 {
        self.next(24) as f32 / (1 << 24) as f32
    }

    pub fn next_double(&self) -> f64 {
        let hi = (self.next(26) as i64) << 27;
        let lo = self.next(27) as i64;
        (hi + lo) as f64 * f64::from_bits(0x3CA0_0000_0000_0000) // 0x1.0p-53
    }

    /// Polar method with `StrictMath.log`/`StrictMath.sqrt`, caching the second value like the JDK.
    pub fn next_gaussian(&self) -> f64 {
        if self.have_next_next_gaussian.get() {
            self.have_next_next_gaussian.set(false);
            return self.next_next_gaussian.get();
        }
        loop {
            let v1 = 2.0 * self.next_double() - 1.0;
            let v2 = 2.0 * self.next_double() - 1.0;
            let s = v1 * v1 + v2 * v2;
            if s < 1.0 && s != 0.0 {
                let multiplier = (-2.0 * strict_math::log(s) / s).sqrt();
                self.next_next_gaussian.set(v2 * multiplier);
                self.have_next_next_gaussian.set(true);
                return v1 * multiplier;
            }
        }
    }

    /// `nextBytes`: four bytes per `nextInt()`, low byte first.
    pub fn next_bytes(&self, bytes: &mut [u8]) {
        let mut i = 0;
        while i < bytes.len() {
            let mut rnd = self.next_int();
            let n = (bytes.len() - i).min(4);
            for _ in 0..n {
                bytes[i] = rnd as u8;
                i += 1;
                rnd >>= 8;
            }
        }
    }
}

fn scramble(seed: i64) -> i64 {
    (seed ^ MULTIPLIER) & MASK
}
