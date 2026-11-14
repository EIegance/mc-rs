//! Redstone inputs and outputs that players or entities drive, bug-for-bug (D81): `use` of levers, buttons, wooden
//! doors and trapdoors (sounds and events included), button ticks and arrows in wooden buttons,
//! pressure plates (`onEntityCollision`, ticks, weights), tripwire (collision, ticks), note blocks (block events),
//! trapdoors by signal, daylight sensors (their block entity's tick every 20th world tick).
//!
//! Not ported (panics): `use_block` (no player) of other blocks than lever, buttons, doors, trapdoors; players on plates.
//! A player's right-click is `World::block_use` (mining.rs): doors, trapdoors, fence gates (event 1003 for all but the
//! player), levers and buttons (the click sound).

use super::*;
use crate::block_entity::BlockEntity;
use crate::entity::{Aabb, Entity};
use crate::math_helper::{cos, floor_d};

const PI_F: f32 = std::f32::consts::PI;

impl World {
    /// `Block.use(world, x, y, z, null, 1, 0.5, 0.5, 0.5)` on the block at a position (the probe's `circuse`).
    pub fn use_block(&mut self, x: i32, y: i32, z: i32) {
        let id = self.get_block(x, y, z);
        match id {
            69 => self.lever_use(x, y, z),
            77 | 143 => self.button_use(id, x, y, z),
            64 => self.door_use(x, y, z, None),
            // iron doors and trapdoors: `use` returns true and does nothing
            71 => {}
            96 => self.trapdoor_use(x, y, z, None),
            0 => {}
            // a block of ours: no use without a player
            other if block::is_extension_block(other) => {}
            other => panic!("use of block {other} is not ported"),
        }
    }

    /// `LeverBlock.use`: the lever flips (flags 3), its neighbours and the attached block's neighbours update.
    fn lever_use(&mut self, x: i32, y: i32, z: i32) {
        let m = self.get_block_metadata(x, y, z);
        let f = m & 7;
        let on = 8 - (m & 8);
        self.set_block_metadata(x, y, z, f + on, 3);
        let pitch = if on > 0 { 0.6f32 } else { 0.5f32 };
        self.entity_notify(EntityEvent::Sound { name: "random.click", x: x as f64 + 0.5, y: y as f64 + 0.5, z: z as f64 + 0.5, volume: 0.3f32, pitch, except: None });
        self.update_neighbors(x, y, z, 69);
        self.lever_update_attached(x, y, z, f);
    }

    /// The attached block's neighbours (`LeverBlock.use` / `onRemoved`).
    fn lever_update_attached(&mut self, x: i32, y: i32, z: i32, f: i32) {
        match f {
            1 => self.update_neighbors(x - 1, y, z, 69),
            2 => self.update_neighbors(x + 1, y, z, 69),
            3 => self.update_neighbors(x, y, z - 1, 69),
            4 => self.update_neighbors(x, y, z + 1, 69),
            5 | 6 => self.update_neighbors(x, y - 1, z, 69),
            _ => self.update_neighbors(x, y + 1, z, 69),
        }
    }

    /// `ButtonBlock.use`: an unpressed button is pressed (flags 3), updates, and schedules its release (stone 20,
    /// wooden 30).
    pub(super) fn button_use(&mut self, id: i32, x: i32, y: i32, z: i32) {
        let m = self.get_block_metadata(x, y, z);
        let f = m & 7;
        let on = 8 - (m & 8);
        if on == 0 {
            return;
        }
        self.set_block_metadata(x, y, z, f + on, 3);
        self.click_sound(x, y, z, 0.6f32);
        self.button_update_neighbors(id, x, y, z, f);
        self.schedule_tick(x, y, z, id, Self::button_tick_rate(id), 0);
    }

