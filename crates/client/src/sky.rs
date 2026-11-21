//! The world's sky state as the renderer reads it (`World.getTimeOfDay`, `calculateAmbientLight`, `getSkyColor`,
//! `getFogColor`, `getCloudColor`, `getStarBrightness`, `Dimension.getSunriseColor`, `Biome.getSkyColor` with
//! Java's `Color.HSBtoRGB`), and `GameRenderer.updateLightMap` (D155 part 2b). Float math as the original: `float`
//! where it uses `float`, `MathHelper.cos` where it uses the table.
#![allow(clippy::precedence, clippy::identity_op, clippy::if_same_then_else, clippy::manual_range_patterns, clippy::needless_range_loop, clippy::manual_clamp, dead_code)]

use mc_core::math_helper;

/// What the sky and fog depend on this frame: `WorldData.timeOfDay`, the rain and thunder gradients (`World.rain` /
/// `thunder`, already interpolated by the partial tick), `World.lightningCooldown`, `World.ambientDarkness`, the
/// dimension id, the generator (flat worlds have no fog and the horizon at 0) and the camera biome's temperature.
#[derive(Clone, Copy, Debug)]
pub struct SkyEnv {
    /// WG-E2 (not vanilla): the sky of the band biome the camera is in, faded in and out (None outside a world with band biomes: vanilla's sky).
    pub band: Option<BandSky>,
    /// DEEP-HOLE-VIEW (not vanilla): in a world whose rows reach below 0, the radius (blocks) of the dark floor drawn at y 0 behind the terrain, so a
    /// hole down into the Deep that the client has no sections of shows darkness and not the sky's colours. None: vanilla's sky.
    pub deep_void: Option<f32>,
    /// SMOOTH-SKIES (not vanilla): the end of the sky's fog in blocks, set while the setting is on and the Vulkan renderer runs: the sky planes are
    /// widened to reach it (`smooth_sky::sky_scale`). None: vanilla's planes.
    pub sky_far: Option<f32>,
    /// ATM-3 (not vanilla): the biome atmosphere's Simple fog tier at the camera: the haze colour the fog and the sky take. None: vanilla's colours.
    pub atmos: Option<AtmosSky>,
    pub day_time: i64,
    pub rain: f32,
    pub thunder: f32,
    pub lightning_cooldown: i32,
    pub ambient_darkness: i32,
    pub dimension: i32,
    pub flat: bool,
    pub temperature: f32,
}

/// The sky colour of the band biome at the camera (`rgb`, 0..1) and how far this frame is towards it (0 = vanilla's sky, 1 = the band's).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BandSky {
    pub rgb: [f32; 3],
    /// WG-F4: the fog's base colour of the biome (its own, or the sky's when the config has none).
    pub fog: [f32; 3],
    pub weight: f32,
}

/// The Simple fog tier's tint of the sky and fog colours (before the time of day, the weather and the depth dim them, as a band biome's colours are).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AtmosSky {
    pub color: [f32; 3],
    /// How far the fog colour moves to `color`.
    pub fog_mix: f32,
    /// How far the sky's colour moves to `color`.
    pub sky_tint: f32,
}

/// The sky and fog colour a biome gives the camera (0..1 channels).
pub type BandTarget = ([f32; 3], [f32; 3]);

impl BandSky {
    /// `0xRRGGBB` as 0..1 channels.
    pub fn rgb_of(c: u32) -> [f32; 3] {
        [(c >> 16 & 0xFF) as f32 / 255.0, (c >> 8 & 0xFF) as f32 / 255.0, (c & 0xFF) as f32 / 255.0]
    }

    /// The colour `base` moved `weight` of the way to the band's.
    fn mix(&self, base: [f32; 3]) -> [f32; 3] {
        Self::toward(base, self.rgb, self.weight)
    }

    /// The fog colour `base` moved `weight` of the way to the band's fog.
    fn mix_fog(&self, base: [f32; 3]) -> [f32; 3] {
        Self::toward(base, self.fog, self.weight)
    }

    fn toward(base: [f32; 3], to: [f32; 3], weight: f32) -> [f32; 3] {
        let w = weight.clamp(0.0, 1.0);
        [base[0] + (to[0] - base[0]) * w, base[1] + (to[1] - base[1]) * w, base[2] + (to[2] - base[2]) * w]
    }

