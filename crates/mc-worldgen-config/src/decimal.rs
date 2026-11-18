//! Decimal values for the settings where a fraction means something (WG-DEC).
//!
//! * Biome weights: [`PickTable`]. Whole weights keep the original draw (`table[nextInt(len)]` over the table expanded by weight);
//!   unequal fractional weights pick by cumulative weight in fixed point (`WEIGHT_SCALE` units per 1.0, `nextInt(total)`).
//! * Counts per chunk (`2.5` = 2, plus one more with probability 0.5): [`split_count`]. A whole count draws nothing extra.
//! * "1 in N" chances: [`Chance::new`]. A whole N keeps `nextInt(N) == 0`; a fractional N draws `nextInt(FIXED) < FIXED / N`.
//!
//! The fixed-point resolution is `1 / FIXED` (about one in a million). `FIXED` is a power of two so the draw is a single `next(31)`.
//!
//! Serde: a whole value is written as an integer (`3`, not `3.0`) so configs written before decimals existed keep their canonical text
//! and therefore their hash; any integer or float is read.

/// Fixed-point denominator of fractional chances and counts (2^20).
pub const FIXED: i32 = 1 << 20;

/// Units per 1.0 of a biome weight when unequal fractional weights are picked by cumulative sum (resolution 0.0001).
pub const WEIGHT_SCALE: f64 = 10_000.0;

/// The smallest nonzero biome weight (one unit).
pub const MIN_WEIGHT: f64 = 1.0 / WEIGHT_SCALE;

/// True for a finite value with no fractional part (and small enough to be an exact integer).
pub fn is_whole(v: f64) -> bool {
    v.is_finite() && v.fract() == 0.0 && v.abs() < 9.0e15
}

/// A "1 in N" chance, ready to draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chance {
    /// A whole N: the original `nextInt(N) == 0`.
    OneIn(i32),
    /// A fractional N: `nextInt(FIXED) < threshold`.
    Fixed(i32),
}

impl Chance {
    pub fn new(one_in: f64) -> Chance {
        if is_whole(one_in) && one_in >= 1.0 && one_in <= i32::MAX as f64 {
            Chance::OneIn(one_in as i32)
        } else if one_in.is_nan() {
            Chance::OneIn(1)
        } else {
            // (below 1 = more than certain = always)
            let t = (FIXED as f64 / one_in).round().clamp(0.0, FIXED as f64);
            Chance::Fixed(t as i32)
        }
    }

    /// The probability of a hit.
    pub fn probability(self) -> f64 {
        match self {
            Chance::OneIn(n) => 1.0 / n.max(1) as f64,
            Chance::Fixed(t) => t as f64 / FIXED as f64,
        }
    }

    /// Draw once with `next_int(bound)` (a Random's `nextInt`).
    pub fn hit(self, mut next_int: impl FnMut(i32) -> i32) -> bool {
        match self {
            Chance::OneIn(n) => next_int(n) == 0,
            Chance::Fixed(t) => next_int(FIXED) < t,
        }
    }
}

/// A count per chunk: the integer part and the fixed-point chance (out of [`FIXED`]) of one more. `(n, 0)` for a whole count: no draw.
pub fn split_count(v: f64) -> (i32, i32) {
    if !v.is_finite() {
        return (0, 0);
    }
    let floor = v.floor();
    let n = floor as i32;
    let t = ((v - floor) * FIXED as f64).round() as i32;
    if t >= FIXED {
        (n.saturating_add(1), 0)
    } else {
        (n, t)
    }
}

/// The count drawn with `next_int(bound)`: `floor`, plus one with the fractional probability. No draw when the count is whole.
pub fn draw_count(v: f64, mut next_int: impl FnMut(i32) -> i32) -> i32 {
    let (n, t) = split_count(v);
    if t > 0 && next_int(FIXED) < t {
        n + 1
    } else {
        n
    }
}

/// The expected value of [`draw_count`] (for previews).
pub fn expected_count(v: f64) -> f64 {
    let (n, t) = split_count(v);
    n as f64 + t as f64 / FIXED as f64
}

/// A biome pick table (`BiomeInit`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickTable {
    /// `ids[nextInt(len)]`: the original draw (whole weights expand to repeated entries; equal fractional weights list each biome once).
    Uniform(Vec<i32>),
    /// Cumulative weight units: `nextInt(total)`, the first entry whose running sum exceeds the draw.
    Weighted { ids: Vec<i32>, cumulative: Vec<i32> },
}

impl PickTable {
    /// Build from `(biome id, weight)`.
    pub fn new(table: &[(i32, f64)]) -> PickTable {
        if table.iter().all(|&(_, w)| is_whole(w)) {
            return PickTable::Uniform(table.iter().flat_map(|&(b, w)| std::iter::repeat_n(b, w.max(0.0) as usize)).collect());
        }
        let units: Vec<(i32, i32)> = table.iter().map(|&(b, w)| (b, (w * WEIGHT_SCALE).round().clamp(0.0, 1.0e9) as i32)).filter(|&(_, u)| u > 0).collect();
        if units.windows(2).all(|p| p[0].1 == p[1].1) {
            return PickTable::Uniform(units.iter().map(|&(b, _)| b).collect());
        }
        let mut sum = 0i32;
        let cumulative = units
            .iter()
            .map(|&(_, u)| {
                sum = sum.saturating_add(u);
                sum
            })
            .collect();
        PickTable::Weighted { ids: units.iter().map(|&(b, _)| b).collect(), cumulative }
    }

