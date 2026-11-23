//! `GenConfig`: every number the overworld generator reads (moved here from mc-core by WG-A3; mc-core re-exports it).
//!
//! `GenConfig::default()` (= `GenConfig::vanilla(BaseKind::VanillaDefault)`) holds exactly the constants the generator
//! used before it was parametrised, so a generator built from it makes byte-identical chunks (same `Random` draw order,
//! same integer / float types and casts: every field has the type of the literal it replaced). A config is plain data
//! (`Send + Sync`), shared as an `Arc` by the chunk source, the terrain workers and the population.
//!
//! Every type is serde-serialisable; unknown keys are refused. Partial files are completed from a base preset before
//! they are deserialised (see `document`), so a field never needs a serde default.

use serde::{Deserialize, Serialize};

/// The vanilla base a config starts from (the world generator type decides the layer stack's numbers).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BaseKind {
    /// 1.6.4 default world type.
    #[serde(rename = "vanilla-default")]
    VanillaDefault,
    /// 1.6.4 large biomes (the biome zoom is 6).
    #[serde(rename = "vanilla-large-biomes")]
    VanillaLargeBiomes,
    /// `default_1_1`: worlds from 1.1 (no jungle in the biome table).
    #[serde(rename = "vanilla-1-1")]
    Vanilla11,
}

impl BaseKind {
    pub const ALL: [BaseKind; 3] = [BaseKind::VanillaDefault, BaseKind::VanillaLargeBiomes, BaseKind::Vanilla11];

    /// The name used in the `base` key of a config file.
    pub fn name(self) -> &'static str {
        match self {
            BaseKind::VanillaDefault => "vanilla-default",
            BaseKind::VanillaLargeBiomes => "vanilla-large-biomes",
            BaseKind::Vanilla11 => "vanilla-1-1",
        }
    }

    pub fn from_name(name: &str) -> Option<BaseKind> {
        Self::ALL.into_iter().find(|b| b.name() == name)
    }
}

/// Vanilla biome ids the vanilla tables use.
pub mod biome {
    pub const OCEAN: i32 = 0;
    pub const PLAINS: i32 = 1;
    pub const DESERT: i32 = 2;
    pub const EXTREME_HILLS: i32 = 3;
    pub const FOREST: i32 = 4;
    pub const TAIGA: i32 = 5;
    pub const SWAMPLAND: i32 = 6;
    pub const ICE_PLAINS: i32 = 12;
    pub const JUNGLE: i32 = 21;
    /// The highest vanilla biome id.
    pub const LAST_VANILLA: i32 = 22;
}

/// The class of a `Biome.BY_ID` entry (`<Kind>Biome`): decides `pickTree`, `pickPlant` and `decorate`.
/// (`StoneBeach` is the class of PLAINS in these mappings.)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BiomeKind {
    Beach,
    Desert,
    ExtremeHills,
    Forest,
    Hell,
    Ice,
    Jungle,
    Mushroom,
    Ocean,
    River,
    StoneBeach,
    Swamp,
    Taiga,
    TheEnd,
}

/// The whole generator configuration.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct GenConfig {
    pub terrain: TerrainConfig,
    pub surface: SurfaceConfig,
    pub layers: LayerConfig,
    pub carvers: CarverConfig,
    /// The per-biome decorator table (attempt counts), one entry per biome id.
    pub decorators: Vec<BiomeDecorator>,
    pub decoration: DecorationRules,
    /// The ores, in placement order (`FeatureDecorator.placeVeins`).
    pub ores: Vec<OreSpec>,
    pub biome_extras: BiomeExtras,
    pub features: FeatureConfig,
    pub structures: StructureConfig,
    /// Below the bedrock layer (WG-D8): the deep band of a world with a deeper bottom. Left out of the config hash while it holds its default.
    #[serde(default)]
    pub deep: DeepConfig,
    /// Vertical biomes (WG-E1): the rules that put a band biome into the 4x4x4 cells of a chunk, first match wins. Empty (the default,
    /// and vanilla) = no band biomes. Left out of the config hash while empty.
    #[serde(default)]
    pub bands: Vec<BandRule>,
    /// The definitions of the band biomes the rules name (colours, climate, surface, decoration, spawn lists). The client is sent these (WG-E2).
    #[serde(default)]
    pub band_biomes: Vec<BandBiome>,
    /// Rock formations (WG-FORM): sea stacks, buttes, spires, arches and boulders written into the raw chunk. Empty (the default, and vanilla) = none;
    /// left out of the document and the config hash while empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub formations: Vec<crate::formations::Formation>,
    /// Custom features (the Studio's feature builder): boulders, rock piles, fallen logs, arches... built from shape primitives and scattered by
    /// placement rules (`custom_features.rs`). Empty (the default, and vanilla) = none; left out of the document and the config hash while empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom_features: Vec<crate::custom_features::CustomFeature>,
    /// The Beta 1.7.3 terrain mode (WG-BETA-1, `mc-core/src/beta/`): the whole world is made by the b1.7.3 generator (its terrain, caves and population,
    /// with the 11 `beta_*` biomes of [`BandBiome::beta_set`]). `None` (the default, and vanilla) = the 1.6.4 generator; left out of the document and
    /// the config hash while `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beta: Option<BetaTerrain>,
}

/// The settings of the Beta 1.7.3 terrain mode. Nothing to choose yet (a later slice adds the region mode's `y_shift` and the structure switch).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BetaTerrain {}

impl GenConfig {
    /// The vanilla 1.6.4 config of a base (the base decides the layer stack's numbers). Takes anything that converts
    /// to a [`BaseKind`] (mc-core converts its `WorldGeneratorType`).
    pub fn vanilla(base: impl Into<BaseKind>) -> Self {
        let base = base.into();
        Self {
            terrain: TerrainConfig::default(),
            surface: SurfaceConfig::default(),
            layers: LayerConfig::vanilla(base),
            carvers: CarverConfig::default(),
            decorators: crate::vanilla::decorators(),
            decoration: DecorationRules::default(),
            ores: OreSpec::vanilla(),
            biome_extras: BiomeExtras::default(),
            features: FeatureConfig::default(),
            structures: StructureConfig::default(),
            deep: DeepConfig::default(),
            bands: Vec::new(),
            band_biomes: Vec::new(),
            formations: Vec::new(),
            custom_features: Vec::new(),
            beta: None,
        }
    }

    /// WG-G2: the default Deep of a world with a deep band. When `deep.enabled` and no band rule reaches below y 0, adds the band biome `the_deep` (the
    /// next free id from 40 up; an existing biome of that name is kept as it is) and the rule `below 0 -> the_deep`. Configs that already have a rule under
    /// y 0 are not touched. Returns whether anything was added.
    pub fn ensure_deep_biome(&mut self) -> bool {
        if !self.deep.enabled || self.bands.iter().any(BandRule::covers_below_zero) {
            return false;
        }
        if self.band_biome_named(BandBiome::THE_DEEP).is_none() {
            let Some(id) = (crate::biome_registry::FIRST_CUSTOM_BIOME as i32..=crate::biome_registry::LAST_CUSTOM_BIOME as i32).find(|i| self.band_biomes.iter().all(|b| b.id != *i)) else {
                return false;
            };
            self.band_biomes.push(BandBiome::the_deep(id));
        }
        // (no existing rule reaches under 0, so the place in the list does not matter)
        self.bands.push(BandRule::the_deep());
        true
    }

    /// The band biome with this id (WG-E1).
    pub fn band_biome(&self, id: i32) -> Option<&BandBiome> {
        self.band_biomes.iter().find(|b| b.id == id)
    }

    /// The band biome with this name (WG-E1).
    pub fn band_biome_named(&self, name: &str) -> Option<&BandBiome> {
        self.band_biomes.iter().find(|b| b.name == name)
    }

    /// A custom biome has two class keys: its own `kind` (what the editor's Class row writes) and its decorator's (what generation reads for the
    /// tree and plant choice and the class extras). This copies the first into the second, so the Class the editor shows is the one that generates.
    /// Vanilla biomes have no entry and are untouched.
    pub fn sync_biome_classes(&mut self) {
        for b in &mut self.band_biomes {
            b.decorator.kind = b.kind;
        }
    }

