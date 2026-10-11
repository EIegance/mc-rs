//! Redstone components as structures place them (unpowered), bug-for-bug: signal values (`getSignal` /
//! `getDirectSignal`) of wire, lever, buttons, pressure plates, repeaters, tripwire hooks and the redstone block;
//! `RedstoneWireBlock` (`onAdded`, `onRemoved`, `neighborChanged`, `updatePower` with its shared `HashSet` of
//! positions to update), `TripwireBlock` / `TripwireHookBlock` (`onAdded`, `neighborChanged`, `updateState`),
//! `PistonBaseBlock.checkExtended`, `RepeaterBlock` (`DiodeBlock`: `onAdded`, `neighborChanged`, `onRemoved`),
//! `LeverBlock`, `DispenserBlock` (`onAdded` facing, `neighborChanged`), `TntBlock`, pressure plates and flower pots.
//!
//! Not ported (panics): a piston that would move (block events), TNT that would be ignited, powered components
//! being removed with live outputs beyond what is written here. Sounds (`playClickSound`: its `World.random` draw
//! changes no block) and dropped items (entities) are not modelled.

use super::*;
use crate::chunk::BlockPos;

pub(crate) const REDSTONE_WIRE: i32 = 55;
const GLOWSTONE: i32 = 89;
const TRIPWIRE: i32 = 132;
const TRIPWIRE_HOOK: i32 = 131;
const REPEATER: i32 = 93;
const POWERED_REPEATER: i32 = 94;
const COMPARATOR: i32 = 149;
const POWERED_COMPARATOR: i32 = 150;
const FENCE: i32 = 85;

/// `Facings.X_OFFSET`, `Z_OFFSET`, `OPPOSITE`, `TO_DIR`.
const FX: [i32; 4] = [0, -1, 0, 1];
const FZ: [i32; 4] = [1, 0, -1, 0];
const F_OPPOSITE: [i32; 4] = [2, 3, 0, 1];
const F_TO_DIR: [i32; 4] = [3, 4, 2, 5];

/// `DiodeBlock.isDiode(block)`: repeaters and comparators, powered or not.
fn is_diode(id: i32) -> bool {
    id == REPEATER || id == POWERED_REPEATER || id == COMPARATOR || id == POWERED_COMPARATOR
}

impl World {
    /// `Block.BY_ID[id].getSignal(world, x, y, z, dir)` (`direct`: `getDirectSignal`) for a block that is not air.
    pub(super) fn block_signal(&mut self, id: i32, x: i32, y: i32, z: i32, dir: i32, direct: bool) -> i32 {
        match id {
            REDSTONE_WIRE => {
                // getDirectSignal = shouldSignal ? getSignal : 0
                if !self.wire_should_signal { 0 } else { self.wire_signal(x, y, z, dir) }
            }
            // LeverBlock
            69 => {
                let m = self.get_block_metadata(x, y, z);
                if m & 8 == 0 {
                    return 0;
                }
                if !direct {
                    return 15;
                }
                let f = m & 7;
                let on = matches!((f, dir), (0, 0) | (7, 0) | (6, 1) | (5, 1) | (4, 2) | (3, 3) | (2, 4) | (1, 5));
                if on { 15 } else { 0 }
            }
            // ButtonBlock (stone, wooden)
            77 | 143 => {
                let m = self.get_block_metadata(x, y, z);
                if m & 8 == 0 {
                    return 0;
                }
                if !direct {
                    return 15;
                }
                let f = m & 7;
                let on = matches!((f, dir), (5, 1) | (4, 2) | (3, 3) | (2, 4) | (1, 5));
                if on { 15 } else { 0 }
            }
            // PressurePlateBlock (stone, wooden): getRedstoneOutput(metadata) = metadata == 1 ? 15 : 0; the direct
            // signal only upwards (dir 1)
            70 | 72 => {
                if direct && dir != 1 {
                    return 0;
                }
                if self.get_block_metadata(x, y, z) == 1 { 15 } else { 0 }
            }
            // WeightedPressurePlateBlock: the metadata
            147 | 148 => {
                if direct && dir != 1 {
                    return 0;
                }
                self.get_block_metadata(x, y, z)
            }
            REPEATER | POWERED_REPEATER => {
                // DiodeBlock.getSignal (direct = the same); isPowered = the block is the powered repeater
                if id == REPEATER {
                    return 0;
                }
                let f = self.get_block_metadata(x, y, z) & 3;
                let out = matches!((f, dir), (0, 3) | (1, 4) | (2, 2) | (3, 5));
                if out { 15 } else { 0 }
            }
            TRIPWIRE_HOOK => {
                let m = self.get_block_metadata(x, y, z);
                if m & 8 != 8 {
                    return 0;
                }
                if !direct {
                    return 15;
                }
                let f = m & 3;
                let on = matches!((f, dir), (2, 2) | (0, 3) | (1, 4) | (3, 5));
                if on { 15 } else { 0 }
            }
            // RedstoneBlock: getSignal 15, no direct signal
            152 => {
                if direct { 0 } else { 15 }
            }
            _ => {
                if block::by_id(id).is_some_and(|b| b.is_signal_source) {
                    panic!("signal of block {id} (a redstone signal source) not ported yet");
                }
                0
            }
        }
    }

