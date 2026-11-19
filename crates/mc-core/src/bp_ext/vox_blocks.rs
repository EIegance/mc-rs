//! The VOX workstation and village blocks (VOX WP-B, `docs/extensions/villagers/PLAN.md` sections 1.1 and 7; the Balanced Villager Overhaul): the ids 206..=218
//! of `mc_backports::ids` (the lectern 213 has no block). Like the other backport blocks they sit in the second block table
//! ([`super::blocks`] asks [`by_id`] / [`item_props`] for an id it does not hold itself), their switch is `bp_vox_blocks` ([`mc_backports::Feature::VoxBlocks`]:
//! the recipes and the creative entries; a placed block keeps working with it off) and the user's textures are the manifest's `vox_*` sprites.
//!
//! | id | block | looks / does |
//! |---|---|---|
//! | 206 | composter | a wooden cube (sides, top); no player function yet |
//! | 207 | barrel | a chest-like container (27 slots, one block, opens under any block); metadata = facing 0..=5 (the piston's numbering; the opening faces the player) + bit 8 while open |
//! | 208 | kiln | the armorer's workstation: the cauldron model with the user's flat top, full of lava, light 13 |
//! | 209 | butcher block | the butcher's workstation; no player function |
//! | 210 | cartography table | a cube with a front and a back; the cartographer's workstation (its function comes later) |
//! | 211 | fletching table | the fletcher's workstation |
//! | 212 | loom | the shepherd's workstation |
//! | 214 | grindstone | the weaponsmith's workstation |
//! | 215 | smithing table | the toolsmith's workstation |
//! | 216 | bell | a small standing bell (a flared lip and a body, 8x9x8 pixels; not a cube); hitting or right-clicking it rings it (`bp.bell.ring`, [`BELL_RING_SOUND`]); the village's bell |
//! | 217 | guard post | the guard's workstation (spruce log look) |
//! | 218 | ledger | the Consul's block (the town hall; its screen is WP-D) |
//!
//! The blocks that have a front (butcher block, cartography table, fletching table, loom, grindstone, smithing table, ledger) face the player like the stonecutter:
//! metadata 0..=3 = the way the front looks (0 south, 1 west, 2 north, 3 east, [`facing_for_yaw`]). Hardness: wood 2.0-2.5 (a composter 0.6), the grindstone and the
//! kiln as stone / iron. An axe digs the wooden ones at its tier speed and a pickaxe the grindstone and kiln ([`tool_rules_block`]).

use super::blocks::{row, Pattern, Recipe, SOUND_STONE, SOUND_WOOD};
use crate::block::BlockProps;
use crate::block_table::Material;
use crate::item_table::ItemProps;
use mc_backports::{ids, Feature};

pub const COMPOSTER: i32 = ids::COMPOSTER as i32;
pub const BARREL: i32 = ids::BARREL as i32;
pub const KILN: i32 = ids::KILN as i32;
pub const BUTCHER_BLOCK: i32 = ids::BUTCHER_BLOCK as i32;
pub const CARTOGRAPHY_TABLE: i32 = ids::CARTOGRAPHY_TABLE as i32;
pub const FLETCHING_TABLE: i32 = ids::FLETCHING_TABLE as i32;
pub const LOOM: i32 = ids::LOOM as i32;
pub const GRINDSTONE: i32 = ids::GRINDSTONE as i32;
pub const SMITHING_TABLE: i32 = ids::SMITHING_TABLE as i32;
pub const GUARD_POST: i32 = ids::GUARD_POST as i32;
pub const LEDGER: i32 = ids::LEDGER as i32;
pub const BELL: i32 = ids::BELL as i32;

