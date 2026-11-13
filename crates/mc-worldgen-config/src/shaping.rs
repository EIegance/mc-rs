//! The shaping toolkit of a custom biome (world gen project, WG-F2): extra density terms, a wide biome blend kernel and surface rules.
//!
//! Everything here is optional and lives on a [`BandBiome`](crate::BandBiome) (`shaping`, `surface_rules`); a biome without them shapes the
//! land exactly as WG-F1 did, and a config without them hashes as before (the keys leave the document while they are absent / empty).
//!
//! Units: heights and amplitudes are in blocks, `scale` is the wavelength of the largest feature of a noise in blocks, a slope is blocks
//! of height per block of distance. Noise values are normalised to about -1..1.

use serde::{Deserialize, Serialize};

/// The most points a height curve may have.
pub const MAX_CURVE_POINTS: usize = 16;
/// The most surface rules one biome may have.
pub const MAX_SURFACE_RULES: usize = 16;
/// The widest influence radius of a biome (blocks).
pub const MAX_BLEND_RADIUS: i32 = 64;
/// The most biomes of one config that may carry shaping (a fixed slot table in the generator).
pub const MAX_SHAPED_BIOMES: usize = 24;

/// A fractal noise over the ground plane: `scale` is the wavelength of the largest octave, each further octave halves it.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct NoiseTerm {
    /// Wavelength of the largest feature (blocks, 16..=4096).
    pub scale: f32,
    /// How much the term moves the ground at full strength (blocks, -512..=512).
    pub amplitude: f32,
    /// Octaves (1..=6).
    pub octaves: i32,
}

impl NoiseTerm {
    pub fn new(scale: f32, amplitude: f32, octaves: i32) -> Self {
        Self { scale, amplitude, octaves }
    }
}

/// What a [`HeightCurve`] reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CurveInput {
    /// A noise (-1..1 over the ground plane, `scale` / `octaves` of the curve): input -> how many blocks the ground moves.
    Noise,
    /// The height itself: input = y (blocks) -> how many blocks the world is shifted up at that y before the terrain is shaped, so a steep
    /// part of the curve stretches that layer of the terrain and a flat part compresses it. Slopes of the curve must stay under 1.
    Y,
}

/// One point of a height curve: `at` is the input (noise -1..1, or y in blocks), `offset` the output (blocks).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CurvePoint {
    pub at: f32,
    pub offset: f32,
}

/// A curve through its points (sorted by `at`; flat beyond the first and last point): piecewise linear, or with `smooth` a monotone cubic
/// (WG-T1, Fritsch-Carlson / PCHIP tangents: it never overshoots the points, so a rising run stays rising).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct HeightCurve {
    pub input: CurveInput,
    /// For a noise input: the wavelength of the largest octave (blocks, 16..=4096). Ignored for a y input.
    pub scale: f32,
    /// For a noise input: octaves (1..=6). Ignored for a y input.
    pub octaves: i32,
    pub points: Vec<CurvePoint>,
    /// WG-T1: join the points with a monotone cubic instead of straight lines. Left out of the document (and the hash) while false.
    #[serde(default, skip_serializing_if = "is_false")]
    pub smooth: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// Slope of the segment `j..j+1` of a point list (blocks of output per unit of input; 0 for a zero-width segment).
fn secant(p: &[CurvePoint], j: usize) -> f64 {
    let w = (p[j + 1].at - p[j].at) as f64;
    if w <= 0.0 {
        0.0
    } else {
        (p[j + 1].offset - p[j].offset) as f64 / w
    }
}

/// The tangent of the monotone cubic at point `k`: the end points take the slope of their segment, an inner point the weighted harmonic
/// mean of the two neighbouring slopes (0 at a turning point), which keeps every segment inside the Fritsch-Carlson monotone region.
fn tangent(p: &[CurvePoint], k: usize) -> f64 {
    let n = p.len();
    if n < 2 {
        return 0.0;
    }
    if k == 0 {
        return secant(p, 0);
    }
    if k == n - 1 {
        return secant(p, n - 2);
    }
    let (d0, d1) = (secant(p, k - 1), secant(p, k));
    if d0 * d1 <= 0.0 {
        return 0.0;
    }
    let (h0, h1) = ((p[k].at - p[k - 1].at) as f64, (p[k + 1].at - p[k].at) as f64);
    let (w1, w2) = (2.0 * h1 + h0, h1 + 2.0 * h0);
    (w1 + w2) / (w1 / d0 + w2 / d1)
}

