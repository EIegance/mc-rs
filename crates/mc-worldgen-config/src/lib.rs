//! `mc-worldgen-config`: the world generation config (world gen project, phase A slice 3).
//!
//! * [`types`]: `GenConfig` and its parts (the numbers the overworld generator reads), serde-serialisable. mc-core
//!   re-exports them from `gen_config`.
//! * [`document`]: [`WorldgenConfig`], the file (`format`, `name`, `base` + the keys): load with base completion and
//!   migrations, canonical JSON and the content hash.
//! * [`validate`]: readable range errors. [`presets`]: `vanilla` and a few examples.
//! * [`frontier`]: the chunks that existed when a config version was activated (chunk blending, WG-C1).
//! * [`bounds`]: [`WorldBounds`], the world's vertical range (WG-D2).
//! * [`caves`]: the cave builder's extra carvers, fills, presets and the deep stone mix (WG-F6).
//! * [`pack`]: `.mcwg` packs (a zip of a config and its custom biomes, WG-F5): write, read, check, map the biome ids onto a world.
//! * [`store`]: the per-world `worldgen/` folder (versions by hash, active pointer, chunk stamps); [`biome_registry`]: the world's biome ids.
//!
//! No game dependencies: the server, the client and the World Studio app all link this crate.

pub mod admin;
pub mod biome_registry;
pub mod bounds;
pub mod canonical;
pub mod cave_kinds;
pub mod cone;
pub mod caves;
pub mod custom_features;
pub mod custom_trees;
pub mod tree_decor;
pub mod tree_shape;
pub mod decimal;
pub mod decoration;
pub mod document;
pub mod formations;
pub mod frontier;
pub mod graph;
pub mod height;
pub mod layers;
pub mod mobs;
pub mod ores;
pub mod pack;
pub mod plateau;
pub mod presets;
pub mod regions;
pub mod shaping;
pub mod stamps;
pub mod store;
pub mod surface2;
pub mod types;
pub mod validate;
mod vanilla;

pub use biome_registry::{BiomeRegistry, FIRST_CUSTOM_BIOME, LAST_CUSTOM_BIOME, VANILLA_BIOME_NAMES};
pub use bounds::WorldBounds;
pub use frontier::Frontier;
pub use store::{BlendState, BlendStatus, ConfigLoader, GenStamp, StoreError, VersionInfo, WorldGenStore, ENGINE_VERSION};
pub use document::{ConfigError, MigrationStep, WorldgenConfig, BASE_FORMAT, FIRST_FORMAT, FORMAT_VERSION, MIGRATIONS};
pub use presets::{older_preset_ids, preset, preset_ids, PresetInfo, LEGACY_PRESET_IDS, PLACE_PRESET_IDS, PRESETS};
pub use custom_trees::*;
pub use tree_decor::*;
pub use tree_shape::*;
pub use plateau::{PlateauSpec, PlateauStep, MAX_PLATEAU_STEPS};
pub use cone::{Cavity, CavityLava, ConeGeom, ConeSpec, Ledges, RegionDraws, LEDGE_LAVA_GAP};
pub use formations::{
    Formation, FormationFilter, FormationFluid, FormationKind, FormationMaterial, FormationNoise, FormationTop, HeightFrom, MAX_FORMATIONS, MAX_FORMATION_DISTANCES, MAX_FORMATION_HEIGHT,
    MAX_FORMATION_POOL, MAX_FORMATION_RADIUS, MAX_FORMATION_SPACING, MIN_FORMATION_SPACING,
};
pub use decoration::*;
pub use shaping::*;
pub use surface2::*;
pub use regions::{
    AxisBand, BiomeRivers, EdgeBiome, RegionAllow, RegionDef, RegionField, RegionInterior, RegionShape, RingBand, RiverMode, RiverStyle, ShoreSegment, ShoreVariant, WeightedBiome, Wobble, MAX_BIOME_RIVERS, MAX_REGIONS,
    MAX_SHORE_VARIANTS, REGION_RARITY_PRESETS,
};
pub use graph::{Domain as GraphDomain, Graph, InputSpec, KindSpec, Node as GraphNode, NodeKind, ParamSpec, GRAPH_VERSION, MAX_GRAPH_NODES, MAX_NOISE_NODES};
pub use layers::{
    cave_layers_from_graph, cave_layers_from_recipe, compile_cave, compile_terrain, layers_from_graph, layers_from_shaping, CaveLayer, CaveMask, CurveSource, LayerBlend, LayerKind, LayerMask, MaskMode, NoiseShape,
    TerrainLayer, MAX_LAYERS,
};
pub use stamps::{Blend as StampBlend, Rotation as StampRotation, Stamp, StampKind, StampRef, StampScatter, MAX_SCATTERS as MAX_STAMP_SCATTERS};
pub use cave_kinds::*;
pub use caves::*;
pub use mobs::{BiomeMobs, MobScale};
pub use ores::*;
pub use types::*;
pub use validate::{is_generatable_block, placing_reads_neighbours, PLACEABLE_BACKPORT_IDS, validate, validate_with, Context, Issue, MAX_EXTRA_CARVERS, MAX_STONE_MIX};
