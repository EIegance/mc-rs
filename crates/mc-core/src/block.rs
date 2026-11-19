//! The static block registry of `net.minecraft.block.Block` after `Block.<clinit>`: per-id properties and the
//! static arrays (`OPACITIES`, `LIGHT`, `IS_TRANSLUCENT`, ...). The table itself is generated from the original
//! (`block_table.rs`, D24); behaviour (ticks, placement, ...) is ported per block class as needed.
//!
//! Extending (mod system, planned: docs/decisions/pending/item3-mod-system.md 2.2): this table is vanilla's and no mod changes it. Mod blocks get
//! numeric ids allocated per world and are looked up in the session's registry only for an id this table does not
//! have, so a vanilla id never takes the mod path and a session without mods sees exactly this table. A mod block's
//! behaviour defaults to vanilla's `Block` base-class methods.

pub use crate::block_table::Material;
use crate::block_table::{BLOCKS, INDEX};

/// `Block.Sounds`.
#[derive(Debug, PartialEq)]
pub struct Sounds {
    pub key: &'static str,
    pub volume: f32,
    pub pitch: f32,
    pub break_sound: &'static str,
    pub step_sound: &'static str,
    pub place_sound: &'static str,
}

/// `Material` properties (`isLiquid()`, `isSolid()`, ... after the constant's chained setters).
#[derive(Debug, PartialEq)]
pub struct MaterialProps {
    pub liquid: bool,
    pub solid: bool,
    /// `isOpaque()` (false for translucent materials: leaves, glass, ice, ...).
    pub opaque: bool,
    pub blocks_movement: bool,
    pub flammable: bool,
    pub replaceable: bool,
    pub solid_blocking: bool,
    pub tool_not_required: bool,
    pub piston_move_behavior: i32,
    pub can_be_broken_in_adventure_mode: bool,
    /// `color.id` (`MapColor`).
    pub map_color: i32,
}

/// One registered block's properties as left by `Block.<clinit>`.
#[derive(Debug, PartialEq)]
pub struct BlockProps {
    pub id: i32,
    /// The translation key without "tile." (`setKey`); a few technical blocks have none.
    pub key: Option<&'static str>,
    pub sprite_name: Option<&'static str>,
    /// The original class's simple name (`StoneBlock`, `FlowingLiquidBlock`, ...).
    pub class: &'static str,
    pub material: Material,
    /// `IS_SOLID_RENDER[id]`.
    pub solid_render: bool,
    /// `OPACITIES[id]`.
    pub opacity: i32,
    /// `IS_TRANSLUCENT[id]`.
    pub translucent: bool,
    /// `LIGHT[id]`.
    pub light: i32,
    /// `USES_NEIGHBOR_LIGHT[id]`.
    pub uses_neighbor_light: bool,
    pub mining_time: f32,
    pub blast_resistance: f32,
    pub ticks_randomly: bool,
    pub has_block_entity: bool,
    /// Initial `minX, minY, minZ, maxX, maxY, maxZ` (several blocks change these at run time).
    pub shape: [f64; 6],
    pub slipperiness: f32,
    pub gravity: f32,
    pub is_cube: bool,
    pub render_type: i32,
    pub can_ray_trace: bool,
    /// Value after `<clinit>`; `RedstoneWireBlock` returns a mutable field (`shouldSignal`) toggled during power
    /// calculation.
    pub is_signal_source: bool,
    pub piston_move_behavior: i32,
    /// `Block.isSolid(id)`.
    pub is_solid: bool,
    pub has_stats: bool,
    pub accepts_immediate_ticks: bool,
    pub is_analog_signal_source: bool,
    pub render_layer: i32,
    /// `isSolidRender()` (the instance method; `solid_render` is the array, which a few blocks override).
    /// Value after `<clinit>`: for leaves it is `!culling`, which the client changes with its graphics setting
    /// (`WorldRenderer` calls `LEAVES.setCulling(fancy)`; client-side uses only).
    pub is_solid_render_fn: bool,
    pub f_12284928: bool,
    pub sounds: Sounds,
}

