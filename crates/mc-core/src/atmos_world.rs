//! The biome atmosphere's view of a loaded [`World`] (ATM-2 / ATM-5): the one adapter the game client and the World Studio's preview tests share, so
//! "the preview simulates what the client simulates" is a fact of the code and not of two copies. The simulation itself is `mc_content::atmos::sim`.

use mc_content::atmos::sim::{AtmosWorld, Cell};

use crate::world::World;

/// The biome id of a cell as the atmosphere reads it: the band cell first, then the column's byte; `u32::MAX` where the chunk is not loaded.
pub fn biome_at(w: &World, x: i32, y: i32, z: i32) -> u32 {
    if let Some(id) = w.band_id_at(x, y, z) {
        return u32::from(id);
    }
    w.chunk(x >> 4, z >> 4).map_or(u32::MAX, |c| u32::from(c.biomes[((z & 15) << 4 | (x & 15)) as usize]))
}

/// The cell kind of a block id (the same table in every adapter).
pub fn cell_of_block(id: i32) -> Cell {
    match id {
        0 => Cell::Air,
        8 | 9 => Cell::Water,
        18 => Cell::Leaves,
        id if crate::block::is_solid_render(id) => Cell::Solid,
        _ => Cell::Other,
    }
}

/// Whether it snows rather than rains in a biome of this temperature.
pub fn cold_temperature(temperature: f32) -> bool {
    temperature < 0.15
}

/// A world's chunks as the simulation sees them.
pub struct WorldAtmos<'a> {
    pub w: &'a World,
    /// `skyLight << 20 | blockLight << 4` of a cell (the game's `light_color`: the relit overlay and the section light).
    pub light: &'a dyn Fn(i32, i32, i32) -> i32,
}

impl AtmosWorld for WorldAtmos<'_> {
    fn cell(&self, x: i32, y: i32, z: i32) -> Option<Cell> {
        let c = self.w.chunk(x >> 4, z >> 4)?;
        let b = c.bounds();
        if y < b.min_y || y >= b.max_y {
            return None;
        }
        Some(cell_of_block(c.get_block(x & 15, y, z & 15)))
    }

    fn biome(&self, x: i32, y: i32, z: i32) -> u32 {
        biome_at(self.w, x, y, z)
    }

    fn light(&self, x: i32, y: i32, z: i32) -> (u8, u8) {
        let c = (self.light)(x, y, z);
        (((c >> 20) & 15) as u8, ((c >> 4) & 15) as u8)
    }

    fn height(&self, x: i32, z: i32) -> Option<i32> {
        self.w.chunk(x >> 4, z >> 4).map(|c| c.get_height(x & 15, z & 15))
    }

    fn cold(&self, x: i32, y: i32, z: i32) -> bool {
        let id = biome_at(self.w, x, y, z);
        id != u32::MAX && cold_temperature(self.w.biome_for_id(id as i32).temperature)
    }
}