    /// `world.playSound(x + 0.5, y + 0.5, z + 0.5, "random.click", 0.3F, pitch)`.
    fn click_sound(&mut self, x: i32, y: i32, z: i32, pitch: f32) {
        self.entity_notify(EntityEvent::Sound { name: "random.click", x: x as f64 + 0.5, y: y as f64 + 0.5, z: z as f64 + 0.5, volume: 0.3f32, pitch, except: None });
    }

    /// `World.doEvent(source, event, x, y, z, data)`: the players within 64 but the source (its network id) hear / see it.
    pub(super) fn do_event(&mut self, source: Option<i32>, event: i32, x: i32, y: i32, z: i32, data: i32) {
        self.entity_notify(EntityEvent::WorldEvent { event, x, y, z, data, except: source });
    }

    fn button_tick_rate(id: i32) -> i32 {
        if id == 143 {
            30
        } else {
            20
        }
    }

    /// `ButtonBlock.updateNeighbors(world, x, y, z, dir)`: around the button and around the block it is on.
    fn button_update_neighbors(&mut self, id: i32, x: i32, y: i32, z: i32, dir: i32) {
        self.update_neighbors(x, y, z, id);
        // (`bp_floor_buttons`: a ceiling button is on the block above)
        // (a button placed with it keeps working when the switch is turned off: `floor_buttons_kept`)
        if matches!(dir, 0 | 7) && self.floor_buttons_kept() {
            self.update_neighbors(x, y + 1, z, id);
            return;
        }
        match dir {
            1 => self.update_neighbors(x - 1, y, z, id),
            2 => self.update_neighbors(x + 1, y, z, id),
            3 => self.update_neighbors(x, y, z - 1, id),
            4 => self.update_neighbors(x, y, z + 1, id),
            _ => self.update_neighbors(x, y - 1, z, id),
        }
    }

    /// `ButtonBlock.tick`: a pressed stone button releases (flags 3, updates); a wooden one re-checks its arrows.
    pub(super) fn button_tick(&mut self, id: i32, x: i32, y: i32, z: i32) {
        let m = self.get_block_metadata(x, y, z);
        if m & 8 != 0 {
            if id == 143 {
                self.button_update_pressed(id, x, y, z);
            } else {
                self.set_block_metadata(x, y, z, m & 7, 3);
                self.button_update_neighbors(id, x, y, z, m & 7);
                self.click_sound(x, y, z, 0.5f32);
            }
        }
    }

    /// `ButtonBlock.onEntityCollision`: an unpressed wooden button checks for arrows.
    pub(super) fn button_entity_collision(&mut self, id: i32, x: i32, y: i32, z: i32) {
        if id == 143 && self.get_block_metadata(x, y, z) & 8 == 0 {
            self.button_update_pressed(id, x, y, z);
        }
    }

    /// `ButtonBlock.updatePressed`: pressed while an arrow entity meets the button's box; a pressed button
    /// re-schedules its tick.
    fn button_update_pressed(&mut self, id: i32, x: i32, y: i32, z: i32) {
        let m = self.get_block_metadata(x, y, z);
        let f = m & 7;
        let pressed = m & 8 != 0;
        let b = Self::button_box(m, x, y, z, self.floor_buttons_kept());
        let arrows = self
            .entities_in_box(None, &b)
            .into_iter()
            .any(|i| matches!(self.entity_map[&i], Entity::Arrow(_)));
        if arrows && !pressed {
            self.set_block_metadata(x, y, z, f | 8, 3);
            self.button_update_neighbors(id, x, y, z, f);
            self.click_sound(x, y, z, 0.6f32);
        }
        if !arrows && pressed {
            self.set_block_metadata(x, y, z, f, 3);
            self.button_update_neighbors(id, x, y, z, f);
            self.click_sound(x, y, z, 0.5f32);
        }
        if arrows {
            self.schedule_tick(x, y, z, id, Self::button_tick_rate(id), 0);
        }
    }