/// The barrel's metadata bit that says a player has it open.
pub const BARREL_OPEN: i32 = 8;
/// The light the kiln gives off (it is full of lava).
pub const KILN_LIGHT: i32 = 13;
/// The sounds the barrel makes when it opens and closes (the user's chest sounds; the fallback is the chest's, `mc_backports::assets::sound_fallback`).
pub const BARREL_OPEN_SOUND: &str = "bp.barrel.open";
pub const BARREL_CLOSE_SOUND: &str = "bp.barrel.close";
/// The sound of a ringing bell (the 1.21.7 bell's, `sound/bp/bell/ring.ogg`; the fallback is the note block's pling, `mc_backports::assets::sound_fallback`).
pub const BELL_RING_SOUND: &str = "bp.bell.ring";
/// The bounds of the bell: its flared lip (8x2x8 pixels) and the body on it (6x7x6), as one box (the collision and the selection box), 4/16 in from each side.
pub const BELL_SHAPE: [f64; 6] = [0.25, 0.0, 0.25, 0.75, 0.5625, 0.75];
/// The vanilla block a client that has no bell is sent in its place (a block of gold; the fallbacks table's row, `docs/decisions/pending/vox-a3-1-bell.md`).
pub const BELL_STAND_IN: i32 = 41;

/// The bell's forms (metadata): 0 = the bell of an older world, not yet migrated (see [`BELL_FREE`]); standing on the floor is inert (no ring, no gathering, no village heart),
/// 1 = hanging under a block or under a fence. (Playtest 0.7.16 item 14: the wall form, metadata 2..=5, hanging on a fence's side from a wooden beam, is gone; see
/// [`BELL_LEGACY_WALL`].)
pub const BELL_GROUND: i32 = 0;
pub const BELL_CEILING: i32 = 1;
/// A bell placed standing on the floor since the hanging bells (playtest 1115, COMPAT 37): inert, and no longer migrated. Metadata 0 is what the bells of older worlds
/// hold: the first time such a bell is looked at (`World::bell_functions`) it is migrated once (hung under a block or fence above, a bell beside a fence given a gallows
/// over it, a village well's bell given its gallows) or, standing free, marked with this value.
pub const BELL_FREE: i32 = 6;
/// The wall form of the bells of worlds saved before the wall form was dropped (0.7.16 playtest): metadata 2..=5 (the number was the side the bell stuck out to, the fence
/// on the opposite side). It is no longer made. The first time such a bell is looked at (or a neighbour changes) it is converted to the nearest valid form
/// (`World::bell_migrate_legacy`); until then it is drawn and boxed as the hanging form.
pub const BELL_LEGACY_WALL: std::ops::RangeInclusive<i32> = 2..=5;

/// Whether a block id can carry a hanging bell as a fence does (the fence and the nether brick fence).
pub fn is_bell_fence(id: i32) -> bool {
    id == 85 || id == 113
}

/// The side of the bell the fence stands on, as (dx, dz), for the metadata of a legacy wall bell ([`BELL_LEGACY_WALL`]); `None` for the other forms.
pub fn bell_legacy_wall_side(meta: i32) -> Option<(i32, i32)> {
    match meta {
        2 => Some((0, 1)),
        3 => Some((0, -1)),
        4 => Some((1, 0)),
        5 => Some((-1, 0)),
        _ => None,
    }
}

/// Whether a bell of metadata `meta` is drawn and boxed hanging: the hanging form and (until it is converted) a legacy wall bell.
pub fn bell_hangs(meta: i32) -> bool {
    meta == BELL_CEILING || BELL_LEGACY_WALL.contains(&meta)
}

/// The bounds of a bell of metadata `meta` (the collision and the selection box): the standing bell's [`BELL_SHAPE`]; hanging, the bell lifted 5 pixels with
/// its hanger up to the block above (so the box matches the model: `client::BlockRenderer::tesselate_bell`).
pub fn bell_shape(meta: i32) -> [f64; 6] {
    const P: f64 = 1.0 / 16.0;
    if bell_hangs(meta) {
        [0.25, 5.0 * P, 0.25, 0.75, 1.0, 0.75]
    } else {
        BELL_SHAPE
    }
}

/// Whether `id` is one of the VOX blocks.
#[inline]
pub fn is_vox(id: i32) -> bool {
    by_id(id).is_some()
}

