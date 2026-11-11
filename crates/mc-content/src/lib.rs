//! `mc-content`: content packs (ST-3 of the World Studio rework, `docs/extensions/studio/PLAN.md` section 2).
//!
//! * [`pack`]: the `.mcsp` pack - a deterministic zip of a manifest and typed sections (world gen today; entities, spawns, loot, structures and
//!   textures are carried and checked, their code comes with ST-4 to ST-6). A `.mcwg` is read as pack format 1.
//! * [`entities`]: the `entities/` and `spawns.json` sections (ST-5): entity variants (a vanilla base mob with a texture, scale, attributes, AI preset,
//!   drops and sounds) and their spawn rules.
//! * [`loot`]: the `loot/` section (ST-6): loot tables in the style of modern Minecraft (pools, weighted entries, conditions, functions) for the items of
//!   1.6.4, and the names they use ([`item_names`]).
//! * [`structures`]: the `structures/` section (ST-4): the placement JSON of an imported schematic (village piece or standalone).
//! * [`atmos`]: the `particles/`, `atmosphere/` and `textures/particle/` sections (ATM-1): custom particle emitters and fog volumes per biome, their
//!   validation, and the simulation the game and the World Studio preview share.
//! * [`lock`]: `<world>/content/lock.json` - the packs of a world in order and the numeric ids it gave their content (never reused).
//! * [`world`]: the world's `content/` folder - open and sync, add / remove / order / enable packs, backups and restore, the world gen part.
//! * [`library`]: `<game dir>/packs/` (and the old `worldgen-packs/`).
//! * [`wire`]: `MCRS|Content`, the join sync of a world's packs to our clients, cached by hash.
//!
//! No game dependencies: the server, the client, the World Studio and the Server Manager all link this crate.

pub mod atmos;
pub mod b64;
pub mod entities;
pub mod item_names;
mod item_names_table;
pub mod library;
pub mod lock;
pub mod loot;
pub mod pack;
pub mod structures;
pub mod wire;
pub mod world;

pub use pack::{read, read_file, ContentPack, Manifest, Meta, PackError, Section, Summary, EXTENSION, PACK_FORMAT};
pub use world::{LoadedPack, WorldContent};
