//! Regions, shore variants and river handling (world gen presets 2, WG-REGION; plan `docs/extensions/worldgen/PRESETS-2.md` 3.1 and 3.3).
//!
//! * **Regions** ([`RegionDef`]): rare multi-biome areas of the world. One candidate per `spacing` lattice cell (placed by a pure SplitMix64 hash of
//!   the seed, the region's index and the cell), accepted with `chance`; the candidate lies wholly inside its cell, so a column belongs to at most one
//!   candidate per definition. Inside the footprint the biome map is replaced by the region's interior layout ([`RegionInterior`]).
//! * **Shore variants** ([`ShoreVariant`]): along stretches of coast picked by a low-frequency noise, the land within `width` blocks of the ocean
//!   becomes another biome (a cliff coast) instead of the 1-cell vanilla beach.
//! * **Rivers** ([`RiverMode`], [`BiomeRivers`], `RegionDef::rivers`): per biome and per region, the river layer can be left alone (`normal`, vanilla),
//!   kept out (`avoid`), or the terrain shaped round the river (`valley`: a wide gradual valley, `canyon`: a deep narrow gorge).
//!
//! All of it is data: absent / empty keeps the document and its content hash exactly as before. The engine is `mc-core/src/overworld/regions.rs` and
//! `biome_layer.rs`.

use crate::types::Climate;
use serde::{Deserialize, Serialize};

/// The most region definitions in a config.
pub const MAX_REGIONS: usize = 12;
/// The most shore variants.
pub const MAX_SHORE_VARIANTS: usize = 8;
/// The most per-biome river entries.
pub const MAX_BIOME_RIVERS: usize = 32;
/// The lattice spacing range (blocks).
pub const MIN_SPACING: u32 = 1024;
pub const MAX_SPACING: u32 = 16384;
/// The most cells / rings / bands / table rows of an interior.
pub const MAX_INTERIOR_ROWS: usize = 16;
/// The widest valley / canyon (blocks) and the deepest.
pub const MAX_RIVER_WIDTH: f32 = 512.0;
pub const MAX_RIVER_DEPTH: f32 = 64.0;
/// The widest shore variant strip (blocks).
pub const MAX_SHORE_WIDTH: f32 = 256.0;

fn is_false(b: &bool) -> bool {
    !*b
}
fn is_zero_f64(v: &f64) -> bool {
    *v == 0.0
}
fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}
fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}
fn d_spacing() -> u32 {
    4096
}
fn d_chance() -> f64 {
    0.25
}
fn d_radius() -> [f32; 2] {
    [400.0, 700.0]
}
fn d_edge() -> u32 {
    64
}
fn d_one() -> f64 {
    1.0
}
fn d_beta_shift() -> i32 {
    -1
}

/// What the river layer and the terrain do in a biome or region.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiverMode {
    /// Vanilla: the river layer cuts through as it does everywhere.
    #[default]
    Normal,
    /// The river layer does not enter: rivers end at the edge (big mountains are not sliced).
    Avoid,
    /// Rivers are allowed; the ground lowers gradually towards them into a wide valley with banks (no vertical cut).
    Valley,
    /// Rivers are allowed; the ground drops steeply into a deep narrow gorge round them (mesas).
    Canyon,
}

impl RiverMode {
    pub const ALL: [RiverMode; 4] = [RiverMode::Normal, RiverMode::Avoid, RiverMode::Valley, RiverMode::Canyon];

    pub fn name(self) -> &'static str {
        match self {
            RiverMode::Normal => "normal",
            RiverMode::Avoid => "avoid",
            RiverMode::Valley => "valley",
            RiverMode::Canyon => "canyon",
        }
    }

    /// Whether the terrain is shaped round the river (valley, canyon).
    pub fn shapes_terrain(self) -> bool {
        matches!(self, RiverMode::Valley | RiverMode::Canyon)
    }

    /// The default `width` (blocks): the reach of a valley's slope, the wall width of a canyon.
    pub fn default_width(self) -> f32 {
        match self {
            RiverMode::Canyon => 16.0,
            _ => 192.0,
        }
    }

    /// The default `depth`: the height of the valley / gorge floor above the sea level (blocks; a canyon floor lies below the water).
    pub fn default_depth(self) -> f32 {
        match self {
            RiverMode::Canyon => -8.0,
            _ => 2.0,
        }
    }
}

/// A river mode ready to use: the mode and its numbers with the defaults filled in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RiverStyle {
    pub mode: RiverMode,
    pub width: f32,
    pub depth: f32,
}

impl RiverStyle {
    pub fn new(mode: RiverMode, width: Option<f32>, depth: Option<f32>) -> Self {
        Self { mode, width: width.unwrap_or(mode.default_width()), depth: depth.unwrap_or(mode.default_depth()) }
    }
}

