//! SPAWN-SONAR slices SN-1 and SN-2 (`docs/extensions/spawn-sonar/PLAN.md`; **not vanilla**; setting `sonar`, default on): the Sonar block and the scan that finds
//! the dark spawnable pockets underground.
//!
//! **The block** (id 240, class `SonarBlock`, an iron cube; item id 240): right-click it with redstone dust in hand and the dust goes into its fuel slot (a hopper
//! fills it too, like a furnace); a right-click otherwise, or a redstone pulse (rising edge of the power), asks for a **ping**. A ping needs fuel: one redstone
//! dust burns for [`BURN_TICKS`] (600 ticks, 30 s) of projection, during which the sonar pings again every [`REPING_TICKS`] (8 s, the time a ping stays on the
//! client's screen) with **no cooldown**: a right-click while it burns pings at once. When a dust is used up and the block is still powered by redstone, the next
//! one is taken (a hopper-fed, powered sonar projects for good); when there is no fuel and nothing burns, a ping is a dull click.
//!
//! **The scan** ([`scan_column`]): the cells the hostile spawner would accept (`populate::spawn_cells_ok`: solid top below, feet free, head free), underground
//! (sky light 0, the mob-cap split's rule), with a block light of at most `min(7, monster-spawn-max-light)` and the weight `(8 - light) / 8` (in eighths). [`bin_cells`]
//! cuts the cells into 4x4x4 bins (8x8x8 above [`MAX_BINS`]), [`pockets`] joins touching bins. The server (`mc-server/src/sonar.rs`) runs the scan over several ticks
//! and sends the result on `MCRS|Sonar`.
//!
//! **Switch off**: the recipe and the creative entry go; a placed block is inert (nothing is asked for, nothing burns). The vanilla tables are untouched.

use crate::block::BlockProps;
use crate::block_table::Material;
use crate::crafting::Grid;
use crate::item::ItemStack;
use crate::item_table::ItemProps;
use crate::world::World;
use std::cell::Cell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

/// The block id and its item id (the first free id above Custom Art's reserved 232..=239).
pub const SONAR: i32 = 240;
/// Redstone dust (`Items.REDSTONE`), the fuel.
pub const REDSTONE: i32 = 331;
/// One dust projects for this many ticks (user 2026-11-11: about one dust per 30 s of display).
pub const BURN_TICKS: i32 = 600;
/// While it burns, the sonar pings again every this many ticks (8 s, the client's show time).
pub const REPING_TICKS: i32 = 160;
/// The fuel slot's stack limit.
pub const FUEL_MAX: i32 = 64;
/// The scan radius in blocks (the despawn sphere) and the distance inside which no mob spawns near a player standing at the block (the cells there are flagged `inner`).
pub const RADIUS: i32 = 128;
pub const INNER: i32 = 24;
/// The bin edge, the bin count above which a ping is cut again at the coarse edge.
pub const BIN: i32 = 4;
pub const BIN_COARSE: i32 = 8;
pub const MAX_BINS: usize = 6000;

// ---------------------------------------------------------------------------------------------------------------- the switch

static ACTIVE: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// A test's own value for its thread.
    static SCOPED: Cell<Option<bool>> = const { Cell::new(None) };
}

/// Sets the process-wide switch (the server when it starts, the client from its setting). Off (the default of a process that never sets it) is vanilla for everything a
/// player can obtain.
pub fn set_active(on: bool) {
    ACTIVE.store(on, Ordering::Relaxed);
}

/// Whether the Sonar can be crafted, is in the creative inventory and works.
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

// ---------------------------------------------------------------------------------------------------------------- the block

/// The block row: an iron cube like a note block's machines (hardness 3.0, resistance 10), with a block entity (the fuel).
pub(crate) const ROWS: [BlockProps; 1] =
    [BlockProps { has_block_entity: true, ..crate::bp_ext::blocks::row(SONAR, "ca.sonar", "noteblock", "SonarBlock", Material::Iron, true, 3.0, 10.0, 0, crate::bp_ext::blocks::SOUND_STONE) }];

