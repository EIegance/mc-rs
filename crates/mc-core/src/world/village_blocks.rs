//! Blocks villages place, bug-for-bug: doors (`DoorItem.place`, `DoorBlock.neighborChanged` / `updateOpenState`),
//! ladders and farmland (`neighborChanged`), and the drops of crops broken by a neighbour change.

use super::*;

/// The volume of the door sound of a door or gate a villager moves with the overhaul on: vanilla's 1.0. The sound is tagged as a villager's door and the client's
/// Villager Sounds > Doors slider (VOX-SND, 25 % by default: playtest 0.7.16 item 10 found half of vanilla's too loud) sets its loudness.
pub(crate) const VILLAGER_DOOR_VOLUME: f32 = 1.0;

impl World {
    /// `DoorItem.place(world, x, y, z, metadata, block)`: the hinge side from solid blocks and doors beside it, both
    /// halves with flags 2, then `updateNeighbors` around each half.
    #[allow(clippy::if_same_then_else)] // vanilla's two branches
    pub fn place_door(&mut self, x: i32, y: i32, z: i32, meta: i32, block: i32) {
        let (mut dx, mut dz) = (0, 0);
        if meta == 0 {
            dz = 1;
        }
        if meta == 1 {
            dx = -1;
        }
        if meta == 2 {
            dz = -1;
        }
        if meta == 3 {
            dx = 1;
        }
        let solid = |w: &mut World, x, y, z| w.is_solid_block(x, y, z) as i32;
        let left = solid(self, x - dx, y, z - dz) + solid(self, x - dx, y + 1, z - dz);
        let right = solid(self, x + dx, y, z + dz) + solid(self, x + dx, y + 1, z + dz);
        let door_left = self.get_block(x - dx, y, z - dz) == block || self.get_block(x - dx, y + 1, z - dz) == block;
        let door_right = self.get_block(x + dx, y, z + dz) == block || self.get_block(x + dx, y + 1, z + dz) == block;
        let mut hinge = false;
        if door_left && !door_right {
            hinge = true;
        } else if right > left {
            hinge = true;
        }
        self.set_block_with_metadata(x, y, z, block, meta, 2);
        self.set_block_with_metadata(x, y + 1, z, block, 8 | hinge as i32, 2);
        self.update_neighbors(x, y, z, block);
        self.update_neighbors(x, y + 1, z, block);
    }

    /// `DoorBlock.neighborChanged`.
    pub(super) fn door_neighbor_changed(&mut self, x: i32, y: i32, z: i32, id: i32, neighbor: i32) {
        let m = self.get_block_metadata(x, y, z);
        if m & 8 == 0 {
            let mut broken = false;
            if self.get_block(x, y + 1, z) != id {
                self.set_block_with_metadata(x, y, z, 0, 0, 3);
                broken = true;
            }
            if !self.has_solid_top(x, y - 1, z) {
                self.set_block_with_metadata(x, y, z, 0, 0, 3);
                broken = true;
                if self.get_block(x, y + 1, z) == id {
                    self.set_block_with_metadata(x, y + 1, z, 0, 0, 3);
                }
            }
            if broken {
                // dropItems with the lower half's metadata (read before the removal)
                self.drop_items(x, y, z, id, m);
            } else {
                let powered = self.has_neighbor_signal(x, y, z) || self.has_neighbor_signal(x, y + 1, z);
                let source = neighbor > 0 && block::by_id(neighbor).is_some_and(|b| b.is_signal_source);
                if (powered || source) && neighbor != id {
                    self.door_update_open_state(x, y, z, powered);
                }
            }
        } else {
            if self.get_block(x, y - 1, z) != id {
                self.set_block_with_metadata(x, y, z, 0, 0, 3);
            }
            if neighbor > 0 && neighbor != id {
                self.door_neighbor_changed(x, y - 1, z, id, neighbor);
            }
        }
    }

    /// `DoorBlock.updateOpenState`: flips the open bit of the lower half (flags 2; event 1003).
    pub(super) fn door_update_open_state(&mut self, x: i32, y: i32, z: i32, open: bool) {
        self.door_update_open_state_by(x, y, z, open, false);
    }

    /// The same for a door a villager opens or closes (`by_villager`): with the overhaul on the sound is the quiet one of [`Self::villager_door_sound`] (playtest 0.7.16
    /// item 10: many villagers make doors all the time); the overhaul off, or a player or redstone: the vanilla event 1003.
    pub(super) fn door_update_open_state_by(&mut self, x: i32, y: i32, z: i32, open: bool, by_villager: bool) {
        let m = self.get_block_metadata(x, y, z);
        let upper = m & 8 != 0;
        let (lower, top) = if upper { (self.get_block_metadata(x, y - 1, z), m) } else { (m, self.get_block_metadata(x, y + 1, z)) };
        let combined = lower & 7 | if upper { 8 } else { 0 } | if top & 1 != 0 { 16 } else { 0 };
        let is_open = combined & 4 != 0;
        if is_open != open {
            let flipped = (combined & 7) ^ 4;
            if combined & 8 == 0 {
                self.set_block_metadata(x, y, z, flipped, 2);
            } else {
                self.set_block_metadata(x, y - 1, z, flipped, 2);
            }
            if by_villager {
                self.villager_door_sound(x, y, z, open);
            } else {
                self.do_event(None, 1003, x, y, z, 0);
            }
        }
    }

    /// The sound of a door or a gate a villager moves: vanilla's event 1003 (full volume) with the overhaul off; with it on the open or close sound at
    /// [`VILLAGER_DOOR_VOLUME`] (a constant, no setting), the pitch from the cell (no Random draw).
    pub(in crate::world) fn villager_door_sound(&mut self, x: i32, y: i32, z: i32, open: bool) {
        if self.vox.is_none() {
            self.do_event(None, 1003, x, y, z, 0);
            return;
        }
        let pitch = 0.9 + 0.025 * ((x.wrapping_mul(31) ^ z.wrapping_mul(17) ^ y).rem_euclid(5)) as f32;
        let name = crate::villager_sound::tagged(crate::villager_sound::Kind::Doors, if open { "random.door_open" } else { "random.door_close" });
        self.entity_notify(EntityEvent::Sound { name, x: f64::from(x) + 0.5, y: f64::from(y) + 0.5, z: f64::from(z) + 0.5, volume: VILLAGER_DOOR_VOLUME, pitch, except: None });
    }

    /// `LadderBlock.neighborChanged`: no solid block behind it breaks it.
    pub(super) fn ladder_neighbor_changed(&mut self, x: i32, y: i32, z: i32) {
        let m = self.get_block_metadata(x, y, z);
        let held = (m == 2 && self.is_solid_block(x, y, z + 1))
            || (m == 3 && self.is_solid_block(x, y, z - 1))
            || (m == 4 && self.is_solid_block(x + 1, y, z))
            || (m == 5 && self.is_solid_block(x - 1, y, z));
        if !held {
            self.drop_items(x, y, z, 65, m);
            self.set_block_with_metadata(x, y, z, 0, 0, 3);
        }
    }

    /// `FarmlandBlock.neighborChanged`: a solid material above turns it into dirt (`setBlock`, flags 3).
    pub(super) fn farmland_neighbor_changed(&mut self, x: i32, y: i32, z: i32) {
        if self.get_material(x, y + 1, z).props().solid {
            self.set_block_with_metadata(x, y, z, 3, 0, 3);
        }
    }
}