    /// One tick towards `target` (the band at the camera, if any): the colour follows at a tenth a tick, the weight rises or falls by 1/20, so a
    /// walk across a band's edge fades in a second. None once it has faded out.
    pub fn step(cur: Option<Self>, target: Option<BandTarget>) -> Option<Self> {
        match (cur, target) {
            (Some(c), Some((t, tf))) => {
                let rgb = [c.rgb[0] + (t[0] - c.rgb[0]) * 0.1, c.rgb[1] + (t[1] - c.rgb[1]) * 0.1, c.rgb[2] + (t[2] - c.rgb[2]) * 0.1];
                let fog = [c.fog[0] + (tf[0] - c.fog[0]) * 0.1, c.fog[1] + (tf[1] - c.fog[1]) * 0.1, c.fog[2] + (tf[2] - c.fog[2]) * 0.1];
                Some(Self { rgb, fog, weight: (c.weight + 0.05).min(1.0) })
            }
            (None, Some((t, tf))) => Some(Self { rgb: t, fog: tf, weight: 0.05 }),
            (Some(c), None) => {
                let weight = c.weight - 0.05;
                (weight > 0.0).then_some(Self { weight, ..c })
            }
            (None, None) => None,
        }
    }
}

/// The sky and fog colours the biome at the local block (`lx`, `y`, `lz`) of a chunk gives the camera: the band cell's definition, else (WG-F4) the
/// column's biome when it is a custom surface biome the server defined; `None` for every vanilla biome (vanilla's sky).
pub fn target_at(c: &mc_core::chunk::Chunk, lx: i32, y: i32, lz: i32) -> Option<BandTarget> {
    let def = mc_core::client_bands::of_cell(c, lx, y, lz).or_else(|| {
        let id = c.biomes.get((lz << 4 | lx) as usize).copied()?;
        if id > 22 { mc_core::client_bands::get(id) } else { None }
    })?;
    Some((BandSky::rgb_of(def.sky), BandSky::rgb_of(def.fog)))
}

impl Default for SkyEnv {
    fn default() -> Self {
        Self { band: None, deep_void: None, sky_far: None, atmos: None, day_time: 6000, rain: 0.0, thunder: 0.0, lightning_cooldown: 0, ambient_darkness: 0, dimension: 0, flat: false, temperature: 0.8 }
    }
}

/// `Dimension.initBrightnessTable`: ambient light 0 in the overworld and the End, 0.1 in the Nether.
pub fn brightness_table(dimension: i32) -> [f32; 16] {
    let ambient: f32 = if dimension == -1 { 0.1 } else { 0.0 };
    let mut t = [0f32; 16];
    for (i, v) in t.iter_mut().enumerate() {
        let f = 1.0f32 - i as f32 / 15.0f32;
        *v = (1.0 - f) / (f * 3.0 + 1.0) * (1.0 - ambient) + ambient;
    }
    t
}

/// `java.awt.Color.HSBtoRGB` (OpenJDK).
pub fn hsb_to_rgb(hue: f32, saturation: f32, brightness: f32) -> i32 {
    let (r, g, b);
    if saturation == 0.0 {
        let v = (brightness * 255.0 + 0.5) as i32;
        r = v;
        g = v;
        b = v;
    } else {
        let h = (hue - hue.floor()) * 6.0;
        let f = h - h.floor();
        let p = brightness * (1.0 - saturation);
        let q = brightness * (1.0 - saturation * f);
        let t = brightness * (1.0 - saturation * (1.0 - f));
        let c = |v: f32| (v * 255.0 + 0.5) as i32;
        let (rr, gg, bb) = match h as i32 {
            0 => (brightness, t, p),
            1 => (q, brightness, p),
            2 => (p, brightness, t),
            3 => (p, q, brightness),
            4 => (t, p, brightness),
            5 => (brightness, p, q),
            _ => (0.0, 0.0, 0.0),
        };
        r = c(rr);
        g = c(gg);
        b = c(bb);
    }
    (0xff000000u32 as i32) | (r << 16) | (g << 8) | b
}

