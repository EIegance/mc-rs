//! The blended fog parameters (section 3 of the plan): what the two fog tiers read each frame. The profiles around the camera each bring a
//! [`FogDef`]; its conditions (`when`) fade it in and out over its own `fade` seconds, the border weights scale it, and what is left is one
//! [`FogParams`] (or nothing: the renderers then skip the part and the picture is vanilla's).

use super::def::FogColor;
use super::sim::Env;
use super::AtmosSet;

/// One blended fog volume.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FogParams {
    pub color: [f32; 3],
    /// Optical density per block at `base_y`: the weighted sum of the profiles' densities.
    pub density: f32,
    pub base_y: f32,
    pub falloff: f32,
    pub start: f32,
    pub noise_amount: f32,
    pub noise_scale: f32,
    pub noise_speed: f32,
    pub noise_wind: f32,
    /// How far the sky's horizon takes the haze colour (weighted sum, 0 to 1).
    pub sky_tint: f32,
    pub max_opacity: f32,
}

/// The fog end never goes below this many blocks (a very dense profile still leaves a sane GL fog range).
pub const MIN_FAR: f32 = 4.0;

/// What the Simple tier asks of the game's own linear fog (ATM-3): a tint of the fog and sky colour, a nearer fog end, and how far the sky takes the haze.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SimpleFog {
    pub color: [f32; 3],
    /// How far the fog colour moves to `color` (0 to `max_opacity`).
    pub mix: f32,
    /// The fog end in blocks: never above the `far` that was given.
    pub far: f32,
    pub sky_tint: f32,
}

/// The Simple tier of the blended fog `p` for a camera at height `cam_y`, on top of the game's fog end `far` (after the void clamp, `depth_fog` and
/// `fog_scale`, so `far = min(game far, profile far)` and the Deep's clamp stays the limit). The density is the one at the eye only: a fog layer
/// below the camera does not show from above (the Full tier does show it).
pub fn simple_tier(p: &FogParams, cam_y: f32, far: f32) -> SimpleFog {
    let rho = (p.density * (-(p.falloff * (cam_y - p.base_y)).clamp(-80.0, 80.0)).exp()).clamp(0.0, 1.0);
    // the optical depth at which the haze has taken `max_opacity` of the view
    let l = -(1.0 - p.max_opacity.clamp(0.0, 0.999)).ln();
    let far_atm = (p.start + l / rho.max(1e-6)).max(MIN_FAR);
    let end = far.min(far_atm);
    // the haze share at the fog's end (it ends at `far_atm` at the latest, where the share is `max_opacity`)
    let mix = if rho <= 0.0 { 0.0 } else { (1.0 - (-rho * (end - p.start).max(0.0)).exp()).min(p.max_opacity.clamp(0.0, 1.0)) };
    SimpleFog { color: p.color, mix, far: end, sky_tint: p.sky_tint }
}

/// Between two ticks' fog at `t` (0..1). `None` is "no fog": it fades the other side's density and sky tint to zero, keeping its shape.
pub fn lerp_params(a: Option<&FogParams>, b: Option<&FogParams>, t: f32) -> Option<FogParams> {
    let t = t.clamp(0.0, 1.0);
    let off = |p: &FogParams| FogParams { density: 0.0, sky_tint: 0.0, ..*p };
    let (a, b) = match (a, b) {
        (None, None) => return None,
        (Some(a), Some(b)) => (*a, *b),
        (Some(a), None) => (*a, off(a)),
        (None, Some(b)) => (off(b), *b),
    };
    let l = |x: f32, y: f32| x + (y - x) * t;
    let f = FogParams {
        color: [l(a.color[0], b.color[0]), l(a.color[1], b.color[1]), l(a.color[2], b.color[2])],
        density: l(a.density, b.density),
        base_y: l(a.base_y, b.base_y),
        falloff: l(a.falloff, b.falloff),
        start: l(a.start, b.start),
        noise_amount: l(a.noise_amount, b.noise_amount),
        noise_scale: l(a.noise_scale, b.noise_scale),
        noise_speed: l(a.noise_speed, b.noise_speed),
        noise_wind: l(a.noise_wind, b.noise_wind),
        sky_tint: l(a.sky_tint, b.sky_tint),
        max_opacity: l(a.max_opacity, b.max_opacity),
    };
    (f.density > 1e-6).then_some(f)
}

