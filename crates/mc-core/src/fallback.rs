//! FALLBACKS (`docs/extensions/fallbacks/SPEC.md`; always on, no setting): every block, item, entity and block entity this game has and vanilla 1.6.4 lacks has a row
//! here naming the vanilla thing it stands in for. One table, read by everything that must show or keep content for a build that does not know it:
//!
//! - the server's per-client rewrite (F3: a client whose [level](client_level) is below a row's `since` is sent the stand-in),
//! - the simulation of an id this build lacks (F2: [`UNKNOWN_BLOCK`] / [`UNKNOWN_ITEM`], the placeholder every unregistered id above vanilla becomes),
//! - the client's look of such an id (F4: the `mcrs_unknown` sprite from [`unknown_sprite`]),
//! - the world file `mcrs/fallbacks.json` (F5: [`set_world_rows`] feeds the rows an older build reads back for ids it lacks),
//! - the strip routines of Custom Art and the Sonar (they ask [`stand_in_block`] / [`stand_in_item`]).
//!
//! **A new block id, item id, entity kind or block entity adds its row in the same commit**: the completeness tests (`fallback/tests.rs`, and the `since <= COMPAT`
//! test in `mc-net`) fail otherwise, and `entity_fallback` / `be_fallback` are exhaustive matches that stop compiling at a new variant.
//!
//! The **level** of a client is the `mc_update::COMPAT` of its build (announced on `MCRS|Ids`, inferred from its `REGISTER` when absent, see [`client_level`]).
//! A row applies to a client when `row.since > level`; with every client at or above the highest `since` nothing here changes a byte.

use crate::block::BlockProps;
use crate::block_entity::BlockEntity;
use crate::block_table::Material;
use crate::bp_ext::blocks::{row, SOUND_STONE};
use crate::entity::{Entity, HangingKind, MobKind};
use crate::item_table::ItemProps;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{OnceLock, RwLock};

#[cfg(test)]
mod tests;
/// Serialises the tests that set the process-wide world rows.
#[cfg(test)]
pub(crate) static ROWS_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
pub mod world_file;

// ---------------------------------------------------------------------------------------------------------------- levels

/// A client that is not ours (or sends nothing we recognise): every non-vanilla id is substituted for it.
pub const VANILLA_LEVEL: u32 = 0;
/// A Rust client from before `MCRS|Ids` that registered `MCRS|Ext`: it knows the backports, VOX and Custom Art ids (200..=233, 2400..=2402).
pub const LEGACY_LEVEL: u32 = 30;
/// A client that registered `MCRS|Sonar` (the block 240) but does not announce `MCRS|Ids`.
pub const SONAR_LEVEL: u32 = 31;
/// The first build with the fallbacks (the rollback floor, user 2026-11-13): it announces `MCRS|Ids` and draws an id it has no row for as the unknown block. A client
/// below it is sent bedrock for an id the server has no row for. Never above `mc_update::COMPAT` (tested in `mc-net`).
pub const FLOOR_LEVEL: u32 = 32;

/// The note block the Sonar (240) is sent as (`sonar_sub.rs` and [`BLOCKS`] use this one number).
pub const SONAR_STAND_IN: i32 = 25;
/// What an id without any row (a placeholder) is sent as to a client below [`FLOOR_LEVEL`]: bedrock (a block) and the bedrock item.
pub const PLACEHOLDER_STAND_IN: i32 = 7;

/// The level of a client: what it announced on `MCRS|Ids`, else inferred from the channels it registered (never a kick, user 2026-11-11).
///
/// `MCRS|Ext` alone is not enough for [`LEGACY_LEVEL`]: the Rust clients of COMPAT 2..27 register it but lack the VOX blocks (206..=218, COMPAT 27, which also registered
/// `MCRS|Vox`), so `Ext` without `Vox` is treated as vanilla (everything substituted, nothing crashes).
pub fn client_level(announced: Option<u32>, registered_ext: bool, registered_vox: bool, registered_sonar: bool) -> u32 {
    if let Some(l) = announced {
        return l;
    }
    if registered_sonar {
        SONAR_LEVEL
    } else if registered_ext && registered_vox {
        LEGACY_LEVEL
    } else {
        VANILLA_LEVEL
    }
}

// ---------------------------------------------------------------------------------------------------------------- rows