    /// The decorator of a biome id.
    pub fn decorator(&self, biome: i32) -> &BiomeDecorator {
        self.decorators
            .iter()
            .find(|d| d.biome == biome)
            // (WG-F1) a custom surface biome carries its own decorator
            .or_else(|| self.band_biome(biome).map(|b| &b.decorator))
            // (a biome id with no decorator, e.g. a custom biome whose definition was removed from the config: plains', never a panic)
            .or_else(|| self.decorators.iter().find(|d| d.biome == 1))
            .unwrap_or_else(|| panic!("no decorator for biome {biome} (and no plains decorator)"))
    }
}

impl Default for GenConfig {
    fn default() -> Self {
        Self::vanilla(BaseKind::VanillaDefault)
    }
}

/// `ChunkProviderGenerate`: the density grid and its noise.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct TerrainConfig {
    /// Water fills air below this y (63), also the surface rules' sea level.
    pub sea_level: i32,
    /// Octaves of the noise sets, in construction order: min limit, max limit, main, surface, scale, depth, forest.
    pub octaves: [usize; 7],
    pub horizontal_scale: f64,
    pub vertical_scale: f64,
    /// The main noise is sampled at `horizontal_scale / main_xz_div` (and `vertical_scale / main_y_div`).
    pub main_xz_div: f64,
    pub main_y_div: f64,
    /// Horizontal scale of the depth noise (both axes).
    pub depth_scale: f64,
    pub depth_div: f64,
    /// `min / limit_div`, `max / limit_div`.
    pub limit_div: f64,
    /// `(main / main_div + 1) / 2` blends min and max.
    pub main_div: f64,
    /// `weight = kernel_base / sqrt(i * i + j * j + kernel_eps)` over the 5x5 biome kernel.
    pub kernel_base: f32,
    pub kernel_eps: f32,
    /// `weight /= base_height + height_weight_offset`; halved where the neighbour is higher than the centre.
    pub height_weight_offset: f32,
    pub variation_mul: f32,
    pub variation_add: f32,
    /// `height = (height * height_mul - height_sub) / height_div`.
    pub height_mul: f32,
    pub height_sub: f32,
    pub height_div: f32,
    /// How much the depth noise moves the height (`d * depth_influence`).
    pub depth_influence: f64,
    /// `(k - centre) * falloff * ...`: stronger falloff squeezes the terrain (12).
    pub falloff: f64,
    /// Falloff below the centre is multiplied by this (4).
    pub falloff_below_mult: f64,
    /// The top `top_blend` cells of the grid are faded to `top_value`.
    pub top_blend: i32,
    pub top_value: f64,
    /// Tall terrain (WG-D7): the density grid reaches up to this y (128 = the vanilla 17-row grid; a multiple of 16). The world's own
    /// top still caps it (a vanilla-bounds world stops at 256). Higher values add rows above the vanilla grid; a chunk whose columns
    /// are certainly air above some row does not evaluate them.
    #[serde(default = "default_max_height")]
    pub max_height: i32,
    /// Tall terrain (WG-D7): how much higher the peaks of rough biomes (high height variation) reach. 1 = vanilla. The column is
    /// stretched upwards from the sea level by `1 + (height_scale - 1) * roughness`, `roughness` rising from 0 to 1 between a
    /// variation of 0.5 and 1.4 (plains and forests keep their height, extreme hills grow).
    #[serde(default = "default_height_scale")]
    pub height_scale: f64,
}

/// `TerrainConfig::max_height` of vanilla.
pub const VANILLA_MAX_HEIGHT: i32 = 128;
fn default_max_height() -> i32 {
    VANILLA_MAX_HEIGHT
}
fn default_height_scale() -> f64 {
    1.0
}

impl Default for TerrainConfig {
    fn default() -> Self {
        Self {
            sea_level: 63,
            octaves: [16, 16, 8, 4, 10, 16, 8],
            horizontal_scale: 684.412,
            vertical_scale: 684.412,
            main_xz_div: 80.0,
            main_y_div: 160.0,
            depth_scale: 200.0,
            depth_div: 8000.0,
            limit_div: 512.0,
            main_div: 10.0,
            kernel_base: 10.0,
            kernel_eps: 0.2,
            height_weight_offset: 2.0,
            variation_mul: 0.9,
            variation_add: 0.1,
            height_mul: 4.0,
            height_sub: 1.0,
            height_div: 8.0,
            depth_influence: 0.2,
            falloff: 12.0,
            falloff_below_mult: 4.0,
            top_blend: 4,
            top_value: -10.0,
            max_height: VANILLA_MAX_HEIGHT,
            height_scale: 1.0,
        }
    }
}

/// `buildSurfaces`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SurfaceConfig {
    /// The surface depth noise scale (`0.03125`; the noise is sampled at twice it).
    pub noise_scale: f64,
    /// `depth = noise / depth_div + depth_base + random * depth_rand`.
    pub depth_div: f64,
    pub depth_base: f64,
    pub depth_rand: f64,
    /// Bedrock where `y <= nextInt(bedrock_thickness)`.
    pub bedrock_thickness: i32,
    /// Biomes colder than this freeze the water at sea level to ice.
    pub ice_temperature: f32,
    /// The beach band: the biome's own top/filler blocks are used from `sea - shore_below` to `sea + shore_above`.
    pub shore_below: i32,
    pub shore_above: i32,
    /// Tall terrain (WG-D7): ground at or above this y gets a layer of snow (0 = none, vanilla).
    #[serde(default)]
    pub snow_line: i32,
}

impl Default for SurfaceConfig {
    fn default() -> Self {
        Self {
            noise_scale: 0.03125,
            depth_div: 3.0,
            depth_base: 3.0,
            depth_rand: 0.25,
            bedrock_thickness: 5,
            ice_temperature: 0.15,
            shore_below: 4,
            shore_above: 1,
            snow_line: 0,
        }
    }
}

/// The GenLayer biome stack (`Layer.init`).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct LayerConfig {
    /// `BiomeInit`'s table: `(biome id, weight)`; a pick draws `nextInt(sum of weights)`, so weights of 1 are the
    /// original's `nextInt(length)`.
    #[serde(with = "crate::decimal::pairs")]
    pub biome_table: Vec<(i32, f64)>,
    /// The snowy regions keep a taiga pick and turn every other pick into `cold_fallback`.
    pub cold_keep: i32,
    pub cold_fallback: i32,
    /// Zooms after `BiomeInit` (2).
    pub biome_zooms: i32,
    /// Zooms of the hills / biome branch (4; 6 for large biomes): the biome size.
    pub zoom_count: i32,
    /// The river branch zooms `zoom_count + river_zoom_extra` times (2).
    pub river_zoom_extra: i32,
    /// `IslandLayer`: land where `nextInt(island_chance) == 0` (10).
    #[serde(with = "crate::decimal::num")]
    pub island_chance: f64,
    /// `AddSnowyBiomes`: ice plains where `nextInt(snowy_chance) == 0` (5).
    #[serde(with = "crate::decimal::num")]
    pub snowy_chance: f64,
    /// `AddMushroomIsland`: `nextInt(mushroom_chance) == 0` in open ocean (100).
    #[serde(with = "crate::decimal::num")]
    pub mushroom_chance: f64,
    /// `RegionHills`: a hill where `nextInt(hills_chance) == 0` (3).
    #[serde(with = "crate::decimal::num")]
    pub hills_chance: f64,
    /// Custom surface biomes picked next to the table's biomes in `BiomeInit` (WG-F1). Empty (vanilla) = the table alone; left out of the config
    /// hash while empty.
    #[serde(default)]
    pub placements: Vec<BiomePlacement>,
    /// Rare variants like the mushroom island (WG-F1): a biome that replaces a cell of a parent biome with odds, inside a big enough region.
    #[serde(default)]
    pub rare_variants: Vec<RareVariant>,
    /// Sub-biome rules like the hills (WG-F1): a parent biome's cell becomes the sub-biome with odds when its four neighbours are the parent too.
    #[serde(default)]
    pub sub_biomes: Vec<SubBiomeRule>,
    /// Per-biome size (WG-BS): how large the patches of one biome are compared with the default, whatever the global size (`zoom_count`). Empty
    /// (vanilla) = every biome as the stack makes it; left out of the hash while empty (like the placement lists). Doc: `docs/extensions/wg-biome-size.md`.
    #[serde(default)]
    pub biome_sizes: Vec<BiomeSize>,
    /// Rare multi-biome regions (WG-REGION, `docs/extensions/worldgen/PRESETS-2.md` 3.1). Empty (vanilla) = no region layer object in the stack; left out
    /// of the file and the hash while empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub regions: Vec<crate::regions::RegionDef>,
    /// Shore variants (WG-REGION, 3.3): the land within some width of the ocean becomes another biome along chosen stretches of coast (cliff coasts).
    /// Empty = the vanilla beach strip alone; left out while empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shore_variants: Vec<crate::regions::ShoreVariant>,
    /// River handling per biome (normal / avoid / valley / canyon). Empty = vanilla rivers everywhere; left out while empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub biome_rivers: Vec<crate::regions::BiomeRivers>,
    /// WG-F3, the Studio's test bed only: one biome forced into a disc of the layer stack's output. Never serialised, never part of the hash, never set
    /// by a server or a saved world; `None` (always, outside the Studio's builder preview) builds the stack of the config alone.
    #[serde(skip)]
    pub test_bed: Option<ForceBiome>,
    /// ST-ONBOARD, the Studio's Region-place tool only: regions forced into the world for the preview, `(definition index, centre x, centre z)`. The
    /// definition's own draws (radius, shape, interior) apply, its chance and land / climate tests do not. Never serialised, never part of the hash,
    /// never set by a server or a saved world; empty (always, outside the Studio's preview) leaves the placement of the config alone.
    #[serde(skip)]
    pub test_regions: Vec<(usize, i32, i32)>,
}

