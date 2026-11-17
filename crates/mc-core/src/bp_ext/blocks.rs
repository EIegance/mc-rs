//! The new-block base of the backports (BP-10, `docs/extensions/backports/PLAN.md` 2.1): the blocks with ids 200..=231 (`mc_backports::ids`), which
//! 1.6.4's generated block table does not have. This file is their second table: [`BLOCKS`] holds the block properties (hardness, sound, light, opacity,
//! material, render pass, ...), [`ITEMS`] the block items, [`RECIPES`] the crafting recipes and [`SMELTING`] the furnace recipes the switches give.
//!
//! **Switch off** (user answer 12): a block a world already has stays and keeps working - the properties are always answered, whatever the switch. The
//! switch only stops new ones: the recipes and the creative entry ask the switch ([`crafts`], [`in_creative`]); a world with the switch off simply never
//! meets an id of this table, so it is vanilla. The vanilla table (`block_table.rs`) is untouched; `crate::block` asks this one only for an id it does not know.
//!
//! Adding a block (stained glass, observers, ...): a row in [`ROWS`] and [`ITEMS`], its `BlockDef` in `mc_backports::ids`, the render row and the creative
//! place in the client (`client/src/backport_blocks.rs`), the recipes below, and the arms of the world's per-block dispatch it needs.

use crate::block::{BlockProps, Sounds};
use crate::block_table::Material;
use crate::crafting::Grid;
use crate::item::ItemStack;
use crate::item_table::ItemProps;
use mc_backports::{ids, Backports, Feature};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

/// The first and last block id of the reserved range (`mc_backports::ids::BLOCK_RANGE`).
pub const FIRST: i32 = 200;
pub const LAST: i32 = 231;
/// The stonecutter (`ids::STONECUTTER`, BP-14): a full cube with a menu that cuts the stone family one block at a time ([`super::stonecutter`]).
pub const STONECUTTER: i32 = ids::STONECUTTER as i32;
/// The daylight detector of 1.6.4 and the inverted one (`ids::INVERTED_DAYLIGHT_DETECTOR`).
pub const DAYLIGHT_DETECTOR: i32 = 151;
pub const INVERTED_DETECTOR: i32 = ids::INVERTED_DAYLIGHT_DETECTOR as i32;
/// Stained glass and its pane (`ids::STAINED_GLASS`, `ids::STAINED_GLASS_PANE`): the metadata is the colour, as for wool (0 white .. 15 black).
pub const STAINED_GLASS: i32 = ids::STAINED_GLASS as i32;
pub const STAINED_GLASS_PANE: i32 = ids::STAINED_GLASS_PANE as i32;
/// The observer (`ids::OBSERVER`): the metadata is the facing (0..=5, the piston's numbering: the side it watches), bit 8 = powered. A vertical
/// observer (down 0, up 1) placed by a player looking east or west has 6 (down) or 7 (up) instead: the same facing, with its arrow faces on the west and
/// east sides ([`observer_facing`], [`observer_arrow_across`]).
pub const OBSERVER: i32 = ids::OBSERVER as i32;

/// The facing (0 down .. 5 east, the side the observer watches) of an observer with metadata `meta`: bits 0..2, where 6 and 7 are down and up (placed
/// looking east / west).
#[inline]
pub fn observer_facing(meta: i32) -> i32 {
    match meta & 7 {
        6 => 0,
        7 => 1,
        f => f,
    }
}

/// Whether the arrow faces of a vertical observer (`meta`) are the west and east ones (it was placed by a player looking east or west) rather than the
/// north and south ones.
#[inline]
pub fn observer_arrow_across(meta: i32) -> bool {
    meta & 7 >= 6
}

/// The wither rose (`ids::WITHER_ROSE`): a cross-model flower (BP-12).
pub const WITHER_ROSE: i32 = ids::WITHER_ROSE as i32;

/// Packed ice (`ids::PACKED_ICE`, BP-15): an opaque cube.
pub const PACKED_ICE: i32 = ids::PACKED_ICE as i32;

/// Whether `id` lies in the range the backports reserve for their blocks (registered or not).
#[inline]
pub const fn in_range(id: i32) -> bool {
    id >= FIRST && id <= LAST
}

const fn sounds(key: &'static str, brk: &'static str, step: &'static str, place: &'static str) -> Sounds {
    Sounds { key, volume: 1.0, pitch: 1.0, break_sound: brk, step_sound: step, place_sound: place }
}

/// `Block.WOOD_SOUND`, `STONE_SOUND` and `GLASS_SOUND` of 1.6.4.
pub const SOUND_WOOD: Sounds = sounds("wood", "dig.wood", "step.wood", "dig.wood");
pub const SOUND_STONE: Sounds = sounds("stone", "dig.stone", "step.stone", "dig.stone");
pub const SOUND_GRASS: Sounds = sounds("grass", "dig.grass", "step.grass", "dig.grass");
pub const SOUND_GLASS: Sounds = sounds("stone", "random.glass", "step.stone", "step.stone");