/// The fade state of each profile's fog (its `when` going on and off).
#[derive(Clone, Debug, Default)]
pub struct FogBlender {
    /// (profile index, activity 0..1).
    act: Vec<(usize, f32)>,
}

impl FogBlender {
    /// One step of `dt` seconds. `weights` are the blended profile weights. `None`: no fog.
    pub fn update(&mut self, set: &AtmosSet, weights: &[(usize, f32)], env: &Env, dt: f32) -> Option<FogParams> {
        let mut act: Vec<(usize, f32)> = Vec::with_capacity(weights.len());
        let (mut sum_d, mut sky) = (0.0f32, 0.0f32);
        let mut acc = [0.0f32; 11];
        for &(pi, w) in weights {
            let Some(fog) = set.profiles.get(pi).and_then(|p| p.def.fog.as_ref()) else { continue };
            let on = fog.when.time_ok(env.time) && fog.when.dimension_ok(env.dimension) && fog.when.weather_ok(env.weather, env.cold);
            let target = if on { 1.0 } else { 0.0 };
            let prev = self.act.iter().find(|a| a.0 == pi).map_or(target, |a| a.1);
            let now = if fog.fade <= 0.0 || (target - prev).abs() <= dt / fog.fade { target } else { prev + (dt / fog.fade).copysign(target - prev) };
            act.push((pi, now));
            let eff = w * now;
            if eff <= 0.0 {
                continue;
            }
            let u = eff * fog.density;
            let color = match &fog.color {
                FogColor::Rgb(c) => *c,
                FogColor::Named(_) => env.biome_fog,
            };
            sum_d += u;
            sky += eff * fog.sky_tint;
            let vals = [color[0], color[1], color[2], fog.base_y, fog.falloff, fog.start, fog.noise.amount, fog.noise.scale, fog.noise.speed, fog.noise.wind, fog.max_opacity];
            for (a, v) in acc.iter_mut().zip(vals) {
                *a += u * v;
            }
        }
        self.act = act;
        if sum_d <= 1e-6 {
            return None;
        }
        let k = 1.0 / sum_d;
        Some(FogParams {
            color: [acc[0] * k, acc[1] * k, acc[2] * k],
            density: sum_d.min(1.0),
            base_y: acc[3] * k,
            falloff: acc[4] * k,
            start: acc[5] * k,
            noise_amount: acc[6] * k,
            noise_scale: acc[7] * k,
            noise_speed: acc[8] * k,
            noise_wind: acc[9] * k,
            sky_tint: sky.min(1.0),
            max_opacity: acc[10] * k,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::def::{FogDef, ProfileDef, TimeCond, When};
    use super::super::test_set;
    use super::*;

    fn set(fogs: Vec<FogDef>) -> AtmosSet {
        let mut s = test_set(ProfileDef { biomes: vec!["a".into()], fog: Some(fogs[0].clone()), ..ProfileDef::default() }, vec![], &[1]);
        for f in &fogs[1..] {
            let mut p = s.profiles[0].clone();
            p.def.fog = Some(f.clone());
            s.profiles.push(p);
        }
        s
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    fn params() -> FogParams {
        FogParams { color: [0.4, 0.5, 0.3], density: 0.05, base_y: 70.0, falloff: 0.0, start: 8.0, noise_amount: 0.0, noise_scale: 16.0, noise_speed: 0.0, noise_wind: 0.0, sky_tint: 0.5, max_opacity: 0.9 }
    }

    #[test]
    fn simple_tier_uniform_haze() {
        let p = params();
        // falloff 0: the same at any height; the end is where the haze has taken max_opacity: 8 + ln(10) / 0.05
        for y in [-20.0, 70.0, 250.0] {
            let s = simple_tier(&p, y, 1000.0);
            assert!((s.far - (8.0 + 10f32.ln() / 0.05)).abs() < 1e-3, "{s:?}");
            assert!((s.mix - 0.9).abs() < 1e-4);
            assert_eq!((s.color, s.sky_tint), (p.color, 0.5));
        }
        // a far end inside the haze's own: the share is the optical depth's
        let s = simple_tier(&p, 70.0, 28.0);
        assert!((s.far - 28.0).abs() < 1e-6 && (s.mix - (1.0 - (-0.05f32 * 20.0).exp())).abs() < 1e-5);
        // a far end inside the clear start: nothing
        let s = simple_tier(&p, 70.0, 6.0);
        assert!(s.mix == 0.0 && s.far == 6.0);
    }

    #[test]
    fn simple_tier_far_never_above_the_input() {
        let mut p = params();
        for &(density, falloff, start, opacity) in &[(0.0, 0.0, 0.0, 0.9), (0.001, 0.0, 0.0, 0.9), (1.0, 0.5, 0.0, 1.0), (0.3, -2.0, 50.0, 0.0), (1.0, 3.0, 300.0, 0.999)] {
            p.density = density;
            p.falloff = falloff;
            p.start = start;
            p.max_opacity = opacity;
            for far in [5.0, 16.0, 100.0, 512.0] {
                for y in [-64.0, 0.0, 70.0, 90.0, 300.0] {
                    let s = simple_tier(&p, y, far);
                    assert!(s.far <= far && s.far.is_finite() && s.far >= MIN_FAR.min(far), "{p:?} y {y} far {far}: {s:?}");
                    assert!((0.0..=1.0).contains(&s.mix) && s.mix <= opacity.max(0.0) + 1e-6, "{s:?}");
                }
            }
        }
    }

    #[test]
    fn simple_tier_layer_seen_from_above_is_thin() {
        // exponential falloff: dense at base_y 60, the camera 80 blocks above it
        let p = FogParams { density: 0.2, base_y: 60.0, falloff: 0.25, start: 0.0, ..params() };
        let below = simple_tier(&p, 60.0, 160.0);
        let above = simple_tier(&p, 140.0, 160.0);
        assert!(below.far < 25.0 && below.mix > 0.85, "{below:?}");
        assert!(above.far == 160.0 && above.mix < 1e-3, "{above:?}");
    }

    #[test]
    fn lerp_fades_through_none() {
        let a = params();
        let b = FogParams { density: 0.1, color: [1.0, 0.0, 0.0], ..params() };
        let h = lerp_params(Some(&a), Some(&b), 0.5).unwrap();
        assert!(near(h.density, 0.075) && near(h.color[0], 0.7));
        assert_eq!(lerp_params(Some(&a), Some(&b), 0.0), Some(a));
        assert_eq!(lerp_params(Some(&a), Some(&b), 1.0), Some(b));
        let half = lerp_params(Some(&a), None, 0.5).unwrap();
        assert!(near(half.density, 0.025) && near(half.sky_tint, 0.25) && near(half.color[1], a.color[1]));
        assert!(lerp_params(None, Some(&a), 0.0).is_none());
        assert_eq!(lerp_params(None, Some(&a), 1.0), Some(a));
        assert!(lerp_params(None, None, 0.5).is_none());
    }

    #[test]
    fn single_profile_gives_its_own_parameters() {
        let def = FogDef { color: FogColor::Rgb([0.2, 0.3, 0.4]), density: 0.05, base_y: 70.0, falloff: 0.25, start: 8.0, sky_tint: 0.6, max_opacity: 0.8, ..FogDef::default() };
        let s = set(vec![def]);
        let f = FogBlender::default().update(&s, &[(0, 1.0)], &Env::default(), 0.05).unwrap();
        assert!(near(f.density, 0.05) && near(f.base_y, 70.0) && near(f.falloff, 0.25) && near(f.start, 8.0) && near(f.sky_tint, 0.6) && near(f.max_opacity, 0.8));
        assert!(near(f.color[0], 0.2) && near(f.color[2], 0.4));
        // half weight: half the density and the sky tint, the shape stays
        let h = FogBlender::default().update(&s, &[(0, 0.5)], &Env::default(), 0.05).unwrap();
        assert!(near(h.density, 0.025) && near(h.sky_tint, 0.3) && near(h.base_y, 70.0) && near(h.color[1], 0.3));
    }

    #[test]
    fn two_profiles_blend_by_density() {
        let a = FogDef { color: FogColor::Rgb([1.0, 0.0, 0.0]), density: 0.1, base_y: 60.0, ..FogDef::default() };
        let b = FogDef { color: FogColor::Rgb([0.0, 0.0, 1.0]), density: 0.1, base_y: 100.0, ..FogDef::default() };
        let s = set(vec![a, b]);
        let f = FogBlender::default().update(&s, &[(0, 0.5), (1, 0.5)], &Env::default(), 0.05).unwrap();
        assert!(near(f.density, 0.1) && near(f.base_y, 80.0) && near(f.color[0], 0.5) && near(f.color[2], 0.5));
    }

    #[test]
    fn no_fog_means_none() {
        let s = set(vec![FogDef::default()]);
        let mut b = FogBlender::default();
        assert!(b.update(&s, &[], &Env::default(), 0.05).is_none());
        assert!(b.update(&s, &[(0, 0.0)], &Env::default(), 0.05).is_none());
        assert!(b.update(&s, &[(7, 1.0)], &Env::default(), 0.05).is_none());
        // a profile without a fog block
        let mut s2 = set(vec![FogDef::default()]);
        s2.profiles[0].def.fog = None;
        assert!(b.update(&s2, &[(0, 1.0)], &Env::default(), 0.05).is_none());
        // zero density
        let s3 = set(vec![FogDef { density: 0.0, ..FogDef::default() }]);
        assert!(b.update(&s3, &[(0, 1.0)], &Env::default(), 0.05).is_none());
    }

    #[test]
    fn biome_fog_colour_comes_from_the_env() {
        let s = set(vec![FogDef { color: FogColor::Named("biome_fog".into()), ..FogDef::default() }]);
        let env = Env { biome_fog: [0.1, 0.2, 0.3], ..Env::default() };
        let f = FogBlender::default().update(&s, &[(0, 1.0)], &env, 0.05).unwrap();
        assert!(near(f.color[0], 0.1) && near(f.color[1], 0.2) && near(f.color[2], 0.3));
    }

    #[test]
    fn when_fades_over_its_time() {
        let s = set(vec![FogDef { when: When { time: TimeCond::Night, ..When::default() }, fade: 2.0, ..FogDef::default() }]);
        let mut b = FogBlender::default();
        let day = Env { time: 6000, ..Env::default() };
        let night = Env { time: 15000, ..Env::default() };
        assert!(b.update(&s, &[(0, 1.0)], &day, 0.05).is_none());
        // night falls: 2 s fade = 40 steps of 0.05 s
        let mut d = Vec::new();
        for _ in 0..41 {
            d.push(b.update(&s, &[(0, 1.0)], &night, 0.05).map_or(0.0, |f| f.density));
        }
        assert!(d[0] > 0.0 && d[0] < 0.002, "starts slowly: {}", d[0]);
        assert!(d.windows(2).all(|w| w[1] >= w[0]));
        assert!(near(d[40], 0.02));
        // back to day fades out
        let f = b.update(&s, &[(0, 1.0)], &day, 0.05).unwrap();
        assert!(f.density < 0.02);
        // a fade of 0 switches at once
        let s0 = set(vec![FogDef { when: When { time: TimeCond::Night, ..When::default() }, fade: 0.0, ..FogDef::default() }]);
        assert!(near(FogBlender::default().update(&s0, &[(0, 1.0)], &night, 0.05).unwrap().density, 0.02));
    }
}
