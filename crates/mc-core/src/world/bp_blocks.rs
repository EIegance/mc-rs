//! The new-block base of the backports on a world (BP-10, `crate::bp_ext::blocks`): the right-click that turns a daylight detector inside out.

use super::*;
use crate::bp_ext::blocks;

impl World {
    /// The use of a daylight detector (`bp_inverted_detector`; ref 1.21.7 `DaylightDetectorBlock.useWithoutItem`): a normal detector (151) becomes an inverted
    /// one (205) and back. The power it shows is the other block's formula at once (modern recomputes it in the click), the block entity is the same
    /// kind, the neighbours are told (flags 3). With the switch off a normal detector does nothing (1.6.4) and an inverted one - a block the world
    /// already has - can still be turned back. Returns whether the click was taken.
    pub(super) fn daylight_detector_use(&mut self, x: i32, y: i32, z: i32) -> bool {
        let id = self.get_block(x, y, z);
        let Some(to) = blocks::toggled(self.backports, id) else { return false };
        let power = self.get_block_metadata(x, y, z);
        self.set_block_with_metadata(x, y, z, to, power, 3);
        self.daylight_update_output_state(x, y, z);
        true
    }
}
