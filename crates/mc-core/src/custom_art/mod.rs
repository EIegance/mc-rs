//! CUSTOM-ART slice A1 (`docs/extensions/custom-art/PLAN.md`; **not vanilla**; setting `ca_enabled`, default on): the content the later slices stand on - the
//! ids, the two blocks (the Easel and the Disc Lathe: plain cubes with placeholder looks until the user's textures exist), the three items (Custom
//! Painting, Blank Disc, Custom Disc), their recipes, the NBT an art item carries ([`tag`]), the jukebox's comparator signal for a custom disc and the strip
//! routine for a world that goes back to vanilla ([`strip`]).
//!
//! **Switch off** (like the backports): a block or item a world already has stays, keeps its properties and works as far as it does anything; the
//! switch only stops new ones - the recipes ([`craft`]) and the creative entries ([`in_creative`]). The vanilla tables are untouched: `crate::block` and
//! `crate::item` ask this module only for an id they do not know, and no vanilla code path reads the switch.
//!
//! **Ids** (the plan's section 3; checked free on main 2026-11-03 beside the backports' 200..=231 / 2300..=2399, the enchantment id 8 and window 12): blocks
//! 232..=239 (232 easel, 233 disc lathe; metadata = facing 0..=3), items 2400..=2419 (2400 custom painting, 2401 blank disc, 2402 custom disc), window
//! types 13 (easel) and 14 (disc lathe). The mod system's per-world allocator must skip these ranges as well.
//!
//! **The discs (A5/A6)**: a right-click on the Disc Lathe opens its window (type 14, `MenuKind::DiscLathe`): a disc to write on goes in ([`lathe_accepts`]), the
//! client turns a sound file into an Ogg Vorbis disc and uploads it (`MCRS|Art`), and the server writes the Custom Disc into the output ([`lathe_write`]). A
//! Custom Disc in a jukebox plays for every player near it ([`World::jukebox_insert`](crate::world::World::jukebox_insert), the server's `disc_net`).
//! The Easel (A3/A4) and the painting entity are not done: a right-click on the Easel does nothing, the Custom Painting item is inert.

use crate::block::BlockProps;
use crate::block_table::Material;
use crate::crafting::Grid;
use crate::item::ItemStack;
use crate::item_table::ItemProps;
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};

pub mod strip;
pub mod tag;

/// The reserved block ids and the two in use.
pub const BLOCK_FIRST: i32 = 232;
pub const BLOCK_LAST: i32 = 239;
pub const EASEL: i32 = 232;
pub const DISC_LATHE: i32 = 233;
/// The reserved item ids (non-block) and the three in use.
pub const ITEM_FIRST: i32 = 2400;
pub const ITEM_LAST: i32 = 2419;
pub const CUSTOM_PAINTING: i32 = 2400;
pub const BLANK_DISC: i32 = 2401;
pub const CUSTOM_DISC: i32 = 2402;
/// The window types (packet 100) of the Easel and the Disc Lathe (12 is the stonecutter).
pub const WINDOW_EASEL: u8 = 13;
pub const WINDOW_DISC_LATHE: u8 = 14;

/// The vanilla Painting item (the canvas an Easel consumes) and the crafting table / jukebox / record 13 the strip routine turns art content into.
pub const PAINTING_ITEM: i32 = 321;
/// The dye item (`Items.DYE`, any damage is a dye of some colour) the Easel charges.
pub const DYE_ITEM: i32 = 351;
const CRAFTING_TABLE: i32 = 58;
const JUKEBOX: i32 = 84;
const RECORD_13: i32 = 2256;

/// The painting sizes in blocks `(width, height)` the Easel offers (user answer 2): all of 1.6.4's (read from `entity::MOTIVES`: 1x1, 2x1, 1x2, 2x2, 4x2,
/// 4x3, 4x4) plus 3x2, and (EASEL-SHAPES, user 2026-11-06) 3x1, 1x3 and 3x3, by area. Odd sizes hang centred on the clicked block, like every hanging entity.
pub const SIZES: [(i32, i32); 11] = [(1, 1), (2, 1), (1, 2), (3, 1), (1, 3), (2, 2), (3, 2), (4, 2), (3, 3), (4, 3), (4, 4)];