/// A biome forced into a disc of block coordinates (WG-F3 test bed): every 1/4-resolution cell of the stack's output whose centre lies within
/// `radius` blocks of (`cx`, `cz`) becomes `biome`; the rest is the layer stack unchanged. `radius <= 0` forces nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ForceBiome {
    pub biome: i32,
    pub cx: i32,
    pub cz: i32,
    pub radius: i32,
}

impl ForceBiome {
    /// Whether the biome cell (1/4-resolution coordinates) is forced. The cell's centre is its block 4 * c + 2.
    #[inline]
    pub fn forces_cell(&self, cell_x: i32, cell_z: i32) -> bool {
        let dx = cell_x as i64 * 4 + 2 - self.cx as i64;
        let dz = cell_z as i64 * 4 + 2 - self.cz as i64;
        dx * dx + dz * dz <= self.radius as i64 * self.radius as i64
    }
}

/// Which of `BiomeInit`'s two groups a placed biome joins: the temperate regions (every land cell of the island layers), the snowy regions
/// (cells `AddSnowyBiomes` marked: only a taiga pick and the placed cold biomes survive there, the rest becomes `cold_fallback`), or both.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Climate {
    Temperate,
    Cold,
    Any,
}

impl Climate {
    pub const ALL: [Climate; 3] = [Climate::Temperate, Climate::Cold, Climate::Any];

    pub fn name(self) -> &'static str {
        match self {
            Climate::Temperate => "temperate",
            Climate::Cold => "cold",
            Climate::Any => "any",
        }
    }

    pub fn in_temperate(self) -> bool {
        matches!(self, Climate::Temperate | Climate::Any)
    }

    pub fn in_cold(self) -> bool {
        matches!(self, Climate::Cold | Climate::Any)
    }
}

/// A custom biome in `BiomeInit`'s weighted pick (WG-F1): `biome` (the id of a `band_biomes` entry) is one more row of the table of the group(s) in
/// `climate`, with `weight` against the table's weights (a vanilla biome has 1).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct BiomePlacement {
    pub biome: i32,
    pub climate: Climate,
    #[serde(with = "crate::decimal::num")]
    pub weight: f64,
}

/// A rare variant like the mushroom island (WG-F1), judged on the `BiomeInit` grid (one cell = 256 blocks, a quarter of the way up the zooms).
/// A cell whose biome is one of `parents` becomes `biome` with chance 1 in `odds`, if every cell within `min_size` cells (a square) round it is
/// the parent itself or one of `neighbours`. The mushroom island is: parents `[0]` (ocean), odds 100, min size 1.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RareVariant {
    /// The variant's id (a `band_biomes` entry).
    pub biome: i32,
    #[serde(with = "crate::decimal::num")]
    pub odds: f64,
    pub parents: Vec<i32>,
    /// Biomes besides the parent that may surround the pick (empty = only the parent).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub neighbours: Vec<i32>,
    /// The square round the cell that must be parent / neighbour: 0 = no constraint, 1 = the 3x3 cells (768 blocks), 2 = 5x5 ...
    pub min_size: i32,
    /// Where the variant borders the ocean this biome replaces the beach (the mushroom island's shore). Absent = the vanilla beach.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shore: Option<i32>,
}

/// A sub-biome rule like the hills (WG-F1), judged on the grid of `RegionHills` (one cell = 64 blocks): a cell of `parent` whose four
/// neighbours are `parent` too becomes `biome` with chance 1 in `odds`. The first rule that hits wins; the vanilla hills run first.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SubBiomeRule {
    pub parent: i32,
    pub biome: i32,
    #[serde(with = "crate::decimal::num")]
    pub odds: f64,
}

/// The smallest and largest per-biome size factor (patch width compared with the default).
pub const BIOME_SIZE_MIN: f64 = 0.25;
pub const BIOME_SIZE_MAX: f64 = 4.0;

/// A biome's size factor (WG-BS): `2` = patches twice as wide (and high) as the stack makes them, `0.5` = half as wide. Above 1 the biome is
/// decided on a coarser grid (same share of the land, bigger patches, see `mc_core::biome_layer`); below 1 its patches are cut into pieces
/// of that size (a smaller share of the land: raise its weight to compensate). 1 = no entry needed.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct BiomeSize {
    /// A vanilla biome id or a surface biome of this config.
    pub biome: i32,
    #[serde(with = "crate::decimal::num")]
    pub size: f64,
    /// Growing sizes decide a coarse cell by the biome's share of the pick table (WORLDGEN-FIX-B). Documents from before that fix have no
    /// flag (false) and keep the older representative rule, so their worlds do not get seams; the Studio writes true.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub share_draw: bool,
}

impl LayerConfig {
    /// The size factor of `biome` (1 when it has no entry).
    pub fn size_of(&self, biome: i32) -> f64 {
        self.biome_sizes.iter().find(|s| s.biome == biome).map_or(1.0, |s| s.size)
    }

    pub fn vanilla(base: impl Into<BaseKind>) -> Self {
        use biome::*;
        let base = base.into();
        let list: &[i32] = if base == BaseKind::Vanilla11 {
            &[DESERT, FOREST, EXTREME_HILLS, SWAMPLAND, PLAINS, TAIGA]
        } else {
            &[DESERT, FOREST, EXTREME_HILLS, SWAMPLAND, PLAINS, TAIGA, JUNGLE]
        };
        Self {
            biome_table: list.iter().map(|&b| (b, 1.0)).collect(),
            cold_keep: TAIGA,
            cold_fallback: ICE_PLAINS,
            biome_zooms: 2,
            zoom_count: if base == BaseKind::VanillaLargeBiomes { 6 } else { 4 },
            river_zoom_extra: 2,
            island_chance: 10.0,
            snowy_chance: 5.0,
            mushroom_chance: 100.0,
            hills_chance: 3.0,
            placements: Vec::new(),
            rare_variants: Vec::new(),
            sub_biomes: Vec::new(),
            biome_sizes: Vec::new(),
            regions: Vec::new(),
            shore_variants: Vec::new(),
            biome_rivers: Vec::new(),
            test_bed: None,
            test_regions: Vec::new(),
        }
    }

    /// Whether the config places any custom biome (any of the three lists).
    pub fn has_custom_placement(&self) -> bool {
        !(self.placements.is_empty() && self.rare_variants.is_empty() && self.sub_biomes.is_empty())
    }