/// The value of a point list at `x` (flat beyond the ends; 0 without points); `smooth` = monotone cubic between the points.
pub fn eval_points(p: &[CurvePoint], smooth: bool, x: f64) -> f64 {
    let (Some(first), Some(last)) = (p.first(), p.last()) else { return 0.0 };
    if x <= first.at as f64 {
        return first.offset as f64;
    }
    if x >= last.at as f64 {
        return last.offset as f64;
    }
    for (i, w) in p.windows(2).enumerate() {
        let (a, b) = (w[0], w[1]);
        if x <= b.at as f64 {
            let span = (b.at - a.at) as f64;
            if span <= 0.0 {
                return b.offset as f64;
            }
            let t = (x - a.at as f64) / span;
            if !smooth {
                return a.offset as f64 + (b.offset as f64 - a.offset as f64) * t;
            }
            let (ma, mb) = (tangent(p, i), tangent(p, i + 1));
            let (t2, t3) = (t * t, t * t * t);
            return (2.0 * t3 - 3.0 * t2 + 1.0) * a.offset as f64 + (t3 - 2.0 * t2 + t) * span * ma + (-2.0 * t3 + 3.0 * t2) * b.offset as f64 + (t3 - t2) * span * mb;
        }
    }
    last.offset as f64
}

impl HeightCurve {
    /// The curve's value at `x` (flat beyond the ends; 0 without points).
    pub fn eval(&self, x: f64) -> f64 {
        eval_points(&self.points, self.smooth, x)
    }

    /// The steepest rise (largest derivative) of segment `i..i+1`: the slope of the line, or the exact maximum of the cubic's derivative (a
    /// quadratic, so its end values and its vertex).
    pub fn segment_max_slope(&self, i: usize) -> f64 {
        let p = &self.points;
        if i + 1 >= p.len() {
            return 0.0;
        }
        let d = secant(p, i);
        if !self.smooth {
            return d;
        }
        let (ma, mb) = (tangent(p, i), tangent(p, i + 1));
        // derivative in t: a t^2 + b t + c
        let (a, b, c) = (3.0 * ma + 3.0 * mb - 6.0 * d, 6.0 * d - 4.0 * ma - 2.0 * mb, ma);
        let mut best = c.max(a + b + c);
        if a < 0.0 {
            let t = -b / (2.0 * a);
            if t > 0.0 && t < 1.0 {
                best = best.max(a * t * t + b * t + c);
            }
        }
        best
    }
}

/// Terraces: the ground is snapped to steps of `step` blocks.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Terraces {
    /// Height of one step (blocks, 2..=64).
    pub step: f32,
    /// 0 = flat treads and sheer risers, 1 = no terracing left (0..=1). Also how much of the terrain's own noise survives on the treads.
    pub smoothness: f32,
}

/// Cliffs: along the contour lines of a noise the ground steps by `height` blocks. Where the noise (remapped to 0..1) crosses `threshold` the
/// ground rises over a short distance, so the land is two levels with a cliff between them; the sharper, the steeper the step.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Cliffs {
    /// Wavelength of the largest feature of the cliff noise (blocks, 16..=4096).
    pub scale: f32,
    /// How high the step is (blocks, -256..=256).
    pub height: f32,
    /// The noise level (0..1) where the cliff lies; 0.5 = half the land is on each level.
    pub threshold: f32,
    /// 0 = a gentle slope, 1 = a sheer face (0..=1).
    pub sharpness: f32,
}

/// The widest interior distance (blocks) a rise may name; the per-world cap of the distance field is the largest `full` of the biomes.
pub const MAX_INTERIOR: f32 = 512.0;

/// How a rise eases in between its start and full distance (WG-INTERIOR).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Easing {
    Linear,
    #[default]
    Smoothstep,
    EaseIn,
    EaseOut,
    EaseInOut,
    Exponential,
    /// The rise's own `curve` (points `at` 0..1 -> `offset` 0..1).
    Custom,
}

impl Easing {
    pub const ALL: [Easing; 7] = [Easing::Linear, Easing::Smoothstep, Easing::EaseIn, Easing::EaseOut, Easing::EaseInOut, Easing::Exponential, Easing::Custom];
}

