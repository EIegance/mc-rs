//! Minecraft 1.6.4 game logic ported to Rust, bug-for-bug. Every module is verified against golden data
//! recorded from the original game (`oracle/`, `tools/scripts/oracle.py`); see docs/FIDELITY.md.

pub mod biome;
pub mod block;
pub mod block_entity;
pub mod block_logic;
mod block_table;
pub mod chunk;
pub mod end;
pub mod entity;
pub mod entity_nbt;
pub mod decorator_table;
pub mod biome_layer;
pub mod biome_source;
pub mod feature;
pub mod inventory;
pub mod anvil;
pub mod enchant;
pub mod game_rules;
pub mod item_display_names;
pub mod lang_names;
pub mod item;
pub mod menu;
pub mod item_table;
pub mod compression;
pub mod crafting;
pub mod recipe_table;
pub mod tool_table;
pub mod level;
pub mod math_helper;
pub mod nbt;
pub mod nether;
pub mod noise;
pub mod overworld;
#[cfg(feature = "perf-layer")]
pub mod perf;
pub mod populate;
pub mod pending_ticks;
pub mod pos_hash;
pub mod potion;
pub mod region;
pub mod scoreboard;
pub mod server;
pub mod structure;
pub mod tree;
pub mod village;
pub mod world;