/// What happens to the metadata (or damage) of a substituted block (item).
#[derive(Clone, Copy, Debug)]
pub enum Meta {
    /// The stand-in has no variants: 0.
    Zero,
    /// The same value (the stand-in's metadata means the same, e.g. a facing).
    Keep,
    /// A function of the value (a mask, a range the stand-in accepts).
    Map(fn(i32) -> i32),
    /// A function of the value as a table over 0..16 (what a world file stores for a [`Meta::Map`] of a newer build).
    Table(&'static [i32; 16]),
}

impl Meta {
    pub fn apply(self, m: i32) -> i32 {
        match self {
            Meta::Zero => 0,
            Meta::Keep => m,
            Meta::Map(f) => f(m),
            Meta::Table(t) => t[(m & 15) as usize],
        }
    }
}

/// One non-vanilla block id and its stand-in.
#[derive(Clone, Copy, Debug)]
pub struct BlockFallback {
    pub id: i32,
    /// The name in the world file (never renamed).
    pub key: &'static str,
    /// The `mc_update::COMPAT` that introduced the id: a client below it is sent `to`.
    pub since: u32,
    /// The vanilla block (<= 173) it is sent as.
    pub to: i32,
    pub meta: Meta,
}

/// One non-vanilla item id and its stand-in (a block's item has the block's id).
#[derive(Clone, Copy, Debug)]
pub struct ItemFallback {
    pub id: i32,
    pub key: &'static str,
    pub since: u32,
    /// The vanilla item it is sent as; -1: not sent at all (the slot is empty for that client).
    pub to: i32,
    pub damage: Meta,
    /// Whether the NBT tag goes along (false for every row today: a vanilla client cannot read a custom tag).
    pub keep_tag: bool,
}

/// What a client below the entity's level is sent (F3). Vanilla: the kind exists in vanilla (or is a vanilla kind with extra data a vanilla client ignores).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntityFallback {
    Vanilla,
    /// Spawned as this vanilla kind (`kind`: its `Entities` save id, `mob_type`: its AddMob id).
    As { kind: &'static str, mob_type: i32 },
    /// Not sent to that client at all (the spawn and every later packet of it).
    Marker,
}

/// What happens to a block entity's packet 132 for a client below the level of its block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BeFallback {
    /// A kind a vanilla client understands: sent as it is.
    Vanilla,
    /// A new kind a vanilla client understands, whose data must also survive on a placeholder block (F2 keeps it verbatim): sent as it is.
    Keep,
    /// A kind a vanilla client has no packet for: not sent.
    Drop,
}

const fn bf(id: i32, key: &'static str, since: u32, to: i32, meta: Meta) -> BlockFallback {
    BlockFallback { id, key, since, to, meta }
}

const fn itf(id: i32, key: &'static str, since: u32, to: i32, damage: Meta) -> ItemFallback {
    ItemFallback { id, key, since, to, damage, keep_tag: false }
}

/// A dispenser has the facings 0..=5; an observer placed vertically while looking east or west (6 down, 7 up) keeps its front face as down or up.
fn dispenser_facing(m: i32) -> i32 {
    match m & 7 {
        6 => 0,
        7 => 1,
        f => f,
    }
}

/// A chest has the facings 2..=5; a barrel also faces up and down (0 / 1, which stay 2 here). The open bit (8) is masked off first, so an open barrel
/// keeps the same stand-in as a closed one.
fn chest_facing(m: i32) -> i32 {
    let f = m & 7;
    if f < 2 { 2 } else { f }
}

