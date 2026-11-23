//! The distance model of proximity voice (PLAN section 4 and the user's answer 2, 2026-11-03). Pure functions of the distance between the
//! speaker's head and the listener, used by the client mixer (gain, low-pass, reverb send) and, in V2, by the server's relay (who may hear
//! whom: [`RangeParams::max_distance`]).
//!
//! - **Conversational range** (default 48 blocks, tunable to 64): the gain falls linearly from 1 at the speaker to [`RangeParams::edge_gain`]
//!   (0.2, -14 dB) at the range. Inside it the voice is clean (no filter, no reverb).
//! - **Shout tail** (past the range, out to `shout_range`, default 112, tunable 96 to 128): "someone can shout that they are there but you
//!   are certainly not having a conversation". The gain keeps falling from the edge gain to 0 on a curve that is steeper than the
//!   conversational one (`edge * (1 - t)^2`), the voice goes through a one-pole low-pass whose cutoff falls from 12 kHz to 900 Hz (log
//!   scale) and a light reverb send grows from 0 to [`RangeParams::reverb_max`] of the (attenuated) signal.
//! - **Whisper** ([`RangeParams::whisper`]): a short range (8 blocks) with no tail: linear down to 0 at the range.

/// Default conversational range (blocks) and the largest the server may set.
pub const DEFAULT_RANGE: f32 = 48.0;
pub const MIN_RANGE: f32 = 8.0;
pub const MAX_RANGE: f32 = 64.0;
/// Default end of the shout tail (blocks) and the bounds the server may set.
pub const DEFAULT_SHOUT_RANGE: f32 = 112.0;
pub const MIN_SHOUT_RANGE: f32 = 96.0;
pub const MAX_SHOUT_RANGE: f32 = 128.0;
/// The whisper range (blocks).
pub const WHISPER_RANGE: f32 = 8.0;

/// What the mixer does with a voice at some distance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spatial {
    /// Linear gain 0 to 1.
    pub gain: f32,
    /// The low-pass cutoff in Hz; `None` is no filter (inside the conversational range).
    pub cutoff_hz: Option<f32>,
    /// The share of the (attenuated) signal sent to the shared reverb, 0 to `reverb_max`.
    pub reverb_send: f32,
}

impl Spatial {
    pub const SILENT: Spatial = Spatial { gain: 0.0, cutoff_hz: None, reverb_send: 0.0 };
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RangeParams {
    /// The conversational range in blocks.
    pub range: f32,
    /// Where the shout tail ends in blocks; at or below `range` there is no tail.
    pub shout_range: f32,
    /// The gain at the edge of the conversational range (with a tail).
    pub edge_gain: f32,
    /// The exponent of the tail curve (2 = quadratic ease-out).
    pub tail_power: f32,
    /// The low-pass cutoff at the start and at the end of the tail (Hz).
    pub cutoff_near_hz: f32,
    pub cutoff_far_hz: f32,
    /// The reverb send at the end of the tail.
    pub reverb_max: f32,
}

impl Default for RangeParams {
    fn default() -> Self {
        RangeParams::new(DEFAULT_RANGE, DEFAULT_SHOUT_RANGE)
    }
}

impl RangeParams {
    /// A model with the server's ranges, clamped to the allowed bounds (a `shout_range` below the range is the range: no tail).
    pub fn new(range: f32, shout_range: f32) -> Self {
        let range = range.clamp(MIN_RANGE, MAX_RANGE);
        let shout_range = shout_range.clamp(MIN_SHOUT_RANGE, MAX_SHOUT_RANGE).max(range);
        RangeParams { range, shout_range, edge_gain: 0.2, tail_power: 2.0, cutoff_near_hz: 12_000.0, cutoff_far_hz: 900.0, reverb_max: 0.35 }
    }

    /// Like [`RangeParams::new`], but nobody is heard from beyond `cap` blocks (the tracking range of a small view distance: the client has no place for a
    /// speaker farther away). The shout tail may then end below [`MIN_SHOUT_RANGE`]; `cap` of infinity is `new`. The client builds the same model from the
    /// Hello with `cap` = the Hello's shout range.
    pub fn capped(range: f32, shout_range: f32, cap: f32) -> Self {
        let cap = cap.max(MIN_RANGE);
        let range = range.clamp(MIN_RANGE, MAX_RANGE).min(cap);
        let shout_range = shout_range.clamp(MIN_SHOUT_RANGE, MAX_SHOUT_RANGE).min(cap).max(range);
        RangeParams { range, shout_range, ..RangeParams::new(DEFAULT_RANGE, DEFAULT_SHOUT_RANGE) }
    }