/// The way a placed block with a front faces (metadata 0..=3, see the module doc): the stonecutter's rule, the front towards the player.
pub fn facing_for_yaw(yaw: f32) -> i32 {
    super::stonecutter::facing_for_yaw(yaw)
}

/// Whether the block has a front (its placement stores a facing 0..=3 in the metadata).
pub const fn has_front(id: i32) -> bool {
    matches!(id, BUTCHER_BLOCK | CARTOGRAPHY_TABLE | FLETCHING_TABLE | LOOM | GRINDSTONE | SMITHING_TABLE | LEDGER)
}

/// The facing (0 down .. 5 east, the side of the opening) of a barrel with metadata `meta`.
#[inline]
pub const fn barrel_facing(meta: i32) -> i32 {
    meta & 7
}

/// Whether a barrel with metadata `meta` is open.
#[inline]
pub const fn barrel_open(meta: i32) -> bool {
    meta & BARREL_OPEN != 0
}

/// The metadata of a barrel with `facing` that is `open` or not.
#[inline]
pub const fn barrel_meta(facing: i32, open: bool) -> i32 {
    (facing & 7) | if open { BARREL_OPEN } else { 0 }
}

/// The 1.6.4 block whose tool rules a VOX block follows (`bp_ext::tools::tool_rules_block`): the wooden ones are planks (an axe at its tier speed, no tool
/// needed to harvest), the grindstone is stone, the kiln a cauldron (iron: a pickaxe). `None` for any other id.
pub const fn tool_rules_block(id: i32) -> Option<i32> {
    match id {
        // (the bell: no tool needed to harvest it - a village's bell must not be lost to a bare hand - an axe at its tier speed like the others)
        COMPOSTER | BARREL | BUTCHER_BLOCK | CARTOGRAPHY_TABLE | FLETCHING_TABLE | LOOM | SMITHING_TABLE | GUARD_POST | LEDGER | BELL => Some(5),
        GRINDSTONE => Some(1),
        KILN => Some(118),
        _ => None,
    }
}

const WOOD: Material = Material::Wood;

/// The rows, in id order. All are full cubes for the collision and the selection box; the kiln is the cauldron's row (render type 24, not a solid render, so its
/// neighbours' faces stay) with light 13; the barrel has a block entity (a chest's, [`crate::block_entity::BlockEntity::Chest`]).
pub(crate) const ROWS: [BlockProps; 12] = [
    row(COMPOSTER, "vox.composter", "vox_composter_side", "ComposterBlock", WOOD, true, 0.6, 0.6, 0, SOUND_WOOD),
    BlockProps { has_block_entity: true, is_analog_signal_source: true, ..row(BARREL, "vox.barrel", "vox_barrel_side", "BarrelBlock", WOOD, true, 2.5, 2.5, 0, SOUND_WOOD) },
    BlockProps { render_type: 24, ..row(KILN, "vox.kiln", "vox_kiln_top", "KilnBlock", Material::Iron, false, 2.0, 10.0, KILN_LIGHT, SOUND_STONE) },
    row(BUTCHER_BLOCK, "vox.butcherBlock", "vox_butcher_side", "ButcherBlock", WOOD, true, 2.0, 5.0, 0, SOUND_WOOD),
    row(CARTOGRAPHY_TABLE, "vox.cartographyTable", "vox_carto_side", "CartographyTableBlock", WOOD, true, 2.5, 2.5, 0, SOUND_WOOD),
    row(FLETCHING_TABLE, "vox.fletchingTable", "vox_fletching_side", "FletchingTableBlock", WOOD, true, 2.5, 2.5, 0, SOUND_WOOD),
    row(LOOM, "vox.loom", "vox_loom_side", "LoomBlock", WOOD, true, 2.5, 2.5, 0, SOUND_WOOD),
    row(GRINDSTONE, "vox.grindstone", "vox_grindstone_side", "GrindstoneBlock", Material::Stone, true, 2.0, 6.0, 0, SOUND_STONE),
    row(SMITHING_TABLE, "vox.smithingTable", "vox_smithing_side", "SmithingTableBlock", WOOD, true, 2.5, 2.5, 0, SOUND_WOOD),
    // the bell: a block of 5.0 that is not a cube (the material is wood only so that no tool is needed to harvest it: a village's bell must not be lost to a bare hand) (the shape above; it draws as two boxes, `client::vox_blocks`)
    BlockProps { shape: BELL_SHAPE, ..row(BELL, "vox.bell", "vox_bell_side", "BellBlock", WOOD, false, 5.0, 5.0, 0, SOUND_STONE) },
    row(GUARD_POST, "vox.guardPost", "log_spruce", "GuardPostBlock", WOOD, true, 2.0, 3.0, 0, SOUND_WOOD),
    row(LEDGER, "vox.ledger", "bookshelf", "LedgerBlock", WOOD, true, 3.0, 6.0, 0, SOUND_WOOD),
];

