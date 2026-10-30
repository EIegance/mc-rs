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
use std::sync::atomic::{AtomicU32, Ordering};

/// The first and last block id of the reserved range (`mc_backports::ids::BLOCK_RANGE`).
pub const FIRST: i32 = 200;
pub const LAST: i32 = 231;
/// The daylight detector of 1.6.4 and the inverted one (`ids::INVERTED_DAYLIGHT_DETECTOR`).
pub const DAYLIGHT_DETECTOR: i32 = 151;
pub const INVERTED_DETECTOR: i32 = ids::INVERTED_DAYLIGHT_DETECTOR as i32;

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

/// The rows, in id order. The inverted daylight detector (205) is the daylight detector's row with another id: wood, hardness 0.2, 6 tall (0.375), a
/// signal source with a block entity (`DaylightDetectorBlock` is its class too, so the world's dispatch by class treats them alike).
pub(crate) const ROWS: [BlockProps; 1] = [BlockProps {
    shape: [0.0, 0.0, 0.0, 1.0, 0.375, 1.0],
    has_block_entity: true,
    is_signal_source: true,
    ..row(INVERTED_DETECTOR, "bp.invertedDaylightDetector", "daylight_detector", "DaylightDetectorBlock", Material::Wood, false, 0.2, 1.0, 0, SOUND_WOOD)
}];

/// The block properties of the backports.
pub static BLOCKS: [BlockProps; 1] = ROWS;

/// The properties of a backport block id (`None` for any other id, including a reserved id nothing uses yet).
#[inline]
pub fn by_id(id: i32) -> Option<&'static BlockProps> {
    if !in_range(id) {
        return None;
    }
    BLOCKS.iter().find(|b| b.id == id)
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

static ITEMS: [ItemProps; 1] = [item(INVERTED_DETECTOR)];

/// `Item.BY_ID[id]` of a backport block item.
pub fn item_props(id: i32) -> Option<&'static ItemProps> {
    if !in_range(id) {
        return None;
    }
    ITEMS.iter().find(|i| i.id == id)
}

/// Whether `id` is a block the backports add (its item can be placed).
pub fn is_block(id: i32) -> bool {
    by_id(id).is_some()
}

/// The switch of a backport block (`None` for any other id).
pub fn feature_of(id: i32) -> Option<Feature> {
    u16::try_from(id).ok().and_then(ids::block_by_id).map(|d| d.feature)
}

/// Whether the creative inventory offers the block: its switch is on. A block already in a world needs no entry to keep working.
pub fn in_creative(b: Backports, id: i32) -> bool {
    feature_of(id).is_some_and(|f| b.is(f))
}

/// The English name of a backport block's item (`/give`'s feedback, the anvil's rename check).
pub fn display_name(id: i32) -> Option<&'static str> {
    u16::try_from(id).ok().and_then(ids::block_by_id).map(|d| d.name)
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

/// The crafting recipes of the backport blocks, tried after every vanilla one. (The inverted detector has none: it is made by a right-click.)
pub static RECIPES: [Recipe; 0] = [];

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
    craft_among(&RECIPES, b, g)
}

/// Whether a switch gives a crafting recipe for the block item `id`.
pub fn crafts(b: Backports, id: i32) -> bool {
    RECIPES.iter().any(|r| r.result.0 == id && b.is(r.feature))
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

/// The process-wide set the furnace reads (it has no world at hand): the server sets it with the other process flags.
static ACTIVE: AtomicU32 = AtomicU32::new(0);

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
        assert!(by_id(200).is_none() && by_id(206).is_none() && by_id(151).is_none() && by_id(-1).is_none());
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
        assert!(in_creative(on, 205) && !in_creative(Backports::none(), 205));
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
}