    /// A whisper: linear falloff to 0 at `range`, no tail, no filter.
    pub fn whisper(range: f32) -> Self {
        let range = range.max(1.0);
        RangeParams { range, shout_range: range, ..RangeParams::new(DEFAULT_RANGE, DEFAULT_SHOUT_RANGE) }
    }

    fn has_tail(&self) -> bool {
        self.shout_range > self.range
    }

    /// The distance beyond which nobody hears the speaker (the relay drops the frame for a listener farther away).
    pub fn max_distance(&self) -> f32 {
        if self.has_tail() {
            self.shout_range
        } else {
            self.range
        }
    }

    /// Whether a listener at squared distance `dist_sq` hears the speaker at all (integer-free, for the relay's hot loop).
    pub fn audible_sq(&self, dist_sq: f32) -> bool {
        dist_sq < self.max_distance() * self.max_distance()
    }

    /// 0 at the range, 1 at the end of the tail.
    fn tail_t(&self, d: f32) -> f32 {
        ((d - self.range) / (self.shout_range - self.range)).clamp(0.0, 1.0)
    }

    /// The gain at distance `d` (blocks).
    pub fn gain(&self, d: f32) -> f32 {
        if d <= 0.0 {
            return 1.0;
        }
        if !self.has_tail() {
            return if d >= self.range { 0.0 } else { 1.0 - d / self.range };
        }
        if d <= self.range {
            1.0 - (1.0 - self.edge_gain) * (d / self.range)
        } else if d >= self.shout_range {
            0.0
        } else {
            self.edge_gain * (1.0 - self.tail_t(d)).powf(self.tail_power)
        }
    }

    /// The low-pass cutoff in Hz at distance `d`; `None` inside the conversational range.
    pub fn cutoff_hz(&self, d: f32) -> Option<f32> {
        if !self.has_tail() || d <= self.range {
            return None;
        }
        let t = self.tail_t(d);
        // (log scale: equal steps in octaves)
        Some(self.cutoff_near_hz * (self.cutoff_far_hz / self.cutoff_near_hz).powf(t))
    }

    /// The reverb send at distance `d`: 0 inside the range, a smoothstep up to `reverb_max` at the end of the tail.
    pub fn reverb_send(&self, d: f32) -> f32 {
        if !self.has_tail() || d <= self.range {
            return 0.0;
        }
        let t = self.tail_t(d);
        self.reverb_max * t * t * (3.0 - 2.0 * t)
    }