/// The properties of a VOX block id (`None` for any other).
#[inline]
pub fn by_id(id: i32) -> Option<&'static BlockProps> {
    if !(COMPOSTER..=LEDGER).contains(&id) {
        return None;
    }
    ROWS.iter().find(|b| b.id == id)
}

const fn item(id: i32) -> ItemProps {
    ItemProps { id, max_stack_size: 64, max_damage: 0, has_custom_data: false }
}

static ITEMS: [ItemProps; 12] = [
    item(COMPOSTER),
    item(BARREL),
    item(KILN),
    item(BUTCHER_BLOCK),
    item(CARTOGRAPHY_TABLE),
    item(FLETCHING_TABLE),
    item(LOOM),
    item(GRINDSTONE),
    item(SMITHING_TABLE),
    item(BELL),
    item(GUARD_POST),
    item(LEDGER),
];

/// The block item of a VOX block id.
pub fn item_props(id: i32) -> Option<&'static ItemProps> {
    ITEMS.iter().find(|i| i.id == id)
}

// ---------------------------------------------------------------------------------------------------------------- recipes

const PLANKS: Option<(i32, i32)> = Some((5, 32767));
const LOG: Option<(i32, i32)> = Some((17, 32767));
const STICK: Option<(i32, i32)> = Some((280, 0));
const IRON: Option<(i32, i32)> = Some((265, 0));
const FLINT: Option<(i32, i32)> = Some((318, 0));
const STRING: Option<(i32, i32)> = Some((287, 0));
const PAPER: Option<(i32, i32)> = Some((339, 0));
const BOOK: Option<(i32, i32)> = Some((340, 0));
const EMERALD: Option<(i32, i32)> = Some((388, 0));
const WOOD_SLAB: Option<(i32, i32)> = Some((126, 32767));
const BRICKS: Option<(i32, i32)> = Some((45, 0));
const CAULDRON: Option<(i32, i32)> = Some((380, 0));
const FURNACE: Option<(i32, i32)> = Some((61, 0));
const STONE_SLAB: Option<(i32, i32)> = Some((44, 0));
const IRON_SWORD: Option<(i32, i32)> = Some((267, 32767));
const GOLD: Option<(i32, i32)> = Some((266, 0));

