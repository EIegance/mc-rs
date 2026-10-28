//! The extension `worldgen` (world gen project, WG-A4): a world's own generator config, versioned in `<world>/worldgen/`
//! (see `mc_worldgen_config::store`), and the stamp each chunk carries. With the extension off nothing here runs: the chunk source
//! generates the vanilla config of the level type and no chunk is stamped.
//!
//! * A world **without** the folder generates vanilla (a world that predates the extension is never touched).
//! * A world **created** with the extension on gets the folder, with the chosen preset as version 0.
//! * Chunks are stamped with the active version's hash and the engine version when they are generated; saved chunks keep their stamp
//!   and are never regenerated, whatever the active version becomes.

use std::path::Path;
use std::sync::Arc;

pub use mc_worldgen_config::{WorldBounds, WorldgenConfig, PRESETS};
use mc_worldgen_config::{GenConfig, GenStamp, WorldGenStore};

use crate::biome_layer::WorldGeneratorType;
use crate::blend::BlendContext;
use crate::gen_config::BaseKind;
use crate::world::World;

/// An open world folder, its active config ready for the chunk source.
pub struct WorldGenSetup {
    pub store: WorldGenStore,
    pub config: Arc<GenConfig>,
    pub stamp: GenStamp,
    /// The frontier of the active version (WG-C1); `None` when it has none.
    pub blend: Option<Arc<BlendContext>>,
    /// The world's vertical bounds (WG-D2; `worldgen/bounds.txt`, vanilla `0..256` when it has none).
    pub bounds: WorldBounds,
}

/// A preset id that names a `.mcwg` pack file (WG-F5): `pack:<path>`.
pub const PACK_PRESET_PREFIX: &str = "pack:";

/// The folder of the game directory whose `.mcwg` packs the Create World screen offers next to the built-in presets (WG-F5).
pub const PACK_FOLDER: &str = "worldgen-packs";

/// A pack found in [`PACK_FOLDER`], as a preset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackPreset {
    /// `pack:<path>`: what `initial_config` and the new-world flow take as the preset id.
    pub id: String,
    pub title: String,
    pub description: String,
}

/// The valid packs in `<game_dir>/worldgen-packs/`, by file name (at most 32). A file that is not a good pack is left out.
pub fn pack_presets(game_dir: &Path) -> Vec<PackPreset> {
    mc_worldgen_config::pack::list_packs(&game_dir.join(PACK_FOLDER), 32)
        .into_iter()
        .map(|p| PackPreset { id: format!("{PACK_PRESET_PREFIX}{}", p.path.display()), title: p.name, description: p.description })
        .collect()
}

/// The config a new world starts with for a preset id and the level type. `vanilla` means "the level type's own vanilla config"
/// (so Large Biomes + vanilla is still large biomes); any other preset is used as it is, with its own layer stack.
pub fn initial_config(preset_id: &str, generator_type: WorldGeneratorType) -> Result<WorldgenConfig, String> {
    if preset_id == "vanilla" {
        let base = BaseKind::from(generator_type);
        return Ok(WorldgenConfig::new("vanilla", base, GenConfig::vanilla(base)));
    }
    // WG-F5: a pack file as the preset (`pack:<path of a .mcwg>`); a new world has no custom biome ids yet, so the pack keeps its own
    if let Some(path) = preset_id.strip_prefix(PACK_PRESET_PREFIX) {
        return mc_worldgen_config::pack::config_from_pack_file(Path::new(path)).map_err(|e| format!("world gen pack {path}: {e}"));
    }
    mc_worldgen_config::preset(preset_id).ok_or_else(|| format!("world gen preset \"{preset_id}\" is not known (use one of: {})", mc_worldgen_config::preset_ids().collect::<Vec<_>>().join(", ")))
}

impl WorldGenSetup {
    fn from_store(store: WorldGenStore) -> Result<Self, String> {
        let active = store.active_config().map_err(|e| e.to_string())?;
        let stamp = store.active_stamp();
        let blend = BlendContext::from_store(&store);
        let bounds = WorldBounds::load(store.world_dir()).map_err(|e| e.to_string())?;
        Ok(Self { store, config: Arc::new(active.gen), stamp, blend, bounds })
    }

