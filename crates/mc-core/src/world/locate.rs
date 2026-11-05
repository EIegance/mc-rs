//! `/locate` (COMMANDS, the `modern_commands` extension; not vanilla): the nearest structure start or biome from a spot, found from the world's seed
//! (the structure generators' start-chunk rule, the biome layers), without generating anything. Chunks that were generated before the world's
//! generator changed (a world with the worldgen extension) can differ from what the seed says; the answer is where the generator would put it now.

use super::*;
use crate::structure::{StartContext, StartKind};

impl World {
    /// The block position (the chunk's centre, x and z) of the start of a `kind` structure nearest to (x, z), within `radius` chunks. `biomes` (when not
    /// empty) are the biomes at the chunk centre that count (the temple generator makes desert pyramids, jungle temples and witch huts).
    /// A stronghold is `find_nearest_stronghold` (y 64). The world's Random is left as it was.
    pub fn locate_structure(&mut self, kind: StartKind, biomes: &[i32], x: i32, z: i32, radius: i32) -> Option<(i32, i32, i32)> {
        if kind == StartKind::Stronghold {
            return self.find_nearest_stronghold(x, 64, z);
        }
        let saved = self.random.state();
        let source = self.source.as_mut()?;
        let in_nether = source.nether.is_some();
        // (the Nether's source holds the fortress only, the overworld's the others; the End none)
        if (kind == StartKind::Fortress) != in_nether || source.end.is_some() {
            return None;
        }
        let seed = source.seed;
        let ChunkSource { structures, generator, .. } = &mut **source;
        let found = structures.iter_mut().flatten().find(|f| f.kind == kind).and_then(|f| {
            let mut ctx = StartContext { seed, biome_source: &mut generator.biome_source, world_random: &self.random };
            f.locate_start_chunk(&mut ctx, x >> 4, z >> 4, radius, &mut |c, sx, sz| biomes.is_empty() || biomes.contains(&c.biome_source.get_biome(sx * 16 + 8, sz * 16 + 8).id))
        });
        self.random.set_state(saved);
        found.map(|(cx, cz)| ((cx << 4) + 8, 64, (cz << 4) + 8))
    }

    /// The block position (x, z; a 4 x 4 cell's corner) of the biome in `ids` nearest to (x, z), within `radius` blocks. The layers are asked in square tiles
    /// of 64 x 64 cells (256 blocks), ring after ring; the ring after the first hit is looked at too.
    pub fn locate_biome(&mut self, ids: &[i32], x: i32, z: i32, radius: i32) -> Option<(i32, i32)> {
        let source = self.source.as_mut()?;
        let bs = &mut source.generator.biome_source;
        const T: i32 = 64;
        let (tx, tz) = ((x >> 2).div_euclid(T), (z >> 2).div_euclid(T));
        let rings = radius / (T * 4) + 1;
        let mut best: Option<(i64, (i32, i32))> = None;
        let mut first = None;
        for r in 0..=rings {
            if first.is_some_and(|f| r > f + 1) {
                break;
            }
            let mut tiles = Vec::new();
            if r == 0 {
                tiles.push((tx, tz));
            } else {
                for d in -r..=r {
                    tiles.push((tx + d, tz - r));
                    tiles.push((tx + d, tz + r));
                }
                for d in -r + 1..r {
                    tiles.push((tx - r, tz + d));
                    tiles.push((tx + r, tz + d));
                }
            }
            for (a, b) in tiles {
                let (cx0, cz0) = (a * T, b * T);
                let cells = bs.get_noise_biomes(cx0, cz0, T, T);
                for (k, id) in cells.iter().enumerate() {
                    if !ids.contains(id) {
                        continue;
                    }
                    let bx = (cx0 + k as i32 % T) << 2;
                    let bz = (cz0 + k as i32 / T) << 2;
                    let (dx, dz) = ((bx - x) as i64, (bz - z) as i64);
                    let d2 = dx * dx + dz * dz;
                    if d2 <= (radius as i64) * (radius as i64) && best.is_none_or(|(bd, _)| d2 < bd) {
                        best = Some((d2, (bx, bz)));
                    }
                    first.get_or_insert(r);
                }
            }
        }
        best.map(|b| b.1)
    }
}
