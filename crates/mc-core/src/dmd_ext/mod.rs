//! Dynamic Mob Difficulty (an extension, not vanilla; default off): docs/extensions/dynamic-mob-difficulty-design.md.
//! Pure functions and plain data, no world access and no I/O in `config` / `curve`; core stays bug-for-bug 1.6.4 and nothing
//! here is reached with the extension off (`World.dmd` is `None`).
//! DMD-1: the configuration (`config`), the curves and unlock levels (`curve`) and the world runtime (`state`), all inert:
//! nothing reads them yet. DMD-2 onwards attach the bonuses to mobs.

pub mod config;
pub mod curve;
pub mod state;

pub use config::{ConfigError, DmdConfig, KeyDoc, Parsed, KEYS, MOBS};
pub use curve::{bonus, Curve, Unlocks};
pub use state::DmdWorld;
