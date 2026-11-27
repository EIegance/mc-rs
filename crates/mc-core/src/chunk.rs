//! `WorldChunk`, `WorldChunkSection`, `ChunkNibbleStorage` and the chunk NBT of `AnvilChunkStorage`, bug-for-bug.
//!
//! Arrays read from NBT keep whatever length the file had (the original stores them as given and only fails when
//! an access is out of bounds), so they are `Vec`s here. Entities and block entities are not ported yet: loading a
//! chunk that has any is refused with [`ChunkError::EntitiesNotPorted`] (the original instantiates, drops and
//! re-serializes them, which cannot be reproduced yet; D24).

use crate::block;
use crate::block_entity::BlockEntity;
use mc_jvm::{JavaHashMap, JavaKey};
use crate::chunk_bands::{Band, BandState, ExtBands, LiveBand};
use crate::nbt::{Nbt, NbtCompound, NbtList};
use crate::nibbles::Nibbles;
use mc_worldgen_config::WorldBounds;

/// `ChunkNibbleStorage` with the layout every chunk array uses (`zBitOffset` 4): index `y << 8 | z << 4 | x`.
fn nibble_get(data: &[u8], x: i32, y: i32, z: i32) -> Option<i32> {
    let i = (y << 8 | z << 4 | x) as usize;
    let b = *data.get(i >> 1)? as i32;
    Some(if i & 1 == 0 { b & 15 } else { b >> 4 & 15 })
}

#[inline(always)]
fn nibble_index(x: i32, y: i32, z: i32) -> usize {
    (y << 8 | z << 4 | x) as usize
}

fn nibble_set(data: &mut [u8], x: i32, y: i32, z: i32, value: i32) {
    let i = (y << 8 | z << 4 | x) as usize;
    let b = &mut data[i >> 1];
    *b = if i & 1 == 0 { (*b as i32 & 240 | value & 15) as u8 } else { (*b as i32 & 15 | (value & 15) << 4) as u8 };
}

/// A Java exception escaping chunk loading (`ServerChunkCache` catches it, logs it and generates the chunk anew).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChunkError {
    /// `ArrayIndexOutOfBoundsException` (short arrays, section `Y` outside 0..15).
    ArrayIndexOutOfBounds,
    /// `CrashException` from a typed NBT getter (`ClassCastException`: the tag has another type).
    WrongTagType,
    /// A raw `ClassCastException` (a list element that is not a compound).
    ClassCast,
    /// Not a Java outcome: the chunk has entities or block entities, which are not ported yet.
    EntitiesNotPorted,
    /// Not a Java outcome: the record is a chunk format newer than this game knows (`MCRS.Format` above 2); it is refused, not cut down.
    NewerFormat,
}

impl ChunkError {
    pub fn java_name(self) -> &'static str {
        match self {
            ChunkError::ArrayIndexOutOfBounds => "ArrayIndexOutOfBoundsException",
            ChunkError::WrongTagType => "CrashException/ClassCastException",
            ChunkError::ClassCast => "ClassCastException",
            ChunkError::EntitiesNotPorted => "(entities not ported)",
            ChunkError::NewerFormat => "(chunk format newer than this game)",
        }
    }
}

/// PERF-6: ids of the blocks whose material is water or lava (the test `liquid_ids_are_exactly_the_liquid_materials`
/// pins this to the block table).
#[inline]
pub fn is_liquid_id(id: i32) -> bool {
    (8..=11).contains(&id)
}

/// The index of the last non-zero byte (a tall raw column is mostly air above its peak: scanned 16 bytes at a time).
#[inline]
pub(crate) fn last_nonzero(col: &[u8]) -> Option<usize> {
    let mut end = col.len();
    while end >= 16 {
        let word = u128::from_ne_bytes(col[end - 16..end].try_into().expect("16 bytes"));
        if word != 0 {
            break;
        }
        end -= 16;
    }
    col[..end].iter().rposition(|&b| b != 0)
}