    /// `World.updateNeighborsExcept(x, y, z, block, dir)`.
    pub fn update_neighbors_except(&mut self, x: i32, y: i32, z: i32, block: i32, dir: i32) {
        if dir != 4 {
            self.neighbor_changed(x - 1, y, z, block);
        }
        if dir != 5 {
            self.neighbor_changed(x + 1, y, z, block);
        }
        if dir != 0 {
            self.neighbor_changed(x, y - 1, z, block);
        }
        if dir != 1 {
            self.neighbor_changed(x, y + 1, z, block);
        }
        if dir != 2 {
            self.neighbor_changed(x, y, z - 1, block);
        }
        if dir != 3 {
            self.neighbor_changed(x, y, z + 1, block);
        }
    }

    /// `World.getNeighborSignal(x, y, z)`: the strongest signal from the six neighbours, stopping at 15.
    pub fn get_neighbor_signal(&mut self, x: i32, y: i32, z: i32) -> i32 {
        let mut p = 0;
        for (dx, dy, dz, d) in [(0, -1, 0, 0), (0, 1, 0, 1), (0, 0, -1, 2), (0, 0, 1, 3), (-1, 0, 0, 4), (1, 0, 0, 5)] {
            let s = self.get_signal(x + dx, y + dy, z + dz, d);
            if s >= 15 {
                return 15;
            }
            if s > p {
                p = s;
            }
        }
        p
    }

    /// `dropItems(world, x, y, z, metadata, 0)` then `World.removeBlock(x, y, z)`. The drops are item entities (not
    /// ported: recorded in [`World::dropped_items`]); for these blocks they are fixed (one item, chance 1, and the
    /// `World.random` draws that decide them cannot change the outcome).
    fn drop_and_remove(&mut self, x: i32, y: i32, z: i32) {
        let id = self.get_block(x, y, z);
        let meta = self.get_block_metadata(x, y, z);
        let item = match id {
            REDSTONE_WIRE => 331,
            TRIPWIRE => 287,
            REPEATER | POWERED_REPEATER => 356,
            140 => 390,
            // the block's own item: tripwire hook, lever, pressure plates
            TRIPWIRE_HOOK | 69 | 70 | 72 => id,
            _ => 0,
        };
        if item > 0 {
            self.dropped_items.push((x, y, z, crate::item::ItemStack::new(item, 1, 0)));
        }
        if id == 140 && meta > 0 {
            // FlowerPotBlock.dropItems: the plant too
            let plant = match meta {
                1 => Some((38, 0)),
                2 => Some((37, 0)),
                3..=6 => Some((6, meta - 3)),
                7 => Some((40, 0)),
                8 => Some((39, 0)),
                9 => Some((81, 0)),
                10 => Some((32, 0)),
                11 => Some((31, 2)),
                _ => None,
            };
            if let Some((p, d)) = plant {
                self.dropped_items.push((x, y, z, crate::item::ItemStack::new(p, 1, d)));
            }
        }
        self.set_block_with_metadata(x, y, z, 0, 0, 3);
    }

    // ---- redstone wire

    /// `RedstoneWireBlock.canBePlaced`: a solid top or glowstone below.
    fn wire_can_be_placed(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.has_solid_top(x, y - 1, z) || self.get_block(x, y - 1, z) == GLOWSTONE
    }

    /// `getHighestWirePower(world, x, y, z, power)`.
    fn wire_highest(&mut self, x: i32, y: i32, z: i32, power: i32) -> i32 {
        if self.get_block(x, y, z) != REDSTONE_WIRE {
            return power;
        }
        let m = self.get_block_metadata(x, y, z);
        if m > power { m } else { power }
    }

    /// `updatePower`: `doUpdatePower`, then `updateNeighbors` of every queued position in the set's order (the set
    /// is the block object's, so its table survives `clear()`).
    fn wire_update_power(&mut self, x: i32, y: i32, z: i32) {
        self.wire_do_update_power(x, y, z, x, y, z);
        let list = self.wire_neighbors.key_list();
        self.wire_neighbors.clear();
        for p in list {
            self.update_neighbors(p.x, p.y, p.z, REDSTONE_WIRE);
        }
    }

