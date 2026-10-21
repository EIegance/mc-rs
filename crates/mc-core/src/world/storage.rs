//! A world directory on disk: Anvil region files (`region/r.X.Z.mca`, through [`crate::region::RegionFile`]) and
//! `level.dat`. Chunks are read when the world loads one it does not have and written when it unloads or saves one;
//! region files are kept in memory and written back by [`RegionStorage::flush`].

use super::*;
use crate::nbt::{Nbt, NbtList};
use crate::pending_ticks::OrderedTick;
use crate::region::{MemFile, RegionFile};
use mc_jvm::JString;
use std::path::PathBuf;

/// The pending ticks each chunk's save writes, by chunk position, in the ordered set's order ([`World::tick_index`]).
pub(super) type TickIndex = crate::pos_hash::ChunkMap<Vec<crate::chunk::TickEntry>>;
/// Ticks with |x| or |z| below this cannot make `x + 2` wrap.
const TICK_INDEX_BLOCK_LIMIT: i32 = 1 << 30;
/// Chunks with |cx| and |cz| below this have `cx * 16 - 2 .. cx * 16 + 16` without wrapping.
const TICK_INDEX_CHUNK_LIMIT: i32 = 1 << 26;
/// `RegionIo.getRegionFile`: with this many files open, all are closed.
const MAX_OPEN_REGIONS: usize = 256;

/// The region files of one dimension's directory.
pub struct RegionStorage {
    pub dir: PathBuf,
    regions: crate::pos_hash::ChunkMap<RegionFile<MemFile>>,
    dirty: crate::pos_hash::PosSet<(i32, i32)>,
    /// The performance layer's read-ahead and write-behind compression (made on the first write or read-ahead when
    /// the layer is on).
    #[cfg(feature = "perf-layer")]
    io: Option<crate::perf::region_io::RegionIo>,
}

fn now_secs() -> i32 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i32).unwrap_or(0)
}