static COMPOSTER_GRID: [Option<(i32, i32)>; 9] = [WOOD_SLAB, None, WOOD_SLAB, WOOD_SLAB, None, WOOD_SLAB, WOOD_SLAB, WOOD_SLAB, WOOD_SLAB];
static BARREL_GRID: [Option<(i32, i32)>; 9] = [PLANKS, WOOD_SLAB, PLANKS, PLANKS, None, PLANKS, PLANKS, WOOD_SLAB, PLANKS];
static KILN_GRID: [Option<(i32, i32)>; 9] = [BRICKS, BRICKS, BRICKS, BRICKS, CAULDRON, BRICKS, BRICKS, FURNACE, BRICKS];
static BUTCHER_GRID: [Option<(i32, i32)>; 9] = [LOG, LOG, LOG, PLANKS, IRON, PLANKS, PLANKS, PLANKS, PLANKS];
static GRINDSTONE_GRID: [Option<(i32, i32)>; 6] = [STICK, STONE_SLAB, STICK, PLANKS, None, PLANKS];
static SMITHING_GRID: [Option<(i32, i32)>; 6] = [IRON, IRON, PLANKS, PLANKS, PLANKS, PLANKS];
static FLETCHING_GRID: [Option<(i32, i32)>; 6] = [FLINT, FLINT, PLANKS, PLANKS, PLANKS, PLANKS];
static LOOM_GRID: [Option<(i32, i32)>; 4] = [STRING, STRING, PLANKS, PLANKS];
static CARTOGRAPHY_GRID: [Option<(i32, i32)>; 6] = [PAPER, PAPER, PLANKS, PLANKS, PLANKS, PLANKS];
static LEDGER_GRID: [Option<(i32, i32)>; 6] = [PLANKS, PLANKS, PLANKS, BOOK, EMERALD, BOOK];
static BELL_GRID: [Option<(i32, i32)>; 9] = [None, STICK, None, GOLD, GOLD, GOLD, GOLD, None, GOLD];
static GUARD_POST_GRID: [Option<(i32, i32)>; 3] = [LOG, IRON_SWORD, LOG];

const fn recipe(width: usize, height: usize, items: &'static [Option<(i32, i32)>], result: i32) -> Recipe {
    Recipe { feature: Feature::VoxBlocks, pattern: Pattern::Shaped { width, height, items }, result: (result, 1, 0) }
}