    fn wire_do_update_power(&mut self, x: i32, y: i32, z: i32, sx: i32, sy: i32, sz: i32) {
        let old = self.get_block_metadata(x, y, z);
        let mut power = self.wire_highest(sx, sy, sz, 0);
        self.wire_should_signal = false;
        let received = self.get_neighbor_signal(x, y, z);
        self.wire_should_signal = true;
        if received > 0 && received > power - 1 {
            power = received;
        }
        let mut wire = 0;
        for i in 0..4 {
            let (mut nx, mut nz) = (x, z);
            if i == 0 {
                nx -= 1;
            }
            if i == 1 {
                nx += 1;
            }
            if i == 2 {
                nz -= 1;
            }
            if i == 3 {
                nz += 1;
            }
            if nx != sx || nz != sz {
                wire = self.wire_highest(nx, y, nz, wire);
            }
            if self.is_solid_block(nx, y, nz) && !self.is_solid_block(x, y + 1, z) {
                if (nx != sx || nz != sz) && y >= sy {
                    wire = self.wire_highest(nx, y + 1, nz, wire);
                }
            } else if !self.is_solid_block(nx, y, nz) && (nx != sx || nz != sz) && y <= sy {
                wire = self.wire_highest(nx, y - 1, nz, wire);
            }
        }
        if wire > power {
            power = wire - 1;
        } else if power > 0 {
            power -= 1;
        } else {
            power = 0;
        }
        if received > power - 1 {
            power = received;
        }
        if old != power {
            self.set_block_metadata(x, y, z, power, 2);
            for (dx, dy, dz) in [(0, 0, 0), (-1, 0, 0), (1, 0, 0), (0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1)] {
                self.wire_neighbors.insert(BlockPos { x: x + dx, y: y + dy, z: z + dz }, ());
            }
        }
    }

    /// `updateNeighborsOfWire(x, y, z)`: only if a wire is there.
    fn wire_update_neighbors_of(&mut self, x: i32, y: i32, z: i32) {
        if self.get_block(x, y, z) == REDSTONE_WIRE {
            self.update_neighbors(x, y, z, REDSTONE_WIRE);
            self.update_neighbors(x - 1, y, z, REDSTONE_WIRE);
            self.update_neighbors(x + 1, y, z, REDSTONE_WIRE);
            self.update_neighbors(x, y, z - 1, REDSTONE_WIRE);
            self.update_neighbors(x, y, z + 1, REDSTONE_WIRE);
            self.update_neighbors(x, y - 1, z, REDSTONE_WIRE);
            self.update_neighbors(x, y + 1, z, REDSTONE_WIRE);
        }
    }

