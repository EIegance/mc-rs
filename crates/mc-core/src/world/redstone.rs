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
use crate::block_entity::BlockEntity;
use crate::chunk::BlockPos;
use crate::item::ItemStack;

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
    /// `RedstoneTorchBlock.onAdded`: a torch with metadata 0 finds its support like `TorchBlock`; a lit one updates its
    /// six neighbours.
    pub(super) fn rstorch_on_added(&mut self, id: i32, x: i32, y: i32, z: i32) {
        if self.get_block_metadata(x, y, z) == 0 {
            self.torch_on_added(id, x, y, z);
        }
        if id == 76 {
            for (dx, dy, dz) in [(0, -1, 0), (0, 1, 0), (-1, 0, 0), (1, 0, 0), (0, 0, -1), (0, 0, 1)] {
                self.update_neighbors(x + dx, y + dy, z + dz, id);
            }
        }
    }

    /// `RedstoneTorchBlock.hasNeighborSignal`: the signal into the block the torch is attached to.
    fn rstorch_has_neighbor_signal(&mut self, x: i32, y: i32, z: i32) -> bool {
        match self.get_block_metadata(x, y, z) {
            5 => self.get_signal(x, y - 1, z, 0) > 0,
            3 => self.get_signal(x, y, z - 1, 2) > 0,
            4 => self.get_signal(x, y, z + 1, 3) > 0,
            1 => self.get_signal(x - 1, y, z, 4) > 0,
            2 => self.get_signal(x + 1, y, z, 5) > 0,
            _ => false,
        }
    }

    /// `RedstoneTorchBlock.neighborChanged`: unless it broke, a lit torch with a signal or an unlit one without
    /// schedules its tick (2).
    pub(super) fn rstorch_neighbor_changed(&mut self, id: i32, x: i32, y: i32, z: i32) {
        if !self.torch_try_break(id, x, y, z) {
            let powered = self.rstorch_has_neighbor_signal(x, y, z);
            if (id == 76 && powered) || (id == 75 && !powered) {
                self.schedule_tick(x, y, z, id, 2, 0);
            }
        }
    }

    /// `RedstoneTorchBlock.shouldBurnOut(x, y, z, logToggle)`: eight recorded toggles at this position within the
    /// last 60 ticks.
    fn rstorch_should_burn_out(&mut self, x: i32, y: i32, z: i32, log: bool) -> bool {
        if log {
            self.torch_toggles.push((x, y, z, self.time));
        }
        let mut n = 0;
        for &(tx, ty, tz, _) in &self.torch_toggles {
            if tx == x && ty == y && tz == z {
                n += 1;
                if n >= 8 {
                    return true;
                }
            }
        }
        false
    }

    /// `RedstoneTorchBlock.tick`: expired toggles are dropped; a lit torch with a signal goes out (flags 3) and, if it
    /// toggled too often, fizzes (a sound's two `nextFloat`, five smoke particles' three `nextDouble` each); an unlit
    /// one without a signal that has not burnt out lights again.
    pub(super) fn rstorch_tick(&mut self, id: i32, x: i32, y: i32, z: i32) {
        let powered = self.rstorch_has_neighbor_signal(x, y, z);
        while !self.torch_toggles.is_empty() && self.time - self.torch_toggles[0].3 > 60 {
            self.torch_toggles.remove(0);
        }
        let meta = self.get_block_metadata(x, y, z);
        if id == 76 {
            if powered {
                self.set_block_with_metadata(x, y, z, 75, meta, 3);
                if self.rstorch_should_burn_out(x, y, z, true) {
                    self.torch_burnouts += 1;
                    self.torch_burnout_log.push((x, y, z));
                    // `world.playSound(x + 0.5F, y + 0.5F, z + 0.5F, "random.fizz", 0.5F, 2.6F + (r - r) * 0.8F)`: the two
                    // `world.random` floats, the sound to the players in range (the SoundEvent packet)
                    let (r1, r2) = (self.random.next_float(), self.random.next_float());
                    let pitch = 2.6f32 + (r1 - r2) * 0.8f32;
                    let (sx, sy, sz) = ((x as f32 + 0.5f32) as f64, (y as f32 + 0.5f32) as f64, (z as f32 + 0.5f32) as f64);
                    self.entity_notify(EntityEvent::Sound { name: "random.fizz", x: sx, y: sy, z: sz, volume: 0.5f32, pitch, except: None });
                    // `RedstoneTorchBlock.tick`: five smoke particles from the tick's Random (`random`, which is `world.random`).
                    // The server's `addParticle` is empty, so nothing is sent for them.
                    for _ in 0..5 {
                        self.random.next_double();
                        self.random.next_double();
                        self.random.next_double();
                    }
                }
            }
        } else if !powered && !self.rstorch_should_burn_out(x, y, z, false) {
            self.set_block_with_metadata(x, y, z, 76, meta, 3);
        }
    }

    /// `Block.BY_ID[id].getSignal(world, x, y, z, dir)` (`direct`: `getDirectSignal`) for a block that is not air.
    pub(super) fn block_signal(&mut self, id: i32, x: i32, y: i32, z: i32, dir: i32, direct: bool) -> i32 {
        match id {
            REDSTONE_WIRE => {
                // getDirectSignal = shouldSignal ? getSignal : 0
                if !self.wire_should_signal { 0 } else { self.wire_signal(x, y, z, dir) }
            }
            // RedstoneTorchBlock: lit torches power everything but the side they sit on; the direct signal only downwards
            75 => 0,
            76 => {
                let m = self.get_block_metadata(x, y, z);
                let off = matches!((m, dir), (5, 1) | (3, 3) | (4, 2) | (1, 5) | (2, 4));
                let s = if off { 0 } else { 15 };
                if direct && dir != 0 { 0 } else { s }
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
                let on = matches!((f, dir), (5, 1) | (4, 2) | (3, 3) | (2, 4) | (1, 5))
                    // (`bp_floor_buttons`: the lever's floor 6 and ceiling 7, 0; a button placed with it keeps working when it is turned off)
                    || (self.floor_buttons_kept() && matches!((f, dir), (6, 1) | (7, 0) | (0, 0)));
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
            COMPARATOR | POWERED_COMPARATOR => self.comparator_signal(id, x, y, z, dir),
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
            // DetectorRailBlock: pressed = 15; the direct signal only upwards
            28 => {
                if self.get_block_metadata(x, y, z) & 8 == 0 {
                    return 0;
                }
                if direct && dir != 1 { 0 } else { 15 }
            }
            // ChestBlock (trapped chest): the number of players with it open (0: no players), after getBlockEntity
            146 => {
                self.get_block_entity(x, y, z);
                // getDirectSignal: only upwards (dir 1); getSignal: clamp(viewerCount, 0, 15)
                if direct && dir != 1 {
                    return 0;
                }
                self.chest_entity(x, y, z).map_or(0, |c| c.viewers.clamp(0, 15))
            }
            // DaylightDetectorBlock: getSignal = the metadata, no direct signal
            // (and the inverted one of `bp_ext::blocks`, the same block with another id)
            151 | 205 => {
                if direct { 0 } else { self.get_block_metadata(x, y, z) }
            }
            // `bp_observer` (`ObserverBlock.getSignal` / `getDirectSignal`): 15 out of its back while powered (the asking block sits behind it, so the
            // direction towards the observer is its facing)
            203 => {
                let m = self.get_block_metadata(x, y, z);
                if m & 8 != 0 && crate::bp_ext::blocks::observer_facing(m) == dir { 15 } else { 0 }
            }
            // `bp_jukebox_automation` (modern `JukeboxBlock.getSignal`): 15 while a song runs, weak (no direct signal)
            84 => {
                if direct { 0 } else { self.jukebox_signal_out(x, y, z) }
            }
            // RedstoneBlock: getSignal 15, no direct signal
            152 => {
                if direct { 0 } else { 15 }
            }
            _ => {
                if !block::is_extension_block(id) && block::by_id(id).is_some_and(|b| b.is_signal_source) {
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

    /// `dropItems(world, x, y, z, metadata, 0)` then `World.removeBlock(x, y, z)`.
    pub(super) fn drop_and_remove(&mut self, x: i32, y: i32, z: i32) {
        let id = self.get_block(x, y, z);
        let meta = self.get_block_metadata(x, y, z);
        self.drop_items(x, y, z, id, meta);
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
            if self.is_conductor(nx, y, nz) && !self.is_conductor(x, y + 1, z) {
                if (nx != sx || nz != sz) && y >= sy {
                    wire = self.wire_highest(nx, y + 1, nz, wire);
                }
            } else if !self.is_conductor(nx, y, nz) && (nx != sx || nz != sz) && y <= sy {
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
    pub(super) fn wire_update_neighbors_of(&mut self, x: i32, y: i32, z: i32) {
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
            if self.is_conductor(x + dx, y, z + dz) {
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
        // `bp_observer` (modern `ObserverBlock.shouldRedstoneWireConnectTo`: `direction == FACING`): a dust connects to the observer's back only, the
        // output side (the dust is then on the side the observer does not watch: the direction from the dust to the observer is the facing)
        if id == crate::bp_ext::blocks::OBSERVER {
            const SIDE_TO_FACING: [i32; 4] = [3, 4, 2, 5];
            let f = crate::bp_ext::blocks::observer_facing(self.get_block_metadata(x, y, z));
            return (0..4).contains(&side) && SIDE_TO_FACING[side as usize] == f;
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
        let (w, e, n, s) = self.wire_sides(x, y, z);
        if !n && !e && !w && !s && (2..=5).contains(&dir) {
            // (`bp_dust_dots`: a lone dust is a dot, which powers nothing to its sides, until it is made a cross)
            if self.dust_is_dot(x, y, z) { 0 } else { m }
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

    /// The four sides a dust at the cell connects to, `(west, east, north, south)`: the neighbour's wire-like block at its own height, the one a
    /// step down beside an open cell, or the one a step up beside a solid block under open sky (`RedstoneWireBlock.getSignal`'s prologue).
    pub(super) fn wire_sides(&mut self, x: i32, y: i32, z: i32) -> (bool, bool, bool, bool) {
        let mut w = self.wire_connects_to(x - 1, y, z, 1)
            || !self.is_conductor(x - 1, y, z) && self.wire_connects_to(x - 1, y - 1, z, -1);
        let mut e = self.wire_connects_to(x + 1, y, z, 3)
            || !self.is_conductor(x + 1, y, z) && self.wire_connects_to(x + 1, y - 1, z, -1);
        let mut n = self.wire_connects_to(x, y, z - 1, 2)
            || !self.is_conductor(x, y, z - 1) && self.wire_connects_to(x, y - 1, z - 1, -1);
        let mut s = self.wire_connects_to(x, y, z + 1, 0)
            || !self.is_conductor(x, y, z + 1) && self.wire_connects_to(x, y - 1, z + 1, -1);
        if !self.is_conductor(x, y + 1, z) {
            if self.is_conductor(x - 1, y, z) && self.wire_connects_to(x - 1, y + 1, z, -1) {
                w = true;
            }
            if self.is_conductor(x + 1, y, z) && self.wire_connects_to(x + 1, y + 1, z, -1) {
                e = true;
            }
            if self.is_conductor(x, y, z - 1) && self.wire_connects_to(x, y + 1, z - 1, -1) {
                n = true;
            }
            if self.is_conductor(x, y, z + 1) && self.wire_connects_to(x, y + 1, z + 1, -1) {
                s = true;
            }
        }
        (w, e, n, s)
    }

    /// `World.isSolidBlock(x, y, z)`: `Block.isSolid` (solid-blocking material and a cube).
    pub fn is_solid_block(&mut self, x: i32, y: i32, z: i32) -> bool {
        block::is_solid(self.get_block(x, y, z))
    }

    /// Whether the block carries redstone power (modern `isRedstoneConductor`): a solid block, except the observer (`Blocks.OBSERVER` has
    /// `.isRedstoneConductor(Blocks::never)`: it is strongly powered by nothing and relays nothing, and a dust runs past it like past glass).
    pub(super) fn is_conductor(&mut self, x: i32, y: i32, z: i32) -> bool {
        let id = self.get_block(x, y, z);
        id != crate::bp_ext::blocks::OBSERVER && block::is_solid(id)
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
    pub(super) fn tripwire_update_hooks(&mut self, x: i32, y: i32, z: i32, meta: i32) {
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

    /// `TripwireHookBlock.tick`: `updateState` with its own metadata, updating neighbours.
    pub(super) fn hook_tick(&mut self, x: i32, y: i32, z: i32) {
        let m = self.get_block_metadata(x, y, z);
        self.hook_update_state(x, y, z, TRIPWIRE_HOOK, m, true, -1, 0);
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
    pub(super) fn hook_update_state(&mut self, x: i32, y: i32, z: i32, block: i32, meta: i32, update: bool, dist: i32, wire_meta: i32) {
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
            self.hook_click_sound(ox, y, oz, attached, powered, was_attached, was_powered);
        }
        self.hook_click_sound(x, y, z, attached, powered, was_attached, was_powered);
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
    }

    /// `playClickSound(world, x, y, z, attached, turnedOn, removed, turnedOff)`: a click at the hook (`x + 0.5, y + 0.1,
    /// z + 0.5`, volume 0.4; pitch 0.6 powered, 0.5 released, 0.7 attached), or the "detached" `random.bowhit` (the pitch
    /// from `World.random`).
    #[allow(clippy::too_many_arguments)]
    fn hook_click_sound(&mut self, x: i32, y: i32, z: i32, attached: bool, on: bool, removed: bool, off: bool) {
        let (name, pitch) = if on && !off {
            ("random.click", 0.6f32)
        } else if !on && off {
            ("random.click", 0.5f32)
        } else if attached && !removed {
            ("random.click", 0.7f32)
        } else if !attached && removed {
            ("random.bowhit", 1.2f32 / (self.random.next_float() * 0.2f32 + 0.9f32))
        } else {
            return;
        };
        self.entity_notify(EntityEvent::Sound { name, x: x as f64 + 0.5, y: y as f64 + 0.1, z: z as f64 + 0.5, volume: 0.4f32, pitch, except: None });
    }

    // ---- pistons

    /// `PistonBaseBlock.canMoveBlock(block, world, x, y, z, allowBreaking)`.
    pub(super) fn piston_can_move(&mut self, id: i32, x: i32, y: i32, z: i32, allow_breaking: bool) -> bool {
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
    pub(super) fn piston_can_extend(&mut self, x: i32, y: i32, z: i32, dir: i32) -> bool {
        const DX: [i32; 6] = [0, 0, 0, 0, -1, 1];
        const DY: [i32; 6] = [-1, 1, 0, 0, 0, 0];
        const DZ: [i32; 6] = [0, 0, -1, 1, 0, 0];
        let d = dir as usize;
        let (mut nx, mut ny, mut nz) = (x + DX[d], y + DY[d], z + DZ[d]);
        for i in 0..13 {
            if ny <= self.bounds.min_y || ny >= self.bounds.max_y - 1 {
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
    pub(super) fn piston_should_extend(&mut self, x: i32, y: i32, z: i32, f: i32) -> bool {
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



    // ---- furnaces

    /// `SmeltingManager.getResult(input)` (public).
    pub fn smelting_result_of(input: i32) -> Option<ItemStack> {
        Self::smelting_result(input)
    }

    /// `SmeltingManager.getXp(result)`: the experience of one smelted item.
    pub fn smelting_xp(result: i32) -> f32 {
        match result {
            1 | 20 | 263 | 405 => 0.1,
            172 | 320 | 350 | 364 | 366 | 393 => 0.35,
            264 | 266 | 388 => 1.0,
            265 | 331 => 0.7,
            336 => 0.3,
            351 | 406 => 0.2,
            // the dried sponge (`bp_sponge`; no other recipe makes one)
            19 if crate::bp_ext::sponge::active() => crate::bp_ext::sponge::SMELT_XP,
            _ => crate::bp_ext::blocks::smelting_xp(result).unwrap_or(0.0),
        }
    }

    /// `SmeltingManager.getResult(input)`: the recipes of 1.6.4 (by item or block id; the damage of the input is ignored).
    fn smelting_result(input: i32) -> Option<ItemStack> {
        let (id, size, meta) = match input {
            15 => (265, 1, 0),
            14 => (266, 1, 0),
            56 => (264, 1, 0),
            12 => (20, 1, 0),
            319 => (320, 1, 0),
            363 => (364, 1, 0),
            365 => (366, 1, 0),
            349 => (350, 1, 0),
            4 => (1, 1, 0),
            337 => (336, 1, 0),
            82 => (172, 1, 0),
            81 => (351, 1, 2),
            17 => (263, 1, 1),
            129 => (388, 1, 0),
            392 => (393, 1, 0),
            87 => (405, 1, 0),
            16 => (263, 1, 0),
            73 => (331, 1, 0),
            21 => (351, 1, 4),
            153 => (406, 1, 0),
            _ => return None,
        };
        Some(ItemStack::new(id, size, meta))
    }

    /// `FurnaceBlockEntity.getFuelTime(stack)`.
    pub fn furnace_fuel_time(item: &Option<ItemStack>) -> i32 {
        let Some(item) = item else { return 0 };
        let id = item.id;
        if id < 256 {
            if let Some(b) = block::by_id(id) {
                if id == 126 {
                    return 150; // WOODEN_SLAB
                }
                if b.material == crate::block_table::Material::Wood {
                    return 300;
                }
                if id == 173 {
                    return 16000; // COAL_BLOCK
                }
            }
        }
        match id {
            // wooden shovel, pickaxe, axe, sword, hoe
            268 | 269 | 270 | 271 | 290 => 200,
            280 => 100,
            263 => 1600,
            327 => 20000,
            6 => 100,
            369 => 2400,
            _ => 0,
        }
    }

    /// The recipe of a stack: 1.6.4's by item id, and (`bp_sponge`, [`crate::bp_ext::sponge::active`]) the wet sponge, which smelts to a dry one.
    pub fn smelting_result_for(input: &ItemStack) -> Option<ItemStack> {
        if input.id == crate::bp_ext::sponge::SPONGE {
            return (input.metadata & crate::bp_ext::sponge::WET != 0 && crate::bp_ext::sponge::active()).then(|| ItemStack::new(19, 1, 0));
        }
        Self::smelting_result(input.id).or_else(|| crate::bp_ext::blocks::smelting_result(input.id))
    }

    /// `FurnaceBlockEntity.canCook`.
    pub(super) fn furnace_can_cook(f: &crate::block_entity::FurnaceBlockEntity) -> bool {
        let Some(input) = &f.inventory[0] else { return false };
        let Some(result) = Self::smelting_result_for(input) else { return false };
        match &f.inventory[2] {
            None => true,
            Some(out) => {
                if !(out.id == result.id && out.metadata == result.metadata) {
                    false
                } else if out.size < 64 && out.size < out.max_size() {
                    true
                } else {
                    out.size < result.max_size()
                }
            }
        }
    }

    /// `FurnaceBlockEntity.finishCooking`.
    pub(super) fn furnace_finish_cooking(f: &mut crate::block_entity::FurnaceBlockEntity) {
        if Self::furnace_can_cook(f) {
            let input_stack = f.inventory[0].as_ref().expect("input");
            let result = Self::smelting_result_for(input_stack).expect("recipe");
            // `bp_sponge` (`AbstractFurnaceBlockEntity.burn`): a wet sponge dried with an empty bucket in the fuel slot fills the bucket
            if input_stack.id == crate::bp_ext::sponge::SPONGE && f.inventory[1].as_ref().is_some_and(|s| s.id == crate::bp_ext::sponge::BUCKET) {
                f.inventory[1] = Some(ItemStack::new(crate::bp_ext::sponge::WATER_BUCKET, 1, 0));
            }
            match &mut f.inventory[2] {
                None => f.inventory[2] = Some(result.copy()),
                Some(out) if out.id == result.id => out.size += 1,
                Some(_) => {}
            }
            let input = f.inventory[0].as_mut().expect("input");
            input.size -= 1;
            if input.size <= 0 {
                f.inventory[0] = None;
            }
        }
    }

    /// `FurnaceBlockEntity.tick` (not multiplayer): burn down the fuel, take new fuel when the input can be cooked, cook
    /// for 200 ticks, and change the block between the unlit and lit furnace (`FurnaceBlock.updateLitState`).
    pub(super) fn furnace_tick(&mut self, x: i32, y: i32, z: i32) {
        let mut f = match self.get_block_entity(x, y, z) {
            Some(BlockEntity::Furnace(f)) => f.clone(),
            _ => return,
        };
        let was_burning = f.fuel_time > 0;
        let mut dirty = false;
        if f.fuel_time > 0 {
            f.fuel_time -= 1;
        }
        if f.fuel_time == 0 && Self::furnace_can_cook(&f) {
            f.fuel_time = Self::furnace_fuel_time(&f.inventory[1]);
            f.total_fuel_time = f.fuel_time;
            if f.fuel_time > 0 {
                dirty = true;
                if let Some(fuel) = &mut f.inventory[1] {
                    fuel.size -= 1;
                    if fuel.size == 0 {
                        // Item.getRecipeRemainder: only the lava bucket has one (a bucket)
                        f.inventory[1] = if fuel.id == 327 { Some(ItemStack::new(325, 1, 0)) } else { None };
                    }
                }
            }
        }
        if f.fuel_time > 0 && Self::furnace_can_cook(&f) {
            f.cook_time += 1;
            if f.cook_time == 200 {
                f.cook_time = 0;
                Self::furnace_finish_cooking(&mut f);
                dirty = true;
            }
        } else {
            f.cook_time = 0;
        }
        let burning = f.fuel_time > 0;
        if let Some(BlockEntity::Furnace(stored)) = self.get_block_entity(x, y, z) {
            *stored = f;
        }
        if was_burning != burning {
            dirty = true;
            self.furnace_update_lit_state(burning, x, y, z);
        }
        if dirty {
            // BlockEntity.markDirty: the chunk is flagged for saving, updateNeighborComparators with the block
            self.notify_block_entity_changed(x, z);
            let id = self.get_block(x, y, z);
            self.update_neighbor_comparators(x, y, z, id);
        }
    }

    /// `FurnaceBlock.updateLitState`: setBlock to the other furnace with the removal drops switched off, the metadata
    /// put back (flags 2), the same block entity set again.
    fn furnace_update_lit_state(&mut self, lit: bool, x: i32, y: i32, z: i32) {
        let meta = self.get_block_metadata(x, y, z);
        let be = self.get_block_entity(x, y, z).cloned();
        let place = self.be_list.iter().position(|&p| p == (x, y, z));
        self.ignore_furnace_removal = true;
        self.set_block_with_metadata(x, y, z, if lit { 62 } else { 61 }, 0, 3);
        self.ignore_furnace_removal = false;
        self.set_block_metadata(x, y, z, meta, 2);
        if let Some(be) = be {
            self.set_block_entity(x, y, z, be);
        }
        // the old object never left World.blockEntities (its removal was cancelled): the furnace keeps its place
        if let Some(i) = place {
            self.be_list.retain(|&p| p != (x, y, z));
            let i = i.min(self.be_list.len());
            self.be_list.insert(i, (x, y, z));
        }
    }

    // ---- comparators (ComparatorBlock extends DiodeBlock)

    /// `ComparatorBlock.getSignal` (= `getDirectSignal`): the block entity's output signal towards the front.
    pub(super) fn comparator_signal(&mut self, id: i32, x: i32, y: i32, z: i32, dir: i32) -> i32 {
        let m = self.get_block_metadata(x, y, z);
        // isPowered: the powered block or metadata bit 8
        if !(id == POWERED_COMPARATOR || m & 8 != 0) {
            return 0;
        }
        let out = matches!((m & 3, dir), (0, 3) | (1, 4) | (2, 2) | (3, 5));
        if !out {
            return 0;
        }
        self.comparator_output(x, y, z)
    }

    /// `getComparatorBlockEntity(..).getOutputSignal()`.
    fn comparator_output(&mut self, x: i32, y: i32, z: i32) -> i32 {
        match self.get_block_entity(x, y, z) {
            Some(BlockEntity::Comparator(o)) => *o,
            other => panic!("comparator without its block entity ({other:?})"),
        }
    }

    /// `InventoryMenu.getAnalogSignal(inventory)`: a float sum of `size / min(64, maxStack)` over the stacks, divided
    /// by the slot count, times 14, floored, plus one if any slot is used. `None`: no inventory.
    fn inventory_analog_signal(slots: Option<&[Option<ItemStack>]>) -> i32 {
        let Some(slots) = slots else { return 0 };
        let mut used = 0;
        let mut sum = 0.0f32;
        for s in slots.iter().flatten() {
            sum += s.size as f32 / 64.min(s.max_size()) as f32;
            used += 1;
        }
        sum /= slots.len() as f32;
        crate::math_helper::floor_f(sum * 14.0f32) + if used > 0 { 1 } else { 0 }
    }

    /// `ChestBlock.getInventory`: the chest's slots, or the double chest's (a neighbouring chest's slots before or
    /// after, in vanilla's order), or none when a solid block lies above it or above a neighbouring chest.
    fn chest_inventory(&mut self, id: i32, x: i32, y: i32, z: i32) -> Option<Vec<Option<ItemStack>>> {
        let halves = self.chest_halves(id, x, y, z)?;
        let mut out = Vec::new();
        for (hx, hy, hz) in halves {
            match self.get_block_entity(hx, hy, hz) {
                Some(BlockEntity::Chest(c)) => out.extend(c.inventory.iter().cloned()),
                other => panic!("ClassCastException: not a chest ({other:?})"),
            }
        }
        Some(out)
    }

    /// `ChestBlock.getInventory` as the chests it is made of, in `DoubleInventory`'s slot order (a neighbouring chest
    /// before or after), or none when a solid block lies above it or above a neighbouring chest.
    pub(super) fn chest_halves(&mut self, id: i32, x: i32, y: i32, z: i32) -> Option<Vec<(i32, i32, i32)>> {
        match self.get_block_entity(x, y, z) {
            Some(BlockEntity::Chest(_)) => {}
            None => return None,
            other => panic!("ClassCastException: not a chest ({other:?})"),
        }
        if self.is_solid_block(x, y + 1, z) || self.locked_by_ocelot(x, y, z) {
            return None;
        }
        for (nx, nz) in [(x - 1, z), (x + 1, z), (x, z - 1), (x, z + 1)] {
            if self.get_block(nx, y, nz) == id && (self.is_solid_block(nx, y + 1, nz) || self.locked_by_ocelot(nx, y, nz)) {
                return None;
            }
        }
        let mut list = vec![(x, y, z)];
        // (the neighbours' block entities are read - and created if missing - as in the DoubleInventory constructor)
        if self.get_block(x - 1, y, z) == id {
            self.get_block_entity(x - 1, y, z);
            list.insert(0, (x - 1, y, z));
        }
        if self.get_block(x + 1, y, z) == id {
            self.get_block_entity(x + 1, y, z);
            list.push((x + 1, y, z));
        }
        if self.get_block(x, y, z - 1) == id {
            self.get_block_entity(x, y, z - 1);
            list.insert(0, (x, y, z - 1));
        }
        if self.get_block(x, y, z + 1) == id {
            self.get_block_entity(x, y, z + 1);
            list.push((x, y, z + 1));
        }
        Some(list)
    }

    /// `Block.isAnalogSignalSource` + `getAnalogSignal` for the blocks that have one.
    pub(super) fn analog_signal(&mut self, id: i32, x: i32, y: i32, z: i32) -> Option<i32> {
        Some(match id {
            // DispenserBlock / DropperBlock, FurnaceBlock, HopperBlock, BrewingStandBlock: their block entity's inventory
            23 | 158 | 61 | 62 | 154 | 117 => {
                let items: Option<Vec<Option<ItemStack>>> = match self.get_block_entity(x, y, z) {
                    Some(BlockEntity::Dispenser(d)) | Some(BlockEntity::Dropper(d)) => Some(d.inventory.clone()),
                    Some(BlockEntity::Furnace(f)) => Some(f.inventory.clone()),
                    Some(BlockEntity::Hopper(h)) => Some(h.inventory.clone()),
                    Some(BlockEntity::BrewingStand(b)) => Some(b.inventory.clone()),
                    None => None,
                    other => panic!("ClassCastException: not an inventory ({other:?})"),
                };
                Self::inventory_analog_signal(items.as_deref())
            }
            54 | 146 => {
                let items = self.chest_inventory(id, x, y, z);
                Self::inventory_analog_signal(items.as_deref())
            }
            // BarrelBlock (a 27-slot chest block entity): its own slots only, never joined with a neighbour (`chests.rs`).
            // A block entity of another kind (a damaged or foreign world) reads as an empty barrel: signal 0, no panic.
            207 => {
                let items: Option<Vec<Option<ItemStack>>> = match self.get_block_entity(x, y, z) {
                    Some(BlockEntity::Chest(c)) => Some(c.inventory.clone()),
                    _ => None,
                };
                Self::inventory_analog_signal(items.as_deref())
            }
            // CauldronBlock: the water level
            118 => self.get_block_metadata(x, y, z),
            // EndPortalFrameBlock: 15 with an eye
            120 => {
                if self.get_block_metadata(x, y, z) & 4 != 0 { 15 } else { 0 }
            }
            // CommandBlock: the success count
            137 => match self.get_block_entity(x, y, z) {
                Some(BlockEntity::Command { success_count, .. }) => *success_count,
                _ => 0,
            },
            // DetectorRailBlock: the inventory of the first chest or hopper minecart on it while it is pressed
            28 => {
                if self.get_block_metadata(x, y, z) & 8 > 0 {
                    let g = 0.125f32 as f64;
                    let b = crate::entity::Aabb::new(x as f64 + g, y as f64, z as f64 + g, (x + 1) as f64 - g, y as f64 + 1.0 - g, (z + 1) as f64 - g);
                    let first = self.entities_in_box(None, &b).into_iter().find_map(|id| match self.entity_map.get(&id) {
                        Some(crate::entity::Entity::Minecart(m)) if matches!(m.variant, 1 | 5) && !m.base.removed => Some(m.items.clone()),
                        _ => None,
                    });
                    Self::inventory_analog_signal(first.as_deref())
                } else {
                    0
                }
            }
            // JukeboxBlock: the record's id + 1 - Item.RECORD_13.id (2256)
            84 => match self.get_block_entity(x, y, z) {
                Some(BlockEntity::RecordPlayer(None)) => 0,
                // (a custom disc answers its stored signal, `custom_art::jukebox_signal`)
                Some(BlockEntity::RecordPlayer(Some(r))) => crate::custom_art::jukebox_signal(r),
                other => panic!("NullPointerException: no record player ({other:?})"),
            },
            _ => return None,
        })
    }

    /// `ComparatorBlock.getInputSignal`: the repeater's input, replaced by an analog signal from the block in front
    /// or, if that is a solid block still below 15, from the one behind it.
    fn comparator_input(&mut self, x: i32, y: i32, z: i32, m: i32) -> i32 {
        let mut s = self.repeater_input(x, y, z, m);
        let f = (m & 3) as usize;
        let (nx, nz) = (x + FX[f], z + FZ[f]);
        let id = self.get_block(nx, y, nz);
        if id > 0 {
            if let Some(a) = self.analog_signal(id, nx, y, nz) {
                s = a;
            } else if s < 15 && block::is_solid(id) {
                let (n2x, n2z) = (nx + FX[f], nz + FZ[f]);
                let id2 = self.get_block(n2x, y, n2z);
                if id2 > 0 {
                    if let Some(a) = self.analog_signal(id2, n2x, y, n2z) {
                        s = a;
                    }
                }
            }
        }
        s
    }

    /// `DiodeBlock.getInputSignalFromSides` for a comparator: wire levels or direct signals of signal sources.
    fn comparator_side_input(&mut self, x: i32, y: i32, z: i32, m: i32) -> i32 {
        let side = |w: &mut World, sx: i32, sz: i32, dir: i32| -> i32 {
            let id = w.get_block(sx, y, sz);
            if block::by_id(id).is_some_and(|b| b.is_signal_source) {
                if id == REDSTONE_WIRE { w.get_block_metadata(sx, y, sz) } else { w.get_direct_signal(sx, y, sz, dir) }
            } else {
                0
            }
        };
        match m & 3 {
            0 | 2 => side(self, x - 1, z, 4).max(side(self, x + 1, z, 5)),
            _ => side(self, x, z + 1, 3).max(side(self, x, z - 1, 2)),
        }
    }

    /// `ComparatorBlock.shouldBePowered`.
    fn comparator_should_be_powered(&mut self, x: i32, y: i32, z: i32, m: i32) -> bool {
        let i = self.comparator_input(x, y, z, m);
        if i >= 15 {
            return true;
        }
        if i == 0 {
            return false;
        }
        let s = self.comparator_side_input(x, y, z, m);
        s == 0 || i >= s
    }

    /// `ComparatorBlock.calculateOutputSignal`: the input, or in compare-mode-subtract (bit 4) minus the sides, at least 0.
    fn comparator_calculate_output(&mut self, x: i32, y: i32, z: i32, m: i32) -> i32 {
        let i = self.comparator_input(x, y, z, m);
        if m & 4 != 4 { i } else { (i - self.comparator_side_input(x, y, z, m)).max(0) }
    }

    /// `DiodeBlock.shouldPrioritize`: a diode behind that does not face the same way.
    fn diode_should_prioritize(&mut self, x: i32, y: i32, z: i32, m: i32) -> bool {
        let f = (m & 3) as usize;
        let (bx, bz) = (x - FX[f], z - FZ[f]);
        is_diode(self.get_block(bx, y, bz)) && (self.get_block_metadata(bx, y, bz) & 3) as usize != f
    }

    /// `DiodeBlock.neighborChanged` for comparators: break without a solid top, else `checkOutputState`.
    pub(super) fn comparator_neighbor_changed(&mut self, id: i32, x: i32, y: i32, z: i32) {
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
        if self.will_tick_this_tick(x, y, z, id) {
            return;
        }
        let m = self.get_block_metadata(x, y, z);
        let out = self.comparator_calculate_output(x, y, z, m);
        let old = self.comparator_output(x, y, z);
        let powered = id == POWERED_COMPARATOR || m & 8 != 0;
        if out != old || powered != self.comparator_should_be_powered(x, y, z, m) {
            let priority = if self.diode_should_prioritize(x, y, z, m) { -1 } else { 0 };
            self.schedule_tick(x, y, z, id, 2, priority);
        }
    }

    /// `ComparatorBlock.updateOutputState`.
    fn comparator_update_output_state(&mut self, instance_powered: bool, x: i32, y: i32, z: i32) {
        let m = self.get_block_metadata(x, y, z);
        let out = self.comparator_calculate_output(x, y, z, m);
        let old = self.comparator_output(x, y, z);
        if let Some(BlockEntity::Comparator(o)) = self.get_block_entity(x, y, z) {
            *o = out;
        }
        if old != out || m & 4 != 4 {
            let should = self.comparator_should_be_powered(x, y, z, m);
            // `this.powered` is the block the call was made on (the powered one in `tick`, whose world block was just replaced)
            let powered = instance_powered || m & 8 != 0;
            if powered && !should {
                self.set_block_metadata(x, y, z, m & -9, 2);
            } else if !powered && should {
                self.set_block_metadata(x, y, z, m | 8, 2);
            }
            let id = self.get_block(x, y, z);
            self.repeater_on_added(x, y, z, id); // DiodeBlock.updateNeighbors
        }
    }

    /// `RepeaterBlock.use`: the delay setting (metadata bits 2..3) goes up one, wrapping (flags 3).
    pub(super) fn repeater_use(&mut self, x: i32, y: i32, z: i32) {
        let m = self.get_block_metadata(x, y, z);
        let mut d = (m & 12) >> 2;
        d = (d + 1) << 2 & 12;
        self.set_block_metadata(x, y, z, d | m & 3, 3);
    }

    /// `ComparatorBlock.use`: the mode bit (4) flips, with the click sound (pitch 0.55 when the bit gets set, else
    /// 0.5), the powered bit kept, then `updateOutputState`. `instance_powered` is the block's `powered` field.
    pub(super) fn comparator_use(&mut self, instance_powered: bool, x: i32, y: i32, z: i32) {
        let m = self.get_block_metadata(x, y, z);
        let powered = instance_powered | (m & 8 != 0);
        let set_bit = m & 4 != 4;
        let mut n = if set_bit { 4 } else { 0 };
        n |= if powered { 8 } else { 0 };
        let pitch = if set_bit { 0.55f32 } else { 0.5f32 };
        self.entity_notify(EntityEvent::Sound { name: "random.click", x: x as f64 + 0.5, y: y as f64 + 0.5, z: z as f64 + 0.5, volume: 0.3f32, pitch, except: None });
        self.set_block_metadata(x, y, z, n | m & 3, 2);
        self.comparator_update_output_state(instance_powered, x, y, z);
    }

    /// `ComparatorBlock.tick`: a powered block turns into the unpowered one (metadata | 8, flags 4), then the output
    /// state is updated.
    pub(super) fn comparator_tick(&mut self, id: i32, x: i32, y: i32, z: i32) {
        if id == POWERED_COMPARATOR {
            let m = self.get_block_metadata(x, y, z);
            self.set_block_with_metadata(x, y, z, COMPARATOR, m | 8, 4);
        }
        self.comparator_update_output_state(id == POWERED_COMPARATOR, x, y, z);
    }

    /// `ComparatorBlock.onAdded`: the neighbour update, then a fresh block entity.
    pub(super) fn comparator_on_added(&mut self, id: i32, x: i32, y: i32, z: i32) {
        self.repeater_on_added(x, y, z, id);
        self.set_block_entity(x, y, z, BlockEntity::Comparator(0));
    }

    /// `ComparatorBlock.onRemoved`: the block entity goes, then the neighbours are updated.
    pub(super) fn comparator_on_removed(&mut self, id: i32, x: i32, y: i32, z: i32) {
        self.remove_block_entity(x, y, z);
        self.repeater_on_removed(x, y, z, id);
    }

    // ---- repeaters (DiodeBlock)

    /// `DiodeBlock.shouldBePowered` for a repeater (93, 94) or comparator (149, 150) with the metadata `m`.
    pub(super) fn diode_should_be_powered(&mut self, id: i32, x: i32, y: i32, z: i32, m: i32) -> bool {
        if id == 93 || id == 94 { self.repeater_input(x, y, z, m) > 0 } else { self.comparator_should_be_powered(x, y, z, m) }
    }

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
        if powered != should && !self.will_tick_this_tick(x, y, z, id) {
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

    /// `DiodeBlock.tick` (repeaters): unless locked, a powered one without input turns off (flags 2); an unpowered one
    /// turns on and, without input, schedules its own tick for the delay (priority -1) so it turns off again.
    pub(super) fn repeater_tick(&mut self, id: i32, x: i32, y: i32, z: i32) {
        let m = self.get_block_metadata(x, y, z);
        if self.repeater_locked(x, y, z, m) {
            return;
        }
        let should = self.repeater_input(x, y, z, m) > 0;
        if id == POWERED_REPEATER && !should {
            self.set_block_with_metadata(x, y, z, REPEATER, m, 2);
        } else if id == REPEATER {
            self.set_block_with_metadata(x, y, z, POWERED_REPEATER, m, 2);
            if !should {
                let delay = [1, 2, 3, 4][((m & 12) >> 2) as usize] * 2;
                self.schedule_tick(x, y, z, POWERED_REPEATER, delay, -1);
            }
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
            || self.floor_mount_ok(x, y, z)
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
        if !self.floor_mount_ok(x, y, z) && f == 5 {
            lost = true;
        }
        if !self.floor_mount_ok(x, y, z) && f == 6 {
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
    /// `TntBlock.onAdded` / `neighborChanged`: with a signal it ignites (`onBroken` with metadata 1: a primed TNT, fuse
    /// 80) and is removed (flags 3).
    pub(super) fn tnt_check(&mut self, x: i32, y: i32, z: i32) {
        if self.has_neighbor_signal(x, y, z) {
            self.tnt_ignite(x, y, z);
            self.set_block_with_metadata(x, y, z, 0, 0, 3);
        }
    }
}