/// A full-cube block row with the defaults of `Block`'s constructor; the caller overrides what differs with `..` (the shape, the render type, the block
/// entity, ...). `opaque`: a solid, light-blocking cube (opacity 255, solid render) - false is a see-through block (opacity 0).
#[allow(clippy::too_many_arguments)]
pub const fn row(id: i32, key: &'static str, sprite: &'static str, class: &'static str, material: Material, opaque: bool, hardness: f32, resistance: f32, light: i32, sounds: Sounds) -> BlockProps {
    BlockProps {
        id,
        key: Some(key),
        sprite_name: Some(sprite),
        class,
        material,
        solid_render: opaque,
        opacity: if opaque { 255 } else { 0 },
        translucent: false,
        light,
        uses_neighbor_light: !opaque,
        mining_time: hardness,
        blast_resistance: resistance,
        ticks_randomly: false,
        has_block_entity: false,
        shape: [0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        slipperiness: 0.6,
        gravity: 1.0,
        is_cube: opaque,
        render_type: 0,
        can_ray_trace: true,
        is_signal_source: false,
        piston_move_behavior: 0,
        is_solid: opaque,
        has_stats: true,
        accepts_immediate_ticks: true,
        is_analog_signal_source: false,
        render_layer: 0,
        is_solid_render_fn: opaque,
        f_12284928: true,
        sounds,
    }
}

/// The rows, in id order. Stained glass (201) is glass with a translucent render pass and a colour in its metadata (class `GlassBlock`: it drops nothing
/// by itself and only silk touch keeps it); the pane (202) is a `PaneBlock` of the same kind. The inverted daylight detector (205) is the daylight
/// detector's row with another id: wood, hardness 0.2, 6 tall (0.375), a signal source with a block entity (`DaylightDetectorBlock` is its class too, so
/// the world's dispatch by class treats them alike).
pub(crate) const ROWS: [BlockProps; 7] = [
    // the stonecutter (200): a stone cube (hardness 3.5, as modern), class `StonecutterBlock`; its use opens the menu
    row(STONECUTTER, "bp.stonecutter", "bp_stonecutter_side", "StonecutterBlock", Material::Stone, true, 3.5, 3.5, 0, SOUND_STONE),
    BlockProps { render_layer: 1, ..row(STAINED_GLASS, "bp.stainedGlass", "glass", "GlassBlock", Material::Glass, false, 0.3, 1.5, 0, SOUND_GLASS) },
    BlockProps { render_layer: 1, render_type: 18, ..row(STAINED_GLASS_PANE, "bp.stainedGlassPane", "glass", "PaneBlock", Material::Glass, false, 0.3, 1.5, 0, SOUND_GLASS) },
    // the observer (203): a stone cube like a dispenser (hardness 3.0), a signal source (its back, while powered); class `ObserverBlock`
    BlockProps { is_signal_source: true, ..row(OBSERVER, "bp.observer", "bp_observer_side", "ObserverBlock", Material::Stone, true, 3.0, 3.0, 0, SOUND_STONE) },
    BlockProps {
        shape: [0.0, 0.0, 0.0, 1.0, 0.375, 1.0],
        has_block_entity: true,
        is_signal_source: true,
        ..row(INVERTED_DETECTOR, "bp.invertedDaylightDetector", "daylight_detector", "DaylightDetectorBlock", Material::Wood, false, 0.2, 1.0, 0, SOUND_WOOD)
    },
    // the wither rose (204): the rose's row (a `PlantBlock` of render type 1, the 0.3 .. 0.7 box 0.6 high, instant to break, no random tick: modern flowers
    // do not tick); its survival rule is `wither_rose_soil`
    BlockProps {
        translucent: true,
        render_type: 1,
        piston_move_behavior: 1,
        shape: [0.3f32 as f64, 0.0, 0.3f32 as f64, 0.7f32 as f64, 0.6f32 as f64, 0.7f32 as f64],
        ..row(WITHER_ROSE, "bp.witherRose", "flower_rose", "PlantBlock", Material::Plant, false, 0.0, 0.0, 0, SOUND_GRASS)
    },
    // packed ice (219; modern 1.7: hardness 0.5, resistance 0.5 as ice's 2.5 in 1.6.4's units, slipperiness 0.98, glass sounds): a full opaque cube that does not melt,
    // is not transparent and gives no water. Its material is dirt's (a solid, normal cube that needs no tool; the pickaxe speeds are ice's, `bp_ext::tools::tool_rules_block`;
    // the map colour is ice's, `world::maps`). Class `PackedIceBlock` (no random tick, no block entity): silk touch keeps it, nothing else drops it.
    BlockProps { slipperiness: f32::from_bits(0x3f7ae148), ..row(PACKED_ICE, "bp.packedIce", "bp_ice_packed", "PackedIceBlock", Material::Dirt, true, 0.5, 2.5, 0, SOUND_GLASS) },
];

/// The block properties of the backports.
pub static BLOCKS: [BlockProps; 7] = ROWS;

/// The properties of a backport block id (`None` for any other id, including a reserved id nothing uses yet).
#[inline]
pub fn by_id(id: i32) -> Option<&'static BlockProps> {
    if !in_range(id) {
        return None;
    }
    // (the VOX workstations 206.. are in their own table, `super::vox_blocks`)
    BLOCKS.iter().find(|b| b.id == id).or_else(|| super::vox_blocks::by_id(id))
}

/// `Block.OPACITIES[id]` and `Block.LIGHT[id]` of a backport block (0 for any other id).
pub fn opacity(id: i32) -> i32 {
    by_id(id).map_or(0, |b| b.opacity)
}

pub fn light(id: i32) -> i32 {
    by_id(id).map_or(0, |b| b.light)
}

/// The block items: one row per block (its item has the block's id).
const fn item(id: i32) -> ItemProps {
    ItemProps { id, max_stack_size: 64, max_damage: 0, has_custom_data: false }
}

/// (The colour is the item's damage, so a stack of glass is told apart by it: `has_custom_data`.)
const fn coloured_item(id: i32) -> ItemProps {
    ItemProps { id, max_stack_size: 64, max_damage: 0, has_custom_data: true }
}

static ITEMS: [ItemProps; 7] = [item(STONECUTTER), coloured_item(STAINED_GLASS), coloured_item(STAINED_GLASS_PANE), item(OBSERVER), item(INVERTED_DETECTOR), item(WITHER_ROSE), item(PACKED_ICE)];

/// `Item.BY_ID[id]` of a backport block item.
pub fn item_props(id: i32) -> Option<&'static ItemProps> {
    if !in_range(id) {
        return None;
    }
    ITEMS.iter().find(|i| i.id == id).or_else(|| super::vox_blocks::item_props(id))
}

/// Whether `id` is a block the backports add (its item can be placed).
pub fn is_block(id: i32) -> bool {
    by_id(id).is_some()
}

/// The switch of a backport block (`None` for any other id).
pub fn feature_of(id: i32) -> Option<Feature> {
    u16::try_from(id).ok().and_then(ids::block_by_id).map(|d| d.feature)
}

/// Whether the creative inventory offers the block: its switch is on. A block already in a world needs no entry to keep working. The inverted
/// detector has no entry of its own: in modern it is the same item as the normal one (a right-click toggles it), so the creative list shows one.
pub fn in_creative(b: Backports, id: i32) -> bool {
    id != INVERTED_DETECTOR && feature_of(id).is_some_and(|f| b.is(f))
}

