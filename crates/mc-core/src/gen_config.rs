//! `GenConfig`: every number the overworld generator reads (world gen project, phase A slice 2).
//!
//! The types live in the `mc-worldgen-config` crate since WG-A3 (serialisable, validated, shared with the server
//! manager and the World Studio app); this module re-exports them and adds the two things that need mc-core types:
//! the `WorldGeneratorType` -> `BaseKind` conversion and `for_world`.
//!
//! `GenConfig::default()` (= `GenConfig::vanilla(WorldGeneratorType::Default)`) holds exactly the constants the
//! generator used before it was parametrised, so a generator built from it makes byte-identical chunks.
#![deny(clippy::disallowed_methods)] // worldgen: no platform libm, use mc_jvm::det_math

pub use mc_worldgen_config::*;

use crate::biome_layer::WorldGeneratorType;

impl From<WorldGeneratorType> for BaseKind {
    fn from(t: WorldGeneratorType) -> Self {
        match t {
            WorldGeneratorType::Default => BaseKind::VanillaDefault,
            WorldGeneratorType::LargeBiomes => BaseKind::VanillaLargeBiomes,
            WorldGeneratorType::Default11 => BaseKind::Vanilla11,
        }
    }
}

/// The config a world generates with. Every world uses the vanilla one for now; the per-world `worldgen/` folder
/// (WG-A4) replaces this single place.
pub fn for_world(generator_type: WorldGeneratorType) -> std::sync::Arc<GenConfig> {
    std::sync::Arc::new(GenConfig::vanilla(generator_type))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_vanilla_default_type() {
        assert_eq!(GenConfig::default(), GenConfig::vanilla(WorldGeneratorType::Default));
        assert_eq!(GenConfig::default().layers.biome_table.len(), 7);
        assert_eq!(GenConfig::default().layers.zoom_count, 4);
    }

    #[test]
    fn type_changes_only_the_layers() {
        let d = GenConfig::default();
        let large = GenConfig::vanilla(WorldGeneratorType::LargeBiomes);
        assert_eq!(large.layers.zoom_count, 6);
        assert_eq!(GenConfig { layers: d.layers.clone(), ..large }, d);
        assert_eq!(GenConfig::vanilla(WorldGeneratorType::Default11).layers.biome_table.len(), 6);
    }

    #[test]
    fn weights_expand_to_the_uniform_table() {
        let c = LayerConfig::vanilla(WorldGeneratorType::Default);
        assert_eq!(c.expanded_table(), vec![2, 4, 3, 6, 1, 5, 21]);
        let w = LayerConfig { biome_table: vec![(2, 3.0), (1, 1.0), (4, 0.0)], ..c };
        assert_eq!(w.expanded_table(), vec![2, 2, 2, 1]);
    }

    #[test]
    fn every_decorator_biome_is_there() {
        let c = GenConfig::default();
        assert_eq!(c.decorators.len(), 23);
        for id in 0..23 {
            assert_eq!(c.decorator(id).biome, id);
        }
    }

    /// The config crate keeps its own copy of the vanilla decorator rows; the generated (oracle-checked) table is the truth.
    #[test]
    fn vanilla_decorators_equal_the_oracle_table() {
        use crate::decorator_table::DECORATORS;
        let c = GenConfig::default();
        assert_eq!(c.decorators.len(), DECORATORS.len());
        for (a, d) in c.decorators.iter().zip(DECORATORS.iter()) {
            let b = BiomeDecorator {
                biome: d.biome,
                kind: d.kind,
                lily_pad_attempts: d.lily_pad_attempts as f64,
                tree_attempts: d.tree_attempts as f64,
                flower_attempts: d.flower_attempts as f64,
                grass_attempts: d.grass_attempts as f64,
                dead_bush_attempts: d.dead_bush_attempts as f64,
                mushroom_attempts: d.mushroom_attempts as f64,
                sugarcane_attempts: d.sugarcane_attempts as f64,
                cactus_attempts: d.cactus_attempts as f64,
                gravel_patch_attempts: d.gravel_patch_attempts as f64,
                sand_patch_attempts: d.sand_patch_attempts as f64,
                clay_patch_attempts: d.clay_patch_attempts as f64,
                huge_mushroom_attempts: d.huge_mushroom_attempts as f64,
                place_lakes: d.place_lakes,
                water_lake_chance: None,
                lava_lake_chance: None,
                cave_amount: None,
                ravine_amount: None,
                surface_ruins: None,
            };
            assert_eq!(a, &b, "biome {}", d.biome);
        }
    }

    #[test]
    fn generator_types_map_to_their_bases() {
        assert_eq!(BaseKind::from(WorldGeneratorType::LargeBiomes), BaseKind::VanillaLargeBiomes);
        assert_eq!(GenConfig::vanilla(WorldGeneratorType::Default11), GenConfig::vanilla(BaseKind::Vanilla11));
    }
}
