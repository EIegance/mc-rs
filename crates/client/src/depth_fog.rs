//! The depth fog (EXT-DEPTHFOG; **not vanilla** below 100 %): vanilla darkens the fog colour, and with it the clear colour the void shows, as the
//! camera sinks towards the bottom of the world. `GameRenderer.setupClearColor` takes `y * dimension.getFogSize()` (1/32 in the overworld, 1 in a
//! flat world), and where that is under 1 it multiplies the colour by its square, so under y = 32 the horizon goes dark and at y = 0 it is black.
//!
//! `depth_fog=0..100` (default 100 = vanilla) scales that darkening: the term `y * fogSize` is pulled towards 1 (no darkening) by the share
//! left out, so 50 % darkens half as far down and 0 % not at all. At 100 the term is passed through untouched, so the colour is vanilla's bit
//! for bit. Blindness (which fades the same term to 0) and night vision, the sky darkness of the Nether and the rest of the fog colour are not
//! changed. Applies at once.
//!
//! The same option also scales the void fog's distance: `GameRenderer.setupFog` pulls the render-distance fog in close near the bottom of the
//! world (`var9 = 100 * var11^2`, at least 5 blocks, where `var11 = light / 16 + (y + 4) / 32` is under 1). `fog_far` takes the normal far
//! distance and vanilla's clamped one and moves between them by the same share: 100 % is the clamped value, 0 % the normal one, and the
//! start and end (both fractions of the far distance) follow it. Only the render-distance fog changes, not the sky's fog colour terms above.

/// The default `depth_fog` (vanilla).
pub const DEFAULT: u8 = 100;

/// The render-distance fog's far distance: `void` (vanilla's clamp, or the normal distance where no clamp applies) at 100 %, `normal` at 0 %,
/// and in between the share of the way from `normal` down to `void`. At 100 `void` is returned as it is, bit for bit.
pub fn fog_far(normal: f32, void: f32, percent: u8) -> f32 {
    if percent >= 100 || void >= normal {
        void
    } else {
        normal + (void - normal) * (f32::from(percent) / 100.0)
    }
}

/// The term `y * fogSize` after the option: itself at 100 % (and wherever it is already 1 or more), else pulled towards 1 by `100 - percent` %.
/// A term under 0 counts as 0, as vanilla's clamp does afterwards.
pub fn scale(term: f64, percent: u8) -> f64 {
    if percent >= 100 || term >= 1.0 {
        term
    } else {
        1.0 - (1.0 - term.max(0.0)) * f64::from(percent) / 100.0
    }
}

/// The fog colour darkened by the term (`GameRenderer.setupClearColor`, the block after Blindness): nothing for a term of 1 or more; else the
/// colour times the clamped term's square.
pub fn darken(rgb: [f32; 3], term: f64) -> [f32; 3] {
    if term >= 1.0 {
        return rgb;
    }
    let term = if term < 0.0 { 0.0 } else { term };
    let sq = term * term;
    [(f64::from(rgb[0]) * sq) as f32, (f64::from(rgb[1]) * sq) as f32, (f64::from(rgb[2]) * sq) as f32]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The original's block, verbatim in its arithmetic (`var14` is `double`, the colours `float`).
    fn vanilla(mut rgb: [f32; 3], mut var14: f64) -> [f32; 3] {
        if var14 < 1.0 {
            if var14 < 0.0 {
                var14 = 0.0;
            }
            var14 *= var14;
            rgb[0] = (rgb[0] as f64 * var14) as f32;
            rgb[1] = (rgb[1] as f64 * var14) as f32;
            rgb[2] = (rgb[2] as f64 * var14) as f32;
        }
        rgb
    }

    fn bits(c: [f32; 3]) -> [u32; 3] {
        c.map(f32::to_bits)
    }

    #[test]
    fn a_hundred_percent_is_vanillas_function_bit_for_bit() {
        let colours = [[0.7529412f32, 0.84705883, 1.0], [0.02, 0.02, 0.2], [0.6, 0.1, 0.0], [0.0, 0.0, 0.0], [0.05, 0.4, 0.33]];
        let mut y = -70.0f64;
        while y < 140.0 {
            for size in [0.03125f64, 1.0] {
                let term = y * size;
                assert_eq!(scale(term, 100).to_bits(), term.to_bits(), "y {y}");
                for c in colours {
                    assert_eq!(bits(darken(c, scale(term, 100))), bits(vanilla(c, term)), "y {y} size {size} colour {c:?}");
                }
            }
            y += 0.37;
        }
        // (the edges: exactly 1, just under it, zero, negative zero, tiny)
        for term in [1.0f64, 0.999_999_9, 0.0, -0.0, 1e-300, f64::MIN_POSITIVE] {
            assert_eq!(bits(darken(colours[0], scale(term, 100))), bits(vanilla(colours[0], term)), "{term}");
        }
    }

    #[test]
    fn zero_percent_never_darkens_and_the_middle_is_between() {
        let c = [0.7529412f32, 0.84705883, 1.0];
        for y in [-10.0f64, 0.0, 1.0, 8.0, 16.0, 31.9, 32.0, 64.0] {
            let term = y / 32.0;
            assert_eq!(bits(darken(c, scale(term, 0))), bits(c), "y {y}");
            let half = darken(c, scale(term, 50));
            let full = vanilla(c, term);
            for i in 0..3 {
                assert!(half[i] >= full[i] && half[i] <= c[i], "y {y} channel {i}: {} {} {}", full[i], half[i], c[i]);
            }
        }
        // at y = 0, 50 % leaves a term of 0.5, squared 0.25; vanilla leaves black
        assert_eq!(darken(c, scale(0.0, 50))[2], 0.25);
        assert_eq!(darken(c, scale(0.0, 100)), [0.0, 0.0, 0.0]);
    }

    #[test]
    fn the_void_fog_distance_is_normal_at_zero_interpolated_between_and_vanillas_at_100() {
        // a render distance of 128 blocks, pulled in by the void clamp to 40 (vanilla's `var9`)
        let (normal, void) = (128.0f32, 40.0f32);
        // 100 %: vanilla's clamped value, the same bits
        assert_eq!(fog_far(normal, void, 100).to_bits(), void.to_bits());
        // 0 %: the normal render-distance fog
        assert_eq!(fog_far(normal, void, 0).to_bits(), normal.to_bits());
        // 50 %: halfway, 84 blocks; the start (a quarter of the far distance) follows it
        assert_eq!(fog_far(normal, void, 50), 84.0);
        assert_eq!(fog_far(normal, void, 50) * 0.25, 21.0);
        // every percent in between lies between the two, and moves monotonically from normal to void
        let mut last = normal;
        for p in 0..=100u8 {
            let v = fog_far(normal, void, p);
            assert!(v >= void && v <= normal, "{p}: {v}");
            assert!(v <= last, "{p}: {v} after {last}");
            last = v;
        }
        assert_eq!(last, void);
        // no clamp (void == normal, the usual case high up): every percent is the normal distance
        for p in [0u8, 1, 50, 99, 100] {
            assert_eq!(fog_far(normal, normal, p).to_bits(), normal.to_bits(), "{p}");
        }
    }

    #[test]
    fn the_colour_gets_lighter_with_every_percent_taken_off() {
        let c = [1.0f32, 1.0, 1.0];
        let mut last = 0.0f32;
        for p in 0..=100u8 {
            // (from 100 down to 0: lighter and lighter)
            let v = darken(c, scale(0.25, 100 - p))[0];
            assert!(v >= last, "{p}: {v} after {last}");
            last = v;
        }
        assert_eq!(last, 1.0);
    }
}