/// Every non-vanilla block id, in id order. The user may change any stand-in (2026-11-13: "the closest vanilla block for each").
pub static BLOCKS: [BlockFallback; 22] = [
    bf(200, "stonecutter", LEGACY_LEVEL, 98, Meta::Zero),
    bf(201, "stained_glass", LEGACY_LEVEL, 20, Meta::Zero),
    bf(202, "stained_glass_pane", LEGACY_LEVEL, 102, Meta::Zero),
    bf(203, "observer", LEGACY_LEVEL, 23, Meta::Map(dispenser_facing)),
    bf(204, "wither_rose", LEGACY_LEVEL, 38, Meta::Zero),
    bf(205, "inverted_daylight_detector", LEGACY_LEVEL, 151, Meta::Keep),
    bf(206, "composter", LEGACY_LEVEL, 118, Meta::Zero),
    bf(207, "barrel", LEGACY_LEVEL, 54, Meta::Map(chest_facing)),
    bf(208, "kiln", LEGACY_LEVEL, 118, Meta::Zero),
    bf(209, "butcher_block", LEGACY_LEVEL, 5, Meta::Zero),
    bf(210, "cartography_table", LEGACY_LEVEL, 58, Meta::Zero),
    bf(211, "fletching_table", LEGACY_LEVEL, 58, Meta::Zero),
    bf(212, "loom", LEGACY_LEVEL, 58, Meta::Zero),
    bf(214, "grindstone", LEGACY_LEVEL, 145, Meta::Zero),
    bf(215, "smithing_table", LEGACY_LEVEL, 58, Meta::Zero),
    bf(216, "bell", LEGACY_LEVEL, 41, Meta::Zero),
    bf(217, "guard_post", LEGACY_LEVEL, 85, Meta::Zero),
    bf(218, "ledger", LEGACY_LEVEL, 47, Meta::Zero),
    // (BP-15, COMPAT 39) packed ice: an older client is sent ice
    bf(219, "packed_ice", 39, 79, Meta::Zero),
    bf(232, "easel", LEGACY_LEVEL, 58, Meta::Zero),
    bf(233, "disc_lathe", LEGACY_LEVEL, 84, Meta::Zero),
    bf(240, "sonar", SONAR_LEVEL, SONAR_STAND_IN, Meta::Zero),
];

/// Every non-vanilla item id, in id order: the block items (damage 0 on the stand-in), the Custom Art items.
pub static ITEMS: [ItemFallback; 25] = [
    itf(200, "stonecutter", LEGACY_LEVEL, 98, Meta::Zero),
    itf(201, "stained_glass", LEGACY_LEVEL, 20, Meta::Zero),
    itf(202, "stained_glass_pane", LEGACY_LEVEL, 102, Meta::Zero),
    itf(203, "observer", LEGACY_LEVEL, 23, Meta::Zero),
    itf(204, "wither_rose", LEGACY_LEVEL, 38, Meta::Zero),
    itf(205, "inverted_daylight_detector", LEGACY_LEVEL, 151, Meta::Zero),
    itf(206, "composter", LEGACY_LEVEL, 118, Meta::Zero),
    itf(207, "barrel", LEGACY_LEVEL, 54, Meta::Zero),
    itf(208, "kiln", LEGACY_LEVEL, 118, Meta::Zero),
    itf(209, "butcher_block", LEGACY_LEVEL, 5, Meta::Zero),
    itf(210, "cartography_table", LEGACY_LEVEL, 58, Meta::Zero),
    itf(211, "fletching_table", LEGACY_LEVEL, 58, Meta::Zero),
    itf(212, "loom", LEGACY_LEVEL, 58, Meta::Zero),
    itf(214, "grindstone", LEGACY_LEVEL, 145, Meta::Zero),
    itf(215, "smithing_table", LEGACY_LEVEL, 58, Meta::Zero),
    itf(216, "bell", LEGACY_LEVEL, 41, Meta::Zero),
    itf(217, "guard_post", LEGACY_LEVEL, 85, Meta::Zero),
    itf(218, "ledger", LEGACY_LEVEL, 47, Meta::Zero),
    itf(219, "packed_ice", 39, 79, Meta::Zero),
    itf(232, "easel", LEGACY_LEVEL, 58, Meta::Zero),
    itf(233, "disc_lathe", LEGACY_LEVEL, 84, Meta::Zero),
    itf(240, "sonar", SONAR_LEVEL, SONAR_STAND_IN, Meta::Zero),
    itf(2400, "custom_painting", LEGACY_LEVEL, 321, Meta::Zero),
    itf(2401, "blank_disc", LEGACY_LEVEL, 2256, Meta::Zero),
    itf(2402, "custom_disc", LEGACY_LEVEL, 2256, Meta::Zero),
];

/// The window types (packet 100) this game adds and their level (stonecutter 12, easel 13, disc lathe 14): a client below it is not sent the window (the use does nothing for it).
pub static WINDOWS: [(u8, u32); 3] = [(12, LEGACY_LEVEL), (13, LEGACY_LEVEL), (14, LEGACY_LEVEL)];

/// The highest `since` of every row (the level at which nothing is substituted any more).
pub fn max_since() -> u32 {
    let b = BLOCKS.iter().map(|r| r.since);
    let i = ITEMS.iter().map(|r| r.since);
    let w = WINDOWS.iter().map(|w| w.1);
    b.chain(i).chain(w).max().unwrap_or(VANILLA_LEVEL)
}