/// `Biome.getSkyColor(temperature)` (the End overrides it with black).
pub fn biome_sky_color(temperature: f32, dimension: i32) -> i32 {
    if dimension == 1 {
        return 0;
    }
    let mut t = temperature / 3.0;
    if t < -1.0 {
        t = -1.0;
    }
    if t > 1.0 {
        t = 1.0;
    }
    hsb_to_rgb(0.62222224 - t * 0.05, 0.5 + t * 0.1, 1.0)
}

impl SkyEnv {
    /// `Dimension.getTimeOfDay(time, tickDelta)` (the Nether is always at 0.5, the End at 0.0).
    pub fn time_of_day(&self, tick_delta: f32) -> f32 {
        match self.dimension {
            -1 => return 0.5,
            1 => return 0.0,
            _ => {}
        }
        let var4 = (self.day_time % 24000) as i32;
        let mut var5 = (var4 as f32 + tick_delta) / 24000.0 - 0.25;
        if var5 < 0.0 {
            var5 += 1.0;
        }
        if var5 > 1.0 {
            var5 -= 1.0;
        }
        let var6 = var5;
        var5 = 1.0 - ((mc_jvm::strict_trig::cos(var5 as f64 * std::f64::consts::PI) + 1.0) / 2.0) as f32;
        var6 + (var5 - var6) / 3.0
    }

    /// `Dimension.getMoonPhase(time)`.
    pub fn moon_phase(&self) -> i32 {
        ((self.day_time / 24000) as i32).rem_euclid(8)
    }

    /// `World.getSunAngle(tickDelta)`.
    pub fn sun_angle(&self, tick_delta: f32) -> f32 {
        self.time_of_day(tick_delta) * std::f32::consts::PI * 2.0
    }

    /// `World.calculateAmbientLight(tickDelta)`.
    pub fn ambient_light(&self, tick_delta: f32) -> f32 {
        let t = self.time_of_day(tick_delta);
        let mut v = 1.0 - (math_helper::cos(t * std::f32::consts::PI * 2.0) * 2.0 + 0.2);
        if v < 0.0 {
            v = 0.0;
        }
        if v > 1.0 {
            v = 1.0;
        }
        v = 1.0 - v;
        v = (v as f64 * (1.0 - (self.rain * 5.0 / 16.0) as f64)) as f32;
        v = (v as f64 * (1.0 - (self.thunder * 5.0 / 16.0) as f64)) as f32;
        v * 0.8 + 0.2
    }

    /// `World.getSkyColor(entity, tickDelta)` for the camera's biome.
    pub fn sky_color(&self, tick_delta: f32) -> [f32; 3] {
        let t = self.time_of_day(tick_delta);
        let mut var4 = math_helper::cos(t * std::f32::consts::PI * 2.0) * 2.0 + 0.5;
        if var4 < 0.0 {
            var4 = 0.0;
        }
        if var4 > 1.0 {
            var4 = 1.0;
        }
        let c = biome_sky_color(self.temperature, self.dimension);
        let mut var10 = (c >> 16 & 0xFF) as f32 / 255.0;
        let mut var11 = (c >> 8 & 0xFF) as f32 / 255.0;
        let mut var12 = (c & 0xFF) as f32 / 255.0;
        if let Some(band) = self.band.filter(|_| self.dimension == 0) {
            [var10, var11, var12] = band.mix([var10, var11, var12]);
        }
        if let Some(a) = self.atmos.filter(|_| self.dimension == 0) {
            [var10, var11, var12] = BandSky::toward([var10, var11, var12], a.color, a.sky_tint);
        }
        let mut r = var10 * var4;
        let mut g = var11 * var4;
        let mut b = var12 * var4;
        let rain = self.rain;
        if rain > 0.0 {
            let lum = (r * 0.3 + g * 0.59 + b * 0.11) * 0.6;
            let k = 1.0 - rain * 0.75;
            r = r * k + lum * (1.0 - k);
            g = g * k + lum * (1.0 - k);
            b = b * k + lum * (1.0 - k);
        }
        let thunder = self.thunder;
        if thunder > 0.0 {
            let lum = (r * 0.3 + g * 0.59 + b * 0.11) * 0.2;
            let k = 1.0 - thunder * 0.75;
            r = r * k + lum * (1.0 - k);
            g = g * k + lum * (1.0 - k);
            b = b * k + lum * (1.0 - k);
        }
        if self.lightning_cooldown > 0 {
            let mut f = self.lightning_cooldown as f32 - tick_delta;
            if f > 1.0 {
                f = 1.0;
            }
            f *= 0.45;
            r = r * (1.0 - f) + 0.8 * f;
            g = g * (1.0 - f) + 0.8 * f;
            b = b * (1.0 - f) + 1.0 * f;
        }
        [r, g, b]
    }