/// The properties of the Sonar block id (`None` for any other id).
#[inline]
pub fn block_props(id: i32) -> Option<&'static BlockProps> {
    (id == SONAR).then(|| &ROWS[0])
}

/// Whether `id` is the Sonar block (its item places it).
#[inline]
pub const fn is_block(id: i32) -> bool {
    id == SONAR
}

static ITEMS: [ItemProps; 1] = [ItemProps { id: SONAR, max_stack_size: 64, max_damage: 0, has_custom_data: false }];

/// `Item.BY_ID[id]` of the Sonar item.
pub fn item_props(id: i32) -> Option<&'static ItemProps> {
    (id == SONAR).then(|| &ITEMS[0])
}

/// The English name.
pub fn display_name(id: i32) -> Option<&'static str> {
    (id == SONAR).then_some("Sonar")
}

/// Whether the creative inventory offers the Sonar.
pub fn in_creative(id: i32) -> bool {
    active() && id == SONAR
}

// ---------------------------------------------------------------------------------------------------------------- the recipe

type Cell9 = Option<(i32, i32)>;
const IRON: Cell9 = Some((265, 0));
const REDSTONE_C: Cell9 = Some((REDSTONE, 0));
const NOTE_BLOCK: Cell9 = Some((25, 0));
/// Nether quartz (`Items.QUARTZ`).
const QUARTZ: Cell9 = Some((406, 0));

/// `I N I` / `R Q R` / `I R I`: four iron in the corners, three redstone, a note block on top and a nether quartz in the middle (user 2026-11-11: a mid-game cost).
pub static RECIPE_GRID: [Cell9; 9] = [IRON, NOTE_BLOCK, IRON, REDSTONE_C, QUARTZ, REDSTONE_C, IRON, REDSTONE_C, IRON];

/// The result of the grid while the switch is on (tried after every other recipe).
pub fn craft(g: &Grid) -> Option<ItemStack> {
    if !active() {
        return None;
    }
    crate::crafting::shaped(g, 3, 3, &RECIPE_GRID[..]).then(|| ItemStack::new(SONAR, 1, 0))
}

/// Whether a recipe makes item `id` (with the switch on).
pub fn crafts(id: i32) -> bool {
    active() && id == SONAR
}

// ---------------------------------------------------------------------------------------------------------------- the strip routine

/// The block a world that leaves the feature turns a Sonar into (a note block: the block entity is the caller's, like Custom Art's jukebox).
pub fn strip_block(id: i32) -> Option<i32> {
    (id == SONAR).then(|| crate::fallback::stand_in_block(id)).flatten()
}

/// The stack a Sonar item becomes (a note block, same count); `None` for any other stack.
pub fn strip_stack(s: &ItemStack) -> Option<ItemStack> {
    (s.id == SONAR).then(|| crate::fallback::stand_in_item(s.id)).flatten().map(|to| ItemStack::new(to, s.size, 0))
}

// ---------------------------------------------------------------------------------------------------------------- the block entity

/// The Sonar's block entity ("Sonar"): the fuel stack (redstone dust only), the ticks the burning dust has left and the ticks until the next automatic ping.
#[derive(Clone, Debug, Default)]
pub struct SonarBlockEntity {
    pub fuel: Option<ItemStack>,
    pub burn: i32,
    pub reping: i32,
}

impl SonarBlockEntity {
    /// Adds up to `want` dust from `have` to the fuel slot; returns how many went in.
    pub fn load(&mut self, have: i32, want: i32) -> i32 {
        let cur = self.fuel.as_ref().map_or(0, |s| s.size);
        let n = want.min(have).min(FUEL_MAX - cur).max(0);
        if n > 0 {
            match &mut self.fuel {
                Some(s) => s.size += n,
                None => self.fuel = Some(ItemStack::new(REDSTONE, n, 0)),
            }
        }
        n
    }

