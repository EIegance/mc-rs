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