/// Whether a painting of `w` x `h` blocks is one of [`SIZES`].
pub fn size_allowed(w: i32, h: i32) -> bool {
    SIZES.contains(&(w, h))
}

/// The dye a custom painting costs besides the vanilla Painting item (user answer 7: "1-2 dye of any kind"): one for up to 4 blocks of area, two above.
pub const fn dye_cost(w: i32, h: i32) -> i32 {
    if w * h <= 4 {
        1
    } else {
        2
    }
}

/// The longest disc the tag accepts, in seconds (the server's `ca_max_disc_secs` caps it lower, default 360 = 6 minutes, user answer 6).
pub const DISC_SECONDS_MAX: i32 = 900;

static ACTIVE: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// A test's own value for its thread (the tests of one process run in parallel and must not see each other's).
    static SCOPED: Cell<Option<bool>> = const { Cell::new(None) };
}

/// Sets the process-wide switch (the server when it starts, the client from its setting). Off (the default of a process that never sets it: every test and
/// tool) is vanilla for everything a player can obtain.
pub fn set_active(on: bool) {
    ACTIVE.store(on, Ordering::Relaxed);
}

/// Whether the Easel, the Disc Lathe and the art items can be obtained (recipes, creative inventory).
pub fn active() -> bool {
    SCOPED.with(Cell::get).unwrap_or_else(|| ACTIVE.load(Ordering::Relaxed))
}

/// Runs `f` with the switch at `on` for this thread only (tests).
pub fn scoped<R>(on: bool, f: impl FnOnce() -> R) -> R {
    let old = SCOPED.with(|s| s.replace(Some(on)));
    let r = f();
    SCOPED.with(|s| s.set(old));
    r
}

/// Whether `id` lies in a range this feature reserves (a block id or an item id; registered or not).
#[inline]
pub const fn is_reserved(id: i32) -> bool {
    (id >= BLOCK_FIRST && id <= BLOCK_LAST) || (id >= ITEM_FIRST && id <= ITEM_LAST) || id == crate::sonar::SONAR
}

// ---------------------------------------------------------------------------------------------------------------- blocks

const WOOD: crate::block::Sounds = crate::bp_ext::blocks::SOUND_WOOD;

/// The block rows, in id order: the Easel (232: a wooden cube like a crafting table, hardness 2.0) and the Disc Lathe (233: a wooden cube like a jukebox, hardness
/// 2.0, resistance 10). `EaselBlock` has no `use` yet (A4); `DiscLatheBlock.use` opens the lathe's window (`BlockUse::OpenDiscLathe`).
pub(crate) const ROWS: [BlockProps; 2] = [
    crate::bp_ext::blocks::row(EASEL, "ca.easel", "planks_birch", "EaselBlock", Material::Wood, true, 2.0, 5.0, 0, WOOD),
    crate::bp_ext::blocks::row(DISC_LATHE, "ca.discLathe", "jukebox_side", "DiscLatheBlock", Material::Wood, true, 2.0, 10.0, 0, WOOD),
];

/// The properties of an art block id (`None` for any other id, including a reserved id nothing uses yet).
#[inline]
pub fn block_props(id: i32) -> Option<&'static BlockProps> {
    if !(BLOCK_FIRST..=BLOCK_LAST).contains(&id) {
        return None;
    }
    ROWS.iter().find(|b| b.id == id)
}

/// Whether `id` is an art block (its item places it).
pub fn is_block(id: i32) -> bool {
    block_props(id).is_some()
}

/// The facing (metadata 0..=3, the yaw quarters' order: 0 south, 1 west, 2 north, 3 east) of an art block placed by a player looking along `yaw`: its
/// front faces the player, like the stonecutter's.
pub fn facing_for_yaw(yaw: f32) -> i32 {
    crate::bp_ext::stonecutter::facing_for_yaw(yaw)
}

// ---------------------------------------------------------------------------------------------------------------- items