    /// `World.getFogColor(tickDelta)` -> `Dimension.getFogColor(timeOfDay, tickDelta)` (the Nether: constant).
    pub fn fog_color(&self, tick_delta: f32) -> [f32; 3] {
        if self.dimension == -1 {
            return self.atmos.map_or([0.2, 0.03, 0.03], |a| BandSky::toward([0.2, 0.03, 0.03], a.color, a.fog_mix));
        }
        if self.dimension == 1 {
            // TheEndDimension.getFogColor: a constant tint
            let mut var3 = math_helper::cos(self.time_of_day(tick_delta) * std::f32::consts::PI * 2.0) * 2.0 + 0.5;
            var3 = var3.clamp(0.0, 1.0);
            let (mut r, mut g, mut b) = (0.627451f32, 0.5019608f32, 0.627451f32);
            r *= var3 * 0.0 + 0.15;
            g *= var3 * 0.0 + 0.15;
            b *= var3 * 0.0 + 0.15;
            return self.atmos.map_or([r, g, b], |a| BandSky::toward([r, g, b], a.color, a.fog_mix));
        }
        let mut var3 = math_helper::cos(self.time_of_day(tick_delta) * std::f32::consts::PI * 2.0) * 2.0 + 0.5;
        if var3 < 0.0 {
            var3 = 0.0;
        }
        if var3 > 1.0 {
            var3 = 1.0;
        }
        let (mut r, mut g, mut b) = (0.7529412f32, 0.84705883f32, 1.0f32);
        if let Some(band) = self.band {
            // (WG-E2: the fog of a camera in a band biome is the band's sky colour, before the time of day dims it)
            [r, g, b] = band.mix_fog([r, g, b]);
        }
        if let Some(a) = self.atmos {
            [r, g, b] = BandSky::toward([r, g, b], a.color, a.fog_mix);
        }
        r *= var3 * 0.94 + 0.06;
        g *= var3 * 0.94 + 0.06;
        b *= var3 * 0.91 + 0.09;
        [r, g, b]
    }

    /// `World.getCloudColor(tickDelta)` (`cloudColor` is white).
    pub fn cloud_color(&self, tick_delta: f32) -> [f32; 3] {
        let t = self.time_of_day(tick_delta);
        let mut var3 = math_helper::cos(t * std::f32::consts::PI * 2.0) * 2.0 + 0.5;
        if var3 < 0.0 {
            var3 = 0.0;
        }
        if var3 > 1.0 {
            var3 = 1.0;
        }
        let (mut var4, mut var5, mut var6) = (1.0f32, 1.0f32, 1.0f32);
        let rain = self.rain;
        if rain > 0.0 {
            let lum = (var4 * 0.3 + var5 * 0.59 + var6 * 0.11) * 0.6;
            let k = 1.0 - rain * 0.95;
            var4 = var4 * k + lum * (1.0 - k);
            var5 = var5 * k + lum * (1.0 - k);
            var6 = var6 * k + lum * (1.0 - k);
        }
        let mut r = var4 * (var3 * 0.9 + 0.1);
        let mut g = var5 * (var3 * 0.9 + 0.1);
        let mut b = var6 * (var3 * 0.85 + 0.15);
        let thunder = self.thunder;
        if thunder > 0.0 {
            let lum = (r * 0.3 + g * 0.59 + b * 0.11) * 0.2;
            let k = 1.0 - thunder * 0.95;
            r = r * k + lum * (1.0 - k);
            g = g * k + lum * (1.0 - k);
            b = b * k + lum * (1.0 - k);
        }
        [r, g, b]
    }