/// River handling of one biome (`layers.biome_rivers`): any vanilla id or surface biome of the config. One entry per biome.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BiomeRivers {
    pub biome: i32,
    pub rivers: RiverMode,
    /// Valley: how far (blocks) from the river the ground lowers; canyon: the width of the walls. Absent = the mode's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f32>,
    /// Height of the valley / gorge floor relative to the sea level (blocks). Absent = the mode's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<f32>,
}

impl BiomeRivers {
    pub fn style(&self) -> RiverStyle {
        RiverStyle::new(self.rivers, self.width, self.depth)
    }
}

/// The footprint of a region.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum RegionShape {
    /// A disc.
    #[default]
    Round,
    /// An ellipse whose long axis (`ratio` times the radius, 1..=4) lies along the region's axis angle.
    Ellipse { ratio: f32 },
    /// A disc with a strongly irregular edge (the wobble is at least 0.3).
    Blob,
}

impl RegionShape {
    /// The factor on the radius along the long axis.
    pub fn ratio(self) -> f32 {
        match self {
            RegionShape::Ellipse { ratio } => ratio,
            _ => 1.0,
        }
    }
}

/// The irregular edge: a smooth noise that grows or shrinks the footprint.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wobble {
    /// Wavelength of the edge noise (blocks).
    pub scale: f32,
    /// How much the radius changes (a fraction of it, 0..=0.6).
    pub amount: f32,
}

impl Default for Wobble {
    fn default() -> Self {
        Self { scale: 512.0, amount: 0.25 }
    }
}

/// Where a region may be placed. A candidate that fails any test is dropped (the cell has no region of this kind).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegionAllow {
    /// The share (0..=1) of the 9 probe points (the centre and 8 points at 0.7 of the radius) that must be land. 0 = anywhere, even in the sea.
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub land_fraction_min: f64,
    /// The climate at the centre.
    #[serde(default = "any_climate", skip_serializing_if = "is_any_climate")]
    pub climate: Climate,
    /// No region of this kind within this many blocks of an earlier region (centre distance minus both extents); earlier = lower index.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub not_within: u32,
}

impl Default for RegionAllow {
    fn default() -> Self {
        Self { land_fraction_min: 0.0, climate: Climate::Any, not_within: 0 }
    }
}

fn any_climate() -> Climate {
    Climate::Any
}
fn is_any_climate(c: &Climate) -> bool {
    *c == Climate::Any
}

/// A biome with a weight.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WeightedBiome {
    pub biome: i32,
    #[serde(default = "d_one")]
    pub weight: f64,
}

/// A ring of a [`RegionInterior::Rings`]: the biome from `from` to `to` (0 = the centre, 1 = the edge).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RingBand {
    pub biome: i32,
    pub from: f32,
    pub to: f32,
}

/// A band of a [`RegionInterior::Ridge`]: the biome from `from` to `to` blocks of signed distance from the ridge line (negative = one side).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AxisBand {
    pub biome: i32,
    pub from: f32,
    pub to: f32,
}

/// How the biomes inside a region are laid out.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum RegionInterior {
    /// Jittered Voronoi cells (`cells` points in the region), each a weighted biome.
    Voronoi { cells: u32, biomes: Vec<WeightedBiome> },
    /// Rings by the distance from the centre (a volcano, an oasis); the ring edges wobble by `wobble` (a fraction of the radius).
    Rings {
        rings: Vec<RingBand>,
        #[serde(default, skip_serializing_if = "is_default")]
        wobble: f32,
    },
    /// A range: the footprint is long (`length` blocks drawn from the range) and `radius` wide; the biome is picked by the signed distance from
    /// the ridge line. `taper` (0..=1) makes the ends pointed.
    Ridge {
        length: [f32; 2],
        bands: Vec<AxisBand>,
        #[serde(default, skip_serializing_if = "is_default")]
        taper: f32,
    },
    /// A private biome layer stack seeded by the region: the weighted table, `zooms` enlargements, then the hill rules (parent -> child, 1 in N).
    Stack {
        table: Vec<WeightedBiome>,
        zooms: i32,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        hills: Vec<crate::types::SubBiomeRule>,
    },
    /// WG-BETA-2: the terrain, biomes, caves and population of the region are the Beta 1.7.3 generator's (`mc_core::beta`), its 11 `beta_*` biomes
    /// (ids 40..=50, [`crate::BandBiome::beta_set`]) resolved per block. `y_shift` moves the Beta ground by that many blocks (-1: its sea, water top
    /// y 63, meets ours, water top y 62); `structures` lets the 1.6.4 structures (villages, mineshafts, strongholds) be placed in the region's core
    /// chunks too (Beta had none). Across the `edge` band the density blends into the surrounding 1.6.4 terrain. The region's biome layout in the
    /// 1.6.4 biome map is the parent biome's (the Beta biomes only exist at block resolution).
    Beta {
        #[serde(default = "d_beta_shift")]
        y_shift: i32,
        #[serde(default, skip_serializing_if = "is_false")]
        structures: bool,
    },
}