    /// `ButtonBlock.updateShape(metadata)` as a world box.
    fn button_box(m: i32, x: i32, y: i32, z: i32, floor_buttons: bool) -> Aabb {
        let f = m & 7;
        if let Some(s) = floor_buttons.then(|| crate::bp_ext::building::button_shape(m)).flatten() {
            return Aabb::new(x as f64 + s[0] as f64, y as f64 + s[1] as f64, z as f64 + s[2] as f64, x as f64 + s[3] as f64, y as f64 + s[4] as f64, z as f64 + s[5] as f64);
        }
        let pressed = m & 8 > 0;
        let (y0, y1, half) = (0.375f32, 0.625f32, 0.1875f32);
        let depth = if pressed { 0.0625f32 } else { 0.125f32 };
        let s: [f32; 6] = match f {
            1 => [0.0, y0, 0.5 - half, depth, y1, 0.5 + half],
            2 => [1.0 - depth, y0, 0.5 - half, 1.0, y1, 0.5 + half],
            3 => [0.5 - half, y0, 0.0, 0.5 + half, y1, depth],
            4 => [0.5 - half, y0, 1.0 - depth, 0.5 + half, y1, 1.0],
            // other facings keep the last shape set: vanilla's static bounds (the default 0.5 +- 0.1875 / 0.125)
            _ => [0.3125, 0.375, 0.375, 0.6875, 0.625, 0.625],
        };
        Aabb::new(
            x as f64 + s[0] as f64,
            y as f64 + s[1] as f64,
            z as f64 + s[2] as f64,
            x as f64 + s[3] as f64,
            y as f64 + s[4] as f64,
            z as f64 + s[5] as f64,
        )
    }

    /// `ButtonBlock.neighborChanged`: a button whose block is gone drops.
    pub(super) fn button_neighbor_changed(&mut self, x: i32, y: i32, z: i32) {
        // (`bp_floor_buttons`: a button on a floor or ceiling holds while that block does, a wall one while its own wall does; in a world that has had
        // one placed that stays so with the switch off)
        if self.floor_buttons_kept() {
            let held = match self.get_block_metadata(x, y, z) & 7 {
                1 => self.is_solid_block(x - 1, y, z),
                2 => self.is_solid_block(x + 1, y, z),
                3 => self.is_solid_block(x, y, z - 1),
                4 => self.is_solid_block(x, y, z + 1),
                5 | 6 => self.floor_mount_ok(x, y, z),
                _ => self.is_solid_block(x, y + 1, z),
            };
            if !held {
                self.drop_and_remove(x, y, z);
            }
            return;
        }
        let any = self.is_solid_block(x - 1, y, z)
            || self.is_solid_block(x + 1, y, z)
            || self.is_solid_block(x, y, z - 1)
            || self.is_solid_block(x, y, z + 1);
        if !any {
            self.drop_and_remove(x, y, z);
            return;
        }
        let f = self.get_block_metadata(x, y, z) & 7;
        let lost = (!self.is_solid_block(x - 1, y, z) && f == 1)
            || (!self.is_solid_block(x + 1, y, z) && f == 2)
            || (!self.is_solid_block(x, y, z - 1) && f == 3)
            || (!self.is_solid_block(x, y, z + 1) && f == 4);
        if lost {
            self.drop_and_remove(x, y, z);
        }
    }

    /// `ButtonBlock.onRemoved`: a pressed button updates around itself and its block.
    pub(super) fn button_on_removed(&mut self, id: i32, x: i32, y: i32, z: i32, meta: i32) {
        if meta & 8 > 0 {
            self.button_update_neighbors(id, x, y, z, meta & 7);
        }
    }

