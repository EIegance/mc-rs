//! Backports (BP-0, `docs/extensions/backports/PLAN.md`): modern Minecraft features in 1.6.4, each behind its own `bp_*` setting. This crate is
//! **data only** and is read by the game, the server, the launcher and the tools:
//!
//! - [`features`]: every backport with its setting key and, for the ones a client predicts or draws, its bit in the `MCRS|Ext` flags.
//!   [`Backports::default`] is **all off** - the core and the oracle tests see vanilla 1.6.4; the settings (all on by default) switch features on.
//! - [`ids`]: the fixed block / item / enchantment / window ids the backports add, and the sub-ids of existing blocks.
//! - [`stamp`]: `<world>/mcrs/backports.json`, the ids a world has used.
//! - [`assets`]: the manifest `assets.tsv` of the Mojang files the backports need (fetched by `tools/scripts/backport_assets.py`, never committed)
//!   and the status of `vendor-private/backports/`.

pub mod assets;
pub mod features;
pub mod ids;
pub mod stamp;

pub use features::{mounts_used, with_mounts_used, Backports, Feature, MOUNTS_USED_BIT};