impl RegionInterior {
    /// Every biome id the interior names.
    pub fn biomes(&self) -> Vec<i32> {
        match self {
            RegionInterior::Voronoi { biomes, .. } => biomes.iter().map(|b| b.biome).collect(),
            RegionInterior::Rings { rings, .. } => rings.iter().map(|b| b.biome).collect(),
            RegionInterior::Ridge { bands, .. } => bands.iter().map(|b| b.biome).collect(),
            RegionInterior::Stack { table, hills, .. } => table.iter().map(|b| b.biome).chain(hills.iter().map(|h| h.biome)).collect(),
            RegionInterior::Beta { .. } => Vec::new(),
        }
    }

    pub fn title(&self) -> &'static str {
        match self {
            RegionInterior::Voronoi { .. } => "Patchwork (Voronoi)",
            RegionInterior::Rings { .. } => "Rings",
            RegionInterior::Ridge { .. } => "Ridge",
            RegionInterior::Stack { .. } => "Layer stack",
            RegionInterior::Beta { .. } => "Beta 1.7.3",
        }
    }

    /// The Beta interior's `(y_shift, structures)`.
    pub fn beta(&self) -> Option<(i32, bool)> {
        match self {
            RegionInterior::Beta { y_shift, structures } => Some((*y_shift, *structures)),
            _ => None,
        }
    }
}

/// A ring of another biome along the edge of a region.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EdgeBiome {
    pub biome: i32,
    /// Width of the ring (blocks, 4..=512).
    pub width: f32,
}

/// One kind of rare region (`layers.regions`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegionDef {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// The lattice cell size (blocks, 1024..=16384): at most one region of this kind per cell.
    #[serde(default = "d_spacing")]
    pub spacing: u32,
    /// The chance (0..=1) that a cell has a candidate. One region per about `spacing^2 / chance` blocks^2 (before the land and climate tests).
    #[serde(default = "d_chance")]
    pub chance: f64,
    /// The radius range (blocks); the value of a region is drawn from it.
    #[serde(default = "d_radius")]
    pub radius: [f32; 2],
    #[serde(default, skip_serializing_if = "is_default")]
    pub shape: RegionShape,
    #[serde(default, skip_serializing_if = "is_default_wobble")]
    pub wobble: Wobble,
    /// The feather of the `inside` field (blocks): it eases from 0 at the edge to 1 this far in.
    #[serde(default = "d_edge")]
    pub edge: u32,
    #[serde(default, skip_serializing_if = "is_default")]
    pub allow: RegionAllow,
    pub interior: RegionInterior,
    /// River handling inside the region (the user's 2026-11-01 request); `normal` = vanilla.
    #[serde(default, skip_serializing_if = "is_default")]
    pub rivers: RiverMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub river_width: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub river_depth: Option<f32>,
    /// A ring of this biome along the edge of the region.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge_biome: Option<EdgeBiome>,
}

fn is_default_wobble(w: &Wobble) -> bool {
    *w == Wobble::default()
}

impl RegionDef {
    pub fn new(name: &str, interior: RegionInterior) -> Self {
        Self {
            name: name.into(),
            spacing: d_spacing(),
            chance: d_chance(),
            radius: d_radius(),
            shape: RegionShape::Round,
            wobble: Wobble::default(),
            edge: d_edge(),
            allow: RegionAllow::default(),
            interior,
            rivers: RiverMode::Normal,
            river_width: None,
            river_depth: None,
            edge_biome: None,
        }
    }

    /// The plan's "Beta Lands" (PRESETS-2 4.5): a rare region of the Beta 1.7.3 generator, one block lower so its sea meets ours, a 128-block blend band,
    /// no rivers, any ground (Beta has its own seas).
    pub fn beta_lands() -> Self {
        let mut d = Self::new("Beta Lands", RegionInterior::Beta { y_shift: d_beta_shift(), structures: false });
        d.spacing = 4096;
        d.chance = 0.2;
        d.radius = [900.0, 1400.0];
        d.wobble.amount = 0.2;
        d.edge = 128;
        d.rivers = RiverMode::Avoid;
        d
    }

    pub fn style(&self) -> RiverStyle {
        RiverStyle::new(self.rivers, self.river_width, self.river_depth)
    }

