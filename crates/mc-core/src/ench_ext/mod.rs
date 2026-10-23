//! The enchanting / anvil / repair rework (an extension, not vanilla; default off): docs/extensions/enchanting-rework-design.md.
//! Pure functions, no world access and no I/O; core stays bug-for-bug 1.6.4 and nothing here is reached with the extension off.
//! ENCH-1: the configuration only (nothing reads it yet).

pub mod config;

pub use config::{ConfigError, EnchConfig, Parsed, VanillaClients};
