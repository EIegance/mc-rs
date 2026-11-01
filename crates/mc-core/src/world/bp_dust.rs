//! Redstone dust dots and crosses on a world (BP-DUST, `bp_dust_dots`; ref 1.21.7 `RedStoneWireBlock.useWithoutItem`).
//!
//! 1.6.4 draws a dust with nothing beside it as a small dot (the middle of the cross texture) yet lets it power all four sides. With the switch on, an
//! unconnected dust is a **dot**, as in the modern game: it powers the block under it (and the dust it sits on) but nothing to its sides. A right-click
//! on it makes it a **cross** (all four arms drawn, powering the four sides as 1.6.4's lone dust does) and a second one makes it a dot again. A dust
//! with anything beside it takes no click, and its shape is the connected one whatever the cell says. The cells that are crosses live in the chunk
//! ([`crate::chunk::Chunk::dust_cross`], saved as `MCRS.Cross`) and reach a client on `MCRS|Dust`.

use super::*;
use mc_backports::Feature;

impl World {
    /// Whether the cell is a redstone dust that was switched to a cross (the switch is not looked at; a cell of a chunk that is not loaded is not).
    pub fn dust_is_cross(&self, x: i32, y: i32, z: i32) -> bool {
        self.chunk(x >> 4, z >> 4).is_some_and(|c| c.is_cross(x & 15, y, z & 15) && c.get_block(x & 15, y, z & 15) == 55)
    }

    /// Whether a lone dust at the cell is a dot: the switch is on and it was not made a cross.
    pub(super) fn dust_is_dot(&self, x: i32, y: i32, z: i32) -> bool {
        self.backports.is(Feature::DustDots) && !self.dust_is_cross(x, y, z)
    }

    /// Marks or clears the cross cell, without telling anyone (a client applies the server's word with it); whether the set changed.
    pub fn dust_set_cell(&mut self, x: i32, y: i32, z: i32, cross: bool) -> bool {
        if !cross && self.chunk(x >> 4, z >> 4).is_none_or(|c| c.dust_cross.is_empty()) {
            return false;
        }
        self.chunk_mut(x >> 4, z >> 4).is_some_and(|c| c.set_cross(x & 15, y, z & 15, cross))
    }

    /// A dust is gone from the cell (`onRemoved`): its cross mark goes with it, and the players are told if the switch is on.
    pub(super) fn dust_forget(&mut self, x: i32, y: i32, z: i32) {
        if self.dust_set_cell(x, y, z, false) && self.backports.is(Feature::DustDots) {
            self.entity_notify(EntityEvent::DustCross { x, y, z, cross: false });
        }
    }

    /// The right-click on a redstone dust: a lone dust switches between dot and cross, the neighbours that its power reaches are told. Returns
    /// whether the click was taken (switch off, a connected dust or no dust: no).
    pub fn dust_use(&mut self, x: i32, y: i32, z: i32) -> bool {
        if !self.backports.is(Feature::DustDots) || self.get_block(x, y, z) != 55 {
            return false;
        }
        let (w, e, n, s) = self.wire_sides(x, y, z);
        if w || e || n || s {
            return false;
        }
        let cross = !self.dust_is_cross(x, y, z);
        if self.dust_set_cell(x, y, z, cross) {
            self.entity_notify(EntityEvent::DustCross { x, y, z, cross });
        }
        // (what the dust powers changed: the same neighbour updates as when it was placed)
        self.wire_update_neighbors_of(x, y, z);
        true
    }
}
