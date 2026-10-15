//! The order in which vanilla's `ChunkMap` (the player chunk manager) loads the chunks around a moving player.
//!
//! Population depends on the order chunks are loaded (a feature spills into the neighbour chunks and sees what is
//! already there; the big oak generator keeps per-biome state, D31), so a single-player world that loads its chunks in
//! another order grows other trees than the original's integrated server (play-test 2026-10-15; the original server's
//! own worlds differ by load order: `tests/oracle_population_order.rs`). `ChunkMap.addPlayer` loads the whole view
//! square, x outer and z inner, the first time; `movePlayer` loads the chunks entering the view the same way, once the
//! player has drifted 8 blocks from where it was last tracked and is in another chunk.
//!
//! [`ViewTracker::update`] is that bookkeeping without the world: it returns the chunks vanilla would have loaded
//! (the chunk holders created), in order. The caller loads them, as fast as it likes: the order is what counts.

/// `ServerPlayerEntity.trackedX / trackedZ` and the chunk view of one player.
#[derive(Debug, Default, Clone, Copy)]
pub struct ViewTracker {
    tracked: Option<(f64, f64)>,
}

/// `ChunkMap.isChunkWithinView(chunkX, chunkZ, playerChunkX, playerChunkZ, view)`.
fn within_view(cx: i32, cz: i32, px: i32, pz: i32, v: i32) -> bool {
    let (dx, dz) = (cx - px, cz - pz);
    if dx < -v || dx > v {
        false
    } else {
        dz >= -v && dz <= v
    }
}

impl ViewTracker {
    pub fn new() -> Self {
        Self { tracked: None }
    }

    /// Forgets the player (it changes world: `addPlayer` again at the next update).
    pub fn reset(&mut self) {
        self.tracked = None;
    }

    /// The player is at `(x, z)`: the chunks that join its view of radius `view`, in the order vanilla loads them
    /// (appended to `out`; chunks already loaded are not filtered out). `addPlayer` on the first call; afterwards
    /// `movePlayer`: nothing while the player is within 8 blocks of the tracked position or in the tracked chunk.
    pub fn update(&mut self, x: f64, z: f64, view: i32, out: &mut Vec<(i32, i32)>) {
        let (cx, cz) = ((x as i32) >> 4, (z as i32) >> 4);
        let Some((tx, tz)) = self.tracked else {
            self.tracked = Some((x, z));
            for gx in cx - view..=cx + view {
                for gz in cz - view..=cz + view {
                    out.push((gx, gz));
                }
            }
            return;
        };
        let (dx, dz) = (tx - x, tz - z);
        #[allow(clippy::neg_cmp_op_on_partial_ord)]
        let far = !(dx * dx + dz * dz < 64.0);
        if !far {
            return;
        }
        let (ox, oz) = ((tx as i32) >> 4, (tz as i32) >> 4);
        if cx == ox && cz == oz {
            return;
        }
        for gx in cx - view..=cx + view {
            for gz in cz - view..=cz + view {
                if !within_view(gx, gz, ox, oz, view) {
                    out.push((gx, gz));
                }
            }
        }
        self.tracked = Some((x, z));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_update_is_the_whole_square_x_outer() {
        let mut t = ViewTracker::new();
        let mut out = Vec::new();
        t.update(8.0, 8.0, 2, &mut out);
        assert_eq!(out.len(), 25);
        assert_eq!(out[0], (-2, -2));
        assert_eq!(out[1], (-2, -1));
        assert_eq!(out[5], (-1, -2));
        assert_eq!(out[24], (2, 2));
    }

    #[test]
    fn a_step_east_loads_the_entering_column_and_drift_is_ignored() {
        let mut t = ViewTracker::new();
        let mut out = Vec::new();
        t.update(8.0, 8.0, 2, &mut out);
        out.clear();
        t.update(12.0, 8.0, 2, &mut out); // 4 blocks: not far
        assert!(out.is_empty());
        t.update(23.9, 8.0, 2, &mut out); // far, chunk 1
        assert_eq!(out, vec![(3, -2), (3, -1), (3, 0), (3, 1), (3, 2)]);
        out.clear();
        t.update(31.0, 8.0, 2, &mut out); // 7.1 blocks from the tracked 23.9: not far
        assert!(out.is_empty());
    }
}