/// SRV-FARM: ids of sections (one per `Section::new` / `clone`), so a section is told apart from every other one that ever lived.
static SECTION_UIDS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn next_section_uid() -> u64 {
    SECTION_UIDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// `WorldChunkSection`: 16x16x16 blocks.
#[derive(Debug)]
pub struct Section {
    /// Not vanilla (SRV-FARM, the path search memo): `(uid, writes)` is the content stamp of the block ids and metadata. `uid` is
    /// unique to this section object (also among clones); `writes` counts every `set_block` / `set_metadata` / recount on it. Equal
    /// stamps of the same section mean no block id or metadata changed in between (the light arrays do not count).
    uid: u64,
    writes: u64,
    offset_y: i32,
    non_air: i32,
    /// PERF-6: blocks of a liquid material (water, lava; ids 8..=11) in the section, kept next to `non_air` at every
    /// write (`set_block`, `validate_block_counters`). Box scans skip a section with none. Not saved.
    liquid: i32,
    random_ticking: i32,
    /// `blockIdsLower` (4096 bytes when created by the game; as stored when loaded).
    pub blocks: Vec<u8>,
    /// `blockIdsUpper` ("Add"): high nibble of ids above 255.
    pub add: Option<Vec<u8>>,
    /// SECTION-UNIFORM: the three nibble arrays are uniform (no heap) until a write changes one (see `nibbles`).
    pub data: Nibbles,
    pub block_light: Nibbles,
    pub sky_light: Option<Nibbles>,
}

impl Clone for Section {
    fn clone(&self) -> Self {
        Self {
            uid: next_section_uid(),
            writes: 0,
            offset_y: self.offset_y,
            non_air: self.non_air,
            liquid: self.liquid,
            random_ticking: self.random_ticking,
            blocks: self.blocks.clone(),
            add: self.add.clone(),
            data: self.data.clone(),
            block_light: self.block_light.clone(),
            sky_light: self.sky_light.clone(),
        }
    }
}

impl Section {
    /// Slice M0 (`MC_MEMSTAT`): the heap bytes of the section (its box, the block ids, the nibble arrays).
    pub fn heap_bytes(&self) -> usize {
        std::mem::size_of::<Section>() + self.blocks.capacity() + self.add.as_ref().map_or(0, |a| a.capacity()) + self.data.heap_bytes() + self.block_light.heap_bytes() + self.sky_light.as_ref().map_or(0, |n| n.heap_bytes())
    }

    /// SRV-FARM: the content stamp of the block ids and metadata (see the field). Stable while nothing writes them.
    #[inline]
    pub fn content_stamp(&self) -> (u64, u64) {
        (self.uid, self.writes)
    }

    pub fn new(offset_y: i32, has_sky_light: bool) -> Self {
        Self {
            uid: next_section_uid(),
            writes: 0,
            offset_y,
            non_air: 0,
            liquid: 0,
            random_ticking: 0,
            blocks: vec![0; 4096],
            add: None,
            data: Nibbles::ZERO,
            block_light: Nibbles::ZERO,
            sky_light: has_sky_light.then_some(Nibbles::ZERO),
        }
    }

    /// A section filled with one block (id below 256 that does not tick randomly and is not a liquid), sky light 0, block light 0 (WG-D4's stub
    /// of the deep band's stone).
    pub fn solid(offset_y: i32, has_sky_light: bool, id: u8) -> Self {
        debug_assert!(id != 0 && !is_liquid_id(id as i32) && !block::ticks_randomly(id as i32));
        let mut s = Self::new(offset_y, has_sky_light);
        s.blocks.fill(id);
        s.non_air = 4096;
        s
    }

    /// A section made from 4096 block ids (low byte; `y << 8 | z << 4 | x`), the counters worked out (the deep generator's, WG-D8). Sky and block light 0.
    pub fn from_blocks(offset_y: i32, has_sky_light: bool, blocks: Vec<u8>) -> Self {
        assert_eq!(blocks.len(), 4096, "a section has 4096 blocks");
        let mut s = Self::new(offset_y, has_sky_light);
        for &id in &blocks {
            if id != 0 {
                s.non_air += 1;
                s.liquid += is_liquid_id(id as i32) as i32;
                s.random_ticking += block::ticks_randomly(id as i32) as i32;
            }
        }
        s.blocks = blocks;
        s
    }

    pub fn offset_y(&self) -> i32 {
        self.offset_y
    }

    pub fn non_air_block_count(&self) -> i32 {
        self.non_air
    }

    /// PERF-6: the number of blocks whose material is water or lava.
    pub fn liquid_block_count(&self) -> i32 {
        self.liquid
    }

    pub fn random_ticking_block_count(&self) -> i32 {
        self.random_ticking
    }

    pub fn is_empty(&self) -> bool {
        self.non_air == 0
    }

    /// WG-D5b: the section holds light that a reader without the section would not assume: any block light, or sky light other than what a
    /// missing section of signed index `sy` reads as (the approximation: 0 in the deep band, 15 above the core band). An air section
    /// that carries light (a cave lit by a torch next door) is worth sending to a client; one that does not is not.
    pub fn carries_light(&self, sy: i32) -> bool {
        if self.block_light.uniform_byte() != Some(0) && self.block_light.iter().any(|&b| b != 0) {
            return true;
        }
        let default = if sy >= 16 { 0xFF } else { 0 };
        self.sky_light.as_ref().is_some_and(|sky| sky.iter().any(|&b| b != default))
    }

    fn try_get_block(&self, x: i32, y: i32, z: i32) -> Result<i32, ChunkError> {
        let lower = *self.blocks.get((y << 8 | z << 4 | x) as usize).ok_or(ChunkError::ArrayIndexOutOfBounds)? as i32;
        match &self.add {
            Some(add) => Ok(nibble_get(add, x, y, z).ok_or(ChunkError::ArrayIndexOutOfBounds)? << 8 | lower),
            None => Ok(lower),
        }
    }

    pub fn get_block(&self, x: i32, y: i32, z: i32) -> i32 {
        self.try_get_block(x, y, z).expect("ArrayIndexOutOfBoundsException")
    }

    /// The first block that is not air in the column (local `x`, `z`) from local `y0` up to (not including) `y1`: `(y, id)`. Reads what
    /// [`Section::get_block`] reads, cell by cell upwards (SRV-MOB-MOVE: the collision scan skips the air cells of a column in one call).
    #[inline]
    pub fn first_block_in_column(&self, x: i32, z: i32, y0: i32, y1: i32) -> Option<(i32, i32)> {
        for y in y0..y1 {
            let id = self.get_block(x, y, z);
            if id != 0 {
                return Some((y, id));
            }
        }
        None
    }

    /// `setBlock`, including its random-ticking counter bookkeeping.
    pub fn set_block(&mut self, x: i32, y: i32, z: i32, id: i32) {
        assert!((0..4096).contains(&id), "ArrayIndexOutOfBoundsException: Block.BY_ID[{id}]");
        self.writes += 1;
        let old = self.get_block(x, y, z);
        let ticks = block::ticks_randomly;
        self.liquid += is_liquid_id(id) as i32 - is_liquid_id(old) as i32;
        if old == 0 && id != 0 {
            self.non_air += 1;
            if ticks(id) {
                self.random_ticking += 1;
            }
        } else if old != 0 && id == 0 {
            self.non_air -= 1;
            if ticks(old) {
                self.random_ticking -= 1;
            }
        } else if !ticks(old) || ticks(id) {
            if !ticks(old) && ticks(id) {
                self.random_ticking += 1;
            }
        } else {
            self.random_ticking -= 1;
        }
        self.blocks[(y << 8 | z << 4 | x) as usize] = (id & 0xFF) as u8;
        if id > 255 {
            let len = self.blocks.len() >> 1; // new ChunkNibbleStorage(blockIdsLower.length, 4)
            let add = self.add.get_or_insert_with(|| vec![0; len]);
            nibble_set(add, x, y, z, (id & 3840) >> 8);
        } else if let Some(add) = &mut self.add {
            nibble_set(add, x, y, z, 0);
        }
    }

    pub fn get_sky_light(&self, x: i32, y: i32, z: i32) -> i32 {
        self.sky_light.as_ref().expect("NullPointerException").get_at(nibble_index(x, y, z)).expect("ArrayIndexOutOfBoundsException")
    }

    pub fn set_sky_light(&mut self, x: i32, y: i32, z: i32, light: i32) {
        self.sky_light.as_mut().expect("NullPointerException").set_at(nibble_index(x, y, z), light);
    }

    pub fn get_block_light(&self, x: i32, y: i32, z: i32) -> i32 {
        self.block_light.get_at(nibble_index(x, y, z)).expect("ArrayIndexOutOfBoundsException")
    }

    pub fn get_metadata(&self, x: i32, y: i32, z: i32) -> i32 {
        self.data.get_at(nibble_index(x, y, z)).expect("ArrayIndexOutOfBoundsException")
    }

    pub fn set_metadata(&mut self, x: i32, y: i32, z: i32, metadata: i32) {
        self.writes += 1;
        self.data.set_at(nibble_index(x, y, z), metadata);
    }

    pub fn set_block_light(&mut self, x: i32, y: i32, z: i32, light: i32) {
        self.block_light.set_at(nibble_index(x, y, z), light);
    }

    /// `validateBlockCounters` for a section filled from outside (the client's chunk packets): the block counters are
    /// recounted; ids without a block are erased as vanilla does.
    pub fn recount_blocks(&mut self) {
        let _ = self.validate_block_counters(false);
    }

    /// [`Self::recount_blocks`] for a client that was sent the section by a server: every id the game has a block for is kept, the stonecutter included,
    /// whatever `bp_ext::blocks::set_keep_on_load` says. The server has already decided what exists; a client that has not yet heard the server's
    /// announcement (`MCRS|Ext` comes after the first chunks of a join) must not erase its stonecutters (they stayed invisible until a block update).
    pub fn recount_blocks_from_server(&mut self) {
        let _ = self.validate_block_counters(true);
    }

    /// `validateBlockCounters`: recounts, and **erases unregistered block ids** (vanilla data loss for ids without
    /// a block, e.g. from mods). Iterates x, then y, then z, like the original.
    fn validate_block_counters(&mut self, from_server: bool) -> Result<(), ChunkError> {
        self.writes += 1;
        self.non_air = 0;
        self.liquid = 0;
        self.random_ticking = 0;
        for x in 0..16 {
            for y in 0..16 {
                for z in 0..16 {
                    let id = self.try_get_block(x, y, z)?;
                    if id > 0 {
                        let props = if crate::fallback::oracle_vanilla() { block::registered(id) } else { block::by_id(id) };
                        match props.filter(|_| from_server || crate::bp_ext::blocks::survives_load(id)) {
                            None => {
                                self.blocks[(y << 8 | z << 4 | x) as usize] = 0;
                                if let Some(add) = &mut self.add {
                                    nibble_set(add, x, y, z, 0);
                                }
                            }
                            Some(b) => {
                                self.non_air += 1;
                                self.liquid += is_liquid_id(id) as i32;
                                if b.ticks_randomly {
                                    self.random_ticking += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

/// A pending block tick as `AnvilChunkStorage` writes it (`ScheduledTick`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TickEntry {
    pub block: i32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    /// Absolute world time.
    pub time: i64,
    pub priority: i32,
}

/// A `TileTicks` entry as stored (`t` relative to the world time at saving).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoredTick {
    pub block: i32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub delay: i32,
    pub priority: i32,
}

impl StoredTick {
    /// The absolute time `ServerWorld.loadScheduledTick` gives it: `delay + worldTime`, but only when `block > 0`
    /// (a tick for block 0 keeps time 0).
    pub fn world_time(&self, world_time: i64) -> i64 {
        if self.block > 0 { (self.delay as i64).wrapping_add(world_time) } else { 0 }
    }
}

/// A chunk's block entities (`WorldChunk.blockEntities`) with a version number of its key set (PERF-3, not vanilla): `stamp` is 0 for a
/// map nothing was ever put in or taken out of, and otherwise a number no other change of any map ever gets, so equal stamps mean the same
/// keys. The client's block-entity draw list is rebuilt when the stamps of the chunk map differ from the ones it was made from.
/// Reads go through `Deref` to the `JavaHashMap`; `insert` / `remove` / `clear` change the key set and take a new stamp.
/// `get_mut` hands out a value only (it must not replace a block entity by one of another kind: nothing does).
#[derive(Clone, Default)]
pub struct BlockEntityMap {
    map: JavaHashMap<BlockEntity, BlockPos>,
    stamp: u64,
}

static NEXT_STAMP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// RD80-MOVE: counts the spawner tags read (`display_serial` moves with each): with `block_entity_generation`, equal numbers at two moments mean no spawner's
/// display serial changed and no block entity came or went (the client's list of spawners to make displays for need not be looked at again).
static SPAWNER_READS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn spawner_read_generation() -> u64 {
    SPAWNER_READS.load(std::sync::atomic::Ordering::Relaxed)
}

/// RD80-1: a number that moves whenever any block-entity map in the process gets another key set (every `insert` / `remove` / `clear` takes a stamp from the same counter).
/// Equal numbers at two moments: no map changed its keys in between (the client's signatures of the block entities of its 26 000 chunks need no scan then).
pub fn block_entity_generation() -> u64 {
    NEXT_STAMP.load(std::sync::atomic::Ordering::Relaxed)
}

impl BlockEntityMap {
    /// The version of the key set (see the type).
    pub fn stamp(&self) -> u64 {
        self.stamp
    }

    fn touch(&mut self) {
        self.stamp = NEXT_STAMP.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn insert(&mut self, key: BlockPos, be: BlockEntity) -> Option<BlockEntity> {
        self.touch();
        self.map.insert(key, be)
    }

    pub fn remove(&mut self, key: &BlockPos) -> Option<BlockEntity> {
        self.touch();
        self.map.remove(key)
    }

    pub fn clear(&mut self) {
        self.touch();
        self.map.clear();
    }

    pub fn get_mut(&mut self, key: &BlockPos) -> Option<&mut BlockEntity> {
        self.map.get_mut(key)
    }
}

impl std::ops::Deref for BlockEntityMap {
    type Target = JavaHashMap<BlockEntity, BlockPos>;
    fn deref(&self) -> &Self::Target {
        &self.map
    }
}

impl std::fmt::Debug for BlockEntityMap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BlockEntityMap").field("len", &self.map.len()).field("stamp", &self.stamp).finish()
    }
}

/// `WorldChunk` (the data part).
#[derive(Clone, Debug)]
pub struct Chunk {
    pub x: i32,
    pub z: i32,
    pub sections: [Option<Box<Section>>; 16],
    /// Per-column biome ids, index `z << 4 | x`; 255 = not yet computed. Length as stored when loaded.
    pub biomes: Vec<u8>,
    /// Index `z << 4 | x`. Length as stored when loaded.
    pub height_map: Vec<i32>,
    pub precipitation_height: [i32; 256],
    pub lowest_height: i32,
    pub terrain_populated: bool,
    pub inhabited_time: i64,
    /// `WorldChunk.blockEntities`: a `HashMap<BlockPos, BlockEntity>` keyed by local coordinates; its iteration
    /// order is the order of the saved `TileEntities`.
    pub block_entities: BlockEntityMap,
    /// Stored block entities whose id the port does not read (none of the 19 ids vanilla 1.6.4 registers: a foreign
    /// or unknown id). Kept as stored, written after the port's own (see [`KeptBlockEntity`]).
    pub kept_block_entities: Vec<KeptBlockEntity>,
    /// `recheckGap[x + z * 16]` and `recheckGaps`: columns whose sky light is rechecked on the chunk's next tick near
    /// a player (`WorldChunk.lightGaps`). Not saved.
    pub recheck_gap: Vec<bool>,
    pub recheck_gaps: bool,
    /// `WorldChunk.nextBorderLightCheck` (4096: done; the Nether's generator resets it to 0). Not saved.
    pub next_border_light_check: i32,
    /// Not vanilla (the extension `server-relight`, `world/light_engine.rs`): the engine owns this chunk's light (its initial
    /// lighting ran). Unlit chunks are invisible to the engine. Not saved.
    pub light_lit: bool,
    /// Not vanilla (`server-relight`): the chunk was read from storage; its lit neighbours' border light is checked when it is lit.
    pub light_edge_check: bool,
    /// Not vanilla (CLIENT only, LOD-HIGH-PENDING): the high band of this column is expected (the core's top layer holds terrain, so a peak
    /// may go on over y 256) and has not arrived. The LOD cover mask waits while it is set. Set by [`Chunk::refresh_high_pending`]. Not saved.
    pub high_pending: bool,
    /// Not vanilla (extension `worldgen`, WG-A4): which world generation config (hash) and engine version made this chunk, saved as
    /// `MCRS.Gen`. `None` = no stamp = the vanilla config of engine version 1 (every chunk of a world that predates the extension).
    /// A chunk keeps its stamp for ever; it is never regenerated.
    pub gen_stamp: Option<GenStamp>,
    /// Not vanilla (extension `worldgen`, chunk blending WG-C2): the chunk was generated inside a blend zone next to chunks of another
    /// config, so its terrain is NOT the pure output of its stamp's config (saved as `Blended` in `MCRS.Gen`). Such a chunk is only
    /// approximated (from its blend summary) when a later config blends with it.
    pub gen_blended: bool,
    /// Not vanilla (extension `worldgen`, AUDIT-1115 #5a): the config version (its name hash) whose `deep` section makes this UNSTAMPED chunk's
    /// pristine Deep, pinned the first time the chunk is loaded in a world with stamps (the active version then), so a later pack swap never
    /// re-rolls the Deep under an old chunk. Saved as `MCRS.DeepCfg` (`{V: 1, Config}`); a stamped chunk never has one (its stamp is the pin).
    pub deep_cfg: Option<String>,
    /// Not vanilla (extension `worldgen`, WG-D2): the deep (y < 0) and high (y >= 256) bands of a world with taller / deeper bounds. `None`
    /// in a world with the vanilla bounds: every path is then the vanilla one. See `chunk_bands.rs` and [`Chunk::write_nbt`] (format v2).
    pub ext: Option<Box<ExtBands>>,
    /// Not vanilla (extension `worldgen`, WG-E1): the 3D biome cells, where a band biome replaces the column biome (saved as `MCRS.Biomes3D`).
    /// `None` = every cell is the column biome (always, without band rules).
    pub biome3d: Option<Box<crate::band_cells::BiomeCells>>,
    /// Not vanilla (`bp_dust_dots`): the redstone dust cells the player switched to a cross, as `y << 8 | local z << 4 | local x` (y signed). A cell
    /// is only a cross while a dust is there (`Chunk::cross_cells` drops the rest when saving). Saved as `MCRS.Cross` when not empty.
    pub dust_cross: Vec<i32>,
    /// Not vanilla (`bp_jukebox_automation`): the jukeboxes of this chunk whose song is running, as (`y << 8 | local z << 4 | local x`, the world time it
    /// ends at). The world rebuilds its `jukebox_play` from it when the chunk loads. Saved as `MCRS.Jukebox` (`{V: 1, Songs: [{P, End}]}`) when not empty.
    pub jukebox_songs: Vec<(i32, i64)>,
    /// Not vanilla (HZ-1, the client's mesh-ahead check): the revision of this column in the world's chunk map. `ChunkLookup` gives a chunk a
    /// number nobody else has when it enters the map and bumps it on every `get_mut` (the only way to write a chunk in the map), so two
    /// reads of one chunk that show the same revision saw the same blocks, metadata, light, height map and biomes. Not saved, not compared.
    pub rev: u64,
    /// `WorldChunk.dirty`: the chunk changed since it was last saved (set where vanilla sets it: a block or metadata write, light, the height
    /// map, `populateChunk`, `World.notifyBlockEntityChanged`; cleared by a save). A chunk that never was stored starts dirty; one read from
    /// storage starts clean. `ServerChunkCache.save` writes a chunk only when [`Chunk::should_save`].
    pub dirty: bool,
    /// `WorldChunk.lastSaveHadEntities`: set by `addEntity`, by a load that read an entity, and by a save that wrote one.
    pub last_save_had_entities: bool,
    /// `WorldChunk.lastSaveTime`: the world time of the last save, or of the load from storage (0 for a generated chunk).
    pub last_save_time: i64,
}

pub use mc_worldgen_config::GenStamp;

/// `MCRS.Cross` (`bp_dust_dots`): an int array of [`Chunk::dust_cross`] cells.
const DUST_CROSS_KEY: &str = "MCRS.Cross";
/// `MCRS.Jukebox` (`bp_jukebox_automation`): `{V: 1, Songs: [{P: <packed cell>, End: <world time>}]}` of [`Chunk::jukebox_songs`].
const JUKEBOX_KEY: &str = "MCRS.Jukebox";

/// `MCRS.Gaps` / `MCRS.LowestHeight`: the light-gap flags (a byte array of 256) and `lowestHeight` of a chunk of a freshly created
/// single-player world. The create path generates the world in memory, saves it and the integrated server loads the folder; a
/// vanilla first session keeps the generated chunks in memory (with their flags) instead. Read when present, written only by
/// [`Chunk::write_nbt_first_session`]; the server's own saves never write them (vanilla loses them when a chunk is saved).
const GAPS_KEY: &str = "MCRS.Gaps";
const LOWEST_HEIGHT_KEY: &str = "MCRS.LowestHeight";

/// The key of the generation stamp compound.
const GEN_STAMP_KEY: &str = "MCRS.Gen";
/// `MCRS.DeepCfg`: `{V: 1, Config: <16 hex digits>}` ([`Chunk::deep_cfg`]). A record of a version this game does not know reads as none.
const DEEP_CFG_KEY: &str = "MCRS.DeepCfg";

/// Chunk format of this game (WG-D2). A record without `MCRS.Format` is format 1 (the vanilla Anvil shape, every chunk saved before).
/// Format 2 adds, next to the unchanged vanilla-shaped data: `MCRS.Format`, `MCRS.Bands` (`MinY`, `MaxY`), `MCRS.Heights` (256 big-endian
/// u16, height minus `MinY`), and a zlib-compressed NBT blob per band that has something to store: `MCRS.Deep`, `MCRS.High`, each
/// `{Sections: [vanilla section compounds, Y = signed section index], TileEntities: [...]}`.
pub const FORMAT_VERSION: i32 = 2;
pub(crate) const FORMAT_KEY: &str = "MCRS.Format";

/// `MCRS.Gen`: `{Config: <16 hex digits>, Engine: <int>}`.
fn gen_stamp_nbt(stamp: &GenStamp, blended: bool) -> NbtCompound {
    let mut c = NbtCompound::new();
    if blended {
        c.put("Blended", Nbt::Int(1));
    }
    c.put("Config", Nbt::String(mc_jvm::JString::from(stamp.config.as_str())));
    c.put("Engine", Nbt::Int(stamp.engine as i32));
    c
}

/// The stamp of a `Level` compound; a missing or malformed one is no stamp (a chunk must never fail to load over it).
fn gen_stamp_from_nbt(nbt: &NbtCompound) -> Option<GenStamp> {
    let c = nbt.get_compound(GEN_STAMP_KEY)?;
    let config = c.get_string("Config")?.to_string();
    let engine = c.get_int("Engine")?;
    (engine >= 1 && !config.is_empty()).then_some(GenStamp { config, engine: engine as u32 })
}

/// A block entity the chunk loaded with an id the port does not read: its compound verbatim, and its absolute position
/// (`x`, `y`, `z` as stored; 0 for a missing key, `getInteger`). Inert: never ticked, never sent, never matched to a
/// block. It leaves when the port removes a block entity at its position (`World.removeBlockEntity` reaches
/// `WorldChunk.removeBlockEntityAt`, the vanilla path of `BlockWithBlockEntity.onRemoved`), or when the port stores a
/// block entity there (vanilla's `blockEntities.put` replaces it).
#[derive(Clone, Debug)]
pub struct KeptBlockEntity {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub nbt: NbtCompound,
}

/// `BlockPos` (local coordinates as a chunk's block-entity key): `hashCode() = x * 8976890 + y * 981131 + z`, not
/// `Comparable`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl JavaKey for BlockPos {
    fn hash_code(&self) -> i32 {
        self.x.wrapping_mul(8976890).wrapping_add(self.y.wrapping_mul(981131)).wrapping_add(self.z)
    }
    fn java_equals(&self, other: &Self) -> bool {
        self == other
    }
    fn compare_to(&self, _other: &Self) -> Option<std::cmp::Ordering> {
        None
    }
}

impl Chunk {
    /// Slice M0 (`MC_MEMSTAT`): the heap bytes the chunk owns beyond its own struct (the sections, the per-column vectors; block entities by count).
    pub fn heap_bytes(&self) -> usize {
        self.sections.iter().flatten().map(|s| s.heap_bytes()).sum::<usize>()
            + self.biomes.capacity()
            + self.height_map.capacity() * 4
            + self.recheck_gap.capacity()
            + self.block_entities.len() * 200
    }

    /// `WorldChunk.addBlockEntity` -> `setBlockEntityAt` for a chunk that is not loaded yet: the entity is stored only
    /// if the block there has a block entity (an existing one is marked removed). Positions outside the chunk (vanilla
    /// indexes out of its arrays or stores them at odd places) are not ported.
    pub fn add_block_entity(&mut self, be: BlockEntity, x: i32, y: i32, z: i32) -> Result<(), ChunkError> {
        let (lx, lz) = (x.wrapping_sub(self.x.wrapping_mul(16)), z.wrapping_sub(self.z.wrapping_mul(16)));
        if !(0..16).contains(&lx) || !(0..16).contains(&lz) || !(self.bounds().contains_y(y)) {
            return Err(ChunkError::EntitiesNotPorted);
        }
        let id = self.get_block(lx, y, lz);
        if id != 0 && block::by_id(id).is_some_and(|b| b.has_block_entity) {
            let key = BlockPos { x: lx, y, z: lz };
            if let Some(BlockEntity::Piston(old)) = self.block_entities.get(&key) {
                old.lock().unwrap().removed = true;
            }
            if let BlockEntity::Piston(m) = &be {
                let mut b = m.lock().unwrap();
                b.x = x;
                b.y = y;
                b.z = z;
                b.has_world = true;
                b.removed = false;
            }
            self.block_entities.insert(key, be);
        } else if id != 0 && !crate::fallback::oracle_vanilla() && crate::fallback::is_placeholder_block(id) {
            // F2: a block entity of a block this build lacks (a newer build's barrel holding a `Chest`): kept, not dropped with its contents; written back as it was
            let mut be = be;
            self.forget_kept_block_entity(x, y, z);
            self.kept_block_entities.push(KeptBlockEntity { x, y, z, nbt: be.write_nbt(x, y, z) });
        }
        Ok(())
    }

    /// A block entity stored at (x, y, z) (absolute): the kept one there, if any, is replaced (vanilla's map `put`).
    pub fn forget_kept_block_entity(&mut self, x: i32, y: i32, z: i32) {
        self.kept_block_entities.retain(|k| !(k.x == x && k.y == y && k.z == z));
    }

    /// `new WorldChunk(world, chunkX, chunkZ)`.
    pub fn empty(x: i32, z: i32) -> Self {
        Self {
            x,
            z,
            sections: Default::default(),
            biomes: vec![255; 256],
            height_map: vec![0; 256],
            precipitation_height: [-999; 256],
            lowest_height: 0,
            terrain_populated: false,
            inhabited_time: 0,
            block_entities: BlockEntityMap::default(),
            kept_block_entities: Vec::new(),
            recheck_gap: vec![false; 256],
            recheck_gaps: false,
            next_border_light_check: 4096,
            light_lit: false,
            light_edge_check: false,
            high_pending: false,
            gen_stamp: None,
            gen_blended: false,
            deep_cfg: None,
            ext: None,
            biome3d: None,
            dust_cross: Vec::new(),
            jukebox_songs: Vec::new(),
            rev: 0,
            dirty: true,
            last_save_had_entities: false,
            last_save_time: 0,
        }
    }

    /// `WorldChunk.markDirty`.
    #[inline]
    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    /// `WorldChunk.shouldSave(true)` (every save the server makes passes `saveEntities` true): a chunk with entities at its last save is
    /// written again once the time moved on, a dirty chunk always. A chunk of a world with bands follows the same rule: the writes that change
    /// what is stored of a band (blocks, tiles, dormant entities / ticks, wake / sleep) mark the chunk dirty (`ext_mut`, `mark_dirty`).
    pub fn should_save(&self, world_time: i64) -> bool {
        (self.last_save_had_entities && world_time != self.last_save_time) || self.dirty
    }

    /// The band container for a write that changes what is stored of the chunk: the chunk counts as modified. (Not for light or bookkeeping
    /// writes: those go through `ext` directly.)
    #[inline]
    pub fn ext_mut(&mut self) -> Option<&mut ExtBands> {
        self.dirty = true;
        self.ext.as_deref_mut()
    }

    /// `ServerChunkCache.saveChunk` + `AnvilChunkStorage.writeChunkToNbt`: the save happened at `world_time`; `wrote_entities`: it wrote one.
    pub fn saved(&mut self, world_time: i64, wrote_entities: bool) {
        self.last_save_time = world_time;
        self.last_save_had_entities = wrote_entities;
        self.dirty = false;
    }

    /// Bumps the revision (HZ-1): for a write that did not come through `ChunkLookup::get_mut` (a chunk held outside the world's map).
    pub fn touch(&mut self) {
        self.rev = self.rev.wrapping_add(1);
    }

    /// `new WorldChunk(world, blocks, chunkX, chunkZ)`: blocks indexed `x << 11 | z << 7 | y`, height `len / 256`.
    /// The bytes are unsigned ids (0..=255): the 1.6.4 ids 128..=158 and the backport ids are real blocks of the generator's
    /// config (the original's `BY_ID[negative]` crash is a vanilla generator that never makes them, so it cannot be reached here).
    pub fn from_blocks(blocks: &[u8], x: i32, z: i32, has_sky_light: bool) -> Self {
        let mut c = Self::empty(x, z);
        let height = (blocks.len() / 256) as i32;
        for bx in 0..16 {
            for bz in 0..16 {
                for y in 0..height {
                    let id = blocks[(bx << 11 | bz << 7 | y) as usize] as i32;
                    if id != 0 {
                        let s = c.sections[(y >> 4) as usize]
                            .get_or_insert_with(|| Box::new(Section::new((y >> 4) << 4, has_sky_light)));
                        s.set_block(bx, y & 15, bz, id);
                    }
                }
            }
        }
        c
    }

    /// [`Chunk::from_blocks`] for the raw chunk of a tall column (WG-D7, `OverworldGenerator::generate` with `terrain.max_height` above
    /// 128): the array is `x * 16 * H + z * H + y` with `H = blocks.len() / 256` (a multiple of 16, at most 512). The part from y 256 up goes
    /// into the high band, which the chunk then has (a chunk of a world with bands gets the world's bounds when it is inserted).
    pub fn from_tall_blocks(blocks: &[u8], x: i32, z: i32, has_sky_light: bool) -> Self {
        let mut c = Self::empty(x, z);
        let height = (blocks.len() / 256) as i32;
        if height > 256 {
            c.ext = Some(Box::new(ExtBands::new(WorldBounds { min_y: 0, max_y: (height + 15) / 16 * 16 })));
        }
        for bx in 0..16 {
            for bz in 0..16 {
                let col = &blocks[((bx * 16 + bz) * height) as usize..][..height as usize];
                // (only up to the highest block: a tall column is mostly air)
                let used = last_nonzero(col).map_or(0, |p| p + 1);
                for (y, &raw) in col[..used].iter().enumerate() {
                    let y = y as i32;
                    let id = raw as i32;
                    if id == 0 {
                        continue;
                    }
                    if y >= 256 {
                        let s = c.ext.as_mut().and_then(|e| e.section_or_create(y >> 4, has_sky_light)).expect("the high band covers the raw chunk");
                        s.set_block(bx, y & 15, bz, id);
                    } else {
                        let s = c.sections[(y >> 4) as usize]
                            .get_or_insert_with(|| Box::new(Section::new((y >> 4) << 4, has_sky_light)));
                        s.set_block(bx, y & 15, bz, id);
                    }
                }
            }
        }
        c
    }

    /// `FlatChunkGenerator.getChunk` up to the biome bytes: all 16 sections made, every block of the 256 layers set (air
    /// included) with its metadata; no height map yet.
    pub fn from_flat_layers(blocks: &[u8; 256], metadata: &[u8; 256], x: i32, z: i32, has_sky_light: bool) -> Self {
        let mut c = Self::empty(x, z);
        for y in 0..256i32 {
            let s = c.sections[(y >> 4) as usize].get_or_insert_with(|| Box::new(Section::new(y, has_sky_light)));
            for bx in 0..16 {
                for bz in 0..16 {
                    s.set_block(bx, y & 15, bz, blocks[y as usize] as i32);
                    s.set_metadata(bx, y & 15, bz, metadata[y as usize] as i32);
                }
            }
        }
        c
    }

    /// `bp_dust_dots`: the packed form of a cell in [`Chunk::dust_cross`].
    fn cross_key(x: i32, y: i32, z: i32) -> i32 {
        (y << 8) | ((z & 15) << 4) | (x & 15)
    }

    /// Whether the redstone dust cell at local (x, z) and world y was switched to a cross (the block there is not looked at).
    pub fn is_cross(&self, x: i32, y: i32, z: i32) -> bool {
        !self.dust_cross.is_empty() && self.dust_cross.contains(&Self::cross_key(x, y, z))
    }

    /// Marks or clears the cross cell; whether the set changed.
    pub fn set_cross(&mut self, x: i32, y: i32, z: i32, cross: bool) -> bool {
        let k = Self::cross_key(x, y, z);
        match (self.dust_cross.iter().position(|&c| c == k), cross) {
            (None, true) => {
                self.dust_cross.push(k);
                self.dirty = true;
                true
            }
            (Some(i), false) => {
                self.dust_cross.remove(i);
                self.dirty = true;
                true
            }
            _ => false,
        }
    }

    /// `bp_jukebox_automation`: the song of the jukebox at local (x, z) and world y runs until `end` (None: it stopped); whether the set changed.
    pub fn set_jukebox_song(&mut self, x: i32, y: i32, z: i32, end: Option<i64>) -> bool {
        let k = Self::cross_key(x, y, z);
        let at = self.jukebox_songs.iter().position(|&(c, _)| c == k);
        match (at, end) {
            (None, Some(e)) => self.jukebox_songs.push((k, e)),
            (Some(i), Some(e)) if self.jukebox_songs[i].1 != e => self.jukebox_songs[i].1 = e,
            (Some(i), None) => {
                self.jukebox_songs.remove(i);
            }
            _ => return false,
        }
        self.dirty = true;
        true
    }

    /// The songs [`Chunk::jukebox_songs`] keeps as (local x, y, local z, end time).
    pub fn jukebox_song_cells(&self) -> Vec<(i32, i32, i32, i64)> {
        self.jukebox_songs.iter().map(|&(k, e)| (k & 15, k >> 8, (k >> 4) & 15, e)).collect()
    }

    /// The songs saved: only where a jukebox still is.
    fn jukebox_songs_saved(&self) -> NbtList {
        let mut l = NbtList::new();
        for &(k, end) in &self.jukebox_songs {
            if self.get_block(k & 15, k >> 8, (k >> 4) & 15) == 84 {
                let mut c = NbtCompound::new();
                c.put("P", Nbt::Int(k));
                c.put("End", Nbt::Long(end));
                l.add(Nbt::Compound(c));
            }
        }
        l
    }

    /// The cross cells as (local x, y, local z).
    pub fn cross_positions(&self) -> Vec<(i32, i32, i32)> {
        self.dust_cross.iter().map(|&k| (k & 15, k >> 8, (k >> 4) & 15)).collect()
    }

    /// The cells [`Chunk::dust_cross`] keeps for saving: only where a redstone dust still is (a cell whose block went while the switch was off is
    /// dropped here).
    fn cross_cells(&self) -> Vec<i32> {
        self.dust_cross.iter().copied().filter(|&k| self.get_block(k & 15, k >> 8, (k >> 4) & 15) == 55).collect()
    }

    /// The block at local (x, z) and world y. The core band (0..256) is the old fast path; y outside it reads the extension bands (air outside
    /// the world's bounds, in a band nobody loaded yet, and in a world without bands).
    #[inline]
    pub fn get_block(&self, x: i32, y: i32, z: i32) -> i32 {
        if (y as u32) < 256 {
            return self.sections[(y >> 4) as usize].as_ref().map_or(0, |s| s.get_block(x, y & 15, z));
        }
        self.get_block_ext(x, y, z)
    }

    #[inline(never)]
    fn get_block_ext(&self, x: i32, y: i32, z: i32) -> i32 {
        self.ext.as_ref().and_then(|e| e.section(y >> 4)).map_or(0, |s| s.get_block(x, y & 15, z))
    }

    #[inline]
    pub fn get_metadata(&self, x: i32, y: i32, z: i32) -> i32 {
        if (y as u32) < 256 {
            return self.sections[(y >> 4) as usize].as_ref().map_or(0, |s| s.get_metadata(x, y & 15, z));
        }
        self.get_metadata_ext(x, y, z)
    }

    /// WG-SURF2: the block metadata of a raw chunk's meta plane (one nibble per block, the raw array's index `(x * 16 + z) * H + y`). Air and
    /// fluids keep none (a carver may have replaced the block the nibble was made for).
    pub(crate) fn apply_gen_meta(&mut self, blocks: &[u8], plane: &[u8]) {
        let height = blocks.len() / 256;
        for (i, &pair) in plane.iter().enumerate() {
            if pair == 0 {
                continue;
            }
            for half in 0..2 {
                let m = (pair >> (half * 4)) & 15;
                let idx = i * 2 + half;
                if m == 0 || idx >= blocks.len() || matches!(blocks[idx], 0 | 8..=11) {
                    continue;
                }
                let (x, z, y) = ((idx / height / 16) as i32, (idx / height % 16) as i32, (idx % height) as i32);
                let section = if y < 256 { self.sections[(y >> 4) as usize].as_deref_mut() } else { self.ext.as_mut().and_then(|e| e.section_mut(y >> 4)) };
                if let Some(s) = section {
                    s.set_metadata(x, y & 15, z, m as i32);
                }
            }
        }
    }

    #[inline(never)]
    fn get_metadata_ext(&self, x: i32, y: i32, z: i32) -> i32 {
        self.ext.as_ref().and_then(|e| e.section(y >> 4)).map_or(0, |s| s.get_metadata(x, y & 15, z))
    }

    /// The world bounds this chunk covers (vanilla when it has no bands).
    #[inline]
    pub fn bounds(&self) -> WorldBounds {
        self.ext.as_ref().map_or(WorldBounds::VANILLA, |e| e.bounds)
    }

    /// The chunk is in a world with bounds `b`: it gets bands (empty, 250 bytes) when `b` is not vanilla; an existing ones are widened to
    /// cover `b` and never narrowed (a v2 chunk keeps what it stored). Vanilla bounds change nothing.
    pub fn adopt_bounds(&mut self, b: WorldBounds) {
        // (WG-E1: the cells were evaluated for the deepest world; a world keeps the ones inside its bounds)
        if let Some(cells) = self.biome3d.as_mut() {
            cells.retain_bounds(b.min_y, b.max_y);
            if cells.is_empty() {
                self.biome3d = None;
            }
        }
        if b.is_vanilla() {
            return;
        }
        match &mut self.ext {
            None => self.ext = Some(Box::new(ExtBands::new(b))),
            Some(e) => e.widen(b),
        }
    }

    /// The section holding block y (core array or band), if it exists in memory.
    #[inline]
    pub fn section_at(&self, y: i32) -> Option<&Section> {
        if (y as u32) < 256 {
            return self.sections[(y >> 4) as usize].as_deref();
        }
        self.ext.as_ref().and_then(|e| e.section(y >> 4))
    }

    /// [`Chunk::section_at_mut`] for a light write: a deep-band section is NOT marked changed (its light is computed when the band loads).
    #[inline]
    pub fn section_at_light_mut(&mut self, y: i32) -> Option<&mut Section> {
        // (a core or high-band section of a chunk with bands is stored with its light, so a light write changes what is stored: the
        // vanilla `setLight` marks the chunk too; a deep section's light is computed at load)
        if y >= 0 && self.ext.is_some() {
            self.dirty = true;
        }
        if (y as u32) < 256 {
            return self.sections[(y >> 4) as usize].as_deref_mut();
        }
        self.ext.as_mut().and_then(|e| e.section_light_mut(y >> 4))
    }

    /// [`Chunk::section_at`] for writing. A deep-band section handed out counts as changed (it is stored from then on).
    #[inline]
    pub fn section_at_mut(&mut self, y: i32) -> Option<&mut Section> {
        if (y as u32) < 256 {
            return self.sections[(y >> 4) as usize].as_deref_mut();
        }
        self.ext.as_mut().and_then(|e| e.section_mut(y >> 4))
    }

    /// Raw `setBlock` + metadata for any y inside the bounds: the section is created when the block is not air (an air write into a missing
    /// section changes nothing), the section's counters are kept, nothing else is (no light, no height map, no block entity). False when
    /// nothing was written: y outside the bounds, or in a corrupt band.
    pub fn set_block(&mut self, x: i32, y: i32, z: i32, id: i32, metadata: i32, has_sky_light: bool) -> bool {
        // (the vanilla writers set `dirty` where they call this; the extensions that write a loaded chunk through it need it too)
        self.dirty = true;
        if (y as u32) < 256 {
            let slot = &mut self.sections[(y >> 4) as usize];
            if slot.is_none() {
                if id == 0 {
                    return false;
                }
                *slot = Some(Box::new(Section::new((y >> 4) << 4, has_sky_light)));
            }
            let s = slot.as_mut().unwrap();
            s.set_block(x, y & 15, z, id);
            s.set_metadata(x, y & 15, z, metadata);
            return true;
        }
        let Some(e) = self.ext.as_mut() else { return false };
        if !e.bounds.contains_y(y) {
            return false;
        }
        if id == 0 && e.section(y >> 4).is_none() && Band::of_y(y) == Some(Band::High) {
            return false;
        }
        let Some(s) = e.section_or_create(y >> 4, has_sky_light) else { return false };
        s.set_block(x, y & 15, z, id);
        s.set_metadata(x, y & 15, z, metadata);
        true
    }

    /// `getHeight(localX, localZ)`.
    pub fn get_height(&self, x: i32, z: i32) -> i32 {
        self.height_map[(z << 4 | x) as usize]
    }

    /// `hasSkyAccessAt`: at or above the height map.
    pub fn has_sky_access_at(&self, x: i32, y: i32, z: i32) -> bool {
        y >= self.height_map[(z << 4 | x) as usize]
    }

    /// `getHighestSectionOffset`.
    pub fn highest_section_offset(&self) -> i32 {
        self.sections.iter().rev().flatten().next().map_or(0, |s| s.offset_y)
    }

    /// `populateHeightMap`: height map, lowest height and the initial straight-down sky light; every column is
    /// marked for a light-gap recheck.
    pub fn populate_height_map(&mut self, has_sky_light: bool) {
        if self.ext.is_some() {
            return self.populate_height_map_ext(has_sky_light, true);
        }
        let top = self.highest_section_offset();
        self.lowest_height = i32::MAX;
        for x in 0..16 {
            for z in 0..16 {
                self.precipitation_height[(x + (z << 4)) as usize] = -999;
                let mut y = top + 16 - 1;
                while y > 0 {
                    if block::opacity(self.get_block(x, y - 1, z)) != 0 {
                        self.height_map[(z << 4 | x) as usize] = y;
                        if y < self.lowest_height {
                            self.lowest_height = y;
                        }
                        break;
                    }
                    y -= 1;
                }
                if has_sky_light {
                    let mut light = 15;
                    let mut y = top + 16 - 1;
                    loop {
                        light -= block::opacity(self.get_block(x, y, z));
                        if light > 0 {
                            if let Some(s) = &mut self.sections[(y >> 4) as usize] {
                                s.set_sky_light(x, y & 15, z, light);
                            }
                        }
                        y -= 1;
                        if y <= 0 || light <= 0 {
                            break;
                        }
                    }
                }
            }
        }
        self.recheck_gap.iter_mut().for_each(|g| *g = true);
        self.recheck_gaps = true;
        self.dirty = true;
    }

    /// [`Chunk::populate_height_map`] without its sky light (the extension `server-relight`: the engine relights the columns whose
    /// height changed). Heights, lowest height and precipitation heights as vanilla.
    pub fn populate_heights_only(&mut self) {
        if self.ext.is_some() {
            return self.populate_height_map_ext(false, false);
        }
        let top = self.highest_section_offset();
        self.lowest_height = i32::MAX;
        for x in 0..16 {
            for z in 0..16 {
                self.precipitation_height[(x + (z << 4)) as usize] = -999;
                let mut y = top + 16 - 1;
                while y > 0 {
                    if block::opacity(self.get_block(x, y - 1, z)) != 0 {
                        self.height_map[(z << 4 | x) as usize] = y;
                        if y < self.lowest_height {
                            self.lowest_height = y;
                        }
                        break;
                    }
                    y -= 1;
                }
            }
        }
        self.recheck_gap.iter_mut().for_each(|g| *g = true);
        self.recheck_gaps = true;
        self.dirty = true;
    }

    /// The height map of column (lx, lz) after block `id` was written at `y` (bands, WG-D2; the core band's writes go through the world's
    /// `updateHeightMap`, which also relights): an opaque block at or above the height raises it; removing the block under the height lowers
    /// it to the next opaque block (down to the bottom of the world); the column is marked for a light-gap recheck.
    pub fn update_column_height_after_write(&mut self, lx: i32, y: i32, lz: i32, id: i32) {
        let col = (lz << 4 | lx) as usize;
        let old = self.height_map[col];
        if block::opacity(id & 4095) > 0 {
            if y >= old {
                self.height_map[col] = y + 1;
            } else if old == 0 && y < 0 && (y + 1..0).all(|yy| block::opacity(self.get_block(lx, yy, lz)) == 0) {
                // (0 is also "no opaque block at all": the first opaque block of such a column, in the Deep, is the top of it)
                self.height_map[col] = y + 1;
            }
        } else if y == old - 1 {
            let lo = self.bounds().min_y;
            let mut h = y;
            while h > lo && block::opacity(self.get_block(lx, h - 1, lz)) == 0 {
                h -= 1;
            }
            // (nothing opaque down to the bottom: 0, as the vanilla walk ends)
            self.height_map[col] = if h == lo { 0 } else { h };
        }
        if self.height_map[col] < self.lowest_height {
            self.lowest_height = self.height_map[col];
        }
        self.recheck_gap[col] = true;
        self.recheck_gaps = true;
    }

    /// `offset_y` of the highest section in memory in any band (a light-only section counts; `highest_offset_all` only counts non-empty
    /// high ones). The scan bound of the light engine's border checks.
    pub(crate) fn highest_in_memory_offset(&self) -> i32 {
        let core = self.highest_section_offset();
        self.ext.as_ref().and_then(|e| e.sections().filter(|&(sy, _)| sy >= 16).map(|(sy, _)| sy << 4).max()).map_or(core, |h| h.max(core))
    }

    /// `offset_y` of the highest section in any band (in a tall world the high band's, where a mountain reaches over y 256; `highest_section_offset`
    /// sees the core band only).
    pub fn highest_offset_all(&self) -> i32 {
        let core = self.highest_section_offset();
        self.ext.as_ref().and_then(|e| e.highest_high_offset()).map_or(core, |h| h.max(core))
    }

    /// LOD-HIGH-PENDING: is a high band expected for this column and not here yet? True in a world with bands when no high section is in memory
    /// (not even a light-only one: the server sends those only where its window passed) and the core's top layer (y 255) holds a block: terrain
    /// that reaches the core's ceiling goes on above it. A column whose terrain ends under y 255 has nothing coming, so nothing is waited for.
    /// (A plateau exactly at y 255 with an empty band over it would wait for ever: the server sends it an empty open-sky section as the
    /// "nothing above" marker, see [`Chunk::high_band_bare`].)
    pub fn high_band_expected(&self) -> bool {
        let Some(ext) = self.ext.as_ref() else { return false };
        if ext.sections().any(|(sy, _)| sy >= 16) {
            return false;
        }
        (0..16).any(|x| (0..16).any(|z| self.get_block(x, 255, z) != 0))
    }

    /// Server side of LOD-HIGH-PENDING: the core's top layer (y 255) holds a block and the high band holds nothing a client would be sent (no
    /// section with blocks or light). Such a column (a plateau at the ceiling) has no high band coming, so the server sends the client an open-sky
    /// air section at 256 as the "nothing above" marker (`proto2_net`); without it the client waits for the band for ever.
    pub fn high_band_bare(&self) -> bool {
        let Some(ext) = self.ext.as_ref() else { return false };
        if ext.sections().any(|(sy, s)| sy >= 16 && (!s.is_empty() || s.carries_light(sy))) {
            return false;
        }
        (0..16).any(|x| (0..16).any(|z| self.get_block(x, 255, z) != 0))
    }

    /// Sets [`Chunk::high_pending`] from what the chunk holds now (the client calls it after each packet that changes the bands or the core).
    pub fn refresh_high_pending(&mut self) {
        self.high_pending = self.high_band_expected();
    }

    /// [`Chunk::populate_height_map`] for a chunk with bands: the same walk, from the top of the highest band down to the bottom of the
    /// world, over [`Chunk::get_block`]. Bands nobody parsed yet are parsed first (a height map made without them would be wrong). The
    /// result for a chunk whose bands are empty equals the vanilla one (the first opaque block below the core band's bedrock is never reached).
    fn populate_height_map_ext(&mut self, has_sky_light: bool, sky: bool) {
        let _ = self.ensure_all_bands(has_sky_light);
        let top = self.highest_offset_all();
        let lo = self.bounds().min_y;
        self.lowest_height = i32::MAX;
        for x in 0..16 {
            for z in 0..16 {
                self.precipitation_height[(x + (z << 4)) as usize] = -999;
                let mut y = top + 16 - 1;
                while y > lo {
                    if block::opacity(self.get_block(x, y - 1, z)) != 0 {
                        self.height_map[(z << 4 | x) as usize] = y;
                        if y < self.lowest_height {
                            self.lowest_height = y;
                        }
                        break;
                    }
                    y -= 1;
                }
                if sky && has_sky_light {
                    let mut light = 15;
                    let mut y = top + 16 - 1;
                    loop {
                        light -= block::opacity(self.get_block(x, y, z));
                        if light > 0 {
                            if let Some(s) = self.section_at_mut(y) {
                                s.set_sky_light(x, y & 15, z, light);
                            }
                        }
                        y -= 1;
                        if y <= lo || light <= 0 {
                            break;
                        }
                    }
                }
            }
        }
        self.recheck_gap.iter_mut().for_each(|g| *g = true);
        self.recheck_gaps = true;
        self.dirty = true;
    }

    /// [`Chunk::write_nbt`] for the chunk of a world that was just created in memory: the light-gap flags and `lowestHeight` go along
    /// (`MCRS.Gaps`, `MCRS.LowestHeight`; see [`GAPS_KEY`]), so the first session that opens the folder sees the chunk as vanilla's
    /// in-memory one.
    pub fn write_nbt_first_session(&self, world_time: i64, has_sky_light: bool, world_ticks: &[TickEntry]) -> NbtCompound {
        let mut nbt = self.write_nbt(world_time, has_sky_light, world_ticks);
        if self.recheck_gaps {
            nbt.put(GAPS_KEY, Nbt::ByteArray(self.recheck_gap.iter().map(|&g| g as u8).collect()));
        }
        nbt.put(LOWEST_HEIGHT_KEY, Nbt::Int(self.lowest_height));
        nbt
    }

    /// `AnvilChunkStorage.writeChunkToNbt` into a new `Level` compound.
    ///
    /// `world_ticks` are all of the world's pending ticks in the order `ServerWorld.getScheduledTicks` visits them
    /// (the ordered set, then the current-tick list); those with x in `[chunkX*16 - 2, chunkX*16 + 16)` and the same
    /// for z (the original's asymmetric margin) are written. No match: no `TileTicks` tag at all.
    pub fn write_nbt(&self, world_time: i64, has_sky_light: bool, world_ticks: &[TickEntry]) -> NbtCompound {
        self.write_nbt_banded(world_time, has_sky_light, world_ticks, &[LiveBand::default(), LiveBand::default()])
    }

    /// [`Chunk::write_nbt`] for a chunk of an extended world: `live` is, per band (`Band::index`), the entities and ticks the world holds for
    /// a band that is awake; they are stored in the band's blob (WG-D4), never in the vanilla-shaped lists. `world_ticks` are the core band's.
    pub fn write_nbt_banded(&self, world_time: i64, has_sky_light: bool, world_ticks: &[TickEntry], live: &[LiveBand; 2]) -> NbtCompound {
        let mut nbt = NbtCompound::with_expected(11);
        // format v2 (WG-D2): only a chunk whose bands have something to store; every other chunk is written exactly as v1
        let v2 = self.ext.as_deref().filter(|e| e.has_content() || live.iter().any(|l| !l.is_empty()));
        nbt.put_key(crate::nbt_key!("xPos"), Nbt::Int(self.x));
        nbt.put_key(crate::nbt_key!("zPos"), Nbt::Int(self.z));
        nbt.put_key(crate::nbt_key!("LastUpdate"), Nbt::Long(world_time));
        // (v2: the vanilla-shaped height map is clamped to 0..=256; the real heights are in MCRS.Heights)
        nbt.put_key(
            crate::nbt_key!("HeightMap"),
            Nbt::IntArray(if v2.is_some() { self.height_map.iter().map(|&h| h.clamp(0, 256)).collect() } else { self.height_map.clone() }),
        );
        nbt.put_key(crate::nbt_key!("TerrainPopulated"), Nbt::Byte(self.terrain_populated as i8));
        nbt.put_key(crate::nbt_key!("InhabitedTime"), Nbt::Long(self.inhabited_time));
        let mut sections = NbtList::new();
        for s in self.sections.iter().flatten() {
            sections.add(Nbt::Compound(section_to_nbt(s, has_sky_light)));
        }
        nbt.put_key(crate::nbt_key!("Sections"), Nbt::List(sections));
        nbt.put_key(crate::nbt_key!("Biomes"), Nbt::ByteArray(self.biomes.clone()));
        if let Some(stamp) = &self.gen_stamp {
            nbt.put(GEN_STAMP_KEY, Nbt::Compound(gen_stamp_nbt(stamp, self.gen_blended)));
        }
        if let Some(cfg) = &self.deep_cfg {
            let mut d = NbtCompound::new();
            d.put("V", Nbt::Int(1));
            d.put("Config", Nbt::String(mc_jvm::JString::from(cfg.as_str())));
            nbt.put(DEEP_CFG_KEY, Nbt::Compound(d));
        }
        if let Some(cells) = &self.biome3d {
            nbt.put(crate::band_cells::CELLS_KEY, Nbt::List(cells.to_nbt()));
        }
        let cross = self.cross_cells();
        if !cross.is_empty() {
            nbt.put(DUST_CROSS_KEY, Nbt::IntArray(cross));
        }
        let songs = self.jukebox_songs_saved();
        if !songs.elements.is_empty() {
            let mut j = NbtCompound::new();
            j.put("V", Nbt::Int(1));
            j.put("Songs", Nbt::List(songs));
            nbt.put(JUKEBOX_KEY, Nbt::Compound(j));
        }
        // No entities yet (loading refuses chunks that have them). Block entities in the map's order.
        nbt.put_key(crate::nbt_key!("Entities"), Nbt::List(NbtList::new()));
        let mut tile = NbtList::new();
        // (v2: a block entity above or below the core band is stored in its band's blob, which can stay unread)
        let (mut deep_tile, mut high_tile) = (NbtList::new(), NbtList::new());
        let mut route = |y: i32, tag: NbtCompound, tile: &mut NbtList| match v2.and(Band::of_y(y)) {
            Some(Band::Deep) => deep_tile.add(Nbt::Compound(tag)),
            Some(Band::High) => high_tile.add(Nbt::Compound(tag)),
            None => tile.add(Nbt::Compound(tag)),
        };
        for (pos, be) in self.block_entities.iter() {
            let (x, z) = ((self.x << 4).wrapping_add(pos.x), (self.z << 4).wrapping_add(pos.z));
            route(pos.y, be.clone().write_nbt(x, pos.y, z), &mut tile);
        }
        // the kept ones after the port's, verbatim
        for k in &self.kept_block_entities {
            route(k.y, k.nbt.clone(), &mut tile);
        }
        nbt.put_key(crate::nbt_key!("TileEntities"), Nbt::List(tile));
        if let Some(e) = v2 {
            e.write_v2(&mut nbt, &self.height_map, has_sky_light, deep_tile, high_tile, live, world_time);
        }
        let x0 = (self.x << 4).wrapping_sub(2);
        let x1 = x0.wrapping_add(16 + 2);
        let z0 = (self.z << 4).wrapping_sub(2);
        let z1 = z0.wrapping_add(16 + 2);
        let mut ticks = NbtList::new();
        let mut any = false;
        for t in world_ticks.iter().filter(|t| t.x >= x0 && t.x < x1 && t.z >= z0 && t.z < z1) {
            any = true;
            let mut c = NbtCompound::with_expected(6);
            c.put_key(crate::nbt_key!("i"), Nbt::Int(t.block));
            c.put_key(crate::nbt_key!("x"), Nbt::Int(t.x));
            c.put_key(crate::nbt_key!("y"), Nbt::Int(t.y));
            c.put_key(crate::nbt_key!("z"), Nbt::Int(t.z));
            c.put_key(crate::nbt_key!("t"), Nbt::Int(t.time.wrapping_sub(world_time) as i32));
            c.put_key(crate::nbt_key!("p"), Nbt::Int(t.priority));
            ticks.add(Nbt::Compound(c));
        }
        if any {
            nbt.put_key(crate::nbt_key!("TileTicks"), Nbt::List(ticks));
        }
        nbt
    }

    /// For viewers only (the client preview): [`Chunk::load_nbt`] with the `Entities` and `TileEntities` lists
    /// removed first, so chunks with mobs, chests or spawners can be displayed. Such a chunk must never be saved back
    /// (its entities and block entities would be lost); vanilla-faithful loading is [`Chunk::load_nbt`].
    pub fn load_nbt_view_only(
        root: &NbtCompound,
        chunk_x: i32,
        chunk_z: i32,
        has_sky_light: bool,
    ) -> Result<Option<Chunk>, ChunkError> {
        let mut root = root.copy();
        if let Some(Nbt::Compound(level)) = root.get("Level") {
            let mut level = level.copy();
            level.remove("Entities");
            level.remove("TileEntities");
            root.put("Level", Nbt::Compound(level));
        }
        let mut ticks = Vec::new();
        Self::load_nbt(&root, chunk_x, chunk_z, has_sky_light, &mut ticks)
    }

    /// The chunk-level part of `AnvilChunkStorage.loadChunk(world, chunkX, chunkZ, nbt)` for a chunk file's root
    /// compound. `Ok(None)`: missing `Level` or `Sections` (logged; the game generates the chunk anew).
    ///
    /// `ticks` receives every entry the original hands to `world.loadScheduledTick`, in order, as it reads them:
    /// when loading fails part-way, the entries before the failure have already reached the world (and stay
    /// scheduled although the chunk is regenerated). The world de-duplicates them (`ScheduledTick.equals`).
    ///
    /// Bug kept: a chunk stored at the wrong position is "relocated" by writing `xPos`/`zPos` into the root compound
    /// instead of `Level`, so it is loaded again with its stored (wrong) position.
    pub fn load_nbt(
        root: &NbtCompound,
        chunk_x: i32,
        chunk_z: i32,
        has_sky_light: bool,
        ticks: &mut Vec<StoredTick>,
    ) -> Result<Option<Chunk>, ChunkError> {
        if !root.contains("Level") {
            return Ok(None);
        }
        let level = match root.get("Level") {
            Some(Nbt::Compound(c)) => c.clone(),
            _ => return Err(ChunkError::WrongTagType),
        };
        Self::load_level(level, chunk_x, chunk_z, has_sky_light, ticks)
    }

    /// [`Chunk::load_nbt`] for the `Level` compound itself, taken by value: its arrays move into the chunk (nothing
    /// reads the compound afterwards, so this is the same chunk without a copy of every array).
    pub fn load_level(
        mut level: NbtCompound,
        chunk_x: i32,
        chunk_z: i32,
        has_sky_light: bool,
        ticks: &mut Vec<StoredTick>,
    ) -> Result<Option<Chunk>, ChunkError> {
        if !level.contains("Sections") {
            return Ok(None);
        }
        let first = ticks.len();
        let mut loaded = create_from_nbt(&mut level, has_sky_light, ticks)?;
        // (read from storage: nothing to save until something changes; `loadChunkFromStorage` stamps `lastSaveTime`, the world does)
        loaded.dirty = false;
        if loaded.x == chunk_x && loaded.z == chunk_z {
            return Ok(Some(loaded));
        }
        // nbt.putInt("xPos"/"zPos") on the root, then createChunkFromNbt(Level) again: the same chunk (a function of
        // the same compound), and its ticks are handed to the world a second time (de-duplicated there).
        let again: Vec<StoredTick> = ticks[first..].to_vec();
        ticks.extend(again);
        Ok(Some(loaded))
    }
}

impl ExtBands {
    /// The v2 tags of a chunk record (see [`FORMAT_VERSION`]).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn write_v2(
        &self,
        nbt: &mut NbtCompound,
        height_map: &[i32],
        has_sky_light: bool,
        deep_tile: NbtList,
        high_tile: NbtList,
        live: &[LiveBand; 2],
        world_time: i64,
    ) {
        let _ = world_time;
        nbt.put(FORMAT_KEY, Nbt::Int(FORMAT_VERSION));
        let mut b = NbtCompound::new();
        b.put("MinY", Nbt::Int(self.bounds.min_y));
        b.put("MaxY", Nbt::Int(self.bounds.max_y));
        nbt.put("MCRS.Bands", Nbt::Compound(b));
        let mut heights = Vec::with_capacity(512);
        for i in 0..256 {
            let h = height_map.get(i).copied().unwrap_or(0);
            heights.extend_from_slice(&((h - self.bounds.min_y).clamp(0, 65535) as u16).to_be_bytes());
        }
        nbt.put("MCRS.Heights", Nbt::ByteArray(heights));
        for (band, key, tile) in [(Band::Deep, "MCRS.Deep", deep_tile), (Band::High, "MCRS.High", high_tile)] {
            if let Some(blob) = self.band_blob(band, has_sky_light, tile, &live[band.index()]) {
                nbt.put(key, Nbt::ByteArray(blob));
            }
        }
    }

    /// The stored form of a band: the blob it has not parsed (or could not parse) verbatim, else its stored sections and block entities
    /// compressed; `None` when there is nothing to store.
    pub(crate) fn band_blob(&self, band: Band, has_sky_light: bool, tile: NbtList, live: &LiveBand) -> Option<Vec<u8>> {
        if let Some(blob) = self.state(band).blob() {
            return Some(blob.to_vec());
        }
        let stored = self.stored_sections(band);
        let meta = self.meta(band);
        if stored.is_empty() && tile.elements.is_empty() && !meta.has_dormant() && live.is_empty() {
            return None;
        }
        let mut sections = NbtList::new();
        for (_, s) in stored {
            sections.add(Nbt::Compound(section_to_nbt(s, has_sky_light)));
        }
        let mut root = NbtCompound::new();
        root.put("Sections", Nbt::List(sections));
        root.put("TileEntities", Nbt::List(tile));
        // WG-D4: the band's entities and pending ticks (asleep, or the awake ones the world gave), only when there are some
        let mut entities = NbtList::new();
        for en in meta.dormant_entities.iter().chain(live.entities.iter()) {
            entities.add(Nbt::Compound(en.clone()));
        }
        if !entities.elements.is_empty() {
            root.put("Entities", Nbt::List(entities));
        }
        let mut ticks = NbtList::new();
        for t in meta.dormant_ticks.iter().chain(live.ticks.iter()) {
            ticks.add(Nbt::Compound(stored_tick_nbt(t)));
        }
        if !ticks.elements.is_empty() {
            root.put("Ticks", Nbt::List(ticks));
        }
        let bytes = crate::nbt::write_ref(&mc_jvm::JString::from(""), &root).expect("a band blob is small");
        Some(crate::compression::zlib_compress(&bytes))
    }
}

impl Chunk {
    /// The v2 part of `createChunkFromNbt`: the bands (their blobs stay unparsed) and the real height map.
    fn read_v2(&mut self, nbt: &mut NbtCompound) -> Result<(), ChunkError> {
        let b = nbt.get_compound("MCRS.Bands").ok_or(ChunkError::WrongTagType)?;
        let (Some(min_y), Some(max_y)) = (b.get_int("MinY"), b.get_int("MaxY")) else { return Err(ChunkError::WrongTagType) };
        let bounds = WorldBounds::new(min_y, max_y).map_err(|_| ChunkError::WrongTagType)?;
        let mut e = ExtBands::new(bounds);
        for (band, key) in [(Band::Deep, "MCRS.Deep"), (Band::High, "MCRS.High")] {
            match nbt.take(key) {
                None => {}
                Some(Nbt::ByteArray(v)) => {
                    *e.state_mut(band) = BandState::Pending(v);
                    e.meta_mut(band).lit = false;
                }
                Some(_) => return Err(ChunkError::WrongTagType),
            }
        }
        if let Some(Nbt::ByteArray(h)) = nbt.get("MCRS.Heights") {
            if h.len() == 512 && self.height_map.len() == 256 {
                for (i, v) in h.as_chunks::<2>().0.iter().enumerate() {
                    self.height_map[i] = i32::from(u16::from_be_bytes(*v)) + bounds.min_y;
                }
            }
        }
        self.ext = Some(Box::new(e));
        Ok(())
    }

    /// Parse a band that was read as a blob (no-op when it is parsed, absent or the chunk has no bands). On error the band is marked corrupt
    /// (its blob kept as stored, reads as air, refuses writes) and nothing is half-applied.
    pub fn ensure_band(&mut self, band: Band, has_sky_light: bool) -> Result<(), ChunkError> {
        let Some(e) = self.ext.as_mut() else { return Ok(()) };
        let BandState::Pending(blob) = e.state(band).clone() else { return Ok(()) };
        match self.parse_band(band, &blob, has_sky_light) {
            Ok(()) => Ok(()),
            Err(err) => {
                if let Some(e) = self.ext.as_mut() {
                    *e.state_mut(band) = BandState::Corrupt(blob);
                }
                Err(err)
            }
        }
    }

    /// [`Chunk::ensure_band`] for the band that holds block y (the core band has none).
    #[inline]
    pub fn ensure_band_at(&mut self, y: i32, has_sky_light: bool) -> Result<(), ChunkError> {
        match Band::of_y(y) {
            Some(band) if self.ext.is_some() => self.ensure_band(band, has_sky_light),
            _ => Ok(()),
        }
    }

    /// Take a parsed band out of memory (WG-D4): its sections, block entities and dormant content become the stored blob again (`Pending`),
    /// what is pristine is dropped. The band's entities and ticks must already be dormant (the world puts them to sleep first). False when
    /// the band was not parsed (nothing to do) or is corrupt (kept as stored).
    pub fn evict_band(&mut self, band: Band, has_sky_light: bool) -> bool {
        let Some(e) = self.ext.as_ref() else { return false };
        if !matches!(e.state(band), BandState::Loaded) {
            return false;
        }
        // the band's block entities go into its blob
        let mut tile = NbtList::new();
        let keys: Vec<BlockPos> = self.block_entities.iter().map(|(p, _)| *p).filter(|p| Band::of_y(p.y) == Some(band)).collect();
        for pos in &keys {
            if let Some(be) = self.block_entities.get(pos) {
                let (x, z) = ((self.x << 4).wrapping_add(pos.x), (self.z << 4).wrapping_add(pos.z));
                tile.add(Nbt::Compound(be.clone().write_nbt(x, pos.y, z)));
            }
        }
        for pos in &keys {
            self.block_entities.remove(pos);
        }
        let (kept, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.kept_block_entities).into_iter().partition(|k| Band::of_y(k.y) == Some(band));
        self.kept_block_entities = rest;
        for k in kept {
            tile.add(Nbt::Compound(k.nbt));
        }
        let e = self.ext.as_mut().expect("bands");
        let blob = e.band_blob(band, has_sky_light, tile, &LiveBand::default());
        e.clear_band(band);
        let m = e.meta_mut(band);
        m.dormant_entities.clear();
        m.dormant_ticks.clear();
        m.awake = false;
        m.lit = false;
        m.generated = false;
        if let Some(blob) = blob {
            *e.state_mut(band) = BandState::Pending(blob);
        }
        true
    }

    /// Both bands parsed; the first error is returned (the other band is still tried).
    pub fn ensure_all_bands(&mut self, has_sky_light: bool) -> Result<(), ChunkError> {
        let deep = self.ensure_band(Band::Deep, has_sky_light);
        let high = self.ensure_band(Band::High, has_sky_light);
        deep.and(high)
    }

    fn parse_band(&mut self, band: Band, blob: &[u8], has_sky_light: bool) -> Result<(), ChunkError> {
        let root = crate::nbt::read_zlib(blob).map_err(|_| ChunkError::WrongTagType)?;
        let mut root = root.compound;
        let list = take_list(&mut root, "Sections")?;
        let mut sections = Vec::new();
        {
            let e = self.ext.as_ref().expect("a chunk with a pending band has bands");
            for el in list.elements {
                let Nbt::Compound(mut c) = el else { return Err(ChunkError::ClassCast) };
                let (sy, sec) = read_section(&mut c, has_sky_light)?;
                let in_band = match band {
                    Band::Deep => sy < 0,
                    Band::High => sy >= 16,
                };
                if !in_band || !e.section_slot_exists(sy) {
                    return Err(ChunkError::ArrayIndexOutOfBounds);
                }
                sections.push((sy, sec));
            }
        }
        let mut entities = Vec::new();
        let mut kept = Vec::new();
        for el in take_list(&mut root, "TileEntities")?.elements {
            let Nbt::Compound(t) = el else { return Err(ChunkError::ClassCast) };
            match read_block_entity(&t)? {
                Some(x) => entities.push(x),
                None => kept.push(KeptBlockEntity {
                    x: get_int(&t, "x").unwrap_or(0),
                    y: get_int(&t, "y").unwrap_or(0),
                    z: get_int(&t, "z").unwrap_or(0),
                    nbt: t,
                }),
            }
        }
        // WG-D4: the band's entities and pending ticks stay dormant until the world wakes the band
        let mut dormant_entities = Vec::new();
        if let Some(Nbt::List(l)) = root.get_mut("Entities") {
            for el in std::mem::take(&mut l.elements) {
                if let Nbt::Compound(c) = el {
                    dormant_entities.push(c);
                }
            }
        }
        let mut dormant_ticks = Vec::new();
        for el in take_list(&mut root, "Ticks")?.elements {
            let Nbt::Compound(t) = el else { return Err(ChunkError::ClassCast) };
            dormant_ticks.push(stored_tick_from_nbt(&t)?);
        }
        let e = self.ext.as_mut().expect("bands");
        for (sy, sec) in sections {
            e.insert_stored(sy, sec);
        }
        *e.state_mut(band) = BandState::Loaded;
        let m = e.meta_mut(band);
        m.lit = false;
        m.dormant_entities = dormant_entities;
        m.dormant_ticks = dormant_ticks;
        for (be, x, y, z) in entities {
            self.add_block_entity(be, x, y, z)?;
        }
        self.kept_block_entities.extend(kept);
        Ok(())
    }
}

/// A pending tick as `TileTicks` stores it (also in a band's blob).
pub(crate) fn stored_tick_nbt(t: &StoredTick) -> NbtCompound {
    let mut c = NbtCompound::with_expected(6);
    c.put_key(crate::nbt_key!("i"), Nbt::Int(t.block));
    c.put_key(crate::nbt_key!("x"), Nbt::Int(t.x));
    c.put_key(crate::nbt_key!("y"), Nbt::Int(t.y));
    c.put_key(crate::nbt_key!("z"), Nbt::Int(t.z));
    c.put_key(crate::nbt_key!("t"), Nbt::Int(t.delay));
    c.put_key(crate::nbt_key!("p"), Nbt::Int(t.priority));
    c
}

pub(crate) fn stored_tick_from_nbt(t: &NbtCompound) -> Result<StoredTick, ChunkError> {
    Ok(StoredTick { x: get_int(t, "x")?, y: get_int(t, "y")?, z: get_int(t, "z")?, block: get_int(t, "i")?, delay: get_int(t, "t")?, priority: get_int(t, "p")? })
}

// Typed getters of NbtCompound: missing -> default, other tag type -> CrashException(ClassCastException).

pub(crate) fn get_int(c: &NbtCompound, k: &str) -> Result<i32, ChunkError> {
    match c.get(k) {
        None => Ok(0),
        Some(Nbt::Int(v)) => Ok(*v),
        Some(_) => Err(ChunkError::WrongTagType),
    }
}

pub(crate) fn get_long(c: &NbtCompound, k: &str) -> Result<i64, ChunkError> {
    match c.get(k) {
        None => Ok(0),
        Some(Nbt::Long(v)) => Ok(*v),
        Some(_) => Err(ChunkError::WrongTagType),
    }
}

pub(crate) fn get_byte(c: &NbtCompound, k: &str) -> Result<i8, ChunkError> {
    match c.get(k) {
        None => Ok(0),
        Some(Nbt::Byte(v)) => Ok(*v),
        Some(_) => Err(ChunkError::WrongTagType),
    }
}

pub(crate) fn get_compound(c: &NbtCompound, k: &str) -> Result<NbtCompound, ChunkError> {
    match c.get(k) {
        None => Ok(NbtCompound::new()),
        Some(Nbt::Compound(v)) => Ok(v.copy()),
        Some(_) => Err(ChunkError::WrongTagType),
    }
}

pub(crate) fn get_list(c: &NbtCompound, k: &str) -> Result<NbtList, ChunkError> {
    match c.get(k) {
        None => Ok(NbtList::new()),
        Some(Nbt::List(v)) => Ok(v.clone()),
        Some(_) => Err(ChunkError::WrongTagType),
    }
}

/// `getTagList(k)`'s elements, borrowed: a missing key is an empty list, another tag type the error, as `get_list`.
/// The chunk loader used to clone the lists it only reads (a chunk's entity list just to test it for emptiness, its
/// tile ticks) on every load (PERF.md 10.3).
pub(crate) fn get_list_ref<'a>(c: &'a NbtCompound, k: &str) -> Result<&'a [Nbt], ChunkError> {
    match c.get(k) {
        None => Ok(&[]),
        Some(Nbt::List(v)) => Ok(&v.elements),
        Some(_) => Err(ChunkError::WrongTagType),
    }
}

pub(crate) fn get_short(c: &NbtCompound, k: &str) -> Result<i16, ChunkError> {
    match c.get(k) {
        None => Ok(0),
        Some(Nbt::Short(v)) => Ok(*v),
        Some(_) => Err(ChunkError::WrongTagType),
    }
}

pub(crate) fn get_string(c: &NbtCompound, k: &str) -> Result<mc_jvm::JString, ChunkError> {
    match c.get(k) {
        None => Ok(mc_jvm::JString::from("")),
        Some(Nbt::String(v)) => Ok(v.clone()),
        Some(_) => Err(ChunkError::WrongTagType),
    }
}

pub(crate) fn get_double(c: &NbtCompound, k: &str) -> Result<f64, ChunkError> {
    match c.get(k) {
        None => Ok(0.0),
        Some(Nbt::Double(v)) => Ok(*v),
        Some(_) => Err(ChunkError::WrongTagType),
    }
}

/// `getBoolean`: `getByte != 0`.
pub(crate) fn get_boolean(c: &NbtCompound, k: &str) -> Result<bool, ChunkError> {
    Ok(get_byte(c, k)? != 0)
}

/// `MobSpawner.readNbt(nbt)` (the spawner logic of a `MobSpawnerBlockEntity`): what the tag holds replaces the fields.
pub fn read_spawner_nbt(s: &mut crate::block_entity::MobSpawner, t: &NbtCompound) -> Result<(), ChunkError> {
    s.entity_type = get_string(t, "EntityId")?.to_string();
    s.delay = get_short(t, "Delay")? as i32;
    if t.contains("SpawnPotentials") {
        let list = get_list_ref(t, "SpawnPotentials")?;
        let mut v = Vec::new();
        for e in list {
            let Nbt::Compound(c) = e else { return Err(ChunkError::EntitiesNotPorted) };
            v.push(crate::block_entity::SpawnEntry::from_potential(c));
        }
        s.potentials = Some(v);
    } else {
        s.potentials = None;
    }
    if t.contains("SpawnData") {
        let c = get_compound(t, "SpawnData")?;
        s.next_entry = Some(crate::block_entity::SpawnEntry::from_data(&c, &s.entity_type));
    } else {
        s.next_entry = None;
    }
    if t.contains("MinSpawnDelay") {
        s.min_spawn_delay = get_short(t, "MinSpawnDelay")? as i32;
        s.max_spawn_delay = get_short(t, "MaxSpawnDelay")? as i32;
        s.spawn_count = get_short(t, "SpawnCount")? as i32;
    }
    if t.contains("MaxNearbyEntities") {
        s.max_nearby_entities = get_short(t, "MaxNearbyEntities")? as i32;
        s.required_player_range = get_short(t, "RequiredPlayerRange")? as i32;
    }
    if t.contains("SpawnRange") {
        s.spawn_range = get_short(t, "SpawnRange")? as i32;
    }
    // (`if (getWorld() != null && getWorld().isMultiplayer) displayEntity = null`: a client's display mob is made again)
    s.display_serial = s.display_serial.wrapping_add(1);
    SPAWNER_READS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    Ok(())
}

/// `BlockEntity.readNbt(nbt)` on a block entity that exists, for the kinds a `BlockEntityUpdatePacket` carries (`handleBlockEntityUpdate`):
/// a spawner, a command block, a beacon, a skull. What the tag holds replaces those fields; the rest of the entity stays.
/// False for any other kind.
pub fn block_entity_read_nbt(be: &mut BlockEntity, t: &NbtCompound) -> Result<bool, ChunkError> {
    match be {
        BlockEntity::MobSpawner(s) => read_spawner_nbt(s, t)?,
        BlockEntity::Command { command, success_count, name } => {
            *command = get_string(t, "Command")?;
            *success_count = get_int(t, "SuccessCount")?;
            if t.contains("CustomName") {
                *name = get_string(t, "CustomName")?;
            }
        }
        BlockEntity::Beacon { primary, secondary, levels, .. } => {
            *primary = get_int(t, "Primary")?;
            *secondary = get_int(t, "Secondary")?;
            *levels = get_int(t, "Levels")?;
        }
        BlockEntity::Skull { skull_type, rotation, extra_type } => {
            *skull_type = get_byte(t, "SkullType")? as i32;
            *rotation = get_byte(t, "Rot")? as i32;
            if t.contains("ExtraType") {
                *extra_type = get_string(t, "ExtraType")?;
            }
        }
        _ => return Ok(false),
    }
    Ok(true)
}

/// `ItemStack.fromNbt`: None for an unregistered item id.
pub fn read_item_stack_pub(t: &NbtCompound) -> Result<Option<crate::item::ItemStack>, ChunkError> {
    read_item_stack(t)
}

/// `BlockEntity.createAndLoad(nbt)`: the block entity of a saved tag (and its position), None for an unknown id.
pub fn block_entity_from_nbt(t: &NbtCompound) -> Option<(BlockEntity, i32, i32, i32)> {
    read_block_entity(t).ok().flatten()
}

/// `ItemStack.fromNbt`: None for an unregistered item id.
fn read_item_stack(t: &NbtCompound) -> Result<Option<crate::item::ItemStack>, ChunkError> {
    let id = get_short(t, "id")? as i32;
    let size = get_byte(t, "Count")? as i32;
    let metadata = (get_short(t, "Damage")? as i32).max(0);
    // (a compound read under a key carries the key as its name: the tag of a stack read from NBT is named "tag")
    let nbt = if t.contains("tag") {
        let mut tag = get_compound(t, "tag")?;
        tag.name = mc_jvm::JString::from("tag");
        Some(tag)
    } else {
        None
    };
    let known = if crate::fallback::oracle_vanilla() { crate::item::registered(id) } else { crate::item::by_id(id) };
    Ok(known.map(|_| crate::item::ItemStack { id, size, metadata, nbt }))
}

/// The `Items` list of a container (`size` slots); `mask` is whether the slot byte is `& 255`'d (chests, dispensers) or
/// used as is (furnaces).
fn read_inventory(t: &NbtCompound, size: usize, mask: bool) -> Result<Vec<Option<crate::item::ItemStack>>, ChunkError> {
    let list = get_list_ref(t, "Items")?;
    let mut inv = vec![None; size];
    for e in list {
        let s = as_compound(e)?;
        let slot = get_byte(s, "Slot")? as i32;
        let slot = if mask { slot & 255 } else { slot };
        if slot >= 0 && (slot as usize) < size {
            inv[slot as usize] = read_item_stack(s)?;
        }
    }
    Ok(inv)
}

/// `BlockEntity.fromNbt` for the kinds ported (an unknown id is skipped; a spawner with spawn potentials or data is
/// not ported). Returns the block entity with its stored position.
fn read_block_entity(t: &NbtCompound) -> Result<Option<(BlockEntity, i32, i32, i32)>, ChunkError> {
    use crate::block_entity::*;
    let id = get_string(t, "id")?;
    let be = match id.to_string().as_str() {
        "Chest" => {
            let inventory = read_inventory(t, 27, true)?;
            let custom_name = if t.contains("CustomName") { Some(get_string(t, "CustomName")?) } else { None };
            BlockEntity::Chest(ChestBlockEntity { inventory, custom_name, ..Default::default() })
        }
        "Trap" => {
            let inventory = read_inventory(t, 9, true)?;
            let custom_name = if t.contains("CustomName") { Some(get_string(t, "CustomName")?) } else { None };
            BlockEntity::Dispenser(DispenserBlockEntity { inventory, custom_name, random: None })
        }
        "Furnace" => {
            let inventory = read_inventory(t, 3, false)?;
            let fuel_time = get_short(t, "BurnTime")? as i32;
            let cook_time = get_short(t, "CookTime")? as i32;
            let custom_name = if t.contains("CustomName") { Some(get_string(t, "CustomName")?) } else { None };
            {
                // readNbt: totalFuelTime from the fuel slot's stack
                let total_fuel_time = crate::world::World::furnace_fuel_time(&inventory[1]);
                BlockEntity::Furnace(FurnaceBlockEntity { inventory, fuel_time, cook_time, total_fuel_time, custom_name })
            }
        }
        "MobSpawner" => {
            let mut s = MobSpawner::default();
            read_spawner_nbt(&mut s, t)?;
            BlockEntity::MobSpawner(s)
        }
        "Piston" => {
            let m = MovingBlockEntity::create(get_int(t, "blockId")?, get_int(t, "blockData")?, get_int(t, "facing")?, false, false);
            {
                let mut b = m.lock().unwrap();
                b.last_progress = get_float(t, "progress")?;
                b.progress = b.last_progress;
                b.extending = get_byte(t, "extending")? != 0;
            }
            BlockEntity::Piston(m)
        }
        "Dropper" => {
            let inventory = read_inventory(t, 9, true)?;
            let custom_name = if t.contains("CustomName") { Some(get_string(t, "CustomName")?) } else { None };
            BlockEntity::Dropper(DispenserBlockEntity { inventory, custom_name, random: None })
        }
        "Sign" => {
            let mut lines: [mc_jvm::JString; 4] = std::array::from_fn(|_| mc_jvm::JString::new());
            for (i, l) in lines.iter_mut().enumerate() {
                let mut s = get_string(t, &format!("Text{}", i + 1))?;
                if s.len() > 15 {
                    s.0.truncate(15);
                }
                *l = s;
            }
            // (readNbt: editable = false)
            BlockEntity::Sign { lines, editable: false, player: None }
        }
        "Music" => BlockEntity::Note { note: (get_byte(t, "note")?).clamp(0, 24), powered: false },
        "Skull" => {
            let skull_type = get_byte(t, "SkullType")? as i32;
            let rotation = get_byte(t, "Rot")? as i32;
            let extra_type = if t.contains("ExtraType") { get_string(t, "ExtraType")? } else { mc_jvm::JString::new() };
            BlockEntity::Skull { skull_type, rotation, extra_type }
        }
        "Beacon" => BlockEntity::Beacon {
            primary: get_int(t, "Primary")?,
            secondary: get_int(t, "Secondary")?,
            levels: get_int(t, "Levels")?,
            active: false,
            inventory: None,
            custom_name: None,
        },
        "Control" => {
            let command = get_string(t, "Command")?;
            let success_count = get_int(t, "SuccessCount")?;
            let name = if t.contains("CustomName") { get_string(t, "CustomName")? } else { mc_jvm::JString::from("@") };
            BlockEntity::Command { command, success_count, name }
        }
        "Comparator" => BlockEntity::Comparator(get_int(t, "OutputSignal")?),
        "EnchantTable" => BlockEntity::EnchantTable(if t.contains("CustomName") { Some(get_string(t, "CustomName")?) } else { None }),
        "EnderChest" => BlockEntity::EnderChest(Default::default()),
        "DLDetector" => BlockEntity::DaylightDetector,
        "Airportal" => BlockEntity::EndPortal,
        "RecordPlayer" => {
            let record = if t.contains("RecordItem") {
                read_item_stack(&get_compound(t, "RecordItem")?)?
            } else if get_int(t, "Record")? > 0 {
                Some(crate::item::ItemStack::new(get_int(t, "Record")?, 1, 0))
            } else {
                None
            };
            BlockEntity::RecordPlayer(record)
        }
        "Hopper" => {
            // (the custom name is read before the slots, the cooldown between: only the order of wrong-type errors)
            let inventory = {
                let _ = get_list_ref(t, "Items")?;
                let custom_name = if t.contains("CustomName") { Some(get_string(t, "CustomName")?) } else { None };
                let transfer_cooldown = get_int(t, "TransferCooldown")?;
                let inventory = read_inventory(t, 5, false)?;
                HopperBlockEntity { inventory, transfer_cooldown, custom_name }
            };
            BlockEntity::Hopper(inventory)
        }
        // (F6: the simulated older build has no Sonar: its tile entity is kept raw)
        "Sonar" if !crate::fallback::older_build() => {
            let mut inventory = read_inventory(t, 1, false)?;
            let fuel = inventory.pop().flatten().filter(|s| s.id == crate::sonar::REDSTONE && s.size > 0);
            BlockEntity::Sonar(crate::sonar::SonarBlockEntity { fuel, burn: get_short(t, "BurnTime")? as i32, reping: get_short(t, "RepingTime")? as i32 })
        }
        "Cauldron" => {
            let inventory = read_inventory(t, 4, false)?;
            let timer = get_short(t, "BrewTime")? as i32;
            let custom_name = if t.contains("CustomName") { Some(get_string(t, "CustomName")?) } else { None };
            BlockEntity::BrewingStand(BrewingStandBlockEntity { inventory, timer, custom_name, ingredient: 0, has_potion: 0 })
        }
        _ => return Ok(None),
    };
    Ok(Some((be, get_int(t, "x")?, get_int(t, "y")?, get_int(t, "z")?)))
}

pub(crate) fn get_float(c: &NbtCompound, k: &str) -> Result<f32, ChunkError> {
    match c.get(k) {
        None => Ok(0.0),
        Some(Nbt::Float(v)) => Ok(*v),
        Some(_) => Err(ChunkError::WrongTagType),
    }
}

/// One section as `AnvilChunkStorage.writeChunkToNbt` writes it (the core band's `Sections` entries and the bands' blobs share it).
pub(crate) fn section_to_nbt(s: &Section, has_sky_light: bool) -> NbtCompound {
    let mut c = NbtCompound::with_expected(7);
    c.put_key(crate::nbt_key!("Y"), Nbt::Byte((s.offset_y >> 4 & 0xFF) as u8 as i8));
    c.put_key(crate::nbt_key!("Blocks"), Nbt::ByteArray(s.blocks.clone()));
    if let Some(add) = &s.add {
        c.put_key(crate::nbt_key!("Add"), Nbt::ByteArray(add.clone()));
    }
    c.put_key(crate::nbt_key!("Data"), Nbt::ByteArray(s.data.to_vec()));
    c.put_key(crate::nbt_key!("BlockLight"), Nbt::ByteArray(s.block_light.to_vec()));
    if has_sky_light {
        c.put_key(crate::nbt_key!("SkyLight"), Nbt::ByteArray(s.sky_light.as_ref().expect("NullPointerException").to_vec()));
    } else {
        c.put_key(crate::nbt_key!("SkyLight"), Nbt::ByteArray(vec![0; s.block_light.len()]));
    }
    c
}

/// The first half of `createChunkFromNbt`'s section loop for one entry: its `Y` and the section with its arrays moved out of `s`, counters
/// validated (in the original's order).
pub(crate) fn read_section(s: &mut NbtCompound, has_sky_light: bool) -> Result<(i32, Section), ChunkError> {
    let y = get_byte(s, "Y")? as i32;
    let mut sec = Section::new(y << 4, has_sky_light);
    sec.blocks = take_byte_array(s, "Blocks")?;
    if s.contains("Add") {
        sec.add = Some(take_byte_array(s, "Add")?);
    }
    sec.data = take_byte_array(s, "Data")?.into();
    sec.block_light = take_byte_array(s, "BlockLight")?.into();
    if has_sky_light {
        sec.sky_light = Some(take_byte_array(s, "SkyLight")?.into());
    }
    sec.validate_block_counters(false)?;
    Ok((y, sec))
}

/// `(NbtCompound) list.get(i)`.
fn as_compound(e: &Nbt) -> Result<&NbtCompound, ChunkError> {
    match e {
        Nbt::Compound(c) => Ok(c),
        _ => Err(ChunkError::ClassCast),
    }
}

/// `getByteArray` (missing: empty; another tag type: ClassCastException), moving the array out: the compound is not
/// read again.
fn take_byte_array(c: &mut NbtCompound, k: &str) -> Result<Vec<u8>, ChunkError> {
    match c.get_mut(k) {
        None => Ok(Vec::new()),
        Some(Nbt::ByteArray(v)) => Ok(std::mem::take(v)),
        Some(_) => Err(ChunkError::WrongTagType),
    }
}

/// `getIntArray`, moving the array out.
fn take_int_array(c: &mut NbtCompound, k: &str) -> Result<Vec<i32>, ChunkError> {
    match c.get_mut(k) {
        None => Ok(Vec::new()),
        Some(Nbt::IntArray(v)) => Ok(std::mem::take(v)),
        Some(_) => Err(ChunkError::WrongTagType),
    }
}

/// [`get_list`] that moves the list out.
fn take_list(c: &mut NbtCompound, k: &str) -> Result<NbtList, ChunkError> {
    match c.get_mut(k) {
        None => Ok(NbtList::new()),
        Some(Nbt::List(v)) => Ok(std::mem::take(v)),
        Some(_) => Err(ChunkError::WrongTagType),
    }
}

/// `createChunkFromNbt` of a `Level` compound the caller gives up: arrays and lists move into the chunk (the values
/// read, and the order of every check and error, are those of the read-only original).
fn create_from_nbt(nbt: &mut NbtCompound, has_sky_light: bool, ticks: &mut Vec<StoredTick>) -> Result<Chunk, ChunkError> {
    let mut c = Chunk::empty(get_int(nbt, "xPos")?, get_int(nbt, "zPos")?);
    c.height_map = take_int_array(nbt, "HeightMap")?;
    c.terrain_populated = get_byte(nbt, "TerrainPopulated")? != 0;
    c.inhabited_time = get_long(nbt, "InhabitedTime")?;
    c.gen_stamp = gen_stamp_from_nbt(nbt);
    c.gen_blended = c.gen_stamp.is_some() && nbt.get_compound(GEN_STAMP_KEY).is_some_and(|g| g.get_int("Blended").is_some_and(|b| b != 0));
    c.deep_cfg = nbt.get_compound(DEEP_CFG_KEY).filter(|d| d.get_int("V") == Some(1)).and_then(|d| d.get_string("Config")).map(|s| s.to_string()).filter(|s| !s.is_empty());
    if let Some(Nbt::List(l)) = nbt.get(crate::band_cells::CELLS_KEY) {
        c.biome3d = crate::band_cells::BiomeCells::from_nbt(l).map(Box::new);
    }
    if let Some(Nbt::IntArray(v)) = nbt.get(DUST_CROSS_KEY) {
        c.dust_cross = v.clone();
    }
    // (a record of a version this game does not know reads as no songs)
    if let Some(j) = nbt.get_compound(JUKEBOX_KEY).filter(|j| j.get_int("V") == Some(1)) {
        if let Some(l) = j.get_list("Songs") {
            for e in &l.elements {
                if let Nbt::Compound(s) = e {
                    if let (Some(p), Some(end)) = (s.get_int("P"), s.get_long("End")) {
                        c.jukebox_songs.push((p, end));
                    }
                }
            }
        }
    }
    // (a chunk written by `write_nbt_first_session`: the flags and the height the generator left)
    if let Some(Nbt::ByteArray(v)) = nbt.get(GAPS_KEY) {
        if v.len() == 256 {
            c.recheck_gap = v.iter().map(|&b| b != 0).collect();
            c.recheck_gaps = c.recheck_gap.iter().any(|&g| g);
        }
    }
    if let Some(Nbt::Int(h)) = nbt.get(LOWEST_HEIGHT_KEY) {
        c.lowest_height = *h;
    }
    let list = take_list(nbt, "Sections")?;
    let mut sections: [Option<Box<Section>>; 16] = Default::default();
    for e in list.elements {
        let mut s = match e {
            Nbt::Compound(s) => s,
            _ => return Err(ChunkError::ClassCast),
        };
        let (y, sec) = read_section(&mut s, has_sky_light)?;
        let slot = sections.get_mut(usize::try_from(y).map_err(|_| ChunkError::ArrayIndexOutOfBounds)?);
        *slot.ok_or(ChunkError::ArrayIndexOutOfBounds)? = Some(Box::new(sec));
    }
    c.sections = sections;
    if nbt.contains("Biomes") {
        c.biomes = take_byte_array(nbt, "Biomes")?;
    }
    if !get_list_ref(nbt, "Entities")?.is_empty() {
        return Err(ChunkError::EntitiesNotPorted);
    }
    for e in take_list(nbt, "TileEntities")?.elements {
        let t = match e {
            Nbt::Compound(t) => t,
            _ => return Err(ChunkError::ClassCast),
        };
        match read_block_entity(&t)? {
            Some((be, x, y, z)) => c.add_block_entity(be, x, y, z)?,
            // an id the port does not read: kept verbatim (`TileEntity.getInteger` gives 0 for a missing key)
            None => c.kept_block_entities.push(KeptBlockEntity {
                x: get_int(&t, "x").unwrap_or(0),
                y: get_int(&t, "y").unwrap_or(0),
                z: get_int(&t, "z").unwrap_or(0),
                nbt: t,
            }),
        }
    }
    if nbt.contains("TileTicks") {
        for e in get_list_ref(nbt, "TileTicks")? {
            let t = as_compound(e)?;
            ticks.push(StoredTick {
                x: get_int(t, "x")?,
                y: get_int(t, "y")?,
                z: get_int(t, "z")?,
                block: get_int(t, "i")?,
                delay: get_int(t, "t")?,
                priority: get_int(t, "p")?,
            });
        }
    }
    if nbt.contains(FORMAT_KEY) {
        // format v2 (WG-D2); a record without the tag is v1 and is exactly what the code above read
        let format = get_int(nbt, FORMAT_KEY)?;
        if format > FORMAT_VERSION {
            return Err(ChunkError::NewerFormat);
        }
        if format == FORMAT_VERSION {
            c.read_v2(nbt)?;
        }
    }
    Ok(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// LOD-VERTICAL-HOLES: the top of a tall world's column is the high band's highest non-empty section, not the core band's (the LOD cover mask
    /// waits for every row up to it); a vanilla chunk and a tall one with an empty high band answer the core's.
    #[test]
    fn the_highest_offset_of_all_bands_reaches_into_the_high_band() {
        let mut c = Chunk::empty(0, 0);
        c.set_block(1, 70, 2, 1, 0, true);
        assert_eq!((c.highest_section_offset(), c.highest_offset_all()), (64, 64), "vanilla bounds: the core");
        c.adopt_bounds(WorldBounds::TALL);
        assert_eq!(c.highest_offset_all(), 64, "an empty high band adds nothing");
        c.set_block(1, 300, 2, 1, 0, true);
        assert_eq!(c.highest_section_offset(), 64, "the core band alone");
        assert_eq!(c.highest_offset_all(), 288, "the peak's section in the high band");
        assert_eq!(c.highest_offset_all() >> 4, 18);
    }

    /// LOD-HIGH-PENDING: a high band is waited for only where the core's top layer holds terrain; it stops being waited for when a high section
    /// arrives (empty or not), and a vanilla chunk never waits.
    #[test]
    fn a_high_band_is_pending_only_where_terrain_reaches_the_core_ceiling() {
        let mut c = Chunk::empty(0, 0);
        c.set_block(1, 255, 2, 1, 0, true);
        c.refresh_high_pending();
        assert!(!c.high_pending, "vanilla bounds: no bands, nothing to wait for");
        c.adopt_bounds(WorldBounds::TALL);
        let mut flat = Chunk::empty(1, 0);
        flat.adopt_bounds(WorldBounds::TALL);
        flat.set_block(1, 70, 2, 1, 0, true);
        flat.refresh_high_pending();
        assert!(!flat.high_pending, "a column that ends under y 255 has an empty high band: not waiting");
        c.refresh_high_pending();
        assert!(c.high_pending, "terrain at y 255 and no high section yet: waiting");
        c.set_block(1, 300, 2, 1, 0, true);
        c.refresh_high_pending();
        assert!(!c.high_pending, "the high band arrived: cleared");
    }

    /// AUDIT-0721 (3): a plateau exactly at y 255 has nothing a window pass would send (an open-sky air section carries no light), so the client waits
    /// for ever; `high_band_bare` is the server's test for "send the marker".
    #[test]
    fn a_plateau_at_the_ceiling_is_bare_and_the_marker_section_ends_the_wait() {
        let mut c = Chunk::empty(0, 0);
        c.adopt_bounds(WorldBounds::TALL);
        assert!(!c.high_band_bare(), "no terrain at the ceiling");
        c.set_block(1, 255, 2, 1, 0, true);
        assert!(c.high_band_bare());
        let marker = crate::chunk_bands::new_band_section(16, true);
        assert!(marker.is_empty() && !marker.carries_light(16), "the marker is a section no window pass would send by itself");
        // the client's side: with the marker in, nothing is expected any more
        c.refresh_high_pending();
        assert!(c.high_pending);
        c.ext.as_mut().unwrap().insert_generated(16, marker);
        c.refresh_high_pending();
        assert!(!c.high_pending);
        // a section with blocks (or light) up there is the normal path: not bare
        let mut peak = Chunk::empty(1, 0);
        peak.adopt_bounds(WorldBounds::TALL);
        peak.set_block(1, 255, 2, 1, 0, true);
        peak.set_block(1, 300, 2, 1, 0, true);
        assert!(!peak.high_band_bare());
        // a vanilla chunk has no bands
        let mut v = Chunk::empty(2, 0);
        v.set_block(1, 255, 2, 1, 0, true);
        assert!(!v.high_band_bare());
    }

    /// Slice M0 (`MC_MEMSTAT`): the byte account of a section: the block array and the dense nibble arrays, nothing for the uniform ones.
    #[test]
    fn a_section_counts_its_dense_arrays() {
        let mut s = Section::new(0, true);
        let base = s.heap_bytes();
        assert!((4096..4096 + 512).contains(&base), "the box and the 4096 block ids: {base}");
        s.block_light.set_at(5, 7);
        assert_eq!(s.heap_bytes(), base + 2048, "one dense nibble array is 2 KB");
        assert!(Chunk::empty(0, 0).heap_bytes() < 4096);
    }

    /// SRV-MOB-MOVE: the column scan finds the first block that is not air, ids above 255 (the `add` nibbles) included, inside the range only.
    #[test]
    fn the_column_scan_finds_the_first_block() {
        let mut s = Section::new(0, true);
        assert_eq!(s.first_block_in_column(3, 4, 0, 16), None);
        s.set_block(3, 5, 4, 1);
        s.set_block(3, 9, 4, 300);
        s.set_block(4, 2, 4, 7);
        assert_eq!(s.first_block_in_column(3, 4, 0, 16), Some((5, 1)));
        assert_eq!(s.first_block_in_column(3, 4, 5, 16), Some((5, 1)));
        assert_eq!(s.first_block_in_column(3, 4, 6, 16), Some((9, 300)));
        assert_eq!(s.first_block_in_column(3, 4, 6, 9), None);
        assert_eq!(s.first_block_in_column(3, 4, 10, 16), None);
        assert_eq!(s.first_block_in_column(3, 4, 6, 6), None);
        assert_eq!(s.first_block_in_column(4, 4, 0, 16), Some((2, 7)));
        for y in 0..16 {
            assert_eq!(s.first_block_in_column(3, 4, y, y + 1).map(|r| r.1).unwrap_or(0), s.get_block(3, y, 4));
        }
    }

    /// STONECUTTER-INVISIBLE (user 2026-11-06): a section a server sent keeps its stonecutters whatever the process-wide keep switch says (a client
    /// has not heard the server's `MCRS|Ext` yet while its first chunks arrive); an id without any block is erased as always.
    #[test]
    fn a_section_from_a_server_keeps_the_stonecutter_without_the_keep_switch() {
        let fill = || {
            let mut s = Section::new(0, true);
            s.blocks[0] = 1;
            s.blocks[1] = crate::bp_ext::blocks::STONECUTTER as u8;
            s.blocks[2] = 201;
            s.blocks[3] = 250;
            s
        };
        let mut s = fill();
        s.recount_blocks_from_server();
        assert_eq!(s.blocks[..4], [1, 200, 201, 250], "the stonecutter and stained glass stay, id 250 (a newer build's block) stays too (F2)");
        assert_eq!(s.non_air_block_count(), 4);
    }

    /// PARITY-READ item 2: the first-session writer keeps the light-gap flags and `lowestHeight`; a normal save loses them (as vanilla's).
    #[test]
    fn the_first_session_writer_keeps_the_gap_flags() {
        let mut c = Chunk::empty(2, -3);
        c.recheck_gap = vec![false; 256];
        c.recheck_gap[17] = true;
        c.recheck_gaps = true;
        c.lowest_height = 41;
        let load = |level: NbtCompound| {
            let mut root = NbtCompound::new();
            root.put("Level", Nbt::Compound(level));
            Chunk::load_nbt(&root, 2, -3, true, &mut Vec::new()).unwrap().unwrap()
        };
        let back = load(c.write_nbt_first_session(0, true, &[]));
        assert!(back.recheck_gaps && back.recheck_gap[17] && back.recheck_gap.iter().filter(|&&g| g).count() == 1);
        assert_eq!(back.lowest_height, 41);
        let plain = load(c.write_nbt(0, true, &[]));
        assert!(!plain.recheck_gaps && plain.recheck_gap.iter().all(|&g| !g));
        assert_eq!(plain.lowest_height, 0);
    }

    /// Entities are not ported: refusing is better than silently writing something vanilla would not (D24).
    #[test]
    fn chunks_with_entities_are_refused() {
        let mut level = NbtCompound::new();
        level.put("Sections", Nbt::List(NbtList::new()));
        let mut entities = NbtList::new();
        let mut pig = NbtCompound::new();
        pig.put("id", Nbt::String("Pig".into()));
        entities.add(Nbt::Compound(pig));
        level.put("Entities", Nbt::List(entities));
        let mut root = NbtCompound::new();
        root.put("Level", Nbt::Compound(level));
        let mut ticks = Vec::new();
        assert_eq!(Chunk::load_nbt(&root, 0, 0, true, &mut ticks).unwrap_err(), ChunkError::EntitiesNotPorted);
    }

    /// WG-D5b: an air section is worth sending when its light is not what a missing section of its band reads as.
    #[test]
    fn an_air_section_carries_light_when_it_differs_from_a_missing_one() {
        let deep = Section::new(-16, true);
        assert!(!deep.carries_light(-1), "a dark deep air section is what a missing one reads as");
        let mut lit = Section::new(-16, true);
        lit.set_block_light(3, 4, 5, 1);
        assert!(lit.carries_light(-1));
        let mut sky = Section::new(-16, true);
        sky.set_sky_light(0, 0, 0, 7);
        assert!(sky.carries_light(-1));
        // above the core band a missing section is open sky: full sky light is the default, shade is not
        let mut high = Section::new(256, true);
        high.sky_light.as_mut().unwrap().fill(0xFF);
        assert!(!high.carries_light(16));
        high.set_sky_light(0, 0, 0, 14);
        assert!(high.carries_light(16));
        assert!(!Section::new(-16, false).carries_light(-1), "no sky light array, no block light");
    }

    /// `WorldChunk.addBlockEntity` -> `setBlockEntityAt` (D147): the block entity is stored only where the block there is
    /// a BlockEntityProvider. Under stone it is dropped: not in the map, not kept as foreign, so not written back. Under a
    /// chest it is stored (an entity already there is replaced).
    #[test]
    fn a_block_entity_under_a_block_without_one_is_dropped() {
        use crate::block_entity::ChestBlockEntity;
        let mut c = Chunk::empty(0, 0);
        c.sections[0] = Some(Box::new(Section::new(0, true)));
        c.sections[0].as_mut().unwrap().set_block(3, 5, 4, 1);
        c.add_block_entity(BlockEntity::Chest(ChestBlockEntity::default()), 3, 5, 4).unwrap();
        assert!(c.block_entities.is_empty(), "stone has no block entity: the loaded one is dropped");
        assert!(c.kept_block_entities.is_empty());

        c.sections[0].as_mut().unwrap().set_block(3, 5, 4, 54);
        c.add_block_entity(BlockEntity::Chest(ChestBlockEntity::default()), 3, 5, 4).unwrap();
        assert_eq!(c.block_entities.len(), 1, "a chest has one");
        c.add_block_entity(BlockEntity::Chest(ChestBlockEntity::default()), 3, 5, 4).unwrap();
        assert_eq!(c.block_entities.len(), 1, "a second one at the same place replaces the first");
    }
}

#[cfg(test)]
mod write_nbt_equivalence {
    use super::*;
    use mc_jvm::JString;
    use crate::block_entity::ChestBlockEntity;

    impl Chunk {
        /// The chunk writer as it was before PERF-8: every key a fresh `JString`, every compound grown one `put` at a time.
        pub(crate) fn write_nbt_reference(&self, world_time: i64, has_sky_light: bool, world_ticks: &[TickEntry]) -> NbtCompound {
            let mut nbt = NbtCompound::new();
            nbt.put("xPos", Nbt::Int(self.x));
            nbt.put("zPos", Nbt::Int(self.z));
            nbt.put("LastUpdate", Nbt::Long(world_time));
            nbt.put("HeightMap", Nbt::IntArray(self.height_map.clone()));
            nbt.put("TerrainPopulated", Nbt::Byte(self.terrain_populated as i8));
            nbt.put("InhabitedTime", Nbt::Long(self.inhabited_time));
            let mut sections = NbtList::new();
            for s in self.sections.iter().flatten() {
                let mut c = NbtCompound::new();
                c.put("Y", Nbt::Byte((s.offset_y >> 4 & 0xFF) as u8 as i8));
                c.put("Blocks", Nbt::ByteArray(s.blocks.clone()));
                if let Some(add) = &s.add {
                    c.put("Add", Nbt::ByteArray(add.clone()));
                }
                c.put("Data", Nbt::ByteArray(s.data.to_vec()));
                c.put("BlockLight", Nbt::ByteArray(s.block_light.to_vec()));
                if has_sky_light {
                    c.put("SkyLight", Nbt::ByteArray(s.sky_light.as_ref().expect("NullPointerException").to_vec()));
                } else {
                    c.put("SkyLight", Nbt::ByteArray(vec![0; s.block_light.len()]));
                }
                sections.add(Nbt::Compound(c));
            }
            nbt.put("Sections", Nbt::List(sections));
            nbt.put("Biomes", Nbt::ByteArray(self.biomes.clone()));
            // No entities yet (loading refuses chunks that have them). Block entities in the map's order.
            nbt.put("Entities", Nbt::List(NbtList::new()));
            let mut tile = NbtList::new();
            for (pos, be) in self.block_entities.iter() {
                let (x, z) = ((self.x << 4).wrapping_add(pos.x), (self.z << 4).wrapping_add(pos.z));
                tile.add(Nbt::Compound(be.clone().write_nbt(x, pos.y, z)));
            }
            // the kept ones after the port's, verbatim
            for k in &self.kept_block_entities {
                tile.add(Nbt::Compound(k.nbt.clone()));
            }
            nbt.put("TileEntities", Nbt::List(tile));
            let x0 = (self.x << 4).wrapping_sub(2);
            let x1 = x0.wrapping_add(16 + 2);
            let z0 = (self.z << 4).wrapping_sub(2);
            let z1 = z0.wrapping_add(16 + 2);
            let mut ticks = NbtList::new();
            let mut any = false;
            for t in world_ticks.iter().filter(|t| t.x >= x0 && t.x < x1 && t.z >= z0 && t.z < z1) {
                any = true;
                let mut c = NbtCompound::new();
                c.put("i", Nbt::Int(t.block));
                c.put("x", Nbt::Int(t.x));
                c.put("y", Nbt::Int(t.y));
                c.put("z", Nbt::Int(t.z));
                c.put("t", Nbt::Int(t.time.wrapping_sub(world_time) as i32));
                c.put("p", Nbt::Int(t.priority));
                ticks.add(Nbt::Compound(c));
            }
            if any {
                nbt.put("TileTicks", Nbt::List(ticks));
            }
            nbt
        }

    }

    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self, n: u32) -> u32 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((self.0 >> 33) as u32) % n
        }
    }

    fn random_chunk(r: &mut Lcg, sky: bool) -> (Chunk, Vec<TickEntry>) {
        let (cx, cz) = (r.next(2001) as i32 - 1000, r.next(2001) as i32 - 1000);
        let mut c = Chunk::empty(cx, cz);
        c.terrain_populated = r.next(2) == 0;
        c.inhabited_time = r.next(100000) as i64;
        for v in c.height_map.iter_mut() {
            *v = r.next(256) as i32;
        }
        for b in c.biomes.iter_mut() {
            *b = r.next(40) as u8;
        }
        for i in 0..16 {
            if r.next(3) == 0 {
                continue;
            }
            let mut s = Section::new(i * 16, sky);
            for _ in 0..r.next(40) {
                let id = if r.next(4) == 0 { 256 + r.next(100) as i32 } else { r.next(200) as i32 };
                s.set_block(r.next(16) as i32, r.next(16) as i32, r.next(16) as i32, id);
            }
            c.sections[i as usize] = Some(Box::new(s));
        }
        for _ in 0..1 + r.next(8) {
            let (x, z) = (r.next(16) as i32, r.next(16) as i32);
            let y = r.next(16) as i32;
            if let Some(s) = c.sections[0].as_mut() {
                s.set_block(x, y, z, if r.next(2) == 0 { 54 } else { 63 });
                let be = if r.next(2) == 0 {
                    BlockEntity::Chest(ChestBlockEntity::default())
                } else {
                    BlockEntity::create(63).unwrap()
                };
                let _ = c.add_block_entity(be, cx * 16 + x, y, cz * 16 + z);
            }
        }
        let mut ticks = Vec::new();
        for _ in 0..r.next(12) {
            ticks.push(TickEntry {
                block: r.next(200) as i32,
                x: cx * 16 - 4 + r.next(24) as i32,
                y: r.next(256) as i32,
                z: cz * 16 - 4 + r.next(24) as i32,
                time: 1000 + r.next(500) as i64,
                priority: r.next(3) as i32 - 1,
            });
        }
        (c, ticks)
    }

    /// The written bytes (so the Java HashMap iteration order of every compound) are those of the old writer, for chunks
    /// with and without sky light, `Add` arrays, block entities and pending ticks.
    #[test]
    fn chunk_nbt_bytes_equal_the_reference_writer() {
        let mut r = Lcg(0x5eed);
        let (mut with_add, mut with_be, mut with_ticks, mut without_ticks) = (0, 0, 0, 0);
        for n in 0..300 {
            let sky = n % 2 == 0;
            let (c, ticks) = random_chunk(&mut r, sky);
            let t = 5000 + r.next(1000) as i64;
            let new = c.write_nbt(t, sky, &ticks);
            let old = c.write_nbt_reference(t, sky, &ticks);
            let a = crate::nbt::write_ref(&JString::new(), &new).unwrap();
            let b = crate::nbt::write_ref(&JString::new(), &old).unwrap();
            assert!(a == b, "chunk {n}: bytes differ");
            with_add += c.sections.iter().flatten().any(|s| s.add.is_some()) as u32;
            with_be += !c.block_entities.is_empty() as u32;
            let any_tick = new.get("TileTicks").is_some();
            with_ticks += any_tick as u32;
            without_ticks += !any_tick as u32;
        }
        assert!(with_add > 20 && with_be > 20 && with_ticks > 20 && without_ticks > 20, "{with_add} {with_be} {with_ticks} {without_ticks}");
    }

    /// `with_expected(n)` + static keys give the iteration order of a compound grown by `put`, for key sets of every size
    /// around the resize points (12 -> 13, 24 -> 25) in random insertion orders.
    #[test]
    fn presized_compounds_iterate_like_grown_ones() {
        let names: Vec<String> = (0..60).map(|i| format!("k{}x{}", i * 7, i % 5)).collect();
        let statics = [crate::nbt_key!("Blocks"), crate::nbt_key!("Data"), crate::nbt_key!("xPos"), crate::nbt_key!("Y")];
        let mut r = Lcg(77);
        for n in 1..=40usize {
            for _ in 0..5 {
                let mut keys: Vec<String> = names.clone();
                for i in (1..keys.len()).rev() {
                    keys.swap(i, r.next(i as u32 + 1) as usize);
                }
                keys.truncate(n);
                let mut grown = NbtCompound::new();
                let mut sized = NbtCompound::with_expected(n);
                for (i, k) in keys.iter().enumerate() {
                    grown.put(k.as_str(), Nbt::Int(i as i32));
                    sized.put(k.as_str(), Nbt::Int(i as i32));
                }
                let (a, b) = (crate::nbt::write_ref(&JString::new(), &grown).unwrap(), crate::nbt::write_ref(&JString::new(), &sized).unwrap());
                assert!(a == b, "n = {n}");
            }
        }
        let mut grown = NbtCompound::new();
        let mut keyed = NbtCompound::with_expected(4);
        for (i, k) in statics.iter().enumerate() {
            grown.put(k.string().as_str(), Nbt::Int(i as i32));
            keyed.put_key(k, Nbt::Int(i as i32));
        }
        assert_eq!(crate::nbt::write_ref(&JString::new(), &grown).unwrap(), crate::nbt::write_ref(&JString::new(), &keyed).unwrap());
        // lookups and copies work with static keys
        assert!(matches!(keyed.get("Data"), Some(Nbt::Int(1))));
        assert!(matches!(keyed.copy().get_j(&JString::from("Y")), Some(Nbt::Int(3))));
    }
}

#[cfg(test)]
mod raw_id_tests {
    use super::*;

    /// The raw chunk bytes are unsigned ids: 128..=158 (sandstone stairs .. dropper) and the backport ids are blocks, read back as themselves
    /// (the generator's cave rules, ores and stone mix write them; the WG-B7 fuzz found the crash that the signed read made).
    #[test]
    fn raw_ids_from_128_up_are_blocks() {
        let ids = [128u8, 129, 136, 155, 158, 200, 205];
        let mut raw = vec![0u8; 16 * 16 * 128];
        for (k, &id) in ids.iter().enumerate() {
            raw[(k << 11) | (3 << 7) | 10] = id;
        }
        let from_blocks = Chunk::from_blocks(&raw, 0, 0, true);
        let from_tall = Chunk::from_tall_blocks(&raw, 0, 0, true);
        for (k, &id) in ids.iter().enumerate() {
            assert_eq!(from_blocks.get_block(k as i32, 10, 3), id as i32, "from_blocks id {id}");
            assert_eq!(from_tall.get_block(k as i32, 10, 3), id as i32, "from_tall_blocks id {id}");
        }
    }
}