    /// The four horizontal neighbours' wires and, beside a solid block, the one above it, else the one below.
    fn wire_update_around(&mut self, x: i32, y: i32, z: i32) {
        self.wire_update_neighbors_of(x - 1, y, z);
        self.wire_update_neighbors_of(x + 1, y, z);
        self.wire_update_neighbors_of(x, y, z - 1);
        self.wire_update_neighbors_of(x, y, z + 1);
        for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
            if self.is_solid_block(x + dx, y, z + dz) {
                self.wire_update_neighbors_of(x + dx, y + 1, z + dz);
            } else {
                self.wire_update_neighbors_of(x + dx, y - 1, z + dz);
            }
        }
    }

    /// `RedstoneWireBlock.onAdded`.
    pub(super) fn wire_on_added(&mut self, x: i32, y: i32, z: i32) {
        self.wire_update_power(x, y, z);
        self.update_neighbors(x, y + 1, z, REDSTONE_WIRE);
        self.update_neighbors(x, y - 1, z, REDSTONE_WIRE);
        self.wire_update_around(x, y, z);
    }

    /// `RedstoneWireBlock.onRemoved`.
    pub(super) fn wire_on_removed(&mut self, x: i32, y: i32, z: i32) {
        self.update_neighbors(x, y + 1, z, REDSTONE_WIRE);
        self.update_neighbors(x, y - 1, z, REDSTONE_WIRE);
        self.update_neighbors(x + 1, y, z, REDSTONE_WIRE);
        self.update_neighbors(x - 1, y, z, REDSTONE_WIRE);
        self.update_neighbors(x, y, z + 1, REDSTONE_WIRE);
        self.update_neighbors(x, y, z - 1, REDSTONE_WIRE);
        self.wire_update_power(x, y, z);
        self.wire_update_around(x, y, z);
    }

    /// `RedstoneWireBlock.neighborChanged`.
    pub(super) fn wire_neighbor_changed(&mut self, x: i32, y: i32, z: i32) {
        if self.wire_can_be_placed(x, y, z) {
            self.wire_update_power(x, y, z);
        } else {
            self.drop_and_remove(x, y, z);
        }
    }

    /// `RedstoneWireBlock.shouldConnectTo(world, x, y, z, side)`.
    fn wire_should_connect_to(&mut self, x: i32, y: i32, z: i32, side: i32) -> bool {
        let id = self.get_block(x, y, z);
        if id == REDSTONE_WIRE {
            return true;
        }
        if id == 0 {
            return false;
        }
        if id != REPEATER && id != POWERED_REPEATER {
            // Block.isSignalSource: the wire's own flag is handled above; others from the table
            return block::by_id(id).is_some_and(|b| b.is_signal_source) && side != -1;
        }
        let m = self.get_block_metadata(x, y, z) & 3;
        side == m || side == F_OPPOSITE[m as usize]
    }

    /// `RedstoneWireBlock.connectsTo`.
    fn wire_connects_to(&mut self, x: i32, y: i32, z: i32, side: i32) -> bool {
        if self.wire_should_connect_to(x, y, z, side) {
            return true;
        }
        if self.get_block(x, y, z) == POWERED_REPEATER {
            let m = self.get_block_metadata(x, y, z);
            return side == (m & 3);
        }
        false
    }

    /// `RedstoneWireBlock.getSignal` (with `shouldSignal` set).
    #[allow(clippy::if_same_then_else)]
    fn wire_signal(&mut self, x: i32, y: i32, z: i32, dir: i32) -> i32 {
        let m = self.get_block_metadata(x, y, z);
        if m == 0 {
            return 0;
        }
        if dir == 1 {
            return m;
        }
        let mut w = self.wire_connects_to(x - 1, y, z, 1)
            || !self.is_solid_block(x - 1, y, z) && self.wire_connects_to(x - 1, y - 1, z, -1);
        let mut e = self.wire_connects_to(x + 1, y, z, 3)
            || !self.is_solid_block(x + 1, y, z) && self.wire_connects_to(x + 1, y - 1, z, -1);
        let mut n = self.wire_connects_to(x, y, z - 1, 2)
            || !self.is_solid_block(x, y, z - 1) && self.wire_connects_to(x, y - 1, z - 1, -1);
        let mut s = self.wire_connects_to(x, y, z + 1, 0)
            || !self.is_solid_block(x, y, z + 1) && self.wire_connects_to(x, y - 1, z + 1, -1);
        if !self.is_solid_block(x, y + 1, z) {
            if self.is_solid_block(x - 1, y, z) && self.wire_connects_to(x - 1, y + 1, z, -1) {
                w = true;
            }
            if self.is_solid_block(x + 1, y, z) && self.wire_connects_to(x + 1, y + 1, z, -1) {
                e = true;
            }
            if self.is_solid_block(x, y, z - 1) && self.wire_connects_to(x, y + 1, z - 1, -1) {
                n = true;
            }
            if self.is_solid_block(x, y, z + 1) && self.wire_connects_to(x, y + 1, z + 1, -1) {
                s = true;
            }
        }
        if !n && !e && !w && !s && (2..=5).contains(&dir) {
            m
        } else if dir == 2 && n && !w && !e {
            m
        } else if dir == 3 && s && !w && !e {
            m
        } else if dir == 4 && w && !n && !s {
            m
        } else if dir == 5 && e && !n && !s {
            m
        } else {
            0
        }
    }

    /// `World.isSolidBlock(x, y, z)`: `Block.isSolid` (solid-blocking material and a cube).
    pub fn is_solid_block(&mut self, x: i32, y: i32, z: i32) -> bool {
        block::is_solid(self.get_block(x, y, z))
    }

    // ---- tripwire and tripwire hooks

    /// `TripwireBlock.onAdded`: metadata 0 on a solid top, else 2 (flags 3, overwriting the placed metadata), then
    /// the hooks.
    pub(super) fn tripwire_on_added(&mut self, x: i32, y: i32, z: i32) {
        let m = if self.has_solid_top(x, y - 1, z) { 0 } else { 2 };
        self.set_block_metadata(x, y, z, m, 3);
        self.tripwire_update_hooks(x, y, z, m);
    }

    /// `TripwireBlock.onRemoved`.
    pub(super) fn tripwire_on_removed(&mut self, x: i32, y: i32, z: i32, meta: i32) {
        self.tripwire_update_hooks(x, y, z, meta | 1);
    }

    /// `TripwireBlock.neighborChanged`: the "suspended" bit no longer matching the block below breaks it.
    pub(super) fn tripwire_neighbor_changed(&mut self, x: i32, y: i32, z: i32) {
        let m = self.get_block_metadata(x, y, z);
        let suspended = m & 2 == 2;
        let no_top = !self.has_solid_top(x, y - 1, z);
        if suspended != no_top {
            self.drop_and_remove(x, y, z);
        }
    }

    /// `TripwireBlock.updateTripwireHooks`: along +z then -x (`Facings` 0 and 1), up to 41 blocks of tripwire, a hook
    /// facing back gets `updateState`.
    fn tripwire_update_hooks(&mut self, x: i32, y: i32, z: i32, meta: i32) {
        for f in 0..2usize {
            for i in 1..42 {
                let (nx, nz) = (x + FX[f] * i, z + FZ[f] * i);
                let id = self.get_block(nx, y, nz);
                if id == TRIPWIRE_HOOK {
                    let hm = self.get_block_metadata(nx, y, nz);
                    if hm & 3 == F_OPPOSITE[f] {
                        self.hook_update_state(nx, y, nz, id, hm, true, i, meta);
                    }
                    break;
                }
                if id != TRIPWIRE {
                    break;
                }
            }
        }
    }

    /// `TripwireHookBlock.canBePlaced(world, x, y, z)`: a solid block on any side.
    fn hook_can_be_placed(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.is_solid_block(x - 1, y, z)
            || self.is_solid_block(x + 1, y, z)
            || self.is_solid_block(x, y, z - 1)
            || self.is_solid_block(x, y, z + 1)
    }

    /// `TripwireHookBlock.neighborChanged` (ignored when the neighbour is a hook).
    pub(super) fn hook_neighbor_changed(&mut self, x: i32, y: i32, z: i32, neighbor: i32) {
        if neighbor == TRIPWIRE_HOOK {
            return;
        }
        if !self.hook_can_be_placed(x, y, z) {
            self.drop_and_remove(x, y, z);
            return;
        }
        let m = self.get_block_metadata(x, y, z);
        let f = m & 3;
        let mut lost = false;
        if !self.is_solid_block(x - 1, y, z) && f == 3 {
            lost = true;
        }
        if !self.is_solid_block(x + 1, y, z) && f == 1 {
            lost = true;
        }
        if !self.is_solid_block(x, y, z - 1) && f == 0 {
            lost = true;
        }
        if !self.is_solid_block(x, y, z + 1) && f == 2 {
            lost = true;
        }
        if lost {
            self.drop_and_remove(x, y, z);
        }
    }

    /// `TripwireHookBlock.onRemoved`.
    pub(super) fn hook_on_removed(&mut self, x: i32, y: i32, z: i32, meta: i32) {
        let attached = meta & 4 == 4;
        let powered = meta & 8 == 8;
        if attached || powered {
            self.hook_update_state(x, y, z, 0, meta, false, -1, 0);
        }
        if powered {
            self.update_neighbors(x, y, z, TRIPWIRE_HOOK);
            self.hook_update_facing_neighbor(x, y, z, meta & 3);
        }
    }

    /// The neighbour behind a hook (`updateNeighbors(world, x, y, z, facing)`'s second part).
    fn hook_update_facing_neighbor(&mut self, x: i32, y: i32, z: i32, f: i32) {
        match f {
            3 => self.update_neighbors(x - 1, y, z, TRIPWIRE_HOOK),
            1 => self.update_neighbors(x + 1, y, z, TRIPWIRE_HOOK),
            0 => self.update_neighbors(x, y, z - 1, TRIPWIRE_HOOK),
            2 => self.update_neighbors(x, y, z + 1, TRIPWIRE_HOOK),
            _ => {}
        }
    }

    /// `TripwireHookBlock.updateState(world, x, y, z, block, metadata, updateNeighbors, distanceToTripwire,
    /// tripwireMetadata)`.
    #[allow(clippy::too_many_arguments)]
    fn hook_update_state(&mut self, x: i32, y: i32, z: i32, block: i32, meta: i32, update: bool, dist: i32, wire_meta: i32) {
        let f = meta & 3;
        let was_attached = meta & 4 == 4;
        let was_powered = meta & 8 == 8;
        let mut attached = block == TRIPWIRE_HOOK;
        let mut powered = false;
        let suspended = !self.has_solid_top(x, y - 1, z);
        let (dx, dz) = (FX[f as usize], FZ[f as usize]);
        let mut other = 0;
        let mut wires = [0i32; 42];
        for i in 1..42 {
            let (nx, nz) = (x + dx * i, z + dz * i);
            let id = self.get_block(nx, y, nz);
            if id == TRIPWIRE_HOOK {
                let om = self.get_block_metadata(nx, y, nz);
                if om & 3 == F_OPPOSITE[f as usize] {
                    other = i;
                }
                break;
            }
            if id != TRIPWIRE && i != dist {
                wires[i as usize] = -1;
                attached = false;
            } else {
                let wm = if i == dist { wire_meta } else { self.get_block_metadata(nx, y, nz) };
                let not_disarmed = wm & 8 != 8;
                let triggered = wm & 1 == 1;
                let wire_suspended = wm & 2 == 2;
                attached &= wire_suspended == suspended;
                powered |= not_disarmed && triggered;
                wires[i as usize] = wm;
                if i == dist {
                    let rate = 10;
                    self.schedule_tick(x, y, z, block, rate, 0);
                    attached &= not_disarmed;
                }
            }
        }
        let attached = attached & (other > 1);
        let powered = powered & attached;
        let bits = (if attached { 4 } else { 0 }) | (if powered { 8 } else { 0 });
        let meta = f | bits;
        if other > 0 {
            let (ox, oz) = (x + dx * other, z + dz * other);
            let of = F_OPPOSITE[f as usize];
            self.set_block_metadata(ox, y, oz, of | bits, 3);
            self.update_neighbors(ox, y, oz, TRIPWIRE_HOOK);
            self.hook_update_facing_neighbor(ox, y, oz, of);
            // playClickSound (here and below for this hook): the "detached" sound draws World.random for its
            // pitch; World.random is not modelled (no block depends on it here)
        }
        if block > 0 {
            self.set_block_metadata(x, y, z, meta, 3);
            if update {
                self.update_neighbors(x, y, z, TRIPWIRE_HOOK);
                self.hook_update_facing_neighbor(x, y, z, f);
            }
        }
        if was_attached != attached {
            for i in 1..other {
                let (nx, nz) = (x + dx * i, z + dz * i);
                let mut wm = wires[i as usize];
                if wm >= 0 {
                    if attached {
                        wm |= 4;
                    } else {
                        wm &= -5;
                    }
                    self.set_block_metadata(nx, y, nz, wm, 3);
                }
            }
        }
        let _ = was_powered;
    }

    // ---- pistons

    /// `PistonBaseBlock.onAdded` (no block entity at a piston) / `neighborChanged` -> `checkExtended`: a piston
    /// that would extend or retract queues a block event - not ported.
    pub(super) fn piston_check_extended(&mut self, x: i32, y: i32, z: i32) {
        let m = self.get_block_metadata(x, y, z);
        let f = m & 7;
        if f == 7 {
            return;
        }
        let extend = self.piston_should_extend(x, y, z, f);
        let extended = m & 8 != 0;
        if extend && !extended {
            // a blocked piston does nothing; otherwise world.addBlockEvent (not ported)
            assert!(!self.piston_can_extend(x, y, z, f), "piston extension (block event) not ported yet");
        } else if !extend && extended {
            // setBlockMetadata(facing, 2) then world.addBlockEvent (not ported)
            panic!("piston retraction (block event) not ported yet");
        }
    }

    /// `PistonBaseBlock.canMoveBlock(block, world, x, y, z, allowBreaking)`.
    fn piston_can_move(&mut self, id: i32, x: i32, y: i32, z: i32, allow_breaking: bool) -> bool {
        if id == 49 {
            return false;
        }
        let p = block::by_id(id).expect("registered");
        if id != 29 && id != 33 {
            if p.mining_time == -1.0 {
                return false;
            }
            if p.piston_move_behavior == 2 {
                return false;
            }
            if p.piston_move_behavior == 1 {
                return allow_breaking;
            }
        } else if self.get_block_metadata(x, y, z) & 8 != 0 {
            return false;
        }
        !p.has_block_entity
    }

    /// `PistonBaseBlock.canExtend(world, x, y, z, dir)`: up to 12 movable blocks in front, then air or a breakable one.
    fn piston_can_extend(&mut self, x: i32, y: i32, z: i32, dir: i32) -> bool {
        const DX: [i32; 6] = [0, 0, 0, 0, -1, 1];
        const DY: [i32; 6] = [-1, 1, 0, 0, 0, 0];
        const DZ: [i32; 6] = [0, 0, -1, 1, 0, 0];
        let d = dir as usize;
        let (mut nx, mut ny, mut nz) = (x + DX[d], y + DY[d], z + DZ[d]);
        for i in 0..13 {
            if ny <= 0 || ny >= 255 {
                return false;
            }
            let id = self.get_block(nx, ny, nz);
            if id != 0 {
                if !self.piston_can_move(id, nx, ny, nz, true) {
                    return false;
                }
                if block::by_id(id).expect("registered").piston_move_behavior != 1 {
                    if i == 12 {
                        return false;
                    }
                    nx += DX[d];
                    ny += DY[d];
                    nz += DZ[d];
                    continue;
                }
            }
            break;
        }
        true
    }

    /// `PistonBaseBlock.shouldExtend`.
    fn piston_should_extend(&mut self, x: i32, y: i32, z: i32, f: i32) -> bool {
        (f != 0 && self.get_signal(x, y - 1, z, 0) > 0)
            || (f != 1 && self.get_signal(x, y + 1, z, 1) > 0)
            || (f != 2 && self.get_signal(x, y, z - 1, 2) > 0)
            || (f != 3 && self.get_signal(x, y, z + 1, 3) > 0)
            || (f != 5 && self.get_signal(x + 1, y, z, 5) > 0)
            || (f != 4 && self.get_signal(x - 1, y, z, 4) > 0)
            || self.get_signal(x, y, z, 0) > 0
            || self.get_signal(x, y + 2, z, 1) > 0
            || self.get_signal(x, y + 1, z - 1, 2) > 0
            || self.get_signal(x, y + 1, z + 1, 3) > 0
            || self.get_signal(x - 1, y + 1, z, 4) > 0
            || self.get_signal(x + 1, y + 1, z, 5) > 0
    }

    // ---- repeaters (DiodeBlock)

    /// `DiodeBlock.onAdded` -> `updateNeighbors`: the block in front, then its neighbours except back here.
    pub(super) fn repeater_on_added(&mut self, x: i32, y: i32, z: i32, id: i32) {
        let f = self.get_block_metadata(x, y, z) & 3;
        if f == 1 {
            self.neighbor_changed(x + 1, y, z, id);
            self.update_neighbors_except(x + 1, y, z, id, 4);
        }
        if f == 3 {
            self.neighbor_changed(x - 1, y, z, id);
            self.update_neighbors_except(x - 1, y, z, id, 5);
        }
        if f == 2 {
            self.neighbor_changed(x, y, z + 1, id);
            self.update_neighbors_except(x, y, z + 1, id, 2);
        }
        if f == 0 {
            self.neighbor_changed(x, y, z - 1, id);
            self.update_neighbors_except(x, y, z - 1, id, 3);
        }
    }

    /// `DiodeBlock.neighborChanged`: without a solid top below the repeater breaks (and updates all around), else
    /// `checkOutputState`.
    pub(super) fn repeater_neighbor_changed(&mut self, x: i32, y: i32, z: i32, id: i32) {
        if !self.has_solid_top(x, y - 1, z) {
            self.drop_and_remove(x, y, z);
            self.update_neighbors(x + 1, y, z, id);
            self.update_neighbors(x - 1, y, z, id);
            self.update_neighbors(x, y, z + 1, id);
            self.update_neighbors(x, y, z - 1, id);
            self.update_neighbors(x, y - 1, z, id);
            self.update_neighbors(x, y + 1, z, id);
            return;
        }
        let m = self.get_block_metadata(x, y, z);
        if self.repeater_locked(x, y, z, m) {
            return;
        }
        let should = self.repeater_input(x, y, z, m) > 0;
        let powered = id == POWERED_REPEATER;
        // willTickThisTick: false outside the server's tick of scheduled ticks (generation never is inside it)
        if powered != should {
            let f = m & 3;
            let mut priority = -1;
            let (bx, bz) = (x - FX[f as usize], z - FZ[f as usize]);
            let behind = self.get_block(bx, y, bz);
            if is_diode(behind) && self.get_block_metadata(bx, y, bz) & 3 != f {
                priority = -3;
            } else if powered {
                priority = -2;
            }
            let delay = [1, 2, 3, 4][((m & 12) >> 2) as usize] * 2;
            self.schedule_tick(x, y, z, id, delay, priority);
        }
    }

    /// `DiodeBlock.getInputSignal`: the signal from behind (a wire's level counts).
    fn repeater_input(&mut self, x: i32, y: i32, z: i32, m: i32) -> i32 {
        let f = (m & 3) as usize;
        let (nx, nz) = (x + FX[f], z + FZ[f]);
        let s = self.get_signal(nx, y, nz, F_TO_DIR[f]);
        if s >= 15 {
            return s;
        }
        let wire = if self.get_block(nx, y, nz) == REDSTONE_WIRE { self.get_block_metadata(nx, y, nz) } else { 0 };
        s.max(wire)
    }

    /// `RepeaterBlock.isLocked`: a powered diode at a side.
    fn repeater_locked(&mut self, x: i32, y: i32, z: i32, m: i32) -> bool {
        let side = |w: &mut World, x: i32, y: i32, z: i32, dir: i32| -> i32 {
            let id = w.get_block(x, y, z);
            if !is_diode(id) {
                0
            } else if id == REDSTONE_WIRE {
                w.get_block_metadata(x, y, z)
            } else {
                w.get_direct_signal(x, y, z, dir)
            }
        };
        let v = match m & 3 {
            0 | 2 => side(self, x - 1, y, z, 4).max(side(self, x + 1, y, z, 5)),
            _ => side(self, x, y, z + 1, 3).max(side(self, x, y, z - 1, 2)),
        };
        v > 0
    }

    /// `RepeaterBlock.onRemoved` -> `updateNeighbors` (the block in front).
    pub(super) fn repeater_on_removed(&mut self, x: i32, y: i32, z: i32, id: i32) {
        // updateNeighbors reads the facing from the world: onRemoved runs before the new metadata is written, so
        // this is still the repeater's
        let f = self.get_block_metadata(x, y, z) & 3;
        if f == 1 {
            self.neighbor_changed(x + 1, y, z, id);
            self.update_neighbors_except(x + 1, y, z, id, 4);
        }
        if f == 3 {
            self.neighbor_changed(x - 1, y, z, id);
            self.update_neighbors_except(x - 1, y, z, id, 5);
        }
        if f == 2 {
            self.neighbor_changed(x, y, z + 1, id);
            self.update_neighbors_except(x, y, z + 1, id, 2);
        }
        if f == 0 {
            self.neighbor_changed(x, y, z - 1, id);
            self.update_neighbors_except(x, y, z - 1, id, 3);
        }
    }

    // ---- lever, pressure plates, flower pot, dispenser, TNT

    /// `LeverBlock.neighborChanged`: no support at all, or none on the attached side, breaks it.
    pub(super) fn lever_neighbor_changed(&mut self, x: i32, y: i32, z: i32) {
        let any = self.is_solid_block(x - 1, y, z)
            || self.is_solid_block(x + 1, y, z)
            || self.is_solid_block(x, y, z - 1)
            || self.is_solid_block(x, y, z + 1)
            || self.has_solid_top(x, y - 1, z)
            || self.is_solid_block(x, y + 1, z);
        if !any {
            self.drop_and_remove(x, y, z);
            return;
        }
        let f = self.get_block_metadata(x, y, z) & 7;
        let mut lost = false;
        if !self.is_solid_block(x - 1, y, z) && f == 1 {
            lost = true;
        }
        if !self.is_solid_block(x + 1, y, z) && f == 2 {
            lost = true;
        }
        if !self.is_solid_block(x, y, z - 1) && f == 3 {
            lost = true;
        }
        if !self.is_solid_block(x, y, z + 1) && f == 4 {
            lost = true;
        }
        if !self.has_solid_top(x, y - 1, z) && f == 5 {
            lost = true;
        }
        if !self.has_solid_top(x, y - 1, z) && f == 6 {
            lost = true;
        }
        if !self.is_solid_block(x, y + 1, z) && f == 0 {
            lost = true;
        }
        if !self.is_solid_block(x, y + 1, z) && f == 7 {
            lost = true;
        }
        if lost {
            self.drop_and_remove(x, y, z);
        }
    }

    /// `LeverBlock.onRemoved`: a powered lever updates around itself and the block it is attached to.
    pub(super) fn lever_on_removed(&mut self, x: i32, y: i32, z: i32, meta: i32) {
        if meta & 8 > 0 {
            self.update_neighbors(x, y, z, 69);
            match meta & 7 {
                1 => self.update_neighbors(x - 1, y, z, 69),
                2 => self.update_neighbors(x + 1, y, z, 69),
                3 => self.update_neighbors(x, y, z - 1, 69),
                4 => self.update_neighbors(x, y, z + 1, 69),
                5 | 6 => self.update_neighbors(x, y - 1, z, 69),
                _ => self.update_neighbors(x, y + 1, z, 69),
            }
        }
    }

    /// `AbstractPressurePlateBlock.neighborChanged`: no solid top (or fence) below breaks it.
    pub(super) fn plate_neighbor_changed(&mut self, x: i32, y: i32, z: i32) {
        // FenceBlock.shouldConnectTo: fence or nether brick fence
        let below = self.get_block(x, y - 1, z);
        let ok = self.has_solid_top(x, y - 1, z) || below == FENCE || below == 113;
        if !ok {
            self.drop_and_remove(x, y, z);
        }
    }

    /// `AbstractPressurePlateBlock.onRemoved`: a pressed plate updates around itself and below.
    pub(super) fn plate_on_removed(&mut self, x: i32, y: i32, z: i32, id: i32, meta: i32) {
        let out = match id {
            70 | 72 => {
                if meta == 1 { 15 } else { 0 }
            }
            _ => meta,
        };
        if out > 0 {
            self.update_neighbors(x, y, z, id);
            self.update_neighbors(x, y - 1, z, id);
        }
    }

    /// `FlowerPotBlock.neighborChanged`: no solid top below breaks it.
    pub(super) fn flower_pot_neighbor_changed(&mut self, x: i32, y: i32, z: i32) {
        if !self.has_solid_top(x, y - 1, z) {
            self.drop_and_remove(x, y, z);
        }
    }

    /// `DispenserBlock.onAdded` -> `updateFacing`: facing away from the one solid-rendering side (flags 2).
    pub(super) fn dispenser_on_added(&mut self, x: i32, y: i32, z: i32) {
        let solid = |w: &mut World, x: i32, y: i32, z: i32| block::is_solid_render(w.get_block(x, y, z));
        let n = solid(self, x, y, z - 1);
        let s = solid(self, x, y, z + 1);
        let w = solid(self, x - 1, y, z);
        let e = solid(self, x + 1, y, z);
        let mut f = 3;
        if n && !s {
            f = 3;
        }
        if s && !n {
            f = 2;
        }
        if w && !e {
            f = 5;
        }
        if e && !w {
            f = 4;
        }
        self.set_block_metadata(x, y, z, f, 2);
    }

    /// `DispenserBlock.neighborChanged`: power (here or above) schedules a dispense and sets the triggered bit.
    pub(super) fn dispenser_neighbor_changed(&mut self, x: i32, y: i32, z: i32, id: i32) {
        let powered = self.has_neighbor_signal(x, y, z) || self.has_neighbor_signal(x, y + 1, z);
        let m = self.get_block_metadata(x, y, z);
        let triggered = m & 8 != 0;
        if powered && !triggered {
            self.schedule_tick(x, y, z, id, 4, 0);
            self.set_block_metadata(x, y, z, m | 8, 4);
        } else if !powered && triggered {
            self.set_block_metadata(x, y, z, m & -9, 4);
        }
    }

    /// `TntBlock.onAdded` / `neighborChanged`: a powered TNT is ignited (an entity) and removed - not ported.
    pub(super) fn tnt_check(&mut self, x: i32, y: i32, z: i32) {
        assert!(!self.has_neighbor_signal(x, y, z), "TNT ignition not ported yet");
    }
}