    /// `DoorBlock.use` (wooden): the lower half's open bit flips (flags 2); event 1003 for everybody but the player.
    pub(super) fn door_use(&mut self, x: i32, y: i32, z: i32, source: Option<i32>) {
        let m = self.get_block_metadata(x, y, z);
        let upper = m & 8 != 0;
        let lower = if upper { self.get_block_metadata(x, y - 1, z) } else { m };
        let combined = lower & 7 | if upper { 8 } else { 0 };
        let flipped = (combined & 7) ^ 4;
        if combined & 8 == 0 {
            self.set_block_metadata(x, y, z, flipped, 2);
        } else {
            self.set_block_metadata(x, y - 1, z, flipped, 2);
        }
        self.do_event(source, 1003, x, y, z, 0);
    }

    /// `TrapdoorBlock.use` (wood): the open bit flips (flags 2), event 1003.
    pub(super) fn trapdoor_use(&mut self, x: i32, y: i32, z: i32, source: Option<i32>) {
        let m = self.get_block_metadata(x, y, z);
        self.set_block_metadata(x, y, z, m ^ 4, 2);
        self.do_event(source, 1003, x, y, z, 0);
    }

    /// `FenceGateBlock.use`: an open gate closes; a closed one opens away from the player (the facing turns to the
    /// player's when it faces the player's way round), event 1003.
    pub(super) fn fence_gate_use(&mut self, x: i32, y: i32, z: i32, source: i32, yaw: f32) {
        let mut m = self.get_block_metadata(x, y, z);
        if m & 4 != 0 {
            self.set_block_metadata(x, y, z, m & -5, 2);
        } else {
            let dir = (floor_d((yaw * 4.0f32 / 360.0f32) as f64 + 0.5) & 3) % 4;
            let facing = m & 3;
            if facing == (dir + 2) % 4 {
                m = dir;
            }
            self.set_block_metadata(x, y, z, m | 4, 2);
        }
        self.do_event(Some(source), 1003, x, y, z, 0);
    }

    /// `TrapdoorBlock.neighborChanged`: without its block it is removed and drops (in that order; the open-state
    /// check that follows then reads air); a signal, or a signal-source neighbour, sets the open state.
    pub(super) fn trapdoor_neighbor_changed(&mut self, x: i32, y: i32, z: i32, neighbor: i32) {
        let m = self.get_block_metadata(x, y, z);
        let (mut bx, mut bz) = (x, z);
        match m & 3 {
            0 => bz += 1,
            1 => bz -= 1,
            2 => bx += 1,
            _ => bx -= 1,
        }
        let support = self.get_block(bx, y, bz);
        // (the extension `modern-trapdoors`: it stays without a support)
        if !self.modern_trapdoors && !Self::trapdoor_can_be_placed_on(support) {
            self.set_block_with_metadata(x, y, z, 0, 0, 3);
            self.drop_items(x, y, z, 96, m);
        }
        let powered = self.has_neighbor_signal(x, y, z);
        if powered || neighbor > 0 && block::by_id(neighbor).is_some_and(|b| b.is_signal_source) {
            let m = self.get_block_metadata(x, y, z);
            if (m & 4 > 0) != powered {
                self.set_block_metadata(x, y, z, m ^ 4, 2);
                self.do_event(None, 1003, x, y, z, 0);
            }
        }
    }

    /// `TrapdoorBlock.canBePlacedOn`: a solid-blocking cube, glowstone, a slab or stairs.
    pub(super) fn trapdoor_can_be_placed_on(id: i32) -> bool {
        if id <= 0 {
            return false;
        }
        let Some(b) = block::by_id(id) else { return false };
        // (vanilla: `instanceof SlabBlock`, the stone and the wooden slab classes)
        b.material.props().solid_blocking && b.is_cube || id == 89 || matches!(b.class, "StoneSlabBlock" | "WoodenSlabBlock") || b.class == "StairsBlock"
    }

    // ---- pressure plates

    /// `AbstractPressurePlateBlock.getOutputSignal(metadata)`.
    fn plate_output(id: i32, m: i32) -> i32 {
        match id {
            70 | 72 => {
                if m == 1 {
                    15
                } else {
                    0
                }
            }
            _ => m,
        }
    }

