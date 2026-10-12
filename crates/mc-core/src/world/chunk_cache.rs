//! `ServerChunkCache`'s unloading: chunks nobody needs are queued (`unloadChunk`) and dropped, up to 100 per tick
//! (`tick`), in the order of the `HashSet<Long>` they wait in.

use super::*;

impl World {
    /// `ServerChunkCache.unloadChunk(x, z)` for a dimension with a spawn point: chunks within 128 blocks of the spawn
    /// point (by their centre) stay.
    pub fn queue_chunk_unload(&mut self, cx: i32, cz: i32) {
        let dx = cx * 16 + 8 - self.spawn_point.0;
        let dz = cz * 16 + 8 - self.spawn_point.2;
        let r = 128;
        if dx < -r || dx > r || dz < -r || dz > r {
            self.chunks_to_unload.insert(chunk_pos_to_long(cx, cz), ());
        }
    }

    /// `ServerChunkCache.tick()`: up to 100 queued chunks are unloaded and saved.
    pub(super) fn chunk_cache_tick(&mut self) {
        for _ in 0..100 {
            let Some(&key) = self.chunks_to_unload.keys().next() else { continue };
            let (cx, cz) = (key as i32, (key >> 32) as i32);
            self.unload_chunk_now(cx, cz);
            self.chunks_to_unload.remove(&key);
        }
    }

    /// `WorldChunk.unload()` + `saveChunk` + `saveEntities`, then the chunk leaves the cache.
    fn unload_chunk_now(&mut self, cx: i32, cz: i32) {
        // its block entities leave the world's list; its entities would be saved with it and removed at the next
        // tickEntities (not ported)
        if let Some(s) = self.entity_sections.get(&(cx, cz)) {
            assert!(s.iter().all(|l| l.is_empty()), "unloading a chunk that holds entities is not ported");
        }
        self.be_list.retain(|&(x, _, z)| !(x >> 4 == cx && z >> 4 == cz));
        self.entity_sections.remove(&(cx, cz));
        // saveChunk: AnvilChunkStorage writes it (its pending ticks within 2 blocks of its columns, in the order the world
        // visits them: the ordered set)
        let ticks: Vec<crate::chunk::TickEntry> = self.scheduled_ticks().copied().collect();
        let level = self.chunks[&(cx, cz)].write_nbt(self.time, self.has_sky_light, &ticks);
        self.saved_chunks.insert((cx, cz), level);
        self.chunks.remove(&(cx, cz));
        self.chunks_unloaded_total += 1;
    }
}
