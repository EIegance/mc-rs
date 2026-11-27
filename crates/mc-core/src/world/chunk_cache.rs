//! `ServerChunkCache`'s unloading: chunks nobody needs are queued (`unloadChunk`) and dropped, up to 100 per tick
//! (`tick`), in the order of the `HashSet<Long>` they wait in.

use super::*;

impl World {
    /// Slice M1 (`MC_MEMSTAT`): the sizes of everything in the world that could grow without bound.
    pub fn mem_counts(&self) -> Vec<(&'static str, usize)> {
        let (regions, region_bytes) = self.storage.as_ref().map_or((0, 0), |s| s.mem_stats());
        vec![
            ("chunks", self.chunks.len()),
            ("pending_ticks", self.ticks.len()),
            ("tick_slots", self.ticks.slots()),
            ("chunk_list", self.chunk_list.len()),
            ("to_unload", self.chunks_to_unload.len()),
            ("saved_chunks", self.saved_chunks.len()),
            ("saved_entities", self.saved_entities.len()),
            ("foreign", self.foreign_entities.len()),
            ("regions", regions),
            ("region_MB", region_bytes >> 20),
            ("entities", self.entity_map.len()),
            ("entity_order", self.entity_order.len()),
            ("sections", self.entity_sections.len()),
            ("removed_ents", self.removed_entities.len()),
            ("removed_pos", self.removed_positions.len()),
            ("removed_names", self.removed_names.len()),
            ("removed_eyes", self.removed_eyes.len()),
            ("ghosts", self.ghosts.len()),
            ("add_log", self.entity_add_log.len()),
            ("be_list", self.be_list.len()),
            ("dropped_items", self.dropped_items.len()),
            ("item_spawns", self.item_spawns.len()),
            ("portal_log", self.portal_log.len()),
            ("burnout", self.torch_burnout_log.len()),
            ("spawned_animals", self.spawned_animals.len()),
            ("player_names", self.player_names.len()),
            ("spawn_chunks", self.spawn_chunks.len()),
            ("dirty", self.dirty.len()),
            ("light_dirty", self.light_dirty.len()),
            ("heard", self.heard.len()),
            ("events", self.entity_events.len()),
            ("changed_blocks", self.changed_blocks.len()),
            ("client_particles", self.client_particles.len()),
            ("remote_sounds", self.remote_sounds.len()),
            ("remote_particles", self.remote_particles.len()),
        ]
    }

    /// Slice M0 (`MC_MEMSTAT`): the loaded chunks' bytes, `far` columns apart from the real ones: `[far chunks, far KB, real chunks, real KB, table KB]`
    /// (the table: the buckets of the map, each a whole `Chunk` struct; the chunks' own heap in the KB columns).
    pub fn chunk_bytes(&self, far: &dyn Fn(i32, i32) -> bool) -> [usize; 5] {
        let mut out = [0usize; 4];
        for (&(x, z), c) in self.chunks.map().iter() {
            let i = if far(x, z) { 0 } else { 2 };
            out[i] += 1;
            out[i + 1] += c.heap_bytes();
        }
        let table = self.chunks.map().capacity() * (std::mem::size_of::<Chunk>() + std::mem::size_of::<(i32, i32)>() + 1);
        [out[0], out[1] >> 10, out[2], out[3] >> 10, table >> 10]
    }

    /// `ServerChunkCache.chunks`: every loaded chunk in the order it was added (differential tests compare it).
    pub fn chunk_list_order(&self) -> &[(i32, i32)] {
        &self.chunk_list
    }

    /// `ServerChunkCache.unloadChunk(x, z)` for a dimension with a spawn point: chunks within 128 blocks of the spawn
    /// point (by their centre) stay.
    pub fn queue_chunk_unload(&mut self, cx: i32, cz: i32) {
        // (the Nether and the End have no spawn area: every chunk nobody needs is queued)
        if self.dimension != 0 {
            self.chunks_to_unload.insert(chunk_pos_to_long(cx, cz), ());
            return;
        }
        let dx = cx * 16 + 8 - self.spawn_point.0;
        let dz = cz * 16 + 8 - self.spawn_point.2;
        let r = 128;
        if dx < -r || dx > r || dz < -r || dz > r {
            self.chunks_to_unload.insert(chunk_pos_to_long(cx, cz), ());
        }
    }

    /// `ClientChunkCache.unloadChunk` (a client world: the chunk goes at once, nothing is saved). False when it was not there.
    pub fn remove_chunk(&mut self, cx: i32, cz: i32) -> bool {
        if self.chunks.remove(&(cx, cz)).is_none() {
            return false;
        }
        self.be_list.retain(|&(x, _, z)| !(x >> 4 == cx && z >> 4 == cz));
        if let Some(p) = self.chunk_list.iter().position(|&c| c == (cx, cz)) {
            self.chunk_list.remove(p);
        }
        true
    }