// ---------------------------------------------------------------------------------------------------------------- lookups

/// The row of a block id in the built-in table.
pub fn block_row(id: i32) -> Option<&'static BlockFallback> {
    BLOCKS.iter().find(|r| r.id == id)
}

/// The row of an item id in the built-in table.
pub fn item_row(id: i32) -> Option<&'static ItemFallback> {
    ITEMS.iter().find(|r| r.id == id)
}

static WORLD_MAX_SINCE: AtomicU32 = AtomicU32::new(0);
static WORLD_ITEMS_MAX_SINCE: AtomicU32 = AtomicU32::new(0);
static WORLD_ROWS: RwLock<Vec<BlockFallback>> = RwLock::new(Vec::new());
static WORLD_ITEMS: RwLock<Vec<ItemFallback>> = RwLock::new(Vec::new());

/// F5: the stand-ins the world file declares for ids this build lacks (replaces the previous set; an empty list clears it). Rows for ids this build has a row of are ignored
/// by the lookups.
pub fn set_world_rows(rows: Vec<BlockFallback>) {
    WORLD_MAX_SINCE.store(rows.iter().map(|r| r.since).max().unwrap_or(0), Ordering::Relaxed);
    *WORLD_ROWS.write().unwrap_or_else(|e| e.into_inner()) = rows;
}

/// F5: the same for items.
pub fn set_world_item_rows(rows: Vec<ItemFallback>) {
    WORLD_ITEMS_MAX_SINCE.store(rows.iter().map(|r| r.since).max().unwrap_or(0), Ordering::Relaxed);
    *WORLD_ITEMS.write().unwrap_or_else(|e| e.into_inner()) = rows;
}

/// The world-declared row of an id (only ids without a built-in row and without a registered block ever reach it).
pub fn world_row(id: i32) -> Option<BlockFallback> {
    WORLD_ROWS.read().unwrap_or_else(|e| e.into_inner()).iter().find(|r| r.id == id).copied()
}

/// The world-declared row of an item id.
pub fn world_item_row(id: i32) -> Option<ItemFallback> {
    WORLD_ITEMS.read().unwrap_or_else(|e| e.into_inner()).iter().find(|r| r.id == id).copied()
}

/// The world rows (blocks, items) as they are set now (the world file keeps those of ids this build lacks when it writes).
pub fn world_rows_now() -> (Vec<BlockFallback>, Vec<ItemFallback>) {
    (WORLD_ROWS.read().unwrap_or_else(|e| e.into_inner()).clone(), WORLD_ITEMS.read().unwrap_or_else(|e| e.into_inner()).clone())
}

/// The level from which the server substitutes nothing for a client (F3): [`FLOOR_LEVEL`] (placeholders), the highest `since` of the built-in rows and of the world's
/// rows. A client at or above it is sent every byte as it is: the whole rewrite is skipped with one comparison.
pub fn sub_ceiling() -> u32 {
    static BUILTIN: OnceLock<u32> = OnceLock::new();
    let built = *BUILTIN.get_or_init(|| max_since().max(FLOOR_LEVEL));
    built.max(WORLD_MAX_SINCE.load(Ordering::Relaxed)).max(WORLD_ITEMS_MAX_SINCE.load(Ordering::Relaxed))
}

/// One non-vanilla mob type of packet 24 (AddMob) and what a client below `since` is sent (none exists yet: a future mob adds its row here, with its `entity_fallback` /
/// `mob_fallback` arm).
#[derive(Clone, Copy, Debug)]
pub struct MobTypeRow {
    pub mob_type: i32,
    pub since: u32,
    pub to: EntityFallback,
}

/// Every non-vanilla AddMob type (empty today: every mob kind is a vanilla one).
pub static MOB_TYPES: [MobTypeRow; 0] = [];

/// What a client of `level` is sent for an AddMob of this type.
pub fn mob_type_for(mob_type: i32, level: u32) -> EntityFallback {
    match MOB_TYPES.iter().find(|r| r.mob_type == mob_type) {
        Some(r) if r.since > level => r.to,
        _ => EntityFallback::Vanilla,
    }
}

/// Whether the block entity with this save id is not sent to a client that lacks its block (`be_fallback` is [`BeFallback::Drop`]; a test ties the two).
pub fn be_id_dropped(save_id: &str) -> bool {
    matches!(save_id, "Sonar")
}

