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
//!
//! **DEEP-FOG-EDGE (not vanilla; only a world whose rows reach below 0):** vanilla's clamp is `min(far, 100 * v^2)` for `v = light / 16 + (y - bottom + 4) / 32`
//! under 1. With the far distance over 100 blocks (every render distance from 7 chunks) that is a jump from `far` to 100 blocks at `v = 1`, a step
//! the Deep's floor (y about -100) shows as the fog switching on. [`void_far_eased`] continues the clamp over [`EASE_BLOCKS`] blocks of depth
//! above the line (a smoothstep from 100 up to `far`), and the game moves the result over [`EASE_SECS`] of real time ([`ease_step`]). The fog colour's
//! darkening (the square of `(y - bottom) / 32`) has no step and is untouched, and so are the void particles.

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

/// DEEP-FOG-EDGE and DEEP-HOLE-VIEW on (the default; only worlds with a Deep see either): `MC_DEEP_VIEW=0` (a test hook for the before / after
/// screenshots) gives the original look of those worlds back.
pub fn deep_view() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("MC_DEEP_VIEW").map_or(true, |v| v.trim() != "0"))
}

/// DEEP-HOLE-VIEW: whether the sky draws the Deep's void through an opening in the bedrock: a world with rows below 0, the test hook
/// [`deep_view`] and the live `deep_view` option (Options > Graphics > Details; off leaves the dark floor of the horizon plane). The fog edge
/// above is not part of this switch.
pub fn hole_view(min_y: i32, option: bool) -> bool {
    min_y < 0 && option && deep_view()
}

/// How many blocks of depth above the line the clamp is eased over.
pub const EASE_BLOCKS: f64 = 12.0;
/// How long the fog distance takes to move across its whole range (seconds).
pub const EASE_SECS: f32 = 1.5;

/// The render-distance fog's far distance in a Deep world at the void term `term` (`light / 16 + (y - bottom + 4) / 32`): vanilla's clamp below
/// 1, and above it a smoothstep from the clamp's 100 blocks at 1 up to `normal` at `1 + EASE_BLOCKS / 32`. Never more than `normal`.
pub fn void_far_eased(normal: f32, term: f64) -> f32 {
    if term < 1.0 {
        let t = term.max(0.0);
        let mut far = 100.0 * (t * t) as f32;
        if far < 5.0 {
            far = 5.0;
        }
        return normal.min(far);
    }
    let w = EASE_BLOCKS / 32.0;
    if term >= 1.0 + w {
        return normal;
    }
    let t = ((term - 1.0) / w) as f32;
    let s = t * t * (3.0 - 2.0 * t);
    normal.min(100.0 * (1.0 - s) + normal * s)
}

/// One step of the time ease: `cur` moves towards `want` (both shares of the normal distance) by at most `dt / EASE_SECS`.
pub fn ease_step(cur: f32, want: f32, dt: f32) -> f32 {
    let max = dt / EASE_SECS;
    cur + (want - cur).clamp(-max, max)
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

    /// DEEP-FOG-EDGE: no step anywhere on the way down (1 block of depth is 1/32 of the term), the clamp vanilla has below the line is kept,
    /// and a near distance under 100 blocks is never lengthened.
    #[test]
    fn the_hole_view_needs_a_deep_world_and_the_deep_view_option() {
        // (the option row is live: off draws the dark floor, on the void; a world without rows below 0 never has the view)
        assert_eq!(hole_view(-128, true), deep_view());
        assert!(!hole_view(-128, false));
        assert!(!hole_view(0, true) && !hole_view(0, false));
    }

    #[test]
    fn the_void_clamp_eases_in_over_a_few_blocks_without_a_step() {
        let normal = 192.0f32;
        let mut prev = void_far_eased(normal, 3.0);
        assert_eq!(prev, normal, "far above the line: untouched");
        let mut term = 3.0f64;
        let mut biggest = 0.0f32;
        while term > -0.2 {
            term -= 1.0 / 128.0;
            let now = void_far_eased(normal, term);
            assert!(now <= prev + 1e-3, "never grows on the way down: {term} {prev} {now}");
            biggest = biggest.max(prev - now);
            prev = now;
        }
        assert!(biggest < 6.0, "no jump over a quarter block of depth: {biggest}");
        assert_eq!(void_far_eased(normal, 1.0), 100.0, "the line itself is vanilla's 100 blocks");
        assert_eq!(void_far_eased(normal, 0.5), 25.0);
        assert_eq!(void_far_eased(normal, 0.0), 5.0);
        // the old clamp jumped by 92 blocks at the line; the ramp ends 12 blocks above it
        assert_eq!(void_far_eased(normal, 1.0 + EASE_BLOCKS / 32.0), normal);
        // a short render distance (under 100 blocks) never changes
        for t in [0.9, 1.0, 1.1, 1.2, 2.0] {
            assert_eq!(void_far_eased(80.0, t), if t < 0.9 { 80.0f32.min(100.0 * (t * t) as f32) } else { 80.0 });
        }
        // below the line it is vanilla's `min(far, max(5, 100 v^2))` bit for bit
        for i in 0..100 {
            let t = i as f64 / 100.0;
            let mut want = 100.0 * (t * t) as f32;
            if want < 5.0 {
                want = 5.0;
            }
            assert_eq!(void_far_eased(normal, t).to_bits(), normal.min(want).to_bits(), "{t}");
        }
    }

    /// The time ease takes `EASE_SECS` for the whole range, either way, and never overshoots.
    #[test]
    fn the_time_ease_takes_a_second_and_a_half_for_the_whole_range() {
        let (mut r, mut frames) = (1.0f32, 0);
        while r > 0.52 {
            r = ease_step(r, 0.52, 1.0 / 60.0);
            frames += 1;
        }
        assert!((frames as f32 / 60.0 - 0.48 * EASE_SECS).abs() < 0.05, "{frames} frames");
        assert_eq!(ease_step(0.6, 0.55, 1.0), 0.55, "no overshoot");
        assert_eq!(ease_step(0.5, 1.0, 0.0), 0.5, "no time, no move");
        assert!(ease_step(0.5, 1.0, 0.1) > 0.5 && ease_step(1.0, 0.5, 0.1) < 1.0);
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
