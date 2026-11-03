//! The plateau (mesa) layer (WG-PRESETS-A, `docs/extensions/worldgen/PRESETS-2.md` 3.7): lifts the ground into a flat tableland with stepped flanks.
//!
//! The profile is a function of the **interior distance** (blocks inside the biome, see `CurveSource::Interior`): from the edge of the biome inwards
//! the ground climbs the `steps` (a riser of `height` blocks, then a flat tread, outside in), then one tall wall of whatever is left of the `level`,
//! then the flat top. `cliff_sharpness` says how much of each step is tread (0.9 = sheer risers). The top level is drawn per place from `level` by a
//! smooth noise (`scale`), so neighbouring mesas differ. `erosion` cuts narrow canyons into the top (a ridged noise, `amplitude` blocks deep).
//! Everything is a pure function of the position: the layer compiles into the ordinary node graph (see `layers.rs`).

use crate::shaping::{CurvePoint, NoiseTerm};
use serde::{Deserialize, Serialize};

/// The most steps of a plateau.
pub const MAX_PLATEAU_STEPS: usize = 6;
/// The widest the lower terraces may be together (blocks): the interior distance cap stays small.
pub const MAX_PLATEAU_WIDTH: f32 = 200.0;
/// The width of the main wall (blocks, riser and the start of the top).
pub const WALL_WIDTH: f32 = 14.0;

fn d_sharp() -> f32 {
    0.85
}
fn d_scale() -> f32 {
    640.0
}

/// One lower terrace: a riser of `height` blocks, then a tread; together `width` blocks of interior distance.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlateauStep {
    pub height: f32,
    pub width: f32,
}

/// The plateau layer's settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlateauSpec {
    /// The height of the flat top above the biome's base ground (blocks), lowest and highest.
    pub level: [f32; 2],
    /// The lower terraces, outside in.
    pub steps: Vec<PlateauStep>,
    /// 0 = a ramp, 1 = sheer risers (0..=1): the share of each step that is tread.
    #[serde(default = "d_sharp")]
    pub cliff_sharpness: f32,
    /// Wavelength (blocks) of the noise that picks the top level between the two ends of `level`.
    #[serde(default = "d_scale")]
    pub scale: f32,
    /// Canyons cut into the top and the wall: a ridged noise, `amplitude` blocks deep.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub erosion: Option<NoiseTerm>,
}

impl Default for PlateauSpec {
    fn default() -> Self {
        Self {
            level: [38.0, 58.0],
            steps: vec![PlateauStep { height: 6.0, width: 10.0 }, PlateauStep { height: 5.0, width: 8.0 }, PlateauStep { height: 8.0, width: 14.0 }],
            cliff_sharpness: d_sharp(),
            scale: d_scale(),
            erosion: Some(NoiseTerm::new(320.0, 18.0, 2)),
        }
    }
}

/// The curves of a plateau: the lower terraces in blocks (`a`), the main wall as 0..1 (`b`), the total height of the terraces and the interior
/// distance cap that covers the whole profile.
pub struct PlateauCurves {
    pub a: Vec<CurvePoint>,
    pub b: Vec<CurvePoint>,
    pub steps_sum: f32,
    pub cap: f32,
}

impl PlateauSpec {
    pub fn steps_sum(&self) -> f32 {
        self.steps.iter().map(|s| s.height).sum()
    }

    pub fn steps_width(&self) -> f32 {
        self.steps.iter().map(|s| s.width).sum()
    }

    pub fn curves(&self) -> PlateauCurves {
        let tread = self.cliff_sharpness.clamp(0.0, 1.0);
        let pt = |at: f32, offset: f32| CurvePoint { at, offset };
        let (mut a, mut x, mut acc) = (vec![pt(0.0, 0.0)], 0.0f32, 0.0f32);
        for s in &self.steps {
            let rise = (s.width * (1.0 - tread)).clamp(1.0, s.width.max(1.0));
            a.push(pt(x + rise, acc + s.height));
            if s.width > rise {
                a.push(pt(x + s.width, acc + s.height));
            }
            x += s.width;
            acc += s.height;
        }
        let rise = (WALL_WIDTH * (1.0 - tread)).clamp(2.0, WALL_WIDTH);
        let b = vec![pt(x, 0.0), pt(x + rise, 1.0)];
        PlateauCurves { a, b, steps_sum: acc, cap: x + WALL_WIDTH + 2.0 }
    }