const fn item(id: i32, max_stack_size: i32) -> ItemProps {
    ItemProps { id, max_stack_size, max_damage: 0, has_custom_data: false }
}

/// The items: the two block items, then the three others. A Custom Disc stacks to 1 like every record; the others to 64 (stacks with different art tags
/// stay apart: the inventory compares the tags).
static ITEMS: [ItemProps; 5] = [item(EASEL, 64), item(DISC_LATHE, 64), item(CUSTOM_PAINTING, 64), item(BLANK_DISC, 64), item(CUSTOM_DISC, 1)];

/// `Item.BY_ID[id]` of an art item (`None` for any other id).
pub fn item_props(id: i32) -> Option<&'static ItemProps> {
    if !is_reserved(id) {
        return None;
    }
    ITEMS.iter().find(|i| i.id == id)
}

/// The English name of an art block or item.
pub fn display_name(id: i32) -> Option<&'static str> {
    match id {
        EASEL => Some("Easel"),
        DISC_LATHE => Some("Disc Lathe"),
        CUSTOM_PAINTING => Some("Custom Painting"),
        BLANK_DISC => Some("Blank Disc"),
        CUSTOM_DISC => Some("Custom Disc"),
        _ => None,
    }
}

/// Whether the creative inventory offers the id: the switch is on, and it is a block or the Blank Disc. (A Custom Painting or a Custom Disc without art
/// is nothing worth giving; the Easel and the Disc Lathe make them.)
pub fn in_creative(id: i32) -> bool {
    active() && matches!(id, EASEL | DISC_LATHE | BLANK_DISC)
}

// ---------------------------------------------------------------------------------------------------------------- recipes

type Cell9 = Option<(i32, i32)>;

/// Any damage value in a recipe (`ShapedRecipe`'s 32767).
const ANY: i32 = 32767;
const STICK: Cell9 = Some((280, 0));
const WOOL: Cell9 = Some((35, ANY));
const NOTE_BLOCK: Cell9 = Some((25, 0));
const IRON: Cell9 = Some((265, 0));
const JUKEBOX_C: Cell9 = Some((JUKEBOX, 0));
const PLANKS: Cell9 = Some((5, ANY));
const COAL: Cell9 = Some((263, ANY));
const FLINT: Cell9 = Some((318, 0));

/// A stick frame round a wool pad: ` S ` / `SWS` / `S S` makes an Easel.
static EASEL_GRID: [Cell9; 9] = [None, STICK, None, STICK, WOOL, STICK, STICK, None, STICK];
/// A note block over iron, a jukebox and iron, over planks: ` N ` / `IJI` / `PPP` makes a Disc Lathe.
static LATHE_GRID: [Cell9; 9] = [None, NOTE_BLOCK, None, IRON, JUKEBOX_C, IRON, PLANKS, PLANKS, PLANKS];
/// Coal round a flint: ` C ` / `CFC` / ` C ` makes a Blank Disc.
static BLANK_GRID: [Cell9; 9] = [None, COAL, None, COAL, FLINT, COAL, None, COAL, None];

/// A shaped 3x3 recipe of the feature: the grid and the result `(item id, count, damage)`.
#[derive(Clone, Copy, Debug)]
pub struct Recipe {
    pub grid: &'static [Cell9; 9],
    pub result: (i32, i32, i32),
}

/// The crafting recipes (the custom painting's cost is paid at the Easel, A4: one vanilla Painting and [`dye_cost`] dye).
pub static RECIPES: [Recipe; 3] = [
    Recipe { grid: &EASEL_GRID, result: (EASEL, 1, 0) },
    Recipe { grid: &LATHE_GRID, result: (DISC_LATHE, 1, 0) },
    Recipe { grid: &BLANK_GRID, result: (BLANK_DISC, 1, 0) },
];

/// The result of the grid among the feature's recipes while the switch is on (tried after every vanilla and backport recipe).
pub fn craft(g: &Grid) -> Option<ItemStack> {
    if !active() {
        return None;
    }
    RECIPES.iter().find(|r| crate::crafting::shaped(g, 3, 3, &r.grid[..])).map(|r| ItemStack::new(r.result.0, r.result.1, r.result.2))
}