/// The crafting recipes of the VOX blocks (given while `bp_vox_blocks` is on; tried after the other backports'): modern's where there is one - composter (7 wooden
/// slabs), barrel (6 planks and 2 slabs), grindstone (2 sticks, a stone slab, 2 planks), smithing table (2 iron ingots over 4 planks), fletching table (2 flint over
/// 4 planks), loom (2 string over 2 planks), cartography table (2 paper over 4 planks) - and ours for the rest: kiln (7 brick blocks round a cauldron and a furnace),
/// butcher block (3 logs, 5 planks and an iron ingot), ledger (3 planks, 2 books and an emerald), guard post (an iron sword between 2 logs), bell (5 gold ingots and
/// a stick: the hanger over the body of three ingots and the lip of two; modern Minecraft has no recipe for it, the bell is found in villages there).
pub static RECIPES: [Recipe; 12] = [
    recipe(3, 3, &COMPOSTER_GRID, COMPOSTER),
    recipe(3, 3, &BARREL_GRID, BARREL),
    recipe(3, 3, &KILN_GRID, KILN),
    recipe(3, 3, &BUTCHER_GRID, BUTCHER_BLOCK),
    recipe(3, 2, &GRINDSTONE_GRID, GRINDSTONE),
    recipe(2, 3, &SMITHING_GRID, SMITHING_TABLE),
    recipe(2, 3, &FLETCHING_GRID, FLETCHING_TABLE),
    recipe(2, 2, &LOOM_GRID, LOOM),
    recipe(2, 3, &CARTOGRAPHY_GRID, CARTOGRAPHY_TABLE),
    recipe(3, 2, &LEDGER_GRID, LEDGER),
    recipe(1, 3, &GUARD_POST_GRID, GUARD_POST),
    recipe(3, 3, &BELL_GRID, BELL),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bp_ext::blocks as bp;
    use crate::crafting::Grid;
    use crate::item::ItemStack;
    use mc_backports::Backports;

    /// A 3x3 grid (row by row) from rows of `(id, damage)` cells; a missing cell is empty.
    fn items_of(rows: &[&[Option<(i32, i32)>]]) -> Vec<Option<ItemStack>> {
        let mut v: Vec<Option<ItemStack>> = vec![None; 9];
        for (y, row) in rows.iter().enumerate() {
            for (x, cell) in row.iter().enumerate() {
                v[x + y * 3] = cell.map(|(id, meta)| ItemStack::new(id, 1, if meta == 32767 { 0 } else { meta }));
            }
        }
        v
    }

    fn crafted(b: Backports, rows: &[&[Option<(i32, i32)>]]) -> Option<i32> {
        let items = items_of(rows);
        bp::craft(b, &Grid { width: 3, height: 3, items: &items }).map(|r| r.id)
    }

    #[test]
    fn every_vox_block_has_a_row_an_item_a_name_and_the_switch() {
        for id in [COMPOSTER, BARREL, KILN, BUTCHER_BLOCK, CARTOGRAPHY_TABLE, FLETCHING_TABLE, LOOM, GRINDSTONE, SMITHING_TABLE, BELL, GUARD_POST, LEDGER] {
            let p = bp::by_id(id).unwrap_or_else(|| panic!("{id} has no row"));
            assert_eq!(p.id, id);
            assert!(bp::item_props(id).is_some() && bp::is_block(id) && bp::in_range(id));
            assert_eq!(bp::feature_of(id), Some(Feature::VoxBlocks));
            assert!(bp::display_name(id).is_some_and(|n| !n.is_empty()));
            assert!(bp::in_creative(Backports::all(), id) && !bp::in_creative(Backports::none(), id), "{id}");
            assert!(bp::crafts(Backports::all(), id) && !bp::crafts(Backports::none(), id), "{id}");
            assert!(crate::block::by_id(id).is_some(), "the block table answers for it");
            assert!(crate::item::by_id(id).is_some(), "so does the item table");
        }
        // the lectern (213) has no block; the bell (216) has one that is not a cube
        assert!(bp::by_id(213).is_none() && !is_vox(213) && is_vox(216));
        let bell = bp::by_id(BELL).unwrap();
        assert!(!bell.is_cube && !bell.solid_render && bell.shape == BELL_SHAPE && bell.class == "BellBlock");
        assert_eq!(bp::display_name(BELL), Some("Bell"));
        assert!(by_id(205).is_none() && by_id(219).is_none());
    }

    #[test]
    fn the_kiln_is_a_lava_cauldron_with_light_13_and_the_barrel_has_a_block_entity() {
        let k = bp::by_id(KILN).unwrap();
        assert_eq!((k.render_type, k.light, k.solid_render, k.class, k.material), (24, 13, false, "KilnBlock", Material::Iron));
        let b = bp::by_id(BARREL).unwrap();
        assert!(b.has_block_entity && b.solid_render && b.class == "BarrelBlock");
        assert!(!bp::by_id(BUTCHER_BLOCK).unwrap().has_block_entity);
        // every cube but the kiln is an opaque full cube
        for id in [COMPOSTER, BARREL, BUTCHER_BLOCK, CARTOGRAPHY_TABLE, FLETCHING_TABLE, LOOM, GRINDSTONE, SMITHING_TABLE, GUARD_POST, LEDGER] {
            let p = bp::by_id(id).unwrap();
            assert!(p.solid_render && p.is_cube && p.shape == [0.0, 0.0, 0.0, 1.0, 1.0, 1.0] && p.opacity == 255, "{id}");
        }
    }

    #[test]
    fn the_barrel_metadata_is_the_facing_and_the_open_bit() {
        assert_eq!(barrel_meta(3, false), 3);
        assert_eq!(barrel_meta(3, true), 11);
        assert_eq!((barrel_facing(11), barrel_open(11), barrel_open(3)), (3, true, false));
        for f in 0..6 {
            assert_eq!(barrel_facing(barrel_meta(f, true)), f);
        }
    }

    #[test]
    fn the_recipes_give_each_block_with_the_switch_on_and_nothing_with_it_off() {
        let on = Backports::all();
        let (p, s, i) = (Some((5, 0)), Some((126, 0)), Some((265, 0)));
        let barrel: [&[Option<(i32, i32)>]; 3] = [&[p, s, p], &[p, None, p], &[p, s, p]];
        assert_eq!(crafted(on, &barrel), Some(BARREL));
        assert_eq!(crafted(Backports::none(), &barrel), None);
        assert_eq!(crafted(Backports::none().with(Feature::Stonecutter, true), &barrel), None, "only its own switch");
        // the composter: 7 slabs in a U
        assert_eq!(crafted(on, &[&[s, None, s], &[s, None, s], &[s, s, s]]), Some(COMPOSTER));
        // the 2-wide recipes, moved about the grid
        assert_eq!(crafted(on, &[&[None, i, i], &[None, p, p], &[None, p, p]]), Some(SMITHING_TABLE));
        assert_eq!(crafted(on, &[&[i, i], &[p, p], &[p, p]]), Some(SMITHING_TABLE));
        assert_eq!(crafted(on, &[&[Some((318, 0)), Some((318, 0))], &[p, p], &[p, p]]), Some(FLETCHING_TABLE));
        assert_eq!(crafted(on, &[&[Some((287, 0)), Some((287, 0))], &[p, p]]), Some(LOOM));
        assert_eq!(crafted(on, &[&[None, None, None], &[Some((287, 0)), Some((287, 0))], &[p, p]]), Some(LOOM));
        assert_eq!(crafted(on, &[&[Some((339, 0)), Some((339, 0))], &[p, p], &[p, p]]), Some(CARTOGRAPHY_TABLE));
        assert_eq!(crafted(on, &[&[Some((280, 0)), Some((44, 0)), Some((280, 0))], &[p, None, p]]), Some(GRINDSTONE));
        assert_eq!(crafted(on, &[&[Some((17, 0))], &[Some((267, 0))], &[Some((17, 0))]]), Some(GUARD_POST));
        assert_eq!(crafted(on, &[&[p, p, p], &[Some((340, 0)), Some((388, 0)), Some((340, 0))]]), Some(LEDGER));
        let bricks = Some((45, 0));
        assert_eq!(crafted(on, &[&[bricks, bricks, bricks], &[bricks, Some((380, 0)), bricks], &[bricks, Some((61, 0)), bricks]]), Some(KILN));
        let log = Some((17, 0));
        assert_eq!(crafted(on, &[&[log, log, log], &[p, i, p], &[p, p, p]]), Some(BUTCHER_BLOCK));
        // the bell: a stick over 3 gold ingots over 2 (the lip)
        let g = Some((266, 0));
        assert_eq!(crafted(on, &[&[None, Some((280, 0)), None], &[g, g, g], &[g, None, g]]), Some(BELL));
        assert_eq!(crafted(Backports::none(), &[&[None, Some((280, 0)), None], &[g, g, g], &[g, None, g]]), None);
        // an empty grid and a stray item make nothing
        assert_eq!(crafted(on, &[]), None);
        assert_eq!(crafted(on, &[&[p, p, p], &[p, Some((1, 0)), p], &[p, p, p]]), None);
    }

    #[test]
    fn axes_dig_the_wooden_blocks_at_their_tier_speed_and_pickaxes_the_grindstone_and_kiln() {
        use crate::tool_table::tool_for;
        for id in [COMPOSTER, BARREL, BUTCHER_BLOCK, CARTOGRAPHY_TABLE, FLETCHING_TABLE, LOOM, SMITHING_TABLE, GUARD_POST, LEDGER, crate::custom_art::EASEL, crate::custom_art::DISC_LATHE] {
            let r = crate::bp_ext::tools::tool_rules_block(id);
            assert_eq!(tool_for(271, r).0, 2.0, "a wooden axe on {id}");
            assert_eq!(tool_for(258, r).0, 6.0, "an iron axe on {id}");
            assert_eq!(tool_for(257, r).0, 1.0, "a pickaxe is no faster than a hand on wood {id}");
        }
        for id in [GRINDSTONE, KILN] {
            let r = crate::bp_ext::tools::tool_rules_block(id);
            assert_eq!(tool_for(257, r), tool_for(257, if id == GRINDSTONE { 1 } else { 118 }), "{id}");
            assert!(tool_for(257, r).1, "an iron pickaxe harvests {id}");
        }
    }
}
