//! `PortalBlock` (the Nether portal, block 90), bug-for-bug: `create` (the check of an obsidian frame around a 2 x 3
//! opening and its filling with portal blocks, called by fire's `onAdded`), `neighborChanged` (the portal breaks when
//! its frame does) and `tick` (the random tick: in the overworld a zombie pigman appears with chance
//! `difficulty / 2000`; that spawn is not ported).

use super::*;

pub(crate) const NETHER_PORTAL: i32 = 90;
const OBSIDIAN: i32 = 49;
const FIRE: i32 = 51;

impl World {
    /// `PortalBlock.create(world, x, y, z)`: true when the portal blocks were placed (flags 2, no neighbour updates).
    pub(super) fn portal_create(&mut self, mut x: i32, y: i32, mut z: i32) -> bool {
        let (mut dx, mut dz) = (0, 0);
        if self.get_block(x - 1, y, z) == OBSIDIAN || self.get_block(x + 1, y, z) == OBSIDIAN {
            dx = 1;
        }
        if self.get_block(x, y, z - 1) == OBSIDIAN || self.get_block(x, y, z + 1) == OBSIDIAN {
            dz = 1;
        }
        if dx == dz {
            return false;
        }
        if self.get_block(x - dx, y, z - dz) == 0 {
            x -= dx;
            z -= dz;
        }
        for i in -1..=2 {
            for j in -1..=3 {
                let edge = i == -1 || i == 2 || j == -1 || j == 3;
                if (i != -1 && i != 2) || (j != -1 && j != 3) {
                    let b = self.get_block(x + dx * i, y + j, z + dz * i);
                    if edge {
                        if b != OBSIDIAN {
                            return false;
                        }
                    } else if b != 0 && b != FIRE {
                        return false;
                    }
                }
            }
        }
        for i in 0..2 {
            for j in 0..3 {
                self.set_block_with_metadata(x + dx * i, y + j, z + dz * i, NETHER_PORTAL, 0, 2);
            }
        }
        true
    }

    /// `PortalBlock.neighborChanged`: a portal block with no obsidian under its column, a column that is not three
    /// high under obsidian, or no portal block (and obsidian) along the plane's axis is removed (`removeBlock`).
    pub(super) fn portal_neighbor_changed(&mut self, x: i32, y: i32, z: i32) {
        let (mut a, mut b) = (0, 1);
        if self.get_block(x - 1, y, z) == NETHER_PORTAL || self.get_block(x + 1, y, z) == NETHER_PORTAL {
            a = 1;
            b = 0;
        }
        let mut bottom = y;
        while self.get_block(x, bottom - 1, z) == NETHER_PORTAL {
            bottom -= 1;
        }
        if self.get_block(x, bottom - 1, z) != OBSIDIAN {
            self.set_block_with_metadata(x, y, z, 0, 0, 3);
            return;
        }
        let mut n = 1;
        while n < 4 && self.get_block(x, bottom + n, z) == NETHER_PORTAL {
            n += 1;
        }
        if n == 3 && self.get_block(x, bottom + n, z) == OBSIDIAN {
            let along_x = self.get_block(x - 1, y, z) == NETHER_PORTAL || self.get_block(x + 1, y, z) == NETHER_PORTAL;
            let along_z = self.get_block(x, y, z - 1) == NETHER_PORTAL || self.get_block(x, y, z + 1) == NETHER_PORTAL;
            if along_x && along_z {
                self.set_block_with_metadata(x, y, z, 0, 0, 3);
            } else if (self.get_block(x + a, y, z + b) != OBSIDIAN || self.get_block(x - a, y, z - b) != NETHER_PORTAL)
                && (self.get_block(x - a, y, z - b) != OBSIDIAN || self.get_block(x + a, y, z + b) != NETHER_PORTAL)
            {
                self.set_block_with_metadata(x, y, z, 0, 0, 3);
            }
        } else {
            self.set_block_with_metadata(x, y, z, 0, 0, 3);
        }
    }

    /// `PortalBlock.tick(world, x, y, z, random)` (`World.random`): in a natural dimension (the overworld) a random
    /// draw below the difficulty spawns a zombie pigman on the surface below (not ported).
    pub(super) fn portal_tick(&mut self, x: i32, y: i32, z: i32) {
        let natural = self.dimension == 0;
        if natural && self.random.next_int_bounded(2000) < self.difficulty {
            let mut yy = y;
            while !self.has_solid_top(x, yy, z) && yy > 0 {
                yy -= 1;
            }
            if yy > 0 && !self.is_solid_block(x, yy + 1, z) {
                panic!("a zombie pigman spawned by a nether portal is not ported");
            }
        }
    }
}