    /// Burns one dust (when there is one): the projection runs for [`BURN_TICKS`].
    pub fn light(&mut self) -> bool {
        let Some(s) = self.fuel.as_mut() else { return false };
        if s.id != REDSTONE || s.size <= 0 {
            return false;
        }
        s.size -= 1;
        if s.size <= 0 {
            self.fuel = None;
        }
        self.burn = BURN_TICKS;
        self.reping = REPING_TICKS;
        true
    }
}

// ---------------------------------------------------------------------------------------------------------------- the scan

/// One spawnable cell: its position, the weight in eighths (`8 - block light`, 1..=8) and whether it lies within [`INNER`] of the sonar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SonarCell {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub eighths: u8,
}

/// The weight (in eighths) of the cell `(x, y, z)` as the hostile spawner's own tests see it, or `None`. This is the slow, definitional form
/// ([`scan_column`] does the same with a sliding window): `populate::creature_can_spawn`, sky light 0 (`World::is_underground`) and a raw block light of at most
/// `min(7, monster-spawn-max-light)`.
pub fn cell_weight(world: &mut World, x: i32, y: i32, z: i32) -> Option<u8> {
    if !crate::populate::creature_can_spawn(world, x, y, z) || !world.is_underground(x, y, z) {
        return None;
    }
    light_weight(world, x, y, z)
}

fn light_weight(world: &mut World, x: i32, y: i32, z: i32) -> Option<u8> {
    let limit = world.monster_spawn_block_light_limit.min(7);
    let l = world.get_raw_block_light(x, y, z);
    (l <= limit).then_some((8 - l) as u8)
}

/// Whether a chunk column can be scanned: it and its four neighbours are loaded (a light read across a chunk edge, a slab's or a stair's, must never load or generate
/// one).
pub fn can_scan(world: &World, cx: i32, cz: i32) -> bool {
    [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)].iter().all(|&(dx, dz)| world.has_chunk(cx + dx, cz + dz))
}

/// Scans one chunk column inside the sphere of `radius` round `center`, appending the spawnable cells (the chunk and its neighbours must be loaded: [`can_scan`]).
/// Each (x, z) of the column is walked upwards with a sliding window of three cells, so a solid cell (most of them) costs one block read.
pub fn scan_column(world: &mut World, cx: i32, cz: i32, center: (i32, i32, i32), radius: i32, out: &mut Vec<SonarCell>) {
    let mut budget = i64::MAX;
    scan_column_budget(world, cx, cz, center, radius, 0, &mut budget, out);
}

/// [`scan_column`] in parts: the stacks `from..256` of the column (stack `i` is x `i & 15`, z `i >> 4`; the order of the whole scan is the same), until `budget` cells
/// (block reads) are used up; each stack costs at least one. Returns the next stack (256: the column is done).
#[allow(clippy::too_many_arguments)]
pub fn scan_column_budget(world: &mut World, cx: i32, cz: i32, center: (i32, i32, i32), radius: i32, from: usize, budget: &mut i64, out: &mut Vec<SonarCell>) -> usize {
    let mut i = from;
    while i < 256 && *budget > 0 {
        let (x, z) = (cx * 16 + (i & 15) as i32, cz * 16 + (i >> 4) as i32);
        *budget -= i64::from(scan_stack(world, x, z, center, radius, out)).max(1);
        i += 1;
    }
    i
}

/// One (x, z) stack of the sphere, walked upwards with the sliding window; returns the cells it covered (its height inside the sphere).
fn scan_stack(world: &mut World, x: i32, z: i32, center: (i32, i32, i32), radius: i32, out: &mut Vec<SonarCell>) -> i32 {
    let (sx, sy, sz) = center;
    let (min_y, max_y) = (world.bounds().min_y, world.bounds().max_y);
    let d2 = (x - sx) * (x - sx) + (z - sz) * (z - sz);
    if d2 > radius * radius {
        return 0;
    }
    let half = ((radius * radius - d2) as f64).sqrt() as i32;
    let (lo, hi) = ((sy - half).max(min_y), (sy + half).min(max_y - 1));
    if lo > hi {
        return 0;
    }
    // the sliding window: below / feet / head
    let mut below = if lo > min_y { world.get_block(x, lo - 1, z) } else { 7 };
    let mut feet = world.get_block(x, lo, z);
    for y in lo..=hi {
        let head = if y + 1 < max_y { world.get_block(x, y + 1, z) } else { 0 };
        if below != 0 && below != 7 && !crate::block::is_solid(head) && feet_free(feet) {
            let meta = world.get_block_metadata(x, y - 1, z);
            if crate::populate::spawn_cells_ok(below, meta, feet, head) && world.is_underground(x, y, z) {
                if let Some(w) = light_weight(world, x, y, z) {
                    out.push(SonarCell { x, y, z, eighths: w });
                }
            }
        }
        below = feet;
        feet = head;
    }
    hi - lo + 1
}

