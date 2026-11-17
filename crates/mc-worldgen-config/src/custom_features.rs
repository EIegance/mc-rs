//! Custom features (World Studio feature builder, alpha 2026-11-16): small surface features the user builds from shape primitives (boulders, rock
//! piles, fallen trees, shrines, arches) and the rules that scatter them over the world.
//!
//! `GenConfig::custom_features` is a list; while it is empty the document, the content hash and the generator are what they were. A feature has
//! weighted variants (each a list of primitives with size ranges), a variation block (rotate, mirror, scale, erosion) and a placement block
//! (biomes, lattice or per-chunk count, surface / sea floor / cave floor / cave ceiling / floating, sink depth, slope, water, clusters, replace
//! rules). The shapes are built by `mc-core/src/custom_feature.rs`, the placement by `mc-core/src/overworld/custom_features.rs`; every number
//! there is a SplitMix64 hash of the world seed and the lattice cell, never the generator `Random`.

use serde::{Deserialize, Serialize};

/// The most feature definitions a config may have.
pub const MAX_CUSTOM_FEATURES: usize = 16;
pub const MAX_FEATURE_VARIANTS: usize = 8;
pub const MAX_FEATURE_PRIMITIVES: usize = 24;
pub const MAX_FEATURE_MIX: usize = 8;
/// Half the side of the build box: a feature is clipped to x and z in `-FEATURE_HALF..=FEATURE_HALF` round its anchor.
pub const FEATURE_HALF: i32 = 12;
/// The lowest layer of the build box (layer 0 is the first layer above the anchor's ground) and its height.
pub const FEATURE_Y_MIN: i32 = -6;
pub const FEATURE_Y_CELLS: i32 = 24;
pub const MIN_FEATURE_CELL: u32 = 8;
pub const MAX_FEATURE_CELL: u32 = 1024;
pub const MAX_CLUSTER_RADIUS: f32 = 32.0;
pub const MAX_CLUSTER_COUNT: u32 = 12;

fn is_false(b: &bool) -> bool {
    !*b
}
fn is_zero_u8(v: &u8) -> bool {
    *v == 0
}
fn d_true() -> bool {
    true
}
fn d_one() -> f32 {
    1.0
}
fn is_one(v: &f32) -> bool {
    *v == 1.0
}

/// The shape family of a primitive. Sizes are always the full extents along x, y and z (blocks).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrimKind {
    /// A sphere or ellipsoid (the three sizes are the diameters).
    #[default]
    Sphere,
    /// A box.
    #[serde(rename = "box")]
    Cuboid,
    /// A cylinder along `axis`: the size along the axis is its length, the other two the diameters of the ellipse.
    Cylinder,
    /// A cone along `axis`: the base at the low end, the tip at the high end (`flip` swaps them).
    Cone,
    /// A 1-wide line along `axis` (the log of a fallen tree); only the size along the axis counts.
    Line,
    /// A noisy sphere (boulders, bushes, lumps).
    Blob,
}

impl PrimKind {
    pub const ALL: [PrimKind; 6] = [PrimKind::Sphere, PrimKind::Cuboid, PrimKind::Cylinder, PrimKind::Cone, PrimKind::Line, PrimKind::Blob];

    pub fn title(self) -> &'static str {
        match self {
            PrimKind::Sphere => "Sphere / ellipsoid",
            PrimKind::Cuboid => "Box",
            PrimKind::Cylinder => "Cylinder",
            PrimKind::Cone => "Cone",
            PrimKind::Line => "Line (log)",
            PrimKind::Blob => "Blob (noisy sphere)",
        }
    }

    /// Whether the kind has an axis.
    pub fn has_axis(self) -> bool {
        matches!(self, PrimKind::Cylinder | PrimKind::Cone | PrimKind::Line)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Axis {
    X,
    #[default]
    Y,
    Z,
}

impl Axis {
    pub const ALL: [Axis; 3] = [Axis::X, Axis::Y, Axis::Z];

    pub fn title(self) -> &'static str {
        match self {
            Axis::X => "x (east-west)",
            Axis::Y => "y (up)",
            Axis::Z => "z (north-south)",
        }
    }
}

