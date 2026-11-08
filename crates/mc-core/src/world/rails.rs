//! Redstone signal queries (`World.getSignal`, `getDirectSignal`, `hasNeighborSignal`), torches (`TorchBlock`) and
//! rails (`AbstractRailBlock` + `RailNode`, `RailBlock`), bug-for-bug.
//!
//! Signals: a block contributes power only through `getSignal` / `getDirectSignal`, which only signal sources
//! override (`Block.isSignalSource`, from the block table); their values are in `redstone.rs`.

use super::*;

const RAIL: i32 = 66;
const FENCE: i32 = 85;
const NETHER_BRICK_FENCE: i32 = 113;
const GLASS: i32 = 20;
const COBBLESTONE_WALL: i32 = 139;

/// `isRail(block)`: rail, powered rail, detector rail, activator rail.
fn is_rail_id(id: i32) -> bool {
    id == RAIL || id == 27 || id == 28 || id == 157
}

/// A `RailNode`: the rail's position, whether it is always straight, and its connections.
struct RailNode {
    x: i32,
    y: i32,
    z: i32,
    always_straight: bool,
    connections: Vec<(i32, i32, i32)>,
}

impl World {
    /// `isSolidBlockingCube(x, y, z, default)`: the chunk is loaded or generated (an empty chunk gives the default).
    pub fn is_solid_blocking_cube(&mut self, x: i32, y: i32, z: i32, default: bool) -> bool {
        if !in_world(x, z) {
            return default;
        }
        self.chunk_at(x >> 4, z >> 4);
        let id = self.get_block(x, y, z);
        match block::by_id(id) {
            None => false,
            Some(b) => b.material.props().solid_blocking && b.is_cube,
        }
    }

    /// `getDirectSignal(x, y, z, dir)`.
    pub fn get_direct_signal(&mut self, x: i32, y: i32, z: i32, dir: i32) -> i32 {
        let id = self.get_block(x, y, z);
        if id == 0 { 0 } else { self.block_signal(id, x, y, z, dir, true) }
    }

    /// `getDirectNeighborSignal(x, y, z)`: the strongest direct signal into the block, stopping at 15.
    pub fn get_direct_neighbor_signal(&mut self, x: i32, y: i32, z: i32) -> i32 {
        let mut p = 0;
        let a = p.max(self.get_direct_signal(x, y - 1, z, 0));
        if a >= 15 {
            return a;
        }
        p = a.max(self.get_direct_signal(x, y + 1, z, 1));
        if p >= 15 {
            return p;
        }
        let b = p.max(self.get_direct_signal(x, y, z - 1, 2));
        if b >= 15 {
            return b;
        }
        p = b.max(self.get_direct_signal(x, y, z + 1, 3));
        if p >= 15 {
            return p;
        }
        let c = p.max(self.get_direct_signal(x - 1, y, z, 4));
        if c >= 15 {
            return c;
        }
        c.max(self.get_direct_signal(x + 1, y, z, 5))
    }

    /// `getSignal(x, y, z, dir)`: a solid block passes on the direct signals into it.
    pub fn get_signal(&mut self, x: i32, y: i32, z: i32, dir: i32) -> i32 {
        let id = self.get_block(x, y, z);
        // `bp_observer`: the observer is a solid cube that conducts no redstone (modern `isRedstoneConductor` is never), so it gives only its own
        // output - the direct signals of the observer before it do not pass through it to the piston or torch beside it
        if id == 203 {
            return self.block_signal(id, x, y, z, dir, false);
        }
        // `bp_jukebox_automation`: a jukebox that plays gives its own 15 on top of what passes through it (modern `getSignal` of a conductor)
        if id == 84 && !self.jukebox_play.is_empty() && self.jukebox_signal_out(x, y, z) > 0 {
            return 15;
        }
        if block::is_solid(id) {
            return self.get_direct_neighbor_signal(x, y, z);
        }
        if id == 0 { 0 } else { self.block_signal(id, x, y, z, dir, false) }
    }

    /// `hasNeighborSignal(x, y, z)`.
    pub fn has_neighbor_signal(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.get_signal(x, y - 1, z, 0) > 0
            || self.get_signal(x, y + 1, z, 1) > 0
            || self.get_signal(x, y, z - 1, 2) > 0
            || self.get_signal(x, y, z + 1, 3) > 0
            || self.get_signal(x - 1, y, z, 4) > 0
            || self.get_signal(x + 1, y, z, 5) > 0
    }

