//! `WorldChunk`, `WorldChunkSection`, `ChunkNibbleStorage` and the chunk NBT of `AnvilChunkStorage`, bug-for-bug.
//!
//! Arrays read from NBT keep whatever length the file had (the original stores them as given and only fails when
//! an access is out of bounds), so they are `Vec`s here. Entities and block entities are not ported yet: loading a
//! chunk that has any is refused with [`ChunkError::EntitiesNotPorted`] (the original instantiates, drops and
//! re-serializes them, which cannot be reproduced yet; D24).

use crate::block;
use crate::block_entity::BlockEntity;
use mc_jvm::{JavaHashMap, JavaKey};
use crate::nbt::{Nbt, NbtCompound, NbtList};

/// `ChunkNibbleStorage` with the layout every chunk array uses (`zBitOffset` 4): index `y << 8 | z << 4 | x`.
fn nibble_get(data: &[u8], x: i32, y: i32, z: i32) -> Option<i32> {
    let i = (y << 8 | z << 4 | x) as usize;
    let b = *data.get(i >> 1)? as i32;
    Some(if i & 1 == 0 { b & 15 } else { b >> 4 & 15 })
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
}

impl ChunkError {
    pub fn java_name(self) -> &'static str {
        match self {
            ChunkError::ArrayIndexOutOfBounds => "ArrayIndexOutOfBoundsException",
            ChunkError::WrongTagType => "CrashException/ClassCastException",
            ChunkError::ClassCast => "ClassCastException",
            ChunkError::EntitiesNotPorted => "(entities not ported)",
        }
    }
}

/// PERF-6: ids of the blocks whose material is water or lava (the test `liquid_ids_are_exactly_the_liquid_materials`
/// pins this to the block table).
#[inline]
pub fn is_liquid_id(id: i32) -> bool {
    (8..=11).contains(&id)
}

/// `WorldChunkSection`: 16x16x16 blocks.
#[derive(Clone, Debug)]
pub struct Section {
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
    pub data: Vec<u8>,
    pub block_light: Vec<u8>,
    pub sky_light: Option<Vec<u8>>,
}