/// The vanilla block a block id stands in for, `None` for a vanilla id (the strip routines of Custom Art and the Sonar).
pub fn stand_in_block(id: i32) -> Option<i32> {
    block_row(id).map(|r| r.to)
}

/// The vanilla item an item id stands in for, `None` for a vanilla id.
pub fn stand_in_item(id: i32) -> Option<i32> {
    item_row(id).map(|r| r.to).filter(|to| *to >= 0)
}

/// Whether `id` is an item of vanilla 1.6.4's table.
pub fn is_vanilla_item(id: i32) -> bool {
    crate::item_table::ITEMS.binary_search_by_key(&id, |p| p.id).is_ok()
}

/// A block id above vanilla that this build does not register (F2 gives it [`UNKNOWN_BLOCK`] behaviour).
pub fn is_placeholder_block(id: i32) -> bool {
    (crate::block::MAX_VANILLA_BLOCK_ID + 1..4096).contains(&id) && crate::block::registered(id).is_none()
}

/// An item id outside vanilla that this build does not register: 174..=255 and 2300.. (the vanilla gaps 422..2255 and 2268..2299 stay unregistered).
pub fn is_placeholder_item(id: i32) -> bool {
    ((174..=255).contains(&id) || (2300..=32000).contains(&id)) && crate::item::registered(id).is_none()
}

/// What a client of `level` is sent for a block `(id, meta)`: the stand-in when a row (built-in, else the world's) applies, bedrock for a placeholder id of a client below
/// the [floor](FLOOR_LEVEL), else the block itself.
pub fn block_for(id: i32, meta: i32, level: u32) -> (i32, i32) {
    if id <= crate::block::MAX_VANILLA_BLOCK_ID || !(0..4096).contains(&id) {
        return (id, meta);
    }
    if let Some(r) = block_row(id) {
        return if r.since > level { (r.to, r.meta.apply(meta)) } else { (id, meta) };
    }
    if is_placeholder_block(id) {
        if let Some(r) = world_row(id) {
            if r.since > level {
                return (r.to, r.meta.apply(meta));
            }
        } else if level < FLOOR_LEVEL {
            return (PLACEHOLDER_STAND_IN, 0);
        }
    }
    (id, meta)
}

/// What a client of `level` is sent for an item stack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemFor {
    /// As it is.
    Same,
    /// This item and damage; `keep_tag`: the tag goes along.
    As { id: i32, damage: i32, keep_tag: bool },
    /// Not sent (an empty slot).
    Hidden,
}

pub fn item_for(id: i32, damage: i32, level: u32) -> ItemFor {
    if let Some(r) = item_row(id) {
        if r.since <= level {
            return ItemFor::Same;
        }
        return if r.to < 0 { ItemFor::Hidden } else { ItemFor::As { id: r.to, damage: r.damage.apply(damage), keep_tag: r.keep_tag } };
    }
    if is_placeholder_item(id) {
        if let Some(r) = world_item_row(id) {
            if r.since > level {
                return if r.to < 0 { ItemFor::Hidden } else { ItemFor::As { id: r.to, damage: r.damage.apply(damage), keep_tag: false } };
            }
        } else if level < FLOOR_LEVEL {
            return ItemFor::As { id: PLACEHOLDER_STAND_IN, damage: 0, keep_tag: false };
        }
    }
    ItemFor::Same
}

/// Whether a client of `level` is sent window type `kind` (packet 100); the vanilla types are always allowed.
pub fn window_allowed(kind: u8, level: u32) -> bool {
    WINDOWS.iter().find(|w| w.0 == kind).is_none_or(|w| w.1 <= level)
}

// ---------------------------------------------------------------------------------------------------------------- entities and block entities

/// What a vanilla client is sent for this entity. An exhaustive match: a new entity kind must say here what it becomes.
pub fn entity_fallback(e: &Entity) -> EntityFallback {
    match e {
        Entity::FallingBlock(_)
        | Entity::Item(_)
        | Entity::PrimedTnt(_)
        | Entity::Firework(_)
        | Entity::Thrown(_)
        | Entity::Bobber(_)
        | Entity::Arrow(_)
        | Entity::Fireball(_)
        | Entity::XpOrb(_)
        | Entity::Bat(_)
        | Entity::Player(_)
        | Entity::EnderEye(_)
        | Entity::Crystal(_)
        | Entity::Minecart(_)
        | Entity::Boat(_) => EntityFallback::Vanilla,
        Entity::PathMob(m) => mob_fallback(m.kind),
        Entity::Hanging(h) => match &h.kind {
            HangingKind::LeashKnot | HangingKind::Painting { .. } | HangingKind::ItemFrame { .. } => EntityFallback::Vanilla,
            // a vanilla client has no custom art: the painting is not sent (as the art channel's own gate does today)
            HangingKind::CustomPainting { .. } => EntityFallback::Marker,
        },
    }
}

