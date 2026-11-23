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

/// The optical depth at which the haze has closed in (`1 - e^-3`, 95 % of the view): where the density puts the fog end.
pub const HAZE_DEPTH: f32 = 3.0;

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
    let cap = p.max_opacity.clamp(0.0, 1.0);
    // the density sets the distance: the haze closes in at a fixed optical depth (`HAZE_DEPTH`) behind the clear start
    let far_atm = (p.start + HAZE_DEPTH / rho.max(1e-6)).max(MIN_FAR);
    let full = far.min(far_atm);
    // `max_opacity` is the thickest the haze gets (USER DECISION 2026-11-21). The game's linear fog hides what lies past its end, so a thin haze
    // (a low cap) keeps the end near the game's own, and only a cap of 1 brings it all the way to the density's
    let end = (far - (far - full) * cap).max(MIN_FAR.min(far));
    // the haze share at the fog's end: the optical depth's, never above the cap
    let mix = if rho <= 0.0 { 0.0 } else { (1.0 - (-rho * (end - p.start).max(0.0)).exp()).min(cap) };
    SimpleFog { color: p.color, mix, far: end, sky_tint: p.sky_tint }
}

// ------------------------------------------------------------------------------------------------------------------------ the Full tier (ATM-4)
// The CPU mirror of `crates/render-vk/shaders/parts/atmos.wgsl`: the same operations in f32 and the same clamps, so a test can hold the closed
// form against a numeric integral and the client can ask the shader's question (how much haze at the horizon) without a GPU.

/// The optical depth is capped here (the shader's `min`), so `exp(-tau)` and every product stay finite.
pub const TAU_MAX: f32 = 1000.0;

/// The exponent clamp of the shader (`exp(clamp(x, -30, 30))`): a layer far below the camera saturates instead of overflowing f32 (`e^30` squared times a
/// few hundred blocks stays under `f32::MAX`, so no GPU ever sees an infinity).
const EXP_CLAMP: f32 = 30.0;

/// `atmos_tau` of `parts/atmos.wgsl`: the optical depth of the exponential height fog along a ray from the eye, `rel` = the camera-relative end point in world
/// axes, `cam_y` the eye's height. The density is `density x exp(-falloff x (y - base_y))`, the first `start` blocks are clear, and the integral along the
/// straight ray is closed (`d0 e^{-f (ya - b)} L (1 - e^{-x}) / x` with `x = f dy L`; a third-order series where `|x| <= 0.01`).
pub fn optical_depth(p: &FogParams, cam_y: f32, rel: [f32; 3]) -> f32 {
    let len = (rel[0] * rel[0] + rel[1] * rel[1] + rel[2] * rel[2]).sqrt();
    let s0 = p.start.min(len);
    let l = len - s0;
    if l <= 0.0 {
        return 0.0;
    }
    let dy = rel[1] / len.max(1e-4);
    let ya = cam_y + dy * s0;
    let ea = (-p.falloff * (ya - p.base_y)).clamp(-EXP_CLAMP, EXP_CLAMP).exp();
    let x = p.falloff * dy * l;
    let g = if x.abs() > 0.01 { (1.0 - (-x).clamp(-EXP_CLAMP, EXP_CLAMP).exp()) / x } else { 1.0 - 0.5 * x + x * x * (1.0 / 6.0) };
    (p.density * l * ea * g).clamp(0.0, TAU_MAX)
}

/// `atmos_noise` of the shader: a cheap smooth field in 0..1 (three warped sine lattices, no table and no hash), periodic in every axis with `2 pi`, which is
/// why the CPU can wrap the camera's position and keep f32 precision for good. `p` is in noise units (`pi / 2 / scale` per block).
pub fn noise(p: [f32; 3]) -> f32 {
    let a = (p[0] * 2.0 + 1.4 * (p[1] + 0.5).sin()).sin();
    let b = (p[1] * 2.0 + 1.4 * (p[2] + 2.1).sin()).sin();
    let c = (p[2] * 2.0 + 1.4 * (p[0] + 4.2).sin()).sin();
    (0.5 + (a + b + c) * 0.3).clamp(0.0, 1.0)
}

/// The share of the colour that is left (`atmos_t`): `exp(-tau)`, with the noise `n` (0..1, `None` = off) scaling `tau` by `1 + amount (2 n - 1)`, never
/// below `1 - max_opacity`.
pub fn transmittance(p: &FogParams, cam_y: f32, rel: [f32; 3], n: Option<f32>) -> f32 {
    let mut tau = optical_depth(p, cam_y, rel);
    if let (Some(n), true) = (n, p.noise_amount > 0.0) {
        tau *= (1.0 + p.noise_amount * (2.0 * n - 1.0)).max(0.0);
    }
    (-tau).exp().max(1.0 - p.max_opacity.clamp(0.0, 1.0))
}