    // ---- torches

    /// `TorchBlock.canSitOnTop`.
    pub(super) fn torch_can_sit_on_top(&mut self, x: i32, y: i32, z: i32) -> bool {
        if self.has_solid_top(x, y, z) {
            return true;
        }
        let id = self.get_block(x, y, z);
        // (`bp_stained_glass`: stained glass and its pane hold a torch like glass does, as in modern; the blocks exist only with the switch on)
        id == FENCE || id == NETHER_BRICK_FENCE || id == GLASS || id == COBBLESTONE_WALL || id == crate::bp_ext::blocks::STAINED_GLASS || id == crate::bp_ext::blocks::STAINED_GLASS_PANE
    }

    /// `TorchBlock.canBePlaced`.
    pub(super) fn torch_can_be_placed(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.is_solid_blocking_cube(x - 1, y, z, true)
            || self.is_solid_blocking_cube(x + 1, y, z, true)
            || self.is_solid_blocking_cube(x, y, z - 1, true)
            || self.is_solid_blocking_cube(x, y, z + 1, true)
            || self.torch_can_sit_on_top(x, y - 1, z)
    }

    /// `TorchBlock.canSurviveOrBreak`: drops (entities) and `removeBlock` if it cannot stay.
    fn torch_can_survive_or_break(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        if !self.torch_can_be_placed(x, y, z) {
            if self.get_block(x, y, z) == id {
                self.break_block(x, y, z);
            }
            false
        } else {
            true
        }
    }

    /// `TorchBlock.onAdded`: metadata 0 picks the first wall (x-1, x+1, z-1, z+1) or the floor.
    pub(super) fn torch_on_added(&mut self, id: i32, x: i32, y: i32, z: i32) {
        if self.get_block_metadata(x, y, z) == 0 {
            if self.is_solid_blocking_cube(x - 1, y, z, true) {
                self.set_block_metadata(x, y, z, 1, 2);
            } else if self.is_solid_blocking_cube(x + 1, y, z, true) {
                self.set_block_metadata(x, y, z, 2, 2);
            } else if self.is_solid_blocking_cube(x, y, z - 1, true) {
                self.set_block_metadata(x, y, z, 3, 2);
            } else if self.is_solid_blocking_cube(x, y, z + 1, true) {
                self.set_block_metadata(x, y, z, 4, 2);
            } else if self.torch_can_sit_on_top(x, y - 1, z) {
                self.set_block_metadata(x, y, z, 5, 2);
            }
        }
        self.torch_can_survive_or_break(id, x, y, z);
    }

    /// `TorchBlock.neighborChanged` -> `tryBreak`.
    pub(super) fn torch_neighbor_changed(&mut self, x: i32, y: i32, z: i32) {
        self.torch_try_break(50, x, y, z);
    }

    /// `TorchBlock.tryBreak`: true if the torch could not survive or was broken (it dropped and was removed).
    pub(super) fn torch_try_break(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        if self.torch_can_survive_or_break(id, x, y, z) {
            let meta = self.get_block_metadata(x, y, z);
            let mut drop = false;
            if !self.is_solid_blocking_cube(x - 1, y, z, true) && meta == 1 {
                drop = true;
            }
            if !self.is_solid_blocking_cube(x + 1, y, z, true) && meta == 2 {
                drop = true;
            }
            if !self.is_solid_blocking_cube(x, y, z - 1, true) && meta == 3 {
                drop = true;
            }
            if !self.is_solid_blocking_cube(x, y, z + 1, true) && meta == 4 {
                drop = true;
            }
            if !self.torch_can_sit_on_top(x, y - 1, z) && meta == 5 {
                drop = true;
            }
            if drop {
                self.break_block(x, y, z);
                return true;
            }
            false
        } else {
            true
        }
    }

    // ---- rails

    fn is_rail_at(&mut self, x: i32, y: i32, z: i32) -> bool {
        let id = self.get_block(x, y, z);
        is_rail_id(id)
    }

    fn rail_always_straight(id: i32) -> bool {
        match id {
            RAIL => false,
            27 | 28 | 157 => true,
            other => panic!("RailNode on a non-rail block {other}"),
        }
    }