    /// `BiomeInit`'s table for one group: the table's rows, then the placements of that group (WG-F1). Without placements it is `biome_table`.
    pub fn group_table(&self, cold: bool) -> Vec<(i32, f64)> {
        let mut t = self.biome_table.clone();
        t.extend(self.placements.iter().filter(|p| if cold { p.climate.in_cold() } else { p.climate.in_temperate() }).map(|p| (p.biome, p.weight)));
        t
    }

    /// The placed biomes the snowy regions keep (besides `cold_keep`).
    pub fn cold_kept(&self) -> Vec<i32> {
        self.placements.iter().filter(|p| p.climate.in_cold()).map(|p| p.biome).collect()
    }

    /// The table with every biome repeated by its (whole) weight: `expanded[nextInt(len)]` is the weighted pick.
    pub fn expanded_table(&self) -> Vec<i32> {
        self.biome_table.iter().flat_map(|&(b, w)| std::iter::repeat_n(b, w.max(0.0) as usize)).collect()
    }

    /// The pick table of `BiomeInit` (WG-DEC): whole weights draw as before, fractional ones by cumulative weight.
    pub fn pick_table(&self) -> crate::decimal::PickTable {
        crate::decimal::PickTable::new(&self.biome_table)
    }
}

/// Caves and ravines.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CarverConfig {
    /// How many chunks around the chunk a carver start can lie (8).
    pub range: i32,
    pub caves: CaveConfig,
    pub ravines: RavineConfig,
    /// Carved cells below this y become flowing lava (10).
    pub lava_level: i32,
    /// Carving stops at this y (120).
    pub max_y: i32,
    /// What carved cells below `lava_level` become (WG-F6): lava as in 1.6.4, or water, or air. Left out of the config hash while lava.
    #[serde(default = "crate::caves::Fill::lava")]
    pub liquid: crate::caves::Fill,
    /// Carvers in addition to the caves and ravines (WG-F6): large caverns, noise caves, shafts. Empty (vanilla) = none; left out of the hash while empty.
    #[serde(default)]
    pub extra: Vec<crate::caves::ExtraCarver>,
}

impl Default for CarverConfig {
    fn default() -> Self {
        Self {
            range: 8,
            caves: CaveConfig::default(),
            ravines: RavineConfig::default(),
            lava_level: 10,
            max_y: 120,
            liquid: crate::caves::Fill::Lava,
            extra: Vec::new(),
        }
    }
}

/// `CaveWorldCarver.place`.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CaveConfig {
    pub enabled: bool,
    /// Caves per start: `nextInt(nextInt(nextInt(count_max) + 1) + 1)` (40).
    pub count_max: i32,
    /// Only one start in `rarity` has caves (15).
    #[serde(with = "crate::decimal::num")]
    pub rarity: f64,
    /// A cave starts at `nextInt(nextInt(y_span) + y_off)` (120, 8).
    pub y_span: i32,
    pub y_off: i32,
    /// One cave in `room_chance` has a round room (4).
    #[serde(with = "crate::decimal::num")]
    pub room_chance: f64,
    /// A room adds `nextInt(extra_tunnels)` tunnels (4).
    pub extra_tunnels: i32,
    /// A factor on the width of the tunnels and rooms (WG-F6, 1 = vanilla; left out of the hash at 1).
    #[serde(default = "one")]
    pub size: f64,
}

fn one() -> f64 {
    1.0
}

impl Default for CaveConfig {
    fn default() -> Self {
        Self { enabled: true, count_max: 40, rarity: 15.0, y_span: 120, y_off: 8, room_chance: 4.0, extra_tunnels: 4, size: 1.0 }
    }
}

/// `RavineWorldCarver.place`.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RavineConfig {
    pub enabled: bool,
    /// One start in `rarity` has a ravine (50).
    #[serde(with = "crate::decimal::num")]
    pub rarity: f64,
    /// Starts at `nextInt(nextInt(y_span) + y_off) + y_min` (40, 8, 20).
    pub y_span: i32,
    pub y_off: i32,
    pub y_min: i32,
    /// Height of the ellipsoid over its width (3).
    pub height_ratio: f64,
    /// A factor on the width of the ravine (WG-F6, 1 = vanilla; left out of the hash at 1).
    #[serde(default = "one")]
    pub size: f64,
}

impl Default for RavineConfig {
    fn default() -> Self {
        Self { enabled: true, rarity: 50.0, y_span: 40, y_off: 8, y_min: 20, height_ratio: 3.0, size: 1.0 }
    }
}

/// One biome's `FeatureDecorator` counts (attempts per chunk; negative counts mean none). The same fields as
/// `decorator_table::DecoratorProps`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct BiomeDecorator {
    pub biome: i32,
    pub kind: BiomeKind,
    #[serde(with = "crate::decimal::num")]
    pub lily_pad_attempts: f64,
    #[serde(with = "crate::decimal::num")]
    pub tree_attempts: f64,
    #[serde(with = "crate::decimal::num")]
    pub flower_attempts: f64,
    #[serde(with = "crate::decimal::num")]
    pub grass_attempts: f64,
    #[serde(with = "crate::decimal::num")]
    pub dead_bush_attempts: f64,
    #[serde(with = "crate::decimal::num")]
    pub mushroom_attempts: f64,
    #[serde(with = "crate::decimal::num")]
    pub sugarcane_attempts: f64,
    #[serde(with = "crate::decimal::num")]
    pub cactus_attempts: f64,
    #[serde(with = "crate::decimal::num")]
    pub gravel_patch_attempts: f64,
    #[serde(with = "crate::decimal::num")]
    pub sand_patch_attempts: f64,
    #[serde(with = "crate::decimal::num")]
    pub clay_patch_attempts: f64,
    #[serde(with = "crate::decimal::num")]
    pub huge_mushroom_attempts: f64,
    pub place_lakes: bool,
    /// A water lake in a chunk whose biome this is: 1 chunk in this many; 0 = none. Absent = `features.water_lake_chance`
    /// (and vanilla's no-lakes-in-deserts rule); a number here replaces both, desert included.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::decimal::opt_num")]
    pub water_lake_chance: Option<f64>,
    /// A lava lake in a chunk whose biome this is: 1 chunk in this many; 0 = none. Absent = `features.lava_lake_chance`.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::decimal::opt_num")]
    pub lava_lake_chance: Option<f64>,
    /// Studio audit C: the vanilla caves (`carvers.caves`) in the columns of this biome, as a multiple of the world's: 0 = none, 0.5 = half
    /// of the cave systems, 2 = twice as many (0 to [`MAX_CARVE_AMOUNT`]). Absent = 1, the world's caves exactly (vanilla). A cave system
    /// that crosses into a biome with a smaller amount stops at the border. Read in the overworld's surface columns only (not the deep).
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::decimal::opt_num")]
    pub cave_amount: Option<f64>,
    /// Studio audit C: the vanilla ravines (`carvers.ravines`) in the columns of this biome, as [`cave_amount`](Self::cave_amount). Absent = 1.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "crate::decimal::opt_num")]
    pub ravine_amount: Option<f64>,
    /// Studio audit C: whether the built-in surface ruins (`structures.surface_ruins`) may start in this biome. Absent = their own biome
    /// lists (grassy vanilla land; none in a custom biome); `true` = they may start here too; `false` = never here. The world switch
    /// `structures.surface_ruins` still has to be on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface_ruins: Option<bool>,
}

/// The largest per-biome cave or ravine amount (`BiomeDecorator::cave_amount`): four times the world's caves.
pub const MAX_CARVE_AMOUNT: f64 = 4.0;

impl BiomeDecorator {
    /// Whether this row sets any of the per-biome switches of format 3 (cave / ravine amount, surface ruins).
    pub fn uses_format_3(&self) -> bool {
        self.cave_amount.is_some() || self.ravine_amount.is_some() || self.surface_ruins.is_some()
    }
}

/// A height range `[min, max)` drawn as `nextInt(max - min) + min`.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct YRange {
    pub min: i32,
    pub max: i32,
}

impl YRange {
    pub const fn new(min: i32, max: i32) -> Self {
        Self { min, max }
    }
}