    fn plate_set_output(id: i32, signal: i32) -> i32 {
        match id {
            70 | 72 => {
                if signal > 0 {
                    1
                } else {
                    0
                }
            }
            _ => signal,
        }
    }

    /// `AbstractPressurePlateBlock.tick`: a pressed plate re-evaluates.
    pub(super) fn plate_tick(&mut self, id: i32, x: i32, y: i32, z: i32) {
        let s = Self::plate_output(id, self.get_block_metadata(x, y, z));
        if s > 0 {
            self.plate_update_output_state(id, x, y, z, s);
        }
    }

    /// `AbstractPressurePlateBlock.onEntityCollision`: an unpressed plate evaluates.
    pub(super) fn plate_entity_collision(&mut self, id: i32, x: i32, y: i32, z: i32) {
        let s = Self::plate_output(id, self.get_block_metadata(x, y, z));
        if s == 0 {
            self.plate_update_output_state(id, x, y, z, s);
        }
    }

    /// `AbstractPressurePlateBlock.updateOutputState`: the new signal (flags 2, neighbours around and below updated),
    /// the click sounds (no draws), the tick re-scheduled while pressed (20; weighted plates 10).
    fn plate_update_output_state(&mut self, id: i32, x: i32, y: i32, z: i32, current: i32) {
        let new = self.plate_calculate_output(id, x, y, z);
        if current != new {
            self.set_block_metadata(x, y, z, Self::plate_set_output(id, new), 2);
            self.update_neighbors(x, y, z, id);
            self.update_neighbors(x, y - 1, z, id);
        }
        // the click: world.playSound(x + 0.5, y + 0.1, z + 0.5, "random.click", 0.3F, 0.5F off / 0.6F on)
        let (was_on, now_on) = (current > 0, new > 0);
        if !now_on && was_on {
            self.entity_notify(EntityEvent::Sound { name: "random.click", x: x as f64 + 0.5, y: y as f64 + 0.1, z: z as f64 + 0.5, volume: 0.3f32, pitch: 0.5f32, except: None });
        } else if now_on && !was_on {
            self.entity_notify(EntityEvent::Sound { name: "random.click", x: x as f64 + 0.5, y: y as f64 + 0.1, z: z as f64 + 0.5, volume: 0.3f32, pitch: 0.6f32, except: None });
        }
        if new > 0 {
            let rate = if id == 147 || id == 148 { 10 } else { 20 };
            self.schedule_tick(x, y, z, id, rate, 0);
        }
    }

    /// `getActivationBounds`: the plate's top, 1/8 in from the sides, a quarter high.
    fn plate_bounds(x: i32, y: i32, z: i32) -> Aabb {
        let d = 0.125f32 as f64;
        Aabb::new(x as f64 + d, y as f64, z as f64 + d, (x + 1) as f64 - d, y as f64 + 0.25, (z + 1) as f64 - d)
    }

    /// `Entity.canAvoidTraps()`: only a bat does (`BatEntity`). An id with no entity in the map is a part of an ender dragon (an
    /// `Entity`, not a bat).
    fn avoids_traps(&self, id: u64) -> bool {
        matches!(self.entity_map.get(&id), Some(Entity::Bat(_)))
    }

    /// `calculateOutputSignal`: stone plates (MOBS: `getEntitiesOfType(LivingEntity.class, box)`: a player, a mob; a bat is one but avoids traps) and wooden ones
    /// (EVERYTHING: `getEntities(null, box)`) press for the first entity that cannot avoid traps; weighted plates sum the item stacks
    /// (gold 64, iron 640 in 1.6.4) into `ceil(min / w * 15)`.
    fn plate_calculate_output(&mut self, id: i32, x: i32, y: i32, z: i32) -> i32 {
        let b = Self::plate_bounds(x, y, z);
        let ids = self.entities_in_box(None, &b);
        match id {
            70 => {
                for i in ids {
                    if matches!(self.entity_map.get(&i), Some(Entity::PathMob(_) | Entity::Player(_))) {
                        return 15;
                    }
                }
                0
            }
            72 => {
                if ids.iter().any(|&i| !self.avoids_traps(i)) {
                    15
                } else {
                    0
                }
            }
            _ => {
                let weight = if id == 147 { 64 } else { 640 };
                let mut sum = 0;
                for i in ids {
                    if let Some(Entity::Item(it)) = self.entity_map.get(&i) {
                        sum += it.stack.size;
                        if sum >= weight {
                            break;
                        }
                    }
                }
                if sum <= 0 {
                    return 0;
                }
                let f = weight.min(sum) as f32 / weight as f32;
                crate::math_helper::ceil_f(f * 15.0f32)
            }
        }
    }