    /// `new RailNode(world, x, y, z)`.
    fn rail_node(&mut self, x: i32, y: i32, z: i32) -> RailNode {
        let id = self.get_block(x, y, z);
        let mut meta = self.get_block_metadata(x, y, z);
        let always_straight = Self::rail_always_straight(id);
        if always_straight {
            meta &= -9;
        }
        let mut n = RailNode { x, y, z, always_straight, connections: Vec::new() };
        n.update_connections(meta);
        n
    }

    /// `RailNode.getNeighborRail(pos)`: the rail at, above or below.
    fn rail_neighbor(&mut self, p: (i32, i32, i32)) -> Option<RailNode> {
        let (x, y, z) = p;
        if self.is_rail_at(x, y, z) {
            Some(self.rail_node(x, y, z))
        } else if self.is_rail_at(x, y + 1, z) {
            Some(self.rail_node(x, y + 1, z))
        } else if self.is_rail_at(x, y - 1, z) {
            Some(self.rail_node(x, y - 1, z))
        } else {
            None
        }
    }

    /// `RailNode.removeSoftConnections`.
    fn rail_remove_soft_connections(&mut self, n: &mut RailNode) {
        let mut i = 0;
        while i < n.connections.len() {
            match self.rail_neighbor(n.connections[i]) {
                Some(other) if other.connects_to(n) => {
                    n.connections[i] = (other.x, other.y, other.z);
                    i += 1;
                }
                _ => {
                    n.connections.remove(i);
                }
            }
        }
    }

    /// `RailNode.couldConnectTo(x, y, z)`.
    fn rail_could_connect_to(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.is_rail_at(x, y, z) || self.is_rail_at(x, y + 1, z) || self.is_rail_at(x, y - 1, z)
    }

    /// `RailNode.countConnections`.
    fn rail_count_connections(&mut self, n: &RailNode) -> i32 {
        let mut c = 0;
        if self.rail_could_connect_to(n.x, n.y, n.z - 1) {
            c += 1;
        }
        if self.rail_could_connect_to(n.x, n.y, n.z + 1) {
            c += 1;
        }
        if self.rail_could_connect_to(n.x - 1, n.y, n.z) {
            c += 1;
        }
        if self.rail_could_connect_to(n.x + 1, n.y, n.z) {
            c += 1;
        }
        c
    }

    /// `RailNode.addConnection(rail)`.
    fn rail_add_connection(&mut self, n: &mut RailNode, other: &RailNode) {
        n.connections.push((other.x, other.y, other.z));
        let north = n.has_connection(n.x, n.z - 1);
        let south = n.has_connection(n.x, n.z + 1);
        let west = n.has_connection(n.x - 1, n.z);
        let east = n.has_connection(n.x + 1, n.z);
        let mut shape = -1;
        if north || south {
            shape = 0;
        }
        if west || east {
            shape = 1;
        }
        if !n.always_straight {
            if south && east && !north && !west {
                shape = 6;
            }
            if south && west && !north && !east {
                shape = 7;
            }
            if north && west && !south && !east {
                shape = 8;
            }
            if north && east && !south && !west {
                shape = 9;
            }
        }
        if shape == 0 {
            if self.is_rail_at(n.x, n.y + 1, n.z - 1) {
                shape = 4;
            }
            if self.is_rail_at(n.x, n.y + 1, n.z + 1) {
                shape = 5;
            }
        }
        if shape == 1 {
            if self.is_rail_at(n.x + 1, n.y + 1, n.z) {
                shape = 2;
            }
            if self.is_rail_at(n.x - 1, n.y + 1, n.z) {
                shape = 3;
            }
        }
        if shape < 0 {
            shape = 0;
        }
        let mut meta = shape;
        if n.always_straight {
            meta = self.get_block_metadata(n.x, n.y, n.z) & 8 | shape;
        }
        self.set_block_metadata(n.x, n.y, n.z, meta, 3);
    }

    /// `RailNode.hasNeighborRail(x, y, z)`.
    fn rail_has_neighbor_rail(&mut self, n: &RailNode, x: i32, y: i32, z: i32) -> bool {
        match self.rail_neighbor((x, y, z)) {
            None => false,
            Some(mut other) => {
                self.rail_remove_soft_connections(&mut other);
                other.can_connect_to(n)
            }
        }
    }