/// Whether a primitive adds blocks or cuts the shape built so far (hollows, arches).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrimMode {
    #[default]
    Add,
    Carve,
}

/// One block of a mix, with its weight.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MixEntry {
    /// The block id (0 = leave a gap).
    pub block: i32,
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub meta: u8,
    /// The share of this block in the mix (rolled per block; only the ratios count).
    #[serde(default = "d_one")]
    pub weight: f32,
}

impl MixEntry {
    pub fn new(block: i32, meta: u8, weight: f32) -> Self {
        Self { block, meta, weight }
    }
}

/// One primitive of a shape. Every range is drawn per copy.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Primitive {
    #[serde(default)]
    pub kind: PrimKind,
    #[serde(default)]
    pub mode: PrimMode,
    /// The full extents along x, y and z (blocks, `[min, max]` each).
    #[serde(default = "d_size")]
    pub size: [[f32; 2]; 3],
    /// The centre of the primitive relative to the anchor (blocks, `[min, max]` each). y = 0 is the first layer above the ground.
    #[serde(default)]
    pub offset: [[f32; 2]; 3],
    #[serde(default)]
    pub axis: Axis,
    /// A cone's tip points to the low end instead of the high one.
    #[serde(default, skip_serializing_if = "is_false")]
    pub flip: bool,
    /// Turn about the vertical axis (degrees, `[min, max]`).
    #[serde(default)]
    pub yaw: [f32; 2],
    /// How lumpy the surface is, 0..=1 (a blob has at least 0.35).
    #[serde(default)]
    pub noise: f32,
    /// The chance that this primitive is part of a copy (0..=1).
    #[serde(default = "d_one", skip_serializing_if = "is_one")]
    pub chance: f32,
    /// What it is made of: one block or a mix rolled per block.
    #[serde(default = "d_material")]
    pub material: Vec<MixEntry>,
}

fn d_size() -> [[f32; 2]; 3] {
    [[3.0, 4.0]; 3]
}
fn d_material() -> Vec<MixEntry> {
    vec![MixEntry::new(1, 0, 1.0)]
}

impl Primitive {
    pub fn new(kind: PrimKind) -> Self {
        let mut p = Self { kind, mode: PrimMode::Add, size: d_size(), offset: [[0.0; 2]; 3], axis: Axis::Y, flip: false, yaw: [0.0; 2], noise: 0.0, chance: 1.0, material: d_material() };
        match kind {
            PrimKind::Sphere | PrimKind::Cuboid | PrimKind::Cylinder | PrimKind::Cone => {}
            PrimKind::Line => {
                p.axis = Axis::X;
                p.size = [[6.0, 10.0], [1.0, 1.0], [1.0, 1.0]];
                p.material = vec![MixEntry::new(17, 0, 1.0)];
            }
            PrimKind::Blob => {
                p.noise = 0.35;
            }
        }
        p
    }

    /// The largest extent the primitive can have (blocks).
    pub fn max_extent(&self) -> f32 {
        self.size.iter().map(|r| r[1].max(r[0])).fold(0.0, f32::max)
    }
}

/// One shape of a feature, picked by weight.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeatureVariant {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default = "d_one")]
    pub weight: f32,
    #[serde(default)]
    pub primitives: Vec<Primitive>,
}

impl FeatureVariant {
    pub fn new(primitives: Vec<Primitive>) -> Self {
        Self { name: String::new(), weight: 1.0, primitives }
    }
}

/// What makes every copy different: turns, mirror, scale and erosion.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Variation {
    /// Turn each copy by a random multiple of 90 degrees.
    #[serde(default = "d_true")]
    pub rotate: bool,
    /// Mirror about half the copies.
    #[serde(default = "d_true")]
    pub mirror: bool,
    /// Multiplies the sizes and offsets of the primitives (`[min, max]`, drawn per copy).
    #[serde(default = "d_scale")]
    pub scale: [f32; 2],
    /// The chance (0..=1) that a block with an air neighbour is dropped after the build.
    #[serde(default)]
    pub erosion: f32,
}

