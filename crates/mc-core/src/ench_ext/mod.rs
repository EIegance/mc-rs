//! The enchanting / anvil / repair rework (an extension, not vanilla; default off): docs/extensions/enchanting-rework-design.md.
//! Pure functions, no world access and no I/O; core stays bug-for-bug 1.6.4 and nothing here is reached with the extension off.
//! ENCH-1: the configuration. ENCH-2: the table and power functions. ENCH-3: the repair economy (`repair`: item history, price,
//! quote). Nothing in the game calls them yet.

pub mod config;
pub mod num;
pub mod power;
pub mod repair;
pub mod table;

pub use config::{ConfigError, EnchConfig, Parsed, VanillaClients};