impl Section {
    pub fn new(offset_y: i32, has_sky_light: bool) -> Self {
        Self {
            offset_y,
            non_air: 0,
            liquid: 0,
            random_ticking: 0,
            blocks: vec![0; 4096],
            add: None,
            data: vec![0; 2048],
            block_light: vec![0; 2048],
            sky_light: has_sky_light.then(|| vec![0; 2048]),
        }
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

    /// `setBlock`, including its random-ticking counter bookkeeping.
    pub fn set_block(&mut self, x: i32, y: i32, z: i32, id: i32) {
        assert!((0..4096).contains(&id), "ArrayIndexOutOfBoundsException: Block.BY_ID[{id}]");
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
        nibble_get(self.sky_light.as_ref().expect("NullPointerException"), x, y, z).expect("ArrayIndexOutOfBoundsException")
    }

    pub fn set_sky_light(&mut self, x: i32, y: i32, z: i32, light: i32) {
        nibble_set(self.sky_light.as_mut().expect("NullPointerException"), x, y, z, light);
    }

    pub fn get_block_light(&self, x: i32, y: i32, z: i32) -> i32 {
        nibble_get(&self.block_light, x, y, z).expect("ArrayIndexOutOfBoundsException")
    }

    pub fn get_metadata(&self, x: i32, y: i32, z: i32) -> i32 {
        nibble_get(&self.data, x, y, z).expect("ArrayIndexOutOfBoundsException")
    }

    pub fn set_metadata(&mut self, x: i32, y: i32, z: i32, metadata: i32) {
        nibble_set(&mut self.data, x, y, z, metadata);
    }

    pub fn set_block_light(&mut self, x: i32, y: i32, z: i32, light: i32) {
        nibble_set(&mut self.block_light, x, y, z, light);
    }

    /// `validateBlockCounters` for a section filled from outside (the client's chunk packets): the block counters are
    /// recounted; ids without a block are erased as vanilla does.
    pub fn recount_blocks(&mut self) {
        let _ = self.validate_block_counters();
    }

    /// `validateBlockCounters`: recounts, and **erases unregistered block ids** (vanilla data loss for ids without
    /// a block, e.g. from mods). Iterates x, then y, then z, like the original.
    fn validate_block_counters(&mut self) -> Result<(), ChunkError> {
        self.non_air = 0;
        self.liquid = 0;
        self.random_ticking = 0;
        for x in 0..16 {
            for y in 0..16 {
                for z in 0..16 {
                    let id = self.try_get_block(x, y, z)?;
                    if id > 0 {
                        match block::by_id(id) {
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
    /// Not vanilla (extension `worldgen`, WG-A4): which world generation config (hash) and engine version made this chunk, saved as
    /// `MCRS.Gen`. `None` = no stamp = the vanilla config of engine version 1 (every chunk of a world that predates the extension).
    /// A chunk keeps its stamp for ever; it is never regenerated.
    pub gen_stamp: Option<GenStamp>,
    /// Not vanilla (extension `worldgen`, chunk blending WG-C2): the chunk was generated inside a blend zone next to chunks of another
    /// config, so its terrain is NOT the pure output of its stamp's config (saved as `Blended` in `MCRS.Gen`). Such a chunk is only
    /// approximated (from its blend summary) when a later config blends with it.
    pub gen_blended: bool,
}

pub use mc_worldgen_config::GenStamp;

/// The key of the generation stamp compound.
const GEN_STAMP_KEY: &str = "MCRS.Gen";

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
    /// `WorldChunk.addBlockEntity` -> `setBlockEntityAt` for a chunk that is not loaded yet: the entity is stored only
    /// if the block there has a block entity (an existing one is marked removed). Positions outside the chunk (vanilla
    /// indexes out of its arrays or stores them at odd places) are not ported.
    pub fn add_block_entity(&mut self, be: BlockEntity, x: i32, y: i32, z: i32) -> Result<(), ChunkError> {
        let (lx, lz) = (x.wrapping_sub(self.x.wrapping_mul(16)), z.wrapping_sub(self.z.wrapping_mul(16)));
        if !(0..16).contains(&lx) || !(0..16).contains(&lz) || !(0..256).contains(&y) {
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
            gen_stamp: None,
            gen_blended: false,
        }
    }

    /// `new WorldChunk(world, blocks, chunkX, chunkZ)`: blocks indexed `x << 11 | z << 7 | y`, height `len / 256`.
    /// Ids are Java bytes (signed); ids of 128 and above would crash the original here (`BY_ID[negative]`).
    pub fn from_blocks(blocks: &[u8], x: i32, z: i32, has_sky_light: bool) -> Self {
        let mut c = Self::empty(x, z);
        let height = (blocks.len() / 256) as i32;
        for bx in 0..16 {
            for bz in 0..16 {
                for y in 0..height {
                    let id = blocks[(bx << 11 | bz << 7 | y) as usize] as i8 as i32;
                    assert!(id >= 0, "ArrayIndexOutOfBoundsException: block id {id} in a generated chunk");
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

    pub fn get_block(&self, x: i32, y: i32, z: i32) -> i32 {
        if y >> 4 >= 16 {
            return 0;
        }
        self.sections[(y >> 4) as usize].as_ref().map_or(0, |s| s.get_block(x, y & 15, z))
    }

    pub fn get_metadata(&self, x: i32, y: i32, z: i32) -> i32 {
        if y >> 4 >= 16 {
            return 0;
        }
        self.sections[(y >> 4) as usize].as_ref().map_or(0, |s| s.get_metadata(x, y & 15, z))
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
    }

    /// [`Chunk::populate_height_map`] without its sky light (the extension `server-relight`: the engine relights the columns whose
    /// height changed). Heights, lowest height and precipitation heights as vanilla.
    pub fn populate_heights_only(&mut self) {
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
    }

    /// `AnvilChunkStorage.writeChunkToNbt` into a new `Level` compound.
    ///
    /// `world_ticks` are all of the world's pending ticks in the order `ServerWorld.getScheduledTicks` visits them
    /// (the ordered set, then the current-tick list); those with x in `[chunkX*16 - 2, chunkX*16 + 16)` and the same
    /// for z (the original's asymmetric margin) are written. No match: no `TileTicks` tag at all.
    pub fn write_nbt(&self, world_time: i64, has_sky_light: bool, world_ticks: &[TickEntry]) -> NbtCompound {
        let mut nbt = NbtCompound::with_expected(11);
        nbt.put_key(crate::nbt_key!("xPos"), Nbt::Int(self.x));
        nbt.put_key(crate::nbt_key!("zPos"), Nbt::Int(self.z));
        nbt.put_key(crate::nbt_key!("LastUpdate"), Nbt::Long(world_time));
        nbt.put_key(crate::nbt_key!("HeightMap"), Nbt::IntArray(self.height_map.clone()));
        nbt.put_key(crate::nbt_key!("TerrainPopulated"), Nbt::Byte(self.terrain_populated as i8));
        nbt.put_key(crate::nbt_key!("InhabitedTime"), Nbt::Long(self.inhabited_time));
        let mut sections = NbtList::new();
        for s in self.sections.iter().flatten() {
            let mut c = NbtCompound::with_expected(7);
            c.put_key(crate::nbt_key!("Y"), Nbt::Byte((s.offset_y >> 4 & 0xFF) as u8 as i8));
            c.put_key(crate::nbt_key!("Blocks"), Nbt::ByteArray(s.blocks.clone()));
            if let Some(add) = &s.add {
                c.put_key(crate::nbt_key!("Add"), Nbt::ByteArray(add.clone()));
            }
            c.put_key(crate::nbt_key!("Data"), Nbt::ByteArray(s.data.clone()));
            c.put_key(crate::nbt_key!("BlockLight"), Nbt::ByteArray(s.block_light.clone()));
            if has_sky_light {
                c.put_key(crate::nbt_key!("SkyLight"), Nbt::ByteArray(s.sky_light.clone().expect("NullPointerException")));
            } else {
                c.put_key(crate::nbt_key!("SkyLight"), Nbt::ByteArray(vec![0; s.block_light.len()]));
            }
            sections.add(Nbt::Compound(c));
        }
        nbt.put_key(crate::nbt_key!("Sections"), Nbt::List(sections));
        nbt.put_key(crate::nbt_key!("Biomes"), Nbt::ByteArray(self.biomes.clone()));
        if let Some(stamp) = &self.gen_stamp {
            nbt.put(GEN_STAMP_KEY, Nbt::Compound(gen_stamp_nbt(stamp, self.gen_blended)));
        }
        // No entities yet (loading refuses chunks that have them). Block entities in the map's order.
        nbt.put_key(crate::nbt_key!("Entities"), Nbt::List(NbtList::new()));
        let mut tile = NbtList::new();
        for (pos, be) in self.block_entities.iter() {
            let (x, z) = ((self.x << 4).wrapping_add(pos.x), (self.z << 4).wrapping_add(pos.z));
            tile.add(Nbt::Compound(be.clone().write_nbt(x, pos.y, z)));
        }
        // the kept ones after the port's, verbatim
        for k in &self.kept_block_entities {
            tile.add(Nbt::Compound(k.nbt.clone()));
        }
        nbt.put_key(crate::nbt_key!("TileEntities"), Nbt::List(tile));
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
        let loaded = create_from_nbt(&mut level, has_sky_light, ticks)?;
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
    Ok(crate::item::by_id(id).map(|_| crate::item::ItemStack { id, size, metadata, nbt }))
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
    let list = take_list(nbt, "Sections")?;
    let mut sections: [Option<Box<Section>>; 16] = Default::default();
    for e in list.elements {
        let mut s = match e {
            Nbt::Compound(s) => s,
            _ => return Err(ChunkError::ClassCast),
        };
        let s = &mut s;
        let y = get_byte(s, "Y")? as i32;
        let mut sec = Section::new(y << 4, has_sky_light);
        sec.blocks = take_byte_array(s, "Blocks")?;
        if s.contains("Add") {
            sec.add = Some(take_byte_array(s, "Add")?);
        }
        sec.data = take_byte_array(s, "Data")?;
        sec.block_light = take_byte_array(s, "BlockLight")?;
        if has_sky_light {
            sec.sky_light = Some(take_byte_array(s, "SkyLight")?);
        }
        sec.validate_block_counters()?;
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
    Ok(c)
}

#[cfg(test)]
mod tests {
    use super::*;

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
                c.put("Data", Nbt::ByteArray(s.data.clone()));
                c.put("BlockLight", Nbt::ByteArray(s.block_light.clone()));
                if has_sky_light {
                    c.put("SkyLight", Nbt::ByteArray(s.sky_light.clone().expect("NullPointerException")));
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