/// The English name of a backport block's item (`/give`'s feedback, the anvil's rename check).
pub fn display_name(id: i32) -> Option<&'static str> {
    u16::try_from(id).ok().and_then(ids::block_by_id).map(|d| d.name)
}

/// The name of a backport block's item of metadata `meta` ("Red Stained Glass"; the other blocks have one name).
pub fn display_name_meta(id: i32, meta: i32) -> Option<&'static str> {
    match id {
        STAINED_GLASS => Some(GLASS_NAMES[(meta & 15) as usize]),
        STAINED_GLASS_PANE => Some(PANE_NAMES[(meta & 15) as usize]),
        _ => display_name(id),
    }
}

/// The 16 colours of stained glass in metadata order (the wool colours; 1.6.4's dye names).
pub const COLOURS: [&str; 16] = [
    "White", "Orange", "Magenta", "Light Blue", "Yellow", "Lime", "Pink", "Gray", "Light Gray", "Cyan", "Purple", "Blue", "Brown", "Green", "Red", "Black",
];
pub const GLASS_NAMES: [&str; 16] = [
    "White Stained Glass", "Orange Stained Glass", "Magenta Stained Glass", "Light Blue Stained Glass", "Yellow Stained Glass", "Lime Stained Glass",
    "Pink Stained Glass", "Gray Stained Glass", "Light Gray Stained Glass", "Cyan Stained Glass", "Purple Stained Glass", "Blue Stained Glass",
    "Brown Stained Glass", "Green Stained Glass", "Red Stained Glass", "Black Stained Glass",
];
pub const PANE_NAMES: [&str; 16] = [
    "White Stained Glass Pane", "Orange Stained Glass Pane", "Magenta Stained Glass Pane", "Light Blue Stained Glass Pane", "Yellow Stained Glass Pane",
    "Lime Stained Glass Pane", "Pink Stained Glass Pane", "Gray Stained Glass Pane", "Light Gray Stained Glass Pane", "Cyan Stained Glass Pane",
    "Purple Stained Glass Pane", "Blue Stained Glass Pane", "Brown Stained Glass Pane", "Green Stained Glass Pane", "Red Stained Glass Pane",
    "Black Stained Glass Pane",
];

/// `PaneBlock.shouldConnectTo` for what 1.6.4 does not know: a pane, iron bars or a stained pane join stained glass, and a stained pane joins the other
/// panes and the bars (modern: every pane and bar joins every other). The rest of the rule (an opaque cube, the same block, glass) stays the caller's.
/// `this` is the pane's block id, `other` the neighbour's.
#[inline]
pub const fn pane_joins(this: i32, other: i32) -> bool {
    const fn is_pane(id: i32) -> bool {
        id == 101 || id == 102 || id == STAINED_GLASS_PANE
    }
    other == STAINED_GLASS || (is_pane(this) && is_pane(other) && (this == STAINED_GLASS_PANE || other == STAINED_GLASS_PANE))
}

/// The wool / dye mapping: the stained glass colour (metadata) a dye item of damage `dye` gives (`BlockColored.getBlockFromDye`: the colours run the
/// other way round, ink sac 0 = black 15 .. bone meal 15 = white 0).
#[inline]
pub const fn colour_of_dye(dye: i32) -> i32 {
    !dye & 15
}

/// The soil a wither rose stands on (modern `WitherRoseBlock.mayPlaceOn`: the dirt blocks, farmland, netherrack, soul sand): grass, dirt, farmland (1.6.4's
/// flowers), and netherrack and soul sand. No light rule (a modern flower survives in the dark; the Nether has none).
#[inline]
pub const fn wither_rose_soil(below: i32) -> bool {
    matches!(below, 2 | 3 | 60 | 87 | 88)
}

/// The Wither effect (potion id 20) an entity in a wither rose gets, as `(amplifier, duration in ticks)`. Modern gives Wither I for 40 ticks; the user asked
/// for Wither II (amplifier 1).
pub const ROSE_EFFECT: (i32, i32) = (1, 40);

/// Whether a wither rose hurts an entity: not in peaceful (`difficulty` 0), never a player in creative mode.
#[inline]
pub const fn rose_poisons(difficulty: i32, creative_player: bool) -> bool {
    difficulty > 0 && !creative_player
}

/// The world-stamp key of a block id (`ids::BlockDef::key`).
pub fn stamp_key(id: i32) -> Option<&'static str> {
    u16::try_from(id).ok().and_then(ids::block_by_id).map(|d| d.key)
}

/// The stamp keys of the blocks in a `World::bp_blocks_used` mask (bit n = id 200 + n).
pub fn stamp_keys(mask: u32) -> Vec<&'static str> {
    (0..32).filter(|n| mask >> n & 1 != 0).filter_map(|n| stamp_key(FIRST + n)).collect()
}

// ---------------------------------------------------------------------------------------------------------------- recipes