fn d_scale() -> [f32; 2] {
    [1.0, 1.0]
}

impl Default for Variation {
    fn default() -> Self {
        Self { rotate: true, mirror: true, scale: d_scale(), erosion: 0.0 }
    }
}

impl Variation {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Where in the world a feature stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Where {
    /// On the ground (the water rule says whether it may stand in water).
    #[default]
    Surface,
    /// On the sea floor (the ground under at least 1 block of water).
    SeaFloor,
    /// On the floor of a cave (made after the caves are carved).
    CaveFloor,
    /// Hanging from the ceiling of a cave (the shape is turned upside down).
    CaveCeiling,
    /// In the air at `height` blocks above the ground (or the sea).
    Floating,
}

impl Where {
    pub const ALL: [Where; 5] = [Where::Surface, Where::SeaFloor, Where::CaveFloor, Where::CaveCeiling, Where::Floating];

    pub fn title(self) -> &'static str {
        match self {
            Where::Surface => "On the ground",
            Where::SeaFloor => "On the sea floor",
            Where::CaveFloor => "On a cave floor",
            Where::CaveCeiling => "From a cave ceiling",
            Where::Floating => "Floating",
        }
    }

    /// Whether the feature is made after the caves are carved.
    pub fn is_cave(self) -> bool {
        matches!(self, Where::CaveFloor | Where::CaveCeiling)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Spread {
    /// At most one point per `spacing` cell, accepted with `chance`.
    #[default]
    Lattice,
    /// `count` points in each chunk that passes the `chance`.
    PerChunk,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Water {
    /// Not where the ground is under water.
    #[default]
    Avoid,
    Allow,
    /// Only where the ground is under water (`water_depth` says how deep).
    Only,
}

/// What a feature may overwrite.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Replace {
    /// Air, water and plants.
    #[default]
    Soft,
    /// Also the ground blocks (stone, dirt, grass, sand, gravel, ...), so a feature can cut into the terrain.
    Ground,
    /// Everything but bedrock.
    Anything,
}

impl Replace {
    pub fn title(self) -> &'static str {
        match self {
            Replace::Soft => "air, water and plants",
            Replace::Ground => "also the ground",
            Replace::Anything => "everything but bedrock",
        }
    }
}

/// Groups: a lattice point makes `count` copies within `radius` blocks of it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cluster {
    pub count: [u32; 2],
    pub radius: f32,
}

impl Default for Cluster {
    fn default() -> Self {
        Self { count: [3, 6], radius: 6.0 }
    }
}

/// The placement rules of a feature.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placement {
    /// The biome of the anchor column is one of these (empty = any).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub biomes: Vec<i32>,
    #[serde(default)]
    pub spread: Spread,
    /// Lattice cell size (blocks).
    #[serde(default = "d_spacing")]
    pub spacing: u32,
    /// The chance that a cell (a chunk for `per_chunk`) has points at all.
    #[serde(default = "d_chance")]
    pub chance: f32,
    /// Points per chunk (`per_chunk` only).
    #[serde(default = "d_count")]
    pub count: [u32; 2],
    #[serde(default, rename = "where")]
    pub place: Where,
    /// Blocks the anchor sinks into the ground (`[min, max]`; negative lifts the feature off it).
    #[serde(default = "d_sink")]
    pub sink: [i32; 2],
    /// Blocks above the ground or the sea (`floating` only).
    #[serde(default = "d_height")]
    pub height: [i32; 2],
    /// The steepest ground under the footprint: the biggest height difference (blocks) between 4-block grid columns within the footprint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slope_max: Option<i32>,
    #[serde(default)]
    pub water: Water,
    /// How deep the water over the ground may be (`water: only` and the sea floor).
    #[serde(default = "d_water_depth")]
    pub water_depth: [i32; 2],
    /// The y of the anchor must lie in this range (any when absent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y_range: Option<[i32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cluster: Option<Cluster>,
    #[serde(default)]
    pub replace: Replace,
    /// A column whose lowest block hangs over air or water is extended down by up to this many blocks, so the feature is rooted on uneven ground.
    #[serde(default = "d_foot")]
    pub foot: i32,
}