    /// `Dimension.getSunriseColor(timeOfDay, tickDelta)`: r, g, b, alpha around sunrise and sunset, else None.
    pub fn sunrise_color(&self, tick_delta: f32) -> Option<[f32; 4]> {
        if self.dimension != 0 {
            return None;
        }
        let var3 = 0.4f32;
        let var4 = math_helper::cos(self.time_of_day(tick_delta) * std::f32::consts::PI * 2.0) - 0.0;
        let var5 = -0.0f32;
        if var4 >= var5 - var3 && var4 <= var5 + var3 {
            let var6 = (var4 - var5) / var3 * 0.5 + 0.5;
            let mut var7 = 1.0 - (1.0 - math_helper::sin(var6 * std::f32::consts::PI)) * 0.99;
            var7 *= var7;
            Some([var6 * 0.3 + 0.7, var6 * var6 * 0.7 + 0.2, var6 * var6 * 0.0 + 0.2, var7])
        } else {
            None
        }
    }

    /// `World.getStarBrightness(tickDelta)`.
    pub fn star_brightness(&self, tick_delta: f32) -> f32 {
        let t = self.time_of_day(tick_delta);
        let mut v = 1.0 - (math_helper::cos(t * std::f32::consts::PI * 2.0) * 2.0 + 0.25);
        if v < 0.0 {
            v = 0.0;
        }
        if v > 1.0 {
            v = 1.0;
        }
        v * v * 0.5
    }

    /// `World.getHorizonHeight()`.
    pub fn horizon_height(&self) -> f64 {
        if self.flat { 0.0 } else { 63.0 }
    }