/// The numbers shared by all biomes in `FeatureDecorator.decorate()` (after the ores).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DecorationRules {
    /// Sand patch (block 12, size 7), clay patch (size 4); the gravel loop places the sand patch too (vanilla bug,
    /// kept: `gravel_block` is 12).
    pub sand_size: i32,
    pub clay_size: i32,
    pub gravel_block: i32,
    pub gravel_size: i32,
    /// One more tree with chance 1 in this (10).
    #[serde(with = "crate::decimal::num")]
    pub extra_tree_chance: f64,
    /// After each flower, a second kind with chance 1 in this (4).
    #[serde(with = "crate::decimal::num")]
    pub second_flower_chance: f64,
    pub flower_y: YRange,
    pub grass_y: YRange,
    pub dead_bush_y: YRange,
    pub lily_pad_y: YRange,
    pub mushroom_y: YRange,
    pub sugarcane_y: YRange,
    pub cactus_y: YRange,
    pub pumpkin_y: YRange,
    /// The attempts of the sugar cane loop every biome has (10).
    #[serde(with = "crate::decimal::num")]
    pub extra_sugarcane_attempts: f64,
    /// A pumpkin patch with chance 1 in this (32).
    #[serde(with = "crate::decimal::num")]
    pub pumpkin_chance: f64,
    /// The mushroom chances: brown 1 in 4, red 1 in 8, per attempt and once per chunk.
    #[serde(with = "crate::decimal::num")]
    pub brown_mushroom_chance: f64,
    #[serde(with = "crate::decimal::num")]
    pub red_mushroom_chance: f64,
}

impl Default for DecorationRules {
    fn default() -> Self {
        let y = YRange::new(0, 128);
        Self {
            sand_size: 7,
            clay_size: 4,
            gravel_block: 12,
            gravel_size: 7,
            extra_tree_chance: 10.0,
            second_flower_chance: 4.0,
            flower_y: y,
            grass_y: y,
            dead_bush_y: y,
            lily_pad_y: y,
            mushroom_y: y,
            sugarcane_y: y,
            cactus_y: y,
            pumpkin_y: y,
            extra_sugarcane_attempts: 10.0,
            pumpkin_chance: 32.0,
            brown_mushroom_chance: 4.0,
            red_mushroom_chance: 8.0,
        }
    }
}

/// How an ore's height is drawn.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OreDist {
    /// `nextInt(max - min) + min`.
    Linear,
    /// `nextInt(max) + nextInt(max) + (min - max)`: a triangle around `min` (lapis: min 16, max 16).
    Triangular,
}

/// One ore (`placeVeinLinear` / `placeVeinTriangular`): `count` veins of up to `size` blocks of `block` per chunk,
/// replacing stone.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct OreSpec {
    pub block: i32,
    pub size: i32,
    #[serde(with = "crate::decimal::num")]
    pub count: f64,
    pub min_y: i32,
    pub max_y: i32,
    pub dist: OreDist,
    /// WG-G1: the rate across y (piecewise linear, relative density) inside the heights `dist` draws; vein heights are drawn from it. Absent = `dist` as before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curve: Option<Vec<crate::ores::OreCurvePoint>>,
    /// WG-G1: multipliers per ore block by exposure to air. Absent = every block as before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exposure: Option<crate::ores::OreExposure>,
}

impl OreSpec {
    /// Dirt, gravel, coal, iron, gold, redstone, diamond (linear), lapis (triangular), in vanilla order.
    pub fn vanilla() -> Vec<OreSpec> {
        let l = |block, size, count, min_y, max_y| OreSpec::plain(block, size, count, min_y, max_y, OreDist::Linear);
        vec![
            l(3, 32, 20.0, 0, 128),
            l(13, 32, 10.0, 0, 128),
            l(16, 16, 20.0, 0, 128),
            l(15, 8, 20.0, 0, 64),
            l(14, 8, 2.0, 0, 32),
            l(73, 7, 8.0, 0, 16),
            l(56, 7, 1.0, 0, 16),
            OreSpec::plain(21, 6, 1.0, 16, 16, OreDist::Triangular),
        ]
    }
}

/// The extras of single biome classes.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct BiomeExtras {
    /// Deserts: a well with chance 1 in this (1000).
    #[serde(with = "crate::decimal::num")]
    pub desert_well_chance: f64,
    /// Extreme hills: `emerald_base + nextInt(emerald_extra)` emerald attempts at `nextInt(emerald_y_span) + emerald_y_min`.
    #[serde(with = "crate::decimal::num")]
    pub emerald_base: f64,
    pub emerald_extra: i32,
    pub emerald_y_span: i32,
    pub emerald_y_min: i32,
    /// Extreme hills: silverfish veins (monster egg, size 8) below y 64.
    #[serde(with = "crate::decimal::num")]
    pub silverfish_count: f64,
    pub silverfish_size: i32,
    pub silverfish_max_y: i32,
    /// Jungles: vine attempts (50) at y 64.
    #[serde(with = "crate::decimal::num")]
    pub jungle_vines: f64,
}

impl Default for BiomeExtras {
    fn default() -> Self {
        Self {
            desert_well_chance: 1000.0,
            emerald_base: 3.0,
            emerald_extra: 6,
            emerald_y_span: 28,
            emerald_y_min: 4,
            silverfish_count: 7.0,
            silverfish_size: 8,
            silverfish_max_y: 64,
            jungle_vines: 50.0,
        }
    }
}

/// Lakes, dungeons and springs.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FeatureConfig {
    /// A water lake with chance 1 in this (4), not in deserts, at `nextInt(lake_y)`; 0 = no water lakes. A biome's own
    /// `water_lake_chance` replaces it.
    #[serde(with = "crate::decimal::num")]
    pub water_lake_chance: f64,
    pub water_lake_y: i32,
    /// A lava lake with chance 1 in this (8; 0 = no lava lakes; a biome's own `lava_lake_chance` replaces it), at `nextInt(nextInt(lava_lake_span) + lava_lake_off)`; above
    /// `lava_lake_surface` only with chance 1 in `lava_lake_surface_chance` (63, 10).
    #[serde(with = "crate::decimal::num")]
    pub lava_lake_chance: f64,
    pub lava_lake_span: i32,
    pub lava_lake_off: i32,
    pub lava_lake_surface: i32,
    #[serde(with = "crate::decimal::num")]
    pub lava_lake_surface_chance: f64,
    #[serde(with = "crate::decimal::num")]
    pub dungeon_attempts: f64,
    pub dungeon_y: i32,
    pub water_spring: WaterSpring,
    pub lava_spring: LavaSpring,
}

impl Default for FeatureConfig {
    fn default() -> Self {
        Self {
            water_lake_chance: 4.0,
            water_lake_y: 128,
            lava_lake_chance: 8.0,
            lava_lake_span: 120,
            lava_lake_off: 8,
            lava_lake_surface: 63,
            lava_lake_surface_chance: 10.0,
            dungeon_attempts: 8.0,
            dungeon_y: 128,
            water_spring: WaterSpring::default(),
            lava_spring: LavaSpring::default(),
        }
    }
}

/// `LiquidFallFeature(water)` attempts: `count` at `nextInt(nextInt(span) + off)`.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct WaterSpring {
    #[serde(with = "crate::decimal::num")]
    pub count: f64,
    pub span: i32,
    pub off: i32,
}

impl Default for WaterSpring {
    fn default() -> Self {
        Self { count: 50.0, span: 120, off: 8 }
    }
}

/// `LiquidFallFeature(lava)` attempts: `count` at `nextInt(nextInt(nextInt(span) + off) + off2)`.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct LavaSpring {
    #[serde(with = "crate::decimal::num")]
    pub count: f64,
    pub span: i32,
    pub off: i32,
    pub off2: i32,
}

impl Default for LavaSpring {
    fn default() -> Self {
        Self { count: 20.0, span: 112, off: 8, off2: 8 }
    }
}