    /// All three at once; [`Spatial::SILENT`] past the end.
    pub fn spatial(&self, d: f32) -> Spatial {
        if d >= self.max_distance() {
            return Spatial::SILENT;
        }
        Spatial { gain: self.gain(d), cutoff_hz: self.cutoff_hz(d), reverb_send: self.reverb_send(d) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_are_48_and_112() {
        let p = RangeParams::default();
        assert_eq!((p.range, p.shout_range, p.max_distance()), (48.0, 112.0, 112.0));
    }

    #[test]
    fn the_conversational_part_is_linear_from_1_to_the_edge_gain_and_clean() {
        let p = RangeParams::default();
        assert_eq!(p.gain(0.0), 1.0);
        assert_eq!(p.gain(-3.0), 1.0);
        assert!((p.gain(24.0) - 0.6).abs() < 1.0e-6);
        assert!((p.gain(48.0) - 0.2).abs() < 1.0e-6);
        for d in [0.0, 10.0, 30.0, 48.0] {
            let s = p.spatial(d);
            assert_eq!((s.cutoff_hz, s.reverb_send), (None, 0.0), "clean at {d}");
        }
    }

    #[test]
    fn the_tail_is_continuous_at_the_range_monotonic_and_ends_at_zero() {
        let p = RangeParams::default();
        assert!((p.gain(48.0 + 1.0e-3) - p.gain(48.0)).abs() < 1.0e-3);
        let mut prev = f32::MAX;
        let mut d = 0.0;
        while d < 112.0 {
            let g = p.gain(d);
            assert!(g <= prev + 1.0e-6 && (0.0..=1.0).contains(&g), "d {d}: {g}");
            prev = g;
            d += 0.5;
        }
        assert_eq!(p.gain(112.0), 0.0);
        assert_eq!(p.gain(500.0), 0.0);
        assert!(p.gain(80.0) > 0.0 && p.gain(80.0) < p.gain(48.0));
    }

    #[test]
    fn the_tail_falls_faster_than_the_conversation_in_decibels_per_block() {
        let p = RangeParams::default();
        let db = |d: f32| 20.0 * p.gain(d).log10();
        let conversation = (db(0.0) - db(48.0)) / 48.0;
        // the last quarter of the tail: from 3/4 to 7/8 of its length
        let (a, b) = (48.0 + 0.75 * 64.0, 48.0 + 0.875 * 64.0);
        let tail = (db(a) - db(b)) / (b - a);
        assert!(tail > conversation * 2.0, "{tail} vs {conversation}");
    }

    #[test]
    fn the_cutoff_falls_in_octaves_and_the_reverb_grows_only_in_the_tail() {
        let p = RangeParams::default();
        assert_eq!(p.cutoff_hz(48.0), None);
        let near = p.cutoff_hz(48.5).unwrap();
        let mid = p.cutoff_hz(80.0).unwrap();
        let far = p.cutoff_hz(111.9).unwrap();
        assert!((near - 12_000.0).abs() < 300.0 && (far - 900.0).abs() < 20.0, "{near} {far}");
        // the middle of the tail is the geometric mean
        assert!((mid - (12_000.0f32 * 900.0).sqrt()).abs() < 50.0, "{mid}");
        assert_eq!(p.reverb_send(48.0), 0.0);
        let r = [p.reverb_send(60.0), p.reverb_send(80.0), p.reverb_send(100.0), p.reverb_send(111.99)];
        assert!(r[0] > 0.0 && r.windows(2).all(|w| w[1] > w[0]), "{r:?}");
        assert!(r[3] <= p.reverb_max && r[3] > 0.3);
    }

    #[test]
    fn past_the_end_nothing_is_heard_and_the_relay_test_matches() {
        let p = RangeParams::new(64.0, 128.0);
        assert_eq!(p.spatial(128.0), Spatial::SILENT);
        assert!(p.audible_sq(127.0 * 127.0) && !p.audible_sq(128.0 * 128.0));
        assert!(p.spatial(127.0).gain > 0.0);
    }

    #[test]
    fn a_cap_ends_the_shout_tail_early_and_an_infinite_cap_changes_nothing() {
        let free = RangeParams::capped(48.0, 112.0, f32::INFINITY);
        assert_eq!((free.range, free.shout_range), (48.0, 112.0));
        let p = RangeParams::capped(48.0, 112.0, 80.0);
        assert_eq!((p.range, p.shout_range), (48.0, 80.0));
        assert!(p.audible_sq(79.0 * 79.0) && !p.audible_sq(80.0 * 80.0), "nobody is heard from the cap on");
        let tiny = RangeParams::capped(48.0, 112.0, 0.0);
        assert_eq!((tiny.range, tiny.shout_range), (8.0, 8.0), "the smallest range is the floor");
        // the client builds the model from the Hello with the cap = its shout range: the same model
        let again = RangeParams::capped(48.0, 80.0, 80.0);
        assert_eq!((again.range, again.shout_range), (48.0, 80.0));
    }

    #[test]
    fn the_server_ranges_are_clamped() {
        let p = RangeParams::new(1000.0, 1000.0);
        assert_eq!((p.range, p.shout_range), (64.0, 128.0));
        let p = RangeParams::new(2.0, 10.0);
        assert_eq!((p.range, p.shout_range), (8.0, 96.0));
        // a range of 64 with the smallest tail still has one
        let p = RangeParams::new(64.0, 96.0);
        assert!(p.shout_range > p.range);
    }

    #[test]
    fn a_whisper_is_linear_to_zero_with_no_tail() {
        let w = RangeParams::whisper(WHISPER_RANGE);
        assert_eq!(w.max_distance(), 8.0);
        assert!((w.gain(4.0) - 0.5).abs() < 1.0e-6);
        assert_eq!(w.gain(8.0), 0.0);
        assert_eq!(w.spatial(7.9).cutoff_hz, None);
        assert_eq!(w.spatial(7.9).reverb_send, 0.0);
        assert_eq!(w.spatial(8.0), Spatial::SILENT);
    }
}