/// What a recipe needs in the grid (the same shapes the vanilla table uses: `(item id, damage)`, damage -1 = any).
#[derive(Clone, Copy, Debug)]
pub enum Pattern {
    Shaped { width: usize, height: usize, items: &'static [Option<(i32, i32)>] },
    Shapeless(&'static [(i32, i32)]),
}

/// A crafting recipe of a backport: given while its switch is on.
#[derive(Clone, Copy, Debug)]
pub struct Recipe {
    pub feature: Feature,
    pub pattern: Pattern,
    /// `(item id, count, damage)`
    pub result: (i32, i32, i32),
}

/// 8 glass around a dye make 8 stained glass of its colour.
macro_rules! tint_recipe {
    ($dye:expr) => {{
        static RING: [Option<(i32, i32)>; 9] =
            [Some((20, 0)), Some((20, 0)), Some((20, 0)), Some((20, 0)), Some((351, $dye)), Some((20, 0)), Some((20, 0)), Some((20, 0)), Some((20, 0))];
        Recipe { feature: Feature::StainedGlass, pattern: Pattern::Shaped { width: 3, height: 3, items: &RING }, result: (STAINED_GLASS, 8, colour_of_dye($dye)) }
    }};
}

/// 6 stained glass of one colour (two rows of three) make 16 panes of that colour.
macro_rules! pane_recipe {
    ($c:expr) => {{
        static SIX: [Option<(i32, i32)>; 6] = [Some((STAINED_GLASS, $c)); 6];
        Recipe { feature: Feature::StainedGlass, pattern: Pattern::Shaped { width: 3, height: 2, items: &SIX }, result: (STAINED_GLASS_PANE, 16, $c) }
    }};
}

/// 6 cobblestone round 2 redstone and 1 nether quartz (the middle row; mirrored too) make an observer.
static OBSERVER_GRID: [Option<(i32, i32)>; 9] =
    [Some((4, 0)), Some((4, 0)), Some((4, 0)), Some((331, 0)), Some((331, 0)), Some((406, 0)), Some((4, 0)), Some((4, 0)), Some((4, 0))];

/// An iron ingot over three stone (modern: `" I "` / `"SSS"`) makes a stonecutter.
static STONECUTTER_GRID: [Option<(i32, i32)>; 6] = [None, Some((265, 0)), None, Some((1, 0)), Some((1, 0)), Some((1, 0))];

/// Two dirt and two gravel in a square (modern: `DG` / `GD`; the grid matches it mirrored too) make 4 coarse dirt. Plain dirt only: a coarse dirt (damage 1) is no ingredient.
static COARSE_DIRT_GRID: [Option<(i32, i32)>; 4] = [Some((3, 0)), Some((13, 0)), Some((13, 0)), Some((3, 0))];

/// The crafting recipes of the backport blocks, tried after every vanilla one: the stonecutter, stained glass (a ring of 8 glass round a dye, 8 pieces) and its panes
/// (6 glass of one colour, 16 panes), the observer, and the wither rose's black dye. (The inverted detector has none: it is made by a right-click.)
pub static RECIPES: [Recipe; 36] = [
    tint_recipe!(0), tint_recipe!(1), tint_recipe!(2), tint_recipe!(3), tint_recipe!(4), tint_recipe!(5), tint_recipe!(6), tint_recipe!(7),
    tint_recipe!(8), tint_recipe!(9), tint_recipe!(10), tint_recipe!(11), tint_recipe!(12), tint_recipe!(13), tint_recipe!(14), tint_recipe!(15),
    pane_recipe!(0), pane_recipe!(1), pane_recipe!(2), pane_recipe!(3), pane_recipe!(4), pane_recipe!(5), pane_recipe!(6), pane_recipe!(7),
    pane_recipe!(8), pane_recipe!(9), pane_recipe!(10), pane_recipe!(11), pane_recipe!(12), pane_recipe!(13), pane_recipe!(14), pane_recipe!(15),
    Recipe { feature: Feature::Stonecutter, pattern: Pattern::Shaped { width: 3, height: 2, items: &STONECUTTER_GRID }, result: (STONECUTTER, 1, 0) },
    Recipe { feature: Feature::Observer, pattern: Pattern::Shaped { width: 3, height: 3, items: &OBSERVER_GRID }, result: (OBSERVER, 1, 0) },
    // a wither rose makes one black dye (ink sac, dye damage 0; modern: the rose is a dye ingredient)
    Recipe { feature: Feature::WitherRose, pattern: Pattern::Shapeless(&[(WITHER_ROSE, 0)]), result: (351, 1, 0) },
    // (BP-15) 4 coarse dirt (dirt 3:1) from 2 dirt and 2 gravel in a square; packed ice has no recipe (as in 1.8)
    Recipe { feature: Feature::CoarseDirt, pattern: Pattern::Shaped { width: 2, height: 2, items: &COARSE_DIRT_GRID }, result: (3, 4, 1) },
];

/// The result of the grid among `list`, for the backports `b` (the first recipe whose switch is on and whose pattern matches).
pub fn craft_among(list: &[Recipe], b: Backports, g: &Grid) -> Option<ItemStack> {
    list.iter().find(|r| b.is(r.feature) && matches(&r.pattern, g)).map(|r| ItemStack::new(r.result.0, r.result.1, r.result.2))
}

fn matches(p: &Pattern, g: &Grid) -> bool {
    match p {
        Pattern::Shaped { width, height, items } => crate::crafting::shaped(g, *width, *height, items),
        Pattern::Shapeless(items) => crate::crafting::shapeless(g, items),
    }
}

/// [`craft_among`] over [`RECIPES`].
pub fn craft(b: Backports, g: &Grid) -> Option<ItemStack> {
    craft_among(&RECIPES, b, g).or_else(|| craft_among(&super::vox_blocks::RECIPES, b, g))
}

/// Whether a switch gives a crafting recipe for the block item `id`.
pub fn crafts(b: Backports, id: i32) -> bool {
    RECIPES.iter().chain(super::vox_blocks::RECIPES.iter()).any(|r| r.result.0 == id && b.is(r.feature))
}

/// A furnace recipe of a backport.
#[derive(Clone, Copy, Debug)]
pub struct Smelt {
    pub feature: Feature,
    pub input: i32,
    pub result: (i32, i32, i32),
    pub xp: f32,
}

/// The furnace recipes of the backport blocks. None yet.
pub static SMELTING: [Smelt; 0] = [];

/// Whether a chunk read from disk (or a chunk packet) keeps the stonecutter. 1.6.4 erases a block id without a block on loading
/// (`Chunk.validateBlockCounters`), and id 200 is the one backport id inside the range the oracle probes feed it (`oracle_chunk`: it must stay erased
/// there), so it survives only where the game says backports are in use: the host sets this before it reads its first chunk, the client when its server
/// announces a set. Off (the default, every test and tool) the loader is 1.6.4's. The other backport ids (201..) are beyond those probes and always kept.
static KEEP_ON_LOAD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Sets [`survives_load`]: `true` when any backport is in use in this process.
pub fn set_keep_on_load(on: bool) {
    KEEP_ON_LOAD.store(on, Ordering::Relaxed);
}

/// The backport ids (bit n = id 200 + n) the world's own stamp (`<world>/mcrs/backports.json`) lists: a world that stored a backport block keeps it on
/// load whatever the switches say (BP-14 answer 12: a placed block keeps working with its switch off). The host sets it from the stamp before its first
/// chunk read; 0 (no stamp: a vanilla or oracle world) keeps 1.6.4's erasing.
static STAMPED_ON_LOAD: AtomicU32 = AtomicU32::new(0);

/// Sets the stamped ids that survive a load ([`survives_load`]) from the ids a world's stamp lists (an id outside 200..=231 is ignored).
pub fn set_stamped_on_load(ids: impl IntoIterator<Item = i32>) {
    let mask = ids.into_iter().filter(|&id| in_range(id)).fold(0u32, |m, id| m | 1 << (id - FIRST));
    STAMPED_ON_LOAD.store(mask, Ordering::Relaxed);
}

/// Whether block `id` is kept when a chunk is loaded (see [`set_keep_on_load`] and [`set_stamped_on_load`]); every other id is the loader's own business.
#[inline]
pub fn survives_load(id: i32) -> bool {
    id != STONECUTTER || KEEP_ON_LOAD.load(Ordering::Relaxed) || (STAMPED_ON_LOAD.load(Ordering::Relaxed) >> (id - FIRST)) & 1 != 0
}

/// The process-wide set the furnace reads (it has no world at hand): the server sets it with the other process flags.
static ACTIVE: AtomicU64 = AtomicU64::new(0);

/// Sets the process-wide set ([`crate::bp_ext::set_process_flags`]).
pub fn set_active(b: Backports) {
    ACTIVE.store(b.bits(), Ordering::Relaxed);
}

fn active() -> Backports {
    Backports::from_bits(ACTIVE.load(Ordering::Relaxed))
}

/// The recipe among `list` for the input item, for the backports `b`.
pub fn smelt_among(list: &[Smelt], b: Backports, input: i32) -> Option<&Smelt> {
    list.iter().find(|s| s.input == input && b.is(s.feature))
}

/// The furnace result of a backport recipe (with the process-wide set).
pub fn smelting_result(input: i32) -> Option<ItemStack> {
    smelt_among(&SMELTING, active(), input).map(|s| ItemStack::new(s.result.0, s.result.1, s.result.2))
}

/// The experience of a backport recipe's result.
pub fn smelting_xp(result: i32) -> Option<f32> {
    SMELTING.iter().find(|s| s.result.0 == result && active().is(s.feature)).map(|s| s.xp)
}

// ---------------------------------------------------------------------------------------------------------------- the inverted daylight detector

/// `DaylightDetectorBlock.updateSignalStrength` of an inverted detector (ref 1.21.7): `15 - (sky light - sky darkening)` clamped to 0..15, with no sun
/// angle: the signal is strongest in the dark. (The normal detector keeps 1.6.4's curve.)
pub const fn inverted_output(sky_light: i32, sky_darkening: i32) -> i32 {
    let v = 15 - (sky_light - sky_darkening);
    if v < 0 {
        0
    } else if v > 15 {
        15
    } else {
        v
    }
}

/// The block a right-click turns a detector into: a normal one into an inverted one (only while `bp_inverted_detector` is on), an inverted one back
/// into a normal one (always: it is a block the world has, and turning it back is how it is undone).
pub fn toggled(b: Backports, id: i32) -> Option<i32> {
    match id {
        DAYLIGHT_DETECTOR if b.is(Feature::InvertedDetector) => Some(INVERTED_DETECTOR),
        INVERTED_DETECTOR => Some(DAYLIGHT_DETECTOR),
        _ => None,
    }
}

/// What breaking the block drops: an inverted detector gives a normal one (ref 1.21.7: one block with a state).
pub const fn drop_of(id: i32) -> Option<i32> {
    if id == INVERTED_DETECTOR { Some(DAYLIGHT_DETECTOR) } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rows_match_the_id_table_and_stay_in_the_reserved_range() {
        for b in &BLOCKS {
            assert!(in_range(b.id), "{}", b.id);
            assert!(ids::block_by_id(b.id as u16).is_some(), "an id in mc_backports::ids");
            assert!(b.key.unwrap().starts_with("bp."), "the translation key of a backport block");
            assert!(item_props(b.id).is_some(), "an item for {}", b.id);
            assert!(by_id(b.id).is_some() && is_block(b.id));
        }
        assert!(ITEMS.iter().all(|i| by_id(i.id).is_some()), "an item without a block");
        // the vanilla table is untouched: a reserved id is unknown to it
        assert!(crate::block_table::BLOCKS.iter().all(|b| !in_range(b.id)));
        // (206.. are the VOX workstations, in their own table; 213 (the lectern) has no block)
        assert!(by_id(200).is_some() && by_id(206).is_some() && by_id(213).is_none() && by_id(151).is_none() && by_id(-1).is_none());
    }

    #[test]
    fn the_inverted_detector_is_the_detector_with_another_id() {
        let (n, i) = (crate::block::by_id(151).unwrap(), by_id(INVERTED_DETECTOR).unwrap());
        assert_eq!((n.class, n.material, n.shape, n.has_block_entity, n.is_signal_source), (i.class, i.material, i.shape, i.has_block_entity, i.is_signal_source));
        assert_eq!((n.opacity, n.light, n.solid_render, n.is_cube, n.render_type, n.mining_time, n.blast_resistance), (i.opacity, i.light, i.solid_render, i.is_cube, i.render_type, i.mining_time, i.blast_resistance));
        assert_eq!(n.sounds, i.sounds);
        assert_eq!((n.piston_move_behavior, n.uses_neighbor_light, n.translucent), (i.piston_move_behavior, i.uses_neighbor_light, i.translucent));
    }

    #[test]
    fn the_inverted_output_is_the_dark_side_of_the_sky_light() {
        // ref 1.21.7 DaylightDetectorBlock.updateSignalStrength: i = 15 - i
        assert_eq!(inverted_output(15, 0), 0, "full sun: no signal");
        assert_eq!(inverted_output(0, 0), 15, "underground: full signal");
        assert_eq!(inverted_output(15, 11), 11, "a night (darkening 11): 15 - 4");
        assert_eq!(inverted_output(7, 0), 8);
        assert_eq!(inverted_output(0, 15), 15, "clamped (more darkness than light)");
        assert_eq!(inverted_output(3, -20), 0, "clamped at the other end");
        for s in 0..=15 {
            for d in 0..=11 {
                assert_eq!(inverted_output(s, d), (15 - (s - d)).clamp(0, 15));
            }
        }
    }

    #[test]
    fn a_right_click_swaps_the_detectors_and_the_switch_only_stops_the_way_in() {
        let on = Backports::none().with(Feature::InvertedDetector, true);
        assert_eq!(toggled(on, 151), Some(205));
        assert_eq!(toggled(on, 205), Some(151));
        assert_eq!(toggled(Backports::none(), 151), None, "off: a normal detector does nothing, as in 1.6.4");
        assert_eq!(toggled(Backports::none(), 205), Some(151), "off: an inverted one can still be turned back");
        assert_eq!(toggled(on, 152), None);
        assert_eq!(drop_of(205), Some(151));
        assert_eq!(drop_of(151), None);
    }

    #[test]
    fn the_creative_entry_and_the_recipes_follow_the_switch() {
        let on = Backports::none().with(Feature::InvertedDetector, true);
        assert!(!in_creative(on, 205) && !in_creative(Backports::none(), 205), "one detector item in the creative list: the inverted one has no entry");
        assert!(!in_creative(on, 151) && !in_creative(on, 1), "only the backport blocks");
        assert!(!in_creative(Backports::none().with(Feature::Sponge, true), 205), "another switch");
        assert_eq!(feature_of(205), Some(Feature::InvertedDetector));
        assert_eq!(stamp_keys(1 << 5), ["inverted_daylight_detector"]);
        assert!(stamp_keys(0).is_empty());
        assert!(stamp_keys(1 << 20).is_empty(), "an unregistered id has no key");
    }

    fn st(id: i32, meta: i32) -> Option<ItemStack> {
        Some(ItemStack::new(id, 1, meta))
    }

    static PLANKS_ROW: [Option<(i32, i32)>; 3] = [Some((5, 0)), Some((5, 0)), Some((5, 0))];
    static TEST_RECIPES: [Recipe; 2] = [
        Recipe { feature: Feature::InvertedDetector, pattern: Pattern::Shaped { width: 3, height: 1, items: &PLANKS_ROW }, result: (INVERTED_DETECTOR, 2, 0) },
        Recipe { feature: Feature::Sponge, pattern: Pattern::Shapeless(&[(1, 0), (2, 0)]), result: (3, 1, 0) },
    ];

    #[test]
    fn a_recipe_of_the_table_crafts_while_its_switch_is_on() {
        let on = Backports::none().with(Feature::InvertedDetector, true);
        let row = [st(5, 0), st(5, 0), st(5, 0), None, None, None, None, None, None];
        let g = Grid { width: 3, height: 3, items: &row };
        let r = craft_among(&TEST_RECIPES, on, &g).expect("the shaped recipe");
        assert_eq!((r.id, r.size, r.metadata), (INVERTED_DETECTOR, 2, 0));
        assert!(craft_among(&TEST_RECIPES, Backports::none(), &g).is_none(), "off: no recipe");
        assert!(craft_among(&TEST_RECIPES, Backports::none().with(Feature::Sponge, true), &g).is_none(), "another switch");
        // a shapeless one, any slots
        let two = [None, st(2, 0), None, None, None, st(1, 0), None, None, None];
        let g2 = Grid { width: 3, height: 3, items: &two };
        assert_eq!(craft_among(&TEST_RECIPES, Backports::all(), &g2).map(|r| r.id), Some(3));
        // not enough planks
        let short = [st(5, 0), st(5, 0), None, None, None, None, None, None, None];
        assert!(craft_among(&TEST_RECIPES, on, &Grid { width: 3, height: 3, items: &short }).is_none());
        // the real table has no recipe for the detector
        assert!(craft(Backports::all(), &g).is_none());
        assert!(!crafts(Backports::all(), 205));
    }

    #[test]
    fn a_furnace_recipe_of_the_table_smelts_while_its_switch_is_on() {
        static SMELT: [Smelt; 1] = [Smelt { feature: Feature::InvertedDetector, input: 12, result: (205, 1, 0), xp: 0.1 }];
        assert_eq!(smelt_among(&SMELT, Backports::none().with(Feature::InvertedDetector, true), 12).map(|s| s.result.0), Some(205));
        assert!(smelt_among(&SMELT, Backports::none(), 12).is_none());
        assert!(smelt_among(&SMELT, Backports::all(), 13).is_none());
        assert!(smelting_result(12).is_none() && smelting_xp(205).is_none());
    }

    fn grid_of(rows: [[Option<(i32, i32)>; 3]; 3]) -> Vec<Option<ItemStack>> {
        rows.iter().flatten().map(|c| c.map(|(id, m)| ItemStack::new(id, 1, m))).collect()
    }

    fn crafted(b: Backports, items: &[Option<ItemStack>]) -> Option<(i32, i32, i32)> {
        craft(b, &Grid { width: 3, height: 3, items }).map(|r| (r.id, r.size, r.metadata))
    }

    #[test]
    fn eight_glass_round_a_dye_make_eight_stained_glass_of_its_wool_colour() {
        let on = Backports::none().with(Feature::StainedGlass, true);
        let g = Some((20, 0));
        for dye in 0..16 {
            let items = grid_of([[g, g, g], [g, Some((351, dye)), g], [g, g, g]]);
            assert_eq!(crafted(on, &items), Some((STAINED_GLASS, 8, 15 - dye)), "dye {dye}");
            assert_eq!(colour_of_dye(dye), 15 - dye);
            assert_eq!(crafted(Backports::none(), &items), None, "off: no recipe");
            assert_eq!(crafted(Backports::none().with(Feature::Sponge, true), &items), None, "another switch");
        }
        // the ends of the wool mapping: ink sac = black (15), bone meal = white (0), rose red = red (14), lapis = blue (11)
        let ring = |d| grid_of([[g, g, g], [g, Some((351, d)), g], [g, g, g]]);
        assert_eq!(crafted(on, &ring(0)).map(|r| r.2), Some(15));
        assert_eq!(crafted(on, &ring(15)).map(|r| r.2), Some(0));
        assert_eq!(crafted(on, &ring(1)).map(|r| r.2), Some(14));
        assert_eq!(crafted(on, &ring(4)).map(|r| r.2), Some(11));
        // not a ring: seven glass, the dye off centre, another item in the middle
        assert_eq!(crafted(on, &grid_of([[g, g, g], [g, Some((351, 1)), None], [g, g, g]])), None);
        assert_eq!(crafted(on, &grid_of([[Some((351, 1)), g, g], [g, g, g], [g, g, g]])), None);
        assert_eq!(crafted(on, &grid_of([[g, g, g], [g, Some((280, 0)), g], [g, g, g]])), None);
        assert_eq!(crafted(on, &grid_of([[None; 3]; 3])), None, "an empty grid");
    }

    #[test]
    fn six_stained_glass_of_one_colour_make_sixteen_panes_of_it() {
        let on = Backports::none().with(Feature::StainedGlass, true);
        for c in 0..16 {
            let s = Some((STAINED_GLASS, c));
            for items in [grid_of([[s, s, s], [s, s, s], [None; 3]]), grid_of([[None; 3], [s, s, s], [s, s, s]])] {
                assert_eq!(crafted(on, &items), Some((STAINED_GLASS_PANE, 16, c)), "colour {c}");
                assert_eq!(crafted(Backports::none(), &items), None);
            }
        }
        // two colours do not mix; plain glass is vanilla's recipe (not this table's); five are too few
        let (a, b) = (Some((STAINED_GLASS, 1)), Some((STAINED_GLASS, 2)));
        assert_eq!(crafted(on, &grid_of([[a, a, a], [a, a, b], [None; 3]])), None);
        assert_eq!(crafted(on, &grid_of([[a, a, a], [a, a, None], [None; 3]])), None);
        let glass = Some((20, 0));
        assert_eq!(crafted(on, &grid_of([[glass; 3], [glass; 3], [None; 3]])), None, "6 glass -> 16 glass panes is the vanilla table's");
        // the recipe table: 16 + 16 gated by the stained glass switch, the observer, the wither rose's dye and the coarse dirt
        assert_eq!(RECIPES.len(), 36);
        assert!(RECIPES.iter().filter(|r| r.feature == Feature::StainedGlass).count() == 32 && RECIPES[32].feature == Feature::Stonecutter && RECIPES[33].feature == Feature::Observer && RECIPES[34].feature == Feature::WitherRose && RECIPES[35].feature == Feature::CoarseDirt);
        assert!(crafts(on, STAINED_GLASS) && crafts(on, STAINED_GLASS_PANE) && !crafts(Backports::none(), STAINED_GLASS) && !crafts(on, 205));
        // a 2 x 2 grid (the inventory) cannot hold either
        let two: [Option<ItemStack>; 4] = std::array::from_fn(|_| Some(ItemStack::new(20, 1, 0)));
        assert!(craft(on, &Grid { width: 2, height: 2, items: &two }).is_none());
    }

    #[test]
    fn the_stained_blocks_are_registered_with_the_colour_as_the_item_damage_and_a_name_per_colour() {
        let on = Backports::none().with(Feature::StainedGlass, true);
        for id in [STAINED_GLASS, STAINED_GLASS_PANE] {
            assert!(item_props(id).unwrap().has_custom_data, "stacks of different colours do not merge");
            assert!(in_creative(on, id) && !in_creative(Backports::none(), id));
            assert_eq!(feature_of(id), Some(Feature::StainedGlass));
        }
        assert_eq!(display_name_meta(STAINED_GLASS, 14), Some("Red Stained Glass"));
        assert_eq!(display_name_meta(STAINED_GLASS_PANE, 8), Some("Light Gray Stained Glass Pane"));
        assert_eq!(display_name_meta(STAINED_GLASS, 30), Some("Red Stained Glass"), "the low four bits");
        assert_eq!(display_name_meta(INVERTED_DETECTOR, 3), display_name(INVERTED_DETECTOR));
        assert_eq!(crate::item_display_names::display_name(STAINED_GLASS, 0), "White Stained Glass");
        assert_eq!(crate::item_display_names::display_name(STAINED_GLASS_PANE, 15), "Black Stained Glass Pane");
        for (i, (g, p)) in GLASS_NAMES.iter().zip(PANE_NAMES.iter()).enumerate() {
            assert_eq!(*g, format!("{} Stained Glass", COLOURS[i]));
            assert_eq!(*p, format!("{} Stained Glass Pane", COLOURS[i]));
        }
    }

    #[test]
    fn a_wither_rose_makes_one_black_dye_and_has_a_row_an_item_and_a_creative_entry() {
        let on = Backports::none().with(Feature::WitherRose, true);
        let rose = Some((WITHER_ROSE, 0));
        for items in [grid_of([[rose, None, None], [None; 3], [None; 3]]), grid_of([[None; 3], [None, None, rose], [None; 3]])] {
            assert_eq!(crafted(on, &items), Some((351, 1, 0)), "1 rose -> 1 ink sac (black dye)");
            assert_eq!(crafted(Backports::none(), &items), None, "off: no recipe");
            assert_eq!(crafted(Backports::none().with(Feature::StainedGlass, true), &items), None, "another switch");
        }
        let one: [Option<ItemStack>; 4] = [None, Some(ItemStack::new(WITHER_ROSE, 1, 0)), None, None];
        assert_eq!(craft(on, &Grid { width: 2, height: 2, items: &one }).map(|r| (r.id, r.size, r.metadata)), Some((351, 1, 0)), "the inventory grid too");
        // two roses are not the recipe (shapeless of exactly one)
        assert_eq!(crafted(on, &grid_of([[rose, rose, None], [None; 3], [None; 3]])), None);
        // the vanilla rose still makes its red dye
        assert_eq!(crafted(on, &grid_of([[Some((38, 0)), None, None], [None; 3], [None; 3]])), None, "(vanilla recipes are the vanilla table's)");
        let r = by_id(WITHER_ROSE).unwrap();
        assert_eq!((r.class, r.render_type, r.opacity, r.light, r.solid_render, r.is_cube, r.mining_time, r.ticks_randomly), ("PlantBlock", 1, 0, 0, false, false, 0.0, false));
        assert_eq!(r.shape[4], 0.6f32 as f64);
        assert!(item_props(WITHER_ROSE).is_some() && is_block(WITHER_ROSE));
        assert!(in_creative(on, WITHER_ROSE) && !in_creative(Backports::none(), WITHER_ROSE));
        assert_eq!(feature_of(WITHER_ROSE), Some(Feature::WitherRose));
        assert_eq!(display_name(WITHER_ROSE), Some("Wither Rose"));
        assert_eq!(crate::item_display_names::display_name(WITHER_ROSE, 0), "Wither Rose");
        assert_eq!(stamp_keys(1 << 4), ["wither_rose"]);
        assert!(rose_poisons(1, false) && rose_poisons(3, false) && !rose_poisons(0, false) && !rose_poisons(2, true));
        assert_eq!(ROSE_EFFECT, (1, 40));
    }

    #[test]
    fn panes_join_stained_glass_and_the_stained_pane_joins_the_other_panes() {
        for pane in [101, 102, STAINED_GLASS_PANE] {
            assert!(pane_joins(pane, STAINED_GLASS), "{pane} joins stained glass");
            assert!(!pane_joins(pane, 20) && !pane_joins(pane, 1) && !pane_joins(pane, 0), "the rest of the rule is the caller's");
        }
        for other in [101, 102, STAINED_GLASS_PANE] {
            assert!(pane_joins(STAINED_GLASS_PANE, other) && pane_joins(other, STAINED_GLASS_PANE), "{other}");
        }
        assert!(!pane_joins(102, 101) && !pane_joins(101, 102), "1.6.4: a glass pane and iron bars do not join");
        assert!(!pane_joins(1, STAINED_GLASS_PANE), "only panes join");
    }

    #[test]
    fn six_cobblestone_two_redstone_and_a_quartz_make_an_observer_and_the_switch_gates_the_recipe_and_the_entry() {
        let on = Backports::none().with(Feature::Observer, true);
        let (c, r, q) = (Some((4, 0)), Some((331, 0)), Some((406, 0)));
        let grid = grid_of([[c, c, c], [r, r, q], [c, c, c]]);
        assert_eq!(crafted(on, &grid), Some((OBSERVER, 1, 0)));
        assert_eq!(crafted(on, &grid_of([[c, c, c], [q, r, r], [c, c, c]])), Some((OBSERVER, 1, 0)), "mirrored");
        assert_eq!(crafted(Backports::none(), &grid), None, "off: no recipe");
        assert_eq!(crafted(Backports::none().with(Feature::StainedGlass, true), &grid), None, "another switch");
        // the quartz in another place, a missing redstone, the quartz row not in the middle, a stone for a cobblestone
        assert_eq!(crafted(on, &grid_of([[c, c, c], [r, q, r], [c, c, c]])), None, "the quartz is at an end of the row");
        assert_eq!(crafted(on, &grid_of([[c, c, c], [r, None, q], [c, c, c]])), None);
        assert_eq!(crafted(on, &grid_of([[c, c, c], [r, r, q], [c, c, Some((1, 0))]])), None);
        assert_eq!(crafted(on, &grid_of([[None; 3], [r, r, q], [c, c, c]])), None);
        assert!(crafts(on, OBSERVER) && !crafts(Backports::none(), OBSERVER));
        assert!(in_creative(on, OBSERVER) && !in_creative(Backports::none(), OBSERVER));
        assert_eq!(feature_of(OBSERVER), Some(Feature::Observer));
        assert_eq!(display_name(OBSERVER), Some("Observer"));
        assert_eq!(crate::item_display_names::display_name(OBSERVER, 0), "Observer");
        assert_eq!(stamp_keys(1 << 3), ["observer"]);
        let p = by_id(OBSERVER).unwrap();
        assert_eq!((p.class, p.is_signal_source, p.solid_render, p.is_cube, p.mining_time, p.piston_move_behavior, p.has_block_entity), ("ObserverBlock", true, true, true, 3.0, 0, false));
        assert!(item_props(OBSERVER).is_some());
    }

    #[test]
    fn an_iron_ingot_over_three_stone_make_a_stonecutter_and_the_switch_gates_the_recipe_and_the_entry() {
        let on = Backports::none().with(Feature::Stonecutter, true);
        let (i, s) = (Some((265, 0)), Some((1, 0)));
        for grid in [grid_of([[None, i, None], [s, s, s], [None; 3]]), grid_of([[None; 3], [None, i, None], [s, s, s]])] {
            assert_eq!(crafted(on, &grid), Some((STONECUTTER, 1, 0)));
            assert_eq!(crafted(Backports::none(), &grid), None, "off: no recipe");
            assert_eq!(crafted(Backports::none().with(Feature::Observer, true), &grid), None, "another switch");
        }
        // the ingot over a corner stone, cobblestone for stone, two stone: not the recipe
        assert_eq!(crafted(on, &grid_of([[i, None, None], [s, s, s], [None; 3]])), None);
        assert_eq!(crafted(on, &grid_of([[None, i, None], [s, Some((4, 0)), s], [None; 3]])), None);
        assert_eq!(crafted(on, &grid_of([[None, i, None], [s, s, None], [None; 3]])), None);
        assert!(crafts(on, STONECUTTER) && !crafts(Backports::none(), STONECUTTER));
        assert!(in_creative(on, STONECUTTER) && !in_creative(Backports::none(), STONECUTTER));
        assert_eq!(feature_of(STONECUTTER), Some(Feature::Stonecutter));
        assert_eq!(display_name(STONECUTTER), Some("Stonecutter"));
        assert_eq!(crate::item_display_names::display_name(STONECUTTER, 0), "Stonecutter");
        assert_eq!(stamp_keys(1), ["stonecutter"]);
        let p = by_id(STONECUTTER).unwrap();
        assert_eq!((p.class, p.is_signal_source, p.solid_render, p.is_cube, p.mining_time, p.has_block_entity, p.shape), ("StonecutterBlock", false, true, true, 3.5, false, [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]));
        assert!(item_props(STONECUTTER).is_some());
    }

    #[test]
    fn the_loader_erases_the_stonecutter_id_like_1_6_4_until_the_game_says_backports_are_in_use() {
        // (nothing in this test binary calls `set_keep_on_load`: the default is 1.6.4's loader, which the oracle probes of `oracle_chunk` rely on)
        assert!(!survives_load(STONECUTTER), "id 200 is an unregistered id to the loader by default");
        for id in [0, 1, 199, 201, OBSERVER, 205, 231] {
            assert!(survives_load(id), "{id}: the other ids are the loader's own business");
        }
    }
}