/// The static arrays have 4096 slots; other ids throw `ArrayIndexOutOfBoundsException` in the original.
fn check(id: i32) {
    assert!((0..4096).contains(&id), "ArrayIndexOutOfBoundsException: Block array index {id}");
}

/// The highest block id 1.6.4 has (coal block). Every block above it is ours (backports 200..=231, CUSTOM-ART 232..=239, ...): the "not ported"
/// panics that stand for a vanilla block nobody ported yet must never fire for one of them, which falls back to `Block`'s defaults instead.
pub const MAX_VANILLA_BLOCK_ID: i32 = 173;

/// Whether `id` is a block of this game that vanilla 1.6.4 lacks.
#[inline]
pub const fn is_extension_block(id: i32) -> bool {
    id > MAX_VANILLA_BLOCK_ID
}

/// `Block.BY_ID[id]` of a block this build registers (`None` where the original has null, including id 0, air, and for every id above vanilla that no
/// extension of this build registers). Panics outside 0..4095 like Java. The vanilla static arrays (`is_solid_render`, `is_translucent`, `uses_neighbor_light`,
/// `opacity`, `light`) answer from this one.
#[inline]
pub fn registered(id: i32) -> Option<&'static BlockProps> {
    // (SRV-ENT-PERF: air, by far the commonest id a world read returns, and a vanilla block of the table answer from `INDEX` alone; air is no block of any
    // extension table either, so the slow path's four lookups would end in None)
    match INDEX.get(id as usize) {
        Some(&k) if k >= 0 => Some(&BLOCKS[k as usize]),
        Some(_) if id == 0 => None,
        _ => registered_slow(id),
    }
}

/// [`registered`] for an id that is not in the vanilla table: the extension tables (and the range check).
#[inline(never)]
fn registered_slow(id: i32) -> Option<&'static BlockProps> {
    check(id);
    // (ids 256..4095 are never registered; the backports' own blocks, 200..=231, are in `bp_ext::blocks`, asked only for an id this table lacks)
    let k = *INDEX.get(id as usize)?;
    // (CUSTOM-ART's blocks, 232..=239, are in `custom_art`: asked after the backports', only for an id this table lacks)
    if k < 0 {
        if crate::fallback::lacks_block(id) {
            return None;
        }
        crate::bp_ext::blocks::by_id(id).or_else(|| crate::custom_art::block_props(id)).or_else(|| crate::sonar::block_props(id))
    } else {
        Some(&BLOCKS[k as usize])
    }
}

/// The block of `id` for the simulation: [`registered`], else for an id above vanilla that this build lacks (a newer build's block in a world or on a
/// server) the placeholder [`crate::fallback::UNKNOWN_BLOCK`] (solid, unbreakable, non-ticking, no block entity), so no call site panics on it and the
/// raw id survives load, play and save. `None` for air and the vanilla gaps, as before.
#[inline]
pub fn by_id(id: i32) -> Option<&'static BlockProps> {
    registered(id).or_else(|| crate::fallback::unknown_block_for(id))
}

/// All registered blocks in id order.
pub fn all() -> &'static [BlockProps] {
    &BLOCKS
}