/// The structure features that start while chunks generate (a disabled one makes no new starts; starts already
/// saved keep placing their pieces).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct StructureConfig {
    pub mineshaft: bool,
    /// Mineshaft: chance per chunk (0.01).
    pub mineshaft_chance: f64,
    pub village: bool,
    /// Village / temple: the size of a region in chunks (32) and the gap to its edge (8).
    pub village_distance: i32,
    pub village_gap: i32,
    /// Village size option (0).
    pub village_size: i32,
    pub stronghold: bool,
    pub stronghold_count: usize,
    pub stronghold_distance: f64,
    pub stronghold_spread: i32,
    pub temple: bool,
    pub temple_distance: i32,
    pub temple_gap: i32,
    /// STRUCTURES-1: the game's built-in surface ruins (a sunken courtyard, a collapsed watchtower, an overgrown well, a fallen pillar ring) start
    /// in new chunks of grassy land. Off (the default, and what every older config means): none. Left out of the config hash and of the version
    /// files while off, so a config that does not use it keeps its name.
    #[serde(default)]
    pub surface_ruins: bool,
}

impl Default for StructureConfig {
    fn default() -> Self {
        Self {
            mineshaft: true,
            mineshaft_chance: 0.01,
            village: true,
            village_distance: 32,
            village_gap: 8,
            village_size: 0,
            stronghold: true,
            stronghold_count: 3,
            stronghold_distance: 32.0,
            stronghold_spread: 3,
            temple: true,
            temple_distance: 32,
            temple_gap: 8,
            surface_ruins: false,
        }
    }
}


/// Below the bedrock layer (WG-D8, `docs/extensions/worldgen/PLAN.md` section 3): the deep band, y -128 to -1 of a world whose bottom is
/// below 0. Heights are world y values (negative). The vanilla bedrock layer at y 0..4 is never changed; this only describes what lies
/// under it. Everything is a pure function of the world seed and these numbers, so a section nobody touched is not saved.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DeepConfig {
    /// Off = the deep band stays air (the bounds still reach down).
    pub enabled: bool,
    /// How far the underside of the bedrock layer reaches down into the deep band, at most (0 = a flat ceiling at y -1). Irregular.
    pub ceiling_depth: i32,
    /// Size of the bumps of the underside, in blocks.
    pub ceiling_scale: f64,
    /// The floor at the bottom of the world: bedrock where `y - bottom <= nextInt(floor_thickness)` (vanilla's bedrock rule, upside down).
    pub floor_thickness: i32,
    /// Deep caves and ravines. `max_y`, `lava_level` and the start heights count from the bottom of the deep band (y -128): 20 is y -108.
    pub carvers: CarverConfig,
    /// Ores of the deep band (world y values, `-128..=0`). Veins replace stone.
    pub ores: Vec<OreSpec>,
    /// A lava lake in one chunk in this many (0 = none).
    #[serde(with = "crate::decimal::num")]
    pub lava_lake_chance: f64,
    /// The highest surface of a lava lake (world y).
    pub lava_lake_max_y: i32,
    /// The largest radius of a lava lake, in blocks.
    pub lava_lake_radius: i32,
    /// Blotches of other blocks in the stone (WG-F6: gravel, dirt, obsidian ...), in list order. Empty (the default) = plain stone.
    #[serde(default)]
    pub stone_mix: Vec<crate::caves::StoneMix>,
    /// STRUCTURES-1: the game's built-in deep ruins (a miner's camp, a crypt, a flooded shrine, a library alcove; `mc_core::structure::ruins`)
    /// are stamped into the band, rarely. Off (the default, and what older configs mean): none. A World Studio option of the world gen config
    /// (no server setting any more), so a pristine section is a function of the version that made it.
    #[serde(default)]
    pub ruins: bool,
}

impl DeepConfig {
    /// The ore list of a NEW deep world (WG-G1, `docs/extensions/worldgen/PLAN.md` section 13): the default ores, except that the diamonds are tuned so that
    /// strip mining below the bedrock does not pay. Vein size 7 and 4 veins over 64 layers is the density of the surface diamonds at y 0..16 (1 vein of
    /// 7 over 16 layers); on top of it, blocks next to air are 1.5 times as many as at y 11 and blocks inside solid rock a quarter. The default config
    /// (`DeepConfig::default()`, what older configs mean) keeps the old list, so existing worlds and their hashes stay as they were.
    pub fn balanced_ores() -> Vec<OreSpec> {
        let mut ores = Self::default().ores;
        for o in ores.iter_mut().filter(|o| o.block == 56) {
            o.size = 7;
            o.count = 4.0;
            o.exposure = Some(crate::ores::OreExposure { exposed: 1.5, hidden: 0.25, liquids_count: false });
        }
        ores
    }
}

impl Default for DeepConfig {
    fn default() -> Self {
        let carvers = CarverConfig {
            range: 6,
            caves: CaveConfig { enabled: true, count_max: 40, rarity: 4.0, y_span: 110, y_off: 8, room_chance: 4.0, extra_tunnels: 4, size: 1.0 },
            ravines: RavineConfig { enabled: true, rarity: 30.0, y_span: 40, y_off: 8, y_min: 12, height_ratio: 3.0, size: 1.0 },
            lava_level: 20,
            max_y: 118,
            liquid: crate::caves::Fill::Lava,
            extra: Vec::new(),
        };
        let l = |block, size, count, min_y, max_y| OreSpec::plain(block, size, count, min_y, max_y, OreDist::Linear);
        Self {
            enabled: true,
            ceiling_depth: 2,
            ceiling_scale: 4.0,
            floor_thickness: 5,
            carvers,
            ores: vec![
                l(13, 32, 8.0, -128, -4),
                l(16, 16, 14.0, -100, -8),
                l(15, 9, 16.0, -128, -16),
                l(14, 9, 6.0, -128, -32),
                l(73, 8, 10.0, -120, -40),
                l(56, 8, 4.0, -124, -60),
                OreSpec::plain(21, 7, 2.0, -90, 30, OreDist::Triangular),
            ],
            lava_lake_chance: 6.0,
            lava_lake_max_y: -104,
            lava_lake_radius: 6,
            stone_mix: Vec::new(),
            ruins: false,
        }
    }
}


/// One vertical biome rule (WG-E1, `docs/extensions/worldgen/PLAN.md` section 4). It is evaluated for every 4x4x4 cell of a chunk at generation: a
/// cell that matches gets the band biome `biome` instead of its column's biome. The first matching rule of `GenConfig::bands` wins.
///
/// * `below`: the cell lies entirely under this y (`cell top < below`); `above`: entirely at or over it (`cell bottom >= above`). At least one is needed.
/// * `where_surface_above`: only where the terrain surface (one over the highest solid block) of the cell's centre column is at or over this y.
/// * `parents`: only in columns whose own biome is one of these ids (empty = any).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct BandRule {
    /// The name of a band biome in `GenConfig::band_biomes`.
    pub biome: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub below: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub above: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub where_surface_above: Option<i32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parents: Vec<i32>,
}

impl BandRule {
    /// Whether the rule covers a cell of `y .. y + 3` whose centre column has `column_biome` and the terrain surface `surface`.
    pub fn matches(&self, cell_bottom: i32, column_biome: i32, surface: i32) -> bool {
        if let Some(below) = self.below {
            if cell_bottom + 3 >= below {
                return false;
            }
        }
        if let Some(above) = self.above {
            if cell_bottom < above {
                return false;
            }
        }
        if let Some(s) = self.where_surface_above {
            if surface < s {
                return false;
            }
        }
        self.parents.is_empty() || self.parents.contains(&column_biome)
    }

    /// The default rule of a deep world (WG-G2): everything under y 0 is the Deep.
    pub fn the_deep() -> Self {
        Self { biome: BandBiome::THE_DEEP.into(), below: Some(0), above: None, where_surface_above: None, parents: Vec::new() }
    }

    /// Whether the rule can put its biome into cells under y 0 (a rule with only `above` at 0 or more cannot).
    pub fn covers_below_zero(&self) -> bool {
        self.above.is_none_or(|a| a < 0) && self.below.is_none_or(|b| b > -128)
    }

    /// The rule of the example "Deep Caverns": everything under y 0.
    pub fn deep_caverns() -> Self {
        Self { biome: "deep_caverns".into(), below: Some(0), above: None, where_surface_above: None, parents: Vec::new() }
    }

    /// The rule of the example "Frozen Peaks": from y 200 up, where the terrain surface is at or over 200, on extreme hills (and their ice and edge variants).
    pub fn frozen_peaks() -> Self {
        Self { biome: "frozen_peaks".into(), below: None, above: Some(200), where_surface_above: Some(200), parents: vec![biome::EXTREME_HILLS, 13, 20] }
    }
}