fn d_spacing() -> u32 {
    32
}
fn d_chance() -> f32 {
    0.4
}
fn d_count() -> [u32; 2] {
    [1, 2]
}
fn d_sink() -> [i32; 2] {
    [0, 1]
}
fn d_height() -> [i32; 2] {
    [4, 12]
}
fn d_water_depth() -> [i32; 2] {
    [1, 24]
}
fn d_foot() -> i32 {
    2
}

impl Default for Placement {
    fn default() -> Self {
        Self {
            biomes: Vec::new(),
            spread: Spread::Lattice,
            spacing: d_spacing(),
            chance: d_chance(),
            count: d_count(),
            place: Where::Surface,
            sink: d_sink(),
            height: d_height(),
            slope_max: None,
            water: Water::Avoid,
            water_depth: d_water_depth(),
            y_range: None,
            cluster: None,
            replace: Replace::Soft,
            foot: d_foot(),
        }
    }
}

impl Placement {
    /// The lattice cell size (blocks): the spacing, or a chunk.
    pub fn cell(&self) -> u32 {
        match self.spread {
            Spread::Lattice => self.spacing,
            Spread::PerChunk => 16,
        }
    }

    /// How far from its point a copy can reach (blocks).
    pub fn reach(&self) -> i32 {
        FEATURE_HALF + 4 + self.cluster.map_or(0, |c| c.radius.max(0.0).ceil() as i32)
    }

    /// The water rule that applies (the sea floor needs water whatever `water` says).
    pub fn effective_water(&self) -> Water {
        if self.place == Where::SeaFloor {
            Water::Only
        } else {
            self.water
        }
    }
}

/// One custom feature.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CustomFeature {
    /// The format of this definition (a later builder reads older numbers).
    #[serde(default = "d_version", skip_serializing_if = "is_v1")]
    pub version: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// A hidden feature stays in the document and the hash but is not generated.
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
    #[serde(default)]
    pub variants: Vec<FeatureVariant>,
    #[serde(default, skip_serializing_if = "Variation::is_default")]
    pub variation: Variation,
    #[serde(default)]
    pub placement: Placement,
}

fn d_version() -> u32 {
    1
}
fn is_v1(v: &u32) -> bool {
    *v == 1
}

impl CustomFeature {
    /// A feature with one variant of one sphere.
    pub fn new() -> Self {
        Self { version: 1, name: String::new(), hidden: false, variants: vec![FeatureVariant::new(vec![Primitive::new(PrimKind::Sphere)])], variation: Variation::default(), placement: Placement::default() }
    }

    /// The total weight of the variants (0 = none can be picked).
    pub fn total_weight(&self) -> f32 {
        self.variants.iter().map(|v| v.weight.max(0.0)).sum()
    }

    /// The blocks the feature places (ids), for the validator.
    pub fn blocks(&self) -> Vec<i32> {
        self.variants.iter().flat_map(|v| v.primitives.iter()).flat_map(|p| p.material.iter().map(|m| m.block)).collect()
    }
}

impl Default for CustomFeature {
    fn default() -> Self {
        Self::new()
    }
}

// ------------------------------------------------------------------------------------------------------------------------------ presets

/// The ready-made starting points of the builder: `(id, feature)`.
pub fn presets() -> Vec<(&'static str, CustomFeature)> {
    vec![("mossy_boulder", mossy_boulder()), ("rock_pile_cluster", rock_pile_cluster()), ("fallen_log", fallen_log()), ("stone_arch", stone_arch()), ("sea_floor_rocks", sea_floor_rocks())]
}

