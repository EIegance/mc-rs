//! Ore balance by height and air exposure (WG-G1, `docs/extensions/worldgen/PLAN.md` section 13).
//!
//! * [`OreCurvePoint`]: one point of an ore's rate-versus-y curve (`OreSpec::curve`): the relative density of veins at that layer. The curve is
//!   piecewise linear, flat beyond its first and last point, and only has meaning inside the heights the ore's `dist` draws. Vein heights are drawn
//!   from it by inverse CDF ([`OreCurveTable::draw`]) with one `nextDouble` of the chunk's random.
//! * [`OreExposure`]: multipliers per ore block, by whether the block touches air. A vein is attempted `count * max(exposed, hidden)` times and each
//!   block of it is kept with probability `multiplier / max` ([`OreExposure::keep_probability`]), so the expected rates are exactly the multipliers.
//!
//! Both are optional: an ore without them is drawn and placed as it always was.

use serde::{Deserialize, Serialize};

use crate::types::{OreDist, OreSpec};

/// The most points an ore curve may have.
pub const MAX_ORE_CURVE_POINTS: usize = 16;
/// The largest exposure multiplier.
pub const MAX_EXPOSURE: f64 = 16.0;

/// One point of an ore's rate-versus-y curve.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct OreCurvePoint {
    /// The layer (world y).
    pub y: i32,
    /// The relative density of veins there (0 = none). Only the ratios between points matter.
    #[serde(with = "crate::decimal::num")]
    pub weight: f64,
}

/// Multipliers on the ore blocks of one ore, by exposure to air.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct OreExposure {
    /// Ore blocks with air on any of their 6 sides (caves, ravines, caverns, lake air, open ground): the rate is `count` times this. 1 = as before.
    #[serde(with = "crate::decimal::num")]
    pub exposed: f64,
    /// Ore blocks with no air next to them: the rate is `count` times this. 1 = as before.
    #[serde(with = "crate::decimal::num")]
    pub hidden: f64,
    /// Whether water and lava next to a block count as air (default: no, a flooded cave does not expose its walls).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub liquids_count: bool,
}

impl Default for OreExposure {
    fn default() -> Self {
        Self { exposed: 1.0, hidden: 1.0, liquids_count: false }
    }
}

impl OreExposure {
    /// The larger multiplier: the factor the vein attempts are multiplied by.
    pub fn max(&self) -> f64 {
        self.exposed.max(self.hidden)
    }

    /// The probability that a block of a vein is kept: `multiplier / max` for its exposure. 1 when both multipliers are equal (nothing is drawn).
    pub fn keep_probability(&self, exposed: bool) -> f64 {
        let max = self.max();
        if max <= 0.0 {
            return 0.0;
        }
        (if exposed { self.exposed } else { self.hidden } / max).clamp(0.0, 1.0)
    }

    /// Whether a draw is needed at all (some block kind is kept with a probability below 1).
    pub fn needs_draw(&self) -> bool {
        self.exposed != self.hidden
    }

    /// Whether `id` next to a block exposes it: air, and with `liquids_count` water and lava too.
    pub fn exposes(&self, id: i32) -> bool {
        id == 0 || (self.liquids_count && (8..=11).contains(&id))
    }
}