/// One spawn list entry (`Biome.SpawnEntry`): the mob's entity name, weight and group size.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SpawnEntry {
    pub name: String,
    pub weight: i32,
    pub min: i32,
    pub max: i32,
}

impl SpawnEntry {
    pub fn new(name: &str, weight: i32, min: i32, max: i32) -> Self {
        Self { name: name.to_string(), weight, min, max }
    }
}

/// The mob names a band biome's spawn list may use (the natural spawner makes these without a panic).
pub const SPAWNABLE: [&str; 19] = [
    "Pig", "Cow", "MushroomCow", "Wolf", "EntityHorse", "Sheep", "Chicken", "Squid", "Bat", "Zombie", "Skeleton", "Creeper", "Spider", "CaveSpider",
    "Witch", "Ocelot", "Slime", "Enderman", "Silverfish",
];

/// The animals chunk population (`NaturalSpawner.populateChunk`) can place: a surface biome's `creatures` list may only use these
/// (the other `SPAWNABLE` names belong to the monster / ambient / water lists the spawner's own tick reads).
pub const POPULATION_ANIMALS: [&str; 7] = ["Pig", "Cow", "MushroomCow", "Wolf", "EntityHorse", "Sheep", "Chicken"];

/// The four spawn lists of a biome (`Biome.getSpawnEntries(category)`).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BandSpawns {
    pub monsters: Vec<SpawnEntry>,
    pub creatures: Vec<SpawnEntry>,
    pub ambient: Vec<SpawnEntry>,
    pub water: Vec<SpawnEntry>,
}

/// Biome colours as `0xRRGGBB`; the client uses them for grass, foliage, water and the sky of the player's biome (WG-E2).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BiomeColors {
    pub grass: u32,
    pub foliage: u32,
    pub water: u32,
    pub sky: u32,
    /// WG-F4: the fog's base colour. Absent = the sky colour (what WG-E2 did).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fog: Option<u32>,
}

impl BiomeColors {
    pub const fn new(grass: u32, foliage: u32, water: u32, sky: u32) -> Self {
        Self { grass, foliage, water, sky, fog: None }
    }

    /// The fog colour: its own, else the sky's.
    pub fn fog_or_sky(&self) -> u32 {
        self.fog.unwrap_or(self.sky)
    }
}

/// A band biome (WG-E1): a biome that exists only as a vertical band, named by `GenConfig::bands`. Its id is from the world's biome registry
/// (40 and up, never reused).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct BandBiome {
    /// Registry name (`a-z 0-9 _ . : -`).
    pub name: String,
    /// The id stored in the chunks' cells (`FIRST_CUSTOM_BIOME..=LAST_CUSTOM_BIOME`).
    pub id: i32,
    /// The display name (F3, the client's biome line).
    pub title: String,
    /// The class that decides which tree a decoration attempt in the band picks (`pickTree`).
    pub kind: BiomeKind,
    /// `<= 0.15` snows and freezes.
    pub temperature: f32,
    pub rainfall: f32,
    /// A snowy biome never rains (snow falls where the temperature allows it).
    pub snowy: bool,
    pub rainy: bool,
    /// The surface and the blocks under it where the terrain surface lies in the band.
    pub top_block: i32,
    pub filler_block: i32,
    pub colors: BiomeColors,
    /// The decoration attempts of this band: a decoration attempt that lands in the band runs only if the band's count for its feature is above
    /// 0 (the draws of the attempt are unchanged); `biome` must be the band biome's id.
    pub decorator: BiomeDecorator,
    pub spawns: BandSpawns,
    /// Surface biomes (WG-F1): the terrain height around the sea level this biome has as a column biome (`Biome.baseHeight`: ocean -1.0, plains 0.1,
    /// hills 0.3). Absent = the plains' 0.1. Only read where the layer stack places the biome; a pure band biome shapes nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_height: Option<f32>,
    /// `Biome.heightVariation` (plains 0.3, extreme hills 1.5); absent = 0.3.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height_variation: Option<f32>,
    /// The shaping toolkit (WG-F2): extra density terms, a wide blend radius. Absent = the terrain WG-F1 makes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shaping: Option<crate::shaping::BiomeShaping>,
    /// WG-T2: a node graph that shapes the ground instead of the classic shaping terms (`shaping` then holds at most a `blend_radius`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graph: Option<crate::graph::Graph>,
    /// WG-LAYERS: the ground of the biome as a stack of layers (compiled into the node graph; see `layers.rs`). Replaces the shaping terms and the
    /// graph; empty = none. A hidden layer stays in the document and the hash.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<crate::layers::TerrainLayer>,
    /// Surface rules (WG-F2), in order; the first that holds for a column picks its top and filler blocks. Empty = the biome's own blocks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub surface_rules: Vec<crate::shaping::SurfaceRule>,
    /// WG-SURF2: rock strata (bands of blocks with metadata replacing the stone of the biome's columns). Empty = plain stone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub strata: Vec<crate::surface2::Strata>,
    /// WG-F4: the tree mix and the feature rules of the biome. Absent = the decoration the `decorator` counts and the class give.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decoration: Option<crate::decoration::DecorationExt>,
    /// WG-F4: the structures that may start in the biome. Absent / all false = none (a custom biome never had any).
    #[serde(default, skip_serializing_if = "crate::decoration::BiomeStructures::is_default")]
    pub structures: crate::decoration::BiomeStructures,
    /// WG-G2: the mob modifiers of the biome (stronger health / damage / speed ..., elites, spawn weight). Absent = vanilla mobs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mobs: Option<crate::mobs::BiomeMobs>,
    /// WG-T3: sculpted stamps scattered over the ground of this biome (landforms: craters, volcanoes, mesas), applied to the height offset after
    /// the shaping terms or the graph, weighted by the biome's share. At most 8 entries.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stamps: Vec<crate::stamps::StampScatter>,
}

impl BandBiome {
    /// The plains' terrain numbers a biome without its own has.
    pub const DEFAULT_BASE_HEIGHT: f32 = 0.1;
    pub const DEFAULT_HEIGHT_VARIATION: f32 = 0.3;

    pub fn base_height_or_default(&self) -> f32 {
        self.base_height.unwrap_or(Self::DEFAULT_BASE_HEIGHT)
    }

    pub fn height_variation_or_default(&self) -> f32 {
        self.height_variation.unwrap_or(Self::DEFAULT_HEIGHT_VARIATION)
    }