    /// `RailNode.updateState(powered, force)`.
    fn rail_update_state(&mut self, n: &mut RailNode, powered: bool, force: bool) {
        let north = self.rail_has_neighbor_rail(n, n.x, n.y, n.z - 1);
        let south = self.rail_has_neighbor_rail(n, n.x, n.y, n.z + 1);
        let west = self.rail_has_neighbor_rail(n, n.x - 1, n.y, n.z);
        let east = self.rail_has_neighbor_rail(n, n.x + 1, n.y, n.z);
        let mut shape = -1;
        if (north || south) && !west && !east {
            shape = 0;
        }
        if (west || east) && !north && !south {
            shape = 1;
        }
        if !n.always_straight {
            if south && east && !north && !west {
                shape = 6;
            }
            if south && west && !north && !east {
                shape = 7;
            }
            if north && west && !south && !east {
                shape = 8;
            }
            if north && east && !south && !west {
                shape = 9;
            }
        }
        if shape == -1 {
            if north || south {
                shape = 0;
            }
            if west || east {
                shape = 1;
            }
            if !n.always_straight {
                if powered {
                    if south && east {
                        shape = 6;
                    }
                    if west && south {
                        shape = 7;
                    }
                    if east && north {
                        shape = 9;
                    }
                    if north && west {
                        shape = 8;
                    }
                } else {
                    if north && west {
                        shape = 8;
                    }
                    if east && north {
                        shape = 9;
                    }
                    if west && south {
                        shape = 7;
                    }
                    if south && east {
                        shape = 6;
                    }
                }
            }
        }
        if shape == 0 {
            if self.is_rail_at(n.x, n.y + 1, n.z - 1) {
                shape = 4;
            }
            if self.is_rail_at(n.x, n.y + 1, n.z + 1) {
                shape = 5;
            }
        }
        if shape == 1 {
            if self.is_rail_at(n.x + 1, n.y + 1, n.z) {
                shape = 2;
            }
            if self.is_rail_at(n.x - 1, n.y + 1, n.z) {
                shape = 3;
            }
        }
        if shape < 0 {
            shape = 0;
        }
        n.update_connections(shape);
        let mut meta = shape;
        if n.always_straight {
            meta = self.get_block_metadata(n.x, n.y, n.z) & 8 | shape;
        }
        if force || self.get_block_metadata(n.x, n.y, n.z) != meta {
            self.set_block_metadata(n.x, n.y, n.z, meta, 3);
            let mut i = 0;
            while i < n.connections.len() {
                if let Some(mut other) = self.rail_neighbor(n.connections[i]) {
                    self.rail_remove_soft_connections(&mut other);
                    if other.can_connect_to(n) {
                        self.rail_add_connection(&mut other, n);
                    }
                }
                i += 1;
            }
        }
    }

    /// `AbstractRailBlock.updateShape(world, x, y, z, force)`.
    fn rail_update_shape(&mut self, x: i32, y: i32, z: i32, force: bool) {
        let powered = self.has_neighbor_signal(x, y, z);
        let mut n = self.rail_node(x, y, z);
        self.rail_update_state(&mut n, powered, force);
    }

    /// `AbstractRailBlock.onAdded` (a powered, detector or activator rail is always straight and then runs
    /// `neighborChanged`); `DetectorRailBlock.onAdded` then `updateOutputState`.
    pub(super) fn rail_on_added(&mut self, x: i32, y: i32, z: i32, id: i32) {
        self.rail_update_shape(x, y, z, true);
        if id != RAIL {
            self.rail_neighbor_changed_as(id, x, y, z, id);
        }
        if id == 28 {
            let m = self.get_block_metadata(x, y, z);
            self.detector_update_output_state(x, y, z, m);
        }
    }