#[inline]
fn feet_free(id: i32) -> bool {
    id == 0 || (!crate::block::is_solid(id) && !crate::block::by_id(id).is_some_and(|b| b.material.props().liquid))
}

/// One bin of the result: its cell (relative to the sonar, in bins), the sum of its cell weights in eighths, the cell count, the centroid within the bin (0..bin-1 per axis),
/// whether any cell lies within [`INNER`], and the pocket it belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bin {
    pub bx: i8,
    pub by: i8,
    pub bz: i8,
    pub eighths: u32,
    pub cells: u16,
    pub centroid: (u8, u8, u8),
    pub inner: bool,
    pub pocket: u16,
}

/// The running sums of [`bin_cells`]: cells are added in parts (a few thousand a tick) and the bins read at the end.
#[derive(Debug)]
pub struct Binner {
    bin: i32,
    center: (i32, i32, i32),
    map: HashMap<(i32, i32, i32), BinAcc>,
}

#[derive(Debug)]
struct BinAcc {
    eighths: u32,
    cells: u32,
    sum: (u32, u32, u32),
    inner: bool,
}

impl Binner {
    pub fn new(center: (i32, i32, i32), bin: i32) -> Self {
        Self { bin, center, map: HashMap::new() }
    }

    pub fn add(&mut self, cells: &[SonarCell]) {
        let (bin, center) = (self.bin, self.center);
        for c in cells {
            let (dx, dy, dz) = (c.x - center.0, c.y - center.1, c.z - center.2);
            let key = (dx.div_euclid(bin), dy.div_euclid(bin), dz.div_euclid(bin));
            let a = self.map.entry(key).or_insert(BinAcc { eighths: 0, cells: 0, sum: (0, 0, 0), inner: false });
            a.eighths += u32::from(c.eighths);
            a.cells += 1;
            a.sum.0 += dx.rem_euclid(bin) as u32;
            a.sum.1 += dy.rem_euclid(bin) as u32;
            a.sum.2 += dz.rem_euclid(bin) as u32;
            a.inner |= dx * dx + dy * dy + dz * dz <= INNER * INNER;
        }
    }

    /// The bins so far.
    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// The bins, sorted by position (deterministic). Pocket ids are 0 until [`pockets`].
    pub fn finish(self) -> Vec<Bin> {
        let mut v: Vec<Bin> = self
            .map
            .into_iter()
            .map(|((bx, by, bz), a)| Bin {
                bx: bx.clamp(-128, 127) as i8,
                by: by.clamp(-128, 127) as i8,
                bz: bz.clamp(-128, 127) as i8,
                eighths: a.eighths,
                cells: a.cells.min(u32::from(u16::MAX)) as u16,
                centroid: ((a.sum.0 / a.cells) as u8, (a.sum.1 / a.cells) as u8, (a.sum.2 / a.cells) as u8),
                inner: a.inner,
                pocket: 0,
            })
            .collect();
        v.sort_by_key(|b| (b.bx, b.by, b.bz));
        v
    }
}

/// The cells in bins of `bin` blocks round `center` (sorted by bin position: deterministic). Pocket ids are 0 until [`pockets`].
pub fn bin_cells(cells: &[SonarCell], center: (i32, i32, i32), bin: i32) -> Vec<Bin> {
    let mut b = Binner::new(center, bin);
    b.add(cells);
    b.finish()
}