    /// How many entries a pick chooses between (the `nextInt` bound).
    pub fn bound(&self) -> i32 {
        match self {
            PickTable::Uniform(v) => v.len() as i32,
            PickTable::Weighted { cumulative, .. } => cumulative.last().copied().unwrap_or(0),
        }
    }

    /// Pick one biome with `next_int(bound)` (one draw).
    pub fn pick(&self, mut next_int: impl FnMut(i32) -> i32) -> i32 {
        match self {
            PickTable::Uniform(v) => v[next_int(v.len() as i32) as usize],
            PickTable::Weighted { ids, cumulative } => {
                let r = next_int(self.bound());
                let i = cumulative.partition_point(|&c| c <= r);
                ids[i.min(ids.len() - 1)]
            }
        }
    }

    /// Each biome's share of the picks, in table order (id, 0..1); biomes listed twice add up.
    pub fn shares(&self) -> Vec<(i32, f64)> {
        let mut out: Vec<(i32, f64)> = Vec::new();
        let mut add = |b: i32, p: f64| match out.iter_mut().find(|e| e.0 == b) {
            Some(e) => e.1 += p,
            None => out.push((b, p)),
        };
        match self {
            PickTable::Uniform(v) => v.iter().for_each(|&b| add(b, 1.0 / v.len() as f64)),
            PickTable::Weighted { ids, cumulative } => {
                let total = *cumulative.last().unwrap_or(&1) as f64;
                let mut prev = 0;
                for (&b, &c) in ids.iter().zip(cumulative) {
                    add(b, (c - prev) as f64 / total);
                    prev = c;
                }
            }
        }
        out
    }
}

/// `#[serde(with = "decimal::num")]` on an `f64`: a whole value is written as an integer.
pub mod num {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &f64, s: S) -> Result<S::Ok, S::Error> {
        if super::is_whole(*v) {
            s.serialize_i64(*v as i64)
        } else {
            s.serialize_f64(*v)
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
        f64::deserialize(d)
    }
}

/// `#[serde(with = "decimal::opt_num")]` on an `Option<f64>` (with `default` and `skip_serializing_if`): [`num`] for a value.
pub mod opt_num {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &Option<f64>, s: S) -> Result<S::Ok, S::Error> {
        match v {
            Some(v) => super::num::serialize(v, s),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<f64>, D::Error> {
        Option::<f64>::deserialize(d)
    }
}

/// `#[serde(with = "decimal::pairs")]` on a `Vec<(i32, f64)>` (the biome table): the weights follow [`num`].
pub mod pairs {
    use serde::ser::SerializeSeq;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    struct Whole(f64);
    impl Serialize for Whole {
        fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
            super::num::serialize(&self.0, s)
        }
    }

    pub fn serialize<S: Serializer>(v: &[(i32, f64)], s: S) -> Result<S::Ok, S::Error> {
        let mut seq = s.serialize_seq(Some(v.len()))?;
        for &(id, w) in v {
            seq.serialize_element(&(id, Whole(w)))?;
        }
        seq.end()
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<(i32, f64)>, D::Error> {
        Vec::<(i32, f64)>::deserialize(d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_chance_is_the_original_draw() {
        assert_eq!(Chance::new(10.0), Chance::OneIn(10));
        assert_eq!(Chance::new(1.0), Chance::OneIn(1));
        assert!(matches!(Chance::new(2.5), Chance::Fixed(_)));
        assert!((Chance::new(2.5).probability() - 0.4).abs() < 1e-6);
        assert_eq!(Chance::new(0.5), Chance::Fixed(FIXED));
    }

    #[test]
    fn whole_count_draws_nothing() {
        let mut draws = 0;
        assert_eq!(draw_count(7.0, |_| { draws += 1; 0 }), 7);
        assert_eq!(draw_count(-999.0, |_| { draws += 1; 0 }), -999);
        assert_eq!(draws, 0);
        assert_eq!(draw_count(2.5, |_| 0), 3);
        assert_eq!(draw_count(2.5, |_| FIXED - 1), 2);
    }

    #[test]
    fn tables() {
        let whole = PickTable::new(&[(2, 1.0), (4, 1.0), (3, 1.0)]);
        assert_eq!(whole, PickTable::Uniform(vec![2, 4, 3]));
        let w = PickTable::new(&[(2, 3.0), (1, 1.0), (4, 0.0)]);
        assert_eq!(w, PickTable::Uniform(vec![2, 2, 2, 1]));
        let half = PickTable::new(&[(2, 0.5), (4, 0.5), (3, 0.0)]);
        assert_eq!(half, PickTable::Uniform(vec![2, 4]));
        let d = PickTable::new(&[(2, 0.5), (4, 1.0), (3, 1.0)]);
        assert_eq!(d.bound(), 25_000);
        assert_eq!(d.pick(|_| 0), 2);
        assert_eq!(d.pick(|_| 4_999), 2);
        assert_eq!(d.pick(|_| 5_000), 4);
        assert_eq!(d.pick(|_| 24_999), 3);
        let s = d.shares();
        assert!((s[0].1 - 0.2).abs() < 1e-9 && (s[1].1 - 0.4).abs() < 1e-9);
    }
}
