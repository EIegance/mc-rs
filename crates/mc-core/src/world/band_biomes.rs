//! Vertical biomes in the world (WG-E1): `biome_at(x, y, z)` and what reads it. The 3D cells live in the chunks (`Chunk::biome3d`); a world
//! without band rules has none, and every read here falls through to the column biome of `get_biome`.

use super::*;
use crate::biome::Biome;

impl World {
    /// The biome a column byte stands for (`Biome.BY_ID[id]`): the vanilla table, else a custom surface biome (WG-F1) of the generator's config on a
    /// server or the definition the server sent on a client; plains for an id nothing defines (as for any unregistered id).
    pub fn biome_for_id(&self, id: i32) -> &'static Biome {
        if let Some(b) = Biome::by_id(id) {
            return b;
        }
        let custom = match self.source.as_ref() {
            Some(s) => s.generator.biome_source.custom_biomes().custom(id),
            None => u8::try_from(id).ok().and_then(crate::client_bands::get).map(|b| b.biome),
        };
        custom.unwrap_or_else(|| Biome::get(1))
    }

    /// The band biome id of the 4x4x4 cell holding (x, y, z): `None` when the chunk is not loaded, holds no cells, or the cell is the column's biome.
    #[inline]
    pub fn band_id_at(&self, x: i32, y: i32, z: i32) -> Option<u8> {
        if self.dimension != 0 {
            return None;
        }
        self.chunks.get(&(x >> 4, z >> 4))?.biome3d.as_ref()?.get(x & 15, y, z & 15)
    }

    /// WG-BF1: the band biomes with cells in the four chunks the population of chunk (cx, cz) draws its positions in (`cx..=cx+1`, `cz..=cz+1`), by
    /// id, each with the block rows its cells span (`min` = the lowest cell bottom, `max` = one over the highest cell top). Empty for a chunk
    /// without cells (every vanilla chunk) and for the other dimensions.
    pub fn band_presence(&self, cx: i32, cz: i32) -> Vec<(u8, i32, i32)> {
        if self.dimension != 0 {
            return Vec::new();
        }
        let mut found: std::collections::BTreeMap<u8, (i32, i32)> = std::collections::BTreeMap::new();
        for (dx, dz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let Some(cells) = self.chunks.get(&(cx + dx, cz + dz)).and_then(|c| c.biome3d.as_ref()) else { continue };
            for (sy, section) in cells.sections() {
                for (i, &id) in section.iter().enumerate() {
                    if id == crate::band_cells::NO_CELL {
                        continue;
                    }
                    // (the palette index is `cellY << 4 | cellZ << 2 | cellX`)
                    let bottom = sy * 16 + (i as i32 >> 4) * 4;
                    let e = found.entry(id).or_insert((bottom, bottom + 4));
                    e.0 = e.0.min(bottom);
                    e.1 = e.1.max(bottom + 4);
                }
            }
        }
        found.into_iter().map(|(id, (min, max))| (id, min, max)).collect()
    }

    /// The band biome of the cell holding (x, y, z), if the world's generator config defines one for the id its chunk stores.
    pub fn band_biome_at(&self, x: i32, y: i32, z: i32) -> Option<&'static Biome> {
        let id = self.band_id_at(x, y, z)?;
        match self.source.as_ref() {
            Some(s) => s.config.band_biome(i32::from(id)).map(Biome::custom),
            // a client has no generator: the definitions the server sent (WG-E2)
            None => crate::client_bands::get(id).map(|b| b.biome),
        }
    }

    /// `getBiome(x, y, z)`: the biome of the 3D cell holding the block, which is the column's biome (`get_biome`) unless a band rule put a band
    /// biome there. Climate, weather and snow read this at the height they care about.
    pub fn biome_at(&mut self, x: i32, y: i32, z: i32) -> &'static Biome {
        match self.band_biome_at(x, y, z) {
            Some(b) => b,
            None => self.get_biome(x, z),
        }
    }
}