    /// The effective wobble amount (a blob wobbles at least 0.3).
    pub fn wobble_amount(&self) -> f32 {
        let a = self.wobble.amount.clamp(0.0, 0.6);
        if self.shape == RegionShape::Blob {
            a.max(0.3)
        } else {
            a
        }
    }

    /// The semi-axes `(along, across)` of the footprint for a drawn radius and (ridge) length, before the wobble.
    pub fn semi_axes(&self, radius: f32, length: f32) -> (f32, f32) {
        match &self.interior {
            RegionInterior::Ridge { .. } => (length * 0.5, radius),
            _ => (radius * self.shape.ratio(), radius),
        }
    }

    /// The largest distance (blocks) a footprint can reach from its centre: the placement keeps this inside the cell.
    pub fn max_extent(&self) -> f32 {
        let (a, b) = match &self.interior {
            RegionInterior::Ridge { length, .. } => (length[1] * 0.5, self.radius[1]),
            _ => (self.radius[1] * self.shape.ratio(), self.radius[1]),
        };
        a.max(b) * (1.0 + self.wobble_amount())
    }

    /// The expected area (km^2) per region, before the land and climate tests: `spacing^2 / chance`.
    pub fn km2_per_region(&self) -> f64 {
        let s = self.spacing as f64 / 1000.0;
        if self.chance > 0.0 {
            s * s / self.chance
        } else {
            f64::INFINITY
        }
    }

    /// The expected number of regions in a 10 km x 10 km square, before the land and climate tests.
    pub fn expected_per_100km2(&self) -> f64 {
        100.0 / self.km2_per_region()
    }

    /// Sets the chance so that one region comes per about `km2` square kilometres (the rarity rows of the Studio).
    pub fn set_km2_per_region(&mut self, km2: f64) {
        let s = self.spacing as f64 / 1000.0;
        self.chance = (s * s / km2.max(1e-3)).clamp(0.0, 1.0);
    }
}

/// The rarity presets the Studio offers for a region (label, km^2 per region): the plan's rates are the defaults.
pub const REGION_RARITY_PRESETS: [(&str, f64); 5] = [("Common (1 per 20 km2)", 20.0), ("Frontier (1 per 30 km2)", 30.0), ("Rare (1 per 65 km2)", 65.0), ("Very rare (1 per 150 km2)", 150.0), ("Legendary (1 per 400 km2)", 400.0)];

/// How a shore variant's coast stretches are chosen.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShoreSegment {
    /// Wavelength of the stretch noise (blocks): the typical length of a cliff stretch plus a beach stretch.
    pub scale: f32,
    /// The noise (0..1) must exceed this: higher = shorter stretches.
    pub threshold: f32,
    /// The noise band above the threshold over which the strip narrows to nothing, so a cliff ends in a beach (0..=0.5).
    pub taper: f32,
}

impl Default for ShoreSegment {
    fn default() -> Self {
        Self { scale: 640.0, threshold: 0.5, taper: 0.15 }
    }
}

/// A shore variant: the land within `width` of the ocean along chosen stretches of coast becomes `biome` (`layers.shore_variants`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShoreVariant {
    pub biome: i32,
    /// The biomes the variant takes the place of (the beach strip, 16, when empty).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replaces: Vec<i32>,
    /// More land biomes behind the coast that the variant takes within `width` of the ocean (empty = only the `replaces` cells).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parents: Vec<i32>,
    #[serde(default)]
    pub segment: ShoreSegment,
    /// The strip width range (blocks inland from the water); each stretch of coast draws its own width from it.
    pub width: [f32; 2],
    /// Only along deep ocean (24), not shallow sea.
    #[serde(default, skip_serializing_if = "is_false")]
    pub deep_only: bool,
    /// (WG-PRESETS-A) A `replaces` cell (the beach) becomes the variant only when one of the cells within five cells (20 blocks) is one of the `parents`: a chalk
    /// cliff needs the temperate land behind it, so no desert, jungle, swamp or snowy beach turns into one. Needs `parents`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub only_behind: bool,
}

impl ShoreVariant {
    pub fn new(biome: i32, width: [f32; 2]) -> Self {
        Self { biome, replaces: Vec::new(), parents: Vec::new(), segment: ShoreSegment::default(), width, deep_only: false, only_behind: false }
    }