    /// Make the folder of a new world (`world_dir` is created if needed).
    pub fn create(world_dir: &Path, preset_id: &str, generator_type: WorldGeneratorType) -> Result<Self, String> {
        Self::create_with_bounds(world_dir, preset_id, generator_type, WorldBounds::VANILLA)
    }

    /// [`WorldGenSetup::create`] with the world's vertical bounds (a world opts in to the deep / high bands at creation; vanilla bounds write no file).
    pub fn create_with_bounds(world_dir: &Path, preset_id: &str, generator_type: WorldGeneratorType, bounds: WorldBounds) -> Result<Self, String> {
        let mut first = initial_config(preset_id, generator_type)?;
        bounds.validate()?;
        // WG-G2: a new deep world gets the Deep biome (`below 0 -> the_deep`) unless its preset already has a rule under y 0
        if bounds.min_y < 0 {
            first.gen.ensure_deep_biome();
        }
        std::fs::create_dir_all(world_dir).map_err(|e| format!("{}: {e}", world_dir.display()))?;
        let store = WorldGenStore::create(world_dir, &first).map_err(|e| e.to_string())?;
        if !bounds.is_vanilla() {
            bounds.save(world_dir).map_err(|e| e.to_string())?;
        }
        Self::from_store(store)
    }

    /// The folder of an existing world; `Ok(None)` when it has none (vanilla). A damaged folder is an error.
    pub fn open(world_dir: &Path) -> Result<Option<Self>, String> {
        match WorldGenStore::open(world_dir).map_err(|e| e.to_string())? {
            None => Ok(None),
            Some(store) => Self::from_store(store).map(Some),
        }
    }

    /// Store `cfg` as a new version (or find the identical one) and make it the active one. `apply` it to the running world next.
    /// Activating a version snapshots the frontier from the region files on disk: a running world must write its loaded chunks out
    /// first (`World::save_all_chunks`; `Host::publish_worldgen` does).
    pub fn publish(&mut self, cfg: &WorldgenConfig) -> Result<(), String> {
        if let Some(b) = &self.blend {
            let _ = b.flush();
        }
        self.store.publish(cfg).map_err(|e| e.to_string())?;
        self.config = Arc::new(cfg.gen.clone());
        self.stamp = self.store.active_stamp();
        self.blend = BlendContext::from_store(&self.store);
        Ok(())
    }

    /// Store `cfg` as a version without activating it (the admin socket's `publish`). The number of an identical version when it exists.
    pub fn add_version(&mut self, cfg: &WorldgenConfig) -> Result<u32, String> {
        self.store.add_version(cfg).map_err(|e| e.to_string())
    }

    /// Make stored version `number` the active one (the admin socket's `activate`). Nothing changes when it does not exist or its file
    /// is damaged. `apply` it to the running world next. Like `publish`, the blend is flushed first (activating snapshots the frontier
    /// from the region files) and the blend context follows the newly active version.
    pub fn activate(&mut self, number: u32) -> Result<(), String> {
        if let Some(b) = &self.blend {
            let _ = b.flush();
        }
        let previous = self.store.active_number();
        self.store.activate(number).map_err(|e| e.to_string())?;
        match self.store.active_config() {
            Ok(cfg) => {
                self.config = Arc::new(cfg.gen);
                self.stamp = self.store.active_stamp();
                self.blend = BlendContext::from_store(&self.store);
                Ok(())
            }
            Err(e) => {
                // (a version file that no longer loads: go back to the one that did)
                let _ = self.store.activate(previous);
                Err(e.to_string())
            }
        }
    }

    /// Hand the chunk source the active version's blend context (or none). Chunks are not touched; `apply` does this too.
    pub fn apply_blend(&self, world: &mut World) {
        if let Some(source) = world.source.as_mut() {
            if source.nether.is_none() && source.end.is_none() && source.flat.is_none() {
                source.set_blend(self.blend.clone());
            }
        }
    }

    /// Make the world's chunk source generate new chunks with the active config. Only the layered overworld has a config (the
    /// Nether, the End and superflat worlds are left alone).
    pub fn apply(&self, world: &mut World) {
        if let Some(source) = world.source.as_mut() {
            if source.nether.is_none() && source.end.is_none() && source.flat.is_none() {
                source.switch_config(self.config.clone(), Some(self.stamp.clone()));
                source.set_blend(self.blend.clone());
            }
        }
    }
}