// WG-PERF-1: the hot one-field lookups (opacity, light, ticks randomly, block entity) as compact tables built at
// compile time from the block table: a row of the table is about 200 bytes, and these are read for every block
// written and every light step. Same values as the rows; ids 256..4095 are unregistered (0 / false) as before.
macro_rules! id_bits {
    ($field:ident) => {{
        let mut m = [0u64; 4];
        let mut i = 0;
        while i < BLOCKS.len() {
            if BLOCKS[i].$field {
                let id = BLOCKS[i].id as usize;
                m[id >> 6] |= 1u64 << (id & 63);
            }
            i += 1;
        }
        // (the backports' blocks, `bp_ext::blocks`: always answered, whatever the switch)
        let mut i = 0;
        while i < crate::bp_ext::blocks::ROWS.len() {
            if crate::bp_ext::blocks::ROWS[i].$field {
                let id = crate::bp_ext::blocks::ROWS[i].id as usize;
                m[id >> 6] |= 1u64 << (id & 63);
            }
            i += 1;
        }
        // (the VOX workstations, `bp_ext::vox_blocks`: always answered too)
        let mut i = 0;
        while i < crate::bp_ext::vox_blocks::ROWS.len() {
            if crate::bp_ext::vox_blocks::ROWS[i].$field {
                let id = crate::bp_ext::vox_blocks::ROWS[i].id as usize;
                m[id >> 6] |= 1u64 << (id & 63);
            }
            i += 1;
        }
        // (CUSTOM-ART's blocks, `custom_art`: always answered, whatever the switch)
        let mut i = 0;
        while i < crate::custom_art::ROWS.len() {
            if crate::custom_art::ROWS[i].$field {
                let id = crate::custom_art::ROWS[i].id as usize;
                m[id >> 6] |= 1u64 << (id & 63);
            }
            i += 1;
        }
        // (SPAWN-SONAR's block, `sonar`: always answered, whatever the switch)
        if crate::sonar::ROWS[0].$field {
            let id = crate::sonar::ROWS[0].id as usize;
            m[id >> 6] |= 1u64 << (id & 63);
        }
        m
    }};
}
macro_rules! id_bytes {
    ($field:ident) => {{
        let mut t = [0u8; 256];
        let mut i = 0;
        while i < BLOCKS.len() {
            let v = BLOCKS[i].$field;
            assert!(v >= 0 && v <= 255);
            t[BLOCKS[i].id as usize] = v as u8;
            i += 1;
        }
        let mut i = 0;
        while i < crate::bp_ext::blocks::ROWS.len() {
            let v = crate::bp_ext::blocks::ROWS[i].$field;
            assert!(v >= 0 && v <= 255);
            t[crate::bp_ext::blocks::ROWS[i].id as usize] = v as u8;
            i += 1;
        }
        let mut i = 0;
        while i < crate::bp_ext::vox_blocks::ROWS.len() {
            let v = crate::bp_ext::vox_blocks::ROWS[i].$field;
            assert!(v >= 0 && v <= 255);
            t[crate::bp_ext::vox_blocks::ROWS[i].id as usize] = v as u8;
            i += 1;
        }
        let mut i = 0;
        while i < crate::custom_art::ROWS.len() {
            let v = crate::custom_art::ROWS[i].$field;
            assert!(v >= 0 && v <= 255);
            t[crate::custom_art::ROWS[i].id as usize] = v as u8;
            i += 1;
        }
        let v = crate::sonar::ROWS[0].$field;
        assert!(v >= 0 && v <= 255);
        t[crate::sonar::ROWS[0].id as usize] = v as u8;
        t
    }};
}
/// `class == "StairsBlock"` in a `const` context.
const fn is_stairs_class(class: &str) -> bool {
    let (a, b) = (class.as_bytes(), b"StairsBlock");
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}
static STAIRS_BITS: [u64; 4] = {
    let mut m = [0u64; 4];
    let mut i = 0;
    while i < BLOCKS.len() {
        if is_stairs_class(BLOCKS[i].class) {
            let id = BLOCKS[i].id as usize;
            m[id >> 6] |= 1u64 << (id & 63);
        }
        i += 1;
    }
    let mut i = 0;
    while i < crate::bp_ext::blocks::ROWS.len() {
        if is_stairs_class(crate::bp_ext::blocks::ROWS[i].class) {
            let id = crate::bp_ext::blocks::ROWS[i].id as usize;
            m[id >> 6] |= 1u64 << (id & 63);
        }
        i += 1;
    }
    let mut i = 0;
    while i < crate::custom_art::ROWS.len() {
        if is_stairs_class(crate::custom_art::ROWS[i].class) {
            let id = crate::custom_art::ROWS[i].id as usize;
            m[id >> 6] |= 1u64 << (id & 63);
        }
        i += 1;
    }
    m
};
static TICKS_RANDOMLY_BITS: [u64; 4] = id_bits!(ticks_randomly);
static HAS_BLOCK_ENTITY_BITS: [u64; 4] = id_bits!(has_block_entity);
static OPACITY_BYTES: [u8; 256] = id_bytes!(opacity);
static LIGHT_BYTES: [u8; 256] = id_bytes!(light);