    // ---- tripwire

    /// `TripwireBlock.tick`: a pressed string re-evaluates.
    pub(super) fn tripwire_tick(&mut self, x: i32, y: i32, z: i32) {
        if self.get_block_metadata(x, y, z) & 1 == 1 {
            self.tripwire_update_output_state(x, y, z);
        }
    }

    /// `TripwireBlock.onEntityCollision`: an unpressed string evaluates.
    pub(super) fn tripwire_entity_collision(&mut self, x: i32, y: i32, z: i32) {
        if self.get_block_metadata(x, y, z) & 1 != 1 {
            self.tripwire_update_output_state(x, y, z);
        }
    }

    /// `TripwireBlock.updateOutputState`: pressed while any entity meets the string's shape (`updateShape`: 3/32 high
    /// on the ground, half a block when suspended, a thin band when attached); the hooks are told (metadata, flags 3);
    /// a pressed string re-schedules its tick (10).
    fn tripwire_update_output_state(&mut self, x: i32, y: i32, z: i32) {
        let mut m = self.get_block_metadata(x, y, z);
        let was = m & 1 == 1;
        let attached = m & 4 == 4;
        let suspended = m & 2 == 2;
        let (y0, y1) = if !suspended {
            (0.0f32, 0.09375f32)
        } else if !attached {
            (0.0f32, 0.5f32)
        } else {
            (0.0625f32, 0.15625f32)
        };
        let b = Aabb::new(x as f64, y as f64 + y0 as f64, z as f64, (x + 1) as f64, y as f64 + y1 as f64, (z + 1) as f64);
        // (`TripwireBlock.updateOutputState`: any entity that cannot avoid traps - a bat passes through)
        let now = self.entities_in_box(None, &b).iter().any(|&i| !self.avoids_traps(i));
        if now && !was {
            m |= 1;
        }
        if !now && was {
            m &= -2;
        }
        if now != was {
            self.set_block_metadata(x, y, z, m, 3);
            self.tripwire_update_hooks(x, y, z, m);
        }
        if now {
            self.schedule_tick(x, y, z, 132, 10, 0);
        }
    }

    // ---- note blocks

    /// `NoteBlock.neighborChanged`: a note plays when the block becomes powered; the block entity remembers the state.
    pub(super) fn note_neighbor_changed(&mut self, x: i32, y: i32, z: i32) {
        let powered = self.has_neighbor_signal(x, y, z);
        let Some(BlockEntity::Note { note, powered: was }) = self.get_block_entity(x, y, z).cloned() else { return };
        if was != powered {
            if powered {
                self.note_play(x, y, z, note);
            }
            if let Some(BlockEntity::Note { powered: p, .. }) = self.get_block_entity(x, y, z) {
                *p = powered;
            }
        }
    }

    /// `NoteBlock.use`: the block entity's note goes up one (mod 25, `markDirty`), then `playNote`.
    pub(super) fn note_use(&mut self, x: i32, y: i32, z: i32) {
        let n = match self.get_block_entity(x, y, z) {
            Some(BlockEntity::Note { note, .. }) => {
                *note = ((*note as i32 + 1) % 25) as i8;
                *note
            }
            None => return,
            other => panic!("ClassCastException: not a note block entity ({other:?})"),
        };
        self.block_entity_mark_dirty(x, y, z);
        self.note_play(x, y, z, n);
    }