/// Bins the cells at [`BIN`] and, when that gives more than [`MAX_BINS`], again at [`BIN_COARSE`]. Returns the bins and the edge used.
pub fn bin_for_ping(cells: &[SonarCell], center: (i32, i32, i32)) -> (Vec<Bin>, i32) {
    let fine = bin_cells(cells, center, BIN);
    if fine.len() <= MAX_BINS {
        return (fine, BIN);
    }
    (bin_cells(cells, center, BIN_COARSE), BIN_COARSE)
}

/// Joins bins that touch (the six face neighbours) into pockets: sets each bin's pocket id (in order of first appearance) and returns each pocket's weight (the sum of its
/// bins' eighths). At most 65535 pockets: the rest share the last id.
pub fn pockets(bins: &mut [Bin]) -> Vec<u32> {
    let index: HashMap<(i8, i8, i8), usize> = bins.iter().enumerate().map(|(i, b)| ((b.bx, b.by, b.bz), i)).collect();
    let mut parent: Vec<usize> = (0..bins.len()).collect();
    fn find(p: &mut [usize], mut i: usize) -> usize {
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i];
        }
        i
    }
    for (i, &b) in bins.iter().enumerate() {
        for (dx, dy, dz) in [(1i8, 0i8, 0i8), (0, 1, 0), (0, 0, 1)] {
            let (nx, ny, nz) = (b.bx.checked_add(dx), b.by.checked_add(dy), b.bz.checked_add(dz));
            let (Some(nx), Some(ny), Some(nz)) = (nx, ny, nz) else { continue };
            if let Some(&j) = index.get(&(nx, ny, nz)) {
                let (a, c) = (find(&mut parent, i), find(&mut parent, j));
                if a != c {
                    parent[c.max(a)] = c.min(a);
                }
            }
        }
    }
    let mut ids: HashMap<usize, u16> = HashMap::new();
    let mut weights: Vec<u32> = Vec::new();
    for (i, bin) in bins.iter_mut().enumerate() {
        let root = find(&mut parent, i);
        let next = ids.len().min(usize::from(u16::MAX)) as u16;
        let id = *ids.entry(root).or_insert(next);
        if usize::from(id) >= weights.len() {
            weights.resize(usize::from(id) + 1, 0);
        }
        weights[usize::from(id)] += bin.eighths;
        bin.pocket = id;
    }
    weights
}

/// The chunk columns whose box meets the sphere of `radius` round `center`, nearest first by the distance of the column's centre, ties by `(cx, cz)`.
pub fn chunk_order(center: (i32, i32, i32), radius: i32) -> Vec<(i32, i32)> {
    let (ccx, ccz) = (center.0 >> 4, center.2 >> 4);
    let span = radius / 16 + 1;
    let mut v: Vec<(i64, i32, i32)> = Vec::new();
    for cx in ccx - span..=ccx + span {
        for cz in ccz - span..=ccz + span {
            // the nearest point of the column's box to the centre
            let nx = center.0.clamp(cx * 16, cx * 16 + 15);
            let nz = center.2.clamp(cz * 16, cz * 16 + 15);
            let d2 = i64::from(nx - center.0).pow(2) + i64::from(nz - center.2).pow(2);
            if d2 <= i64::from(radius).pow(2) {
                let (mx, mz) = (cx * 16 + 8 - center.0, cz * 16 + 8 - center.2);
                v.push((i64::from(mx).pow(2) + i64::from(mz).pow(2), cx, cz));
            }
        }
    }
    v.sort_unstable();
    v.into_iter().map(|(_, cx, cz)| (cx, cz)).collect()
}

// ---------------------------------------------------------------------------------------------------------------- the world side