#[inline(always)]
fn bit(m: &[u64; 4], id: i32) -> bool {
    check(id);
    id < 256 && m[(id >> 6) as usize] >> (id & 63) & 1 != 0
}

/// `Block.OPACITIES[id]` (0 for unregistered ids).
#[inline]
pub fn opacity(id: i32) -> i32 {
    check(id);
    match OPACITY_BYTES.get(id as usize) {
        Some(&v) if v != 0 => v as i32,
        // (a placeholder, an id above vanilla this build lacks, is the opaque unknown block: FALLBACKS F2, audit 1115 #6)
        _ if id > MAX_VANILLA_BLOCK_ID && !crate::fallback::oracle_vanilla() && registered(id).is_none() => crate::fallback::unknown_block_for(id).map_or(0, |b| b.opacity),
        _ => 0,
    }
}

/// A flag of a placeholder (an id above vanilla this build does not register), for the lookups that answer from `registered` alone.
fn placeholder_flag(id: i32, f: fn(&BlockProps) -> bool) -> bool {
    id > MAX_VANILLA_BLOCK_ID && !crate::fallback::oracle_vanilla() && crate::fallback::unknown_block_for(id).is_some_and(f)
}

/// `Block.LIGHT[id]`.
#[inline]
pub fn light(id: i32) -> i32 {
    check(id);
    LIGHT_BYTES.get(id as usize).map_or(0, |&v| v as i32)
}

/// `Block.BY_ID[id] != null && Block.BY_ID[id].hasBlockEntity()`.
#[inline]
pub fn has_block_entity(id: i32) -> bool {
    bit(&HAS_BLOCK_ENTITY_BITS, id)
}

/// `Block.IS_SOLID_RENDER[id]`.
pub fn is_solid_render(id: i32) -> bool {
    registered(id).map_or_else(|| placeholder_flag(id, |b| b.solid_render), |b| b.solid_render)
}

/// `Block.IS_TRANSLUCENT[id]`: `Block.<clinit>` ends with `IS_TRANSLUCENT[0] = true` although air is unregistered.
pub fn is_translucent(id: i32) -> bool {
    check(id);
    id == 0 || registered(id).map_or_else(|| placeholder_flag(id, |b| b.translucent), |b| b.translucent)
}

/// `Block.USES_NEIGHBOR_LIGHT[id]`.
pub fn uses_neighbor_light(id: i32) -> bool {
    registered(id).map_or_else(|| placeholder_flag(id, |b| b.uses_neighbor_light), |b| b.uses_neighbor_light)
}

/// `Block.isSolid(id)`.
pub fn is_solid(id: i32) -> bool {
    by_id(id).is_some_and(|b| b.is_solid)
}

/// `Block.BY_ID[id] != null && Block.BY_ID[id].class == "StairsBlock"` (SRV-RANDOM-TICK: the collision query asks it for every solid block).
#[inline]
pub fn is_stairs(id: i32) -> bool {
    bit(&STAIRS_BITS, id)
}

/// `Block.BY_ID[id] != null && Block.BY_ID[id].ticksRandomly()`.
#[inline]
pub fn ticks_randomly(id: i32) -> bool {
    bit(&TICKS_RANDOMLY_BITS, id)
}
