//! `mc-worldgen-config`: the world generation config (world gen project, phase A slice 3).
//!
//! * [`types`]: `GenConfig` and its parts (the numbers the overworld generator reads), serde-serialisable. mc-core
//!   re-exports them from `gen_config`.
//! * [`document`]: [`WorldgenConfig`], the file (`format`, `name`, `base` + the keys): load with base completion and
//!   migrations, canonical JSON and the content hash.
//! * [`validate`]: readable range errors. [`presets`]: `vanilla` and a few examples.
//!
//! No game dependencies: the server, the client and the World Studio app all link this crate.

pub mod canonical;
pub mod document;
pub mod presets;
pub mod types;
pub mod validate;
mod vanilla;

pub use document::{ConfigError, MigrationStep, WorldgenConfig, FIRST_FORMAT, FORMAT_VERSION, MIGRATIONS};
pub use presets::{preset, preset_ids, PresetInfo, PRESETS};
pub use types::*;
pub use validate::{validate, validate_with, Context, Issue};