fn mix_stone(cobble: f32, mossy: f32, gravel: f32) -> Vec<MixEntry> {
    vec![MixEntry::new(4, 0, cobble), MixEntry::new(48, 0, mossy), MixEntry::new(13, 0, gravel)]
}

fn blob(size: [[f32; 2]; 3], offset: [[f32; 2]; 3], material: Vec<MixEntry>) -> Primitive {
    let mut p = Primitive::new(PrimKind::Blob);
    p.size = size;
    p.offset = offset;
    p.material = material;
    p
}

pub fn mossy_boulder() -> CustomFeature {
    let mut f = CustomFeature::new();
    f.name = "Mossy boulder".into();
    let main = blob([[3.0, 5.0], [2.5, 4.0], [3.0, 5.0]], [[0.0, 0.0], [1.0, 1.5], [0.0, 0.0]], mix_stone(60.0, 30.0, 10.0));
    let mut side = blob([[2.0, 3.0], [1.5, 2.5], [2.0, 3.0]], [[1.5, 2.5], [0.5, 1.0], [-1.5, 1.5]], mix_stone(60.0, 30.0, 10.0));
    side.chance = 0.6;
    f.variants = vec![FeatureVariant { name: "one lump".into(), weight: 3.0, primitives: vec![main.clone()] }, FeatureVariant { name: "with a side lump".into(), weight: 1.0, primitives: vec![main, side] }];
    f.variation = Variation { rotate: true, mirror: true, scale: [0.8, 1.4], erosion: 0.15 };
    f.placement = Placement { spacing: 28, chance: 0.35, sink: [1, 2], slope_max: Some(3), ..Placement::default() };
    f
}

pub fn rock_pile_cluster() -> CustomFeature {
    let mut f = CustomFeature::new();
    f.name = "Rock pile cluster".into();
    let rock = blob([[1.5, 3.0], [1.0, 2.0], [1.5, 3.0]], [[0.0, 0.0], [0.5, 0.5], [0.0, 0.0]], vec![MixEntry::new(1, 0, 5.0), MixEntry::new(4, 0, 4.0), MixEntry::new(13, 0, 1.0)]);
    f.variants = vec![FeatureVariant::new(vec![rock])];
    f.variation = Variation { rotate: true, mirror: true, scale: [0.8, 1.3], erosion: 0.1 };
    f.placement = Placement { spacing: 48, chance: 0.3, sink: [0, 1], slope_max: Some(4), cluster: Some(Cluster { count: [4, 8], radius: 5.0 }), ..Placement::default() };
    f
}

pub fn fallen_log() -> CustomFeature {
    let mut f = CustomFeature::new();
    f.name = "Fallen log".into();
    let log = Primitive::new(PrimKind::Line);
    let mut stub = Primitive::new(PrimKind::Line);
    stub.axis = Axis::Z;
    stub.size = [[1.0, 1.0], [1.0, 1.0], [2.0, 3.0]];
    stub.offset = [[-2.0, 2.0], [1.0, 1.0], [0.0, 0.0]];
    stub.chance = 0.5;
    f.variants = vec![FeatureVariant::new(vec![log, stub])];
    f.variation = Variation { rotate: true, mirror: true, scale: [1.0, 1.0], erosion: 0.05 };
    f.placement = Placement { spacing: 40, chance: 0.3, sink: [0, 0], slope_max: Some(2), foot: 1, ..Placement::default() };
    f
}

