//! SMOOTH-SKIES (not vanilla, Vulkan renderer only, always on since user 2026-11-19; no setting): the far edge of the world and the sky above it at
//! high render distances, with or without the distant terrain.
//!
//! Two things make the horizon "unsmooth" at a high render distance in vanilla:
//! 1. The sky planes (the light disc 16 blocks above the eye, the dark one below the horizon) are built once, 384 blocks wide, but the sky's fog
//!    ends at 80 % of the render distance (`setupFog(-1)`). From about 29 chunks on the disc's edge lies inside the fog, where the sky colour still
//!    shows: a hard ring of sky colour against the fog colour just above the horizon (at 40 chunks a quarter of the disc colour is still unfogged
//!    at its edge, at 64 chunks half). [`sky_scale`] widens both planes so their edge is at least where the sky's fog is complete.
//! 2. The render-distance fog is linear to its end, so the last loaded chunks show a kink where the ramp stops: [`fog_points`] keeps the linear
//!    ramp (vanilla's look) for the first part and eases it into full fog over its last part, a smooth end instead of a corner (the curve fog mode
//!    of `render_vk::fog_curve` draws it, the terrain, the distant terrain, the particles and the emulator alike).
//!
//! `MC_SMOOTH_SKIES=0` (a debug switch for A/B pictures, not a player setting) turns it off: then nothing here is called and the sky and the fog
//! are vanilla's.

/// The share of the linear ramp (from the fog's start to its end) kept as it is; the ease starts there.
pub const EASE_FROM: f32 = 0.65;
/// The share of the ramp where the fog is complete: a little before the fog's end, so the loaded chunks' edge (up to a chunk short of it) is
/// fully fogged.
pub const EASE_TO: f32 = 0.95;
/// The half width vanilla builds the sky planes with (`WorldRenderer`: 64-wide cells, 6 of them to each side of the eye).
pub const SKY_PLANE_HALF: f32 = 384.0;
/// The planes' edge lies this far past the sky fog's end (the fog is complete there with a little to spare).
const SKY_EDGE_MARGIN: f32 = 1.05;

/// Whether the path is on: always, in the Vulkan renderer. `MC_SMOOTH_SKIES=0` turns it off for an A/B picture (read once; undocumented).
pub fn enabled() -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    !*OFF.get_or_init(|| std::env::var("MC_SMOOTH_SKIES").is_ok_and(|v| v.trim() == "0"))
}

/// The scale of the sky planes (their width over vanilla's 384 blocks) for a sky fog that ends at `sky_fog_end` blocks: 1 while vanilla's planes
/// already reach it (up to about 28 chunks of render distance), else just enough that their edge is inside the full fog.
pub fn sky_scale(sky_fog_end: f32) -> f32 {
    if sky_fog_end.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) || !sky_fog_end.is_finite() {
        return 1.0;
    }
    (sky_fog_end * SKY_EDGE_MARGIN / SKY_PLANE_HALF).max(1.0)
}

/// The fog amount (0 none .. 1 full) at `x` (a share of the fog's end) of the eased fog that starts at `start` (a share of the end; vanilla's is 0.25,
/// the distant terrain's 0.75 once eased in): the linear ramp up to [`EASE_FROM`] of the way, then a Hermite ease (the slope of the ramp at its
/// start, 0 at its end) to full fog at [`EASE_TO`] of the way, then full.
pub fn amount(start: f32, x: f32) -> f32 {
    let w = 1.0 - start;
    if !(0.0..1.0).contains(&start) {
        return x.clamp(0.0, 1.0);
    }
    let u = (x - start) / w;
    if u <= 0.0 {
        return 0.0;
    }
    if u <= EASE_FROM {
        return u;
    }
    if u >= EASE_TO {
        return 1.0;
    }
    let h = EASE_TO - EASE_FROM;
    let s = (u - EASE_FROM) / h;
    let (s2, s3) = (s * s, s * s * s);
    // p0 = EASE_FROM with slope 1, p1 = 1 with slope 0
    (2.0 * s3 - 3.0 * s2 + 1.0) * EASE_FROM + (s3 - 2.0 * s2 + s) * h + (-2.0 * s3 + 3.0 * s2)
}

/// The points of the eased fog as a `render_vk::fog_curve` curve (x, y: at most 16, x strictly increasing): the start, the ease's samples, the end.
pub fn fog_points(start: f32) -> Vec<(f32, f32)> {
    let start = if (0.0..0.99).contains(&start) { start } else { 0.25 };
    let w = 1.0 - start;
    let mut pts = vec![(start, 0.0)];
    // the ramp's end and 5 samples of the ease (the last is where the fog is complete), then the fog's end
    const STEPS: usize = 5;
    pts.push((start + w * EASE_FROM, EASE_FROM));
    for i in 1..=STEPS {
        let u = EASE_FROM + (EASE_TO - EASE_FROM) * i as f32 / STEPS as f32;
        let x = start + w * u;
        pts.push((x, amount(start, x)));
    }
    pts.push((1.0, 1.0));
    pts
}