/// The crags of a mountain: a ridged or billow noise whose amplitude grows with the rise factor, so the summit is rougher than the flanks.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SummitNoise {
    /// `true` = ridged crests (`(1 - |n|)^2`), `false` = billow humps (`|n|`).
    pub ridged: bool,
    /// Wavelength of the largest feature (blocks, 16..=4096).
    pub scale: f32,
    /// Blocks at full rise (-512..=512).
    pub amplitude: f32,
    /// Octaves (1..=6).
    pub octaves: i32,
}

/// Interior rise (WG-INTERIOR): the further inside its biome a column lies (distance in blocks to the nearest column of another biome), the
/// more the ground is lifted: nothing up to `start`, the full `height` from `full` on, `easing` between. Only the columns of the biome itself
/// rise, and the rise is 0 at its edges, so a small patch stays a valley while a big one grows a mountain.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct InteriorRise {
    /// The interior distance where the rise begins (blocks, 0..=512).
    pub start: f32,
    /// The interior distance of the full rise (blocks, above `start` by at least 4, at most 512).
    pub full: f32,
    /// How far the ground is lifted at full rise (blocks above the biome's own height, -512..=512).
    pub height: f32,
    #[serde(default)]
    pub easing: Easing,
    /// The custom easing: points `at` (0..1 of the way from `start` to `full`) -> `offset` (0..1 of the height). Used with `Easing::Custom`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub curve: Vec<CurvePoint>,
    /// Crags that grow with the rise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summit: Option<SummitNoise>,
    /// 0..=1: keeps the flanks lower and the last stretch steeper (the rise factor to the power `1 + 3 * sharpness`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sharpness: Option<f32>,
}

impl InteriorRise {
    pub fn new(start: f32, full: f32, height: f32) -> Self {
        Self { start, full, height, easing: Easing::Smoothstep, curve: Vec::new(), summit: None, sharpness: None }
    }

    /// The eased part (0..1) of a rise at interior distance `d` (blocks), before the sharpness.
    pub fn eased(&self, d: f64) -> f64 {
        let span = (self.full - self.start) as f64;
        let t = if span <= 0.0 { f64::from(d >= self.start as f64) } else { ((d - self.start as f64) / span).clamp(0.0, 1.0) };
        match self.easing {
            Easing::Linear => t,
            Easing::Smoothstep => t * t * (3.0 - 2.0 * t),
            Easing::EaseIn => t * t,
            Easing::EaseOut => 1.0 - (1.0 - t) * (1.0 - t),
            Easing::EaseInOut => {
                if t < 0.5 {
                    4.0 * t * t * t
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
                }
            }
            Easing::Exponential => (mc_jvm::det_math::exp(5.0 * t) - 1.0) / (mc_jvm::det_math::exp(5.0) - 1.0),
            Easing::Custom => {
                if t <= 0.0 {
                    0.0
                } else if t >= 1.0 {
                    1.0
                } else {
                    HeightCurve { input: CurveInput::Noise, scale: 0.0, octaves: 0, points: self.curve.clone(), smooth: false }.eval(t).clamp(0.0, 1.0)
                }
            }
        }
    }

    /// The rise factor (0..1) at interior distance `d`: eased, then sharpened.
    pub fn factor(&self, d: f64) -> f64 {
        let f = self.eased(d);
        match self.sharpness {
            Some(s) if s > 0.0 => mc_jvm::det_math::powf(f, 1.0 + 3.0 * s as f64),
            _ => f,
        }
    }
}

/// The shaping of one custom biome. Every part is optional; an absent part leaves the terrain as the biome's height and variation make it.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct BiomeShaping {
    /// Ridged noise: sharp crests (`1 - |n|` squared, 0..1) times the amplitude.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ridged: Option<NoiseTerm>,
    /// Billow noise: rounded humps (`|n|`, 0..1) times the amplitude.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub billow: Option<NoiseTerm>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height_curve: Option<HeightCurve>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terraces: Option<Terraces>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cliffs: Option<Cliffs>,
    /// Overhang amount (0..=2): how much stronger the terrain's positive 3D noise is, so ledges and arches grow. 0 = vanilla.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overhang: Option<f32>,
    /// The height (y, blocks) the biome's peaks reach: the terrain above the sea level is stretched until a rough column's crests are there.
    /// At most the config's `terrain.max_height`. Absent = the natural height.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peak_height: Option<i32>,
    /// The influence radius of the biome in blocks (9..=64): the height blend round its edges uses a kernel this wide instead of the
    /// vanilla +-8 blocks. Absent / 0 = the vanilla kernel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blend_radius: Option<i32>,
    /// Interior rise (WG-INTERIOR): the ground rises the deeper a column lies inside the biome.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interior_rise: Option<InteriorRise>,
}