/// Whether a recipe makes item `id` (with the switch on).
pub fn crafts(id: i32) -> bool {
    active() && RECIPES.iter().any(|r| r.result.0 == id)
}

// ---------------------------------------------------------------------------------------------------------------- the Disc Lathe

/// Whether the Disc Lathe's input takes `stack` (user answer 7: "a blank / any music disc per custom disc"): a Blank Disc, a Custom Disc (written again) or any
/// vanilla record.
pub fn lathe_accepts(stack: &ItemStack) -> bool {
    stack.size > 0 && (matches!(stack.id, BLANK_DISC | CUSTOM_DISC) || (RECORD_13..=RECORD_13 + 11).contains(&stack.id))
}

/// Why the lathe did not write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LatheRefusal {
    /// No disc in the input.
    NoInput,
    /// The output still holds a written disc.
    OutputFull,
}

/// The Disc Lathe writes `tag` (input `grid[0]`, output `grid[1]`): one disc of the input is used up and the Custom Disc is put in the output.
pub fn lathe_write(grid: &mut [Option<ItemStack>], tag: &tag::DiscTag) -> Result<(), LatheRefusal> {
    if grid.len() < 2 || !grid[0].as_ref().is_some_and(lathe_accepts) {
        return Err(LatheRefusal::NoInput);
    }
    if grid[1].is_some() {
        return Err(LatheRefusal::OutputFull);
    }
    let input = grid[0].as_mut().expect("an input");
    input.size -= 1;
    if input.size <= 0 {
        grid[0] = None;
    }
    grid[1] = Some(tag.to_stack());
    Ok(())
}

// ---------------------------------------------------------------------------------------------------------------- the Easel

/// Why the Easel did not write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EaselRefusal {
    /// Not enough: no vanilla Painting in the canvas slot, or fewer dye than [`dye_cost`].
    NoMaterial,
    /// The output still holds a written painting.
    OutputFull,
    /// The size is not one of [`SIZES`].
    BadSize,
}

/// The Easel writes `tag` (canvas `grid[0]`, dye `grid[1]`, output `grid[2]`): one Painting and [`dye_cost`] dye are used up (nothing in `creative`, where the
/// slots may be empty) and the Custom Painting is put in the output.
pub fn easel_write(grid: &mut [Option<ItemStack>], tag: &tag::PaintingTag, creative: bool) -> Result<(), EaselRefusal> {
    if grid.len() < 3 {
        return Err(EaselRefusal::NoMaterial);
    }
    if !size_allowed(tag.w, tag.h) {
        return Err(EaselRefusal::BadSize);
    }
    if grid[2].is_some() {
        return Err(EaselRefusal::OutputFull);
    }
    if !creative {
        let cost = dye_cost(tag.w, tag.h);
        let painting_ok = grid[0].as_ref().is_some_and(|s| s.id == PAINTING_ITEM && s.size >= 1);
        let dye_ok = grid[1].as_ref().is_some_and(|s| s.id == DYE_ITEM && s.size >= cost);
        if !painting_ok || !dye_ok {
            return Err(EaselRefusal::NoMaterial);
        }
        for (slot, n) in [(0usize, 1), (1, cost)] {
            let s = grid[slot].as_mut().expect("checked");
            s.size -= n;
            if s.size <= 0 {
                grid[slot] = None;
            }
        }
    }
    grid[2] = Some(tag.to_stack());
    Ok(())
}

// ---------------------------------------------------------------------------------------------------------------- comparator

/// The comparator signal (1..=15) of a jukebox holding `record`: 1.6.4's `record id + 1 - 2256` for a vanilla disc, the stored signal of a Custom Disc
/// (its raw id would give 147). A Custom Disc without a readable tag gives 1.
pub fn jukebox_signal(record: &ItemStack) -> i32 {
    if record.id == CUSTOM_DISC {
        return tag::DiscTag::from_stack(record).map_or(1, |t| t.signal);
    }
    record.id + 1 - RECORD_13
}

#[cfg(test)]
mod tests;