/// A uniform number in `[0, 1)` for one cell of one vein, from the vein's `salt` (one `nextLong` of the chunk's random): a function of the cell alone,
/// so a block that the vein's overlapping ellipsoids visit several times is decided once, and so are the nine chunks of the deep band that all draw the
/// same vein.
pub fn cell_unit(salt: u64, x: i32, y: i32, z: i32) -> f64 {
    let mut h = salt ^ (x as u32 as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (y as u32 as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f) ^ (z as u32 as u64).wrapping_mul(0x1656_67b1_9e37_79f9);
    h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    h ^= h >> 31;
    (h >> 11) as f64 / (1u64 << 53) as f64
}

/// The cumulative weights of a curve over the integer layers `lo ..= hi`, for the inverse-CDF draw.
#[derive(Clone, Debug, PartialEq)]
pub struct OreCurveTable {
    lo: i32,
    /// `cum[i]` = the summed weight of layers `lo ..= lo + i`.
    cum: Vec<f64>,
}

/// The weight of the curve at layer `y` (flat beyond the ends; the points are in increasing y).
pub fn curve_weight(points: &[OreCurvePoint], y: f64) -> f64 {
    let (Some(first), Some(last)) = (points.first(), points.last()) else { return 0.0 };
    if y <= first.y as f64 {
        return first.weight;
    }
    if y >= last.y as f64 {
        return last.weight;
    }
    for w in points.windows(2) {
        let (a, b) = (w[0], w[1]);
        if y >= a.y as f64 && y <= b.y as f64 {
            if b.y == a.y {
                return a.weight.max(b.weight);
            }
            let t = (y - a.y as f64) / (b.y - a.y) as f64;
            return a.weight + (b.weight - a.weight) * t;
        }
    }
    last.weight
}

impl OreCurveTable {
    /// The table of `points` over the layers `lo ..= hi` (at least one layer).
    pub fn new(points: &[OreCurvePoint], lo: i32, hi: i32) -> Self {
        let hi = hi.max(lo);
        let mut sum = 0.0;
        let cum = (lo..=hi)
            .map(|y| {
                sum += curve_weight(points, y as f64).max(0.0);
                sum
            })
            .collect();
        Self { lo, cum }
    }

    /// The summed weight (0 = the curve is zero everywhere in the range).
    pub fn total(&self) -> f64 {
        self.cum.last().copied().unwrap_or(0.0)
    }

    /// The layer for `u` in `[0, 1)`: layer `y` is drawn with probability `weight(y) / total`. A curve of total 0 gives the lowest layer.
    pub fn draw(&self, u: f64) -> i32 {
        let total = self.total();
        if total <= 0.0 {
            return self.lo;
        }
        let target = u * total;
        // the first layer whose cumulative weight exceeds the target
        let i = self.cum.partition_point(|&c| c <= target).min(self.cum.len() - 1);
        self.lo + i as i32
    }

    /// The share of the veins at layer `y` (0 outside the table).
    pub fn share(&self, y: i32) -> f64 {
        let total = self.total();
        let i = (y as i64) - (self.lo as i64);
        if total <= 0.0 || i < 0 || i as usize >= self.cum.len() {
            return 0.0;
        }
        let i = i as usize;
        (self.cum[i] - if i == 0 { 0.0 } else { self.cum[i - 1] }) / total
    }
}

impl OreSpec {
    /// The layers (world y) the ore's `dist` can draw, `lo ..= hi`: linear `min_y .. max_y - 1`, triangular `min_y - max_y .. min_y + max_y - 2`.
    pub fn height_span(&self) -> (i32, i32) {
        match self.dist {
            OreDist::Linear => (self.min_y, (self.max_y - 1).max(self.min_y)),
            OreDist::Triangular => (self.min_y - self.max_y, (self.min_y + self.max_y - 2).max(self.min_y - self.max_y)),
        }
    }

    /// The inverse-CDF table of the ore's curve over its height span (`None` = no curve: the `dist` draws the height as it always did).
    pub fn curve_table(&self) -> Option<OreCurveTable> {
        let points = self.curve.as_deref().filter(|p| !p.is_empty())?;
        let (lo, hi) = self.height_span();
        Some(OreCurveTable::new(points, lo, hi))
    }

    /// The vein attempts of one chunk: `count`, times the larger exposure multiplier when the ore has one.
    pub fn attempts(&self) -> f64 {
        match &self.exposure {
            Some(e) => self.count * e.max(),
            None => self.count,
        }
    }

    /// Whether the ore uses any G1 field (and so is placed by the extended path).
    pub fn is_extended(&self) -> bool {
        self.curve.as_ref().is_some_and(|c| !c.is_empty()) || self.exposure.is_some()
    }

    /// An ore with the six vanilla fields and no G1 fields.
    pub fn plain(block: i32, size: i32, count: f64, min_y: i32, max_y: i32, dist: OreDist) -> OreSpec {
        OreSpec { block, size, count, min_y, max_y, dist, curve: None, exposure: None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pts(v: &[(i32, f64)]) -> Vec<OreCurvePoint> {
        v.iter().map(|&(y, weight)| OreCurvePoint { y, weight }).collect()
    }

    #[test]
    fn the_curve_is_piecewise_linear_and_flat_beyond_the_ends() {
        let p = pts(&[(0, 0.0), (10, 10.0), (20, 0.0)]);
        assert_eq!(curve_weight(&p, -5.0), 0.0);
        assert_eq!(curve_weight(&p, 5.0), 5.0);
        assert_eq!(curve_weight(&p, 10.0), 10.0);
        assert_eq!(curve_weight(&p, 15.0), 5.0);
        assert_eq!(curve_weight(&p, 99.0), 0.0);
        assert_eq!(curve_weight(&[], 3.0), 0.0);
    }

    #[test]
    fn the_inverse_cdf_follows_the_weights() {
        let t = OreCurveTable::new(&pts(&[(0, 1.0), (3, 1.0)]), 0, 3);
        assert_eq!((t.draw(0.0), t.draw(0.26), t.draw(0.51), t.draw(0.99)), (0, 1, 2, 3));
        // a zero-weight layer is never drawn
        let t = OreCurveTable::new(&pts(&[(0, 1.0), (1, 0.0), (2, 1.0)]), 0, 2);
        assert_eq!(t.share(1), 0.0);
        for k in 0..1000 {
            assert_ne!(t.draw(k as f64 / 1000.0), 1);
        }
        assert_eq!(OreCurveTable::new(&pts(&[(0, 0.0)]), 5, 8).draw(0.5), 5);
    }

    #[test]
    fn the_cell_hash_is_uniform_and_depends_on_every_input() {
        let mut below = 0;
        for i in 0..20_000 {
            if cell_unit(7, i % 37, i / 37 % 11, i / 407) < 0.25 {
                below += 1;
            }
        }
        assert!((4600..5400).contains(&below), "{below} of 20000 below 0.25");
        let a = cell_unit(1, 2, 3, 4);
        assert_eq!(a, cell_unit(1, 2, 3, 4));
        assert!(a != cell_unit(2, 2, 3, 4) && a != cell_unit(1, 3, 3, 4) && a != cell_unit(1, 2, 4, 4) && a != cell_unit(1, 2, 3, 5));
    }

    #[test]
    fn exposure_keeps_multiplier_over_max() {
        let e = OreExposure { exposed: 1.5, hidden: 0.25, liquids_count: false };
        assert_eq!(e.max(), 1.5);
        assert_eq!(e.keep_probability(true), 1.0);
        assert!((e.keep_probability(false) - 1.0 / 6.0).abs() < 1e-12);
        assert!(e.exposes(0) && !e.exposes(9) && !e.exposes(1));
        assert!(OreExposure { liquids_count: true, ..e }.exposes(10));
        assert!(!OreExposure::default().needs_draw());
    }

    #[test]
    fn the_height_span_of_both_distributions() {
        let l = OreSpec::plain(56, 7, 1.0, 0, 16, OreDist::Linear);
        assert_eq!(l.height_span(), (0, 15));
        let t = OreSpec::plain(21, 6, 1.0, 16, 16, OreDist::Triangular);
        assert_eq!(t.height_span(), (0, 30));
    }
}