impl BiomeShaping {
    /// Whether any term changes the density (everything but the blend radius).
    pub fn has_terms(&self) -> bool {
        self.ridged.is_some()
            || self.billow.is_some()
            || self.height_curve.is_some()
            || self.terraces.is_some()
            || self.cliffs.is_some()
            || self.overhang.is_some_and(|o| o > 0.0)
            || self.peak_height.is_some()
            || self.interior_rise.is_some()
    }
}

/// A noise condition of a surface rule: `noise (-1..1, `octaves` octaves of wavelength `scale`) >= threshold` (`above`) or `< threshold`.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RuleNoise {
    pub scale: f32,
    pub octaves: i32,
    pub threshold: f32,
    pub above: bool,
}

/// One surface rule of a biome: when every condition it names holds for a column, the column's top and filler blocks are the rule's. The
/// first rule of the list that holds wins; none = the biome's own blocks.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SurfaceRule {
    pub top: i32,
    pub filler: i32,
    /// Altitude of the surface block (y, inclusive).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_y: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_y: Option<i32>,
    /// Slope of the ground at the column: the larger height difference to its neighbours, blocks per block (inclusive).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_slope: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_slope: Option<f32>,
    /// Depth of the surface block under the sea level (0 on land, `sea_level - y` below it; inclusive).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_depth: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_depth: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub noise: Option<RuleNoise>,
    /// WG-SURF2: the metadata of the top block (0..=15; stained clay colour ...). Absent = 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_meta: Option<u8>,
    /// WG-SURF2: the metadata of the filler blocks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filler_meta: Option<u8>,
    /// WG-SURF2: how many filler blocks lie under the top (1..=32) instead of the natural depth of the column.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<i32>,
    /// WG-SURF2: a noise that wobbles `min_y` / `max_y` (the altitude test uses `y - noise * amplitude`), so a snow line is ragged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y_jitter: Option<NoiseTerm>,
    /// WG-SURF2: a blend band (blocks, 1..=64) round `min_y` / `max_y` instead of a hard line. Across the band (centred on the threshold, after
    /// `y_jitter`) the chance that the rule holds in a column ramps linearly from 0 to 1; each column draws its own number from a hash of the
    /// world seed and its coordinates, so the rule and the next one dither into each other (grass, stone, snow, ice ...). Absent = a hard line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y_blend: Option<f32>,
    /// WG-SURF2: distance to the ocean (blocks on the ground, 0 on its shore; see `DistanceTarget::Ocean`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ocean_distance: Option<crate::surface2::DistRange>,
    /// WG-SURF2: distance to any biome set (ocean, land, river, an id list).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distance: Option<crate::surface2::DistanceCond>,
    /// WG-SURF2: put a snow layer (78) on the surface block.
    #[serde(default, skip_serializing_if = "crate::surface2::is_false")]
    pub snow_layer: bool,
    /// WG-SURF2: the block of the sea floor under water (vanilla: the filler).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub under_water: Option<crate::surface2::UnderWater>,
}

impl SurfaceRule {
    pub fn new(top: i32, filler: i32) -> Self {
        Self {
            top,
            filler,
            min_y: None,
            max_y: None,
            min_slope: None,
            max_slope: None,
            min_depth: None,
            max_depth: None,
            noise: None,
            top_meta: None,
            filler_meta: None,
            depth: None,
            y_jitter: None,
            y_blend: None,
            ocean_distance: None,
            distance: None,
            snow_layer: false,
            under_water: None,
        }
    }

    /// Whether the rule reads a distance field.
    pub fn needs_distance(&self) -> bool {
        self.ocean_distance.is_some() || self.distance.is_some()
    }

    /// Whether the rule places block metadata.
    pub fn uses_meta(&self) -> bool {
        self.top_meta.is_some_and(|m| m != 0) || self.filler_meta.is_some_and(|m| m != 0) || self.under_water.is_some_and(|u| u.meta != 0)
    }

    /// Whether the rule reads the slope of the ground.
    pub fn needs_slope(&self) -> bool {
        self.min_slope.is_some() || self.max_slope.is_some()
    }
}
