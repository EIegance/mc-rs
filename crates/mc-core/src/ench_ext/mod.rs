//! The enchanting / anvil / repair rework (an extension, not vanilla; default off): docs/extensions/enchanting-rework-design.md.
//! Pure functions, no world access and no I/O; core stays bug-for-bug 1.6.4 and nothing here is reached with the extension off.
//! ENCH-1: the configuration. ENCH-2: the table and power functions. ENCH-3: the repair economy (`repair`: item history, price,
//! quote). ENCH-4/5: the server's table (`PlayerMenu::button_click_ext`) and anvil (`anvil`: classify / evaluate, called by
//! `PlayerMenu::anvil_update_result_ext`) call them, only when `enchanting-rework` is on.

pub mod anvil;
pub mod config;
pub mod hoes;
pub mod num;
pub mod power;
pub mod repair;
pub mod table;

pub use config::{ConfigError, EnchConfig, Parsed, VanillaClients};

/// The codes of a refusal notice (`MCRS|Ench` kind 1; `mc_net::ench_channel` re-exports them).
pub mod notice {
    pub const OTHER: u8 = 0;
    /// The table: not enough lapis lazuli.
    pub const LAPIS: u8 = 1;
    /// The table: not enough experience levels.
    pub const LEVELS: u8 = 2;
    /// A book was refused (anvil, ENCH-5).
    pub const BOOK: u8 = 3;
}