    /// `DetectorRailBlock.updateOutputState`: pressed while a minecart is in the box over the rail (re-checked every 20
    /// ticks while it is there).
    pub(super) fn detector_update_output_state(&mut self, x: i32, y: i32, z: i32, meta: i32) {
        let pressed = meta & 8 != 0;
        let g = 0.125f32 as f64;
        let b = crate::entity::Aabb::new(x as f64 + g, y as f64, z as f64 + g, (x + 1) as f64 - g, y as f64 + 1.0 - g, (z + 1) as f64 - g);
        let found = self.entities_in_box(None, &b).into_iter().any(|id| matches!(self.entity_map.get(&id), Some(crate::entity::Entity::Minecart(_))));
        if found && !pressed {
            self.set_block_metadata(x, y, z, meta | 8, 3);
            self.update_neighbors(x, y, z, 28);
            self.update_neighbors(x, y - 1, z, 28);
        }
        if !found && pressed {
            self.set_block_metadata(x, y, z, meta & 7, 3);
            self.update_neighbors(x, y, z, 28);
            self.update_neighbors(x, y - 1, z, 28);
        }
        if found {
            self.schedule_tick(x, y, z, 28, 20, 0);
        }
        self.update_neighbor_comparators(x, y, z, 28);
    }

    /// `PoweredRailBlock.isPoweredByRail`: a rail of this kind in the same direction, powered, that has a signal
    /// beside it or is itself powered by the rails connected beyond it.
    #[allow(clippy::too_many_arguments)] // a literal port
    fn powered_rail_by_rail(&mut self, id: i32, x: i32, y: i32, z: i32, forward: bool, depth: i32, shape: i32) -> bool {
        if self.get_block(x, y, z) == id {
            let m = self.get_block_metadata(x, y, z);
            let s = m & 7;
            if shape == 1 && (s == 0 || s == 4 || s == 5) {
                return false;
            }
            if shape == 0 && (s == 1 || s == 2 || s == 3) {
                return false;
            }
            if m & 8 != 0 {
                if self.has_neighbor_signal(x, y, z) {
                    return true;
                }
                return self.powered_rail_by_connected(id, x, y, z, m, forward, depth + 1);
            }
        }
        false
    }

    /// `PoweredRailBlock.isPoweredByConnectedRails` (at most 8 rails along the track).
    #[allow(clippy::too_many_arguments)] // a literal port
    fn powered_rail_by_connected(&mut self, id: i32, mut x: i32, mut y: i32, mut z: i32, meta: i32, forward: bool, depth: i32) -> bool {
        if depth >= 8 {
            return false;
        }
        let mut shape = meta & 7;
        let mut level = true;
        match shape {
            0 => {
                if forward {
                    z += 1;
                } else {
                    z -= 1;
                }
            }
            1 => {
                if forward {
                    x -= 1;
                } else {
                    x += 1;
                }
            }
            2 => {
                if forward {
                    x -= 1;
                } else {
                    x += 1;
                    y += 1;
                    level = false;
                }
                shape = 1;
            }
            3 => {
                if forward {
                    x -= 1;
                    y += 1;
                    level = false;
                } else {
                    x += 1;
                }
                shape = 1;
            }
            4 => {
                if forward {
                    z += 1;
                } else {
                    z -= 1;
                    y += 1;
                    level = false;
                }
                shape = 0;
            }
            5 => {
                if forward {
                    z += 1;
                    y += 1;
                    level = false;
                } else {
                    z -= 1;
                }
                shape = 0;
            }
            _ => {}
        }
        self.powered_rail_by_rail(id, x, y, z, forward, depth, shape) || level && self.powered_rail_by_rail(id, x, y - 1, z, forward, depth, shape)
    }

    /// `PoweredRailBlock.updateState`: powered by a signal beside it or by the rails connected either way.
    fn powered_rail_update_state(&mut self, id: i32, x: i32, y: i32, z: i32, meta: i32, shape: i32) {
        let powered = self.has_neighbor_signal(x, y, z)
            || self.powered_rail_by_connected(id, x, y, z, meta, true, 0)
            || self.powered_rail_by_connected(id, x, y, z, meta, false, 0);
        let mut changed = false;
        if powered && meta & 8 == 0 {
            self.set_block_metadata(x, y, z, shape | 8, 3);
            changed = true;
        } else if !powered && meta & 8 != 0 {
            self.set_block_metadata(x, y, z, shape, 3);
            changed = true;
        }
        if changed {
            self.update_neighbors(x, y - 1, z, id);
            if (2..=5).contains(&shape) {
                self.update_neighbors(x, y + 1, z, id);
            }
        }
    }

    /// `AbstractRailBlock.neighborChanged` + `updateState` of the rail kinds.
    pub(super) fn rail_neighbor_changed(&mut self, x: i32, y: i32, z: i32, neighbor: i32) {
        let id = self.get_block(x, y, z);
        self.rail_neighbor_changed_as(id, x, y, z, neighbor);
    }

