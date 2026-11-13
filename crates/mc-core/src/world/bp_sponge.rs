//! `bp_sponge` (BP-6) on a world: a placed sponge, or one whose neighbour changed, soaks up the water around it and becomes a wet sponge (19:1); a wet
//! sponge placed in the Nether dries at once. The search and the numbers are in [`crate::bp_ext::sponge`].

use super::*;
use crate::bp_ext::sponge as sp;

impl World {
    /// `SpongeBlock.onPlace`: a wet sponge dries in the Nether, a dry one soaks up water.
    pub(super) fn sponge_on_added(&mut self, x: i32, y: i32, z: i32) {
        if self.get_block_metadata(x, y, z) & sp::WET != 0 {
            self.wet_sponge_placed(x, y, z);
        } else {
            self.sponge_try_absorb(x, y, z);
        }
    }

    /// `SpongeBlock.tryAbsorbWater`: the water the search finds goes (flags 3, so the water around hears of it), the sponge turns wet (flags 2) and the
    /// absorb sound plays, when at least one water cell went. Nothing happens in a world whose chunks around are not all loaded (the search would
    /// load them), or inside a search already running. Returns the number of cells taken.
    pub(crate) fn sponge_try_absorb(&mut self, x: i32, y: i32, z: i32) -> usize {
        if self.get_block(x, y, z) != 19 || self.get_block_metadata(x, y, z) & sp::WET != 0 {
            return 0;
        }
        if self.sponge_busy {
            // (another sponge is taking its water: this one goes after it, with whatever water is left)
            if !self.sponge_pending.contains(&(x, y, z)) {
                self.sponge_pending.push((x, y, z));
            }
            return 0;
        }
        let r = sp::MAX_DEPTH;
        if !self.is_area_loaded_box(x - r, y - r, z - r, x + r, y + r, z + r) {
            return 0;
        }
        let cells = sp::absorbed((x, y, z), |px, py, pz| self.bounds.contains_y(py) && matches!(self.get_block(px, py, pz), 8 | 9));
        if cells.is_empty() {
            return 0;
        }
        self.sponge_busy = true;
        for &(px, py, pz) in &cells {
            self.set_block_with_metadata(px, py, pz, 0, 0, 3);
        }
        self.sponge_busy = false;
        self.set_block_metadata(x, y, z, sp::WET, 2);
        self.entity_notify(EntityEvent::Sound { name: "bp.sponge.absorb", x: x as f64 + 0.5, y: y as f64 + 0.5, z: z as f64 + 0.5, volume: 1.0, pitch: 1.0, except: None });
        // the sponges that heard of the removals meanwhile
        for (px, py, pz) in std::mem::take(&mut self.sponge_pending) {
            self.sponge_try_absorb(px, py, pz);
        }
        cells.len()
    }

    /// `WetSpongeBlock.onPlace`: in the Nether (an ultra warm dimension) the wet sponge becomes a dry one, the smoke rises (world event 2009: eight
    /// clouds above the block) and it hisses.
    fn wet_sponge_placed(&mut self, x: i32, y: i32, z: i32) {
        if self.dimension != -1 {
            return;
        }
        self.set_block_metadata(x, y, z, 0, 3);
        self.entity_notify(EntityEvent::WorldEvent { event: 2009, x, y, z, data: 0, except: None });
        let pitch = sp::dry_pitch(self.random.next_float());
        self.entity_notify(EntityEvent::Sound { name: "random.fizz", x: x as f64 + 0.5, y: y as f64 + 0.5, z: z as f64 + 0.5, volume: 1.0, pitch, except: None });
    }
}