    /// `GameRenderer.updateLightMap(tickDelta)` with the torch flicker, boss-bar darkness and night vision given
    /// (the scenes pin the flicker to 0): the 256 ARGB pixels, block light along x, sky light along y.
    pub fn light_map(&self, gamma: f32, flicker: f32, sky_darkness: f32, night_vision: Option<f32>) -> [u32; 256] {
        let table = brightness_table(self.dimension);
        let ambient = self.ambient_light(1.0);
        let mut pixels = [0u32; 256];
        for (var3, px) in pixels.iter_mut().enumerate() {
            let var4 = ambient * 0.95 + 0.05;
            let mut var5 = table[var3 / 16] * var4;
            let var6 = table[var3 % 16] * (flicker * 0.1 + 1.5);
            if self.lightning_cooldown > 0 {
                var5 = table[var3 / 16];
            }
            let var7 = var5 * (ambient * 0.65 + 0.35);
            let var8 = var5 * (ambient * 0.65 + 0.35);
            let var9 = var5;
            let var10 = var6;
            let var11 = var6 * ((var6 * 0.6 + 0.4) * 0.6 + 0.4);
            let var12 = var6 * (var6 * var6 * 0.6 + 0.4);
            let mut var13 = var7 + var10;
            let mut var14 = var8 + var11;
            let mut var15 = var9 + var12;
            let mut var24 = var13 * 0.96 + 0.03;
            let mut var27 = var14 * 0.96 + 0.03;
            let mut var30 = var15 * 0.96 + 0.03;
            if sky_darkness > 0.0 {
                let var16 = sky_darkness;
                var24 = var24 * (1.0 - var16) + var24 * 0.7 * var16;
                var27 = var27 * (1.0 - var16) + var27 * 0.6 * var16;
                var30 = var30 * (1.0 - var16) + var30 * 0.6 * var16;
            }
            if self.dimension == 1 {
                var24 = 0.22 + var10 * 0.75;
                var27 = 0.28 + var11 * 0.75;
                var30 = 0.25 + var12 * 0.75;
            }
            if let Some(var33) = night_vision {
                let mut var17 = 1.0 / var24;
                if var17 > 1.0 / var27 {
                    var17 = 1.0 / var27;
                }
                if var17 > 1.0 / var30 {
                    var17 = 1.0 / var30;
                }
                var24 = var24 * (1.0 - var33) + var24 * var17 * var33;
                var27 = var27 * (1.0 - var33) + var27 * var17 * var33;
                var30 = var30 * (1.0 - var33) + var30 * var17 * var33;
            }
            if var24 > 1.0 {
                var24 = 1.0;
            }
            if var27 > 1.0 {
                var27 = 1.0;
            }
            if var30 > 1.0 {
                var30 = 1.0;
            }
            let var34 = gamma;
            let mut var35 = 1.0 - var24;
            let mut var18 = 1.0 - var27;
            let mut var19 = 1.0 - var30;
            var35 = 1.0 - var35 * var35 * var35 * var35;
            var18 = 1.0 - var18 * var18 * var18 * var18;
            var19 = 1.0 - var19 * var19 * var19 * var19;
            var13 = var24 * (1.0 - var34) + var35 * var34;
            var14 = var27 * (1.0 - var34) + var18 * var34;
            var15 = var30 * (1.0 - var34) + var19 * var34;
            let mut var26 = var13 * 0.96 + 0.03;
            let mut var29 = var14 * 0.96 + 0.03;
            let mut var32 = var15 * 0.96 + 0.03;
            if var26 > 1.0 {
                var26 = 1.0;
            }
            if var29 > 1.0 {
                var29 = 1.0;
            }
            if var32 > 1.0 {
                var32 = 1.0;
            }
            if var26 < 0.0 {
                var26 = 0.0;
            }
            if var29 < 0.0 {
                var29 = 0.0;
            }
            if var32 < 0.0 {
                var32 = 0.0;
            }
            let var21 = (var26 * 255.0) as i32;
            let var22 = (var29 * 255.0) as i32;
            let var23 = (var32 * 255.0) as i32;
            *px = 255u32 << 24 | (var21 as u32) << 16 | (var22 as u32) << 8 | var23 as u32;
        }
        pixels
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsb_matches_java() {
        // Color.getHSBColor(0.62222224F - t / 3 * 0.05F, 0.5F + t / 3 * 0.1F, 1.0F).getRGB() run on JDK 8
        for (t, c) in [(0.8, 0x79a7ff), (0.5, 0x7ba5ff), (0.2, 0x7ea3ff), (0.05, 0x7fa2ff), (2.0, 0x6fb2ff), (0.95, 0x77a8ff), (0.25, 0x7da3ff), (0.7, 0x7aa6ff), (1.2, 0x75abff), (0.0, 0x80a1ff)] {
            assert_eq!(biome_sky_color(t, 0) & 0xFFFFFF, c, "temperature {t}");
        }
        assert_eq!(hsb_to_rgb(0.0, 0.0, 1.0) & 0xFFFFFF, 0xFFFFFF);
    }

    /// WG-E2: no band = vanilla's sky and fog bit for bit; a band moves them towards its colour by its weight; the fade takes a second each way.
    #[test]
    fn a_band_sky_fades_in_and_out_and_leaves_vanilla_alone() {
        let vanilla = SkyEnv { day_time: 6000, ..Default::default() };
        let rgb = BandSky::rgb_of(0x0A0A14);
        let full = SkyEnv { band: Some(BandSky { rgb, fog: rgb, weight: 1.0 }), ..vanilla };
        let half = SkyEnv { band: Some(BandSky { rgb, fog: rgb, weight: 0.5 }), ..vanilla };
        let gone = SkyEnv { band: Some(BandSky { rgb, fog: rgb, weight: 0.0 }), ..vanilla };
        assert_eq!(gone.sky_color(0.0), vanilla.sky_color(0.0));
        assert_eq!(gone.fog_color(0.0), vanilla.fog_color(0.0));
        assert!(full.sky_color(0.0)[0] < 0.1 && full.fog_color(0.0)[2] < 0.1, "a deep cavern is dark");
        let (v, h, f) = (vanilla.sky_color(0.0)[2], half.sky_color(0.0)[2], full.sky_color(0.0)[2]);
        assert!(f < h && h < v);
        // the Nether never reads it
        assert_eq!(SkyEnv { dimension: -1, ..full }.fog_color(0.0), SkyEnv { dimension: -1, ..vanilla }.fog_color(0.0));
        // the fade: 20 ticks in, 20 ticks out
        let mut s = None;
        for _ in 0..25 {
            s = BandSky::step(s, Some((rgb, rgb)));
        }
        assert_eq!(s.map(|b| b.weight), Some(1.0));
        for _ in 0..19 {
            s = BandSky::step(s, None);
        }
        assert!(s.is_some_and(|b| b.weight > 0.0 && b.weight < 0.1));
        assert_eq!(BandSky::step(BandSky::step(s, None), None), None);
        assert_eq!(BandSky::step(None, None), None);
    }

    /// ATM-3: the Simple fog tier's tint moves the fog and sky colour towards the haze, dimmed by the time of day like the rest; no tint = vanilla.
    #[test]
    fn the_atmosphere_tint_follows_the_day_and_leaves_vanilla_alone() {
        let day = SkyEnv { day_time: 6000, ..Default::default() };
        let night = SkyEnv { day_time: 18000, ..Default::default() };
        let haze = [0.2, 0.8, 0.2];
        let tint = |e: SkyEnv, fog_mix: f32, sky_tint: f32| SkyEnv { atmos: Some(AtmosSky { color: haze, fog_mix, sky_tint }), ..e };
        // nothing asked: the very same colours
        assert_eq!(tint(day, 0.0, 0.0).sky_color(0.0), day.sky_color(0.0));
        assert_eq!(tint(day, 0.0, 0.0).fog_color(0.0), day.fog_color(0.0));
        // a full tint: the fog is the haze, dimmed by the daylight; at night it is dark, not a bright haze
        let f = tint(day, 1.0, 0.0).fog_color(0.0);
        assert!(f[1] > f[0] * 3.0 && f[1] > 0.7, "{f:?}");
        assert_eq!(tint(day, 0.0, 1.0).fog_color(0.0), day.fog_color(0.0), "the sky tint is the sky's");
        let n = tint(night, 1.0, 1.0);
        assert!(n.fog_color(0.0)[1] < 0.2 && n.sky_color(0.0)[1] < 0.2, "{:?} {:?}", n.fog_color(0.0), n.sky_color(0.0));
        // half way is between
        let (v, h, t) = (day.sky_color(0.0)[0], tint(day, 0.0, 0.5).sky_color(0.0)[0], tint(day, 0.0, 1.0).sky_color(0.0)[0]);
        assert!(t < h && h < v, "{t} {h} {v}");
    }

    /// WG-F4: a biome's fog colour is its own, apart from the sky's.
    #[test]
    fn the_fog_of_a_biome_has_its_own_colour() {
        let vanilla = SkyEnv { day_time: 6000, ..Default::default() };
        let (sky, fog) = (BandSky::rgb_of(0x0000FF), BandSky::rgb_of(0xFF0000));
        let env = SkyEnv { band: Some(BandSky { rgb: sky, fog, weight: 1.0 }), ..vanilla };
        let (s, f) = (env.sky_color(0.0), env.fog_color(0.0));
        assert!(s[2] > 0.9 * 0.99 && s[0] < 0.01, "the sky is the sky colour: {s:?}");
        assert!(f[0] > 0.9 && f[2] < 0.1, "the fog is the fog colour: {f:?}");
        // with the fog colour equal to the sky colour, both read the same base
        let same = SkyEnv { band: Some(BandSky { rgb: sky, fog: sky, weight: 1.0 }), ..vanilla };
        assert!(same.fog_color(0.0)[2] > 0.9 && same.fog_color(0.0)[0] < 0.1);
    }

    /// WG-F4: a custom surface biome gives the camera its sky and fog colours; a vanilla column gives none; a band cell wins over the column.
    #[test]
    fn a_custom_column_biome_gives_the_camera_its_sky_and_fog() {
        let _lock = mc_core::client_bands::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let def = |sky, fog| mc_core::client_bands::ClientBand { biome: mc_core::biome::Biome::get(1), grass: 0, foliage: 0, water: 0, sky, fog };
        mc_core::client_bands::set(vec![(60, def(0x102030, 0x405060))]);
        let mut c = mc_core::chunk::Chunk::empty(0, 0);
        assert_eq!(target_at(&c, 3, 70, 5), None, "a vanilla column: vanilla's sky");
        c.biomes[5 << 4 | 3] = 60;
        let (sky, fog) = target_at(&c, 3, 70, 5).expect("the custom column biome");
        assert_eq!((sky, fog), (BandSky::rgb_of(0x102030), BandSky::rgb_of(0x405060)));
        assert_ne!(sky, fog, "the fog has a colour of its own");
        c.biomes[5 << 4 | 3] = 201;
        assert_eq!(target_at(&c, 3, 70, 5), None, "an id nobody defined: vanilla's sky");
        mc_core::client_bands::set(Vec::new());
        c.biomes[5 << 4 | 3] = 60;
        assert_eq!(target_at(&c, 3, 70, 5), None, "no definitions: nothing to read");
    }

    #[test]
    fn noon_time_of_day() {
        let e = SkyEnv { day_time: 6000, ..Default::default() };
        assert_eq!(e.time_of_day(0.0), 0.0);
        assert_eq!(e.ambient_light(1.0), 1.0);
    }
}