    /// `neighborChanged` of the rail block `id` (`this`) for the cell (x, y, z): `onAdded` calls it on `this` although the cell
    /// may no longer hold the rail (a shape update whose block updates broke it): the drop is `this` block's, the metadata the cell's.
    fn rail_neighbor_changed_as(&mut self, id: i32, x: i32, y: i32, z: i32, neighbor: i32) {
        let meta = self.get_block_metadata(x, y, z);
        let straight = id != RAIL;
        let shape = if straight { meta & 7 } else { meta };
        let mut drop = false;
        if !self.has_solid_top(x, y - 1, z) {
            drop = true;
        }
        if shape == 2 && !self.has_solid_top(x + 1, y, z) {
            drop = true;
        }
        if shape == 3 && !self.has_solid_top(x - 1, y, z) {
            drop = true;
        }
        if shape == 4 && !self.has_solid_top(x, y, z - 1) {
            drop = true;
        }
        if shape == 5 && !self.has_solid_top(x, y, z + 1) {
            drop = true;
        }
        if drop {
            // dropItems(world, x, y, z, world.getBlockMetadata(x, y, z), 0); world.removeBlock(x, y, z)
            let m = self.get_block_metadata(x, y, z);
            self.drop_items(x, y, z, id, m);
            self.set_block_with_metadata(x, y, z, 0, 0, 3);
        } else if id == RAIL {
            if neighbor > 0 && block::by_id(neighbor).is_some_and(|b| b.is_signal_source) {
                // RailBlock.updateState: re-shape when a signal source changed next to a rail with 3 possible links
                let n = self.rail_node(x, y, z);
                if self.rail_count_connections(&n) == 3 {
                    self.rail_update_shape(x, y, z, false);
                }
            }
        } else if id != 28 {
            self.powered_rail_update_state(id, x, y, z, meta, shape);
        }
    }

    /// `AbstractRailBlock.onRemoved`: a sloped rail updates the blocks around the one above it.
    pub(super) fn rail_on_removed(&mut self, x: i32, y: i32, z: i32, old: i32, old_meta: i32) {
        let straight = old != RAIL;
        let shape = if straight { old_meta & 7 } else { old_meta };
        if shape == 2 || shape == 3 || shape == 4 || shape == 5 {
            self.update_neighbors(x, y + 1, z, old);
        }
        if straight {
            self.update_neighbors(x, y, z, old);
            self.update_neighbors(x, y - 1, z, old);
        }
    }
}

impl RailNode {
    /// `updateConnections(metadata)`.
    fn update_connections(&mut self, meta: i32) {
        let (x, y, z) = (self.x, self.y, self.z);
        self.connections.clear();
        let c: &[(i32, i32, i32)] = match meta {
            0 => &[(x, y, z - 1), (x, y, z + 1)],
            1 => &[(x - 1, y, z), (x + 1, y, z)],
            2 => &[(x - 1, y, z), (x + 1, y + 1, z)],
            3 => &[(x - 1, y + 1, z), (x + 1, y, z)],
            4 => &[(x, y + 1, z - 1), (x, y, z + 1)],
            5 => &[(x, y, z - 1), (x, y + 1, z + 1)],
            6 => &[(x + 1, y, z), (x, y, z + 1)],
            7 => &[(x - 1, y, z), (x, y, z + 1)],
            8 => &[(x - 1, y, z), (x, y, z - 1)],
            9 => &[(x + 1, y, z), (x, y, z - 1)],
            _ => &[],
        };
        self.connections.extend_from_slice(c);
    }

    /// `connectsTo(rail)`: a connection in the rail's column.
    fn connects_to(&self, other: &RailNode) -> bool {
        self.connections.iter().any(|c| c.0 == other.x && c.2 == other.z)
    }

    fn has_connection(&self, x: i32, z: i32) -> bool {
        self.connections.iter().any(|c| c.0 == x && c.2 == z)
    }

    /// `canConnectTo(rail)`: connected already, or fewer than two connections (vanilla's `isEmpty() ? true : true`).
    fn can_connect_to(&self, other: &RailNode) -> bool {
        if self.connects_to(other) {
            true
        } else {
            self.connections.len() != 2
        }
    }
}