pub fn stone_arch() -> CustomFeature {
    let mut f = CustomFeature::new();
    f.name = "Stone arch".into();
    let mat = vec![MixEntry::new(1, 0, 60.0), MixEntry::new(4, 0, 25.0), MixEntry::new(48, 0, 15.0)];
    let mut body = Primitive::new(PrimKind::Cuboid);
    body.size = [[7.0, 9.0], [6.0, 7.0], [3.0, 4.0]];
    body.offset = [[0.0, 0.0], [2.5, 2.5], [0.0, 0.0]];
    body.material = mat;
    let mut hole = Primitive::new(PrimKind::Cylinder);
    hole.mode = PrimMode::Carve;
    hole.axis = Axis::Z;
    hole.size = [[3.0, 4.0], [5.0, 6.0], [8.0, 8.0]];
    f.variants = vec![FeatureVariant::new(vec![body, hole])];
    f.variation = Variation { rotate: true, mirror: true, scale: [0.9, 1.3], erosion: 0.1 };
    f.placement = Placement { spacing: 160, chance: 0.3, sink: [0, 1], slope_max: Some(2), ..Placement::default() };
    f
}

pub fn sea_floor_rocks() -> CustomFeature {
    let mut f = CustomFeature::new();
    f.name = "Sea-floor rocks".into();
    let rock = blob([[3.0, 6.0], [2.0, 4.0], [3.0, 6.0]], [[0.0, 0.0], [0.5, 1.0], [0.0, 0.0]], vec![MixEntry::new(1, 0, 5.0), MixEntry::new(4, 0, 3.0), MixEntry::new(13, 0, 2.0)]);
    f.variants = vec![FeatureVariant::new(vec![rock])];
    f.variation = Variation { rotate: true, mirror: true, scale: [0.8, 1.3], erosion: 0.1 };
    f.placement = Placement {
        spacing: 20,
        chance: 0.5,
        place: Where::SeaFloor,
        water: Water::Only,
        water_depth: [2, 20],
        sink: [1, 2],
        cluster: Some(Cluster { count: [2, 4], radius: 4.0 }),
        ..Placement::default()
    };
    f
}

// ------------------------------------------------------------------------------------------------------------------------------ validation

/// Why block `id` cannot be a feature's material, `None` when it can. A copy is written straight into the chunk, so a block that changes on
/// its first update (a fluid flows, fire spreads, a torch or rail without its support pops off, a portal breaks) or one that needs a tile
/// entity (a chest, a spawner, a sign: none is made) would not stay as built. A fluid is allowed in a copy on the ground or the sea floor
/// that is cut into the ground (`replace` = Ground), where the terrain holds it. Sand and gravel are allowed: the generator turns one that
/// hangs over air into sandstone or cobblestone. Plants (flowers, grass, vines) stay allowed: a bush or a meadow patch wants them.
pub fn material_problem(id: i32, place: Where, replace: Replace) -> Option<&'static str> {
    match id {
        8..=11 if matches!(place, Where::Surface | Where::SeaFloor) && replace == Replace::Ground => None,
        8..=11 => Some("is a fluid: it flows out of a copy (allowed only on the ground or the sea floor with replace = ground)"),
        51 => Some("is fire: it spreads and burns out"),
        90 | 119 => Some("is a portal: it breaks on its first update"),
        122 | 145 => Some("falls (only sand and gravel are held up by the generator)"),
        23 | 25 | 52 | 54 | 61 | 62 | 63 | 68 | 84 | 116 | 117 | 130 | 137 | 138 | 140 | 144 | 146 | 149 | 150 | 151 | 154 | 158 => {
            Some("needs a tile entity, which world generation does not make for a feature")
        }
        26 | 27 | 28 | 50 | 55 | 64 | 65 | 66 | 69..=72 | 75 | 76 | 77 | 92 | 93 | 94 | 96 | 127 | 131 | 132 | 143 | 147 | 148 | 157 => {
            Some("is attached to a neighbour (a torch, rail, door, button...) and pops off when its first update finds none")
        }
        _ => None,
    }
}