/// Whether the curve the renderer holds is ours (set by [`apply`]) and not the user's (`fog_mode=curve`).
static OVERRIDE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Gives the renderer the eased fog that starts at `start` (a share of the fog's end).
pub fn apply(start: f32) {
    OVERRIDE.store(true, std::sync::atomic::Ordering::Relaxed);
    crate::vk_backend::apply_fog_curve(&fog_points(start));
}

/// The user's own curve mode takes the renderer's curve back, if [`apply`] changed it.
pub fn restore_user_curve() {
    if OVERRIDE.swap(false, std::sync::atomic::Ordering::Relaxed) {
        crate::vk_backend::apply_fog_curve(crate::gfx_options::fog_curve().points());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ramp_is_vanillas_until_the_ease() {
        for start in [0.25f32, 0.5, 0.75] {
            for u in [0.0f32, 0.1, 0.3, 0.5, 0.65] {
                let x = start + (1.0 - start) * u;
                assert!((amount(start, x) - u).abs() < 1e-5, "start {start} u {u}");
            }
            // before the start there is no fog
            assert_eq!(amount(start, start * 0.5), 0.0);
        }
    }

    #[test]
    fn the_fog_is_complete_before_the_end_and_never_goes_back() {
        for start in [0.25f32, 0.5, 0.75] {
            let mut prev = 0.0;
            for i in 0..=1000 {
                let x = i as f32 / 1000.0;
                let a = amount(start, x);
                assert!((0.0..=1.0).contains(&a));
                assert!(a + 1e-6 >= prev, "a dip at {x} for start {start}: {a} < {prev}");
                prev = a;
            }
            assert_eq!(amount(start, start + (1.0 - start) * EASE_TO), 1.0);
            assert_eq!(amount(start, 1.0), 1.0);
            // never thinner than vanilla's near the end, never thicker than 1: the ease only adds fog
            let x = start + (1.0 - start) * 0.9;
            assert!(amount(start, x) >= 0.9 - 1e-6);
        }
    }

    #[test]
    fn the_ease_has_no_corner_at_either_end() {
        let start = 0.25f32;
        let slope = |x: f32| (amount(start, x + 1e-3) - amount(start, x - 1e-3)) / 2e-3;
        let w = 1.0 - start;
        // at the ease's start the slope is the ramp's (1 / w), at its end it is 0
        let at = start + w * EASE_FROM;
        assert!((slope(at) - 1.0 / w).abs() < 0.05 / w, "slope {}", slope(at));
        let end = start + w * EASE_TO;
        // (the slope falls to 0 towards the end: a fifth of the ramp's at 1 % of the ramp before it)
        assert!(slope(end - 0.01 * w) < 0.3 / w, "slope {}", slope(end - 0.01 * w));
        assert!(slope(end - 0.01 * w) < slope(at - 0.05 * w));
    }

    #[test]
    fn the_points_are_a_valid_curve_that_follows_the_function() {
        for start in [0.25f32, 0.4, 0.75, 0.9] {
            let pts = fog_points(start);
            assert!(pts.len() >= 2 && pts.len() <= 16, "{} points", pts.len());
            assert!(pts.windows(2).all(|p| p[1].0 > p[0].0), "x must increase: {pts:?}");
            assert!(pts.iter().all(|&(x, y)| (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y)));
            // the piecewise-linear curve stays within a hair of the smooth function
            let line = |x: f32| {
                let mut y = pts[0].1;
                for p in pts.windows(2) {
                    if x >= p[0].0 {
                        y = p[0].1 + (p[1].1 - p[0].1) * ((x - p[0].0) / (p[1].0 - p[0].0)).clamp(0.0, 1.0);
                    }
                }
                y
            };
            for i in 0..=100 {
                let x = i as f32 / 100.0;
                assert!((line(x) - amount(start, x)).abs() < 0.01, "start {start} x {x}: {} vs {}", line(x), amount(start, x));
            }
        }
        // a start that is not a share of the end falls back to vanilla's
        assert_eq!(fog_points(1.5)[0], (0.25, 0.0));
        assert_eq!(fog_points(f32::NAN)[0], (0.25, 0.0));
    }

    #[cfg(feature = "vulkan")]
    #[test]
    fn the_renderer_takes_the_points() {
        assert!(render_vk::fog_curve::Curve::new(&fog_points(0.25)).is_some());
        assert!(render_vk::fog_curve::Curve::new(&fog_points(0.75)).is_some());
    }

    #[test]
    fn the_sky_planes_grow_only_when_vanillas_fall_inside_the_fog() {
        // render distance 12 and 24 chunks: sky fog 154 / 307 blocks: vanilla's 384 reach it
        assert_eq!(sky_scale(0.8 * 192.0), 1.0);
        assert_eq!(sky_scale(0.8 * 384.0), 1.0);
        // 32, 64, 80 chunks
        let k32 = sky_scale(0.8 * 512.0);
        let k64 = sky_scale(0.8 * 1024.0);
        let k80 = sky_scale(0.8 * 1280.0);
        assert!(k32 > 1.0 && k64 > k32 && k80 > k64);
        // the edge is at the fog's end or past it
        for (k, end) in [(k32, 0.8 * 512.0), (k64, 0.8 * 1024.0), (k80, 0.8 * 1280.0)] {
            assert!(SKY_PLANE_HALF * k >= end);
        }
        // nonsense is vanilla's
        assert_eq!(sky_scale(0.0), 1.0);
        assert_eq!(sky_scale(f32::NAN), 1.0);
        assert_eq!(sky_scale(f32::INFINITY), 1.0);
        assert_eq!(sky_scale(-5.0), 1.0);
    }

    #[test]
    fn it_is_always_on_and_has_no_setting() {
        // user 2026-11-19: Smooth Skies is on by default and not a setting; the debug switch is the only way off
        assert!(mc_settings::setting("smooth_skies").is_none());
        if std::env::var("MC_SMOOTH_SKIES").map_or(true, |v| v.trim() != "0") {
            assert!(enabled());
        }
    }
}