    /// The problems of the spec as `(path, message)`; `p` is the path of the layer kind.
    pub fn problems(&self, p: &str) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut put = |path: String, m: String| out.push((path, m));
        let fin = |v: f32, lo: f32, hi: f32| v.is_finite() && v >= lo && v <= hi;
        for (j, v) in self.level.iter().enumerate() {
            if !fin(*v, 8.0, 400.0) {
                put(format!("{p}.level[{j}]"), format!("the top level must be between 8 and 400 blocks above the base ground (got {v})"));
            }
        }
        if self.level[0] > self.level[1] {
            put(format!("{p}.level"), format!("the lowest level ({}) must not be above the highest ({})", self.level[0], self.level[1]));
        }
        if self.steps.len() > MAX_PLATEAU_STEPS {
            put(format!("{p}.steps"), format!("at most {MAX_PLATEAU_STEPS} steps"));
        }
        for (j, s) in self.steps.iter().enumerate() {
            if !fin(s.height, 1.0, 100.0) {
                put(format!("{p}.steps[{j}].height"), format!("a step must be between 1 and 100 blocks high (got {})", s.height));
            }
            if !fin(s.width, 2.0, 100.0) {
                put(format!("{p}.steps[{j}].width"), format!("a step must be between 2 and 100 blocks wide (got {})", s.width));
            }
        }
        if self.steps_width() > MAX_PLATEAU_WIDTH {
            put(format!("{p}.steps"), format!("the steps may be {MAX_PLATEAU_WIDTH} blocks wide together (got {})", self.steps_width()));
        }
        if self.level[0].is_finite() && self.level[0] < self.steps_sum() + 4.0 {
            put(format!("{p}.level[0]"), format!("the lowest top level ({}) must be at least 4 blocks above the steps together ({})", self.level[0], self.steps_sum()));
        }
        if !fin(self.cliff_sharpness, 0.0, 1.0) {
            put(format!("{p}.cliff_sharpness"), format!("the sharpness must be between 0 and 1 (got {})", self.cliff_sharpness));
        }
        if !fin(self.scale, 64.0, 4096.0) {
            put(format!("{p}.scale"), format!("the level wavelength must be between 64 and 4096 blocks (got {})", self.scale));
        }
        if let Some(e) = &self.erosion {
            if !fin(e.scale, 16.0, 4096.0) {
                put(format!("{p}.erosion.scale"), format!("the canyon wavelength must be between 16 and 4096 blocks (got {})", e.scale));
            }
            if !fin(e.amplitude, 0.0, 200.0) {
                put(format!("{p}.erosion.amplitude"), format!("the canyon depth must be between 0 and 200 blocks (got {})", e.amplitude));
            }
            if !(1..=6).contains(&e.octaves) {
                put(format!("{p}.erosion.octaves"), format!("the canyon detail must be between 1 and 6 octaves (got {})", e.octaves));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_plateau_is_valid_and_its_curves_climb() {
        let s = PlateauSpec::default();
        assert!(s.problems("k").is_empty(), "{:?}", s.problems("k"));
        let c = s.curves();
        assert_eq!(c.steps_sum, 19.0);
        assert!(c.a.windows(2).all(|w| w[0].at <= w[1].at && w[0].offset <= w[1].offset));
        assert_eq!(c.a.last().unwrap().offset, 19.0);
        assert_eq!(c.b[0].offset, 0.0);
        assert_eq!(c.b[1].offset, 1.0);
        assert!(c.cap > 32.0 && c.cap < 64.0, "{}", c.cap);
    }

    #[test]
    fn bad_numbers_are_named() {
        let s = PlateauSpec { level: [10.0, 5.0], ..PlateauSpec::default() };
        assert!(!s.problems("k").is_empty());
        let s = PlateauSpec { level: [20.0, 30.0], ..PlateauSpec::default() };
        assert!(s.problems("k").iter().any(|(p, _)| p == "k.level[0]"));
    }
}
