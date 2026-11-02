//! Predictions for the performance layer (PERF.md round 2): which chunks are about to be generated, so their raw
//! terrain can be made on worker threads. A prediction only reads the world (loaded chunks, saved chunks, region
//! headers); it never draws a `Random` or changes game state, and a wrong one only wastes a worker's time.
//! Without the feature `perf-layer` every call is a no-op.

use super::*;

impl World {
    /// The chunks of the square of `radius` around (cx, cz), nearest rings first, are predicted to be generated
    /// (a player's view square plus a margin). A call with the same centre and radius as the last is free.
    pub fn prefetch_around(&mut self, cx: i32, cz: i32, radius: i32) {
        #[cfg(feature = "perf-layer")]
        {
            let Some(src) = self.source.as_deref_mut() else { return };
            if src.prefetch_last == Some((cx, cz, radius)) {
                return;
            }
            src.prefetch_last = Some((cx, cz, radius));
            let mut keys = Vec::with_capacity(((2 * radius + 1) * (2 * radius + 1)) as usize);
            for r in 0..=radius {
                for dx in -r..=r {
                    for dz in -r..=r {
                        if dx.abs() == r || dz.abs() == r {
                            keys.push((cx + dx, cz + dz));
                        }
                    }
                }
            }
            self.prefetch_chunks(&keys);
        }
        #[cfg(not(feature = "perf-layer"))]
        let _ = (cx, cz, radius);
    }

    /// These chunks (in this order) are predicted to be generated: the ones not loaded and not stored are queued.
    pub fn prefetch_chunks(&mut self, keys: &[(i32, i32)]) {
        #[cfg(feature = "perf-layer")]
        {
            let cfg = crate::perf::config();
            if !cfg.enabled {
                return;
            }
            let Some(src) = self.source.as_deref_mut() else { return };
            if src.nether.is_some() || src.end.is_some() || src.flat.is_some() || src.beta.is_some() {
                return;
            }
            src.set_top(self.bounds.max_y);
            if src.terrain.is_none() {
                src.terrain = Some(Box::new(crate::perf::terrain::TerrainPrefetch::new(
                    src.seed,
                    src.config.clone(),
                    src.blend.clone().map(|c| src.blend_link(c)),
                    self.has_sky_light,
                    src.generator.top(),
                    cfg,
                )));
            }
            let pool = src.terrain.as_mut().unwrap();
            // results nobody took (the player turned): the oldest go first
            pool.evict_to(1024);
            let chunks = &self.chunks;
            let saved = &self.saved_chunks;
            let mut storage = self.storage.as_mut();
            let mut wanted: Vec<(i32, i32)> = Vec::new();
            for &(cx, cz) in keys.iter().filter(|k| !chunks.contains_key(k) && !saved.contains_key(k)) {
                // stored: its bytes are parsed ahead instead
                match storage.as_deref_mut() {
                    Some(s) => {
                        if s.has_chunk(cx, cz) {
                            s.read_ahead(cx, cz);
                        } else {
                            wanted.push((cx, cz));
                        }
                    }
                    None => wanted.push((cx, cz)),
                }
            }
            pool.request_many(wanted);
        }
        #[cfg(not(feature = "perf-layer"))]
        let _ = keys;
    }

    /// The chunk was loaded from storage: a prediction of its generation is dropped.
    #[cfg(feature = "perf-layer")]
    pub(super) fn prefetch_discard(&mut self, cx: i32, cz: i32) {
        if let Some(t) = self.source.as_deref_mut().and_then(|s| s.terrain.as_deref_mut()) {
            t.discard(cx, cz);
        }
    }

    /// The terrain pool's counters and sizes (reports): (stats, (queued, running, results)).
    #[cfg(feature = "perf-layer")]
    pub fn prefetch_stats(&self) -> Option<(crate::perf::pool::PoolStats, (usize, usize, usize))> {
        let t = self.source.as_deref()?.terrain.as_deref()?;
        Some((t.stats(), t.sizes()))
    }
}