/// What the Full tier asks of the game's own fog colour and the sky: the shader fogs every fragment toward the haze, and the game's linear fog then takes the
/// result toward its own fog colour at the fog's end, so that colour has to carry the haze too, or a ring of the old colour shows where the terrain ends.
/// `mix` is the haze share at the end of the game's fog (`far`) along a level ray (the horizon). The fog end itself is **not** shortened (the shader
/// does the haze's own falloff): `far` comes back unchanged.
pub fn full_tint(p: &FogParams, cam_y: f32, far: f32) -> SimpleFog {
    let t = transmittance(p, cam_y, [far.max(0.0), 0.0, 0.0], None);
    SimpleFog { color: p.color, mix: (1.0 - t).clamp(0.0, p.max_opacity.clamp(0.0, 1.0)), far, sky_tint: p.sky_tint }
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
        // the density sets the distance, the cap the thickness: cap 1, falloff 0: the same at any height, the end where the depth is HAZE_DEPTH
        let p = FogParams { max_opacity: 1.0, ..params() };
        for y in [-20.0, 70.0, 250.0] {
            let s = simple_tier(&p, y, 160.0);
            assert!((s.far - (8.0 + HAZE_DEPTH / 0.05)).abs() < 1e-3, "{s:?}");
            assert!((s.mix - (1.0 - (-HAZE_DEPTH).exp())).abs() < 1e-4, "{s:?}");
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
    fn simple_tier_cap_is_the_thickness_not_the_distance() {
        // user decision 2026-11-21: "Most opaque" is the maximum fog thickness; the density sets the distance
        let thin = simple_tier(&FogParams { max_opacity: 0.2, ..params() }, 70.0, 160.0);
        let thick = simple_tier(&FogParams { max_opacity: 1.0, ..params() }, 70.0, 160.0);
        assert!(thin.mix <= 0.2 + 1e-6 && thin.mix > 0.15, "{thin:?}");
        assert!(thick.mix > 0.9, "{thick:?}");
        // a thin haze leaves the game's own end (it hides what lies behind) nearly where it is: it never fogs the land in at 11 blocks
        assert!(thin.far > 130.0 && thick.far < 80.0, "{thin:?} {thick:?}");
        // the thicker the cap, the nearer the end and the denser the haze, both monotone
        let mut last = (f32::MAX, 0.0f32);
        for cap in [0.05, 0.2, 0.5, 0.9, 1.0] {
            let s = simple_tier(&FogParams { max_opacity: cap, ..params() }, 70.0, 160.0);
            assert!(s.far <= last.0 + 1e-4 && s.mix >= last.1 - 1e-6, "cap {cap}: {s:?}");
            last = (s.far, s.mix);
        }
        // the density moves the distance at a fixed cap
        let dense = simple_tier(&FogParams { max_opacity: 1.0, density: 0.1, ..params() }, 70.0, 160.0);
        assert!(dense.far < thick.far);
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
        let p = FogParams { density: 0.2, base_y: 60.0, falloff: 0.25, start: 0.0, max_opacity: 1.0, ..params() };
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

    // ---- the Full tier's mirror of the shader ----

    /// The reference: the integral of `density x exp(-falloff x (y - base_y))` along the ray from `start` to the end, midpoint rule in f64.
    fn numeric_tau(p: &FogParams, cam_y: f64, rel: [f64; 3], steps: usize) -> f64 {
        let len = (rel[0] * rel[0] + rel[1] * rel[1] + rel[2] * rel[2]).sqrt();
        let s0 = f64::from(p.start).min(len);
        let l = len - s0;
        if l <= 0.0 {
            return 0.0;
        }
        let dy = rel[1] / len;
        let h = l / steps as f64;
        let mut sum = 0.0;
        for i in 0..steps {
            let s = s0 + (i as f64 + 0.5) * h;
            let y = cam_y + dy * s;
            sum += f64::from(p.density) * (-f64::from(p.falloff) * (y - f64::from(p.base_y))).exp() * h;
        }
        sum
    }

    fn ray(len: f32, dy: f32) -> [f32; 3] {
        [len * (1.0 - dy * dy).max(0.0).sqrt(), len * dy, 0.0]
    }

    #[test]
    fn the_closed_form_matches_the_numeric_integral() {
        let mut p = params();
        p.density = 0.02;
        p.base_y = 64.0;
        let mut checked = 0;
        for falloff in [0.0f32, 0.01, 0.25, 2.0] {
            for start in [0.0f32, 8.0, 500.0] {
                for cam_y in [-20.0f32, 64.0, 70.0, 300.0] {
                    for len in [5.0f32, 40.0, 300.0] {
                        // (the last two dy put |x| at 0.0099 and 0.0101 where the length allows: the series and the closed form meet)
                        let eps = 0.01 / (falloff.max(1e-6) * (len - start.min(len)).max(1.0));
                        for dy in [-1.0f32, -0.99, -0.5, -0.1, -0.001, 0.0, 0.0001, 0.001, 0.1, 0.5, 0.99, 1.0, 0.99 * eps.min(1.0), 1.01 * eps.min(1.0)] {
                            let r = ray(len, dy);
                            // (inside the shader's exponent clamp at both ends of the ray: the clamp has its own test)
                            let y1 = cam_y + r[1];
                            if falloff * (cam_y - p.base_y).abs() > 25.0 || falloff * (y1 - p.base_y).abs() > 25.0 {
                                continue;
                            }
                            p.falloff = falloff;
                            p.start = start;
                            let got = f64::from(optical_depth(&p, cam_y, r));
                            let want = numeric_tau(&p, f64::from(cam_y), [f64::from(r[0]), f64::from(r[1]), f64::from(r[2])], 100_000);
                            if want > 500.0 {
                                continue; // (the cap, see the clamp test)
                            }
                            assert!((got - want).abs() <= 1e-3 * want + 1e-6, "falloff {falloff} start {start} cam_y {cam_y} len {len} dy {dy}: got {got} want {want}");
                            checked += 1;
                        }
                    }
                }
            }
        }
        assert!(checked > 200, "the grid ran: {checked}");
    }

    #[test]
    fn the_series_and_the_closed_form_meet_at_the_switch() {
        // x = falloff x dy x l = 0.0099 and 0.0101, the two sides of the shader's `abs(x) > 0.01`
        let mut p = params();
        p.falloff = 0.5;
        p.density = 0.05;
        p.start = 0.0;
        let l = 100.0f32;
        let tau = |x: f32| optical_depth(&p, 70.0, ray(l, x / (p.falloff * l)));
        let (a, b) = (tau(0.0099), tau(0.0101));
        assert!((a - b).abs() / a < 3e-4, "{a} {b}");
        let (c, d) = (tau(-0.0099), tau(-0.0101));
        assert!((c - d).abs() / c < 3e-4, "{c} {d}");
        // a level ray is the plain product: density x length x the density factor at the camera
        p.falloff = 0.25;
        let level = optical_depth(&p, 70.0, [50.0, 0.0, 0.0]);
        assert!((level - 0.05 * 50.0).abs() < 1e-5, "{level}"); // (base_y 70 = the camera: the factor is 1)
    }

    #[test]
    fn the_exponent_clamp_keeps_a_deep_camera_finite() {
        let mut p = params();
        p.falloff = 2.0;
        p.density = 0.5;
        p.start = 0.0;
        // 600 blocks under the layer, looking up and down and along: finite, in [0, TAU_MAX], never NaN
        for dy in [-1.0f32, -0.3, 0.0, 0.3, 1.0] {
            let t = optical_depth(&p, p.base_y - 600.0, ray(200.0, dy));
            assert!(t.is_finite() && (0.0..=TAU_MAX).contains(&t), "dy {dy}: {t}");
            let k = transmittance(&p, p.base_y - 600.0, ray(200.0, dy), None);
            assert!(k.is_finite() && k >= 1.0 - p.max_opacity - 1e-6 && k <= 1.0, "dy {dy}: {k}");
        }
        // far above the layer (falloff 2): no haze at all, not even a NaN
        let up = optical_depth(&p, p.base_y + 900.0, ray(200.0, 0.2));
        assert!(up.is_finite() && up < 1e-6, "{up}");
    }

    #[test]
    fn the_start_and_the_ray_length_bound_the_depth() {
        let mut p = params();
        p.start = 30.0;
        // a fragment inside the clear start, and a zero-length ray: no haze
        assert_eq!(optical_depth(&p, 70.0, [20.0, 0.0, 0.0]), 0.0);
        assert_eq!(optical_depth(&p, 70.0, [0.0; 3]), 0.0);
        // beyond it only the part past `start` counts
        let t = optical_depth(&p, 70.0, [80.0, 0.0, 0.0]);
        assert!((t - 0.05 * 50.0).abs() < 1e-5, "{t}");
    }

    #[test]
    fn the_transmittance_falls_with_distance_and_stops_at_the_floor() {
        let p = params();
        let mut last = 1.0;
        for d in [0.0f32, 10.0, 20.0, 50.0, 100.0, 400.0, 4000.0] {
            let k = transmittance(&p, 70.0, [d, 0.0, 0.0], None);
            assert!(k <= last + 1e-7 && k >= 1.0 - p.max_opacity - 1e-6, "{d}: {k}");
            last = k;
        }
        assert!((last - (1.0 - p.max_opacity)).abs() < 1e-6, "the floor is max_opacity: {last}");
        // the noise scales the depth, around 1 at n = 0.5, and `None` (or amount 0) leaves it alone
        let mut q = p;
        q.noise_amount = 0.5;
        let base = transmittance(&q, 70.0, [30.0, 0.0, 0.0], None);
        assert!((transmittance(&q, 70.0, [30.0, 0.0, 0.0], Some(0.5)) - base).abs() < 1e-7);
        assert!(transmittance(&q, 70.0, [30.0, 0.0, 0.0], Some(1.0)) < base);
        assert!(transmittance(&q, 70.0, [30.0, 0.0, 0.0], Some(0.0)) > base);
        q.noise_amount = 0.0;
        assert_eq!(transmittance(&q, 70.0, [30.0, 0.0, 0.0], Some(1.0)), base);
    }

    #[test]
    fn the_noise_is_smooth_bounded_periodic_and_not_flat() {
        let (mut lo, mut hi, mut sum, mut sq, mut n) = (1.0f32, 0.0f32, 0.0f64, 0.0f64, 0u32);
        for i in 0..24 {
            for j in 0..24 {
                for k in 0..24 {
                    let p = [i as f32 * 0.263, j as f32 * 0.271, k as f32 * 0.257];
                    let v = noise(p);
                    assert!((0.0..=1.0).contains(&v));
                    lo = lo.min(v);
                    hi = hi.max(v);
                    sum += f64::from(v);
                    sq += f64::from(v) * f64::from(v);
                    n += 1;
                    // the period: 2 pi in every axis
                    let q = noise([p[0] + std::f32::consts::TAU, p[1] - std::f32::consts::TAU, p[2] + 2.0 * std::f32::consts::TAU]);
                    assert!((v - q).abs() < 2e-3, "{p:?}: {v} {q}");
                    // smooth: a small step moves it a little
                    assert!((noise([p[0] + 0.01, p[1], p[2]]) - v).abs() < 0.06);
                }
            }
        }
        let mean = sum / f64::from(n);
        let sd = (sq / f64::from(n) - mean * mean).sqrt();
        assert!((mean - 0.5).abs() < 0.05, "mean {mean}");
        assert!(sd > 0.15 && sd < 0.45, "sd {sd}");
        assert!(lo < 0.15 && hi > 0.85, "range {lo}..{hi}");
    }

    #[test]
    fn the_full_tint_is_the_haze_at_the_horizon_and_leaves_the_fog_end() {
        let p = params();
        let s = full_tint(&p, 70.0, 128.0);
        assert_eq!(s.far, 128.0);
        assert_eq!((s.color, s.sky_tint), (p.color, 0.5));
        // 0.05 x (128 - 8) = 6 optical depths: the haze has taken max_opacity
        assert!((s.mix - 0.9).abs() < 1e-6, "{s:?}");
        // a thin haze: the share is the optical depth's
        let mut thin = p;
        thin.density = 0.001;
        let s = full_tint(&thin, 70.0, 128.0);
        assert!((s.mix - (1.0 - (-0.001f32 * 120.0).exp())).abs() < 1e-6, "{s:?}");
        // a fog end inside the clear start: nothing; no density: nothing
        assert_eq!(full_tint(&p, 70.0, 5.0).mix, 0.0);
        thin.density = 0.0;
        assert_eq!(full_tint(&thin, 70.0, 128.0).mix, 0.0);
        // a layer under the camera with falloff: the horizon ray at the eye's height sees the density there
        let mut layer = p;
        layer.falloff = 0.5;
        layer.base_y = 40.0;
        let low = full_tint(&layer, 90.0, 128.0).mix;
        assert!(low < 0.01, "{low}");
    }
}