    /// The 11 biomes of the Beta 1.7.3 mode (ids 40..=50, `beta_<name>`), in the order of the generator's biome indices
    /// (`mc_core::beta::BetaBiome`). Per-biome grass and foliage colours first (WG-BETA-1); the exact per-column colour of b1.7.3 comes later.
    /// The colours are read off the 1.6.4 colour maps at the climate each biome has in the b1.7.3 lookup table.
    pub fn beta_set() -> Vec<BandBiome> {
        use BiomeKind as K;
        // (name, title, kind, temperature, rainfall, snowy, rainy, top, filler, grass, foliage)
        #[allow(clippy::type_complexity)]
        const ROWS: [(&str, &str, BiomeKind, f32, f32, bool, bool, i32, i32, u32, u32); 11] = [
            ("beta_rainforest", "Rainforest", K::Jungle, 1.0, 0.95, false, true, 2, 3, 0x59C93C, 0x30BB0B),
            ("beta_swampland", "Swampland", K::Swamp, 0.6, 0.9, false, true, 2, 3, 0x6A7039, 0x6A7039),
            ("beta_seasonal_forest", "Seasonal Forest", K::Forest, 0.85, 0.7, false, true, 2, 3, 0x69C54B, 0x44B41E),
            ("beta_forest", "Forest", K::Forest, 0.7, 0.8, false, true, 2, 3, 0x79C05A, 0x59AE30),
            ("beta_savanna", "Savanna", K::StoneBeach, 0.8, 0.15, false, true, 2, 3, 0xA9BB57, 0x93A62C),
            ("beta_shrubland", "Shrubland", K::StoneBeach, 0.7, 0.3, false, true, 2, 3, 0x88BE59, 0x77AB2F),
            ("beta_taiga", "Taiga", K::Taiga, 0.05, 0.8, true, true, 2, 3, 0x86B783, 0x68A464),
            ("beta_desert", "Desert", K::Desert, 2.0, 0.0, false, false, 12, 12, 0xBFB755, 0xAEA42A),
            ("beta_plains", "Plains", K::StoneBeach, 0.9, 0.4, false, true, 2, 3, 0x91BD59, 0x77AB2F),
            ("beta_ice_desert", "Ice Desert", K::Desert, 0.0, 0.0, true, false, 12, 12, 0x80B497, 0x60A17B),
            ("beta_tundra", "Tundra", K::Ice, 0.0, 0.3, true, true, 2, 3, 0x80B497, 0x60A17B),
        ];
        ROWS.iter()
            .enumerate()
            .map(|(i, &(name, title, kind, temperature, rainfall, snowy, rainy, top_block, filler_block, grass, foliage))| {
                let id = 40 + i as i32;
                BandBiome {
                    name: name.into(),
                    id,
                    title: title.into(),
                    kind,
                    temperature,
                    rainfall,
                    snowy,
                    rainy,
                    top_block,
                    filler_block,
                    colors: BiomeColors::new(grass, foliage, 0xFFFFFF, 0x7BA4FF),
                    decorator: Self::no_decoration(id, kind),
                    spawns: BandSpawns {
                        monsters: ["Spider", "Zombie", "Skeleton", "Creeper", "Slime"].iter().map(|n| SpawnEntry::new(n, 10, 4, 4)).collect(),
                        creatures: vec![SpawnEntry::new("Sheep", 12, 4, 4), SpawnEntry::new("Pig", 10, 4, 4), SpawnEntry::new("Chicken", 10, 4, 4), SpawnEntry::new("Cow", 8, 4, 4)],
                        ambient: Vec::new(),
                        water: vec![SpawnEntry::new("Squid", 10, 4, 4)],
                    },
                    base_height: None,
                    height_variation: None,
                    shaping: None,
                    graph: None,
                    layers: Vec::new(),
                    surface_rules: Vec::new(),
                    strata: Vec::new(),
                    decoration: None,
                    structures: Default::default(),
                    mobs: None,
                    stamps: Vec::new(),
                }
            })
            .collect()
    }

    pub(crate) fn no_decoration(id: i32, kind: BiomeKind) -> BiomeDecorator {
        BiomeDecorator {
            biome: id,
            kind,
            lily_pad_attempts: 0.0,
            tree_attempts: 0.0,
            flower_attempts: 0.0,
            grass_attempts: 0.0,
            dead_bush_attempts: 0.0,
            mushroom_attempts: 0.0,
            sugarcane_attempts: 0.0,
            cactus_attempts: 0.0,
            gravel_patch_attempts: 0.0,
            sand_patch_attempts: 0.0,
            clay_patch_attempts: 0.0,
            huge_mushroom_attempts: 0.0,
            place_lakes: false,
            water_lake_chance: None,
            lava_lake_chance: None,
            cave_amount: None,
            ravine_amount: None,
            surface_ruins: None,
        }
    }

    /// The example "Deep Caverns" (id 40, `below: 0`): hot and dark, cave mobs, no weather, only mushrooms grow.
    pub fn deep_caverns() -> Self {
        let mut decorator = Self::no_decoration(40, BiomeKind::ExtremeHills);
        decorator.mushroom_attempts = 1.0;
        Self {
            name: "deep_caverns".into(),
            id: 40,
            title: "Deep Caverns".into(),
            kind: BiomeKind::ExtremeHills,
            temperature: 0.8,
            rainfall: 0.0,
            snowy: false,
            rainy: false,
            top_block: 1,
            filler_block: 1,
            colors: BiomeColors::new(0x4A5D3A, 0x3D5230, 0x2A4A6A, 0x0A0A14),
            decorator,
            spawns: BandSpawns {
                monsters: vec![
                    SpawnEntry::new("Zombie", 10, 4, 4),
                    SpawnEntry::new("Skeleton", 10, 4, 4),
                    SpawnEntry::new("Creeper", 8, 4, 4),
                    SpawnEntry::new("Spider", 8, 4, 4),
                    SpawnEntry::new("CaveSpider", 10, 4, 4),
                    SpawnEntry::new("Enderman", 1, 1, 4),
                ],
                creatures: Vec::new(),
                ambient: vec![SpawnEntry::new("Bat", 10, 8, 8)],
                water: Vec::new(),
            },
            base_height: None,
            height_variation: None,
            shaping: None,
            graph: None,
            layers: Vec::new(),
            surface_rules: Vec::new(),
            strata: Vec::new(),
            decoration: None,
            structures: Default::default(),
            mobs: None,
            stamps: Vec::new(),
        }
    }

    /// The Deep (WG-G2, id 42 unless the config's ids say otherwise): the band biome of the default rule `below 0 -> the_deep` of a deep world. Pitch dark, no
    /// weather, nothing grows, only hostile mobs (the dangerous ones weighted), and the mobs are stronger ([`crate::mobs::BiomeMobs::the_deep`]).
    pub const THE_DEEP: &'static str = "the_deep";

    pub fn the_deep(id: i32) -> Self {
        Self {
            name: Self::THE_DEEP.into(),
            id,
            title: "The Deep".into(),
            kind: BiomeKind::ExtremeHills,
            temperature: 0.8,
            rainfall: 0.0,
            snowy: false,
            rainy: false,
            top_block: 1,
            filler_block: 1,
            colors: BiomeColors { grass: 0x3A4A30, foliage: 0x2E4026, water: 0x1C3550, sky: 0x04040A, fog: Some(0x050508) },
            decorator: Self::no_decoration(id, BiomeKind::ExtremeHills),
            spawns: BandSpawns {
                monsters: vec![
                    SpawnEntry::new("Zombie", 14, 4, 4),
                    SpawnEntry::new("Skeleton", 14, 4, 4),
                    SpawnEntry::new("Spider", 10, 4, 4),
                    SpawnEntry::new("CaveSpider", 10, 4, 4),
                    SpawnEntry::new("Creeper", 10, 4, 4),
                    SpawnEntry::new("Enderman", 4, 1, 4),
                    SpawnEntry::new("Silverfish", 2, 4, 4),
                ],
                creatures: Vec::new(),
                ambient: Vec::new(),
                water: Vec::new(),
            },
            base_height: None,
            height_variation: None,
            shaping: None,
            graph: None,
            layers: Vec::new(),
            surface_rules: Vec::new(),
            strata: Vec::new(),
            decoration: None,
            structures: Default::default(),
            mobs: Some(crate::mobs::BiomeMobs::the_deep()),
            stamps: Vec::new(),
        }
    }

    /// The example "Frozen Peaks" (id 41): snowy bare rock above y 200 where the terrain is above 200, on mountains.
    pub fn frozen_peaks() -> Self {
        Self {
            name: "frozen_peaks".into(),
            id: 41,
            title: "Frozen Peaks".into(),
            kind: BiomeKind::Ice,
            temperature: 0.0,
            rainfall: 0.3,
            snowy: true,
            rainy: true,
            top_block: 1,
            filler_block: 1,
            colors: BiomeColors::new(0x80B497, 0x60A17B, 0x3938C9, 0xC8D8F0),
            decorator: Self::no_decoration(41, BiomeKind::Ice),
            spawns: BandSpawns {
                monsters: vec![
                    SpawnEntry::new("Spider", 10, 4, 4),
                    SpawnEntry::new("Zombie", 10, 4, 4),
                    SpawnEntry::new("Skeleton", 10, 4, 4),
                    SpawnEntry::new("Creeper", 10, 4, 4),
                    SpawnEntry::new("Enderman", 1, 1, 4),
                ],
                creatures: Vec::new(),
                ambient: vec![SpawnEntry::new("Bat", 10, 8, 8)],
                water: Vec::new(),
            },
            base_height: None,
            height_variation: None,
            shaping: None,
            graph: None,
            layers: Vec::new(),
            surface_rules: Vec::new(),
            strata: Vec::new(),
            decoration: None,
            structures: Default::default(),
            mobs: None,
            stamps: Vec::new(),
        }
    }
}
