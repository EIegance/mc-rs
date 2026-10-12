//! Beds (D125, work in progress): the parts of `BedBlock` that are plain world logic. Sleeping (`trySleep`, `wakeUp`),
//! `BedItem`, `BedBlock.use`, the night skip and the packets are NOT ported yet.

use super::*;

/// `BedBlock.BED_OFFSETS`.
pub const BED_OFFSETS: [[i32; 2]; 4] = [[0, 1], [-1, 0], [0, -1], [1, 0]];

impl World {
    /// `BedBlock.updateState(world, x, y, z, occupied)`: bit 4 of the metadata (flags 4).
    pub fn bed_update_state(&mut self, x: i32, y: i32, z: i32, occupied: bool) {
        let mut m = self.get_block_metadata(x, y, z);
        if occupied {
            m |= 4;
        } else {
            m &= -5;
        }
        self.set_block_metadata(x, y, z, m, 4);
    }

    /// `BedBlock.getSpawnPoint(world, x, y, z, skip)`.
    pub fn bed_spawn_point(&mut self, x: i32, y: i32, z: i32, mut skip: i32) -> Option<(i32, i32, i32)> {
        let meta = self.get_block_metadata(x, y, z);
        let f = (meta & 3) as usize;
        for i in 0..=1 {
            let min_x = x - BED_OFFSETS[f][0] * i - 1;
            let min_z = z - BED_OFFSETS[f][1] * i - 1;
            for xx in min_x..=min_x + 2 {
                for zz in min_z..=min_z + 2 {
                    if self.has_solid_top(xx, y - 1, zz)
                        && !self.get_material(xx, y, zz).props().solid_blocking
                        && !self.get_material(xx, y + 1, zz).props().solid_blocking
                    {
                        if skip <= 0 {
                            return Some((xx, y, zz));
                        }
                        skip -= 1;
                    }
                }
            }
        }
        None
    }

    /// `BedBlock.neighborChanged`: a half whose other half is gone is removed (the foot drops the bed item).
    pub(super) fn bed_neighbor_changed(&mut self, x: i32, y: i32, z: i32) {
        let meta = self.get_block_metadata(x, y, z);
        let f = (meta & 3) as usize;
        if meta & 8 != 0 {
            if self.get_block(x - BED_OFFSETS[f][0], y, z - BED_OFFSETS[f][1]) != 26 {
                self.set_block_with_metadata(x, y, z, 0, 0, 3);
            }
        } else if self.get_block(x + BED_OFFSETS[f][0], y, z + BED_OFFSETS[f][1]) != 26 {
            self.set_block_with_metadata(x, y, z, 0, 0, 3);
            self.drop_items(x, y, z, 26, meta);
        }
    }
}