    /// `ServerChunkCache.unloadAllChunks()`: every loaded chunk is queued, in the order they were added.
    pub fn unload_all_chunks(&mut self) {
        for (cx, cz) in self.chunk_list.clone() {
            self.queue_chunk_unload(cx, cz);
        }
    }

    /// Unloads and saves one chunk at once, as `ServerChunkCache.tick` does for a queued one (tests).
    #[doc(hidden)]
    pub fn unload_chunk_for_tests(&mut self, cx: i32, cz: i32) {
        self.unload_chunk_now(cx, cz, None);
    }

    /// `ServerChunkCache.tick()`: up to 100 queued chunks are unloaded and saved.
    pub(super) fn chunk_cache_tick(&mut self) {
        // (an empty queue stays empty: the remaining iterations would do nothing)
        // (`if (!this.world.savingDisabled)`: `save-off` keeps the queued chunks loaded and unwritten)
        if self.saving_disabled || self.chunks_to_unload.is_empty() {
            return;
        }
        // unloading changes no pending tick: with several chunks to save, one index of the ticks serves them all
        let index = if self.ticks.wild_priority() && self.chunks_to_unload.len() >= 4 { self.tick_index() } else { None };
        let stamp = self.tick_set_stamp();
        let mut unloaded: Vec<(i32, i32)> = Vec::new();
        for _ in 0..100 {
            let Some(&key) = self.chunks_to_unload.keys().next() else { break };
            let (cx, cz) = (key as i32, (key >> 32) as i32);
            self.unload_chunk_now(cx, cz, index.as_ref());
            self.chunks_to_unload.remove(&key);
            if self.drop_unloaded_ticks {
                unloaded.push((cx, cz));
            }
        }
        debug_assert_eq!(stamp, self.tick_set_stamp(), "the pending ticks changed while unloading");
        // (LOD-FLY-LEAK, `drop-unloaded-ticks`: the saved chunks' own ticks leave the set, after every save of this pass read them)
        if !unloaded.is_empty() {
            self.ticks.remove_chunks(&unloaded);
        }
    }

    /// `WorldChunk.unload()` + `saveChunk` + `saveEntities`, then the chunk leaves the cache.
    fn unload_chunk_now(&mut self, cx: i32, cz: i32, index: Option<&super::storage::TickIndex>) {
        // (VOX AI-7: an open gate is closed before the chunk is written)
        self.vox_gates_close_in_chunk(cx, cz);
        // WorldChunk.unload(): its entities are queued for removal (at the next tickEntities); saveEntities writes them
        // (section by section, in list order)
        let mut ids: Vec<u64> = Vec::new();
        if let Some(s) = self.entity_sections.get(&(cx, cz)) {
            for list in s.iter() {
                ids.extend(list.iter().map(|e| e.id));
            }
        }
        let mut saved = Vec::new();
        // (WG-D4: the entities standing in a band of a world with bands are saved in the band's blob)
        let mut banded: [Vec<NbtCompound>; 2] = Default::default();
        for id in &ids {
            let band = self.entity_map.get(id).and_then(|e| self.entity_band(e));
            if let Some(n) = crate::entity_nbt::save_entity(self, *id, true) {
                match band {
                    Some(b) => banded[b.index()].push(n),
                    None => saved.push(n),
                }
            }
        }
        let root = self.storage.is_some().then(|| self.chunk_root_banded(cx, cz, &saved, banded.clone(), index));
        if root.is_none() {
            // (kept in memory: the banded ones too, in the list; `reload_saved_chunk` sets them apart again)
            saved.extend(banded.into_iter().flatten());
            self.saved_entities.insert((cx, cz), saved);
        }
        self.entities_to_remove.extend(ids);
        // its block entities leave the world's list
        self.be_list.retain(|&(x, _, z)| !(x >> 4 == cx && z >> 4 == cz));
        self.entity_sections.remove(&(cx, cz));
        self.player_slots.retain(|s| !(s.1 == cx && s.3 == cz));
        // saveChunk: AnvilChunkStorage writes it (its pending ticks within 2 blocks of its columns, in the order the world
        // visits them: the ordered set)
        if let Some(root) = root {
            // (a world directory: written to its region file)
            self.storage.as_mut().unwrap().write_owned(cx, cz, root);
        } else {
            let ticks = self.chunk_ticks(cx, cz, index);
            let level = self.chunks[&(cx, cz)].write_nbt(self.time, self.has_sky_light, &ticks);
            self.saved_chunks.insert((cx, cz), level);
        }
        self.chunks.remove(&(cx, cz));
        self.bp_observer_chunks.remove(&(cx, cz));
        self.vox_poi_forget_chunk(cx, cz);
        self.light_marks_drop(cx, cz);
        if let Some(p) = self.chunk_list.iter().position(|&c| c == (cx, cz)) {
            self.chunk_list.remove(p);
        }
        self.chunks_unloaded_total += 1;
    }
}