    /// The ids the variant takes the place of.
    pub fn replaced(&self) -> Vec<i32> {
        if self.replaces.is_empty() {
            vec![16]
        } else {
            self.replaces.clone()
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// region fields

/// The per-column fields of a region (`LayerMask::Region`, `CurveSource::Region`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegionField {
    /// 0 at the centre .. 1 at the edge (1 outside every region).
    Radial,
    /// Blocks to the edge (0 outside).
    Edge,
    /// Signed blocks from the ridge line / the long axis (0 outside).
    Axis,
    /// 0..1 along the long axis (0 outside).
    Along,
    /// The feathered 0..1 mask (0 outside).
    Inside,
}

impl RegionField {
    pub const ALL: [RegionField; 5] = [RegionField::Radial, RegionField::Edge, RegionField::Axis, RegionField::Along, RegionField::Inside];
    pub const NAMES: [&'static str; 5] = ["radial", "edge", "axis", "along", "inside"];

    pub fn name(self) -> &'static str {
        Self::NAMES[self.index()]
    }

    pub fn index(self) -> usize {
        self as usize
    }

    /// Parses `"radial"` (any region) or `"2:radial"` (the second region definition only; 1-based). `Some((field, 0 = any | n))`.
    pub fn parse(s: &str) -> Option<(RegionField, u32)> {
        let (n, f) = match s.split_once(':') {
            Some((n, f)) => (n.trim().parse::<u32>().ok().filter(|n| (1..=MAX_REGIONS as u32).contains(n))?, f.trim()),
            None => (0, s.trim()),
        };
        let i = Self::NAMES.iter().position(|x| *x == f)?;
        Some((Self::ALL[i], n))
    }

    /// The value outside every region.
    pub fn outside(self) -> f32 {
        match self {
            RegionField::Radial => 1.0,
            _ => 0.0,
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// validation

/// The problems of the regions, shore variants and river entries of a layer config as `(path, message)` (paths start with `layers.`).
/// `known` says whether a biome id is vanilla or defined in the config.
pub fn problems(l: &crate::types::LayerConfig, known: &dyn Fn(i32) -> bool) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut put = |p: String, m: String| out.push((p, m));
    let finite = |v: f64, lo: f64, hi: f64| v.is_finite() && v >= lo && v <= hi;
    // ids the river mixer / shore layers treat specially (ocean, rivers, mushroom island) can not be region biomes
    let special = |id: i32| matches!(id, 0 | 7 | 10 | 11 | 14 | 15 | 24);
    if l.regions.len() > MAX_REGIONS {
        put("layers.regions".into(), format!("at most {MAX_REGIONS} regions (got {})", l.regions.len()));
    }
    for (i, r) in l.regions.iter().enumerate() {
        let p = format!("layers.regions[{i}]");
        if r.name.chars().count() > 40 {
            put(format!("{p}.name"), "at most 40 characters".into());
        }
        if !(MIN_SPACING..=MAX_SPACING).contains(&r.spacing) {
            put(format!("{p}.spacing"), format!("must be between {MIN_SPACING} and {MAX_SPACING} blocks (got {})", r.spacing));
        }
        if !finite(r.chance, 0.0, 1.0) {
            put(format!("{p}.chance"), format!("must be between 0 and 1 (got {})", r.chance));
        }
        if !(r.radius[0].is_finite() && r.radius[1].is_finite() && r.radius[0] >= 64.0 && r.radius[1] >= r.radius[0] && r.radius[1] <= 8192.0) {
            put(format!("{p}.radius"), format!("must be [min, max] blocks with 64 <= min <= max <= 8192 (got {:?})", r.radius));
        }
        if let RegionShape::Ellipse { ratio } = r.shape {
            if !finite(ratio as f64, 1.0, 4.0) {
                put(format!("{p}.shape.ratio"), format!("must be between 1 and 4 (got {ratio})"));
            }
        }
        if !finite(r.wobble.amount as f64, 0.0, 0.6) {
            put(format!("{p}.wobble.amount"), format!("must be between 0 and 0.6 (got {})", r.wobble.amount));
        }
        if !finite(r.wobble.scale as f64, 64.0, 4096.0) {
            put(format!("{p}.wobble.scale"), format!("must be between 64 and 4096 blocks (got {})", r.wobble.scale));
        }
        if !(4..=512).contains(&r.edge) {
            put(format!("{p}.edge"), format!("must be between 4 and 512 blocks (got {})", r.edge));
        }
        if !finite(r.allow.land_fraction_min, 0.0, 1.0) {
            put(format!("{p}.allow.land_fraction_min"), format!("must be between 0 and 1 (got {})", r.allow.land_fraction_min));
        }
        if r.allow.not_within > 65_536 {
            put(format!("{p}.allow.not_within"), "at most 65536 blocks".into());
        }
        // the whole footprint has to fit its cell (so the candidates of one kind never overlap)
        let ext = r.max_extent();
        if ext.is_finite() && ext * 2.0 > r.spacing as f32 {
            put(format!("{p}.spacing"), format!("the largest footprint reaches {ext:.0} blocks from its centre; the spacing must be at least {:.0} (twice that)", ext * 2.0));
        }
        let biome = |path: String, id: i32, put: &mut dyn FnMut(String, String)| {
            if !known(id) {
                put(path, format!("unknown biome id {id}"));
            } else if special(id) {
                put(path, format!("biome {id} (ocean, river, mushroom island) cannot be used inside a region: the river and shore layers treat it specially"));
            }
        };
        let rows_ok = |n: usize| (1..=MAX_INTERIOR_ROWS).contains(&n);
        match &r.interior {
            RegionInterior::Voronoi { cells, biomes } => {
                if !(2..=64).contains(cells) {
                    put(format!("{p}.interior.cells"), format!("must be between 2 and 64 (got {cells})"));
                }
                if !rows_ok(biomes.len()) {
                    put(format!("{p}.interior.biomes"), format!("needs 1 to {MAX_INTERIOR_ROWS} biomes"));
                }
                for (j, b) in biomes.iter().enumerate() {
                    biome(format!("{p}.interior.biomes[{j}].biome"), b.biome, &mut put);
                    if !finite(b.weight, 0.0, 1000.0) {
                        put(format!("{p}.interior.biomes[{j}].weight"), "must be between 0 and 1000".into());
                    }
                }
                if !biomes.is_empty() && biomes.iter().all(|b| b.weight.is_nan() || b.weight <= 0.0) {
                    put(format!("{p}.interior.biomes"), "at least one weight must be above 0".into());
                }
            }
            RegionInterior::Rings { rings, wobble } => {
                if !rows_ok(rings.len()) {
                    put(format!("{p}.interior.rings"), format!("needs 1 to {MAX_INTERIOR_ROWS} rings"));
                }
                if !finite(*wobble as f64, 0.0, 0.5) {
                    put(format!("{p}.interior.wobble"), "must be between 0 and 0.5".into());
                }
                for (j, b) in rings.iter().enumerate() {
                    biome(format!("{p}.interior.rings[{j}].biome"), b.biome, &mut put);
                    if !(finite(b.from as f64, 0.0, 1.0) && finite(b.to as f64, 0.0, 1.0) && b.from < b.to) {
                        put(format!("{p}.interior.rings[{j}]"), "needs 0 <= from < to <= 1".into());
                    }
                }
            }
            RegionInterior::Ridge { length, bands, taper } => {
                if !(length[0].is_finite() && length[1].is_finite() && length[0] >= 128.0 && length[1] >= length[0] && length[1] <= 16_384.0) {
                    put(format!("{p}.interior.length"), format!("must be [min, max] blocks with 128 <= min <= max <= 16384 (got {length:?})"));
                }
                if !finite(*taper as f64, 0.0, 1.0) {
                    put(format!("{p}.interior.taper"), "must be between 0 and 1".into());
                }
                if !rows_ok(bands.len()) {
                    put(format!("{p}.interior.bands"), format!("needs 1 to {MAX_INTERIOR_ROWS} bands"));
                }
                for (j, b) in bands.iter().enumerate() {
                    biome(format!("{p}.interior.bands[{j}].biome"), b.biome, &mut put);
                    if !(finite(b.from as f64, -16_384.0, 16_384.0) && finite(b.to as f64, -16_384.0, 16_384.0) && b.from < b.to) {
                        put(format!("{p}.interior.bands[{j}]"), "needs from < to (blocks of signed distance from the ridge line)".into());
                    }
                }
            }
            RegionInterior::Stack { table, zooms, hills } => {
                if !(0..=6).contains(zooms) {
                    put(format!("{p}.interior.zooms"), format!("must be between 0 and 6 (got {zooms})"));
                }
                if !rows_ok(table.len()) {
                    put(format!("{p}.interior.table"), format!("needs 1 to {MAX_INTERIOR_ROWS} biomes"));
                }
                for (j, b) in table.iter().enumerate() {
                    biome(format!("{p}.interior.table[{j}].biome"), b.biome, &mut put);
                    if !finite(b.weight, 0.0, 1000.0) {
                        put(format!("{p}.interior.table[{j}].weight"), "must be between 0 and 1000".into());
                    }
                }
                if !table.is_empty() && table.iter().all(|b| b.weight.is_nan() || b.weight <= 0.0) {
                    put(format!("{p}.interior.table"), "at least one weight must be above 0".into());
                }
                if hills.len() > MAX_INTERIOR_ROWS {
                    put(format!("{p}.interior.hills"), format!("at most {MAX_INTERIOR_ROWS} rules"));
                }
                for (j, h) in hills.iter().enumerate() {
                    biome(format!("{p}.interior.hills[{j}].biome"), h.biome, &mut put);
                    if !known(h.parent) {
                        put(format!("{p}.interior.hills[{j}].parent"), format!("unknown biome id {}", h.parent));
                    }
                    if !finite(h.odds, 1.0, 1_000_000.0) {
                        put(format!("{p}.interior.hills[{j}].odds"), "must be between 1 and 1000000 (1 in N)".into());
                    }
                }
            }
            // (checked below: it needs no biome table)
            RegionInterior::Beta { .. } => {}
        }
        if let RegionInterior::Beta { y_shift, .. } = &r.interior {
            if !(-8..=8).contains(y_shift) {
                put(format!("{p}.interior.y_shift"), format!("must be between -8 and 8 blocks (got {y_shift})"));
            }
            if !(40..=50).all(known) {
                put(format!("{p}.interior"), "the Beta 1.7.3 interior needs the 11 beta_* biomes (ids 40 to 50, `band_biomes` = BandBiome::beta_set()); the Studio's \"Add a Beta 1.7.3 region\" button adds them".into());
            }
        }
        if let Some(e) = &r.edge_biome {
            biome(format!("{p}.edge_biome.biome"), e.biome, &mut put);
            if !finite(e.width as f64, 4.0, 512.0) {
                put(format!("{p}.edge_biome.width"), "must be between 4 and 512 blocks".into());
            }
        }
        river_numbers(&mut put, &p, r.river_width, r.river_depth, r.rivers);
    }
    if l.shore_variants.len() > MAX_SHORE_VARIANTS {
        put("layers.shore_variants".into(), format!("at most {MAX_SHORE_VARIANTS} entries (got {})", l.shore_variants.len()));
    }
    for (i, v) in l.shore_variants.iter().enumerate() {
        let p = format!("layers.shore_variants[{i}]");
        if !known(v.biome) {
            put(format!("{p}.biome"), format!("unknown biome id {}", v.biome));
        } else if special(v.biome) {
            put(format!("{p}.biome"), format!("biome {} (ocean, river, mushroom island) cannot be a shore variant", v.biome));
        }
        for (key, list) in [("replaces", &v.replaces), ("parents", &v.parents)] {
            if list.len() > MAX_INTERIOR_ROWS {
                put(format!("{p}.{key}"), format!("at most {MAX_INTERIOR_ROWS} biomes"));
            }
            for (j, &id) in list.iter().enumerate() {
                if !known(id) {
                    put(format!("{p}.{key}[{j}]"), format!("unknown biome id {id}"));
                } else if matches!(id, 0 | 10 | 24) {
                    put(format!("{p}.{key}[{j}]"), "an ocean biome cannot be replaced by a shore variant".into());
                } else if id == v.biome {
                    put(format!("{p}.{key}[{j}]"), "the variant cannot replace itself".into());
                }
            }
        }
        if v.only_behind && v.parents.is_empty() {
            put(format!("{p}.only_behind"), "needs at least one parent biome (the land the beach must lie in front of)".into());
        }
        if !(v.width[0].is_finite() && v.width[1].is_finite() && v.width[0] >= 4.0 && v.width[1] >= v.width[0] && v.width[1] <= MAX_SHORE_WIDTH) {
            put(format!("{p}.width"), format!("must be [min, max] blocks with 4 <= min <= max <= {MAX_SHORE_WIDTH} (got {:?})", v.width));
        }
        if !finite(v.segment.scale as f64, 64.0, 8192.0) {
            put(format!("{p}.segment.scale"), "must be between 64 and 8192 blocks".into());
        }
        if !finite(v.segment.threshold as f64, 0.0, 1.0) {
            put(format!("{p}.segment.threshold"), "must be between 0 and 1".into());
        }
        if !finite(v.segment.taper as f64, 0.0, 0.5) {
            put(format!("{p}.segment.taper"), "must be between 0 and 0.5".into());
        }
    }
    if l.biome_rivers.len() > MAX_BIOME_RIVERS {
        put("layers.biome_rivers".into(), format!("at most {MAX_BIOME_RIVERS} entries (got {})", l.biome_rivers.len()));
    }
    let mut seen = std::collections::BTreeSet::new();
    for (i, e) in l.biome_rivers.iter().enumerate() {
        let p = format!("layers.biome_rivers[{i}]");
        if !known(e.biome) {
            put(format!("{p}.biome"), format!("unknown biome id {}", e.biome));
        } else if matches!(e.biome, 0 | 7 | 10 | 11 | 24) {
            put(format!("{p}.biome"), format!("biome {} (ocean, river) has no river handling", e.biome));
        } else if !seen.insert(e.biome) {
            put(format!("{p}.biome"), format!("biome {} has two river entries", e.biome));
        }
        river_numbers(&mut put, &p, e.width, e.depth, e.rivers);
    }
    out
}

fn river_numbers(put: &mut dyn FnMut(String, String), p: &str, width: Option<f32>, depth: Option<f32>, mode: RiverMode) {
    let width_key = if p.contains("regions") { "river_width" } else { "width" };
    let depth_key = if p.contains("regions") { "river_depth" } else { "depth" };
    if let Some(w) = width {
        if !(w.is_finite() && (4.0..=MAX_RIVER_WIDTH).contains(&w)) {
            put(format!("{p}.{width_key}"), format!("must be between 4 and {MAX_RIVER_WIDTH} blocks (got {w})"));
        } else if !mode.shapes_terrain() {
            put(format!("{p}.{width_key}"), "only a valley or canyon has a width".into());
        }
    }
    if let Some(d) = depth {
        if !(d.is_finite() && d.abs() <= MAX_RIVER_DEPTH) {
            put(format!("{p}.{depth_key}"), format!("must be between -{MAX_RIVER_DEPTH} and {MAX_RIVER_DEPTH} blocks (got {d})"));
        } else if !mode.shapes_terrain() {
            put(format!("{p}.{depth_key}"), "only a valley or canyon has a floor height".into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::LayerConfig;

    fn base() -> LayerConfig {
        LayerConfig::vanilla(crate::types::BaseKind::VanillaDefault)
    }

    fn known(id: i32) -> bool {
        (0..=22).contains(&id) || id >= 40
    }

    fn ring_region() -> RegionDef {
        RegionDef::new("Test", RegionInterior::Rings { rings: vec![RingBand { biome: 3, from: 0.0, to: 1.0 }], wobble: 0.0 })
    }

    #[test]
    fn a_default_region_is_valid_and_serialises_small() {
        let mut l = base();
        l.regions.push(ring_region());
        assert!(problems(&l, &known).is_empty(), "{:?}", problems(&l, &known));
        let j = serde_json::to_value(&l.regions[0]).unwrap();
        assert!(j.get("rivers").is_none() && j.get("allow").is_none() && j.get("shape").is_none(), "{j}");
        let back: RegionDef = serde_json::from_value(j).unwrap();
        assert_eq!(back, l.regions[0]);
    }

    #[test]
    fn the_validator_names_the_bad_part() {
        let mut l = base();
        let mut r = ring_region();
        r.spacing = 1024;
        r.radius = [400.0, 900.0];
        r.chance = 2.0;
        r.interior = RegionInterior::Rings { rings: vec![RingBand { biome: 14, from: 0.5, to: 0.2 }], wobble: 0.0 };
        r.rivers = RiverMode::Avoid;
        r.river_width = Some(100.0);
        l.regions.push(r);
        let p = problems(&l, &known);
        let has = |path: &str| p.iter().any(|(q, _)| q == path);
        assert!(has("layers.regions[0].spacing"), "{p:?}");
        assert!(has("layers.regions[0].chance"));
        assert!(has("layers.regions[0].interior.rings[0].biome"));
        assert!(has("layers.regions[0].interior.rings[0]"));
        assert!(has("layers.regions[0].river_width"));
    }

    #[test]
    fn rates_follow_the_spacing_and_the_chance() {
        let mut r = ring_region();
        r.spacing = 4096;
        r.set_km2_per_region(65.0);
        assert!((r.km2_per_region() - 65.0).abs() < 1e-6, "{}", r.km2_per_region());
        assert!((r.expected_per_100km2() - 100.0 / 65.0).abs() < 1e-6);
    }

    #[test]
    fn region_field_names_parse() {
        assert_eq!(RegionField::parse("edge"), Some((RegionField::Edge, 0)));
        assert_eq!(RegionField::parse("2:along"), Some((RegionField::Along, 2)));
        assert_eq!(RegionField::parse("0:along"), None);
        assert_eq!(RegionField::parse("nope"), None);
    }

    #[test]
    fn shore_variants_and_rivers_validate() {
        let mut l = base();
        l.shore_variants.push(ShoreVariant::new(40, [8.0, 40.0]));
        l.shore_variants.push(ShoreVariant { replaces: vec![0], ..ShoreVariant::new(7, [2.0, 40.0]) });
        l.biome_rivers.push(BiomeRivers { biome: 3, rivers: RiverMode::Valley, width: Some(200.0), depth: None });
        l.biome_rivers.push(BiomeRivers { biome: 3, rivers: RiverMode::Avoid, width: None, depth: None });
        let p = problems(&l, &known);
        let has = |path: &str| p.iter().any(|(q, _)| q == path);
        assert!(!has("layers.shore_variants[0].biome") && !has("layers.biome_rivers[0].biome"), "{p:?}");
        assert!(has("layers.shore_variants[1].biome") && has("layers.shore_variants[1].replaces[0]") && has("layers.shore_variants[1].width"));
        assert!(has("layers.biome_rivers[1].biome"));
    }
}