/// The fallback of a mob kind (every kind is vanilla today; the VOX villager is a vanilla villager with a `Vox` compound).
pub fn mob_fallback(k: MobKind) -> EntityFallback {
    match k {
        MobKind::Chicken
        | MobKind::Pig
        | MobKind::Cow
        | MobKind::Sheep
        | MobKind::Zombie
        | MobKind::Skeleton
        | MobKind::Creeper
        | MobKind::Spider
        | MobKind::Squid
        | MobKind::Slime
        | MobKind::MagmaCube
        | MobKind::Enderman
        | MobKind::MushroomCow
        | MobKind::Wolf
        | MobKind::Horse
        | MobKind::Villager
        | MobKind::IronGolem
        | MobKind::SnowGolem
        | MobKind::ZombiePigman
        | MobKind::Ghast
        | MobKind::Blaze
        | MobKind::EnderDragon
        | MobKind::Witch
        | MobKind::Ocelot
        | MobKind::Silverfish
        | MobKind::CaveSpider
        | MobKind::Wither => EntityFallback::Vanilla,
    }
}

/// What happens to a block entity's packet 132 for a client that does not know its block. An exhaustive match.
pub fn be_fallback(be: &BlockEntity) -> BeFallback {
    match be {
        BlockEntity::Chest(_)
        | BlockEntity::MobSpawner(_)
        | BlockEntity::Dispenser(_)
        | BlockEntity::Furnace(_)
        | BlockEntity::Piston(_)
        | BlockEntity::Dropper(_)
        | BlockEntity::Sign { .. }
        | BlockEntity::Note { .. }
        | BlockEntity::Skull { .. }
        | BlockEntity::Beacon { .. }
        | BlockEntity::Command { .. }
        | BlockEntity::Comparator(_)
        | BlockEntity::EnchantTable(_)
        | BlockEntity::EnderChest(_)
        | BlockEntity::DaylightDetector
        | BlockEntity::EndPortal
        | BlockEntity::RecordPlayer(_)
        | BlockEntity::Hopper(_)
        | BlockEntity::BrewingStand(_) => BeFallback::Vanilla,
        // the barrel's `Chest` and the lathe's `RecordPlayer` are vanilla kinds (above); the Sonar's own kind has no vanilla packet
        BlockEntity::Sonar(_) => BeFallback::Drop,
    }
}

// ---------------------------------------------------------------------------------------------------------------- the generic unknown

/// The sprite name of the unknown block and item (F4 registers [`unknown_sprite`] under it).
pub const UNKNOWN_SPRITE: &str = "mcrs_unknown";

const UNKNOWN: BlockProps = BlockProps {
    piston_move_behavior: 2,
    has_stats: false,
    ..row(-1, "mcrs_unknown", UNKNOWN_SPRITE, "Block", Material::Stone, true, -1.0, 6_000_000.0, 0, SOUND_STONE)
};

/// The block of an id this build does not register (generic id -1): a solid opaque stone-material cube, unbreakable in survival (hardness -1), resistance 6 000 000,
/// immovable by pistons, no drops, ticks, use or block entity. It cannot be destroyed by play, so the raw id survives until the newer build returns.
pub static UNKNOWN_BLOCK: BlockProps = UNKNOWN;

/// The generic item of an unregistered id: stacks to 64, has subtypes (the raw damage is kept), no tool or food behaviour.
pub static UNKNOWN_ITEM: ItemProps = ItemProps { id: -1, max_stack_size: 64, max_damage: 0, has_custom_data: true };