impl RegionStorage {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            regions: Default::default(),
            dirty: Default::default(),
            #[cfg(feature = "perf-layer")]
            io: None,
        }
    }

    /// Slice M1: the region files held in memory and their bytes (the leak hunt's counters).
    pub fn mem_stats(&self) -> (usize, usize) {
        (self.regions.len(), self.regions.values().map(|r| r.file().data.len()).sum())
    }

    fn path(&self, rx: i32, rz: i32) -> PathBuf {
        self.dir.join("region").join(format!("r.{rx}.{rz}.mca"))
    }

    /// The region file of chunk (cx, cz), opened (from disk, in memory) on first use; `None` when the file is damaged the way
    /// `new RegionFile(file)` throws a runtime exception for (a sector table pointing outside the file, ...). The original
    /// does not cache a file whose constructor threw: `ServerChunkCache.loadChunkFromStorage` catches the exception, prints
    /// it and generates the chunk; a save of a chunk of that region fails with the same exception, is printed and drops
    /// the chunk. The file on disk is never touched (it is not in the map, so nothing flushes it).
    ///
    /// A file that cannot be read for another reason than not existing (a sharing violation by a backup tool or an
    /// antivirus, a permission error) is NOT an empty region: the next flush would overwrite the real file with a new one.
    /// The original's `RandomAccessFile` either opens the file or the write throws; this panics (the server stops, with the
    /// reason) instead of losing the region.
    ///
    /// `RegionIo.getRegionFile`: with 256 files open, they are all closed (here: written when changed, then dropped).
    fn region(&mut self, cx: i32, cz: i32) -> Option<&mut RegionFile<MemFile>> {
        let key = (cx >> 5, cz >> 5);
        if !self.regions.contains_key(&key) {
            if self.regions.len() >= MAX_OPEN_REGIONS {
                self.close_all_regions();
            }
            let path = self.path(key.0, key.1);
            let bytes = match std::fs::read(&path) {
                Ok(b) => b,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
                Err(e) => panic!(
                    "cannot read the region file {}: {e}. Not treating it as an empty region (the next save would overwrite it); \
                     close what holds the file (backup, antivirus, sync tool) and start again",
                    path.display()
                ),
            };
            match RegionFile::open(MemFile::new(bytes), Box::new(now_secs)) {
                Ok(r) => {
                    self.regions.insert(key, r);
                }
                Err(e) => {
                    eprintln!("java.lang.{}: the region file {} is damaged (its chunks are not loaded and nothing is written to it)", e.java_class(), path.display());
                    return None;
                }
            }
        }
        self.regions.get_mut(&key)
    }

    /// `RegionIo.flush()`: every region file closed. Ours are in memory, so the changed ones are written first (and stay open
    /// when that fails); reopening one reads the file just written, the same bytes the original's `RandomAccessFile` holds.
    fn close_all_regions(&mut self) {
        let _ = std::fs::create_dir_all(self.dir.join("region"));
        // (a key that is changed but not open - its write is just being made or queued - stays changed)
        for key in self.dirty.iter().copied().filter(|k| self.regions.contains_key(k)).collect::<Vec<_>>() {
            match self.write_region(key) {
                Ok(()) => {
                    self.dirty.remove(&key);
                }
                Err(e) => eprintln!("Saving the region file {} failed: {e}", self.path(key.0, key.1).display()),
            }
        }
        let dirty = &self.dirty;
        self.regions.retain(|k, _| dirty.contains(k));
    }

    /// Writes one region file: to `<file>.tmp` first, then renamed over the original, so a crash or a full disk in the middle of
    /// the write leaves the old file whole (the bytes are the same as a direct write).
    fn write_region(&self, key: (i32, i32)) -> std::io::Result<()> {
        use std::io::Write;
        let Some(r) = self.regions.get(&key) else { return Ok(()) };
        let path = self.path(key.0, key.1);
        let mut tmp_name = path.file_name().expect("a region file name").to_os_string();
        tmp_name.push(".tmp");
        let tmp = path.with_file_name(tmp_name);
        let result = (|| {
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(&r.file().data)?;
            f.sync_all()?;
            drop(f);
            std::fs::rename(&tmp, &path)
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        result
    }

    /// The chunk's root compound (`{Level: ...}`), if the region file has it.
    pub fn read(&mut self, cx: i32, cz: i32) -> Option<NbtCompound> {
        #[cfg(feature = "perf-layer")]
        {
            // every queued write of the region first (a read sees the writes before it); then a read-ahead of the
            // bytes as they are now, if one was made
            self.apply_pending(Some((cx >> 5, cz >> 5)));
            if let Some(r) = self.io.as_mut().and_then(|io| io.take_read(cx, cz)) {
                return r;
            }
        }
        let r = self.region(cx, cz)?;
        let s = r.chunk_stream(cx & 31, cz & 31)?;
        s.read_nbt().ok().map(|n| n.compound)
    }

    /// Whether the region file has the chunk (opens the region in memory, as a read would; nothing is written).
    pub fn has_chunk(&mut self, cx: i32, cz: i32) -> bool {
        self.region(cx, cz).is_some_and(|r| r.has_chunk(cx & 31, cz & 31).unwrap_or(false))
    }

    /// Writes the chunk's root compound.
    pub fn write(&mut self, cx: i32, cz: i32, root: &NbtCompound) {
        let bytes = crate::nbt::write_ref(&JString::new(), root).expect("chunk NBT encodes");
        self.dirty.insert((cx >> 5, cz >> 5));
        #[cfg(feature = "perf-layer")]
        if let Some(io) = self.layer_io() {
            // compressed by a worker; written in order (as soon as it is ready, at the latest before the region is
            // read, written synchronously or flushed)
            io.queue_write(cx, cz, bytes);
            while self.io.as_ref().is_some_and(|io| io.front_ready()) {
                self.apply_front();
            }
            return;
        }
        match self.region(cx, cz) {
            Some(r) => r.write_chunk_nbt(cx & 31, cz & 31, &bytes).expect("the region file takes the chunk"),
            None => eprintln!("the chunk {cx},{cz} is not saved: its region file is damaged"),
        }
    }

    /// The layer's region IO, made on first use (None: the layer is off).
    #[cfg(feature = "perf-layer")]
    fn layer_io(&mut self) -> Option<&mut crate::perf::region_io::RegionIo> {
        let cfg = crate::perf::config();
        if self.io.is_none() && cfg.enabled {
            self.io = Some(crate::perf::region_io::RegionIo::new(cfg));
        }
        self.io.as_mut()
    }

    /// Applies the oldest queued write: its compressed bytes into the region file (`write_chunk_nbt`'s
    /// `write_chunk`), and drops the read-aheads of the sectors it replaced.
    #[cfg(feature = "perf-layer")]
    fn apply_front(&mut self) {
        let Some(io) = self.io.as_mut() else { return };
        let Some((seq, cx, cz)) = io.pending.pop_front() else { return };
        let data = io.take_write(seq);
        self.apply_write(cx, cz, &data);
    }

    #[cfg(feature = "perf-layer")]
    fn apply_write(&mut self, cx: i32, cz: i32, compressed: &[u8]) {
        let key = (cx >> 5, cz >> 5);
        // (the region may have been closed since the write was queued: it is written again)
        self.dirty.insert(key);
        let Some(r) = self.region(cx, cz) else {
            eprintln!("the chunk {cx},{cz} is not saved: its region file is damaged");
            return;
        };
        let old = r.location(cx & 31, cz & 31).unwrap_or(0);
        r.write_chunk(cx & 31, cz & 31, compressed).expect("the region file takes the chunk");
        let new = r.location(cx & 31, cz & 31).unwrap_or(0);
        if let Some(io) = self.io.as_mut() {
            io.invalidate(cx, cz, key, &[(old >> 8, old & 0xFF), (new >> 8, new & 0xFF)]);
        }
    }

    /// Applies the queued writes of one region (all regions: `None`), in their order.
    #[cfg(feature = "perf-layer")]
    fn apply_pending(&mut self, region: Option<(i32, i32)>) {
        let Some(io) = self.io.as_mut() else { return };
        if io.pending.is_empty() {
            return;
        }
        let (mine, rest): (std::collections::VecDeque<_>, std::collections::VecDeque<_>) =
            std::mem::take(&mut io.pending).into_iter().partition(|&(_, cx, cz)| region.is_none_or(|k| (cx >> 5, cz >> 5) == k));
        io.pending = rest;
        for (seq, cx, cz) in mine {
            let data = self.io.as_mut().unwrap().take_write(seq);
            self.apply_write(cx, cz, &data);
        }
    }

    /// The performance layer: parse the stored chunk on a worker before it is read (nothing if the region does not
    /// have it, or a read-ahead exists).
    #[cfg(feature = "perf-layer")]
    pub fn read_ahead(&mut self, cx: i32, cz: i32) {
        if self.layer_io().is_none_or(|io| io.has_read_ahead(cx, cz)) {
            return;
        }
        self.apply_pending(Some((cx >> 5, cz >> 5)));
        let Some(r) = self.region(cx, cz) else { return };
        let loc = r.location(cx & 31, cz & 31).unwrap_or(0);
        if loc == 0 {
            return;
        }
        let Some(stream) = r.chunk_stream(cx & 31, cz & 31) else { return };
        let span = crate::perf::region_io::Span { region: (cx >> 5, cz >> 5), start: loc >> 8, count: loc & 0xFF };
        self.io.as_mut().unwrap().read_ahead(cx, cz, span, stream);
    }

    /// The layer's counters: (reads, writes).
    #[cfg(feature = "perf-layer")]
    pub fn io_stats(&self) -> Option<(crate::perf::pool::PoolStats, crate::perf::pool::PoolStats)> {
        self.io.as_ref().map(|io| io.stats())
    }

    /// Writes the changed region files to disk (each through a temporary file, see `write_region`). Every file is tried; the
    /// ones that failed stay changed, and the first error is returned.
    pub fn flush(&mut self) -> std::io::Result<()> {
        #[cfg(feature = "perf-layer")]
        self.apply_pending(None);
        if self.dirty.is_empty() {
            return Ok(());
        }
        std::fs::create_dir_all(self.dir.join("region"))?;
        let mut first_error = None;
        for key in self.dirty.iter().copied().collect::<Vec<_>>() {
            match self.write_region(key) {
                Ok(()) => {
                    self.dirty.remove(&key);
                }
                Err(e) => {
                    first_error.get_or_insert(e);
                }
            }
        }
        first_error.map_or(Ok(()), Err)
    }
}

impl World {
    /// A chunk from storage, as the world reads it: its entities go to the saved-entity list (made when the chunk is
    /// loaded), the rest to [`World::reload_saved_chunk`].
    pub(super) fn chunk_from_storage(&mut self, cx: i32, cz: i32) -> Option<NbtCompound> {
        let mut root = self.storage.as_mut()?.read(cx, cz)?;
        // the root is dropped: its Level is moved out, not copied
        let mut level = match root.take("Level")? {
            Nbt::Compound(c) => c,
            _ => return None,
        };
        let entities: Vec<NbtCompound> = level
            .get_list_mut("Entities")
            .map(|l| std::mem::take(&mut l.elements).into_iter().filter_map(|e| if let Nbt::Compound(c) = e { Some(c) } else { None }).collect())
            .unwrap_or_default();
        // put on the existing key: replaced in place, so the compound's iteration order is unchanged
        level.put("Entities", Nbt::List(NbtList::new()));
        // the stored list is the chunk's whole truth: the kept entities are read again from it
        self.foreign_entities.remove(&(cx, cz));
        self.saved_entities.insert((cx, cz), entities);
        Some(level)
    }

    /// The pending ticks [`Chunk::write_nbt`] writes for chunk (cx, cz) - x in `[cx*16 - 2, cx*16 + 16)`, the same for
    /// z, with its wrapping arithmetic - in the order of the world's ordered set: the same subsequence `write_nbt`
    /// would pick from all of them (it filters again and keeps every one), without copying the whole set per chunk.
    /// With an index ([`World::tick_index`]) and a chunk where no arithmetic wraps, the index's bucket.
    pub(super) fn chunk_ticks(&self, cx: i32, cz: i32, index: Option<&TickIndex>) -> Vec<crate::chunk::TickEntry> {
        if let Some(ix) = index {
            if cx.abs() < TICK_INDEX_CHUNK_LIMIT && cz.abs() < TICK_INDEX_CHUNK_LIMIT {
                return ix.get(&(cx, cz)).cloned().unwrap_or_default();
            }
        }
        let x0 = (cx << 4).wrapping_sub(2);
        let x1 = x0.wrapping_add(16 + 2);
        let z0 = (cz << 4).wrapping_sub(2);
        let z1 = z0.wrapping_add(16 + 2);
        let wanted = |t: &crate::chunk::TickEntry| t.x >= x0 && t.x < x1 && t.z >= z0 && t.z < z1;
        if self.tick_buckets_usable(cx, cz) {
            // x in [cx*16 - 2, cx*16 + 16): the ticks of chunk cx and the last two columns of chunk cx - 1 (the same for
            // z), sorted back into the set's order (a total order while no priority is wild)
            let mut v: Vec<OrderedTick> = Vec::new();
            for k in [(cx - 1, cz - 1), (cx, cz - 1), (cx - 1, cz), (cx, cz)] {
                v.extend(self.ticks.chunk_list(k).filter(|o| wanted(&o.0)));
            }
            v.sort();
            let out: Vec<crate::chunk::TickEntry> = v.into_iter().map(|o| o.0).collect();
            debug_assert_eq!(out, self.scheduled_ticks().filter(|t| wanted(t)).copied().collect::<Vec<_>>(), "chunk {cx},{cz}'s tick buckets");
            return out;
        }
        self.scheduled_ticks().filter(|t| wanted(t)).copied().collect()
    }

    /// Whether [`World::chunk_ticks`] can take chunk (cx, cz)'s ticks from the chunk buckets: no wild priority, and no
    /// wrapping arithmetic for the chunk.
    pub(super) fn tick_buckets_usable(&self, cx: i32, cz: i32) -> bool {
        !self.ticks.wild_priority() && cx.abs() < TICK_INDEX_CHUNK_LIMIT && cz.abs() < TICK_INDEX_CHUNK_LIMIT
    }

    /// The pending ticks by the chunks whose saves write them (see [`World::chunk_ticks`]), in one pass over the ordered
    /// set: a tick at x belongs to chunks x >> 4 ..= (x + 2) >> 4 (and the same for z). None when a tick is so far out
    /// that `x + 2` could wrap (then every chunk filters the whole set). Valid until the tick set changes.
    pub(super) fn tick_index(&self) -> Option<TickIndex> {
        let mut ix: TickIndex = TickIndex::default();
        for t in self.scheduled_ticks() {
            if t.x.abs() >= TICK_INDEX_BLOCK_LIMIT || t.z.abs() >= TICK_INDEX_BLOCK_LIMIT {
                return None;
            }
            for cx in (t.x >> 4)..=((t.x + 2) >> 4) {
                for cz in (t.z >> 4)..=((t.z + 2) >> 4) {
                    ix.entry((cx, cz)).or_default().push(*t);
                }
            }
        }
        Some(ix)
    }

    /// A fingerprint of the tick set, to check that it did not change while an index of it was in use.
    pub(super) fn tick_set_stamp(&self) -> (usize, u64) {
        (self.ticks.len(), self.next_tick_id)
    }

    /// The chunk and its entities as the chunk storage writes them (`{Level: {..., Entities: [...]}}`); its pending
    /// ticks from an index of the current tick set when one is given.
    pub(super) fn chunk_root_indexed(&self, cx: i32, cz: i32, entities: &[NbtCompound], index: Option<&TickIndex>) -> NbtCompound {
        let ticks = self.chunk_ticks(cx, cz, index);
        let mut level = self.chunks[&(cx, cz)].write_nbt(self.time, self.has_sky_light, &ticks);
        let mut list = NbtList::new();
        for e in entities {
            list.elements.push(Nbt::Compound(e.clone()));
        }
        // the kept entities of the port's unknown kinds, after the port's own, unchanged
        for e in self.foreign_entities.get(&(cx, cz)).into_iter().flatten() {
            list.elements.push(Nbt::Compound(e.clone()));
        }
        level.put("Entities", Nbt::List(list));
        let mut root = NbtCompound::new();
        root.put("Level", Nbt::Compound(level));
        root
    }

    /// The saved entities of a loaded chunk (`saveEntities`: section by section, in list order).
    fn chunk_entities_nbt(&self, cx: i32, cz: i32) -> Vec<NbtCompound> {
        let mut out = Vec::new();
        if let Some(s) = self.entity_sections.get(&(cx, cz)) {
            for list in s.iter() {
                for en in list {
                    if let Some(e) = self.entity_map.get(&en.id) {
                        if !e.base().removed {
                            if let Some(n) = crate::entity_nbt::write_entity_for_chunk(self, e) {
                                out.push(n);
                            }
                        }
                    }
                }
            }
        }
        out
    }

    /// The chunk (cx, cz) and its entities as a save writes them (`{Level: {..., Entities: [...]}}`), for tests that compare
    /// the saved bytes with the original's.
    pub fn saved_chunk_root(&self, cx: i32, cz: i32) -> NbtCompound {
        let ents = self.chunk_entities_nbt(cx, cz);
        self.chunk_root_indexed(cx, cz, &ents, None)
    }

    /// `ServerChunkCache.saveChunks(true)`: every loaded chunk and its entities to storage, then the files to disk.
    pub fn save_all_chunks(&mut self) -> std::io::Result<()> {
        self.touch_saved_tags();
        if self.storage.is_none() {
            return Ok(());
        }
        let mut keys: Vec<(i32, i32)> = self.chunks.keys().copied().collect();
        keys.sort();
        // (nothing below changes the pending ticks: one index serves every chunk)
        // (the chunk buckets serve every chunk unless a priority is wild: then one index of the set)
        let index = if self.ticks.wild_priority() { self.tick_index() } else { None };
        let stamp = self.tick_set_stamp();
        for (cx, cz) in keys {
            let ents = self.chunk_entities_nbt(cx, cz);
            let root = self.chunk_root_indexed(cx, cz, &ents, index.as_ref());
            self.storage.as_mut().unwrap().write(cx, cz, &root);
        }
        debug_assert_eq!(stamp, self.tick_set_stamp(), "the pending ticks changed while saving");
        self.storage.as_mut().unwrap().flush()
    }

    /// level.dat for the running world (`WorldData.writeNbt`, no player data): the new-world fields with the world's
    /// time and weather.
    pub fn level_dat(&self, level: &crate::level::NewLevel) -> Vec<u8> {
        self.level_dat_with_player(level, None)
    }

    /// [`World::level_dat`] with the single-player data (`WorldData.writeNbt(nbt, playerData)`: a `Player` compound after the
    /// game rules, when the integrated server's player manager has one).
    pub fn level_dat_with_player(&self, level: &crate::level::NewLevel, player: Option<&NbtCompound>) -> Vec<u8> {
        let mut root = level.to_nbt();
        let mut d = root.get_compound("Data").cloned().unwrap_or_default();
        d.put("SpawnX", Nbt::Int(self.spawn_point.0));
        d.put("SpawnY", Nbt::Int(self.spawn_point.1));
        d.put("SpawnZ", Nbt::Int(self.spawn_point.2));
        d.put("Time", Nbt::Long(self.time));
        d.put("DayTime", Nbt::Long(self.day_time));
        d.put("rainTime", Nbt::Int(self.weather.rain_time));
        d.put("raining", Nbt::Byte(self.weather.raining as i8));
        d.put("thunderTime", Nbt::Int(self.weather.thunder_time));
        d.put("thundering", Nbt::Byte(self.weather.thundering as i8));
        // (the rules, a TreeMap: key order)
        let mut rules = NbtCompound::new();
        for (k, v) in self.game_rules.iter() {
            rules.put(k.as_str(), Nbt::String(JString::from(v.as_str())));
        }
        d.put("GameRules", Nbt::Compound(rules));
        if let Some(p) = player {
            d.put("Player", Nbt::Compound(p.clone()));
        }
        root.put("Data", Nbt::Compound(d));
        let raw = crate::nbt::write(&crate::nbt::NamedCompound { name: JString::new(), compound: root }).expect("level.dat");
        crate::compression::gzip_compress(&raw)
    }
}

#[cfg(test)]
mod tests {
    //! Entities and block entities the port cannot read are kept verbatim through load and save (D144): the port's own
    //! pig is made and saved by the port, the others come back byte-identical, after the port's entities, in order.
    use super::*;
    use crate::chunk::Chunk;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mc-kept-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn doubles(v: &[f64]) -> Nbt {
        let mut l = NbtList::new();
        for x in v {
            l.add(Nbt::Double(*x));
        }
        Nbt::List(l)
    }

    fn floats(v: &[f32]) -> Nbt {
        let mut l = NbtList::new();
        for x in v {
            l.add(Nbt::Float(*x));
        }
        Nbt::List(l)
    }

    /// An entity as the original writes it: the `Entity.writeNbt` fields, then the kind's own.
    fn entity(id: &str, x: f64, y: f64, z: f64) -> NbtCompound {
        let mut n = NbtCompound::new();
        n.put("id", Nbt::String(JString::from(id)));
        n.put("Pos", doubles(&[x, y, z]));
        n.put("Motion", doubles(&[0.0, 0.0, 0.0]));
        n.put("Rotation", floats(&[90.0, 0.0]));
        n.put("FallDistance", Nbt::Float(0.0));
        n.put("Fire", Nbt::Short(-1));
        n.put("Air", Nbt::Short(300));
        n.put("OnGround", Nbt::Byte(1));
        n.put("Dimension", Nbt::Int(0));
        n.put("Invulnerable", Nbt::Byte(0));
        n.put("PortalCooldown", Nbt::Int(0));
        n.put("UUIDMost", Nbt::Long(7));
        n.put("UUIDLeast", Nbt::Long(9));
        n
    }

    fn leash_knot(x: i32, y: i32, z: i32) -> NbtCompound {
        let mut n = entity("LeashKnot", x as f64, y as f64, z as f64);
        n.put("TileX", Nbt::Int(x));
        n.put("TileY", Nbt::Int(y));
        n.put("TileZ", Nbt::Int(z));
        n
    }

    /// A block entity of an id the port does not read (no 1.6.4 id: `TileEntity` registers 19 others).
    fn unknown_tile(x: i32, y: i32, z: i32) -> NbtCompound {
        let mut n = NbtCompound::new();
        n.put("id", Nbt::String(JString::from("ExampleMod:Thing")));
        n.put("x", Nbt::Int(x));
        n.put("y", Nbt::Int(y));
        n.put("z", Nbt::Int(z));
        n.put("Charge", Nbt::Int(12));
        n
    }

    /// A chunk root as the original saves it: the chunk's own fields (no entities), then the given lists.
    fn chunk_root(cx: i32, cz: i32, entities: Vec<NbtCompound>, tiles: Vec<NbtCompound>) -> NbtCompound {
        let mut level = Chunk::empty(cx, cz).write_nbt(0, true, &[]);
        let mut el = NbtList::new();
        for e in entities {
            el.add(Nbt::Compound(e));
        }
        level.put("Entities", Nbt::List(el));
        let mut tl = NbtList::new();
        for t in tiles {
            tl.add(Nbt::Compound(t));
        }
        level.put("TileEntities", Nbt::List(tl));
        let mut root = NbtCompound::new();
        root.put("Level", Nbt::Compound(level));
        root
    }

    fn bytes(n: &NbtCompound) -> Vec<u8> {
        crate::nbt::write_ref(&JString::new(), n).expect("compound encodes")
    }

    fn list_of(root: &NbtCompound, key: &str) -> Vec<NbtCompound> {
        let level = root.get_compound("Level").expect("a Level");
        level
            .get_list(key)
            .map(|l| l.elements.iter().filter_map(|e| if let Nbt::Compound(c) = e { Some(c.clone()) } else { None }).collect())
            .unwrap_or_default()
    }

    fn id_of(n: &NbtCompound) -> String {
        match n.get("id") {
            Some(Nbt::String(s)) => s.to_string(),
            _ => panic!("no id"),
        }
    }

    fn assert_same(got: &[NbtCompound], want: &[NbtCompound]) {
        assert_eq!(got.len(), want.len(), "count");
        for (g, w) in got.iter().zip(want) {
            assert_eq!(bytes(g), bytes(w), "{} changed", id_of(w));
        }
    }

    /// Chunk (cx, 0) with blocks' positions inside it: a pig (the port's) and four entities of unported kinds, and one
    /// unported block entity. Returns the root, the four unported entities and the block entity.
    fn sample(cx: i32) -> (NbtCompound, Vec<NbtCompound>, NbtCompound) {
        let (ox, bx) = ((cx * 16) as f64, cx * 16);
        let pig = entity("Pig", ox + 1.5, 64.0, 1.5);
        // (a villager is the port's own now)
        let boat = entity("ExampleMod:Ghost", ox + 3.5, 64.0, 3.5);
        let bottle = entity("ExampleMod:Ghost", ox + 2.0, 65.0, 2.0);
        let minecart = entity("ExampleMod:Ghost", ox + 4.5, 64.0, 4.5);
        let foreign = vec![boat, bottle, leash_knot(bx + 6, 64, 6), minecart];
        let tile = unknown_tile(bx + 5, 64, 7);
        let mut entities = vec![pig];
        entities.extend(foreign.iter().cloned());
        (chunk_root(cx, 0, entities, vec![tile.clone()]), foreign, tile)
    }

    #[test]
    fn unported_entities_and_block_entities_come_back_byte_identical() {
        let dir = scratch("save");
        let (root, foreign, tile) = sample(0);
        let mut storage = RegionStorage::new(&dir);
        storage.write(0, 0, &root);
        storage.flush().unwrap();

        let mut w = World::new(true);
        w.storage = Some(RegionStorage::new(&dir));
        w.load_chunk(0, 0);
        assert!(w.has_chunk(0, 0));
        assert_eq!(w.foreign_entities[&(0, 0)].len(), 4, "the four unported entities are kept, the pig is the port's");
        assert_eq!(w.chunks[&(0, 0)].kept_block_entities.len(), 1);
        w.save_all_chunks().unwrap();

        let back = RegionStorage::new(&dir).read(0, 0).expect("the chunk is saved");
        let entities = list_of(&back, "Entities");
        assert_eq!(entities.len(), 5);
        assert_eq!(id_of(&entities[0]), "Pig", "the port's entity comes first");
        assert_same(&entities[1..], &foreign);
        assert_same(&list_of(&back, "TileEntities"), &[tile]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_kept_block_entity_leaves_with_its_block() {
        let dir = scratch("block");
        let (root, foreign, _) = sample(0);
        let mut storage = RegionStorage::new(&dir);
        storage.write(0, 0, &root);
        storage.flush().unwrap();

        let mut w = World::new(true);
        w.storage = Some(RegionStorage::new(&dir));
        w.load_chunk(0, 0);
        // a chest is placed on the kept block entity's position, then removed: BlockWithBlockEntity.onRemoved
        // removes the block entity there, kept or not
        assert!(w.set_block_with_metadata(5, 64, 7, 54, 0, 3));
        assert!(w.set_block_with_metadata(5, 64, 7, 0, 0, 3));
        assert!(w.chunks[&(0, 0)].kept_block_entities.is_empty());
        w.save_all_chunks().unwrap();

        let back = RegionStorage::new(&dir).read(0, 0).expect("the chunk is saved");
        assert!(list_of(&back, "TileEntities").is_empty());
        assert_same(&list_of(&back, "Entities")[1..], &foreign);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn kept_entities_survive_an_unload_and_a_reload() {
        let dir = scratch("unload");
        // the sample's entities and block entity, in chunk (100, 0) (far from the spawn point, so it unloads)
        let (root, foreign, tile) = sample(100);
        let mut storage = RegionStorage::new(&dir);
        storage.write(100, 0, &root);
        storage.flush().unwrap();

        let mut w = World::new(true);
        w.storage = Some(RegionStorage::new(&dir));
        w.load_chunk(100, 0);
        w.queue_chunk_unload(100, 0);
        w.chunk_cache_tick();
        assert!(!w.has_chunk(100, 0), "the chunk unloaded");
        w.load_chunk(100, 0);
        assert_eq!(w.foreign_entities[&(100, 0)].len(), 4, "not doubled by the reload");
        w.save_all_chunks().unwrap();
        let back = RegionStorage::new(&dir).read(100, 0).expect("the chunk is saved");
        assert_same(&list_of(&back, "Entities")[1..], &foreign);
        assert_same(&list_of(&back, "TileEntities"), &[tile]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn kept_entities_survive_an_in_memory_unload() {
        // without a world directory the unloaded chunk waits in memory (saved_entities / saved_chunks)
        let dir = scratch("memory");
        let (root, foreign, tile) = sample(0);
        let mut storage = RegionStorage::new(&dir);
        storage.write(0, 0, &root);
        storage.flush().unwrap();

        let mut w = World::new(true);
        w.storage = Some(RegionStorage::new(&dir));
        w.load_chunk(0, 0);
        w.storage = None;
        w.spawn_point = (1000, 64, 1000);
        w.queue_chunk_unload(0, 0);
        w.chunk_cache_tick();
        assert!(!w.has_chunk(0, 0));
        w.load_chunk(0, 0);
        assert_eq!(w.foreign_entities[&(0, 0)].len(), 4);
        assert_eq!(w.chunks[&(0, 0)].kept_block_entities.len(), 1);
        // back on disk: the same as the stored chunk
        w.storage = Some(RegionStorage::new(&dir));
        w.save_all_chunks().unwrap();
        let back = RegionStorage::new(&dir).read(0, 0).expect("the chunk is saved");
        let entities = list_of(&back, "Entities");
        assert_eq!(id_of(&entities[0]), "Pig");
        assert_same(&entities[1..], &foreign);
        assert_same(&list_of(&back, "TileEntities"), &[tile]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_player_in_a_chunk_is_not_written_into_it() {
        // EntityPlayerMP sits in its chunk's entity list but has no registry key: writeToNBTOptional is false, so the chunk
        // is saved without it (the player's own file, players/<name>.dat, holds it). Saving with a player online must not panic.
        let dir = scratch("player");
        let mut storage = RegionStorage::new(&dir);
        storage.write(0, 0, &chunk_root(0, 0, Vec::new(), Vec::new()));
        storage.flush().unwrap();
        let mut w = World::new(true);
        w.storage = Some(RegionStorage::new(&dir));
        w.load_chunk(0, 0);
        let p = w.new_server_player("Steve", (8, 64, 8), 0, 0);
        assert!(w.add_entity_id(crate::entity::Entity::Player(Box::new(p))).is_some(), "the player is added");
        assert!(w.chunk_entities_nbt(0, 0).is_empty(), "the player is not an entity record");
        w.save_all_chunks().unwrap();
        let back = RegionStorage::new(&dir).read(0, 0).expect("the chunk is saved");
        assert!(list_of(&back, "Entities").is_empty(), "the chunk holds no player");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_tick_index_picks_what_write_nbt_picks() {
        // ticks around chunk borders (both signs, the -2 / +16 margins) and far out (the wrapping fallbacks): every
        // chunk's save from the index (and from the per-chunk filter) equals the save from the whole ordered set
        let mut w = World::new(true);
        let chunks: Vec<(i32, i32)> =
            (-3..=3).flat_map(|x| (-3..=3).map(move |z| (x, z))).chain([((1 << 26) + 5, 0), (-(1 << 27), 3), (0, i32::MAX >> 4)]).collect();
        for &(cx, cz) in &chunks {
            w.insert_chunk(Chunk::empty(cx, cz));
        }
        let rnd = mc_jvm::JavaRandom::new(42);
        let add = |w: &mut World, x: i32, z: i32| {
            let t = crate::chunk::TickEntry {
                block: 8 + rnd.next_int_bounded(4),
                x,
                y: rnd.next_int_bounded(256),
                z,
                time: rnd.next_int_bounded(50) as i64,
                priority: rnd.next_int_bounded(3) - 1,
            };
            w.restore_scheduled_tick(t);
        };
        for _ in 0..3000 {
            add(&mut w, rnd.next_int_bounded(120) - 60, rnd.next_int_bounded(120) - 60);
        }
        for x in [-50, -49, -48, -47, -34, -33, -32, -31, -18, -17, -16, -15, -2, -1, 0, 1, 14, 15, 16, 17, 18, 30, 31, 32, 33, 34, 46, 47, 48, 49, 50] {
            add(&mut w, x, x);
            add(&mut w, x, -x);
            add(&mut w, x, 7);
        }
        let all: Vec<crate::chunk::TickEntry> = w.scheduled_ticks().copied().collect();
        let check = |w: &World, index: Option<&TickIndex>| {
            for &(cx, cz) in &chunks {
                let want = bytes(&w.chunks[&(cx, cz)].write_nbt(w.time, true, &all));
                let ticks = w.chunk_ticks(cx, cz, index);
                assert_eq!(bytes(&w.chunks[&(cx, cz)].write_nbt(w.time, true, &ticks)), want, "chunk {cx},{cz}");
                assert_eq!(bytes(&w.chunk_root_indexed(cx, cz, &[], index)), bytes(&w.chunk_root_indexed(cx, cz, &[], None)), "chunk {cx},{cz}");
            }
        };
        let index = w.tick_index().expect("no tick is far out");
        assert!(index.values().map(|v| v.len()).sum::<usize>() > all.len(), "border ticks belong to several chunks");
        check(&w, Some(&index));
        check(&w, None);
        // ticks far out: no index; the far chunks' wrapping selection still matches
        add(&mut w, i32::MAX - 1, 5);
        add(&mut w, i32::MIN + 3, 20);
        add(&mut w, 7, i32::MAX - 3);
        assert!(w.tick_index().is_none());
        let check_all = |w: &World| {
            let all: Vec<crate::chunk::TickEntry> = w.scheduled_ticks().copied().collect();
            for &(cx, cz) in &chunks {
                let want = bytes(&w.chunks[&(cx, cz)].write_nbt(w.time, true, &all));
                assert_eq!(bytes(&w.chunks[&(cx, cz)].write_nbt(w.time, true, &w.chunk_ticks(cx, cz, None))), want, "chunk {cx},{cz}");
            }
        };
        check_all(&w);
        // the chunk buckets follow the ticks leaving the set (doScheduledTicks takes the first ones)
        for _ in 0..1500 {
            w.ticks.pop_first();
        }
        assert!(w.tick_buckets_usable(0, 0));
        check_all(&w);
        // a wild priority (`priority - other.priority` can wrap): the buckets are not used, the set is filtered
        let t = crate::chunk::TickEntry { block: 8, x: 3, y: 4, z: 5, time: 10, priority: i32::MAX };
        w.restore_scheduled_tick(t);
        w.restore_scheduled_tick(crate::chunk::TickEntry { priority: i32::MIN, ..t });
        assert!(!w.tick_buckets_usable(0, 0));
        check_all(&w);
    }
}

#[cfg(test)]
mod region_safety {
    //! Region files on disk: unreadable and damaged files are never treated as empty ones that a save then overwrites,
    //! a write goes through a temporary file, and at most `MAX_OPEN_REGIONS` files are held (`RegionIo`).
    use super::*;
    use crate::chunk::Chunk;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mc-regions-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn root(cx: i32, cz: i32) -> NbtCompound {
        let level = Chunk::empty(cx, cz).write_nbt(0, true, &[]);
        let mut root = NbtCompound::new();
        root.put("Level", Nbt::Compound(level));
        root
    }

    fn xpos(root: &NbtCompound) -> i32 {
        match root.get_compound("Level").and_then(|l| l.get("xPos")) {
            Some(Nbt::Int(v)) => *v,
            other => panic!("xPos: {other:?}"),
        }
    }

    #[test]
    fn a_missing_region_file_is_an_empty_region() {
        let dir = scratch("missing");
        let mut s = RegionStorage::new(&dir);
        assert!(s.read(3, 4).is_none());
        assert!(!s.has_chunk(3, 4));
        // nothing was written by looking
        assert!(!dir.join("region").exists());
    }

    #[test]
    #[should_panic(expected = "cannot read the region file")]
    fn an_unreadable_region_file_stops_instead_of_becoming_an_empty_region() {
        let dir = scratch("unreadable");
        // a directory where the file should be: reading it fails with something other than "not found"
        std::fs::create_dir_all(dir.join("region").join("r.0.0.mca")).unwrap();
        let mut s = RegionStorage::new(&dir);
        let _ = s.read(0, 0);
    }

    #[test]
    fn a_flush_goes_through_a_temporary_file_and_keeps_the_old_file_when_it_fails() {
        let dir = scratch("atomic");
        let mut s = RegionStorage::new(&dir);
        s.write(1, 2, &root(1, 2));
        s.flush().unwrap();
        let file = dir.join("region").join("r.0.0.mca");
        let first = std::fs::read(&file).unwrap();
        assert_eq!(first, s.regions[&(0, 0)].file().data, "the file is the region's bytes");
        assert!(!dir.join("region").join("r.0.0.mca.tmp").exists(), "no temporary file is left");
        // the temporary name is taken by a directory: the write fails, the real file is not touched, the region stays changed
        std::fs::create_dir(dir.join("region").join("r.0.0.mca.tmp")).unwrap();
        s.write(5, 6, &root(5, 6));
        assert!(s.flush().is_err());
        assert_eq!(std::fs::read(&file).unwrap(), first);
        std::fs::remove_dir(dir.join("region").join("r.0.0.mca.tmp")).unwrap();
        s.flush().unwrap();
        let second = std::fs::read(&file).unwrap();
        assert_ne!(second, first);
        // a new storage reads both chunks back
        let mut again = RegionStorage::new(&dir);
        assert_eq!(xpos(&again.read(1, 2).unwrap()), 1);
        assert_eq!(xpos(&again.read(5, 6).unwrap()), 5);
    }

    #[test]
    fn a_damaged_region_file_loads_no_chunks_and_is_never_overwritten() {
        let dir = scratch("damaged");
        std::fs::create_dir_all(dir.join("region")).unwrap();
        // a sector table whose first entry points at sector -1: `ArrayIndexOutOfBoundsException` in `new RegionFile`
        let mut bytes = vec![0u8; 8192];
        bytes[..4].copy_from_slice(&0xFFFF_FF01u32.to_be_bytes());
        let file = dir.join("region").join("r.0.0.mca");
        std::fs::write(&file, &bytes).unwrap();
        let mut s = RegionStorage::new(&dir);
        assert!(s.read(0, 0).is_none());
        assert!(!s.has_chunk(0, 0));
        // a save of a chunk of that region is dropped (as the original's throws and prints), the file stays as it is
        s.write(1, 1, &root(1, 1));
        s.flush().unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), bytes);
        assert!(s.read(1, 1).is_none());
        // the other regions work
        s.write(40, 0, &root(40, 0));
        s.flush().unwrap();
        assert_eq!(xpos(&s.read(40, 0).unwrap()), 40);
    }

    #[test]
    fn at_most_256_regions_are_held_and_nothing_changed_is_lost() {
        let dir = scratch("evict");
        let mut s = RegionStorage::new(&dir);
        // 300 regions, written but not flushed: the 257th open file closes them all (writing the changed ones)
        for i in 0..300 {
            s.write(i * 32, 0, &root(i * 32, 0));
            assert!(s.regions.len() <= MAX_OPEN_REGIONS, "{} regions held", s.regions.len());
        }
        for i in 0..300 {
            let r = s.read(i * 32, 0).unwrap_or_else(|| panic!("region {i} lost its chunk"));
            assert_eq!(xpos(&r), i * 32);
            assert!(s.regions.len() <= MAX_OPEN_REGIONS);
        }
        s.flush().unwrap();
        let files = std::fs::read_dir(dir.join("region")).unwrap().count();
        assert_eq!(files, 300, "one file per region, no temporary files");
        let mut again = RegionStorage::new(&dir);
        for i in 0..300 {
            assert_eq!(xpos(&again.read(i * 32, 0).unwrap()), i * 32);
        }
    }

    #[test]
    fn closing_and_reopening_a_region_gives_the_same_bytes() {
        // the same writes with and without a close in between: identical files
        let write_all = |dir: &PathBuf, close_between: bool| {
            let mut s = RegionStorage::new(dir);
            for (i, (cx, cz)) in [(0, 0), (1, 0), (0, 1), (31, 31), (1, 0), (2, 2)].into_iter().enumerate() {
                s.write(cx, cz, &root(cx, cz));
                if close_between && i % 2 == 1 {
                    s.close_all_regions();
                }
            }
            s.flush().unwrap();
            std::fs::read(dir.join("region").join("r.0.0.mca")).unwrap()
        };
        let (a, b) = (scratch("same-a"), scratch("same-b"));
        let (ra, rb) = (write_all(&a, false), write_all(&b, true));
        // (the save times come from the clock: compare the sector table and the sectors, not the times)
        assert_eq!(ra.len(), rb.len());
        assert_eq!(ra[..4096], rb[..4096]);
        assert_eq!(ra[8192..], rb[8192..]);
    }
}

#[cfg(test)]
mod chunk_tick_tests {
    //! `World::chunk_ticks` takes a chunk's pending ticks from the per-chunk buckets: the same subsequence of the ordered set the
    //! plain filter would pick (D239: the bucket path was only cross-checked by a debug assertion).
    use super::*;
    use crate::chunk::StoredTick;

    fn world_with_ticks() -> World {
        let mut w = World::new(false);
        let mut n = 0;
        // positions around the borders of chunks (0, 0), (1, 0), (0, 1), (1, 1), (-1, -1): the ticks at x or z in the last two
        // columns of a chunk belong to the save of the neighbour at its low side too
        for &x in &[-3, -2, -1, 0, 1, 13, 14, 15, 16, 17, 18, 30, 31, 32] {
            for &z in &[-2, 0, 14, 15, 16, 17, 31, 32] {
                n += 1;
                let t = StoredTick { block: 1 + (n % 5), x, y: 64 + (n % 3), z, delay: 1 + (n % 7), priority: n % 4 - 2 };
                w.load_scheduled_tick(&t);
            }
        }
        w
    }

    #[test]
    fn chunk_ticks_from_the_buckets_equal_the_filter() {
        let w = world_with_ticks();
        let mut some = 0;
        for cx in -1..=2 {
            for cz in -1..=2 {
                let (x0, z0) = ((cx << 4) - 2, (cz << 4) - 2);
                let want: Vec<crate::chunk::TickEntry> =
                    w.scheduled_ticks().filter(|t| t.x >= x0 && t.x < x0 + 18 && t.z >= z0 && t.z < z0 + 18).copied().collect();
                assert!(w.tick_buckets_usable(cx, cz));
                let got = w.chunk_ticks(cx, cz, None);
                assert_eq!(got, want, "chunk ({cx}, {cz}) from the buckets");
                if !want.is_empty() {
                    some += 1;
                }
                if let Some(ix) = w.tick_index() {
                    assert_eq!(w.chunk_ticks(cx, cz, Some(&ix)), want, "chunk ({cx}, {cz}) from the index");
                }
            }
        }
        assert_eq!(some, 16);
    }
}
