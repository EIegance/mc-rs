//! ATM-7 (not vanilla; Vulkan only; `light_shafts=on|off`, default **off**, applies live): screen-space light shafts of the sun and the moon. This module
//! decides which light there is and how strong it is (its direction from the sky's angle, its colour from its height, the weather, the biome atmosphere's
//! haze colour); the renderer (`render_vk::post::shafts`) projects it into the picture, fades it at the edges and draws the two passes on the finished world.
//!
//! Off, nothing runs: [`crate::game::Game::shafts_frame`] reads the option and returns, the world is not brought into the world target for it and no pass is
//! recorded, so the frames are the frames of before the option existed. With the option on, the world target is wanted only while the last frame had a light
//! in view (the frame after the light enters the view starts the shafts).

/// The light the shafts come from: the world direction toward it (a unit vector), its colour (0..1 channels) and its strength (0..1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    pub dir: [f32; 3],
    pub color: [f32; 3],
    pub strength: f32,
}

/// The moon's shafts are fainter than the sun's.
pub const MOON_STRENGTH: f32 = 0.35;
/// How far a biome atmosphere's haze colour moves the light's colour.
pub const TINT_MIX: f32 = 0.5;

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

/// The world direction of the sun for the sky's angle (`SkyEnv::sun_angle`: 0 at noon, a quarter turn at sunset, west is -x): the sky draws the sun
/// after `rotate(-90, y)` and `rotate(angle, x)`, which puts it at `(-sin a, cos a, 0)`.
pub fn sun_direction(sun_angle: f32) -> [f32; 3] {
    [-sun_angle.sin(), sun_angle.cos(), 0.0]
}

/// The light for the frame, or `None` (no sun in this dimension, both lights below the horizon, rain). `rain` is the rain strength (0..1), `tint` the
/// biome atmosphere's haze colour at the camera where there is a profile.
pub fn light(dimension: i32, sun_angle: f32, rain: f32, tint: Option<[f32; 3]>) -> Option<Light> {
    if dimension != 0 {
        return None;
    }
    let sun = sun_direction(sun_angle);
    let h = sun[1];
    // (the sun above the horizon, else the moon opposite it; the fade takes the first ~9 degrees above the horizon, so the strength is 0 where the light changes from the sun to the moon)
    let up = smoothstep(0.0, 0.16, h);
    let moon_up = smoothstep(0.0, 0.16, -h);
    let (dir, mut color, mut strength) = if up >= moon_up {
        // warm and low at sunrise and sunset, near white at noon
        let warm = smoothstep(0.0, 0.4, h);
        (sun, lerp3([1.0, 0.62, 0.34], [1.0, 0.93, 0.78], warm), up)
    } else {
        ([-sun[0], -sun[1], -sun[2]], [0.55, 0.65, 1.0], moon_up * MOON_STRENGTH)
    };
    strength *= 1.0 - rain.clamp(0.0, 1.0);
    if let Some(t) = tint {
        // (the hue of the haze, not its brightness: a dark profile colour must not dim the shafts)
        let peak = t[0].max(t[1]).max(t[2]).max(0.05);
        color = lerp3(color, [t[0] / peak, t[1] / peak, t[2] / peak], TINT_MIX);
    }
    (strength > 0.0).then_some(Light { dir, color, strength })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::PI;

    #[test]
    fn the_sun_stands_where_the_sky_draws_it() {
        let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5);
        // noon: straight up; sunset (a quarter turn): in the west (-x); midnight: straight down; sunrise: in the east
        assert!(near(sun_direction(0.0), [0.0, 1.0, 0.0]));
        assert!(near(sun_direction(PI / 2.0), [-1.0, 0.0, 0.0]));
        assert!(near(sun_direction(PI), [0.0, -1.0, 0.0]));
        assert!(near(sun_direction(PI * 1.5), [1.0, 0.0, 0.0]));
    }

    #[test]
    fn noon_gives_a_strong_whitish_sun_and_midnight_a_faint_blue_moon() {
        let noon = light(0, 0.0, 0.0, None).expect("a sun");
        assert_eq!(noon.strength, 1.0);
        assert!(noon.color[0] >= noon.color[2], "{:?}", noon.color);
        let night = light(0, PI, 0.0, None).expect("a moon");
        assert!(night.dir[1] > 0.99, "the moon is where the sun is not: {:?}", night.dir);
        assert!((night.strength - MOON_STRENGTH).abs() < 1e-6);
        assert!(night.color[2] > night.color[0], "{:?}", night.color);
    }

    #[test]
    fn a_low_sun_is_orange_and_the_light_fades_across_the_horizon() {
        // sunrise a little above the horizon
        let rise = light(0, PI * 1.5 + 0.1, 0.0, None).expect("a rising sun");
        assert!(rise.color[0] > rise.color[2] + 0.3, "{:?}", rise.color);
        assert!(rise.strength > 0.0 && rise.strength < 1.0, "{}", rise.strength);
        // the strength never jumps by much between two nearby angles (no flash when the sun sets and the moon comes up)
        let mut last = light(0, 0.0, 0.0, None).map_or(0.0, |l| l.strength);
        let mut a = 0.0f32;
        while a < 2.0 * PI {
            let s = light(0, a, 0.0, None).map_or(0.0, |l| l.strength);
            assert!((s - last).abs() < 0.12, "angle {a}: {last} -> {s}");
            last = s;
            a += 0.01;
        }
    }

    #[test]
    fn rain_takes_the_shafts_and_the_other_dimensions_have_none() {
        assert!(light(0, 0.0, 1.0, None).is_none());
        let half = light(0, 0.0, 0.5, None).expect("a light");
        assert!((half.strength - 0.5).abs() < 1e-6);
        assert!(light(-1, 0.0, 0.0, None).is_none());
        assert!(light(1, 0.0, 0.0, None).is_none());
    }

    #[test]
    fn a_biome_haze_tints_the_hue_and_keeps_the_strength() {
        let plain = light(0, 0.0, 0.0, None).expect("a light");
        // a dark green haze: the hue moves toward green, the brightness does not drop
        let green = light(0, 0.0, 0.0, Some([0.05, 0.2, 0.05])).expect("a light");
        assert!(green.color[1] > plain.color[1] - 1e-6 && green.color[0] < plain.color[0], "{:?} {:?}", green.color, plain.color);
        assert!(green.color.iter().all(|c| (0.0..=1.0).contains(c)), "{:?}", green.color);
        assert_eq!(green.strength, plain.strength);
        // a black haze colour is harmless
        assert!(light(0, 0.0, 0.0, Some([0.0; 3])).expect("a light").color.iter().all(|c| c.is_finite()));
    }
}