impl World {
    /// A ping asked for at the Sonar `(x, y, z)` (a right-click or a redstone edge): nothing with the switch off; a dull click without fuel; otherwise the block lights a dust
    /// when it is not burning, and the request goes to the server (`sonar_requests`, drained after the world's tick).
    pub fn sonar_trigger(&mut self, x: i32, y: i32, z: i32) {
        if !active() || self.is_multiplayer {
            return;
        }
        let Some(crate::block_entity::BlockEntity::Sonar(s)) = self.get_block_entity(x, y, z) else { return };
        let was_burning = s.burn > 0;
        let ok = was_burning || s.light();
        if !ok {
            self.sonar_sound(x, y, z, "random.click", 0.3, 0.5);
            return;
        }
        if !was_burning {
            // SAVE-AUDIT 1115 (6): the dust is gone from the fuel slot: the chunk is saved with it
            self.block_entity_mark_dirty(x, y, z);
        }
        if let Some(crate::block_entity::BlockEntity::Sonar(s)) = self.get_block_entity(x, y, z) {
            s.reping = REPING_TICKS;
        }
        self.sonar_requests.push((x, y, z));
        self.sonar_sound(x, y, z, "note.pling", 3.0, 0.5);
    }

    fn sonar_sound(&mut self, x: i32, y: i32, z: i32, name: &'static str, volume: f32, pitch: f32) {
        self.entity_notify(crate::world::EntityEvent::Sound { name, x: x as f64 + 0.5, y: y as f64 + 0.5, z: z as f64 + 0.5, volume, pitch, except: None });
    }

    /// The block entity's tick: a burning dust runs down and pings again every [`REPING_TICKS`]; when it is used up a powered sonar takes the next dust.
    pub(crate) fn sonar_tick(&mut self, x: i32, y: i32, z: i32) {
        if !active() || self.is_multiplayer {
            return;
        }
        let powered = self.get_block_metadata(x, y, z) & 1 != 0;
        let Some(crate::block_entity::BlockEntity::Sonar(s)) = self.get_block_entity(x, y, z) else { return };
        if s.burn <= 0 {
            if powered && s.fuel.is_some() {
                self.sonar_trigger(x, y, z);
            }
            return;
        }
        s.burn -= 1;
        s.reping -= 1;
        let again = s.reping <= 0 && s.burn > 0;
        if again {
            s.reping = REPING_TICKS;
            self.sonar_requests.push((x, y, z));
            self.sonar_sound(x, y, z, "note.pling", 3.0, 0.5);
        }
    }

    /// `neighborChanged` of a Sonar: the redstone power's rising edge pings once (metadata bit 0 is the remembered power).
    pub(super) fn sonar_neighbor_changed(&mut self, x: i32, y: i32, z: i32) {
        let powered = self.has_neighbor_signal(x, y, z);
        let meta = self.get_block_metadata(x, y, z);
        if (meta & 1 != 0) == powered {
            return;
        }
        self.set_block_metadata(x, y, z, (meta & !1) | i32::from(powered), 4);
        if powered {
            self.sonar_trigger(x, y, z);
        }
    }

    /// `SonarBlock.use`: a held redstone dust goes into the fuel slot (all of it that fits), anything else is a ping. Returns true (the arm swings).
    pub(super) fn sonar_use(&mut self, x: i32, y: i32, z: i32, p: Option<&mut crate::entity::PlayerEntity>) -> bool {
        if !active() {
            return false;
        }
        // (a multiplayer client's world: the server does the work)
        if self.is_multiplayer {
            return true;
        }
        if let Some(p) = p {
            let sel = p.selected_slot as usize;
            let held = p.inventory.items[sel].as_ref().filter(|s| s.id == REDSTONE).map(|s| s.size);
            if let Some(have) = held {
                if let Some(crate::block_entity::BlockEntity::Sonar(s)) = self.get_block_entity(x, y, z) {
                    let n = s.load(have, have);
                    if n > 0 && !p.abilities.creative_mode {
                        let st = p.inventory.items[sel].as_mut().expect("the held stack");
                        st.size -= n;
                        if st.size <= 0 {
                            p.inventory.items[sel] = None;
                        }
                    }
                    self.block_entity_mark_dirty(x, y, z);
                    return true;
                }
            }
        }
        self.sonar_trigger(x, y, z);
        true
    }
}

#[cfg(test)]
mod tests;