/// The problems of `custom_features` as `(path, message)` (paths start with `custom_features`).
pub fn problems(list: &[CustomFeature], known_biome: &dyn Fn(i32) -> bool) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut put = |p: String, m: String| out.push((p, m));
    if list.len() > MAX_CUSTOM_FEATURES {
        put("custom_features".into(), format!("at most {MAX_CUSTOM_FEATURES} custom features (got {})", list.len()));
    }
    let range = |r: &[f32; 2], lo: f32, hi: f32| r.iter().all(|v| v.is_finite()) && r[0] >= lo && r[1] >= r[0] && r[1] <= hi;
    let irange = |r: &[i32; 2], lo: i32, hi: i32| r[0] >= lo && r[1] >= r[0] && r[1] <= hi;
    for (i, f) in list.iter().enumerate() {
        let p = format!("custom_features[{i}]");
        if f.name.chars().count() > 40 {
            put(format!("{p}.name"), "at most 40 characters".into());
        }
        if f.variants.is_empty() || f.variants.len() > MAX_FEATURE_VARIANTS {
            put(format!("{p}.variants"), format!("1 to {MAX_FEATURE_VARIANTS} variants (got {})", f.variants.len()));
        }
        if !f.variants.is_empty() && !(f.total_weight() > 0.0 && f.variants.iter().all(|v| v.weight.is_finite())) {
            put(format!("{p}.variants"), "the weights must be finite and add up to more than 0".into());
        }
        for (vi, v) in f.variants.iter().enumerate() {
            let vp = format!("{p}.variants[{vi}]");
            if v.primitives.is_empty() || v.primitives.len() > MAX_FEATURE_PRIMITIVES {
                put(format!("{vp}.primitives"), format!("1 to {MAX_FEATURE_PRIMITIVES} primitives (got {})", v.primitives.len()));
            } else if !v.primitives.iter().any(|q| q.mode == PrimMode::Add) {
                put(format!("{vp}.primitives"), "needs at least one primitive that adds".into());
            }
            for (pi, q) in v.primitives.iter().enumerate() {
                let pp = format!("{vp}.primitives[{pi}]");
                for (a, name) in ["x", "y", "z"].iter().enumerate() {
                    if !range(&q.size[a], 0.5, 24.0) {
                        put(format!("{pp}.size[{a}]"), format!("size {name} must be [min, max] with 0.5 <= min <= max <= 24 (got {:?})", q.size[a]));
                    }
                    if !range(&q.offset[a], -(FEATURE_HALF as f32), FEATURE_HALF as f32) {
                        put(format!("{pp}.offset[{a}]"), format!("offset {name} must be [min, max] within -{FEATURE_HALF}..{FEATURE_HALF} (got {:?})", q.offset[a]));
                    }
                }
                if !range(&q.yaw, -360.0, 360.0) {
                    put(format!("{pp}.yaw"), format!("must be [min, max] degrees within -360..360 (got {:?})", q.yaw));
                }
                if !(q.noise.is_finite() && (0.0..=1.0).contains(&q.noise)) {
                    put(format!("{pp}.noise"), format!("must be between 0 and 1 (got {})", q.noise));
                }
                if !(q.chance.is_finite() && (0.0..=1.0).contains(&q.chance)) {
                    put(format!("{pp}.chance"), format!("must be between 0 and 1 (got {})", q.chance));
                }
                if q.material.is_empty() || q.material.len() > MAX_FEATURE_MIX {
                    put(format!("{pp}.material"), format!("1 to {MAX_FEATURE_MIX} blocks in the mix (got {})", q.material.len()));
                }
                if !q.material.is_empty() && !(q.material.iter().all(|m| m.weight.is_finite() && m.weight >= 0.0) && q.material.iter().map(|m| m.weight).sum::<f32>() > 0.0) {
                    put(format!("{pp}.material"), "the weights must be finite, not negative, and add up to more than 0".into());
                }
                for (mi, m) in q.material.iter().enumerate() {
                    if m.block != 0 && !crate::validate::is_generatable_block(m.block) {
                        put(format!("{pp}.material[{mi}].block"), format!("block {} can not be placed by world generation", m.block));
                    } else if let Some(why) = material_problem(m.block, f.placement.place, f.placement.replace) {
                        put(format!("{pp}.material[{mi}].block"), format!("block {} {why}", m.block));
                    }
                    if m.meta > 15 {
                        put(format!("{pp}.material[{mi}].meta"), format!("must be between 0 and 15 (got {})", m.meta));
                    }
                }
            }
        }
        let v = &f.variation;
        if !range(&v.scale, 0.25, 3.0) {
            put(format!("{p}.variation.scale"), format!("must be [min, max] with 0.25 <= min <= max <= 3 (got {:?})", v.scale));
        }
        if !(v.erosion.is_finite() && (0.0..=1.0).contains(&v.erosion)) {
            put(format!("{p}.variation.erosion"), format!("must be between 0 and 1 (got {})", v.erosion));
        }
        let pl = &f.placement;
        let pp = format!("{p}.placement");
        for (j, &b) in pl.biomes.iter().enumerate() {
            if !known_biome(b) {
                put(format!("{pp}.biomes[{j}]"), format!("unknown biome id {b}"));
            }
        }
        if pl.spread == Spread::Lattice && !(MIN_FEATURE_CELL..=MAX_FEATURE_CELL).contains(&pl.spacing) {
            put(format!("{pp}.spacing"), format!("must be between {MIN_FEATURE_CELL} and {MAX_FEATURE_CELL} blocks (got {})", pl.spacing));
        }
        if !(pl.chance.is_finite() && (0.0..=1.0).contains(&pl.chance)) {
            put(format!("{pp}.chance"), format!("must be between 0 and 1 (got {})", pl.chance));
        }
        if pl.spread == Spread::PerChunk && !(pl.count[1] >= pl.count[0] && pl.count[1] <= 16) {
            put(format!("{pp}.count"), format!("must be [min, max] with min <= max <= 16 (got {:?})", pl.count));
        }
        if !irange(&pl.sink, -16, 16) {
            put(format!("{pp}.sink"), format!("must be [min, max] within -16..16 (got {:?})", pl.sink));
        }
        if pl.place == Where::Floating && !irange(&pl.height, 0, 128) {
            put(format!("{pp}.height"), format!("must be [min, max] within 0..128 (got {:?})", pl.height));
        }
        if !irange(&pl.water_depth, 0, 128) {
            put(format!("{pp}.water_depth"), format!("must be [min, max] within 0..128 (got {:?})", pl.water_depth));
        }
        if let Some(s) = pl.slope_max {
            if !(0..=64).contains(&s) {
                put(format!("{pp}.slope_max"), format!("must be between 0 and 64 blocks (got {s})"));
            }
        }
        if let Some(r) = &pl.y_range {
            if !irange(r, -128, 511) {
                put(format!("{pp}.y_range"), format!("must be [min, max] within -128..511 (got {r:?})"));
            }
        }
        if !(0..=8).contains(&pl.foot) {
            put(format!("{pp}.foot"), format!("must be between 0 and 8 blocks (got {})", pl.foot));
        }
        if let Some(c) = &pl.cluster {
            if !(1..=MAX_CLUSTER_COUNT).contains(&c.count[0]) || c.count[1] < c.count[0] || c.count[1] > MAX_CLUSTER_COUNT {
                put(format!("{pp}.cluster.count"), format!("must be [min, max] within 1..{MAX_CLUSTER_COUNT} (got {:?})", c.count));
            }
            if !(c.radius.is_finite() && (0.0..=MAX_CLUSTER_RADIUS).contains(&c.radius)) {
                put(format!("{pp}.cluster.radius"), format!("must be between 0 and {MAX_CLUSTER_RADIUS} blocks (got {})", c.radius));
            }
        }
        // the lattice must be wide enough that the cells a chunk visits stay few
        if pl.reach() > 4 * pl.cell() as i32 {
            put(format!("{pp}.spacing"), format!("too tight for the size: a copy reaches {} blocks, so the cell must be at least {}", pl.reach(), (pl.reach() + 3) / 4));
        }
    }
    out
}
