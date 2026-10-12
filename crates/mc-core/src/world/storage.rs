//! A world directory on disk: Anvil region files (`region/r.X.Z.mca`, through [`crate::region::RegionFile`]) and
//! `level.dat`. Chunks are read when the world loads one it does not have and written when it unloads or saves one;
//! region files are kept in memory and written back by [`RegionStorage::flush`].

use super::*;
use crate::nbt::{Nbt, NbtList};
use crate::region::{MemFile, RegionFile};
use mc_jvm::JString;
use std::path::PathBuf;

/// The region files of one dimension's directory.
pub struct RegionStorage {
    pub dir: PathBuf,
    regions: HashMap<(i32, i32), RegionFile<MemFile>>,
    dirty: std::collections::HashSet<(i32, i32)>,
}

fn now_secs() -> i32 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i32).unwrap_or(0)
}

impl RegionStorage {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into(), regions: HashMap::new(), dirty: Default::default() }
    }

    fn path(&self, rx: i32, rz: i32) -> PathBuf {
        self.dir.join("region").join(format!("r.{rx}.{rz}.mca"))
    }

    fn region(&mut self, cx: i32, cz: i32) -> &mut RegionFile<MemFile> {
        let key = (cx >> 5, cz >> 5);
        if !self.regions.contains_key(&key) {
            let bytes = std::fs::read(self.path(key.0, key.1)).unwrap_or_default();
            let r = RegionFile::open(MemFile::new(bytes), Box::new(now_secs)).expect("a readable region file");
            self.regions.insert(key, r);
        }
        self.regions.get_mut(&key).unwrap()
    }

    /// The chunk's root compound (`{Level: ...}`), if the region file has it.
    pub fn read(&mut self, cx: i32, cz: i32) -> Option<NbtCompound> {
        let r = self.region(cx, cz);
        let s = r.chunk_stream(cx & 31, cz & 31)?;
        s.read_nbt().ok().map(|n| n.compound)
    }

    /// Writes the chunk's root compound.
    pub fn write(&mut self, cx: i32, cz: i32, root: &NbtCompound) {
        let bytes = crate::nbt::write_ref(&JString::new(), root).expect("chunk NBT encodes");
        self.region(cx, cz).write_chunk_nbt(cx & 31, cz & 31, &bytes).expect("the region file takes the chunk");
        self.dirty.insert((cx >> 5, cz >> 5));
    }

    /// Writes the changed region files to disk.
    pub fn flush(&mut self) -> std::io::Result<()> {
        std::fs::create_dir_all(self.dir.join("region"))?;
        for key in std::mem::take(&mut self.dirty) {
            let data = self.regions[&key].file().data.clone();
            std::fs::write(self.path(key.0, key.1), data)?;
        }
        Ok(())
    }
}

impl World {
    /// A chunk from storage, as the world reads it: its entities go to the saved-entity list (made when the chunk is
    /// loaded), the rest to [`World::reload_saved_chunk`].
    pub(super) fn chunk_from_storage(&mut self, cx: i32, cz: i32) -> Option<NbtCompound> {
        let root = self.storage.as_mut()?.read(cx, cz)?;
        let mut level = root.get_compound("Level")?.clone();
        let entities: Vec<NbtCompound> = level
            .get_list("Entities")
            .map(|l| l.elements.iter().filter_map(|e| if let Nbt::Compound(c) = e { Some(c.clone()) } else { None }).collect())
            .unwrap_or_default();
        level.put("Entities", Nbt::List(NbtList::new()));
        self.saved_entities.insert((cx, cz), entities);
        Some(level)
    }

    /// The chunk and its entities as the chunk storage writes them (`{Level: {..., Entities: [...]}}`).
    pub(super) fn chunk_root(&self, cx: i32, cz: i32, entities: &[NbtCompound]) -> NbtCompound {
        let ticks: Vec<crate::chunk::TickEntry> = self.scheduled_ticks().copied().collect();
        let mut level = self.chunks[&(cx, cz)].write_nbt(self.time, self.has_sky_light, &ticks);
        let mut list = NbtList::new();
        for e in entities {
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
                for id in list {
                    if let Some(e) = self.entity_map.get(id) {
                        if !e.base().removed {
                            if let Some(n) = crate::entity_nbt::write_entity(e) {
                                out.push(n);
                            }
                        }
                    }
                }
            }
        }
        out
    }

    /// `ServerChunkCache.saveChunks(true)`: every loaded chunk and its entities to storage, then the files to disk.
    pub fn save_all_chunks(&mut self) -> std::io::Result<()> {
        self.touch_saved_tags();
        if self.storage.is_none() {
            return Ok(());
        }
        let mut keys: Vec<(i32, i32)> = self.chunks.keys().copied().collect();
        keys.sort();
        for (cx, cz) in keys {
            let ents = self.chunk_entities_nbt(cx, cz);
            let root = self.chunk_root(cx, cz, &ents);
            self.storage.as_mut().unwrap().write(cx, cz, &root);
        }
        self.storage.as_mut().unwrap().flush()
    }

    /// level.dat for the running world (`WorldData.writeNbt`, no player data): the new-world fields with the world's
    /// time and weather.
    pub fn level_dat(&self, level: &crate::level::NewLevel) -> Vec<u8> {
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
        root.put("Data", Nbt::Compound(d));
        let raw = crate::nbt::write(&crate::nbt::NamedCompound { name: JString::new(), compound: root }).expect("level.dat");
        crate::compression::gzip_compress(&raw)
    }
}