/// [`UNKNOWN_BLOCK`] with the real id (`props.id` is what the world dispatch and the renderer index by); `None` outside 174..=4095.
pub fn unknown_block_for(id: i32) -> Option<&'static BlockProps> {
    static TABLE: OnceLock<Vec<BlockProps>> = OnceLock::new();
    let first = crate::block::MAX_VANILLA_BLOCK_ID + 1;
    if !(first..4096).contains(&id) {
        return None;
    }
    let t = TABLE.get_or_init(|| (first..4096).map(|id| BlockProps { id, ..UNKNOWN }).collect());
    t.get((id - first) as usize)
}

/// [`UNKNOWN_ITEM`] with the real id.
pub fn unknown_item_for(id: i32) -> ItemProps {
    ItemProps { id, ..UNKNOWN_ITEM }
}

static ORACLE_VANILLA: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Test hook of the parity tests (`oracle_chunk`, `oracle_nbtfuzz`): with it set, the loaders treat an id this build lacks as the original does (a block id is erased,
/// an item stack and a block entity of it are dropped), so the goldens of the original 1.6.4 keep comparing byte for byte. Nothing but those tests sets it.
pub fn set_oracle_vanilla(on: bool) {
    ORACLE_VANILLA.store(on, std::sync::atomic::Ordering::Relaxed);
}

static OLDER_BUILD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Test hook of the rollback test (F6): with it set, this build behaves as the OLDER build a world is rolled back to: it lacks every block and item id of [`BLOCKS`] / [`ITEMS`]
/// (the registries answer `None`, so the ids become placeholders), the block entity kind "Sonar" and the Custom Painting (the test also runs the world with VOX off, as the
/// older build has none). Nothing but that test sets it.
pub fn set_older_build(on: bool) {
    OLDER_BUILD.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Whether [`set_older_build`] is on.
#[inline]
pub fn older_build() -> bool {
    OLDER_BUILD.load(std::sync::atomic::Ordering::Relaxed)
}

/// Whether the simulated older build lacks block `id`.
#[inline]
pub fn lacks_block(id: i32) -> bool {
    older_build() && BLOCKS.iter().any(|r| r.id == id)
}

/// Whether the simulated older build lacks item `id`.
#[inline]
pub fn lacks_item(id: i32) -> bool {
    older_build() && ITEMS.iter().any(|r| r.id == id)
}

/// Whether [`set_oracle_vanilla`] is on.
#[inline]
pub fn oracle_vanilla() -> bool {
    ORACLE_VANILLA.load(std::sync::atomic::Ordering::Relaxed)
}

/// [`UNKNOWN_ITEM`] with the real id, as a reference (`item::by_id`): `Some` only for a placeholder id ([`is_placeholder_item`]'s ranges, 174..=255 and 2300..=32000).
pub fn unknown_item_ref(id: i32) -> Option<&'static ItemProps> {
    static TABLE: OnceLock<Vec<ItemProps>> = OnceLock::new();
    if !((174..=255).contains(&id) || (2300..=32000).contains(&id)) {
        return None;
    }
    let t = TABLE.get_or_init(|| (174..=32000).map(unknown_item_for).collect());
    t.get((id - 174) as usize)
}

/// The name an unknown item shows.
pub fn unknown_item_name(id: i32) -> String {
    format!("Unknown item {id}")
}

/// The `mcrs_unknown` texture, 16 x 16 RGBA, drawn by code (our own art, no asset file): dark grey with a lighter rim and a magenta "?".
pub fn unknown_sprite() -> [u8; 16 * 16 * 4] {
    // a 5 x 7 question mark, drawn at 2x, placed at (3, 1)
    const GLYPH: [&str; 7] = [".###.", "#...#", "....#", "..##.", "..#..", ".....", "..#.."];
    let mut px = [0u8; 16 * 16 * 4];
    for y in 0..16usize {
        for x in 0..16usize {
            let rim = x == 0 || y == 0 || x == 15 || y == 15;
            let (gx, gy) = (x.wrapping_sub(3) / 2, y.wrapping_sub(1) / 2);
            let on = x >= 3 && y >= 1 && gx < 5 && gy < 7 && GLYPH[gy].as_bytes()[gx] == b'#';
            let c: [u8; 3] = if on {
                [0xE6, 0x2B, 0xE6]
            } else if rim {
                [0x5A, 0x5A, 0x5A]
            } else if (x + y) % 2 == 0 {
                [0x34, 0x34, 0x34]
            } else {
                [0x2C, 0x2C, 0x2C]
            };
            let o = (y * 16 + x) * 4;
            px[o..o + 3].copy_from_slice(&c);
            px[o + 3] = 255;
        }
    }
    px
}