    /// `World.notifyBlockEntityChanged(x, y, z, be)`: the chunk is loaded, so it is marked dirty (`WorldChunk.markDirty`: the autosave
    /// writes it).
    pub(super) fn notify_block_entity_changed(&mut self, x: i32, z: i32) {
        if in_world(x, z) {
            if let Some(c) = self.chunks.get_mut(&(x >> 4, z >> 4)) {
                c.mark_dirty();
            }
        }
    }

    /// `BlockEntity.markDirty` (the world's part): `notifyBlockEntityChanged`, then `updateNeighborComparators` with the block there.
    pub(super) fn block_entity_mark_dirty(&mut self, x: i32, y: i32, z: i32) {
        self.notify_block_entity_changed(x, z);
        let id = self.get_block(x, y, z);
        if id > 0 && block::by_id(id).is_some() {
            self.update_neighbor_comparators(x, y, z, id);
        }
    }

    /// `NoteBlockBlockEntity.playNote`: with air above, a block event (instrument from the material below).
    pub(super) fn note_play(&mut self, x: i32, y: i32, z: i32, note: i8) {
        // `bp_observer`: tuned, punched or powered (rising edge), an observer watching the note block sees it, whether the note sounds or not
        // (a block above stops the sound; the note lives in the block entity, so no block write happens). Free without observers.
        self.observers_saw(x, y, z);
        if self.get_material(x, y + 1, z) != Material::Air {
            return;
        }
        let instrument = match self.get_material(x, y - 1, z) {
            Material::Stone => 1,
            Material::Sand => 2,
            Material::Glass => 3,
            Material::Wood => 4,
            _ => 0,
        };
        self.add_block_event(x, y, z, 25, instrument, note as i32);
    }

    // ---- daylight sensors

    /// `DaylightDetectorBlockEntity.tick`: every 20th world tick the output is recomputed.
    pub(super) fn daylight_tick(&mut self, x: i32, y: i32, z: i32) {
        if self.time % 20 == 0 && matches!(self.get_block(x, y, z), 151 | 205) {
            self.daylight_update_output_state(x, y, z);
        }
    }

    /// `DaylightDetectorBlock.updateOutputState` (a dimension with a sky): the sky light less the ambient darkness,
    /// scaled by the cosine of the sun angle eased a fifth of the way towards noon / midnight, rounded, 0..15, stored
    /// as the metadata (flags 3) when it changes.
    pub(super) fn daylight_update_output_state(&mut self, x: i32, y: i32, z: i32) {
        // (`if (!world.dimension.noSky)`: the Nether and the End leave the metadata as it is)
        if !self.has_sky_light {
            return;
        }
        let m = self.get_block_metadata(x, y, z);
        let light = self.get_light(LightType::Sky, x, y, z) - self.ambient_darkness;
        // (`bp_inverted_detector`: an inverted detector, 205, gives the dark side of the sky light with no sun angle: ref 1.21.7 `updateSignalStrength`)
        if self.get_block(x, y, z) == crate::bp_ext::blocks::INVERTED_DETECTOR {
            let v = crate::bp_ext::blocks::inverted_output(self.get_light(LightType::Sky, x, y, z), self.ambient_darkness);
            if m != v {
                self.set_block_metadata(x, y, z, v, 3);
            }
            return;
        }
        let mut a = self.time_of_day(1.0) * PI_F * 2.0;
        if a < PI_F {
            a += (0.0 - a) * 0.2;
        } else {
            a += (PI_F * 2.0 - a) * 0.2;
        }
        let mut v = (light as f32 * cos(a) + 0.5).floor() as i32;
        v = v.clamp(0, 15);
        if m != v {
            self.set_block_metadata(x, y, z, v, 3);
        }
    }
}
