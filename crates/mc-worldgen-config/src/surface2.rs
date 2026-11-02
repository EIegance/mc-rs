//! Surface rules v2, rock strata and distance conditions (world gen presets 2, WG-SURF2; plan sections 3.2 and 3.4).
//!
//! Every type here is optional and sits on a surface rule (`SurfaceRule`) or on a custom biome (`strata`); while absent it leaves the document
//! and the content hash, and the generator runs its old code. Heights are blocks, distances are blocks on the ground plane.

use crate::shaping::NoiseTerm;
use serde::{Deserialize, Serialize};

/// The most strata one biome may have.
pub const MAX_STRATA: usize = 4;
/// The most bands one stratum may have.
pub const MAX_STRATA_BANDS: usize = 16;
/// The thickest band (blocks).
pub const MAX_BAND_THICKNESS: i32 = 32;
/// The widest distance a condition may name (blocks).
pub const MAX_DISTANCE: f32 = 512.0;

pub(crate) fn is_false(b: &bool) -> bool {
    !*b
}

pub(crate) fn is_zero_u8(v: &u8) -> bool {
    *v == 0
}

pub(crate) fn is_zero_f32(v: &f32) -> bool {
    *v == 0.0
}

/// The set of biomes a distance field measures the way to (3.2). Measured on the noise-biome grid (cells of 4 blocks), exact Euclidean, then
/// interpolated to the block; a column that is itself in the set has distance 0.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DistanceTarget {
    /// Ocean (0) and deep ocean (24).
    Ocean,
    /// Everything that is neither ocean nor river.
    Land,
    /// River (7) and frozen river (11).
    River,
    /// An explicit list of biome ids (0..=255).
    Ids(Vec<i32>),
}

impl DistanceTarget {
    /// Which biome ids (index 0..=255) belong to the set.
    pub fn members(&self) -> [bool; 256] {
        let mut m = [false; 256];
        match self {
            DistanceTarget::Ocean => {
                m[0] = true;
                m[24] = true;
            }
            DistanceTarget::River => {
                m[7] = true;
                m[11] = true;
            }
            DistanceTarget::Land => {
                m.fill(true);
                for id in [0, 24, 7, 11] {
                    m[id] = false;
                }
            }
            DistanceTarget::Ids(ids) => {
                for &id in ids {
                    if (0..256).contains(&id) {
                        m[id as usize] = true;
                    }
                }
            }
        }
        m
    }
}

/// A distance range (blocks, inclusive); an open end is unbounded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DistRange {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f32>,
}

impl DistRange {
    /// The cap a distance field needs so that this range can be judged: just above the largest number the range names.
    pub fn cap(&self) -> f32 {
        self.max.or(self.min).unwrap_or(0.0).max(0.0) + 4.0
    }

    pub fn holds(&self, d: f32) -> bool {
        !(self.min.is_some_and(|m| d < m) || self.max.is_some_and(|m| d > m))
    }
}

/// A condition on the distance to a biome set (any set; `SurfaceRule::ocean_distance` is the ocean shorthand).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DistanceCond {
    pub to: DistanceTarget,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f32>,
}

impl DistanceCond {
    pub fn range(&self) -> DistRange {
        DistRange { min: self.min, max: self.max }
    }
}

/// The block a rule places on the sea floor (where its surface block lies under the water: vanilla puts the filler there).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnderWater {
    pub block: i32,
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub meta: u8,
}

/// One band of a stratum: `thickness` blocks of `block:meta`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StrataBand {
    pub block: i32,
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub meta: u8,
    pub thickness: i32,
}

impl StrataBand {
    pub fn new(block: i32, meta: u8, thickness: i32) -> Self {
        Self { block, meta, thickness }
    }
}

/// Rock strata of a custom biome: the stone (1) of its columns between `min_y` and `max_y` is replaced by the repeating list of bands. The
/// pattern is shifted by `tilt` blocks per 100 blocks along x (`tilt_z` along z) and by a wobble noise, so the layers lean and wave; `shuffle`
/// gives each world its own band order (a hash of the world seed, never the generator `Random`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Strata {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_y: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_y: Option<i32>,
    pub bands: Vec<StrataBand>,
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub tilt: f32,
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub tilt_z: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wobble: Option<NoiseTerm>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub shuffle: bool,
}

impl Strata {
    pub fn new(bands: Vec<StrataBand>) -> Self {
        Self { min_y: None, max_y: None, bands, tilt: 0.0, tilt_z: 0.0, wobble: None, shuffle: false }
    }

    /// Whether any band names a block metadata.
    pub fn uses_meta(&self) -> bool {
        self.bands.iter().any(|b| b.meta != 0)
    }

    /// The blocks of one period.
    pub fn period(&self) -> i32 {
        self.bands.iter().map(|b| b.thickness.max(1)).sum()
    }
}
